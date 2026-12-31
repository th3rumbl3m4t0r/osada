//! The session's cookie on https is `__Host-<name>` (Round 66). A browser takes a cookie of that
//! name only from the host itself, over https; one with a plain name any site next to it may set
//! (`Domain=` the name they share), a page somebody keeps on osada itself included: whoever opened
//! such a page went on in an account of its author's, and put their files there.
//!
//! The translation is at the https listener (serve.rs), before anything reads a cookie: inside, and
//! on the node links, the names stay plain. Over plain http browsers take no such cookie.

use axum::http::{header, HeaderMap, HeaderValue};

use crate::activity::is_session_cookie;

const PRE: &str = "__Host-";
/// Until then a cookie with the plain name still counts when there is no other: the sessions from
/// before this, which last 30 days (2027-02-10).
const PLAIN_UNTIL: u64 = 1_802_217_600;

fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// A request's cookies, as the rest of osada knows them.
pub fn arriving(h: &mut HeaderMap) {
    arriving_at(h, now());
}

fn arriving_at(h: &mut HeaderMap, now: u64) {
    let pairs: Vec<(String, String)> = h
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(';'))
        .map(|kv| kv.trim().split_once('=').map_or((kv.trim().to_string(), None), |(k, v)| (k.trim().to_string(), Some(v))))
        .filter_map(|(k, v)| v.map(|v| (k, v.to_string())))
        .collect();
    let own = |k: &str| k.strip_prefix(PRE).filter(|k| is_session_cookie(k)).map(str::to_string);
    if !pairs.iter().any(|(k, _)| is_session_cookie(k) || own(k).is_some()) {
        return;
    }
    let hosts: Vec<String> = pairs.iter().filter_map(|(k, _)| own(k)).collect();
    let out: Vec<String> = pairs
        .iter()
        .filter_map(|(k, v)| match own(k) {
            Some(k) => Some(format!("{k}={v}")),
            None if is_session_cookie(k) && (hosts.contains(k) || now >= PLAIN_UNTIL) => None,
            None => Some(format!("{k}={v}")),
        })
        .collect();
    h.remove(header::COOKIE);
    if let Some(v) = (!out.is_empty()).then(|| HeaderValue::from_str(&out.join("; ")).ok()).flatten() {
        h.insert(header::COOKIE, v);
    }
}

/// An answer's: the session's under its name for the host, and the plain one of before gone.
pub fn leaving(h: &mut HeaderMap) {
    let set: Vec<HeaderValue> = h.get_all(header::SET_COOKIE).iter().cloned().collect();
    let session = |v: &HeaderValue| {
        let s = v.to_str().ok()?;
        let (k, rest) = s.split_once('=')?;
        let attr: Vec<String> = rest.split(';').skip(1).map(|a| a.trim().to_ascii_lowercase()).collect();
        let fits = is_session_cookie(k) && attr.iter().any(|a| a == "path=/") && !attr.iter().any(|a| a.starts_with("domain"));
        fits.then(|| (k.to_string(), format!("{PRE}{s}{}", if attr.iter().any(|a| a == "secure") { "" } else { "; Secure" })))
    };
    if !set.iter().any(|v| session(v).is_some()) {
        return;
    }
    h.remove(header::SET_COOKIE);
    for v in set {
        match session(&v) {
            Some((k, own)) => {
                for s in [format!("{k}=; Path=/; HttpOnly; SameSite=Lax; Max-Age=0; Secure"), own] {
                    if let Ok(v) = HeaderValue::from_str(&s) {
                        h.append(header::SET_COOKIE, v);
                    }
                }
            }
            None => {
                h.append(header::SET_COOKIE, v);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn after(lines: &[&str], now: u64) -> Option<String> {
        let mut h = HeaderMap::new();
        for l in lines {
            h.append(header::COOKIE, l.parse().unwrap());
        }
        arriving_at(&mut h, now);
        assert!(h.get_all(header::COOKIE).iter().count() <= lines.len());
        h.get(header::COOKIE).map(|v| v.to_str().unwrap().to_string())
    }

    #[test]
    fn the_hosts_own_cookie_wins() {
        let (before, later) = (PLAIN_UNTIL - 1, PLAIN_UNTIL);
        assert_eq!(after(&["shelf=planted; __Host-shelf=mine; a=1"], before).as_deref(), Some("shelf=mine; a=1"));
        assert_eq!(after(&["shelf=planted", "x=2; __Host-shelf=mine"], later).as_deref(), Some("x=2; shelf=mine"));
        // signed out in this browser: an empty one is not a reason to take the planted one
        assert_eq!(after(&["__Host-shelf=; shelf=planted"], before).as_deref(), Some("shelf="));
        assert_eq!(after(&["shelf=old; a=1"], before).as_deref(), Some("shelf=old; a=1"));
        assert_eq!(after(&["shelf=old; a=1"], later).as_deref(), Some("a=1"));
        assert_eq!(after(&["shelf=old"], later), None);
        assert_eq!(after(&["a=b=c; d"], later).as_deref(), Some("a=b=c; d"), "others are left as they came");
        assert_eq!(after(&["__Host-other=1"], later).as_deref(), Some("__Host-other=1"));
    }

    #[test]
    fn answers() {
        let set = |l: &[&str]| {
            let mut h = HeaderMap::new();
            l.iter().for_each(|l| {
                h.append(header::SET_COOKIE, l.parse().unwrap());
            });
            leaving(&mut h);
            h.get_all(header::SET_COOKIE).iter().map(|v| v.to_str().unwrap().to_string()).collect::<Vec<_>>()
        };
        let gone = "shelf=; Path=/; HttpOnly; SameSite=Lax; Max-Age=0; Secure";
        assert_eq!(set(&["shelf=abc; Path=/; HttpOnly; SameSite=Lax; Max-Age=9; Secure", "z=1"]), [gone, "__Host-shelf=abc; Path=/; HttpOnly; SameSite=Lax; Max-Age=9; Secure", "z=1"]);
        assert_eq!(set(&["shelf=abc; Path=/; HttpOnly"])[1], "__Host-shelf=abc; Path=/; HttpOnly; Secure");
        assert_eq!(set(&["shelf=abc; Path=/x", "z=1"]), ["shelf=abc; Path=/x", "z=1"]);
    }
}
