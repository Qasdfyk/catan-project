//! Whole random games in Rust alone: they must end with a winner, keep every
//! invariant after every action, and survive a trip through JSON at every step,
//! as a server reloads the state for every action.

use catan_rules::chance::Random;
use catan_rules::player::play_step;
use catan_rules::types::Phase;
use catan_rules::{Game, Settings};
use rand::SeedableRng;
use rand::rngs::StdRng;

fn check_invariants(game: &Game) {
    for p in &game.players {
        assert!(p.resources.iter().all(|&n| n >= 0), "{p:?}");
        let mine: Vec<_> = game.building_order.iter().filter_map(|&n| game.buildings[n]).filter(|b| b.owner == p.color).collect();
        let mut points: i64 = mine.iter().map(|b| if b.kind == catan_rules::types::BuildingType::City { 2 } else { 1 }).sum();
        points += 2 * i64::from(game.longest_road_holder == Some(p.color)) + 2 * i64::from(game.largest_army_holder == Some(p.color));
        assert_eq!(p.victory_points, points);
    }
    for slot in 0..5 {
        assert!(game.players.iter().map(|p| p.resources[slot]).sum::<i64>() <= 19);
    }
}

#[test]
fn random_games_reach_a_winner_through_json() {
    for seed in 0..40 {
        let mut rng = StdRng::seed_from_u64(seed);
        let players = ["Ann", "Bob", "Cid", "Dee"];
        let n = 2 + (seed as usize % 3);
        let settings = Settings { friendly_robber: seed % 2 == 0, discard_limit: 7 + (seed as i64 % 3), ..Settings::default() };
        let mut game = Game::create(&players[..n], settings, seed as usize % n, &mut rng).unwrap();
        let mut chance = Random(StdRng::seed_from_u64(seed + 1000));
        let mut steps = 0;
        while !game.is_game_over {
            play_step(&mut game, &mut rng, &mut chance).unwrap_or_else(|e| panic!("seed {seed}, step {steps}: {e}"));
            check_invariants(&game);
            game = Game::from_json(&game.to_json()).unwrap();
            steps += 1;
            assert!(steps < 40_000, "seed {seed} does not end");
        }
        assert!(game.winner.is_some());
        assert_ne!(game.phase, Phase::Setup);
    }
}

#[test]
fn every_turn_can_time_out() {
    for seed in 0..10 {
        let mut rng = StdRng::seed_from_u64(seed);
        let mut game = Game::create(&["Ann", "Bob", "Cid"], Settings::default(), 0, &mut rng).unwrap();
        let mut auto = Random(StdRng::seed_from_u64(seed));
        let mut chance = Random(StdRng::seed_from_u64(seed + 1));
        for turn in 0..300 {
            game.auto_finish_turn(&mut auto, &mut chance).unwrap();
            assert_eq!(game.turn_number, turn + 1);
            assert!(game.take_events().iter().all(|e| e.auto));
        }
        assert_eq!(game.phase, Phase::RollDice);
        assert!(game.players.iter().all(|p| game.road_order.iter().filter(|&&e| game.roads[e] == Some(p.color)).count() == 2));
    }
}
