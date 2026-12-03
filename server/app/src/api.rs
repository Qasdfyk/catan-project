//! The HTTP API: the same routes, bodies and statuses as backend/app/api.
//!
//! `/api/...` is public: the frontend calls it through its proxy.
//! `/internal/...` is for the Go gateway and the bot service only, and needs
//! the shared key in `X-Internal-Key`.

use std::sync::Arc;
use std::time::Duration;

use axum::extract::rejection::JsonRejection;
use axum::extract::{FromRequest, Path, Request, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value, json};

use crate::admission::Admission;
use crate::error::{AppError, Result};
use crate::room::clean_name;
use crate::rooms::{Rooms, Session};

/// A JSON body whose errors look like FastAPI's: 422 with the first problem in `detail`.
struct Body<T>(T);

impl<S: Send + Sync, T: DeserializeOwned> FromRequest<S> for Body<T> {
    type Rejection = AppError;

    async fn from_request(request: Request, state: &S) -> Result<Self> {
        match Json::<T>::from_request(request, state).await {
            Ok(Json(value)) => Ok(Body(value)),
            Err(rejection) => Err(AppError::invalid(pydantic_message(&rejection))),
        }
    }
}

/// The message pydantic gives for the same mistake, for the common ones.
fn pydantic_message(rejection: &JsonRejection) -> String {
    let text = rejection.body_text();
    match rejection {
        JsonRejection::JsonSyntaxError(_) => "JSON decode error".into(),
        _ if text.contains("missing field") => "Field required".into(),
        _ if text.contains("expected a string") => "Input should be a valid string".into(),
        _ if text.contains("expected a map") => "Input should be a valid dictionary".into(),
        _ => text,
    }
}

#[derive(Deserialize)]
struct PlayerName {
    name: String,
}

#[derive(Deserialize)]
struct SessionRequest {
    token: String,
}

#[derive(Deserialize)]
struct ActionRequest {
    token: String,
    #[serde(rename = "type")]
    kind: String,
    #[serde(default)]
    payload: Map<String, Value>,
}

/// Runs a request's work as a task of its own. When a client hangs up, axum
/// drops the handler's future at whatever `.await` it is in; a spawned task
/// runs to the end, so a commit is never cut between saving the state and
/// publishing the event, and the room lock is always given back.
async fn detached<T: Send + 'static>(work: impl Future<Output = Result<T>> + Send + 'static) -> Result<T> {
    tokio::spawn(work).await.map_err(|e| AppError::Internal(format!("a request task failed: {e}")))?
}

async fn health() -> Json<Value> {
    Json(json!({ "status": "ok", "service": "catan-server" }))
}

async fn create_room(State(rooms): State<Rooms>, Body(body): Body<PlayerName>) -> Result<Json<Session>> {
    let name = clean_name(&body.name).map_err(AppError::invalid)?;
    detached(async move { rooms.create_room(&name).await }).await.map(Json)
}

async fn join_room(State(rooms): State<Rooms>, Path(room_id): Path<String>, Body(body): Body<PlayerName>) -> Result<Json<Session>> {
    let name = clean_name(&body.name).map_err(AppError::invalid)?;
    detached(async move { rooms.join_room(&room_id, &name).await }).await.map(Json)
}

/// Takes the token of the finished game, so a player keeps their seat in the next one.
async fn join_rematch(State(rooms): State<Rooms>, Path(room_id): Path<String>, Body(body): Body<SessionRequest>) -> Result<Json<Session>> {
    detached(async move { rooms.join_rematch(&room_id, &body.token).await }).await.map(Json)
}

/// Public summary for the join screen. Holds no tokens and no game state.
async fn get_room(State(rooms): State<Rooms>, Path(room_id): Path<String>) -> Result<Json<Value>> {
    detached(async move { rooms.get_summary(&room_id).await }).await.map(Json)
}

/// The whole game, hidden cards included, as described in docs/game-record.md.
/// Only once the game is over: during it, the record would reveal every hand.
async fn download_record(State(rooms): State<Rooms>, Path(room_id): Path<String>) -> Result<Response> {
    let id = room_id.clone();
    let record = detached(async move { rooms.get_record(&id).await }).await?;
    // get_record has checked the ID, so it is safe inside the header
    let disposition = format!("attachment; filename=\"catan-{room_id}.json\"");
    Ok(([(header::CONTENT_DISPOSITION, disposition)], Json(record)).into_response())
}

async fn get_session(State(rooms): State<Rooms>, Path(room_id): Path<String>, Body(body): Body<SessionRequest>) -> Result<Json<Value>> {
    detached(async move { rooms.get_session_state(&room_id, &body.token).await }).await.map(Json)
}

async fn perform_action(State(rooms): State<Rooms>, Path(room_id): Path<String>, Body(body): Body<ActionRequest>) -> Result<Json<Value>> {
    detached(async move { rooms.perform_action(&room_id, &body.token, &body.kind, &body.payload).await }).await?;
    Ok(Json(json!({ "ok": true })))
}

async fn time_out(State(rooms): State<Rooms>, Path(room_id): Path<String>) -> Result<Json<Value>> {
    let finished = detached(async move { rooms.time_out(&room_id).await }).await?;
    Ok(Json(json!({ "ok": true, "finished": finished })))
}

/// The record of a running game so far, for the expert bot. It holds hidden
/// cards, so it never leaves the server: the engine reads only what the bot's
/// seat could know.
async fn live_record(State(rooms): State<Rooms>, Path(room_id): Path<String>) -> Result<Json<Value>> {
    detached(async move { rooms.get_live_record(&room_id).await }).await.map(Json)
}

/// Compares in time that does not depend on where the keys differ.
fn same_key(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |diff, (x, y)| diff | (x ^ y)) == 0
}

async fn verify_internal_key(State(key): State<Arc<str>>, headers: HeaderMap, request: Request, next: Next) -> Response {
    let sent = headers.get("x-internal-key").map_or(&b""[..], |v| v.as_bytes());
    if !same_key(sent, key.as_bytes()) {
        return AppError::forbidden().into_response();
    }
    next.run(request).await
}

async fn not_found() -> (StatusCode, Json<Value>) {
    (StatusCode::NOT_FOUND, Json(json!({ "detail": "Not Found" })))
}

/// `max_in_flight` and `wait` cap the requests worked on at once (admission.rs).
pub fn router(rooms: Rooms, internal_key: &str, max_in_flight: usize, wait: Duration) -> Router {
    let key: Arc<str> = internal_key.into();
    let internal = Router::new()
        .route("/rooms/{room_id}/session", post(get_session))
        .route("/rooms/{room_id}/actions", post(perform_action))
        .route("/rooms/{room_id}/timeout", post(time_out))
        .route("/rooms/{room_id}/record", post(live_record))
        // A route layer runs before the body is read, so a request without the key learns nothing
        .route_layer(middleware::from_fn_with_state(key, verify_internal_key));
    let public = Router::new()
        .route("/rooms", post(create_room))
        .route("/rooms/{room_id}", get(get_room))
        .route("/rooms/{room_id}/join", post(join_room))
        .route("/rooms/{room_id}/rematch", post(join_rematch))
        .route("/rooms/{room_id}/record", get(download_record));
    let api = Admission::apply(Router::new().nest("/api", public).nest("/internal", internal), max_in_flight, wait);
    // Health stays outside the limit, so an overloaded server is not restarted by its health check
    api.route("/health", get(health)).fallback(not_found).with_state(rooms)
}
