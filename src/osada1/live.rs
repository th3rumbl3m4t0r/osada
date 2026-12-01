//! Live events (Round 31): one event stream per browser, `GET /api/live` (text/event-stream),
//! shared by all its tabs through a SharedWorker (static1/live.js). A browser has six connections
//! to a site over HTTP/1.1; a stream per tab would use them up. The relay through an edge node
//! streams answers, so the stream works through edge1 as well (a WebSocket would not).
//!
//! The first event is `hello {conn}`. A tab's editing (edits.rs) gives that `conn` to
//! `/api/edit/open` or `/api/edit/alive`, and from then on its events come down this stream,
//! each with the editing's id in `edit` so that the worker hands it to the right tab:
//! - `who`: who has the file open, in which tabs, and where they are in it;
//! - `saved`: the file was written (by another editor, the desktop app, an upload): its etag;
//! - `rendition`: a new ready-made view of the file (renditions.rs).
//!
//! A comment line every 25 s keeps the connection from looking idle. A browser that does not read
//! its events (256 waiting) loses the stream; it connects again, and its tabs say where they are.
//!
//! When osada shuts down (`stop`), the streams end: a graceful shutdown waits for every answer to
//! be done, and these never are by themselves (0.3.4 waited for systemd's 10 s and was killed).
//! The browsers come back to the next osada on their own.

use std::{
    collections::HashMap,
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        Arc, LazyLock, Mutex,
    },
    time::Duration,
};

use axum::{
    body::{Body, Bytes},
    http::header,
    response::{IntoResponse, Response},
    routing::get,
    Router,
};
use serde_json::{json, Value};
use tokio::sync::mpsc;

use crate::osada1::{auth::User, crypto, App};

/// Events waiting for a slow browser, at most.
const QUEUE: usize = 256;
/// A comment this often.
const BEAT: Duration = Duration::from_secs(25);
/// Streams per person (one per browser; ones that went without a word go first).
const PER_USER: usize = 20;

struct Conn {
    user_id: i64,
    tx: mpsc::Sender<Arc<str>>,
    /// In the order they were opened.
    started: u64,
}

static OPENED: AtomicU64 = AtomicU64::new(0);

/// Set once osada shuts down: no new streams, the open ones end.
static STOPPED: AtomicBool = AtomicBool::new(false);

static CONNS: LazyLock<Mutex<HashMap<String, Conn>>> = LazyLock::new(Mutex::default);

fn conns() -> std::sync::MutexGuard<'static, HashMap<String, Conn>> {
    CONNS.lock().unwrap_or_else(|e| e.into_inner())
}

pub fn routes() -> Router<Arc<App>> {
    Router::new().route("/api/live", get(stream))
}

/// One event as the stream carries it.
pub fn frame(event: &str, data: &Value) -> Arc<str> {
    format!("event: {event}\ndata: {data}\n\n").into()
}

/// The stream's place in CONNS, removed when the browser goes (the body is dropped).
struct Gone(String);

impl Drop for Gone {
    fn drop(&mut self) {
        let was = conns().remove(&self.0).is_some();
        // the tabs on it come back on a new one, or they went with it (edits.rs)
        if was {
            crate::osada1::edits::conn_gone(&self.0);
        }
    }
}

/// Ends every stream, and the ones opened from now on after their hello (osada shuts down).
pub fn stop() {
    STOPPED.store(true, Ordering::SeqCst);
    // their senders dropped: each stream's next read is its end
    conns().clear();
}

/// Opens a stream for `user_id`: its id and what comes down it.
fn open(user_id: i64) -> (String, mpsc::Receiver<Arc<str>>) {
    let id = crypto::random_token(12);
    let (tx, rx) = mpsc::channel(QUEUE);
    let mut m = conns();
    if STOPPED.load(Ordering::SeqCst) {
        return (id, rx);
    }
    let mut mine: Vec<(String, u64)> = m.iter().filter(|(_, c)| c.user_id == user_id).map(|(k, c)| (k.clone(), c.started)).collect();
    if mine.len() >= PER_USER {
        mine.sort_by_key(|x| x.1);
        for (k, _) in mine.iter().take(mine.len() + 1 - PER_USER) {
            m.remove(k);
        }
    }
    m.insert(id.clone(), Conn { user_id, tx, started: OPENED.fetch_add(1, Ordering::Relaxed) });
    (id, rx)
}

async fn stream(user: User) -> Response {
    let (id, rx) = open(user.id);
    let hello = frame("hello", &json!({ "conn": id }));
    let beat = tokio::time::interval_at(tokio::time::Instant::now() + BEAT, BEAT);
    let state = (Some(hello), rx, beat, Gone(id));
    let body = futures_util::stream::unfold(state, |(first, mut rx, mut beat, gone)| async move {
        if let Some(f) = first {
            return Some((Ok::<_, std::io::Error>(Bytes::from(f.to_string())), (None, rx, beat, gone)));
        }
        let out = tokio::select! {
            m = rx.recv() => Bytes::from(m?.to_string()),
            _ = beat.tick() => Bytes::from_static(b": beat\n\n"),
        };
        Some((Ok(out), (None, rx, beat, gone)))
    });
    (
        [
            (header::CONTENT_TYPE, "text/event-stream; charset=utf-8"),
            (header::CACHE_CONTROL, "no-store"),
            (header::HeaderName::from_static("x-accel-buffering"), "no"),
        ],
        Body::from_stream(body),
    )
        .into_response()
}

/// Whether `conn` is a stream of `user_id`'s.
pub fn known(conn: &str, user_id: i64) -> bool {
    conns().get(conn).is_some_and(|c| c.user_id == user_id)
}

/// `event` down the stream `conn` of `user_id`'s: false when it is gone. A stream that does not
/// read its events is closed (the browser comes back with a new one).
pub fn send(conn: &str, user_id: i64, event: &str, data: &Value) -> bool {
    let mut m = conns();
    let full = match m.get(conn) {
        Some(c) if c.user_id == user_id => match c.tx.try_send(frame(event, data)) {
            Ok(()) => return true,
            Err(mpsc::error::TrySendError::Full(_)) => true,
            Err(mpsc::error::TrySendError::Closed(_)) => false,
        },
        _ => return false,
    };
    if full {
        tracing::debug!("live: a stream of user {user_id} does not read its events: closed");
    }
    // closed here: its tabs are told when they come back (the Gone of its body sees it gone)
    m.remove(conn);
    false
}

/// `event` down every stream of `user_id`'s (each of their browsers; Round 32: a mention): how many.
pub fn send_user(user_id: i64, event: &str, data: &Value) -> usize {
    let ids: Vec<String> = conns().iter().filter(|(_, c)| c.user_id == user_id).map(|(k, _)| k.clone()).collect();
    ids.iter().filter(|c| send(c, user_id, event, data)).count()
}

/// A stream for tests elsewhere (edits.rs).
#[cfg(test)]
pub fn test_stream(user_id: i64) -> (String, mpsc::Receiver<Arc<str>>) {
    open(user_id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn events_go_down_the_stream_of_their_person_only() {
        let (a, mut ra) = open(1);
        let (b, _rb) = open(2);
        assert!(known(&a, 1) && !known(&a, 2) && known(&b, 2));
        assert!(send(&a, 1, "saved", &json!({ "edit": "e1", "etag": "\"1-2-3\"" })));
        // not someone else's stream
        assert!(!send(&a, 2, "saved", &json!({})));
        let got = ra.recv().await.unwrap();
        assert_eq!(&*got, "event: saved\ndata: {\"edit\":\"e1\",\"etag\":\"\\\"1-2-3\\\"\"}\n\n");
        // the browser went: its stream is gone
        drop(Gone(a.clone()));
        assert!(!known(&a, 1));
        assert!(!send(&a, 1, "saved", &json!({})));
        drop(Gone(b));
    }

    #[tokio::test]
    async fn a_stream_that_does_not_read_is_closed() {
        let (a, _ra) = open(7);
        for _ in 0..QUEUE {
            assert!(send(&a, 7, "who", &json!({})));
        }
        assert!(!send(&a, 7, "who", &json!({})));
        assert!(!known(&a, 7));
    }

    #[tokio::test]
    async fn a_person_has_twenty_streams_at_most() {
        let ids: Vec<String> = (0..PER_USER + 3).map(|_| open(9).0).collect();
        assert_eq!(conns().values().filter(|c| c.user_id == 9).count(), PER_USER);
        // the newest stay
        assert!(known(ids.last().unwrap(), 9));
        for id in ids {
            drop(Gone(id));
        }
    }
}
