//! Locks (Round 40): a file, or a folder with everything in it, taken by one person for editing
//! outside osada's own editors: WebDAV's LOCK (dav.rs), which LibreOffice, Windows, macOS and the
//! desktop app ("open in a program") use. While a lock holds, only requests that carry its token
//! (`If: (<token>)`) and come from its owner change what it covers. osada's own pages carry none:
//! their saves, renames and deletes of a locked file are refused (423, "… has it open in …"), and
//! they show it read only, with who has it and in what (`lock` in a listing's entries).
//!
//! A lock is not given while somebody else edits the file in osada's pages (edits.rs): the one who
//! asks hears who (423; the desktop app offers to open it read only or a copy of it).
//!
//! Checked out (Round 62): a lock of a person's own rather than of a program's: they work on the file
//! for days, offline too, and nobody else changes it meanwhile. It is theirs wherever they are signed
//! in (no token asked for), lasts until they give it back or its days are over, and is kept over a
//! restart (checkout.rs).
//!
//! The others are kept in memory, as the editings are: a lock lasts its timeout (ten minutes unless the client
//! asks for another, an hour at most) and its client refreshes it. After a restart of the files node
//! the locks are gone; a token osada does not know is then not held against a request, and the
//! desktop app takes its lock again at its next refresh.

use std::{
    collections::HashMap,
    sync::{LazyLock, Mutex},
};

use axum::http::StatusCode;
use serde_json::{json, Value};

use crate::osada1::error::AppError;

/// A lock's timeout when the client says none.
pub const DEFAULT_SECS: u64 = 600;
/// At most (also for `Infinite`).
pub const MAX_SECS: u64 = 3600;
/// Locks at once, all together: past it the oldest of whoever has the most go.
const MAX_LOCKS: usize = 20_000;
/// One person's, and what one person has checked out (Round 66: nobody pushes out the others').
const MAX_EACH: usize = 1_000;

#[derive(Clone, Debug)]
pub struct Lock {
    /// `urn:uuid:…`
    pub token: String,
    /// files::store_of: a home, a mount, a group's folder
    pub store: String,
    /// within the store, `/a/b.odt`
    pub path: String,
    pub user_id: i64,
    pub user: String,
    /// what the client said of itself (DAV:owner's text)
    pub owner: String,
    /// that text came as an href
    pub owner_href: bool,
    pub exclusive: bool,
    /// a folder with everything in it (Depth: infinity)
    pub deep: bool,
    pub secs: u64,
    /// since when, seconds since the epoch
    pub since: i64,
    pub until_ms: u64,
    /// checked out by its person (checkout.rs), not opened in a program
    pub checkout: bool,
}

impl Lock {
    /// What the others are told of it: who, in what, since when; `mine` for its owner.
    pub fn json(&self, me: i64) -> Value {
        json!({ "user": self.user, "app": self.app(), "since": self.since, "mine": self.user_id == me, "deep": self.deep, "checkout": self.checkout.then_some(self.until_ms / 1000) })
    }
    /// The program, as its client named it (an owner made of an address names none).
    pub fn app(&self) -> String {
        let o = self.owner.trim();
        if o.is_empty() || o.contains("://") || o.starts_with("mailto:") {
            "a program".into()
        } else {
            o.chars().take(120).collect()
        }
    }
    /// Seconds it still holds.
    pub fn left(&self) -> u64 {
        self.until_ms.saturating_sub(now_ms()) / 1000
    }
}

/// Who already has what a lock was asked for.
#[derive(Clone, Debug)]
pub struct Holder {
    pub user: String,
    pub app: String,
    pub since: i64,
    /// the lock in the way, when it is one (not an editing in osada's pages)
    pub lock: Option<Lock>,
}

impl Holder {
    pub fn json(&self) -> Value {
        json!({ "user": self.user, "app": self.app, "since": self.since })
    }
}

static LOCKS: LazyLock<Mutex<HashMap<String, Lock>>> = LazyLock::new(Mutex::default);

fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

fn held() -> std::sync::MutexGuard<'static, HashMap<String, Lock>> {
    let mut m = LOCKS.lock().unwrap_or_else(|e| e.into_inner());
    let t = now_ms();
    m.retain(|_, l| l.until_ms > t);
    m
}

/// `path` is `dir` or inside it.
fn within(path: &str, dir: &str) -> bool {
    dir == "/" || path == dir || path.strip_prefix(dir).is_some_and(|r| r.starts_with('/'))
}

/// The lock covers `path`: it is the path's, or a deep one of a folder above it.
fn covers(l: &Lock, store: &str, path: &str) -> bool {
    l.store == store && (l.path == path || (l.deep && within(path, &l.path)))
}

/// The lock is on `path` or on something inside it.
fn inside(l: &Lock, store: &str, path: &str) -> bool {
    l.store == store && within(&l.path, path)
}

/// The timeout asked for (`Timeout: Second-600, Infinite`): the first we can use, capped.
pub fn timeout(h: Option<&str>) -> u64 {
    for t in h.unwrap_or("").split(',').map(str::trim) {
        if t.eq_ignore_ascii_case("infinite") {
            return MAX_SECS;
        }
        if let Some(n) = t.strip_prefix("Second-").or_else(|| t.strip_prefix("second-")).and_then(|n| n.parse::<u64>().ok()) {
            return n.clamp(1, MAX_SECS);
        }
    }
    DEFAULT_SECS
}

/// The locks a change of `path` has to answer to; `tree`: of everything inside it too (a folder
/// deleted or moved).
pub fn blocking(store: &str, path: &str, tree: bool) -> Vec<Lock> {
    held().values().filter(|l| covers(l, store, path) || (tree && inside(l, store, path))).cloned().collect()
}

/// A change of `path` (`tree`: and of everything in it) by `user_id` carrying `tokens`: Err with the
/// first lock it does not hold.
pub fn may_change(store: &str, path: &str, tree: bool, user_id: i64, tokens: &[String]) -> Result<(), Lock> {
    match blocking(store, path, tree).into_iter().find(|l| !(l.user_id == user_id && (l.checkout || tokens.iter().any(|t| t == &l.token)))) {
        Some(l) => Err(l),
        None => Ok(()),
    }
}

/// osada's own pages change `path` (`tree`: a folder with what is in it): they carry no tokens, so
/// any lock refuses it but what `user_id` checked out.
pub fn web_check(store: &str, path: &str, tree: bool, user_id: i64) -> Result<(), AppError> {
    match blocking(store, path, tree).into_iter().find(|l| !(l.checkout && l.user_id == user_id)) {
        Some(l) => Err(locked_error(&l)),
        None => Ok(()),
    }
}

/// The 423 osada's pages get, with who and in what.
pub fn locked_error(l: &Lock) -> AppError {
    if l.checkout {
        return AppError::new(StatusCode::LOCKED, format!("locked: {} has checked it out", l.user));
    }
    AppError::new(StatusCode::LOCKED, format!("locked: {} has it open in {}", l.user, l.app()))
}

/// A person editing the file in osada's pages, for [`take`].
pub struct Editor {
    pub user_id: i64,
    pub user: String,
    pub since: i64,
}

/// What a new lock asks for.
pub struct Want<'a> {
    pub store: &'a str,
    pub path: &'a str,
    pub user_id: i64,
    pub user: &'a str,
    pub owner: &'a str,
    pub owner_href: bool,
    pub exclusive: bool,
    pub deep: bool,
    pub secs: u64,
}

/// A new lock, or who is in the way: a lock that clashes (an exclusive one either side; a deep
/// one's insides count), or somebody else editing it in osada's pages (`editors`).
pub fn take(w: &Want, editors: &[Editor]) -> Result<Lock, Holder> {
    let mut m = held();
    // what the asker checked out is theirs to open in a program too
    let clash = m.values().filter(|l| covers(l, w.store, w.path) || (w.deep && inside(l, w.store, w.path))).find(|l| (l.exclusive || w.exclusive) && !(l.checkout && l.user_id == w.user_id));
    if let Some(l) = clash {
        return Err(Holder { user: l.user.clone(), app: l.app(), since: l.since, lock: Some(l.clone()) });
    }
    if let Some(e) = editors.iter().find(|e| e.user_id != w.user_id) {
        return Err(Holder { user: e.user.clone(), app: "osada (in the browser)".into(), since: e.since, lock: None });
    }
    let mut each: HashMap<i64, usize> = HashMap::new();
    m.values().filter(|l| !l.checkout).for_each(|l| *each.entry(l.user_id).or_default() += 1);
    let whose = if each.get(&w.user_id).is_some_and(|n| *n >= MAX_EACH) {
        Some(w.user_id)
    } else if m.len() >= MAX_LOCKS {
        each.iter().max_by_key(|(_, n)| **n).map(|(u, _)| *u)
    } else {
        None
    };
    if let Some(u) = whose {
        // (never what is checked out: that is kept for days)
        let k = m.iter().filter(|(_, l)| l.user_id == u && !l.checkout).min_by_key(|(_, l)| l.since).map(|(k, _)| k.clone());
        k.and_then(|k| m.remove(&k));
    }
    let mut r = [0u8; 16];
    rand::RngCore::fill_bytes(&mut rand::thread_rng(), &mut r);
    let token = format!(
        "urn:uuid:{}-{}-4{}-a{}-{}",
        hex::encode(&r[0..4]),
        hex::encode(&r[4..6]),
        &hex::encode(&r[6..8])[1..],
        &hex::encode(&r[8..10])[1..],
        hex::encode(&r[10..16])
    );
    let l = Lock {
        token: token.clone(),
        store: w.store.into(),
        path: w.path.into(),
        user_id: w.user_id,
        user: w.user.into(),
        owner: w.owner.chars().take(400).collect(),
        owner_href: w.owner_href,
        exclusive: w.exclusive,
        deep: w.deep,
        secs: w.secs,
        since: (now_ms() / 1000) as i64,
        until_ms: now_ms() + w.secs * 1000,
        checkout: false,
    };
    m.insert(token, l.clone());
    Ok(l)
}

/// A lock turned into its person's checkout until `until_ms`, or one kept from before a restart.
pub fn check_out(mut l: Lock, until_ms: u64) -> Lock {
    l.checkout = true;
    l.until_ms = until_ms;
    LOCKS.lock().unwrap_or_else(|e| e.into_inner()).insert(l.token.clone(), l.clone());
    l
}

/// Whether this person has as much checked out as one may.
pub fn many_checked_out(user_id: i64) -> bool {
    held().values().filter(|l| l.checkout && l.user_id == user_id).count() >= MAX_EACH
}

/// Everything checked out now.
pub fn checked_out() -> Vec<Lock> {
    held().values().filter(|l| l.checkout).cloned().collect()
}

/// Gives a checkout back, whoever asks (checkout.rs looked at whether they may).
pub fn give_back(token: &str) -> Option<Lock> {
    let mut m = held();
    if m.get(token).is_some_and(|l| l.checkout) { m.remove(token) } else { None }
}

/// `path` moved to `to` in the same storage: what is checked out goes along.
pub fn moved(store: &str, path: &str, to: &str) {
    for l in held().values_mut().filter(|l| l.checkout && inside(l, store, path)) {
        l.path = format!("{to}{}", &l.path[path.trim_end_matches('/').len()..]);
    }
}

/// The lock `token` of `user_id` again for `secs`; None: no such lock (gone, or not theirs).
pub fn refresh(token: &str, user_id: i64, secs: u64) -> Option<Lock> {
    let mut m = held();
    let l = m.get_mut(token).filter(|l| l.user_id == user_id)?;
    l.secs = secs;
    l.until_ms = now_ms() + secs * 1000;
    Some(l.clone())
}

/// The lock with this token, whoever has it.
pub fn get(token: &str) -> Option<Lock> {
    held().get(token).cloned()
}

/// Ends the lock `token` of `user_id`.
pub fn release(token: &str, user_id: i64) -> Option<Lock> {
    let mut m = held();
    if m.get(token).is_some_and(|l| l.user_id == user_id) {
        return m.remove(token);
    }
    None
}

/// `path` (and what was in it) was deleted or moved away: its locks go with it.
pub fn forget(store: &str, path: &str) {
    held().retain(|_, l| l.checkout || !inside(l, store, path));
}

/// The locks on the entries of folder `dir`, by name (a listing's marks); a deep lock of the folder
/// or above it marks every entry.
pub fn in_dir(store: &str, dir: &str) -> (HashMap<String, Lock>, Option<Lock>) {
    let m = held();
    let mut out = HashMap::new();
    let mut all = None;
    for l in m.values().filter(|l| l.store == store) {
        if l.deep && within(dir, &l.path) {
            all = Some(l.clone());
            continue;
        }
        let Some(rest) = (if dir == "/" { l.path.strip_prefix('/') } else { l.path.strip_prefix(dir).and_then(|r| r.strip_prefix('/')) }) else { continue };
        if !rest.is_empty() && !rest.contains('/') {
            out.insert(rest.to_string(), l.clone());
        }
    }
    (out, all)
}

/// The tokens a request carries in its `If` header (`(<urn:uuid:…>)`, tagged or not, `Not` ones
/// left out); the etags in it are not looked at.
pub fn tokens(if_header: Option<&str>) -> Vec<String> {
    let Some(h) = if_header else { return Vec::new() };
    let mut out = Vec::new();
    // only what is inside the lists ( … ): a tag (<http://…>) before a list is a resource
    let mut depth = 0;
    let mut not = false;
    let mut i = 0;
    let b = h.as_bytes();
    while i < b.len() {
        match b[i] {
            b'(' => {
                depth += 1;
                not = false;
            }
            b')' => depth -= 1,
            b'[' => {
                // an etag: skip it whole (it may hold < >)
                while i < b.len() && b[i] != b']' {
                    i += 1;
                }
            }
            b'<' if depth > 0 => {
                let end = h[i..].find('>').map_or(b.len(), |e| i + e);
                let tok = h[i + 1..end].trim();
                if !not && !tok.is_empty() {
                    out.push(tok.to_string());
                }
                not = false;
                i = end;
            }
            b'N' | b'n' if depth > 0 && h[i..].len() >= 3 && h[i..i + 3].eq_ignore_ascii_case("not") => {
                not = true;
                i += 2;
            }
            _ => {}
        }
        i += 1;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn want<'a>(store: &'a str, path: &'a str, uid: i64, exclusive: bool, deep: bool) -> Want<'a> {
        Want { store, path, user_id: uid, user: "u", owner: "LibreOffice", owner_href: false, exclusive, deep, secs: 60 }
    }

    #[test]
    fn the_tokens_of_an_if_header() {
        assert!(tokens(None).is_empty());
        assert_eq!(tokens(Some("(<urn:uuid:1>)")), vec!["urn:uuid:1"]);
        assert_eq!(tokens(Some("<http://h/dav/a> (<urn:uuid:2> [\"e<>\"]) (Not <urn:uuid:3>)")), vec!["urn:uuid:2"]);
        assert_eq!(tokens(Some("(<opaquelocktoken:x>) (<urn:uuid:y>)")), vec!["opaquelocktoken:x", "urn:uuid:y"]);
        assert_eq!(tokens(Some("([\"etag\"])")), Vec::<String>::new());
    }

    #[test]
    fn timeouts() {
        assert_eq!(timeout(None), DEFAULT_SECS);
        assert_eq!(timeout(Some("Second-120")), 120);
        assert_eq!(timeout(Some("Infinite, Second-4100000000")), MAX_SECS);
        assert_eq!(timeout(Some("Second-99999")), MAX_SECS);
        assert_eq!(timeout(Some("bogus")), DEFAULT_SECS);
    }

    #[test]
    fn locks_clash_hold_and_go() {
        let s = "lt-store-1";
        let a = take(&want(s, "/d/a.odt", 1, true, false), &[]).unwrap();
        assert!(a.token.starts_with("urn:uuid:") && a.token.len() == 45, "{}", a.token);
        // the same file again, by anyone: no
        let h = take(&want(s, "/d/a.odt", 2, true, false), &[]).unwrap_err();
        assert_eq!(h.app, "LibreOffice");
        assert!(take(&want(s, "/d/a.odt", 1, false, false), &[]).is_err());
        // a deep lock of the folder: no (a.odt inside is locked); another file: yes
        assert!(take(&want(s, "/d", 2, true, true), &[]).is_err());
        let b = take(&want(s, "/d/b.odt", 2, true, false), &[]).unwrap();
        // changes: only the owner with the token
        assert!(may_change(s, "/d/a.odt", false, 1, &[a.token.clone()]).is_ok());
        assert!(may_change(s, "/d/a.odt", false, 1, &[]).is_err());
        assert!(may_change(s, "/d/a.odt", false, 2, &[a.token.clone()]).is_err());
        // the folder deleted: both locks are in the way; another folder: none
        assert_eq!(blocking(s, "/d", true).len(), 2);
        assert!(blocking(s, "/e", true).is_empty());
        assert!(web_check(s, "/d/a.odt", false, 1).unwrap_err().msg.contains("has it open in LibreOffice"));
        // the listing's marks
        let (names, all) = in_dir(s, "/d");
        assert!(names.contains_key("a.odt") && names.contains_key("b.odt") && all.is_none());
        // refresh and release are the owner's
        assert!(refresh(&a.token, 2, 60).is_none());
        assert!(refresh(&a.token, 1, 120).is_some_and(|l| l.secs == 120));
        assert!(release(&a.token, 2).is_none());
        assert!(release(&a.token, 1).is_some());
        assert!(may_change(s, "/d/a.odt", false, 2, &[]).is_ok());
        // moved away: gone
        forget(s, "/d");
        assert!(get(&b.token).is_none());
    }

    #[test]
    fn shared_locks_and_editors() {
        let s = "lt-store-2";
        let a = take(&want(s, "/x.ods", 1, false, false), &[]).unwrap();
        // shared with shared: yes; exclusive: no
        assert!(take(&want(s, "/x.ods", 2, false, false), &[]).is_ok());
        assert!(take(&want(s, "/x.ods", 3, true, false), &[]).is_err());
        release(&a.token, 1);
        // somebody else editing in the browser: no lock, and who it is
        let ed = [Editor { user_id: 7, user: "petr".into(), since: 5 }];
        let h = take(&want(s, "/y.ods", 1, true, false), &ed).unwrap_err();
        assert!(h.user == "petr" && h.lock.is_none());
        // the asker's own editing is not in the way
        assert!(take(&want(s, "/y.ods", 7, true, false), &ed).is_ok());
        // a deep lock of the root marks everything
        let r = take(&want(s, "/", 9, true, true), &[]).err();
        assert!(r.is_some(), "x.ods and y.ods are locked inside");
    }

    #[test]
    fn checked_out_is_its_persons_everywhere() {
        let s = "lt-store-3";
        let l = take(&want(s, "/c.docx", 1, true, false), &[]).unwrap();
        let l = check_out(l, now_ms() + 5 * 86_400_000);
        assert!(l.json(1)["checkout"].is_u64());
        // theirs without a token, in the pages too; nobody else's
        assert!(may_change(s, "/c.docx", false, 1, &[]).is_ok());
        assert!(web_check(s, "/c.docx", false, 1).is_ok());
        assert!(web_check(s, "/c.docx", false, 2).unwrap_err().msg.contains("checked it out"));
        assert!(may_change(s, "/c.docx", false, 2, std::slice::from_ref(&l.token)).is_err());
        // they open it in a program as well
        let p = take(&want(s, "/c.docx", 1, true, false), &[]).unwrap();
        assert!(release(&p.token, 1).is_some());
        assert!(take(&want(s, "/c.docx", 2, true, false), &[]).is_err());
        // renamed: still checked out
        moved(s, "/c.docx", "/d.docx");
        assert!(web_check(s, "/d.docx", false, 2).is_err() && web_check(s, "/c.docx", false, 2).is_ok());
        assert!(checked_out().iter().any(|x| x.token == l.token));
        assert!(give_back(&l.token).is_some() && web_check(s, "/d.docx", false, 2).is_ok());
    }
}
