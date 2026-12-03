//! Settings from the environment, with the names and defaults of
//! backend/app/core/config.py, so scripts/dev.sh and docker-compose start
//! either server the same way.

use std::env;
use std::path::PathBuf;

#[derive(Debug, Clone)]
pub struct Config {
    pub redis_url: String,
    /// Shared with the Go gateway; protects the /internal endpoints.
    pub internal_api_key: String,
    /// Room events kept in the stream; a gateway that falls further behind resyncs its clients.
    pub events_stream_maxlen: usize,
    /// Finished games, one gzipped JSON record each (docs/game-record.md).
    pub records_dir: PathBuf,
    /// Anonymous copies of the games every person agreed to share (docs/human-records.md).
    pub human_records_dir: PathBuf,
    /// Requests worked on at once (admission.rs); 0 turns the cap off.
    pub max_in_flight: usize,
    /// How long a request over the cap waits for a slot before it gets 503.
    pub admission_wait_ms: u64,
    pub host: String,
    pub port: u16,
    /// Lets the integration tests fix the clock, the dice and the disk (hooks.rs). Never in production.
    pub test_hooks: bool,
}

fn var(name: &str, default: &str) -> String {
    env::var(name).unwrap_or_else(|_| default.to_string())
}

fn number<T: std::str::FromStr>(name: &str, default: T) -> Result<T, String> {
    match env::var(name) {
        Ok(text) => text.parse().map_err(|_| format!("{name} must be a number, not {text:?}")),
        Err(_) => Ok(default),
    }
}

impl Config {
    pub fn from_env() -> Result<Config, String> {
        Ok(Config {
            redis_url: var("REDIS_URL", "redis://localhost:6379/0"),
            internal_api_key: var("INTERNAL_API_KEY", "dev-internal-key"),
            events_stream_maxlen: number("EVENTS_STREAM_MAXLEN", 10_000)?,
            records_dir: var("RECORDS_DIR", "records").into(),
            human_records_dir: var("HUMAN_RECORDS_DIR", "records-human").into(),
            max_in_flight: number("MAX_IN_FLIGHT", 256)?,
            admission_wait_ms: number("ADMISSION_WAIT_MS", 1000)?,
            host: var("HOST", "127.0.0.1"),
            port: number("PORT", 8000)?,
            test_hooks: env::var("CATAN_TEST_HOOKS").is_ok_and(|v| v == "1"),
        })
    }
}
