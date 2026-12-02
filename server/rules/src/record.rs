//! Game records (docs/game-record.md): the events the rules write, and a
//! replay that reads a whole record back.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::board::{Board, Port, Tile};
use crate::chance::Recorded;
use crate::error::{Result, RuleError};
use crate::game::{Game, Settings};
use crate::state::{PortDoc, SettingsDoc, TileDoc};
use crate::topology::{Hex, TOPOLOGY};
use crate::types::{Color, DevCard, Resource};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Event {
    /// The turn number before the action.
    pub turn: i64,
    pub seat: usize,
    pub action: String,
    pub payload: Value,
    /// What chance decided: the dice, the stolen card, the card drawn.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outcome: Option<Value>,
    /// The seats that saw the outcome; absent when everyone did.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub visible_to: Option<Vec<usize>>,
    /// Played by the server for a player who ran out of time.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub auto: bool,
}

pub const FORMAT: &str = "catan-game-record";
pub const VERSION: i64 = 1;

/// The part of a game record that sets up the game, and its events.
#[derive(Debug, Clone, Deserialize)]
pub struct RecordDoc {
    pub format: String,
    pub version: i64,
    #[serde(default)]
    pub settings: Option<SettingsDoc>,
    /// Records from before the order was random always started at seat 0.
    #[serde(default)]
    pub first_seat: usize,
    pub players: Vec<RecordPlayer>,
    pub board: RecordBoard,
    pub dev_deck: RecordDeck,
    pub events: Vec<Event>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct RecordPlayer {
    pub seat: usize,
    pub name: String,
    pub color: Color,
}

#[derive(Debug, Clone, Deserialize)]
pub struct RecordBoard {
    pub tiles: Vec<TileDoc>,
    pub ports: Vec<PortDoc>,
    pub robber: Hex,
}

#[derive(Debug, Clone, Deserialize)]
pub struct RecordDeck {
    /// In draw order; the game draws from the end of its list.
    pub cards: Vec<DevCard>,
}

fn bad(message: String) -> RuleError {
    RuleError::Record(message)
}

impl RecordDoc {
    /// The game as it stood before the first event (game_record._start).
    pub fn start(&self) -> Result<Game> {
        if self.format != FORMAT {
            return Err(bad("Not a game record.".into()));
        }
        if self.version != VERSION {
            return Err(bad(format!("Unsupported record version {}; this code reads {VERSION}.", self.version)));
        }
        let tiles = self.board.tiles.iter().map(|t| Tile { hex: t.hex, resource: t.resource, number: t.number }).collect();
        let ports = self
            .board
            .ports
            .iter()
            .map(|p| {
                let nodes = p.vertices.iter().map(|c| TOPOLOGY.node(c.hex, c.direction).ok_or_else(|| bad("A port off the board.".into())));
                Ok(Port { kind: p.kind, nodes: nodes.collect::<Result<_>>()? })
            })
            .collect::<Result<_>>()?;
        let mut players = self.players.clone();
        players.sort_by_key(|p| p.seat);
        let names: Vec<&str> = players.iter().map(|p| p.name.as_str()).collect();
        let deck = self.dev_deck.cards.iter().rev().copied().collect();
        let settings: Settings = self.settings.clone().unwrap_or_default().into();
        let ids = vec![String::new(); names.len()];
        let game = Game::start(&names, settings, Board::new(tiles, ports)?, deck, self.first_seat, ids)?;
        if game.players.iter().zip(&players).any(|(g, r)| g.color != r.color) {
            return Err(bad("Seat colors differ from the order the game assigns.".into()));
        }
        if game.robber != Some(self.board.robber) {
            return Err(bad("The robber does not start on the desert.".into()));
        }
        Ok(game)
    }

    /// The luck of one event: its dice and its stolen card.
    pub fn chance_of(event: &Event) -> Result<Recorded> {
        let outcome = event.outcome.as_ref();
        let dice = outcome.and_then(|o| o.get("dice")).and_then(Value::as_array).map(|d| d.iter().filter_map(Value::as_i64).collect());
        let steal = match (event.action.as_str(), outcome.and_then(|o| o.get("resource")).and_then(Value::as_str)) {
            ("steal", Some(name)) => Some(Resource::parse(name).ok_or_else(|| bad(format!("Unknown resource {name}.")))?),
            _ => None,
        };
        Ok(Recorded { dice: dice.unwrap_or_default(), steals: steal.into_iter().collect(), choices: Default::default() })
    }

    /// Plays every event through the same checks as live actions. The first
    /// event that does not fit stops the replay, so a replay that ends proves
    /// the record complete.
    pub fn replay(&self) -> Result<Game> {
        let mut game = self.start()?;
        for (index, event) in self.events.iter().enumerate() {
            let mut chance = Self::chance_of(event)?;
            game.apply_json(event.seat, &event.action, &event.payload, &mut chance)
                .map_err(|e| bad(format!("Event {index} ({}) was refused: {e}", event.action)))?;
            if !chance.is_used_up() {
                return Err(bad(format!("Event {index} records dice that were never rolled.")));
            }
        }
        game.take_events();
        Ok(game)
    }
}
