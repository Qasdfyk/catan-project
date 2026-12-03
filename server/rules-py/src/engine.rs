//! What difftest_cpp.py needs to run the Rust rules against the C++ rules of
//! catan-analysis-engine: games that start and play inside Rust (a seeded
//! random player, dice and steals from the same seed), the record header the
//! C++ engine starts from, and the state and legal moves written the way the
//! engine's `snapshot()` and `legal()` write them, with its numbers for
//! corners, sides and hexes.
//!
//! Python only steers and compares, so a step costs microseconds of Rust
//! instead of milliseconds of game.py, and a run covers thousands of games.

use std::collections::HashMap;
use std::sync::OnceLock;

use catan_rules::chance::Random;
use catan_rules::game::Cards;
use catan_rules::record::{FORMAT, VERSION};
use catan_rules::state::SettingsDoc;
use catan_rules::topology::{Hex, TOPOLOGY};
use catan_rules::types::{BuildingType, DevCard, Phase, TRADABLE};
use catan_rules::{Action, Game, Result, RuleError};
use rand::Rng;
use rand::rngs::StdRng;
use rand::seq::{IndexedRandom, SliceRandom};
use serde_json::{Value, json};

const DEV_CARDS: [DevCard; 5] = [DevCard::Knight, DevCard::VictoryPoint, DevCard::RoadBuilding, DevCard::YearOfPlenty, DevCard::Monopoly];

/// The engine's number of every corner, side and hex, given once by the test.
pub struct EngineIndices {
    pub nodes: Vec<i64>,
    pub edges: Vec<i64>,
    pub hexes: HashMap<Hex, i64>,
}

pub static ENGINE: OnceLock<EngineIndices> = OnceLock::new();

fn indices() -> &'static EngineIndices {
    ENGINE.get().expect("set_engine_indices first")
}

fn nodes(list: impl IntoIterator<Item = usize>) -> Vec<i64> {
    let mut out: Vec<i64> = list.into_iter().map(|n| indices().nodes[n]).collect();
    out.sort_unstable();
    out
}

fn edges(list: impl IntoIterator<Item = usize>) -> Vec<i64> {
    let mut out: Vec<i64> = list.into_iter().map(|e| indices().edges[e]).collect();
    out.sort_unstable();
    out
}

fn hex(h: Hex) -> i64 {
    indices().hexes[&h]
}

fn count(cards: &[DevCard]) -> Vec<usize> {
    DEV_CARDS.iter().map(|c| cards.iter().filter(|x| *x == c).count()).collect()
}

fn phase(p: Phase) -> Value {
    serde_json::to_value(p).expect("phases serialize")
}

/// The state in the form of the engine's snapshot (tools/difftest.py, Bridge.snapshot).
pub fn snapshot(game: &Game) -> Value {
    let players: Vec<Value> = game
        .players
        .iter()
        .map(|p| {
            let mine =
                |kind| (0..game.buildings.len()).filter(move |&n| game.buildings[n].is_some_and(|b| b.owner == p.color && b.kind == kind));
            json!({
                "resources": p.resources,
                "points": p.victory_points,
                "hidden_points": p.hidden_points(),
                "dev_cards": count(&p.dev_cards),
                "new_dev_cards": count(&p.new_dev_cards),
                "knights": p.knights_played,
                "settlements": nodes(mine(BuildingType::Settlement)),
                "cities": nodes(mine(BuildingType::City)),
                "roads": edges((0..game.roads.len()).filter(|&e| game.roads[e] == Some(p.color))),
            })
        })
        .collect();
    let seat = |c| game.seat_of(c);
    let sorted_seats = |colors: &[_]| {
        let mut seats: Vec<usize> = colors.iter().map(|&c| seat(c)).collect();
        seats.sort_unstable();
        seats
    };
    let offer = game.trade_offer.as_ref().map(|o| {
        json!({
            "proposer": seat(o.proposer),
            "give": o.give,
            "get": o.get,
            "accepted": sorted_seats(&o.accepted),
            "declined": sorted_seats(&o.declined),
        })
    });
    let pending: Vec<Option<i64>> =
        game.players.iter().map(|p| game.pending_discards.iter().find(|(c, _)| *c == p.color).map(|(_, n)| *n)).collect();
    let road_lengths: Vec<i64> =
        game.players.iter().map(|p| game.road_lengths.iter().find(|(c, _)| *c == p.color).map_or(0, |(_, n)| *n)).collect();
    let deck: Vec<&str> = game.dev_deck.iter().rev().map(|c| c.name()).collect();
    json!({
        "players": players,
        "current": game.current,
        "turn": game.turn_number,
        "phase": phase(game.phase),
        "dice_roll": game.dice_roll,
        "roll_counts": game.roll_counts,
        "setup_queue": game.setup_queue,
        "setup_waiting_for_road": game.setup_waiting_for_road,
        "setup_last_node": game.setup_last_vertex.map(|n| indices().nodes[n]),
        "robber": game.robber.map(hex),
        "pending_discards": pending,
        "return_phase": phase(game.return_phase),
        "free_roads_left": game.free_roads_left,
        "offer": offer,
        "dev_deck": deck,
        "dev_card_played": game.dev_card_played,
        "largest_army": game.largest_army_holder.map(seat),
        "longest_road": game.longest_road_holder.map(seat),
        "road_lengths": road_lengths,
        "game_over": game.is_game_over,
        "winner": game.winner,
    })
}

/// The legal moves of one seat in the form of the engine's `legal(seat)`.
pub fn legal(game: &Game, seat: usize) -> Value {
    let robbing = !game.is_game_over && game.current == seat && game.phase == Phase::Steal;
    let mut robber_hexes: Vec<i64> = game.legal_robber_hexes(seat).into_iter().map(hex).collect();
    robber_hexes.sort_unstable();
    let mut victims = if robbing { game.steal_victims(seat) } else { vec![] };
    victims.sort_unstable();
    let mut playable = game.playable_dev_cards(seat);
    playable.sort_by_key(|c| DEV_CARDS.iter().position(|d| d == c));
    playable.dedup();
    json!({
        "settlements": nodes(game.legal_settlements(seat)),
        "roads": edges(game.legal_roads(seat)),
        "cities": nodes(game.legal_cities(seat)),
        "robber_hexes": robber_hexes,
        "steal_victims": victims,
        "playable_dev_cards": playable.iter().map(|c| c.name()).collect::<Vec<_>>(),
        "can_buy_dev_card": game.can_buy_dev_card(seat),
    })
}

/// The header of a record of this game, enough for the engine to start it
/// (server/app/src/records.rs writes the full one).
pub fn record_header(game: &Game) -> Value {
    let state = game.to_doc();
    let players: Vec<Value> =
        game.players.iter().enumerate().map(|(seat, p)| json!({ "seat": seat, "name": p.name, "color": p.color })).collect();
    let deck: Vec<_> = game.dev_deck.iter().rev().collect();
    json!({
        "format": FORMAT,
        "version": VERSION,
        "settings": SettingsDoc::from(game.settings.clone()),
        "first_seat": game.setup_queue[0],
        "players": players,
        "board": { "tiles": state.board_tiles, "ports": state.ports, "robber": state.robber_hex },
        "dev_deck": { "cards": deck, "visible_to": [] },
        "events": [],
    })
}

/// What the test needs to aim its random probes near legal arguments.
pub fn probe_info(game: &Game) -> Value {
    let corner = |n: usize| json!({ "hex": TOPOLOGY.nodes[n].hex, "direction": TOPOLOGY.nodes[n].direction });
    json!({
        "current": game.current,
        "phase": phase(game.phase),
        "players": game.players.len(),
        "pending": game.pending_discards.iter().map(|(c, n)| (game.seat_of(*c), *n)).collect::<Vec<_>>(),
        "resources": game.players.iter().map(|p| p.resources).collect::<Vec<_>>(),
        "buildings": (0..game.buildings.len()).filter(|&n| game.buildings[n].is_some()).map(corner).collect::<Vec<_>>(),
        "robber": game.robber,
        "game_over": game.is_game_over,
    })
}

fn pick<T: Copy>(rng: &mut StdRng, options: &[T]) -> Result<T> {
    options.choose(rng).copied().ok_or_else(|| RuleError::Record("The random player has nothing to choose from.".into()))
}

/// One random legal action, preferring ones that score: the random player of
/// backend/app/services/random_player.py, move for move.
pub fn random_step(game: &mut Game, rng: &mut StdRng) -> Result<()> {
    fn act(game: &mut Game, rng: &mut StdRng, seat: usize, action: Action) -> Result<()> {
        game.apply(seat, &action, &mut Random(rng))
    }

    if game.phase == Phase::Discard {
        let (color, required) = game.pending_discards[0];
        let seat = game.seat_of(color);
        let mut pool: Vec<usize> = (0..5).flat_map(|r| std::iter::repeat_n(r, game.players[seat].resources[r].max(0) as usize)).collect();
        pool.shuffle(rng);
        let mut cards: Cards = [0; 6];
        for &r in pool.iter().take(required.max(0) as usize) {
            cards[r] += 1;
        }
        return act(game, rng, seat, Action::Discard(cards));
    }

    let seat = game.current;
    if matches!(game.phase, Phase::RollDice | Phase::MainPhase) {
        let playable = game.playable_dev_cards(seat);
        if !playable.is_empty() && rng.random::<f64>() >= 0.5 {
            let card = pick(rng, &playable)?;
            let action = match card {
                DevCard::Knight => Some(Action::PlayKnight),
                DevCard::RoadBuilding => Some(Action::PlayRoadBuilding),
                DevCard::Monopoly => Some(Action::PlayMonopoly(pick(rng, &TRADABLE)?)),
                _ => {
                    let available: Vec<_> = TRADABLE.into_iter().filter(|&r| game.bank_count(r) >= 2).collect();
                    available.choose(rng).map(|&first| Action::PlayYearOfPlenty(first, first))
                }
            };
            if let Some(action) = action {
                return act(game, rng, seat, action);
            }
        }
    }

    match game.phase {
        Phase::RollDice => act(game, rng, seat, Action::RollDice),
        Phase::MoveRobber => {
            let to = pick(rng, &game.legal_robber_hexes(seat))?;
            act(game, rng, seat, Action::MoveRobber(to))
        }
        Phase::Steal => {
            let victim = pick(rng, &game.steal_victims(seat))?;
            act(game, rng, seat, Action::Steal(victim))
        }
        Phase::RoadBuilding => {
            let road = pick(rng, &game.legal_roads(seat))?;
            act(game, rng, seat, Action::BuildRoad(Some(road)))
        }
        Phase::Setup if game.setup_waiting_for_road => {
            let road = pick(rng, &game.legal_roads(seat))?;
            act(game, rng, seat, Action::BuildRoad(Some(road)))
        }
        Phase::Setup => {
            let node = pick(rng, &game.legal_settlements(seat))?;
            act(game, rng, seat, Action::BuildSettlement(Some(node)))
        }
        Phase::MainPhase | Phase::Discard => main_phase(game, rng, seat),
    }
}

fn main_phase(game: &mut Game, rng: &mut StdRng, seat: usize) -> Result<()> {
    fn act(game: &mut Game, rng: &mut StdRng, seat: usize, action: Action) -> Result<()> {
        game.apply(seat, &action, &mut Random(rng))
    }

    if rng.random::<f64>() < 0.1 {
        let mine: Vec<usize> = (0..5).filter(|&r| game.players[seat].resources[r] > 0).collect();
        let others: Vec<usize> = (0..game.players.len()).filter(|&s| s != seat).collect();
        let partner = pick(rng, &others)?;
        let theirs: Vec<usize> = (0..5).filter(|&r| game.players[partner].resources[r] > 0 && !mine.contains(&r)).collect();
        if !mine.is_empty() && !theirs.is_empty() {
            let (mut give, mut get): (Cards, Cards) = ([0; 6], [0; 6]);
            give[pick(rng, &mine)?] = 1;
            get[pick(rng, &theirs)?] = 1;
            act(game, rng, seat, Action::OfferTrade(give, get))?;
            act(game, rng, partner, Action::RespondTrade(true))?;
            return act(game, rng, seat, Action::ConfirmTrade(partner));
        }
    }
    if game.can_buy_dev_card(seat) && rng.random::<f64>() < 0.5 {
        return act(game, rng, seat, Action::BuyDevCard);
    }
    let cities = game.legal_cities(seat);
    if !cities.is_empty() {
        let node = pick(rng, &cities)?;
        return act(game, rng, seat, Action::UpgradeCity(Some(node)));
    }
    let settlements = game.legal_settlements(seat);
    if !settlements.is_empty() {
        let node = pick(rng, &settlements)?;
        return act(game, rng, seat, Action::BuildSettlement(Some(node)));
    }
    let roads = game.legal_roads(seat);
    if !roads.is_empty() && rng.random::<f64>() < 0.7 {
        let edge = pick(rng, &roads)?;
        return act(game, rng, seat, Action::BuildRoad(Some(edge)));
    }
    for give in TRADABLE {
        let wanted: Vec<_> = TRADABLE.into_iter().filter(|&r| r != give && game.bank_count(r) > 0).collect();
        if !wanted.is_empty() && give.card().is_some_and(|slot| game.players[seat].resources[slot] >= game.trade_rate(seat, give)) {
            let get = pick(rng, &wanted)?;
            return act(game, rng, seat, Action::TradeWithBank(give, get));
        }
    }
    act(game, rng, seat, Action::EndTurn)
}
