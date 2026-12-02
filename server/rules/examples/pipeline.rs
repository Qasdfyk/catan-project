//! What the server does for one action, without Redis: load the saved state,
//! apply the action, save the state, and build the views it sends (public, and
//! private for every seat). Replays every event of the given game records.
//! bench_pipeline.py does the same with game.py on the same records.
//!
//!   cargo run --release --example pipeline -- ~/dev/catan/records/levels2

use std::time::Instant;

use catan_rules::Game;
use catan_rules::record::RecordDoc;

fn main() {
    let dirs: Vec<String> = std::env::args().skip(1).collect();
    let mut records = Vec::new();
    for dir in &dirs {
        let mut paths: Vec<_> = std::fs::read_dir(dir).expect("a directory").map(|e| e.expect("an entry").path()).collect();
        paths.sort();
        for path in paths.into_iter().filter(|p| p.extension().is_some_and(|e| e == "json")) {
            let text = std::fs::read_to_string(&path).expect("readable");
            records.push(serde_json::from_str::<RecordDoc>(&text).unwrap_or_else(|e| panic!("{}: {e}", path.display())));
        }
    }

    let mut actions = 0u64;
    let mut bytes = 0usize;
    // Time spent in each stage: load, apply, save, views
    let mut stages = [0f64; 4];
    let started = Instant::now();
    for record in &records {
        let mut state = record.start().expect("a valid record").to_json();
        for event in &record.events {
            let t0 = Instant::now();
            let mut game = Game::from_json(&state).expect("our own state");
            let t1 = Instant::now();
            let mut chance = RecordDoc::chance_of(event).expect("valid outcome");
            game.apply_json(event.seat, &event.action, &event.payload, &mut chance).expect("a recorded action");
            let t2 = Instant::now();
            state = game.to_json();
            let t3 = Instant::now();
            let events = serde_json::to_string(&game.take_events()).expect("events");
            let public = serde_json::to_string(&game.public_view()).expect("views");
            let private: usize = (0..game.players.len()).map(|s| serde_json::to_string(&game.private_view(s)).expect("views").len()).sum();
            let t4 = Instant::now();
            for (stage, (a, b)) in stages.iter_mut().zip([(t0, t1), (t1, t2), (t2, t3), (t3, t4)]) {
                *stage += (b - a).as_secs_f64();
            }
            bytes += events.len() + public.len() + private;
            actions += 1;
        }
    }
    let seconds = started.elapsed().as_secs_f64();
    println!(
        "rust: {} games, {actions} actions, {:.1} us per action, {:.0} actions/s on one core ({bytes} bytes of output)",
        records.len(),
        seconds * 1e6 / actions as f64,
        actions as f64 / seconds
    );
    for (name, t) in ["load", "apply", "save", "views"].iter().zip(stages) {
        println!("  {name:6} {:7.1} us", t * 1e6 / actions as f64);
    }
}
