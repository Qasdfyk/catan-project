//! A random but legal player, for self-play tests and benchmarks. It
//! prefers moves that score, so its games reach a winner (random_player.py
//! does the same for game.py).

use rand::Rng;
use rand::seq::IndexedRandom;

use crate::actions::Action;
use crate::chance::Chance;
use crate::error::Result;
use crate::game::Game;
use crate::types::{DevCard, Phase, Resource, TRADABLE};

/// Plays one legal action for whoever has to act.
pub fn play_step(game: &mut Game, rng: &mut impl Rng, chance: &mut dyn Chance) -> Result<()> {
    if game.phase == Phase::Discard {
        let (color, required) = game.pending_discards[0];
        let seat = game.seat_of(color);
        let mut pool: Vec<usize> = (0..5).flat_map(|s| std::iter::repeat_n(s, game.players[seat].resources[s] as usize)).collect();
        let mut cards = [0; 6];
        for _ in 0..required {
            let i = rng.random_range(0..pool.len());
            cards[pool.swap_remove(i)] += 1;
        }
        return game.apply(seat, &Action::Discard(cards), chance);
    }

    let seat = game.current;
    let playable = game.playable_dev_cards(seat);
    if !playable.is_empty() && rng.random_bool(0.5) {
        let action = match *playable.choose(rng).expect("not empty") {
            DevCard::Knight => Action::PlayKnight,
            DevCard::RoadBuilding => Action::PlayRoadBuilding,
            DevCard::Monopoly => Action::PlayMonopoly(*TRADABLE.choose(rng).expect("five")),
            _ => {
                let available: Vec<Resource> = TRADABLE.into_iter().filter(|&r| game.bank_count(r) >= 2).collect();
                match available.choose(rng) {
                    Some(&r) => Action::PlayYearOfPlenty(r, r),
                    None => Action::EndTurn,
                }
            }
        };
        if action != Action::EndTurn || game.phase == Phase::MainPhase {
            return game.apply(seat, &action, chance);
        }
    }

    let action = match game.phase {
        Phase::RollDice => Action::RollDice,
        Phase::MoveRobber => Action::MoveRobber(*game.legal_robber_hexes(seat).choose(rng).expect("the robber can always move")),
        Phase::Steal => Action::Steal(*game.steal_victims(seat).choose(rng).expect("a victim")),
        Phase::RoadBuilding => Action::BuildRoad(game.legal_roads(seat).choose(rng).copied()),
        Phase::Setup if game.setup_waiting_for_road => Action::BuildRoad(game.legal_roads(seat).choose(rng).copied()),
        Phase::Setup => Action::BuildSettlement(game.legal_settlements(seat).choose(rng).copied()),
        _ => main_phase(game, seat, rng),
    };
    game.apply(seat, &action, chance)
}

fn main_phase(game: &Game, seat: usize, rng: &mut impl Rng) -> Action {
    if game.can_buy_dev_card(seat) && rng.random_bool(0.5) {
        return Action::BuyDevCard;
    }
    if let Some(&n) = game.legal_cities(seat).choose(rng) {
        return Action::UpgradeCity(Some(n));
    }
    if let Some(&n) = game.legal_settlements(seat).choose(rng) {
        return Action::BuildSettlement(Some(n));
    }
    let roads = game.legal_roads(seat);
    if !roads.is_empty() && rng.random_bool(0.7) {
        return Action::BuildRoad(roads.choose(rng).copied());
    }
    for give in TRADABLE {
        let wanted: Vec<Resource> = TRADABLE.into_iter().filter(|&r| r != give && game.bank_count(r) > 0).collect();
        if !wanted.is_empty() && game.players[seat].resources[give.card().expect("tradable")] >= game.trade_rate(seat, give) {
            return Action::TradeWithBank(give, *wanted.choose(rng).expect("not empty"));
        }
    }
    Action::EndTurn
}
