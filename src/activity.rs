//! Who does what, from which session and address (Round 27): every line a node writes about a
//! person's request carries the session it came with, so that everything a sign-in led to can be
//! put together (admin → query → chain).
//!
//! - A session's id is a one-way hash of its token ([`sid_of`]): the auth log's `sign_in` says it,
//!   and any node that sees the cookie (an edge relaying the request, home answering it) writes it
//!   in its lines without knowing the session; a token used after its session ended, or from
//!   another address, shows up under the same id.
//! - While a request is answered, who asks (the session, the address, the browser) is kept for the
//!   code below it ([`scope`], [`current`]): file lines and action lines pick it up from there.
//! - The `actions` dataset: what people do besides files, signing in and administration (chat,
//!   shares, other programs' sign-ins through osada, mail sent), at the files log's level.

use std::{future::Future, net::IpAddr};

use axum::http::{HeaderMap, header};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

/// A session's id from its token.
pub fn sid_of(token: &str) -> String {
    let mut h = Sha256::new();
    h.update(b"shelf.session\0");
    h.update(token.as_bytes());
    hex::encode(&h.finalize()[..16])
}

/// Whether a cookie of this name is a session's: osada 0.1's (`shelf`, or OSADA_COOKIE), a node's
/// own (`shelf2_<node>`), `osada`.
pub fn is_session_cookie(name: &str) -> bool {
    name == "shelf" || name == "osada" || name.starts_with("shelf2_") || name == crate::osada1::auth::cookie_name()
}

/// The session the request's cookies stand for (good or not).
pub fn sid_in(h: &HeaderMap) -> Option<String> {
    h.get_all(header::COOKIE).iter().filter_map(|v| v.to_str().ok()).flat_map(|v| v.split(';')).find_map(|kv| {
        let (k, v) = kv.trim().split_once('=')?;
        (is_session_cookie(k) && v.len() >= 16).then(|| sid_of(v))
    })
}

/// The session an answer starts (its Set-Cookie with a token, at a sign-in).
pub fn sid_set(h: &HeaderMap) -> Option<String> {
    h.get_all(header::SET_COOKIE).iter().filter_map(|v| v.to_str().ok()).find_map(|c| {
        let first = c.split(';').next()?;
        let (k, v) = first.trim().split_once('=')?;
        (is_session_cookie(k) && v.len() >= 16).then(|| sid_of(v))
    })
}

/// Who asks, while a request is answered.
#[derive(Clone, Debug, Default)]
pub struct Req {
    pub sid: Option<String>,
    pub client: Option<String>,
    pub ua: Option<String>,
}

impl Req {
    pub fn of(h: &HeaderMap, client: Option<IpAddr>) -> Req {
        Req {
            sid: sid_in(h),
            client: client.map(|c| c.to_canonical().to_string()),
            ua: h.get(header::USER_AGENT).and_then(|v| v.to_str().ok()).map(|v| v.chars().take(300).collect()),
        }
    }
}

tokio::task_local! {
    static REQ: Req;
}

/// Runs `f` with `r` as who asks.
pub async fn scope<F: Future>(r: Req, f: F) -> F::Output {
    REQ.scope(r, f).await
}

/// Who asks now (nobody: a default).
pub fn current() -> Req {
    REQ.try_with(Req::clone).unwrap_or_default()
}

/// A line of the `actions` dataset at `level` (1: changes, 2: standard, 3: reads too): `event` in
/// `app` by `user` on `target`; `reference` ties lines together (an OIDC grant, a chat room).
pub fn record(level: u8, app: &str, event: &str, user: &str, target: &str, detail: Value, reference: Option<&str>) {
    record_as(&current(), level, app, event, user, target, detail, reference)
}

/// The same for who asks as `r` says (a session known to the caller).
#[allow(clippy::too_many_arguments)]
pub fn record_as(r: &Req, level: u8, app: &str, event: &str, user: &str, target: &str, detail: Value, reference: Option<&str>) {
    if !crate::logstore::on("actions", level) {
        return;
    }
    crate::logstore::record(
        "actions",
        level,
        json!({
            "event": event, "app": app, "user": user, "sid": r.sid, "client": r.client, "target": target,
            "detail": if detail.is_null() { Value::Null } else if let Some(s) = detail.as_str() { Value::from(s) } else { Value::from(detail.to_string()) },
            "ref": reference, "ua": r.ua,
        }),
    );
}

/// Keys whose values are never written (secrets in what an administrator sends).
pub fn redact(v: &mut Value) {
    const SECRET: [&str; 8] = ["password", "secret", "token", "key", "pass", "otp", "code", "private"];
    match v {
        Value::Object(m) => {
            for (k, x) in m.iter_mut() {
                let lk = k.to_ascii_lowercase();
                if SECRET.iter().any(|s| lk.contains(s)) && !x.is_null() && !x.is_boolean() {
                    *x = Value::from("…");
                } else {
                    redact(x);
                }
            }
        }
        Value::Array(a) => a.iter_mut().for_each(redact),
        Value::String(s) if s.len() > 300 => {
            let mut end = 300;
            while !s.is_char_boundary(end) {
                end -= 1;
            }
            *s = format!("{}…", &s[..end]);
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_session_is_found_by_its_cookie_and_its_set_cookie() {
        let tok = "a".repeat(64);
        let sid = sid_of(&tok);
        assert_eq!(sid.len(), 32);
        assert_ne!(sid, sid_of(&"b".repeat(64)));
        let mut h = HeaderMap::new();
        h.insert(header::COOKIE, format!("x=1; shelf={tok}; y=2").parse().unwrap());
        assert_eq!(sid_in(&h).as_deref(), Some(sid.as_str()));
        let mut h = HeaderMap::new();
        h.insert(header::COOKIE, format!("shelf2_home={tok}").parse().unwrap());
        assert_eq!(sid_in(&h).as_deref(), Some(sid.as_str()));
        // another cookie, or an emptied one: no session
        let mut h = HeaderMap::new();
        h.insert(header::COOKIE, format!("other={tok}").parse().unwrap());
        h.append(header::COOKIE, "shelf=".parse().unwrap());
        assert_eq!(sid_in(&h), None);
        let mut h = HeaderMap::new();
        h.insert(header::SET_COOKIE, format!("shelf={tok}; Path=/; HttpOnly").parse().unwrap());
        assert_eq!(sid_set(&h).as_deref(), Some(sid.as_str()));
        let mut h = HeaderMap::new();
        h.insert(header::SET_COOKIE, "shelf=; Path=/; Max-Age=0".parse().unwrap());
        assert_eq!(sid_set(&h), None);
    }

    #[test]
    fn secrets_are_left_out() {
        let mut v = json!({ "name": "x", "client_secret": "s3", "users": [{ "password": "p", "admin": true }], "has_key": true, "redirect_uris": "https://a" });
        redact(&mut v);
        assert_eq!(v, json!({ "name": "x", "client_secret": "…", "users": [{ "password": "…", "admin": true }], "has_key": true, "redirect_uris": "https://a" }));
    }

    #[tokio::test]
    async fn who_asks_is_kept_while_answering() {
        assert!(current().sid.is_none());
        let r = Req { sid: Some("s1".into()), client: Some("203.0.113.5".into()), ua: None };
        let got = scope(r, async { current() }).await;
        assert_eq!(got.sid.as_deref(), Some("s1"));
        assert_eq!(got.client.as_deref(), Some("203.0.113.5"));
    }
}
