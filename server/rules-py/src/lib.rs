//! `catan_rules`, a Python module over the Rust rules, for `difftest.py`.
//!
//! Everything crosses the boundary as JSON text: the test compares JSON
//! anyway, and it keeps this layer thin enough that a bug here cannot hide a
//! bug in the rules.

use catan_rules::chance::{Choice, Random, Recorded};
use catan_rules::state::SettingsDoc;
use catan_rules::topology::{Hex, TOPOLOGY};
use catan_rules::types::{Resource, TRADABLE};
use catan_rules::{Game, RuleError};
use pyo3::exceptions::PyValueError;
use pyo3::prelude::*;
use rand::SeedableRng;
use rand::rngs::StdRng;
use serde_json::Value;

fn refused(e: RuleError) -> PyErr {
    PyValueError::new_err(e.to_string())
}

fn bad(message: String) -> PyErr {
    PyValueError::new_err(message)
}

fn recorded(dice: Vec<i64>, steals: Vec<String>) -> PyResult<Recorded> {
    let steals = steals.iter().map(|s| Resource::parse(s).ok_or_else(|| bad(format!("unknown resource {s}")))).collect::<PyResult<_>>()?;
    Ok(Recorded { dice: dice.into(), steals, choices: Default::default() })
}

fn hex(v: &Value) -> PyResult<Hex> {
    serde_json::from_value(v.clone()).map_err(|e| bad(e.to_string()))
}

fn corner(v: &Value) -> PyResult<(Hex, u8)> {
    let direction = v["direction"].as_u64().ok_or_else(|| bad(format!("no direction in {v}")))?;
    Ok((hex(&v["hex"])?, direction as u8))
}

/// One choice of an automatic turn, from `{"kind": ..., "value": ...}`.
fn choice(v: &Value) -> PyResult<Choice> {
    let value = &v["value"];
    let missing = || bad(format!("not on the board: {v}"));
    Ok(match v["kind"].as_str() {
        Some("settlement") => {
            let (h, d) = corner(value)?;
            Choice::Settlement(TOPOLOGY.node(h, d).ok_or_else(missing)?)
        }
        Some("road") => {
            let (h, d) = corner(value)?;
            Choice::Road(TOPOLOGY.edge(h, d).ok_or_else(missing)?)
        }
        Some("robber") => Choice::Robber(hex(value)?),
        Some("victim") => Choice::Victim(value.as_u64().ok_or_else(missing)? as usize),
        Some("discard") => {
            let mut hand = [0; 5];
            for (i, r) in TRADABLE.iter().enumerate() {
                hand[i] = value.get(r.name()).and_then(Value::as_i64).unwrap_or(0);
            }
            Choice::Discard(hand)
        }
        _ => return Err(bad(format!("unknown choice {v}"))),
    })
}

mod engine;

#[pyclass(name = "Game")]
struct PyGame {
    game: Game,
    /// Dice, steals and the random player's choices, for games made by `create`.
    rng: Option<StdRng>,
}

impl PyGame {
    fn seeded(&mut self) -> PyResult<(&mut Game, &mut StdRng)> {
        match &mut self.rng {
            Some(rng) => Ok((&mut self.game, rng)),
            None => Err(bad("Only a game made by create has its own luck.".into())),
        }
    }
}

#[pymethods]
impl PyGame {
    #[staticmethod]
    fn from_json(json: &str) -> PyResult<PyGame> {
        Game::from_json(json).map(|game| PyGame { game, rng: None }).map_err(refused)
    }

    fn to_json(&self) -> String {
        self.game.to_json()
    }

    /// Applies a client's action. `dice` and `steals` are what chance decided,
    /// taken from the event Python recorded for the same action.
    #[pyo3(signature = (seat, action, payload, dice = vec![], steals = vec![]))]
    fn apply(&mut self, seat: usize, action: &str, payload: &str, dice: Vec<i64>, steals: Vec<String>) -> PyResult<()> {
        let payload: Value = serde_json::from_str(payload).map_err(|e| bad(e.to_string()))?;
        let mut chance = recorded(dice, steals)?;
        self.game.apply_json(seat, action, &payload, &mut chance).map_err(refused)?;
        if !chance.is_used_up() {
            return Err(bad("Records dice or a steal that never happened.".into()));
        }
        Ok(())
    }

    /// Plays the turn of whoever ran out of time, with the choices Python made.
    #[pyo3(signature = (choices, dice = vec![], steals = vec![]))]
    fn auto_finish_turn(&mut self, choices: &str, dice: Vec<i64>, steals: Vec<String>) -> PyResult<()> {
        let choices: Vec<Value> = serde_json::from_str(choices).map_err(|e| bad(e.to_string()))?;
        let mut auto = recorded(vec![], vec![])?;
        auto.choices = choices.iter().map(choice).collect::<PyResult<_>>()?;
        let mut chance = recorded(dice, steals)?;
        self.game.auto_finish_turn(&mut auto, &mut chance).map_err(refused)?;
        if !auto.is_used_up() || !chance.is_used_up() {
            return Err(bad("Recorded choices were left over.".into()));
        }
        Ok(())
    }

    fn take_events(&mut self) -> String {
        serde_json::to_string(&self.game.take_events()).expect("events serialize")
    }

    fn public_view(&self) -> String {
        serde_json::to_string(&self.game.public_view()).expect("views serialize")
    }

    fn private_view(&self, seat: usize) -> String {
        serde_json::to_string(&self.game.private_view(seat)).expect("views serialize")
    }

    /// A new game whose luck comes from `seed`: the board, the deck, and later
    /// the dice, the steals and the random player (difftest_cpp.py).
    #[staticmethod]
    fn create(names: Vec<String>, settings: &str, first_seat: usize, seed: u64) -> PyResult<PyGame> {
        let settings: SettingsDoc = serde_json::from_str(settings).map_err(|e| bad(e.to_string()))?;
        let mut rng = StdRng::seed_from_u64(seed);
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        let game = Game::create(&names, settings.into(), first_seat, &mut rng).map_err(refused)?;
        Ok(PyGame { game, rng: Some(rng) })
    }

    /// Applies an action with dice and steals from the game's seed.
    fn apply_random(&mut self, seat: usize, action: &str, payload: &str) -> PyResult<()> {
        let payload: Value = serde_json::from_str(payload).map_err(|e| bad(e.to_string()))?;
        let (game, rng) = self.seeded()?;
        game.apply_json(seat, action, &payload, &mut Random(rng)).map_err(refused)
    }

    /// One move of the random player.
    fn random_step(&mut self) -> PyResult<()> {
        let (game, rng) = self.seeded()?;
        engine::random_step(game, rng).map_err(refused)
    }

    fn record_header(&self) -> String {
        engine::record_header(&self.game).to_string()
    }

    fn engine_snapshot(&self) -> String {
        engine::snapshot(&self.game).to_string()
    }

    fn engine_legal(&self, seat: usize) -> String {
        engine::legal(&self.game, seat).to_string()
    }

    fn probe_info(&self) -> String {
        engine::probe_info(&self.game).to_string()
    }

    /// Edits a hand outside the rules, as the test does to empty the bank.
    fn set_resources(&mut self, seat: usize, hand: [i64; 5]) {
        self.game.players[seat].resources = hand;
    }
}

/// The corners of the 9 port slots, in the order ports are dealt to them.
#[pyfunction]
fn port_slots() -> String {
    let slots: Vec<Vec<Value>> = catan_rules::board::port_slots()
        .iter()
        .map(|pair| {
            pair.iter().map(|&n| serde_json::json!({"hex": TOPOLOGY.nodes[n].hex, "direction": TOPOLOGY.nodes[n].direction})).collect()
        })
        .collect();
    serde_json::to_string(&slots).expect("slots serialize")
}

/// Every corner, side and hex as (q, r, direction) or (q, r), in this crate's order.
#[pyfunction]
fn topology() -> String {
    let named = |list: &[catan_rules::topology::Corner]| list.iter().map(|c| (c.hex.q, c.hex.r, c.direction)).collect::<Vec<_>>();
    let hexes: Vec<(i64, i64)> = TOPOLOGY.hexes.iter().map(|h| (h.q, h.r)).collect();
    serde_json::json!({ "nodes": named(&TOPOLOGY.nodes), "edges": named(&TOPOLOGY.edges), "hexes": hexes }).to_string()
}

/// The C++ engine's number of each corner and side (in this crate's order) and of each hex.
#[pyfunction]
fn set_engine_indices(nodes: Vec<i64>, edges: Vec<i64>, hexes: Vec<(i64, i64, i64)>) -> PyResult<()> {
    let hexes = hexes.into_iter().map(|(q, r, index)| (Hex::new(q, r, -q - r), index)).collect();
    engine::ENGINE.set(engine::EngineIndices { nodes, edges, hexes }).map_err(|_| bad("The engine's numbers are already set.".into()))
}

#[pymodule]
#[pyo3(name = "catan_rules")]
fn init_module(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_class::<PyGame>()?;
    m.add_function(wrap_pyfunction!(port_slots, m)?)?;
    m.add_function(wrap_pyfunction!(topology, m)?)?;
    m.add_function(wrap_pyfunction!(set_engine_indices, m)?)?;
    Ok(())
}
