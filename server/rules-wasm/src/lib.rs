//! A table of the platform's game inside a web page.
//!
//! The game server of `app/` keeps a room in Redis and sends every seat its
//! view. A static page has no server, so this crate compiles the same rules to
//! WebAssembly and plays the server's part in memory: it starts a game, checks
//! and applies actions, answers with the same `public` and `private` views the
//! gateway sends, and keeps the same game record. The React screens of the
//! game therefore run on it unchanged, on the play page of
//! catan-analysis-engine's site.
//!
//! `Table` is the whole logic, tested natively; `ffi` below is the thin layer
//! that passes JSON text across the WebAssembly boundary.

use catan_rules::chance::Random;
use catan_rules::record::{Event, RecordDoc, close_record, open_record};
use catan_rules::state::SettingsDoc;
use catan_rules::{Game, RuleError};
use rand::SeedableRng;
use rand::rngs::StdRng;
use serde::Deserialize;
use serde_json::{Value, json};

pub mod ffi;

/// What a page asks for when it opens a table.
#[derive(Debug, Deserialize)]
pub struct NewTable {
    pub game_id: String,
    pub seed: u64,
    /// ISO 8601; the module has no clock of its own.
    pub started_at: String,
    pub first_seat: usize,
    pub seats: Vec<NewSeat>,
    #[serde(default)]
    pub settings: SettingsDoc,
}

#[derive(Debug, Deserialize)]
pub struct NewSeat {
    pub name: String,
    /// The bot's level; absent for a person.
    #[serde(default)]
    pub bot: Option<String>,
}

pub struct Table {
    game: Game,
    luck: Random<StdRng>,
    record: Value,
    /// Counts changes, like the version of a room.
    version: u64,
}

type Answer<T> = Result<T, String>;

fn refused(e: RuleError) -> String {
    e.to_string()
}

impl Table {
    pub fn open(new: &NewTable) -> Answer<Table> {
        let mut rng = StdRng::seed_from_u64(new.seed);
        let names: Vec<&str> = new.seats.iter().map(|s| s.name.as_str()).collect();
        let game = Game::create(&names, new.settings.clone().into(), new.first_seat, &mut rng).map_err(refused)?;
        let bots: Vec<_> = new.seats.iter().map(|s| s.bot.clone()).collect();
        let record = open_record(&game, &bots, &new.game_id, "browser", &new.started_at);
        Ok(Table { game, luck: Random(rng), record, version: 1 })
    }

    /// Takes up a game from its record, after a reload of the page. `seed`
    /// starts new luck, because a record does not keep the old one.
    pub fn resume(record: Value, seed: u64) -> Answer<Table> {
        let doc: RecordDoc = serde_json::from_value(record.clone()).map_err(|e| e.to_string())?;
        let game = doc.replay().map_err(refused)?;
        let version = 1 + doc.events.len() as u64;
        Ok(Table { game, luck: Random(StdRng::seed_from_u64(seed)), record, version })
    }

    /// Applies an action. A refused one changes nothing and says why, in the
    /// words the server uses. `now` closes the record if the game ends.
    pub fn act(&mut self, seat: usize, action: &str, payload: &Value, now: &str) -> Answer<()> {
        self.game.apply_json(seat, action, payload, &mut self.luck).map_err(refused)?;
        let events: Vec<Event> = self.game.take_events();
        let written = self.record["events"].as_array_mut().ok_or("The record has no events.")?;
        for event in &events {
            written.push(serde_json::to_value(event).map_err(|e| e.to_string())?);
        }
        if self.game.is_game_over {
            close_record(&mut self.record, &self.game, now);
        }
        self.version += 1;
        Ok(())
    }

    /// What the gateway sends a seat: `{"public": ..., "private": ...}`.
    pub fn view(&self, seat: usize) -> Answer<Value> {
        if seat >= self.game.players.len() {
            return Err("No such seat.".into());
        }
        let view = self.game.public_view();
        let mut players = serde_json::to_value(view.players).map_err(|e| e.to_string())?;
        for (player, header) in players.as_array_mut().into_iter().flatten().zip(self.record["players"].as_array().into_iter().flatten()) {
            player["is_bot"] = Value::Bool(header["kind"] == "bot");
            player["bot_level"] = header["bot_level"].clone();
        }
        Ok(json!({
            "public": {
                "room_id": self.record["game_id"],
                "version": self.version,
                "status": if self.game.is_game_over { "finished" } else { "playing" },
                "host_seat": seat,
                "settings": self.record["settings"],
                "turn_deadline": null,
                "server_time": 0,
                "rematch_room_id": null,
                "players": players,
                "game": view.game,
            },
            "private": self.game.private_view(seat),
        }))
    }

    /// The game record so far (docs/game-record.md): what the bots of the
    /// analysis engine are asked with, and what the review opens at the end.
    pub fn record(&self) -> &Value {
        &self.record
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn table(seed: u64) -> Table {
        let seats = ["You", "Ada", "Boole", "Turing"].iter().enumerate();
        let seats = seats.map(|(i, name)| NewSeat { name: name.to_string(), bot: (i > 0).then(|| "hard".to_string()) }).collect();
        let started_at = "2026-12-23T18:00:00+00:00".to_string();
        Table::open(&NewTable { game_id: "t1".into(), seed, started_at, first_seat: 1, seats, settings: Default::default() }).unwrap()
    }

    /// The first legal placement of whoever's turn it is, until the setup ends.
    fn play_setup(t: &mut Table) {
        loop {
            let seat = t.view(0).unwrap()["public"]["game"]["current_seat"].as_u64().unwrap() as usize;
            let view = t.view(seat).unwrap();
            if view["public"]["game"]["turn_phase"] != "setup" {
                return;
            }
            let legal = &view["private"]["legal"];
            let (action, spot) = match legal["settlements"].get(0) {
                Some(spot) => ("build_settlement", spot),
                None => ("build_road", &legal["roads"][0]),
            };
            t.act(seat, action, spot, "").unwrap();
        }
    }

    #[test]
    fn a_seat_sees_what_the_server_would_send() {
        let t = table(7);
        let view = t.view(0).unwrap();
        assert_eq!(view["public"]["status"], "playing");
        assert_eq!(view["public"]["players"][0]["is_bot"], false);
        assert_eq!(view["public"]["players"][2]["bot_level"], "hard");
        assert_eq!(view["public"]["game"]["current_seat"], 1);
        assert_eq!(view["private"]["seat"], 0);
        assert!(t.view(4).is_err());
    }

    #[test]
    fn other_hands_and_the_deck_stay_hidden() {
        let mut t = table(7);
        play_setup(&mut t);
        let public = t.view(0).unwrap()["public"].to_string();
        assert!(!public.contains("\"resources\"") && !public.contains("dev_cards\"") && !public.contains("dev_deck\""));
    }

    #[test]
    fn a_refused_action_changes_nothing() {
        let mut t = table(7);
        let before = (t.record().clone(), t.version);
        assert!(t.act(0, "roll_dice", &json!({}), "").is_err());
        assert!(t.act(1, "fly", &json!({}), "").is_err());
        assert_eq!((t.record().clone(), t.version), before);
    }

    #[test]
    fn a_resumed_game_stands_where_it_was_left() {
        let mut t = table(11);
        play_setup(&mut t);
        t.act(1, "roll_dice", &json!({}), "").unwrap();
        let again = Table::resume(t.record().clone(), 99).unwrap();
        for seat in 0..4 {
            assert_eq!(again.view(seat).unwrap()["private"], t.view(seat).unwrap()["private"]);
            assert_eq!(again.view(seat).unwrap()["public"], t.view(seat).unwrap()["public"]);
        }
        assert!(Table::resume(json!({"format": "chess"}), 1).is_err());
    }
}
