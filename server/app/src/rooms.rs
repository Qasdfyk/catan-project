//! Rooms: the lobby, seats and their session tokens, and the single path
//! through which a game state changes (load, validate, save, publish) under a
//! room lock. A line-by-line port of backend/app/services/room_service.py:
//! the same checks in the same order, the same messages, the same writes.

use std::collections::VecDeque;

use base64::Engine;
use catan_rules::chance::{Chance, Random};
use catan_rules::types::{Hand, Resource};
use catan_rules::{Game, RuleError};
use rand::SeedableRng;
use rand::rngs::StdRng;
use serde::Serialize;
use serde_json::{Map, Value};

use crate::error::{AppError, Result};
use crate::hooks::Hooks;
use crate::records::{self, RecordStore};
use crate::room::{self, BOT_LEVELS, DEFAULT_BOT_LEVEL, Room, Seat, Status, phase_name};
use crate::store::Store;

const MAX_SEATS: usize = 4;
const MIN_SEATS_TO_START: usize = 2;
const BOT_NAMES: [&str; 4] = ["Ada", "Boole", "Turing", "Lovelace"];
/// The turn timer stops after this many rounds of timed-out turns with nobody
/// connected, so an abandoned game stops saving itself and Redis lets it expire.
const IDLE_ROUNDS_BEFORE_PAUSE: i64 = 2;

/// What a player gets for joining: the room, their seat and the token that proves it.
#[derive(Debug, Serialize)]
pub struct Session {
    pub room_id: String,
    pub token: String,
    pub seat: usize,
}

/// 24 random bytes in URL-safe base64, like Python's `secrets.token_urlsafe(24)`.
pub fn new_token() -> String {
    let bytes: [u8; 24] = rand::random();
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes)
}

fn new_room_id() -> String {
    let bytes: [u8; 4] = rand::random();
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Compares tokens in time that does not depend on where they differ.
fn same_token(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0u8, |diff, (x, y)| diff | (x ^ y)) == 0
}

fn refused(error: RuleError) -> AppError {
    AppError::bad(error.to_string())
}

/// Dice a test queued come first (hooks.rs), then fair ones.
struct Dice {
    queued: VecDeque<i64>,
    random: Random<StdRng>,
}

impl Dice {
    fn new(queued: Vec<i64>) -> Dice {
        Dice { queued: queued.into(), random: Random(StdRng::from_os_rng()) }
    }
}

impl Chance for Dice {
    fn die(&mut self) -> catan_rules::Result<i64> {
        match self.queued.pop_front() {
            Some(face) => Ok(face),
            None => self.random.die(),
        }
    }

    fn steal(&mut self, hand: &Hand) -> catan_rules::Result<Resource> {
        self.random.steal(hand)
    }
}

/// A seat number from a payload: a whole number, not a bool, not a float.
fn seat_number(value: Option<&Value>, seats: usize) -> Option<usize> {
    value.and_then(Value::as_u64).map(|n| n as usize).filter(|&n| n < seats)
}

#[derive(Clone)]
pub struct Rooms {
    store: Store,
    records: RecordStore,
    /// Anonymous copies of the games everyone agreed to share.
    human_records: RecordStore,
    hooks: Hooks,
}

impl Rooms {
    pub fn new(store: Store, records: RecordStore, human_records: RecordStore, hooks: Hooks) -> Rooms {
        Rooms { store, records, human_records, hooks }
    }

    /// Runs `work` while holding the room lock, and gives the lock back however `work` ends.
    async fn locked<T>(&self, room_id: &str, work: impl Future<Output = Result<T>>) -> Result<T> {
        let lock = self.store.lock(room_id).await?;
        let result = work.await;
        match self.store.unlock(lock).await {
            Ok(true) => {}
            Ok(false) => tracing::warn!("The lock of room {room_id} expired before the work under it ended."),
            Err(e) => tracing::warn!("Could not release the lock of room {room_id}: {e}"),
        }
        result
    }

    pub async fn create_room(&self, host_name: &str) -> Result<Session> {
        let token = new_token();
        let room = Room {
            room_id: new_room_id(),
            version: 1,
            status: Status::Lobby,
            host_seat: 0,
            seats: vec![Seat::new(host_name, token.clone())],
            settings: Some(Default::default()),
            turn_deadline: None,
            turn_key: None,
            idle_timeouts: None,
            rematch_room_id: None,
            record_saved: None,
            other: Map::new(),
        };
        self.store.save_room(&room).await?;
        Ok(Session { room_id: room.room_id, token, seat: 0 })
    }

    /// Takes a free seat, or returns to one by name if nobody is connected to it.
    pub async fn join_room(&self, room_id: &str, name: &str) -> Result<Session> {
        // An unknown room is refused before the lock, so a mistyped link costs no lock round trip
        let mut room = self.load_room(room_id).await?;
        self.locked(room_id, async {
            let token = new_token();
            let session = |seat| Session { room_id: room_id.to_string(), token: token.clone(), seat };

            if let Some(seat) = room.seats.iter().position(|s| room::same_name(&s.name, name)) {
                if room.seats[seat].replaced {
                    // The new token also ends the bot, on its next move at the latest
                    let entry = &mut room.seats[seat];
                    entry.token = token.clone();
                    entry.bot = false;
                    entry.replaced = false;
                    let mut game = self.load_game(&room).await?;
                    self.commit(&mut room, game.as_mut()).await?;
                    return Ok(session(seat));
                }
                if room.seats[seat].bot {
                    return Err(AppError::conflict("That name belongs to a bot."));
                }
                if self.store.online_seats(room_id, room.seats.len()).await?[seat] {
                    return Err(AppError::conflict("That name is taken by a connected player."));
                }
                room.seats[seat].token = token.clone();
                self.store.save_room(&room).await?;
                return Ok(session(seat));
            }

            if room.status != Status::Lobby {
                return Err(AppError::conflict("The game has already started."));
            }
            if room.seats.len() >= MAX_SEATS {
                return Err(AppError::conflict("The room is full."));
            }
            room.seats.push(Seat::new(name, token.clone()));
            let seat = room.seats.len() - 1;
            self.commit(&mut room, None).await?;
            Ok(session(seat))
        })
        .await
    }

    /// Public summary for the join screen. Holds no tokens and no game state.
    pub async fn get_summary(&self, room_id: &str) -> Result<Value> {
        let room = self.load_room(room_id).await?;
        let online = self.store.online_seats(room_id, room.seats.len()).await?;
        let players: Vec<Value> = room
            .seats
            .iter()
            .zip(online)
            .map(|(entry, online)| serde_json::json!({ "name": entry.name, "online": online && !entry.replaced }))
            .collect();
        Ok(serde_json::json!({ "room_id": room_id, "status": room.status, "players": players }))
    }

    /// Asked by the gateway for every connection, so a player who comes back restarts a paused timer.
    pub async fn get_session_state(&self, room_id: &str, token: &str) -> Result<Value> {
        let mut room = self.load_room(room_id).await?;
        let seat = seat_by_token(&room, token)?;
        if timer_paused(&room) {
            room = self.resume_timer(room_id).await?;
        }
        let game = self.load_game(&room).await?;
        Ok(serde_json::json!({
            "seat": seat,
            "public": room::public_view(&room, game.as_ref(), crate::hooks::system_time()),
            "private": room::private_view(game.as_ref(), seat),
        }))
    }

    pub async fn perform_action(&self, room_id: &str, token: &str, action: &str, payload: &Map<String, Value>) -> Result<()> {
        // Dice a test queued, read before the lock as the rules cannot wait on Redis
        let dice = self.hooks.dice().await?;
        self.locked(room_id, async {
            let mut room = self.load_room(room_id).await?;
            // The token is checked on every action, so a replaced session loses access at once
            let seat = seat_by_token(&room, token)?;
            let mut game = self.load_game(&room).await?;
            // Somebody is here, so a paused timer starts again with this commit
            room.idle_timeouts = None;

            match action {
                "start_game" => {
                    let mut game = self.start_game(&mut room, seat).await?;
                    self.store.start_record(room_id, &new_record(&room, &game)).await?;
                    // Saved before the bots connect, which is why the commit comes first
                    self.commit(&mut room, Some(&mut game)).await?;
                    return self.summon_bots(&room).await;
                }
                "add_bot" => add_bot(&mut room, seat, payload)?,
                "remove_bot" => remove_bot(&mut room, seat, payload.get("seat"))?,
                "set_bot_level" => set_bot_level(&mut room, seat, payload)?,
                "update_settings" => {
                    verify_lobby_host(&room, seat)?;
                    let mut settings = room.settings();
                    room::update_settings(&mut settings, payload).map_err(AppError::bad)?;
                    room.settings = Some(settings);
                }
                "share_for_research" => share_for_research(&mut room, seat, payload)?,
                "replace_with_bot" => return self.replace_with_bot(&mut room, game.as_mut(), seat, payload.get("seat")).await,
                "rematch" => {
                    if self.rematch(&mut room, seat).await? {
                        self.commit(&mut room, game.as_mut()).await?;
                    }
                    return Ok(());
                }
                _ => {
                    let Some(game) = game.as_mut() else { return Err(AppError::bad("The game has not started yet.")) };
                    let payload = Value::Object(payload.clone());
                    game.apply_json(seat, action, &payload, &mut Dice::new(dice)).map_err(refused)?;
                    if game.is_game_over {
                        room.status = Status::Finished;
                    }
                }
            }
            self.commit(&mut room, game.as_mut()).await
        })
        .await
    }

    /// The record of a running game so far: the header and every event.
    pub async fn get_live_record(&self, room_id: &str) -> Result<Value> {
        self.store.load_record(room_id).await?.ok_or_else(AppError::not_found)
    }

    /// The record of a finished game. It outlives the room, which Redis drops after a day.
    pub async fn get_record(&self, room_id: &str) -> Result<Value> {
        if let Some(record) = self.records.load(room_id).await? {
            return Ok(record);
        }
        let room = self.load_room(room_id).await?;
        if room.status != Status::Finished {
            return Err(AppError::conflict("The game is not over yet."));
        }

        // The save at the end of the game failed. Nothing else changes a finished
        // room unless the host starts a rematch, so the download tries again, and
        // hands out the record from Redis even if the disk still refuses it.
        let record = self
            .locked(room_id, async {
                let mut room = self.load_room(room_id).await?;
                if room.record_saved == Some(true) {
                    // Saved by a request that held the lock before this one
                    return self.records.load(room_id).await;
                }
                let game = self.load_game(&room).await?.ok_or_else(AppError::not_found)?;
                let record = self.save_record(&mut room, &game).await?;
                self.store.save_room(&room).await?;
                Ok(record)
            })
            .await?;
        record.ok_or_else(AppError::not_found)
    }

    /// Trades a session of a finished game for the same seat in its rematch.
    pub async fn join_rematch(&self, room_id: &str, token: &str) -> Result<Session> {
        let room = self.load_room(room_id).await?;
        let seat = seat_by_token(&room, token)?;
        let Some(rematch_id) = room.rematch_room_id.as_deref() else {
            return Err(AppError::conflict("There is no rematch yet."));
        };
        let rematch = self.load_room(rematch_id).await?;
        let entry = &rematch.seats[seat];
        if entry.replaced {
            // A player who came back to the finished game after leaving it takes the seat from the bot
            return self.join_room(rematch_id, &entry.name).await;
        }
        let token = room.seats[seat].rematch_token.clone().ok_or_else(|| AppError::Internal("a rematch seat without a token".into()))?;
        Ok(Session { room_id: rematch_id.to_string(), token, seat })
    }

    /// Finishes the turn of whoever let the time run out. Called by the bot
    /// service once a second for each due room, so an early, late or repeated
    /// call must do no harm. Returns whether a turn was finished.
    ///
    /// Turns that time out while no seat is connected are counted; after
    /// IDLE_ROUNDS_BEFORE_PAUSE rounds of them the timer stops (see
    /// `timer_paused`). Without that, a game everyone left would play itself
    /// forever, and every save would push back the expiry of its keys.
    pub async fn time_out(&self, room_id: &str) -> Result<bool> {
        let dice = self.hooks.dice().await?;
        self.locked(room_id, async {
            let Some(mut room) = self.store.get_room(room_id).await? else {
                self.store.clear_turn_deadline(room_id).await?;
                return Ok(false);
            };
            let Some(deadline) = room.turn_deadline.filter(|_| room.status == Status::Playing) else {
                self.store.clear_turn_deadline(room_id).await?;
                return Ok(false);
            };
            if self.hooks.now().await? < deadline {
                return Ok(false);
            }

            let mut game = self.load_game(&room).await?.ok_or_else(AppError::not_found)?;
            if self.store.online_seats(room_id, room.seats.len()).await?.contains(&true) {
                room.idle_timeouts = None;
            } else {
                room.idle_timeouts = Some(room.idle_timeouts.unwrap_or(0) + 1);
            }
            let mut chooser = Random(StdRng::from_os_rng());
            game.auto_finish_turn(&mut chooser, &mut Dice::new(dice))
                .map_err(|e| AppError::Internal(format!("could not finish a turn in room {room_id}: {e}")))?;
            if game.is_game_over {
                room.status = Status::Finished;
            }
            self.commit(&mut room, Some(&mut game)).await?;
            if timer_paused(&room) {
                tracing::info!("Paused the turn timer of room {room_id}: nobody connected for {} turns.", room.idle_timeouts.unwrap_or(0));
            }
            Ok(true)
        })
        .await
    }

    /// Gives the turn on hold its full time again. Returns the room as saved.
    async fn resume_timer(&self, room_id: &str) -> Result<Room> {
        self.locked(room_id, async {
            let mut room = self.load_room(room_id).await?;
            // Another connection may have resumed it while this one waited for the lock
            if timer_paused(&room) {
                room.idle_timeouts = None;
                let mut game = self.load_game(&room).await?;
                self.commit(&mut room, game.as_mut()).await?;
                tracing::info!("Resumed the turn timer of room {room_id}.");
            }
            Ok(room)
        })
        .await
    }

    /// Keeps a game going when a player left. They can return by name at any time.
    async fn replace_with_bot(&self, room: &mut Room, game: Option<&mut Game>, seat: usize, target: Option<&Value>) -> Result<()> {
        if room.status != Status::Playing {
            return Err(AppError::bad("The game is not running."));
        }
        let Some(target) = seat_number(target, room.seats.len()).filter(|&t| t != seat) else {
            return Err(AppError::bad("Choose another player."));
        };
        if room.seats[target].bot {
            return Err(AppError::bad("A bot is already playing there."));
        }
        if self.store.online_seats(&room.room_id, room.seats.len()).await?[target] {
            return Err(AppError::bad("That player is connected."));
        }

        let entry = &mut room.seats[target];
        entry.token = new_token();
        entry.bot = true;
        entry.replaced = true;
        entry.level = Some(DEFAULT_BOT_LEVEL.into());
        self.commit(room, game).await?;
        self.store.summon_bot(&room.room_id, &room.seats[target].token, DEFAULT_BOT_LEVEL).await
    }

    /// Opens a lobby with the same players, seats and settings. Returns false
    /// when it already exists, so a second click changes nothing.
    async fn rematch(&self, room: &mut Room, seat: usize) -> Result<bool> {
        if seat != room.host_seat {
            return Err(AppError::bad("Only the host can start a rematch."));
        }
        if room.status != Status::Finished {
            return Err(AppError::bad("The game is not over yet."));
        }
        if room.rematch_room_id.is_some() {
            return Ok(false);
        }

        let seats: Vec<Seat> = room
            .seats
            .iter()
            .map(|entry| {
                // Sharing is asked again for every game, so the answer does not carry over
                let mut seat = Seat::new(&entry.name, new_token());
                if entry.replaced {
                    // A bot keeps the seat until the player who left returns by name
                    seat.bot = true;
                    seat.replaced = true;
                    seat.level = Some(DEFAULT_BOT_LEVEL.into());
                } else if entry.bot {
                    seat.bot = true;
                    seat.level = Some(entry.bot_level().into());
                }
                seat
            })
            .collect();
        let rematch = Room {
            room_id: new_room_id(),
            version: 1,
            status: Status::Lobby,
            host_seat: room.host_seat,
            seats,
            settings: Some(room.settings()),
            turn_deadline: None,
            turn_key: None,
            idle_timeouts: None,
            rematch_room_id: None,
            record_saved: None,
            other: Map::new(),
        };
        self.store.save_room(&rematch).await?;

        room.rematch_room_id = Some(rematch.room_id.clone());
        for (entry, new_entry) in room.seats.iter_mut().zip(&rematch.seats) {
            entry.rematch_token = Some(new_entry.token.clone());
        }
        Ok(true)
    }

    async fn summon_bots(&self, room: &Room) -> Result<()> {
        for entry in room.seats.iter().filter(|s| s.bot) {
            self.store.summon_bot(&room.room_id, &entry.token, entry.bot_level()).await?;
        }
        Ok(())
    }

    async fn start_game(&self, room: &mut Room, seat: usize) -> Result<Game> {
        if seat != room.host_seat {
            return Err(AppError::bad("Only the host can start the game."));
        }
        if room.status != Status::Lobby {
            return Err(AppError::bad("The game has already started."));
        }
        if room.seats.len() < MIN_SEATS_TO_START {
            return Err(AppError::bad(format!("At least {MIN_SEATS_TO_START} players are needed.")));
        }

        // Seats keep their numbers (the gateway routes by them), so the order is
        // randomised by who starts, not by shuffling the seats
        let first_seat = self.hooks.first_seat(room.seats.len()).await?;
        let names: Vec<&str> = room.seats.iter().map(|s| s.name.as_str()).collect();
        let game = Game::create(&names, room.settings().into(), first_seat, &mut StdRng::from_os_rng()).map_err(refused)?;
        room.status = Status::Playing;
        Ok(game)
    }

    /// The one way a change is stored: a new version of the room, the turn
    /// timer, the game state with its record events, the record when the game
    /// is over, and the event every gateway sends on to its players.
    async fn commit(&self, room: &mut Room, mut game: Option<&mut Game>) -> Result<()> {
        room.version += 1;
        self.update_turn_deadline(room, game.as_deref()).await?;
        if let Some(game) = game.as_deref_mut() {
            let events: Vec<String> = game.take_events().iter().map(|e| serde_json::to_string(e).expect("events serialize")).collect();
            self.store.save_game_state(&room.room_id, &game.to_json(), &events).await?;
            if game.is_game_over && room.record_saved != Some(true) {
                self.save_record(room, game).await?;
            }
        }
        self.store.save_room(room).await?;
        let event = room::room_event(room, game.as_deref(), crate::hooks::system_time());
        self.store.publish_event(serde_json::to_string(&event).expect("views serialize")).await
    }

    /// Moves the record of a finished game from Redis to disk and sets
    /// `record_saved`. A failure is logged and leaves the record in Redis, so a
    /// rematch or a download tries again; the game itself must end either way.
    /// Returns the closed record, saved or not, or None for a game that has none.
    async fn save_record(&self, room: &mut Room, game: &Game) -> Result<Option<Value>> {
        let room_id = room.room_id.clone();
        room.record_saved = Some(false);
        let Some(mut record) = self.store.load_record(&room_id).await? else {
            tracing::warn!("Room {room_id} finished without a record; it started before records existed.");
            return Ok(None);
        };
        records::close_record(&mut record, game);
        if let Err(e) = self.records.save(&room_id, &record).await? {
            tracing::error!("Could not save the record of room {room_id}: {e}");
            return Ok(Some(record));
        }
        self.store.drop_record(&room_id).await?;
        room.record_saved = Some(true);
        self.save_human_record(room, &record).await?;
        Ok(Some(record))
    }

    /// Runs once per game, right after the platform record is safe. A failure
    /// loses this game from the dataset and nothing else.
    async fn save_human_record(&self, room: &Room, record: &Value) -> Result<()> {
        if !records::eligible(room) {
            return Ok(());
        }
        let dataset_id = records::new_dataset_id();
        if let Err(e) = self.human_records.save(&dataset_id, &records::anonymize(record, &dataset_id)).await? {
            tracing::error!("Could not save the shared copy of room {}: {e}", room.room_id);
        }
        Ok(())
    }

    /// Every step of a turn (rolling, discarding, moving the robber...) gets the full time.
    async fn update_turn_deadline(&self, room: &mut Room, game: Option<&Game>) -> Result<()> {
        let timed = game.filter(|g| room.status == Status::Playing && !g.is_game_over && !timer_paused(room));
        let Some((game, seconds)) = timed.and_then(|g| g.settings.turn_seconds.filter(|&s| s > 0).map(|s| (g, s))) else {
            room.turn_deadline = None;
            room.turn_key = None;
            return self.store.clear_turn_deadline(&room.room_id).await;
        };

        let key = format!("{}:{}", game.turn_number, phase_name(game.phase));
        let deadline = match room.turn_deadline {
            Some(deadline) if room.turn_key.as_deref() == Some(key.as_str()) => deadline,
            _ => self.hooks.now().await? + seconds as f64,
        };
        room.turn_deadline = Some(deadline);
        room.turn_key = Some(key);
        // Set on every change, so the set heals if it lost a room
        self.store.set_turn_deadline(&room.room_id, deadline).await
    }

    async fn load_room(&self, room_id: &str) -> Result<Room> {
        self.store.get_room(room_id).await?.ok_or_else(AppError::not_found)
    }

    async fn load_game(&self, room: &Room) -> Result<Option<Game>> {
        if room.status == Status::Lobby {
            return Ok(None);
        }
        let state = self.store.get_game_state(&room.room_id).await?.ok_or_else(AppError::not_found)?;
        Game::from_json(&state).map(Some).map_err(|e| AppError::Internal(format!("room {}: {e}", room.room_id)))
    }
}

fn new_record(room: &Room, game: &Game) -> Value {
    let bots: Vec<Option<String>> = room.seats.iter().map(|s| s.bot.then(|| s.bot_level().to_string())).collect();
    records::new_record(game, &bots, &room.room_id)
}

fn timer_paused(room: &Room) -> bool {
    let idle_limit = IDLE_ROUNDS_BEFORE_PAUSE * room.seats.len() as i64;
    room.status == Status::Playing && room.idle_timeouts.unwrap_or(0) >= idle_limit
}

fn seat_by_token(room: &Room, token: &str) -> Result<usize> {
    room.seats.iter().position(|s| same_token(&s.token, token)).ok_or_else(AppError::invalid_session)
}

fn verify_lobby_host(room: &Room, seat: usize) -> Result<()> {
    if seat != room.host_seat {
        return Err(AppError::bad("Only the host can change the room."));
    }
    if room.status != Status::Lobby {
        return Err(AppError::bad("The game has already started."));
    }
    Ok(())
}

fn bot_level(payload: &Map<String, Value>) -> Result<String> {
    match payload.get("level") {
        None => Ok(DEFAULT_BOT_LEVEL.into()),
        Some(Value::String(level)) if BOT_LEVELS.contains(&level.as_str()) => Ok(level.clone()),
        Some(_) => Err(AppError::bad("Choose easy, medium, hard or expert.")),
    }
}

fn bot_seat(room: &Room, target: Option<&Value>) -> Result<usize> {
    seat_number(target, room.seats.len()).filter(|&t| room.seats[t].bot).ok_or_else(|| AppError::bad("That seat has no bot."))
}

fn add_bot(room: &mut Room, seat: usize, payload: &Map<String, Value>) -> Result<()> {
    verify_lobby_host(room, seat)?;
    let level = bot_level(payload)?;
    if room.seats.len() >= MAX_SEATS {
        return Err(AppError::conflict("The room is full."));
    }
    let name = BOT_NAMES.iter().find(|n| !room.seats.iter().any(|s| room::same_name(&s.name, n))).expect("4 bot names for at most 3 bots");
    let mut bot = Seat::new(name, new_token());
    bot.bot = true;
    bot.level = Some(level);
    room.seats.push(bot);
    Ok(())
}

fn remove_bot(room: &mut Room, seat: usize, target: Option<&Value>) -> Result<()> {
    verify_lobby_host(room, seat)?;
    let target = bot_seat(room, target)?;
    // Seats must not shift: the gateway routes private state by seat number
    if target != room.seats.len() - 1 {
        return Err(AppError::bad("Only the last seat can be freed."));
    }
    room.seats.pop();
    Ok(())
}

fn set_bot_level(room: &mut Room, seat: usize, payload: &Map<String, Value>) -> Result<()> {
    verify_lobby_host(room, seat)?;
    let target = bot_seat(room, payload.get("seat"))?;
    room.seats[target].level = Some(bot_level(payload)?);
    Ok(())
}

/// Each person answers for themselves, in the lobby. The answer is fixed when
/// the game starts, so the whole game is covered by one choice.
fn share_for_research(room: &mut Room, seat: usize, payload: &Map<String, Value>) -> Result<()> {
    if room.status != Status::Lobby {
        return Err(AppError::bad("The game has already started."));
    }
    let Some(share) = payload.get("share").and_then(Value::as_bool) else {
        return Err(AppError::bad("Say yes or no."));
    };
    let entry = &mut room.seats[seat];
    if !entry.is_person() {
        return Err(AppError::bad("Bots have nothing to share."));
    }
    entry.share_for_research = Some(share);
    Ok(())
}
