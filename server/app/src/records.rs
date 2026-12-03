//! Game records (docs/game-record.md): the header written when a game starts,
//! the result added when it ends, the files they are kept in afterwards, and
//! the anonymous copies of the human games dataset (docs/human-records.md).
//! The same documents as game_record.py, record_store.py and human_records.py.

use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

use catan_rules::Game;
use catan_rules::record::{FORMAT, VERSION};
use catan_rules::state::SettingsDoc;
use flate2::Compression;
use flate2::read::GzDecoder;
use flate2::write::GzEncoder;
use serde_json::{Value, json};

use crate::hooks::Hooks;
use crate::room::Room;

fn now() -> String {
    chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, false)
}

/// Describes the game as it starts; call it before the first action, since the
/// deck shrinks with every card bought. `bots` holds the level of each bot seat.
pub fn new_record(game: &Game, bots: &[Option<String>], game_id: &str) -> Value {
    let state = game.to_doc();
    let players: Vec<Value> = game
        .players
        .iter()
        .enumerate()
        .map(|(seat, p)| {
            let (kind, level) = match &bots[seat] {
                Some(level) => ("bot", Value::from(level.as_str())),
                None => ("human", Value::Null),
            };
            json!({ "seat": seat, "name": p.name, "color": p.color, "kind": kind, "bot_level": level })
        })
        .collect();
    // The game draws from the end of its list; the record keeps draw order
    let deck: Vec<_> = game.dev_deck.iter().rev().collect();
    json!({
        "format": FORMAT,
        "version": VERSION,
        "source": "platform",
        "game_id": game_id,
        "started_at": now(),
        "finished_at": null,
        "settings": SettingsDoc::from(game.settings.clone()),
        "first_seat": game.setup_queue[0],
        "players": players,
        "board": { "tiles": state.board_tiles, "ports": state.ports, "robber": state.robber_hex },
        // Nobody sees the deck: each card shows up in the event that draws it
        "dev_deck": { "cards": deck, "visible_to": [] },
        "events": [],
        "result": null,
    })
}

/// Adds the result. Points include hidden cards, as at the end of a real game.
pub fn close_record(record: &mut Value, game: &Game) {
    record["finished_at"] = now().into();
    record["result"] = json!({
        "winner_seat": game.winner,
        "victory_points": game.players.iter().map(|p| p.victory_points + p.hidden_points()).collect::<Vec<_>>(),
        "turns": game.turn_number,
    });
}

/// Records on disk, one gzipped JSON file per game.
#[derive(Clone)]
pub struct RecordStore {
    directory: PathBuf,
    /// The store's name for the test hooks: `records` or `human`.
    name: &'static str,
    hooks: Hooks,
}

/// Room IDs come from URLs, so they must never reach the file system unchecked.
fn valid_id(id: &str) -> bool {
    (1..=64).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

/// Writes to a temporary file and renames it, so a reader sees either no
/// record or a whole one. The fsync before the rename keeps a power cut from
/// leaving an empty file under the final name.
fn write_atomically(path: &Path, data: &[u8]) -> io::Result<()> {
    let directory = path.parent().expect("record paths are inside a directory");
    fs::create_dir_all(directory)?;
    let name = path.file_name().expect("record paths have a file name").to_string_lossy();
    let temporary = directory.join(format!(".{name}.tmp"));
    let mut zipped = GzEncoder::new(File::create(&temporary)?, Compression::default());
    zipped.write_all(data)?;
    let file = zipped.finish()?;
    file.sync_all()?;
    fs::rename(&temporary, path)
}

impl RecordStore {
    pub fn new(directory: impl Into<PathBuf>, name: &'static str, hooks: Hooks) -> RecordStore {
        RecordStore { directory: directory.into(), name, hooks }
    }

    /// The file of a game, or None for an ID that is not one.
    pub fn path(&self, id: &str) -> Option<PathBuf> {
        valid_id(id).then(|| self.directory.join(format!("{id}.json.gz")))
    }

    /// Saves a record. Disk work runs on tokio's blocking pool, so a slow disk
    /// holds up only this request, not the requests sharing its thread.
    pub async fn save(&self, id: &str, record: &Value) -> crate::error::Result<io::Result<()>> {
        let path = self.path(id).ok_or_else(|| crate::error::AppError::Internal(format!("invalid record ID {id:?}")))?;
        if self.hooks.disk_broken(self.name).await? {
            return Ok(Err(io::Error::other("the disk is broken by a test hook")));
        }
        let data = record.to_string().into_bytes();
        Ok(tokio::task::spawn_blocking(move || write_atomically(&path, &data)).await.unwrap_or_else(|e| Err(io::Error::other(e))))
    }

    /// The record of a game, None if there is none; Err for an ID that is not one.
    pub async fn load(&self, id: &str) -> crate::error::Result<Option<Value>> {
        let Some(path) = self.path(id) else { return Err(crate::error::AppError::not_found()) };
        let read = tokio::task::spawn_blocking(move || -> io::Result<Option<Value>> {
            let file = match File::open(&path) {
                Ok(file) => file,
                Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
                Err(e) => return Err(e),
            };
            let mut text = String::new();
            GzDecoder::new(file).read_to_string(&mut text)?;
            serde_json::from_str(&text).map(Some).map_err(io::Error::other)
        });
        read.await
            .map_err(|e| crate::error::AppError::Internal(e.to_string()))?
            .map_err(|e| crate::error::AppError::Internal(format!("cannot read the record {id}: {e}")))
    }
}

// --- The human games dataset ---

/// A game joins the dataset when at least one person played and every person
/// agreed. One refusal, or one person who never answered, keeps it out.
pub fn eligible(room: &Room) -> bool {
    let mut people = room.seats.iter().filter(|s| s.is_person()).peekable();
    people.peek().is_some() && people.all(|s| s.share_for_research == Some(true))
}

/// Random, so nothing in the dataset leads back to the room or its link.
pub fn new_dataset_id() -> String {
    let bytes: [u8; 8] = rand::random();
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// A copy of a closed record with no names, no room ID and no time of day.
pub fn anonymize(record: &Value, dataset_id: &str) -> Value {
    let mut anonymous = record.clone();
    anonymous["game_id"] = dataset_id.into();
    // The date is enough to tell old games from new ones; the hour could tell who played
    for key in ["started_at", "finished_at"] {
        let date: String = record[key].as_str().unwrap_or_default().chars().take(10).collect();
        anonymous[key] = date.into();
    }
    if let Some(players) = anonymous["players"].as_array_mut() {
        for player in players {
            let role = if player["kind"] == "bot" { "Bot" } else { "Player" };
            let seat = player["seat"].as_u64().unwrap_or_default();
            player["name"] = format!("{role} {}", seat + 1).into();
        }
    }
    anonymous
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_that_could_leave_the_directory_are_refused() {
        let store = RecordStore::new("/records", "records", Hooks::off());
        assert_eq!(store.path("a1b2c3d4"), Some(PathBuf::from("/records/a1b2c3d4.json.gz")));
        for bad in ["", "../etc", "a/b", "a.b", &"x".repeat(65)] {
            assert_eq!(store.path(bad), None, "{bad}");
        }
    }

    #[tokio::test]
    async fn a_saved_record_loads_back() {
        let directory = std::env::temp_dir().join(format!("catan-records-{}", new_dataset_id()));
        let store = RecordStore::new(&directory, "records", Hooks::off());
        let record = json!({"format": FORMAT, "events": [{"seat": 0}], "name": "Łucja"});
        store.save("abc", &record).await.unwrap().unwrap();
        assert_eq!(store.load("abc").await.unwrap(), Some(record));
        assert_eq!(store.load("missing").await.unwrap(), None);
        // No temporary file is left behind
        assert_eq!(fs::read_dir(&directory).unwrap().count(), 1);
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn anonymous_copies_keep_the_date_only() {
        let record = json!({
            "game_id": "room1234", "started_at": "2026-12-03T10:11:12+00:00", "finished_at": "2026-12-03T11:00:00+00:00",
            "players": [{"seat": 0, "name": "Ada", "kind": "human"}, {"seat": 1, "name": "Boole", "kind": "bot"}],
        });
        let copy = anonymize(&record, "ffff");
        assert_eq!(copy["game_id"], "ffff");
        assert_eq!(copy["started_at"], "2026-12-03");
        assert_eq!(copy["players"][0]["name"], "Player 1");
        assert_eq!(copy["players"][1]["name"], "Bot 2");
    }
}
