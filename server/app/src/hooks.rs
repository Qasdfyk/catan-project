//! Test hooks. The integration tests in backend/tests/integration run against
//! both servers; against the Python one they swap functions inside the
//! process (the clock, who starts, the dice, a disk that fails). This server
//! runs in its own process, so with `CATAN_TEST_HOOKS=1` it reads the same
//! choices from Redis keys the tests write:
//!
//! | Key | Effect |
//! | --- | --- |
//! | `test:hooks:clock` | the time the room clock shows, in epoch seconds |
//! | `test:hooks:first_seat` | who plays first; each draw appends the seat count to `test:hooks:first_seat:asked` |
//! | `test:hooks:dice` | a list of die faces used before random ones |
//! | `test:hooks:broken_disk` | a set of stores (`records`, `human`) whose saves fail |
//! | `test:hooks:saves:<store>` | counts the saves each store tries |
//!
//! Without the variable none of these keys is ever read.

use rand::Rng;
use redis::AsyncCommands;
use redis::aio::ConnectionManager;

use crate::error::Result;

#[derive(Clone)]
pub struct Hooks {
    redis: Option<ConnectionManager>,
}

pub fn system_time() -> f64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0.0, |d| d.as_secs_f64())
}

impl Hooks {
    pub fn off() -> Hooks {
        Hooks { redis: None }
    }

    pub fn on(redis: ConnectionManager) -> Hooks {
        Hooks { redis: Some(redis) }
    }

    /// The room clock: deadlines are set and checked against it.
    pub async fn now(&self) -> Result<f64> {
        if let Some(mut redis) = self.redis.clone()
            && let Some(now) = redis.get::<_, Option<f64>>("test:hooks:clock").await?
        {
            return Ok(now);
        }
        Ok(system_time())
    }

    /// Who plays first among `seats`, drawn at random.
    pub async fn first_seat(&self, seats: usize) -> Result<usize> {
        if let Some(mut redis) = self.redis.clone() {
            redis.rpush::<_, _, ()>("test:hooks:first_seat:asked", seats).await?;
            if let Some(seat) = redis.get::<_, Option<usize>>("test:hooks:first_seat").await? {
                return Ok(seat);
            }
        }
        Ok(rand::rng().random_range(0..seats))
    }

    /// Die faces a test has queued; all of them are taken at once.
    pub async fn dice(&self) -> Result<Vec<i64>> {
        let Some(mut redis) = self.redis.clone() else { return Ok(vec![]) };
        let (dice,): (Vec<i64>,) =
            redis::pipe().atomic().lrange("test:hooks:dice", 0, -1).del("test:hooks:dice").ignore().query_async(&mut redis).await?;
        Ok(dice)
    }

    /// Whether the next save to `store` must fail. Counts the attempt.
    pub async fn disk_broken(&self, store: &str) -> Result<bool> {
        let Some(mut redis) = self.redis.clone() else { return Ok(false) };
        redis.incr::<_, _, ()>(format!("test:hooks:saves:{store}"), 1).await?;
        Ok(redis.sismember("test:hooks:broken_disk", store).await?)
    }
}
