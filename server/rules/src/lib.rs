//! The rules of the platform's game, in Rust.
//!
//! The same game as `backend/app/models/game.py`: the same checks in the same
//! order, the same messages, the same JSON state and the same game-record
//! events. `difftest.py` plays both implementations side by side and stops at
//! the first difference.
//!
//! ```
//! use catan_rules::{Game, Settings, chance::Random};
//! use rand::{SeedableRng, rngs::StdRng};
//!
//! let mut dice = Random(StdRng::seed_from_u64(7));
//! let mut game = Game::create(&["Ann", "Bob"], Settings::default(), 0, &mut dice.0).unwrap();
//! let corner = game.legal_settlements(0)[0];
//! game.apply(0, &catan_rules::Action::BuildSettlement(Some(corner)), &mut dice).unwrap();
//! assert_eq!(game.take_events()[0].action, "build_settlement");
//! ```

pub mod actions;
pub mod board;
pub mod chance;
pub mod error;
pub mod game;
pub mod player;
pub mod record;
pub mod state;
pub mod topology;
pub mod types;
pub mod views;

pub use actions::Action;
pub use error::{Result, RuleError};
pub use game::{Game, Settings};
