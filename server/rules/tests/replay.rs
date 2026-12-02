//! A game played in Rust, written as a game record, replays to the same game.

use catan_rules::chance::Random;
use catan_rules::player::play_step;
use catan_rules::record::RecordDoc;
use catan_rules::{Game, Settings};
use rand::SeedableRng;
use rand::rngs::StdRng;
use serde_json::json;

#[test]
fn a_recorded_game_replays_to_the_same_state() {
    for seed in 0..10 {
        let mut rng = StdRng::seed_from_u64(seed);
        let mut game = Game::create(&["Ann", "Bob", "Cid"], Settings::default(), 1, &mut rng).unwrap();
        let start = game.to_doc();
        let header = json!({
            "format": "catan-game-record",
            "version": 1,
            "settings": start.settings,
            "first_seat": 1,
            "players": game.players.iter().enumerate().map(|(seat, p)| json!({"seat": seat, "name": p.name, "color": p.color})).collect::<Vec<_>>(),
            "board": {"tiles": start.board_tiles, "ports": start.ports, "robber": start.robber_hex},
            "dev_deck": {"cards": game.dev_deck.iter().rev().collect::<Vec<_>>()},
        });
        let mut chance = Random(StdRng::seed_from_u64(seed));
        let mut events = vec![];
        while !game.is_game_over {
            play_step(&mut game, &mut rng, &mut chance).unwrap();
            events.extend(game.take_events());
        }
        let mut record = header;
        record["events"] = serde_json::to_value(&events).unwrap();
        let record: RecordDoc = serde_json::from_value(record).unwrap();

        let mut replayed = record.replay().unwrap().to_doc();
        let mut played = game.to_doc();
        for p in played.players.iter_mut().chain(replayed.players.iter_mut()) {
            p.id.clear();
        }
        assert_eq!(replayed, played, "seed {seed}");

        // A record whose dice were changed no longer fits the rules
        let mut broken = record.clone();
        let roll = broken.events.iter_mut().find(|e| e.action == "roll_dice").unwrap();
        roll.outcome = Some(json!({"dice": [7, 1]}));
        assert!(broken.replay().unwrap_err().to_string().contains("impossible die 7"));
    }
}
