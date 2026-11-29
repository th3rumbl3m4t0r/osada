//! Changes being made, shown (Round 26, D-R3): every move of data between nodes (a nightly
//! backup fetching the nodes' parts, a site copied to the node that exposes it, a storage group
//! filled or repaired, files moved onto a group) registers here while it runs, with what it is,
//! from where to where, how much of how much is done and how fast. Each node reports its own with
//! its facts (nodes/info); admin → nodes lists them and the map draws them on their links.
//!
//! A transfer finished (or failed) stays in the list for ten minutes.

use std::{
    collections::VecDeque,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
};

use serde_json::{Value, json};

const KEEP_MS: u64 = 10 * 60 * 1000;
/// The rate is what moved in about the last 10 s.
const WINDOW_MS: u64 = 10_000;

struct Transfer {
    id: u64,
    kind: String,
    what: String,
    from: Option<String>,
    to: Option<String>,
    started: u64,
    total: AtomicU64,
    /// what is through (sent or found there already)
    done: AtomicU64,
    /// bytes that went over a link or to the target
    moved: AtomicU64,
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    finished: Option<u64>,
    error: Option<String>,
    note: Option<String>,
    samples: VecDeque<(u64, u64)>,
}

static NEXT: AtomicU64 = AtomicU64::new(1);
static ALL: Mutex<Vec<Arc<Transfer>>> = Mutex::new(Vec::new());

fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

/// A transfer while it runs; dropped without [`Handle::finish`] or [`Handle::fail`], it is
/// finished as it is.
#[derive(Clone)]
pub struct Handle(Arc<Transfer>);

/// Starts a transfer: its kind (`backup`, `site`, `group-fill`, `group-repair`, `files-move`, …), what
/// it is in words, the node the data comes from and the one it goes to (`None`: this node, or not
/// a node), and how many bytes it is (0: not known yet).
pub fn start(kind: &str, what: impl Into<String>, from: Option<&str>, to: Option<&str>, total: u64) -> Handle {
    let t = Arc::new(Transfer {
        id: NEXT.fetch_add(1, Ordering::Relaxed),
        kind: kind.into(),
        what: what.into(),
        from: from.map(str::to_string),
        to: to.map(str::to_string),
        started: now_ms(),
        total: AtomicU64::new(total),
        done: AtomicU64::new(0),
        moved: AtomicU64::new(0),
        state: Mutex::new(State::default()),
    });
    let mut all = ALL.lock().unwrap_or_else(|e| e.into_inner());
    let now = now_ms();
    all.retain(|x| x.state.lock().unwrap_or_else(|e| e.into_inner()).finished.is_none_or(|f| now.saturating_sub(f) < KEEP_MS));
    all.push(t.clone());
    Handle(t)
}

impl Handle {
    /// `n` bytes moved (and so done).
    pub fn moved(&self, n: u64) {
        self.0.moved.fetch_add(n, Ordering::Relaxed);
        self.0.done.fetch_add(n, Ordering::Relaxed);
    }

    /// `n` bytes done without moving (there already, linked).
    pub fn skipped(&self, n: u64) {
        self.0.done.fetch_add(n, Ordering::Relaxed);
    }

    /// How much is through, all told (for a job that counts by itself).
    pub fn set_done(&self, n: u64) {
        self.0.done.store(n, Ordering::Relaxed);
    }

    /// How much moved, all told.
    pub fn set_moved(&self, n: u64) {
        self.0.moved.store(n, Ordering::Relaxed);
    }

    pub fn set_total(&self, n: u64) {
        self.0.total.store(n, Ordering::Relaxed);
    }

    pub fn add_total(&self, n: u64) {
        self.0.total.fetch_add(n, Ordering::Relaxed);
    }

    /// What it is doing now, in words.
    pub fn note(&self, s: impl Into<String>) {
        self.0.state.lock().unwrap_or_else(|e| e.into_inner()).note = Some(s.into());
    }

    pub fn finish(self) {
        let mut st = self.0.state.lock().unwrap_or_else(|e| e.into_inner());
        st.finished.get_or_insert(now_ms());
    }

    pub fn fail(self, e: impl Into<String>) {
        let mut st = self.0.state.lock().unwrap_or_else(|e| e.into_inner());
        st.error = Some(e.into());
        st.finished.get_or_insert(now_ms());
    }

    /// Counts what goes through a stream as moved.
    pub fn count(&self, s: crate::osada1::vfs::ByteStream) -> crate::osada1::vfs::ByteStream {
        let h = self.clone();
        Box::pin(futures_util::StreamExt::map(s, move |r| {
            if let Ok(b) = &r {
                h.moved(b.len() as u64);
            }
            r
        }))
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        // the last handle gone: finished as it is
        if Arc::strong_count(&self.0) <= 2 {
            let mut st = self.0.state.lock().unwrap_or_else(|e| e.into_inner());
            st.finished.get_or_insert(now_ms());
        }
    }
}

/// The transfers running and those finished in the last ten minutes, newest first; `me`: this
/// node, for those that go to or come from it.
pub fn report(me: &str) -> Value {
    let now = now_ms();
    let mut all = ALL.lock().unwrap_or_else(|e| e.into_inner());
    all.retain(|x| x.state.lock().unwrap_or_else(|e| e.into_inner()).finished.is_none_or(|f| now.saturating_sub(f) < KEEP_MS));
    let mut out: Vec<Value> = all
        .iter()
        .map(|t| {
            let mut st = t.state.lock().unwrap_or_else(|e| e.into_inner());
            let moved = t.moved.load(Ordering::Relaxed);
            st.samples.push_back((now, moved));
            while st.samples.len() > 2 && st.samples.front().is_some_and(|(at, _)| now.saturating_sub(*at) > WINDOW_MS) {
                st.samples.pop_front();
            }
            let rate = match (st.finished, st.samples.front()) {
                (Some(_), _) => 0.0,
                (None, Some(&(at, m))) if now > at + 500 => (moved - m) as f64 * 1000.0 / (now - at) as f64,
                _ => moved as f64 * 1000.0 / (now.saturating_sub(t.started).max(1)) as f64,
            };
            json!({
                "id": format!("{me}-{}", t.id),
                "kind": t.kind,
                "what": t.what,
                "from": t.from.clone().unwrap_or_else(|| me.to_string()),
                "to": t.to.clone().unwrap_or_else(|| me.to_string()),
                "by": me,
                "started": t.started,
                "total": t.total.load(Ordering::Relaxed),
                "done": t.done.load(Ordering::Relaxed),
                "moved": moved,
                "rate": rate,
                "finished": st.finished,
                "error": st.error,
                "note": st.note,
            })
        })
        .collect();
    out.reverse();
    Value::Array(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_transfer_counts_and_ends() {
        let h = start("test", "a test", Some("a"), None, 100);
        h.moved(30);
        h.skipped(20);
        let r = report("me");
        let x = r.as_array().unwrap().iter().find(|x| x["what"] == "a test").unwrap().clone();
        assert_eq!((x["from"].as_str(), x["to"].as_str(), x["done"].as_u64(), x["moved"].as_u64()), (Some("a"), Some("me"), Some(50), Some(30)));
        assert!(x["finished"].is_null());
        h.fail("gone");
        let r = report("me");
        let x = r.as_array().unwrap().iter().find(|x| x["what"] == "a test").unwrap().clone();
        assert_eq!(x["error"], "gone");
        assert!(x["finished"].is_u64());
        // dropped: finished
        {
            let _h = start("test", "dropped", None, None, 0);
        }
        let r = report("me");
        assert!(r.as_array().unwrap().iter().find(|x| x["what"] == "dropped").unwrap()["finished"].is_u64());
    }
}
