//! How often a password may be tried (Round 66; before it, the pages of 0.2 and of 0.1 each counted
//! for themselves). Counted over the last quarter hour, before the password is looked at (so that a
//! hundred tries sent at once are a hundred, not one):
//!
//! - an account from one network: 10 failures;
//! - one network, whatever the accounts: 50;
//! - an account from everywhere: 200; then only networks the account has a session from may still
//!   try, so that strangers can slow a guess down but not lock its owner out.
//!
//! A network is an IPv4 address or an IPv6 /64 (what one customer gets: counting single addresses
//! there counts nothing).
//!
//! A password check costs 19 MiB and some 20 ms on purpose; [`slow`] lets only a few run at once.

use std::{
    collections::HashMap,
    net::IpAddr,
    sync::Mutex,
    time::{Duration, Instant},
};

const WINDOW: Duration = Duration::from_secs(15 * 60);
const ACCOUNT_AND_NET: u32 = 10;
const NET: u32 = 50;
const ACCOUNT: u32 = 200;
/// Counters kept at most; past it the oldest go.
const KEPT: usize = 50_000;

/// The network an address counts as.
pub fn net(ip: IpAddr) -> String {
    match ip.to_canonical() {
        IpAddr::V4(a) => a.to_string(),
        IpAddr::V6(a) => {
            let s = a.segments();
            format!("{:x}:{:x}:{:x}:{:x}::/64", s[0], s[1], s[2], s[3])
        }
    }
}

/// The one all ways of signing in count in: osada 0.1's, 0.2's and the changes that ask for the
/// password again (two of them would be twice the guesses).
pub fn shared() -> &'static Limiter {
    static ONE: std::sync::OnceLock<Limiter> = std::sync::OnceLock::new();
    ONE.get_or_init(Limiter::default)
}

#[derive(Default)]
pub struct Limiter(Mutex<HashMap<String, (u32, Instant)>>);

impl Limiter {
    fn keys(name: &str, ip: IpAddr) -> [(String, u32); 3] {
        // a name is as long as the asker likes: its hash is not
        let name = crate::osada1::crypto::sha256_hex(name);
        let name = &name[..24];
        let net = net(ip);
        [(format!("a {name} {net}"), ACCOUNT_AND_NET), (format!("n {net}"), NET), (format!("u {name}"), ACCOUNT)]
    }

    /// One try more for `name` from `ip`, if it may; `known`: whether the account has a session
    /// from that network.
    pub fn take(&self, name: &str, ip: IpAddr, known: impl FnOnce() -> bool) -> bool {
        let mut m = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if m.len() >= KEPT {
            m.retain(|_, (_, at)| at.elapsed() < WINDOW);
            while m.len() >= KEPT {
                let Some(oldest) = m.iter().min_by_key(|(_, (_, at))| *at).map(|(k, _)| k.clone()) else { break };
                m.remove(&oldest);
            }
        }
        let keys = Self::keys(name, ip);
        let count = |m: &HashMap<String, (u32, Instant)>, k: &str| m.get(k).filter(|(_, at)| at.elapsed() < WINDOW).map_or(0, |(n, _)| *n);
        let full: Vec<bool> = keys.iter().map(|(k, max)| count(&m, k) >= *max).collect();
        if full[0] || full[1] || (full[2] && !known()) {
            return false;
        }
        for (k, _) in keys {
            let e = m.entry(k).or_insert((0, Instant::now()));
            if e.1.elapsed() >= WINDOW {
                *e = (0, Instant::now());
            }
            e.0 += 1;
        }
        true
    }

    /// The try was right: it does not count, nor do the account's failures from there.
    pub fn right(&self, name: &str, ip: IpAddr) {
        let mut m = self.0.lock().unwrap_or_else(|e| e.into_inner());
        let [(own, _), (net, _), (user, _)] = Self::keys(name, ip);
        m.remove(&own);
        for k in [net, user] {
            if let Some(e) = m.get_mut(&k) {
                e.0 = e.0.saturating_sub(1);
            }
        }
    }
}

/// Runs a password's hashing off the async threads, a few at a time: a flood of sign-ins waits in
/// line instead of taking all memory.
pub async fn slow<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> Result<T, String> {
    static LINE: std::sync::OnceLock<tokio::sync::Semaphore> = std::sync::OnceLock::new();
    let line = LINE.get_or_init(|| tokio::sync::Semaphore::new(std::thread::available_parallelism().map_or(2, |n| n.get()).clamp(2, 8)));
    let _turn = line.acquire().await.map_err(|e| e.to_string())?;
    tokio::task::spawn_blocking(f).await.map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ip(s: &str) -> IpAddr {
        s.parse().unwrap()
    }

    #[test]
    fn tries() {
        let l = Limiter::default();
        for _ in 0..10 {
            assert!(l.take("anna", ip("192.0.2.1"), || false));
        }
        assert!(!l.take("anna", ip("192.0.2.1"), || false), "ten from one network");
        assert!(l.take("anna", ip("192.0.2.2"), || false), "another is not locked out");
        assert!(l.take("ben", ip("192.0.2.1"), || false), "nor another account");
        // one network, whatever the account
        for i in 0..39 {
            assert!(l.take(&format!("u{i}"), ip("192.0.2.1"), || false), "{i}");
        }
        assert!(!l.take("carl", ip("192.0.2.1"), || false), "fifty from one network");
        // an IPv6 customer has a /64
        for i in 0..10 {
            assert!(l.take("dora", ip(&format!("2001:db8:1:2::{i:x}")), || false));
        }
        assert!(!l.take("dora", ip("2001:db8:1:2:ffff::1"), || false));
        assert!(l.take("dora", ip("2001:db8:1:3::1"), || false));
        assert_eq!(net(ip("::ffff:192.0.2.1")), "192.0.2.1");
    }

    #[test]
    fn from_everywhere() {
        let l = Limiter::default();
        for i in 0..200 {
            assert!(l.take("anna", ip(&format!("10.0.{}.{}", i / 10, i % 10)), || false), "{i}");
        }
        assert!(!l.take("anna", ip("10.9.9.9"), || false), "a guess spread over networks is slowed down");
        assert!(l.take("anna", ip("10.9.9.9"), || true), "but not where the account is signed in");
        l.right("anna", ip("10.9.9.9"));
        assert!(l.take("anna", ip("10.9.9.9"), || true));
    }
}
