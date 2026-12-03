//! How a request fails. The statuses and `{"detail": ...}` bodies are the
//! backend's, since the gateway and the frontend read them: 401 and 404 end a
//! session in the gateway, the rest go to the player as an error message.

use axum::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde_json::json;

pub type Result<T> = std::result::Result<T, AppError>;

#[derive(Debug, thiserror::Error)]
pub enum AppError {
    /// An expected refusal with a message for the player (RoomError in room_service.py).
    #[error("{message}")]
    Refused { status: StatusCode, message: String },
    /// The room lock stayed taken for the whole wait.
    #[error("The server is busy, try again.")]
    Busy,
    #[error("redis: {0}")]
    Redis(#[from] redis::RedisError),
    #[error("{0}")]
    Internal(String),
}

impl AppError {
    pub fn bad(message: impl Into<String>) -> AppError {
        AppError::Refused { status: StatusCode::BAD_REQUEST, message: message.into() }
    }

    pub fn conflict(message: impl Into<String>) -> AppError {
        AppError::Refused { status: StatusCode::CONFLICT, message: message.into() }
    }

    pub fn invalid(message: impl Into<String>) -> AppError {
        AppError::Refused { status: StatusCode::UNPROCESSABLE_ENTITY, message: message.into() }
    }

    pub fn not_found() -> AppError {
        AppError::Refused { status: StatusCode::NOT_FOUND, message: "This room does not exist.".into() }
    }

    pub fn invalid_session() -> AppError {
        AppError::Refused { status: StatusCode::UNAUTHORIZED, message: "Your session is no longer valid. Join the room again.".into() }
    }

    pub fn forbidden() -> AppError {
        AppError::Refused { status: StatusCode::FORBIDDEN, message: "Forbidden".into() }
    }
}

impl IntoResponse for AppError {
    fn into_response(self) -> Response {
        let (status, detail) = match self {
            AppError::Refused { status, message } => (status, message),
            AppError::Busy => (StatusCode::SERVICE_UNAVAILABLE, self.to_string()),
            AppError::Redis(_) | AppError::Internal(_) => {
                tracing::error!("{self}");
                (StatusCode::INTERNAL_SERVER_ERROR, "Internal Server Error".into())
            }
        };
        (status, Json(json!({ "detail": detail }))).into_response()
    }
}
