//! The webmail inside osada (Round 51): the owner wanted mail "under mail", without the trip to
//! the mail server's own name. osada serves maildot itself and passes its JMAP on, so the browser
//! only ever talks to osada:
//!
//! - `/mail`: osada's page with maildot in a frame (static1/app.js mailPage);
//! - `/mail/app/…`: maildot's files, from the package's `maildot-webmail-*.zip` (the newest in
//!   /usr/share/osada, or `OSADA_MAILDOT_ZIP`), read once; its index.html told where things are
//!   for the address the page was asked at: the server is `<origin>/mail/srv`, the sign-in is
//!   osada's own (the issuer of that address), the account page osada's /account;
//! - `/mail/srv/.well-known/jmap`, `/mail/srv/jmap/…`: the mail server's JMAP, through osada.
//!   maildot signs in at osada as before (client `maildot`, PKCE; its redirect address here is
//!   taken for that client without being registered) and sends its token. osada takes a request
//!   only with that token *and* the same person's osada session (a page elsewhere can send
//!   neither), then speaks to the mail server with a short token of its own for the person, as
//!   sendmail.rs does. Uploads, downloads and the event stream go through unbuffered.
//!
//! - Round 53, "webmail to follow the modern theme if it is selected, so it looks seamless": the
//!   page also loads `osada-look.js` (static1/maildot-look.js: the account's look from osada's
//!   copy in this browser, followed live) and `osada-look.css` (skin.css's modern look without its
//!   left menu, plus static1/maildot-look.css for maildot's panes); a theme's sheet comes after.
//!
//! The mail server sees osada's address instead of the person's; who may come from where is
//! osada's to decide (an account's allowed networks, auth.rs, apply to these requests too).

use std::collections::HashMap;
use std::io::Read;
use std::sync::{Arc, Mutex, OnceLock};

use axum::{
    body::Body,
    extract::{Extension, Path, State},
    http::{header, HeaderMap, HeaderValue, Method, StatusCode, Uri},
    response::{IntoResponse, Response},
    routing::{any, get},
    Router,
};
use futures_util::TryStreamExt;
use rusqlite::params;

use crate::osada1::{auth::User, crypto, edge::Remote, error::AppError, oidc, sendmail, tls::Https, App};

/* ---- osada's look in it (Round 53) ---- */

const SKIN_CSS: &str = include_str!("../../static1/skin.css");
const LOOK_CSS: &str = include_str!("../../static1/maildot-look.css");
const LOOK_JS: &str = include_str!("../../static1/maildot-look.js");
/// skin.css's part that makes osada's header into the left menu: not in the frame (osada's page
/// around it has the menu)
const FRAME_FROM: &str = "/* ---- the frame: the menu at the left";
const FRAME_TO: &str = "/* ---- what is on the pages ---- */";

/// osada-look.css and its version: skin.css without the frame, then maildot's parts.
fn look_css() -> &'static (String, String) {
    static CSS: OnceLock<(String, String)> = OnceLock::new();
    CSS.get_or_init(|| {
        let skin = match (SKIN_CSS.find(FRAME_FROM), SKIN_CSS.find(FRAME_TO)) {
            (Some(a), Some(b)) if a < b => format!("{}{}", &SKIN_CSS[..a], &SKIN_CSS[b..]),
            _ => SKIN_CSS.to_string(),
        };
        let css = format!("/* osada's look for the webmail: static1/skin.css without its left menu, then static1/maildot-look.css */\n{skin}\n{LOOK_CSS}");
        (css, version(&[SKIN_CSS, LOOK_CSS, LOOK_JS]))
    })
}

fn version(parts: &[&str]) -> String {
    use sha2::{Digest, Sha256};
    let mut h = Sha256::new();
    for p in parts {
        h.update(p.as_bytes());
    }
    hex::encode(h.finalize())[..12].to_string()
}

/// The page with osada's look: the sheet after maildot's own, the script in <head> (before the
/// first paint).
pub(crate) fn add_look(html: &str) -> String {
    let v = &look_css().1;
    let tags = format!("<link rel=\"stylesheet\" href=\"osada-look.css?v={v}\">\n<script src=\"osada-look.js?v={v}\"></script>\n");
    match html.find("</head>") {
        Some(i) => format!("{}{tags}{}", &html[..i], &html[i..]),
        None => html.to_string(),
    }
}

pub fn routes() -> Router<Arc<App>> {
    Router::new()
        .route("/mail/app", get(|| async { axum::response::Redirect::permanent("/mail/app/") }))
        .route("/mail/app/", get(index))
        .route("/mail/app/{name}", get(file))
        .route("/mail/srv/{*rest}", any(proxy))
}

/* ---- maildot's files ---- */

struct Bundle {
    files: HashMap<String, Vec<u8>>,
}

/// The zip to serve: OSADA_MAILDOT_ZIP, else the newest of the package's.
fn zip_path() -> Option<std::path::PathBuf> {
    if let Ok(p) = std::env::var("OSADA_MAILDOT_ZIP") {
        return Some(p.into());
    }
    let mut found: Vec<(Vec<u64>, std::path::PathBuf)> = std::fs::read_dir("/usr/share/osada")
        .ok()?
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().to_string();
            let v = name.strip_prefix("maildot-webmail-")?.strip_suffix(".zip")?.to_string();
            // 0.4.1-7e27905f: the version's numbers decide
            let nums = v.split(['.', '-']).map_while(|x| x.parse::<u64>().ok()).collect();
            Some((nums, e.path()))
        })
        .collect();
    found.sort();
    found.pop().map(|(_, p)| p)
}

/// A zip's files (stored or deflated; what maildot's build makes). Folders are skipped.
pub(crate) fn unzip(z: &[u8]) -> Result<HashMap<String, Vec<u8>>, String> {
    let u16_at = |i: usize| z.get(i..i + 2).map(|b| u16::from_le_bytes([b[0], b[1]]) as usize).ok_or("cut short");
    let u32_at = |i: usize| z.get(i..i + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize).ok_or("cut short");
    // the end of the central directory: the last signature within the comment's reach
    let from = z.len().saturating_sub(22 + 65_535);
    let end = (from..z.len().saturating_sub(21)).rev().find(|&i| z[i..i + 4] == [0x50, 0x4b, 0x05, 0x06]).ok_or("not a zip")?;
    let (count, mut at) = (u16_at(end + 10)?, u32_at(end + 16)?);
    let mut out = HashMap::new();
    for _ in 0..count {
        if z.get(at..at + 4) != Some(&[0x50, 0x4b, 0x01, 0x02]) {
            return Err("a damaged directory".into());
        }
        let (method, csize, size) = (u16_at(at + 10)?, u32_at(at + 20)?, u32_at(at + 24)?);
        let (n, e, c, local) = (u16_at(at + 28)?, u16_at(at + 30)?, u16_at(at + 32)?, u32_at(at + 42)?);
        let name = String::from_utf8_lossy(z.get(at + 46..at + 46 + n).ok_or("cut short")?).to_string();
        at += 46 + n + e + c;
        if name.ends_with('/') {
            continue;
        }
        if z.get(local..local + 4) != Some(&[0x50, 0x4b, 0x03, 0x04]) {
            return Err(format!("{name}: a damaged entry"));
        }
        let start = local + 30 + u16_at(local + 26)? + u16_at(local + 28)?;
        let raw = z.get(start..start + csize).ok_or("cut short")?;
        let data = match method {
            0 => raw.to_vec(),
            8 => {
                let mut v = Vec::with_capacity(size);
                flate2::read::DeflateDecoder::new(raw).take(64 << 20).read_to_end(&mut v).map_err(|e| format!("{name}: {e}"))?;
                v
            }
            m => return Err(format!("{name}: compression {m} is not read")),
        };
        if data.len() != size {
            return Err(format!("{name}: {} bytes, not {size}", data.len()));
        }
        out.insert(name, data);
    }
    Ok(out)
}

fn bundle() -> Option<&'static Bundle> {
    static B: OnceLock<Option<Bundle>> = OnceLock::new();
    B.get_or_init(|| {
        let p = zip_path()?;
        let read = std::fs::read(&p).map_err(|e| e.to_string()).and_then(|z| unzip(&z));
        match read {
            Ok(files) if files.contains_key("index.html") => {
                tracing::info!("the webmail: {} ({} files) at /mail", p.display(), files.len());
                Some(Bundle { files })
            }
            Ok(_) => {
                tracing::warn!("the webmail: {} has no index.html", p.display());
                None
            }
            Err(e) => {
                tracing::warn!("the webmail: {}: {e}", p.display());
                None
            }
        }
    })
    .as_ref()
}

/// Whether osada can show the webmail itself (the zip is there and there is a mail server).
pub fn available(app: &App) -> bool {
    sendmail::base(app).is_some() && bundle().is_some()
}

/// The address the page was asked at: `https://<host>` through the edge or the https listener,
/// `http://<host>` on the LAN.
fn origin(headers: &HeaderMap, remote: bool, https: bool) -> Option<String> {
    let host = headers.get(header::HOST)?.to_str().ok()?;
    let ok = !host.is_empty() && host.len() < 256 && host.bytes().all(|b| b.is_ascii_alphanumeric() || b"-.:[]".contains(&b));
    ok.then(|| format!("{}://{host}", if remote || https { "https" } else { "http" }))
}

fn attr(s: &str) -> String {
    s.replace('&', "&amp;").replace('"', "&quot;").replace('<', "&lt;").replace('>', "&gt;")
}

/// `<meta name="<name>" content="…">` with a new content (left as it is when there is none).
pub(crate) fn set_meta(html: &str, name: &str, value: &str) -> String {
    let key = format!("<meta name=\"{name}\" content=\"");
    let Some(i) = html.find(&key) else { return html.to_string() };
    let from = i + key.len();
    let Some(len) = html[from..].find('"') else { return html.to_string() };
    format!("{}{}{}", &html[..from], attr(value), &html[from + len..])
}

async fn index(State(app): State<Arc<App>>, remote: Option<Extension<Remote>>, https: Option<Extension<Https>>, headers: HeaderMap) -> Response {
    let (Some(b), Some(_)) = (bundle(), sendmail::base(&app)) else {
        return AppError::new(StatusCode::NOT_FOUND, "this osada has no webmail of its own").into_response();
    };
    let Some(origin) = origin(&headers, remote.is_some(), https.is_some()) else { return AppError::bad("no Host").into_response() };
    let iss = oidc::issuer_for(&app, remote.is_some(), https.is_some()).unwrap_or_default();
    let mut html = String::from_utf8_lossy(&b.files["index.html"]).to_string();
    for (k, v) in [
        ("maildot-server", format!("{origin}/mail/srv")),
        ("maildot-issuer", iss),
        ("maildot-account", format!("{origin}/account")),
        // osada's own page is around it
        ("maildot-portal", String::new()),
        ("maildot-portal-name", String::new()),
    ] {
        html = set_meta(&html, k, &v);
    }
    let html = add_look(&html);
    let mut r = Response::new(Body::from(html));
    let h = r.headers_mut();
    h.insert(header::CONTENT_TYPE, HeaderValue::from_static("text/html; charset=utf-8"));
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    // its own meta policy says the rest; only osada's pages may hold it in a frame
    h.insert(header::CONTENT_SECURITY_POLICY, HeaderValue::from_static("frame-ancestors 'self'"));
    r
}

async fn file(Path(name): Path<String>, uri: Uri) -> Response {
    let own = match name.as_str() {
        "osada-look.css" => Some((look_css().0.clone().into_bytes(), "text/css; charset=utf-8")),
        "osada-look.js" => Some((LOOK_JS.as_bytes().to_vec(), "text/javascript; charset=utf-8")),
        _ => None,
    };
    if let Some((data, mime)) = own {
        let mut r = Response::new(Body::from(data));
        let h = r.headers_mut();
        h.insert(header::CONTENT_TYPE, HeaderValue::from_static(mime));
        let versioned = uri.query().is_some_and(|q| q.starts_with("v=") || q.contains("&v="));
        h.insert(header::CACHE_CONTROL, HeaderValue::from_static(if versioned { "public, max-age=31536000, immutable" } else { "no-cache" }));
        return r;
    }
    let Some(data) = bundle().and_then(|b| b.files.get(&name)).filter(|_| name != "index.html") else {
        return AppError::not_found().into_response();
    };
    let mime = mime_guess::from_path(&name).first_or_octet_stream();
    let mut r = Response::new(Body::from(data.clone()));
    let h = r.headers_mut();
    if let Ok(v) = HeaderValue::from_str(mime.essence_str()) {
        h.insert(header::CONTENT_TYPE, v);
    }
    // the page asks for each file with its version (?v=); a file asked without may change
    let versioned = uri.query().is_some_and(|q| q.starts_with("v=") || q.contains("&v="));
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static(if versioned { "public, max-age=31536000, immutable" } else { "no-cache" }));
    r
}

/* ---- the mail server's JMAP, through osada ---- */

fn bearer(headers: &HeaderMap) -> Option<&str> {
    headers.get(header::AUTHORIZATION)?.to_str().ok()?.strip_prefix("Bearer ").map(str::trim).filter(|t| !t.is_empty())
}

/// Whether `token` is an access token osada gave the webmail's client for `user`, still good.
fn webmail_token(app: &App, token: &str, user: i64) -> Result<bool, AppError> {
    let n: i64 = app.db.with(|c| {
        c.query_row(
            "SELECT COUNT(*) FROM oidc_tokens t JOIN oidc_clients c ON c.id = t.client_id
             WHERE t.token_hash = ?1 AND t.kind = 'access' AND t.expires > ?2 AND t.user_id = ?3 AND c.name = ?4",
            params![crypto::sha256_hex(token), now(), user, sendmail::CLIENT],
            |r| r.get(0),
        )
    })?;
    Ok(n > 0)
}

fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

/// Whether the person may use the webmail: as /api/me decides (users.rs).
fn may_use(app: &App, user: &User) -> Result<bool, AppError> {
    let (sub, mail): (Option<String>, Option<String>) =
        app.db.with(|c| c.query_row("SELECT sub, mail FROM users WHERE id = ?1", [user.id], |r| Ok((r.get(0)?, r.get(1)?))))?;
    Ok(match app.bridge.as_ref().and_then(|b| b.mail_instance().map(|i| (b.clone(), i))) {
        Some((b, i)) => sub.is_some_and(|s| b.may_use_mail(&s, &i)),
        None => mail.is_some(),
    })
}

/// osada's own short token for the person at the mail server, kept while it has a minute left.
fn upstream_token(app: &App, user: &User) -> Result<String, AppError> {
    static KEPT: OnceLock<Mutex<HashMap<i64, (String, i64)>>> = OnceLock::new();
    let kept = KEPT.get_or_init(Default::default);
    let t = now();
    if let Some((tok, exp)) = kept.lock().unwrap_or_else(|e| e.into_inner()).get(&user.id) {
        if exp - t > 60 {
            return Ok(tok.clone());
        }
    }
    let tok = oidc::mint_access(app, user, sendmail::CLIENT, "openid email profile", 600)?;
    let mut k = kept.lock().unwrap_or_else(|e| e.into_inner());
    k.retain(|_, (_, exp)| *exp > t);
    k.insert(user.id, (tok.clone(), t + 600));
    Ok(tok)
}

fn client() -> &'static reqwest::Client {
    static C: OnceLock<reqwest::Client> = OnceLock::new();
    // no overall timeout: the event stream stays open
    C.get_or_init(|| reqwest::Client::builder().connect_timeout(std::time::Duration::from_secs(15)).build().expect("http client"))
}

const ASKED: [header::HeaderName; 6] =
    [header::CONTENT_TYPE, header::ACCEPT, header::RANGE, header::IF_NONE_MATCH, header::IF_MODIFIED_SINCE, header::CONTENT_LENGTH];
const ANSWERED: [header::HeaderName; 8] = [
    header::CONTENT_TYPE,
    header::CONTENT_DISPOSITION,
    header::CONTENT_LENGTH,
    header::CONTENT_RANGE,
    header::ACCEPT_RANGES,
    header::ETAG,
    header::LAST_MODIFIED,
    header::CACHE_CONTROL,
];

async fn proxy(State(app): State<Arc<App>>, user: User, method: Method, Path(rest): Path<String>, uri: Uri, headers: HeaderMap, body: Body) -> Response {
    match pass(&app, &user, method, &rest, &uri, &headers, body).await {
        Ok(r) => r,
        Err(e) => e.into_response(),
    }
}

async fn pass(app: &App, user: &User, method: Method, rest: &str, uri: &Uri, headers: &HeaderMap, body: Body) -> Result<Response, AppError> {
    // JMAP only: the session, the API, uploads, downloads, the event stream
    if !(rest == ".well-known/jmap" || rest.starts_with("jmap/") || rest == "jmap") || rest.contains("..") || rest.contains('\\') {
        return Err(AppError::not_found());
    }
    let Some(base) = sendmail::base(app) else { return Err(AppError::new(StatusCode::NOT_FOUND, "there is no mail server")) };
    let unauthorized = || {
        let mut r = AppError::unauthorized().into_response();
        r.headers_mut().insert(header::WWW_AUTHENTICATE, HeaderValue::from_static("Bearer error=\"invalid_token\""));
        r
    };
    let Some(token) = bearer(headers) else { return Ok(unauthorized()) };
    if !webmail_token(app, token, user.id)? {
        return Ok(unauthorized());
    }
    if !may_use(app, user)? {
        return Err(AppError::new(StatusCode::FORBIDDEN, "no access to the mail server"));
    }
    let up = upstream_token(app, user)?;
    // each (decoded) segment encoded again: "%2e%2e" stays a name and never becomes ".." on the
    // way (round 55, F8)
    const SEG: &percent_encoding::AsciiSet = &percent_encoding::NON_ALPHANUMERIC.remove(b'-').remove(b'_').remove(b'.').remove(b'~');
    let path: Vec<String> = rest.split('/').map(|s| percent_encoding::utf8_percent_encode(s, SEG).to_string()).collect();
    let url = format!("{base}/{}{}", path.join("/"), uri.query().map(|q| format!("?{q}")).unwrap_or_default());
    let m = reqwest::Method::from_bytes(method.as_str().as_bytes()).map_err(AppError::internal)?;
    let mut req = client().request(m, url).bearer_auth(up);
    for k in &ASKED {
        if let Some(v) = headers.get(k) {
            req = req.header(k.as_str(), v.as_bytes());
        }
    }
    if !matches!(method, Method::GET | Method::HEAD) {
        req = req.body(reqwest::Body::wrap_stream(body.into_data_stream()));
    }
    let r = req.send().await.map_err(|e| AppError::new(StatusCode::BAD_GATEWAY, format!("the mail server: {e}")))?;
    let status = StatusCode::from_u16(r.status().as_u16()).unwrap_or(StatusCode::BAD_GATEWAY);
    let mut out = Response::builder().status(status);
    for k in &ANSWERED {
        if let Some(v) = r.headers().get(k.as_str()).and_then(|v| HeaderValue::from_bytes(v.as_bytes()).ok()) {
            out = out.header(k, v);
        }
    }
    // a mail's attachment is never a page of osada's origin
    out = out.header(header::CONTENT_SECURITY_POLICY, "sandbox; default-src 'none'").header(header::X_CONTENT_TYPE_OPTIONS, "nosniff");
    let stream = r.headers().get("content-type").and_then(|v| v.to_str().ok()).is_some_and(|c| c.starts_with("text/event-stream"));
    if stream {
        out = out.header("x-accel-buffering", "no");
    }
    if status == StatusCode::UNAUTHORIZED {
        // the mail server refused osada's token (its key changed?): a new one next time
        tracing::warn!("the webmail: the mail server refused osada's token for {}", user.username);
    }
    out.body(Body::from_stream(r.bytes_stream().map_err(std::io::Error::other))).map_err(AppError::internal)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_look_is_added() {
        let (css, v) = look_css();
        assert!(SKIN_CSS.contains(FRAME_FROM) && SKIN_CSS.contains(FRAME_TO), "skin.css's frame markers");
        assert!(!css.contains("grid-template-columns: var(--sb-w)"), "no left menu in the frame");
        assert!(css.contains("html.skin-modern .win") && css.contains("html.skin-modern.theme-day") && css.contains(".mail-layout"));
        let h = add_look("<html><head><link rel=\"stylesheet\" href=\"app.css?v=1\">\n</head><body></body></html>");
        let (a, s, l) = (h.find("app.css").unwrap(), h.find(&format!("osada-look.css?v={v}")).unwrap(), h.find("osada-look.js").unwrap());
        assert!(a < s && s < l && l < h.find("</head>").unwrap(), "{h}");
        assert_eq!(add_look("no head"), "no head");
    }

    #[test]
    fn metas_are_filled_in() {
        let html = "<meta name=\"maildot-server\" content=\"\">\n<meta name=\"maildot-issuer\" content=\"x\">";
        let h = set_meta(&set_meta(html, "maildot-server", "https://a.example/mail/srv"), "maildot-issuer", "https://a.example\"<");
        assert_eq!(h, "<meta name=\"maildot-server\" content=\"https://a.example/mail/srv\">\n<meta name=\"maildot-issuer\" content=\"https://a.example&quot;&lt;\">");
        assert_eq!(set_meta(html, "maildot-nothing", "y"), html);
    }

    #[test]
    fn a_zip_is_read() {
        // made by `zip`: a.txt stored, b.txt deflated
        use std::io::Write;
        let mut deflated = flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::default());
        deflated.write_all(&b"hello hello hello hello".repeat(10)).unwrap();
        let deflated = deflated.finish().unwrap();
        let mut z = Vec::new();
        let mut central = Vec::new();
        for (name, method, data, size) in [("a.txt", 0u16, b"plain".to_vec(), 5usize), ("b.txt", 8, deflated, 230)] {
            let off = z.len() as u32;
            z.extend_from_slice(&[0x50, 0x4b, 0x03, 0x04, 20, 0, 0, 0]);
            z.extend_from_slice(&method.to_le_bytes());
            z.extend_from_slice(&[0; 8]);
            z.extend_from_slice(&(data.len() as u32).to_le_bytes());
            z.extend_from_slice(&(size as u32).to_le_bytes());
            z.extend_from_slice(&(name.len() as u16).to_le_bytes());
            z.extend_from_slice(&[0, 0]);
            z.extend_from_slice(name.as_bytes());
            z.extend_from_slice(&data);
            central.extend_from_slice(&[0x50, 0x4b, 0x01, 0x02, 20, 0, 20, 0, 0, 0]);
            central.extend_from_slice(&method.to_le_bytes());
            central.extend_from_slice(&[0; 8]);
            central.extend_from_slice(&(data.len() as u32).to_le_bytes());
            central.extend_from_slice(&(size as u32).to_le_bytes());
            central.extend_from_slice(&(name.len() as u16).to_le_bytes());
            central.extend_from_slice(&[0; 12]);
            central.extend_from_slice(&off.to_le_bytes());
            central.extend_from_slice(name.as_bytes());
        }
        let cd = z.len() as u32;
        z.extend_from_slice(&central);
        z.extend_from_slice(&[0x50, 0x4b, 0x05, 0x06, 0, 0, 0, 0, 2, 0, 2, 0]);
        z.extend_from_slice(&(central.len() as u32).to_le_bytes());
        z.extend_from_slice(&cd.to_le_bytes());
        z.extend_from_slice(&[0, 0]);
        let f = unzip(&z).unwrap();
        assert_eq!(f["a.txt"], b"plain");
        assert_eq!(f["b.txt"], b"hello hello hello hello".repeat(10));
        assert!(unzip(b"nothing here at all, not a zip file").is_err());
    }
}
