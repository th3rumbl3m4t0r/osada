//! The web listeners (Round 66): how many connections there may be, and for how long one may take
//! over saying what it wants.
//!
//! axum's own server lets a client open a connection, send a header a minute and hold it for ever,
//! as many as there are file descriptors. Here a request's head comes within [`HEAD`], a network has
//! at most [`EACH`] connections (Cloudflare's, which are many visitors', and this machine's own do
//! not count so), and all of them together stay well below the descriptors the process has.

use std::{
    collections::HashMap,
    net::{IpAddr, SocketAddr},
    pin::{pin, Pin},
    sync::{Mutex, OnceLock},
    task::{Context, Poll},
    time::Duration,
};

use axum::{body::Body, extract::connect_info::ConnectInfo, Router};
use hyper::{body::Incoming, service::service_fn, Request};
use hyper_util::rt::{TokioIo, TokioTimer};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio_util::sync::CancellationToken;
use tower::ServiceExt;

use crate::osada1::edge::PeerAddr;

/// The head of a request, and the wait for the next one on the same connection.
pub const HEAD: Duration = Duration::from_secs(75);
/// Connections of one address (of a /64 for IPv6) at once; ten times that from a private network,
/// where a proxy of one's own may stand in front.
const EACH: usize = 400;

struct Counts {
    all: usize,
    by: HashMap<String, usize>,
}

static OPEN: Mutex<Option<Counts>> = Mutex::new(None);

/// All of them: half the descriptors the process may have, 16384 at most.
fn most() -> usize {
    static M: OnceLock<usize> = OnceLock::new();
    *M.get_or_init(|| {
        // SAFETY: a zeroed rlimit is valid, the pointer lives through the call
        let mut l: libc::rlimit = unsafe { std::mem::zeroed() };
        let mut have = if unsafe { libc::getrlimit(libc::RLIMIT_NOFILE, &mut l) } == 0 { l.rlim_cur as usize } else { 1024 };
        // (a shell's soft limit is 1024; what it may be is far more)
        let more = l.rlim_max.min(65536);
        if l.rlim_cur < more {
            l.rlim_cur = more;
            // SAFETY: as above
            if unsafe { libc::setrlimit(libc::RLIMIT_NOFILE, &l) } == 0 {
                have = more as usize;
            }
        }
        (have / 2).clamp(256, 16384)
    })
}

/// One connection's place, until it is dropped.
#[derive(Debug)]
pub struct Slot(String);

/// A place for a connection from `ip`; None: it has as many as it may have, or all have.
pub fn slot(ip: IpAddr) -> Option<Slot> {
    let near = match ip.to_canonical() {
        IpAddr::V4(a) => a.is_private(),
        IpAddr::V6(a) => a.is_unique_local(),
    };
    slot_of(ip, if near { 10 * EACH } else { EACH }, most())
}

fn slot_of(ip: IpAddr, each: usize, most: usize) -> Option<Slot> {
    let ip = ip.to_canonical();
    let many = ip.is_loopback() || crate::accesslog::is_cloudflare(ip);
    let net = crate::limiter::net(ip);
    let mut g = OPEN.lock().unwrap_or_else(|e| e.into_inner());
    let c = g.get_or_insert_with(|| Counts { all: 0, by: HashMap::new() });
    let n = c.by.get(&net).copied().unwrap_or(0);
    if c.all >= most || (n >= each && !many) {
        return None;
    }
    c.all += 1;
    c.by.insert(net.clone(), n + 1);
    Some(Slot(net))
}

impl Drop for Slot {
    fn drop(&mut self) {
        let mut g = OPEN.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(c) = g.as_mut() {
            c.all = c.all.saturating_sub(1);
            if let Some(n) = c.by.get_mut(&self.0) {
                *n -= 1;
                if *n == 0 {
                    c.by.remove(&self.0);
                }
            }
        }
    }
}

/// A connection with its place.
pub struct Held<T>(pub T, pub Slot);

impl<T: AsyncRead + Unpin> AsyncRead for Held<T> {
    fn poll_read(mut self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &mut ReadBuf<'_>) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.0).poll_read(cx, buf)
    }
}

impl<T: AsyncWrite + Unpin> AsyncWrite for Held<T> {
    fn poll_write(mut self: Pin<&mut Self>, cx: &mut Context<'_>, b: &[u8]) -> Poll<std::io::Result<usize>> {
        Pin::new(&mut self.0).poll_write(cx, b)
    }
    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.0).poll_flush(cx)
    }
    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.0).poll_shutdown(cx)
    }
    fn poll_write_vectored(mut self: Pin<&mut Self>, cx: &mut Context<'_>, b: &[std::io::IoSlice<'_>]) -> Poll<std::io::Result<usize>> {
        Pin::new(&mut self.0).poll_write_vectored(cx, b)
    }
    fn is_write_vectored(&self) -> bool {
        self.0.is_write_vectored()
    }
}

/// Where connections come from: the places are taken here.
pub trait Accept: Send + 'static {
    type Io: AsyncRead + AsyncWrite + Unpin + Send + 'static;
    /// The connections are https (hostcookie.rs).
    const HTTPS: bool = false;
    fn next(&mut self) -> impl std::future::Future<Output = (Held<Self::Io>, SocketAddr)> + Send;
}

impl Accept for tokio::net::TcpListener {
    type Io = tokio::net::TcpStream;
    async fn next(&mut self) -> (Held<Self::Io>, SocketAddr) {
        loop {
            match self.accept().await {
                Ok((s, peer)) => {
                    if let Some(p) = slot(peer.ip()) {
                        return (Held(s, p), peer);
                    }
                }
                // (out of descriptors, most likely)
                Err(e) => {
                    tracing::warn!("http listener: {e}");
                    tokio::time::sleep(Duration::from_millis(200)).await;
                }
            }
        }
    }
}

/// `app` on `listener` until `stop`; then the requests under way are finished.
pub async fn serve<L: Accept>(listener: L, app: Router, stop: Option<CancellationToken>) -> std::io::Result<()> {
    serve_with(listener, app, stop, HEAD).await
}

async fn serve_with<L: Accept>(mut listener: L, app: Router, stop: Option<CancellationToken>, head: Duration) -> std::io::Result<()> {
    let stop = stop.unwrap_or_default();
    // each connection has a sender: when they are all gone, so are the connections
    let (open, mut gone) = tokio::sync::mpsc::channel::<()>(1);
    loop {
        let (io, peer) = tokio::select! {
            c = listener.next() => c,
            () = stop.cancelled() => break,
        };
        let (app, stop, open) = (app.clone(), stop.clone(), open.clone());
        tokio::spawn(async move {
            let _open = open;
            let service = service_fn(move |req: Request<Incoming>| {
                let mut req = req.map(Body::new);
                req.extensions_mut().insert(ConnectInfo(PeerAddr(peer)));
                if L::HTTPS {
                    crate::hostcookie::arriving(req.headers_mut());
                }
                let answer = app.clone().oneshot(req);
                async move {
                    let mut r = answer.await?;
                    if L::HTTPS {
                        crate::hostcookie::leaving(r.headers_mut());
                    }
                    Ok::<_, std::convert::Infallible>(r)
                }
            });
            let conn = hyper::server::conn::http1::Builder::new().timer(TokioTimer::new()).header_read_timeout(head).serve_connection(TokioIo::new(io), service).with_upgrades();
            let mut conn = pin!(conn);
            let r = tokio::select! {
                r = conn.as_mut() => r,
                () = stop.cancelled() => {
                    conn.as_mut().graceful_shutdown();
                    conn.await
                }
            };
            if let Err(e) = r {
                tracing::trace!("http from {peer}: {e}");
            }
        });
    }
    drop((listener, open));
    let _ = gone.recv().await;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    #[test]
    fn places() {
        let ip: IpAddr = "198.51.100.77".parse().unwrap();
        let v: Vec<Slot> = (0..3).map(|_| slot_of(ip, 3, 1000).unwrap()).collect();
        assert!(slot_of(ip, 3, 1000).is_none());
        assert!(slot_of("::ffff:198.51.100.77".parse().unwrap(), 3, 1000).is_none(), "the same address");
        assert!(slot_of("198.51.100.78".parse().unwrap(), 3, 1000).is_some());
        drop(v);
        assert!(slot_of(ip, 3, 1000).is_some());
        let a = slot_of("2001:db8:9:9::1".parse().unwrap(), 1, 1000).unwrap();
        assert!(slot_of("2001:db8:9:9:ffff::2".parse().unwrap(), 1, 1000).is_none(), "a /64 is one");
        drop(a);
        let lo: Vec<_> = (0..5).map(|_| slot_of("127.0.0.1".parse().unwrap(), 3, 1000).unwrap()).collect();
        assert_eq!(lo.len(), 5);
        assert!(slot_of(ip, 3, 0).is_none());
    }

    #[tokio::test]
    async fn a_slow_head_ends_and_a_stop_waits() {
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let at = l.local_addr().unwrap();
        let app = Router::new().route(
            "/",
            axum::routing::get(|ConnectInfo(PeerAddr(p)): ConnectInfo<PeerAddr>| async move {
                tokio::time::sleep(Duration::from_millis(300)).await;
                p.ip().to_string()
            }),
        );
        let stop = CancellationToken::new();
        let server = tokio::spawn(serve_with(l, app, Some(stop.clone()), Duration::from_millis(400)));
        let t = std::time::Instant::now();
        let mut slow = tokio::net::TcpStream::connect(at).await.unwrap();
        slow.write_all(b"GET / HTTP/1.1\r\nhost: x\r\nx-a: ").await.unwrap();
        let mut b = Vec::new();
        let _ = slow.read_to_end(&mut b).await;
        assert!(t.elapsed() < Duration::from_secs(3) && !b.starts_with(b"HTTP/1.1 200"), "{}", String::from_utf8_lossy(&b));
        let mut c = tokio::net::TcpStream::connect(at).await.unwrap();
        c.write_all(b"GET / HTTP/1.1\r\nhost: x\r\n\r\n").await.unwrap();
        tokio::time::sleep(Duration::from_millis(100)).await;
        stop.cancel();
        let mut b = Vec::new();
        c.read_to_end(&mut b).await.unwrap();
        assert!(String::from_utf8_lossy(&b).ends_with("127.0.0.1"), "{}", String::from_utf8_lossy(&b));
        tokio::time::timeout(Duration::from_secs(3), server).await.unwrap().unwrap().unwrap();
    }
}
