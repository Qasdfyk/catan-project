//! Admission control: a cap on the requests worked on at once, with a short,
//! bounded wait for a free slot.
//!
//! Without a cap an overloaded server queues everything: every request gets
//! slower, and past some point Redis calls time out and requests fail with 500
//! (docs/benchmarks.md, "Overload"). Refusing at once when the cap is reached
//! is no better at the start of a game night: a gateway that restarts sends one
//! session request per player in the same millisecond, and refused players are
//! left without a state although the burst would have cleared in a few ms. So
//! a request waits for a slot for at most `wait`, in arrival order, and only
//! then gets 503 ("The server is busy, try again.").
//!
//! tower has a concurrency limit (`GlobalConcurrencyLimitLayer`) and a refusal
//! layer (`LoadShed`), but not this middle ground: with both, the request over
//! the limit is refused without waiting; with the limit alone, it waits forever.

use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use axum::extract::{Request, State};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use tokio::sync::Semaphore;

use crate::error::AppError;

#[derive(Clone)]
pub struct Admission {
    slots: Arc<Semaphore>,
    wait: Duration,
}

impl Admission {
    pub fn new(max_in_flight: usize, wait: Duration) -> Admission {
        Admission { slots: Arc::new(Semaphore::new(max_in_flight)), wait }
    }

    /// Puts every route of `routes` under one shared cap; `max_in_flight` 0 means no cap.
    pub fn apply<S: Clone + Send + Sync + 'static>(routes: Router<S>, max_in_flight: usize, wait: Duration) -> Router<S> {
        if max_in_flight == 0 {
            return routes;
        }
        // One semaphore for all routes: Router::layer wraps each route on its own,
        // so the state must be shared, not created per route
        routes.layer(middleware::from_fn_with_state(Admission::new(max_in_flight, wait), admit))
    }
}

async fn admit(State(admission): State<Admission>, request: Request, next: Next) -> Response {
    // tokio's semaphore is fair: waiting requests get slots in the order they came
    match tokio::time::timeout(admission.wait, admission.slots.clone().acquire_owned()).await {
        Ok(Ok(_slot)) => next.run(request).await,
        // Out of time, or the semaphore was closed (never: nothing closes it)
        _ => AppError::Busy.into_response(),
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Instant;

    use axum::body::Body;
    use axum::http::StatusCode;
    use axum::routing::get;
    use tower::ServiceExt;

    use super::*;

    /// Two routes whose handlers count themselves in, then wait for a permit from the test.
    struct Slow {
        router: Router,
        entered: Arc<AtomicUsize>,
        gate: Arc<Semaphore>,
    }

    impl Slow {
        fn new(max_in_flight: usize, wait_ms: u64) -> Slow {
            let entered = Arc::new(AtomicUsize::new(0));
            let gate = Arc::new(Semaphore::new(0));
            let handler = {
                let (entered, gate) = (entered.clone(), gate.clone());
                move || {
                    let (entered, gate) = (entered.clone(), gate.clone());
                    async move {
                        entered.fetch_add(1, Ordering::SeqCst);
                        gate.acquire().await.unwrap().forget();
                        "done"
                    }
                }
            };
            let routes = Router::new().route("/a", get(handler.clone())).route("/b", get(handler));
            Slow { router: Admission::apply(routes, max_in_flight, Duration::from_millis(wait_ms)), entered, gate }
        }

        fn send(&self, path: &str) -> tokio::task::JoinHandle<StatusCode> {
            let request = Request::builder().uri(path).body(Body::empty()).unwrap();
            let router = self.router.clone();
            tokio::spawn(async move { router.oneshot(request).await.unwrap().status() })
        }

        async fn until_entered(&self, count: usize) {
            while self.entered.load(Ordering::SeqCst) < count {
                tokio::task::yield_now().await;
            }
        }
    }

    #[tokio::test]
    async fn a_request_over_the_cap_gets_503_after_the_wait_on_any_route() {
        let slow = Slow::new(2, 50);
        let running = [slow.send("/a"), slow.send("/b")];
        slow.until_entered(2).await;

        // Both slots are held, by two different routes: the third waits, then is refused
        let started = Instant::now();
        assert_eq!(slow.send("/a").await.unwrap(), StatusCode::SERVICE_UNAVAILABLE);
        let waited = started.elapsed();
        assert!(waited >= Duration::from_millis(50) && waited < Duration::from_secs(1), "waited {waited:?}");

        slow.gate.add_permits(2);
        for request in running {
            assert_eq!(request.await.unwrap(), StatusCode::OK);
        }
    }

    #[tokio::test]
    async fn a_slot_freed_during_the_wait_admits_the_waiting_request() {
        let slow = Slow::new(1, 5_000);
        let first = slow.send("/a");
        slow.until_entered(1).await;
        let second = slow.send("/b");
        tokio::task::yield_now().await;
        assert_eq!(slow.entered.load(Ordering::SeqCst), 1, "the second request must wait for the slot");

        slow.gate.add_permits(1);
        assert_eq!(first.await.unwrap(), StatusCode::OK);
        slow.until_entered(2).await;
        slow.gate.add_permits(1);
        assert_eq!(second.await.unwrap(), StatusCode::OK);
    }

    #[tokio::test]
    async fn zero_turns_the_cap_off() {
        let slow = Slow::new(0, 0);
        let running: Vec<_> = (0..50).map(|_| slow.send("/a")).collect();
        slow.until_entered(50).await;
        slow.gate.add_permits(50);
        for request in running {
            assert_eq!(request.await.unwrap(), StatusCode::OK);
        }
    }
}
