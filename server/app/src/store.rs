//! Everything kept in Redis, under the keys of backend/app/services/redis_service.py,
//! so the gateway and the bot service read the same keys and streams whichever
//! server writes them, and a room saved by one server loads in the other.
//!
//! | Key | What |
//! | --- | --- |
//! | `room:<id>` | the room: seats, tokens, settings, timer |
//! | `game:<id>` | the game state, in the JSON of serializer.py |
//! | `record:<id>`, `record:<id>:events` | the record of a running game: header and events |
//! | `lock:<id>` | the room lock |
//! | `presence:<id>:<seat>` | written by the gateway while a seat is connected |
//! | `catan:events` | stream of room events, read by every gateway |
//! | `catan:bots` | stream of seats for the bot service to take |
//! | `catan:turn_deadlines` | sorted set of rooms by turn deadline, polled by the bot service |

use std::sync::LazyLock;
use std::time::Duration;

use redis::aio::ConnectionManager;
use redis::streams::StreamMaxlen;
use redis::{AsyncCommands, Script};
use serde_json::Value;
use tokio::time::Instant;

use crate::error::{AppError, Result};
use crate::room::Room;

pub const EVENTS_STREAM: &str = "catan:events";
pub const BOTS_STREAM: &str = "catan:bots";
/// Far more than the seats of all running games, so no live seat is trimmed.
const BOTS_STREAM_MAXLEN: usize = 10_000;
pub const TURN_DEADLINES_KEY: &str = "catan:turn_deadlines";
const ROOM_TTL_SECONDS: u64 = 24 * 3600;

/// A holder that dies keeps the lock this long at most (redis-py's `timeout=10`).
const LOCK_EXPIRES_MS: u64 = 10_000;
/// How long a request waits for the lock before it gives up with 503 (`blocking_timeout=5`).
const LOCK_WAIT: Duration = Duration::from_secs(5);
const LOCK_RETRY: Duration = Duration::from_millis(100);

/// Deletes the lock only if it still holds our token. Without the check, a
/// holder whose lock expired would delete the lock of the next holder.
static RELEASE: LazyLock<Script> =
    LazyLock::new(|| Script::new(r#"if redis.call("get", KEYS[1]) == ARGV[1] then return redis.call("del", KEYS[1]) else return 0 end"#));

/// The connection is shared by all requests: a `ConnectionManager` multiplexes
/// them over one TCP connection and reconnects when Redis comes back.
#[derive(Clone)]
pub struct Store {
    redis: ConnectionManager,
    events_maxlen: usize,
}

/// A taken room lock; give it back with `Store::unlock`.
pub struct Lock {
    key: String,
    token: String,
}

fn parse<T: serde::de::DeserializeOwned>(what: &str, json: &str) -> Result<T> {
    serde_json::from_str(json).map_err(|e| AppError::Internal(format!("broken {what} in Redis: {e}")))
}

impl Store {
    pub async fn connect(url: &str, events_maxlen: usize) -> redis::RedisResult<Store> {
        let redis = ConnectionManager::new(redis::Client::open(url)?).await?;
        Ok(Store { redis, events_maxlen })
    }

    /// A handle for one command or pipeline. Cloning is cheap: all clones share the connection.
    pub fn conn(&self) -> ConnectionManager {
        self.redis.clone()
    }

    /// Saves the state together with the record events of the actions that led
    /// to it, in one transaction: a crash between the two would leave a record
    /// that no longer replays to the stored state.
    pub async fn save_game_state(&self, room_id: &str, state: &str, events: &[String]) -> Result<()> {
        let events_key = format!("record:{room_id}:events");
        let mut pipe = redis::pipe();
        pipe.atomic().set_ex(format!("game:{room_id}"), state, ROOM_TTL_SECONDS).ignore();
        if !events.is_empty() {
            pipe.rpush(&events_key, events).ignore();
        }
        // Rooms that were never recorded have no header; EXPIRE skips missing keys
        pipe.expire(format!("record:{room_id}"), ROOM_TTL_SECONDS as i64).ignore();
        pipe.expire(&events_key, ROOM_TTL_SECONDS as i64).ignore();
        pipe.query_async::<()>(&mut self.conn()).await?;
        Ok(())
    }

    /// Stores the record header of a game that just started. Its events follow with every save.
    pub async fn start_record(&self, room_id: &str, header: &Value) -> Result<()> {
        let mut pipe = redis::pipe();
        pipe.atomic().set_ex(format!("record:{room_id}"), header.to_string(), ROOM_TTL_SECONDS).ignore();
        pipe.del(format!("record:{room_id}:events")).ignore();
        pipe.query_async::<()>(&mut self.conn()).await?;
        Ok(())
    }

    /// The record of a running game: its header with all events so far.
    pub async fn load_record(&self, room_id: &str) -> Result<Option<Value>> {
        let mut conn = self.conn();
        let Some(header) = conn.get::<_, Option<String>>(format!("record:{room_id}")).await? else {
            return Ok(None);
        };
        let mut record: Value = parse("record", &header)?;
        let events: Vec<String> = conn.lrange(format!("record:{room_id}:events"), 0, -1).await?;
        let events = events.iter().map(|e| parse("record event", e)).collect::<Result<Vec<Value>>>()?;
        record["events"] = Value::Array(events);
        Ok(Some(record))
    }

    pub async fn drop_record(&self, room_id: &str) -> Result<()> {
        self.conn().del::<_, ()>(&[format!("record:{room_id}"), format!("record:{room_id}:events")]).await?;
        Ok(())
    }

    pub async fn get_game_state(&self, room_id: &str) -> Result<Option<String>> {
        Ok(self.conn().get(format!("game:{room_id}")).await?)
    }

    pub async fn save_room(&self, room: &Room) -> Result<()> {
        let json = serde_json::to_string(room).map_err(|e| AppError::Internal(e.to_string()))?;
        self.conn().set_ex::<_, _, ()>(format!("room:{}", room.room_id), json, ROOM_TTL_SECONDS).await?;
        Ok(())
    }

    pub async fn get_room(&self, room_id: &str) -> Result<Option<Room>> {
        let json: Option<String> = self.conn().get(format!("room:{room_id}")).await?;
        json.map(|j| parse("room", &j)).transpose()
    }

    /// Serializes changes to a room across all server processes: `SET NX` with
    /// a random token and an expiry, tried every 100 ms for up to 5 s. The same
    /// key and shape as redis-py's lock, so the Python backend and this server
    /// keep out of each other's way if both ever run on one Redis.
    pub async fn lock(&self, room_id: &str) -> Result<Lock> {
        let key = format!("lock:{room_id}");
        let token = crate::rooms::new_token();
        let give_up = Instant::now() + LOCK_WAIT;
        let mut conn = self.conn();
        loop {
            let taken: Option<String> =
                redis::cmd("SET").arg(&key).arg(&token).arg("NX").arg("PX").arg(LOCK_EXPIRES_MS).query_async(&mut conn).await?;
            if taken.is_some() {
                return Ok(Lock { key, token });
            }
            if Instant::now() + LOCK_RETRY > give_up {
                return Err(AppError::Busy);
            }
            tokio::time::sleep(LOCK_RETRY).await;
        }
    }

    /// Returns whether the lock was still ours. When it was not, the work under
    /// it took longer than the expiry and another request may have run alongside.
    pub async fn unlock(&self, lock: Lock) -> Result<bool> {
        let deleted: i64 = RELEASE.key(&lock.key).arg(&lock.token).invoke_async(&mut self.conn()).await?;
        Ok(deleted == 1)
    }

    /// The seats with a live connection. Presence keys are maintained by the gateway.
    pub async fn online_seats(&self, room_id: &str, seat_count: usize) -> Result<Vec<bool>> {
        if seat_count == 0 {
            return Ok(vec![]);
        }
        let keys: Vec<String> = (0..seat_count).map(|seat| format!("presence:{room_id}:{seat}")).collect();
        // MGET of one key returns a single value, not a list, so ask with an explicit command
        let values: Vec<Option<String>> = redis::cmd("MGET").arg(&keys).query_async(&mut self.conn()).await?;
        Ok(values.iter().map(Option::is_some).collect())
    }

    /// Appends to a stream, so a gateway that loses Redis can read on from where it stopped.
    pub async fn publish_event(&self, event: String) -> Result<()> {
        self.conn().xadd_maxlen::<_, _, _, _, ()>(EVENTS_STREAM, StreamMaxlen::Approx(self.events_maxlen), "*", &[("data", event)]).await?;
        Ok(())
    }

    /// Asks the bot service to take a seat. The stream keeps the request while
    /// the service is down, and the service acknowledges it when the seat is over.
    pub async fn summon_bot(&self, room_id: &str, token: &str, level: &str) -> Result<()> {
        let bot = serde_json::json!({ "room_id": room_id, "token": token, "level": level }).to_string();
        self.conn().xadd_maxlen::<_, _, _, _, ()>(BOTS_STREAM, StreamMaxlen::Approx(BOTS_STREAM_MAXLEN), "*", &[("data", bot)]).await?;
        Ok(())
    }

    /// The bot service polls this set and reports each room whose time is up.
    pub async fn set_turn_deadline(&self, room_id: &str, deadline: f64) -> Result<()> {
        self.conn().zadd::<_, _, _, ()>(TURN_DEADLINES_KEY, room_id, deadline).await?;
        Ok(())
    }

    pub async fn clear_turn_deadline(&self, room_id: &str) -> Result<()> {
        self.conn().zrem::<_, _, ()>(TURN_DEADLINES_KEY, room_id).await?;
        Ok(())
    }
}
