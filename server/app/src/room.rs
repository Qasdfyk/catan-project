//! A room as it is stored in Redis, and what each seat is shown of it
//! (backend/app/services/views.py).
//!
//! The JSON is the Python backend's, key for key, so a room saved by either
//! server loads in the other. Keys this server does not know are kept in
//! `other` and written back unchanged.

use catan_rules::Game;
use catan_rules::state::SettingsDoc;
use catan_rules::types::Phase;
use catan_rules::views::{PrivateView, PublicGame};
use indexmap::IndexMap;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

pub const BOT_LEVELS: [&str; 4] = ["easy", "medium", "hard", "expert"];
/// Also what the bots of rooms stored before levels existed play at.
pub const DEFAULT_BOT_LEVEL: &str = "medium";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    Lobby,
    Playing,
    Finished,
}

fn is_false(value: &bool) -> bool {
    !value
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Seat {
    pub name: String,
    pub token: String,
    #[serde(default, skip_serializing_if = "is_false")]
    pub bot: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub level: Option<String>,
    /// A bot that took over from a player who left; the player can come back by name.
    #[serde(default, skip_serializing_if = "is_false")]
    pub replaced: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub share_for_research: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rematch_token: Option<String>,
    #[serde(flatten)]
    pub other: Map<String, Value>,
}

impl Seat {
    pub fn new(name: &str, token: String) -> Seat {
        Seat {
            name: name.into(),
            token,
            bot: false,
            level: None,
            replaced: false,
            share_for_research: None,
            rematch_token: None,
            other: Map::new(),
        }
    }

    pub fn bot_level(&self) -> &str {
        self.level.as_deref().unwrap_or(DEFAULT_BOT_LEVEL)
    }

    /// Whether a person sat here (human_records.is_person). A seat a bot took
    /// over from a player who left is still theirs.
    pub fn is_person(&self) -> bool {
        !self.bot || self.replaced
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Room {
    pub room_id: String,
    /// Grows with every change, so clients can drop events older than what they have.
    pub version: i64,
    pub status: Status,
    pub host_seat: usize,
    pub seats: Vec<Seat>,
    /// Rooms created before settings existed have none stored.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub settings: Option<SettingsDoc>,
    /// Epoch seconds when the current step of the turn runs out.
    #[serde(default)]
    pub turn_deadline: Option<f64>,
    /// The turn and phase the deadline belongs to, so a change within the step keeps it.
    #[serde(default)]
    pub turn_key: Option<String>,
    /// Turns that timed out with nobody connected, in a row.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub idle_timeouts: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rematch_room_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub record_saved: Option<bool>,
    #[serde(flatten)]
    pub other: Map<String, Value>,
}

impl Room {
    pub fn settings(&self) -> SettingsDoc {
        self.settings.clone().unwrap_or_default()
    }
}

pub fn phase_name(phase: Phase) -> String {
    match serde_json::to_value(phase) {
        Ok(Value::String(name)) => name,
        _ => unreachable!("phases serialize to strings"),
    }
}

// --- What the players see ---

#[derive(Debug, Serialize)]
#[serde(untagged)]
pub enum PlayerView {
    Lobby(LobbyPlayer),
    Game(GamePlayer),
}

#[derive(Debug, Serialize)]
pub struct LobbyPlayer {
    seat: usize,
    name: String,
    is_bot: bool,
    bot_level: Option<String>,
    /// Everyone sees who agreed, since the game is shared only if all people do.
    shares_game: bool,
}

#[derive(Debug, Serialize)]
pub struct GamePlayer {
    seat: usize,
    name: String,
    is_bot: bool,
    bot_level: Option<String>,
    color: catan_rules::types::Color,
    victory_points: i64,
    card_count: i64,
    road_length: i64,
    pending_discard: i64,
    dev_card_count: usize,
    knights_played: i64,
}

#[derive(Debug, Serialize)]
pub struct PublicRoomView {
    room_id: String,
    version: i64,
    status: Status,
    host_seat: usize,
    /// Chosen in the lobby; the game keeps its own copy once it starts.
    settings: SettingsDoc,
    turn_deadline: Option<f64>,
    /// Epoch seconds; lets clients correct for their clock being off.
    server_time: f64,
    rematch_room_id: Option<String>,
    players: Vec<PlayerView>,
    game: Option<PublicGame>,
}

/// A seat's private view; before the game starts it has no hand and no moves.
#[derive(Debug, Serialize)]
#[serde(untagged)]
pub enum PrivateRoomView {
    Lobby { seat: usize, resources: Map<String, Value>, legal: Option<()> },
    Game(Box<PrivateView>),
}

fn bot_level(seat: &Seat) -> Option<String> {
    seat.bot.then(|| seat.bot_level().to_string())
}

pub fn public_view(room: &Room, game: Option<&Game>, server_time: f64) -> PublicRoomView {
    let (settings, players, game) = match game {
        None => {
            let players = room
                .seats
                .iter()
                .enumerate()
                .map(|(seat, entry)| {
                    PlayerView::Lobby(LobbyPlayer {
                        seat,
                        name: entry.name.clone(),
                        is_bot: entry.bot,
                        bot_level: bot_level(entry),
                        shares_game: entry.share_for_research.unwrap_or(false),
                    })
                })
                .collect();
            (room.settings(), players, None)
        }
        Some(game) => {
            let view = game.public_view();
            let players = view
                .players
                .into_iter()
                .map(|p| {
                    let entry = &room.seats[p.seat];
                    PlayerView::Game(GamePlayer {
                        seat: p.seat,
                        name: p.name,
                        is_bot: entry.bot,
                        bot_level: bot_level(entry),
                        color: p.color,
                        victory_points: p.victory_points,
                        card_count: p.card_count,
                        road_length: p.road_length,
                        pending_discard: p.pending_discard,
                        dev_card_count: p.dev_card_count,
                        knights_played: p.knights_played,
                    })
                })
                .collect();
            (game.settings.clone().into(), players, Some(view.game))
        }
    };
    PublicRoomView {
        room_id: room.room_id.clone(),
        version: room.version,
        status: room.status,
        host_seat: room.host_seat,
        settings,
        turn_deadline: room.turn_deadline,
        server_time,
        rematch_room_id: room.rematch_room_id.clone(),
        players,
        game,
    }
}

pub fn private_view(game: Option<&Game>, seat: usize) -> PrivateRoomView {
    match game {
        None => PrivateRoomView::Lobby { seat, resources: Map::new(), legal: None },
        Some(game) => PrivateRoomView::Game(Box::new(game.private_view(seat))),
    }
}

/// What the gateway gets on the event stream after every change.
#[derive(Debug, Serialize)]
pub struct RoomEvent {
    room_id: String,
    public: PublicRoomView,
    private: IndexMap<String, PrivateRoomView>,
}

pub fn room_event(room: &Room, game: Option<&Game>, server_time: f64) -> RoomEvent {
    RoomEvent {
        room_id: room.room_id.clone(),
        public: public_view(room, game, server_time),
        private: (0..room.seats.len()).map(|seat| (seat.to_string(), private_view(game, seat))).collect(),
    }
}

// --- What the players send ---

/// Collapses runs of spaces and checks the length, as PlayerNameRequest does.
pub fn clean_name(name: &str) -> Result<String, String> {
    let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
    if (1..=20).contains(&name.chars().count()) { Ok(name) } else { Err("Name must be between 1 and 20 characters.".into()) }
}

/// Names match without regard to case, with Unicode case folding like Python's `casefold`.
pub fn same_name(a: &str, b: &str) -> bool {
    unicase::UniCase::unicode(a) == unicase::UniCase::unicode(b)
}

/// A whole JSON number, not a float and not a bool (pydantic's strict `int`).
fn whole(value: &Value) -> Option<i64> {
    value.as_i64()
}

/// Applies a partial change to the settings: only the keys sent change. The
/// checks and messages are SettingsUpdate's in game_schemas.py; the fields are
/// checked in its order, then unknown keys, so the first error is the same.
pub fn update_settings(settings: &mut SettingsDoc, payload: &Map<String, Value>) -> Result<(), String> {
    let mut changed = settings.clone();
    if let Some(v) = payload.get("victory_points") {
        changed.victory_points = whole(v).filter(|n| (6..=15).contains(n)).ok_or("Victory points must be a whole number from 6 to 15.")?;
    }
    if let Some(v) = payload.get("discard_limit") {
        changed.discard_limit =
            whole(v).filter(|n| (5..=12).contains(n)).ok_or("The discard limit must be a whole number from 5 to 12.")?;
    }
    if let Some(v) = payload.get("desert") {
        changed.desert =
            v.as_str().filter(|d| ["random", "center"].contains(d)).ok_or("The desert must be \"random\" or \"center\".")?.to_string();
    }
    if let Some(v) = payload.get("friendly_robber") {
        changed.friendly_robber = v.as_bool().ok_or("The friendly robber must be on or off.")?;
    }
    if let Some(v) = payload.get("turn_seconds") {
        changed.turn_seconds = match v {
            Value::Null => None,
            _ => Some(
                whole(v).filter(|n| [60, 90, 120, 180].contains(n)).ok_or("The turn time must be 60, 90, 120 or 180 seconds, or none.")?,
            ),
        };
    }
    const KNOWN: [&str; 5] = ["victory_points", "discard_limit", "desert", "friendly_robber", "turn_seconds"];
    if let Some(unknown) = payload.keys().find(|k| !KNOWN.contains(&k.as_str())) {
        return Err(format!("Unknown setting: {unknown}."));
    }
    *settings = changed;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn update(payload: Value) -> Result<SettingsDoc, String> {
        let mut settings = SettingsDoc::default();
        update_settings(&mut settings, payload.as_object().unwrap()).map(|()| settings)
    }

    #[test]
    fn settings_take_only_whole_numbers_in_range() {
        assert_eq!(update(json!({"victory_points": 12})).unwrap().victory_points, 12);
        for wrong in [json!(16), json!(12.0), json!(true), json!("12")] {
            assert!(update(json!({ "victory_points": wrong })).is_err(), "{wrong}");
        }
    }

    #[test]
    fn a_refused_change_changes_nothing() {
        let mut settings = SettingsDoc::default();
        let payload = json!({"victory_points": 12, "desert": "north"});
        assert!(update_settings(&mut settings, payload.as_object().unwrap()).is_err());
        assert_eq!(settings, SettingsDoc::default());
    }

    #[test]
    fn field_errors_come_before_unknown_keys() {
        assert_eq!(update(json!({"colour": 1, "discard_limit": 3})).unwrap_err(), "The discard limit must be a whole number from 5 to 12.");
        assert_eq!(update(json!({"colour": 1})).unwrap_err(), "Unknown setting: colour.");
    }

    #[test]
    fn the_timer_turns_off_with_null() {
        let on = update(json!({"turn_seconds": 90})).unwrap();
        assert_eq!(on.turn_seconds, Some(90));
        assert_eq!(update(json!({"turn_seconds": null})).unwrap().turn_seconds, None);
        assert!(update(json!({"turn_seconds": 30})).is_err());
    }

    #[test]
    fn names_are_cleaned_and_folded() {
        assert_eq!(clean_name("  Ada   Lovelace ").unwrap(), "Ada Lovelace");
        assert!(clean_name("   ").is_err());
        assert!(clean_name(&"x".repeat(21)).is_err());
        assert!(clean_name(&"ż".repeat(20)).is_ok());
        assert!(same_name("STRASSE", "straße"));
    }

    #[test]
    fn rooms_keep_keys_they_do_not_know() {
        let stored = json!({
            "room_id": "r", "version": 3, "status": "lobby", "host_seat": 0,
            "seats": [{"name": "Ada", "token": "t", "bot": true, "level": "hard", "future": 1}],
            "settings": {"victory_points": 10},
            "added_later": [1, 2],
        });
        let room: Room = serde_json::from_value(stored).unwrap();
        assert_eq!(room.settings().discard_limit, 7);
        let written = serde_json::to_value(&room).unwrap();
        assert_eq!(written["added_later"], json!([1, 2]));
        assert_eq!(written["seats"][0]["future"], json!(1));
    }
}
