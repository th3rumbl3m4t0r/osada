//! Talking to osada with this computer's WebDAV password: WebDAV under /dav/~<loc>/… (PROPFIND,
//! GET, PUT, LOCK, UNLOCK, COPY, MOVE, MKCOL, DELETE) and the desktop questions (/api/desktop/…).
//! Blocking (ureq): called from gio::spawn_blocking.
use base64::Engine;
use percent_encoding::{percent_decode_str, utf8_percent_encode, AsciiSet, CONTROLS};
use serde::Deserialize;
use std::time::Duration;

const SEG: &AsciiSet = &CONTROLS.add(b' ').add(b'"').add(b'#').add(b'%').add(b'/').add(b'<').add(b'>').add(b'?').add(b'[').add(b'\\').add(b']').add(b'^').add(b'`').add(b'{').add(b'|').add(b'}').add(b'&').add(b'+').add(b';').add(b'=');

#[derive(Debug, Clone)]
pub struct Err {
    pub status: u16,
    pub msg: String,
}

impl std::fmt::Display for Err {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.status == 401 {
            write!(f, "osada no longer knows this computer's password: sign in again in the settings")
        } else if self.status == 0 {
            write!(f, "{}", self.msg)
        } else if self.msg.is_empty() {
            write!(f, "osada answered {}", self.status)
        } else {
            write!(f, "osada answered {}: {}", self.status, self.msg)
        }
    }
}

pub type Res<T> = Result<T, Err>;

fn net(e: impl std::fmt::Display) -> Err {
    Err { status: 0, msg: format!("no answer from osada ({e})") }
}

pub fn enc(s: &str) -> String {
    utf8_percent_encode(s, SEG).to_string()
}

pub fn enc_path(p: &str) -> String {
    p.split('/').filter(|s| !s.is_empty()).map(enc).collect::<Vec<_>>().join("/")
}

/// a file's WebDAV address by its place's id (stable: a renamed place keeps it)
pub fn href(loc: &str, p: &str) -> String {
    format!("/dav/~{}/{}", enc(loc), enc_path(p))
}

#[derive(Deserialize, Clone, Debug, Default)]
#[serde(default)]
pub struct Place {
    pub name: String,
    pub loc: String,
}

#[derive(Deserialize, Clone, Debug, Default)]
#[serde(default)]
pub struct Me {
    pub user: String,
    pub version: String,
    pub places: Vec<Place>,
    pub shared: Vec<Place>,
    /// osada's office (osada 0.3.40 and later): the version of its apps
    pub craft: serde_json::Value,
    /// the account's look in osada (osada 0.3.34 and later)
    pub look: Option<crate::theme::ServerLook>,
}

#[derive(Deserialize, Clone, Debug, Default)]
#[serde(default)]
pub struct LockInfo {
    /// checked out, until when (seconds)
    pub checkout: Option<i64>,
    pub user: String,
    pub app: String,
    pub since: i64,
    pub mine: bool,
}

#[derive(Deserialize, Clone, Debug, Default)]
#[serde(default)]
pub struct OpenBy {
    pub user: String,
    pub since: i64,
    pub view: bool,
    pub me: bool,
}

#[derive(Deserialize, Clone, Debug, Default)]
#[serde(default)]
pub struct Who {
    pub name: String,
    pub dir: bool,
    pub size: u64,
    pub etag: String,
    pub write: bool,
    pub lock: Option<LockInfo>,
    pub open: Vec<OpenBy>,
    pub href: String,
}

#[derive(Clone, Debug, Default)]
pub struct Entry {
    pub name: String,
    pub dir: bool,
    pub size: u64,
    pub modified: String,
    /// a file that is itself what is shared: its place is the file, and it has no path there
    pub itself: bool,
}

#[derive(Clone)]
pub struct Remote {
    pub server: String,
    pub user: String,
    pw: String,
    agent: ureq::Agent,
}

fn agent() -> ureq::Agent {
    ureq::AgentBuilder::new().timeout_connect(Duration::from_secs(15)).redirects(0).build()
}

/// A response, whatever its status; Err only when there was none.
fn send(r: ureq::Request, body: Option<&[u8]>) -> Res<(u16, ureq::Response)> {
    let res = match body {
        Some(b) => r.send_bytes(b),
        None => r.call(),
    };
    match res {
        Ok(resp) => Ok((resp.status(), resp)),
        Err(ureq::Error::Status(code, resp)) => Ok((code, resp)),
        Err(e) => Err(net(e)),
    }
}

fn fail(code: u16, resp: ureq::Response) -> Err {
    let t = resp.into_string().unwrap_or_default();
    let msg = serde_json::from_str::<serde_json::Value>(&t)
        .ok()
        .and_then(|v| v.get("error").and_then(|e| e.as_str()).map(String::from))
        .unwrap_or_else(|| t.chars().take(200).collect());
    Err { status: code, msg }
}

impl Remote {
    pub fn new(server: &str, user: &str, pw: &str) -> Remote {
        Remote { server: server.trim_end_matches('/').to_string(), user: user.to_string(), pw: pw.to_string(), agent: agent() }
    }

    fn req(&self, method: &str, url: &str, secs: u64) -> ureq::Request {
        let auth = base64::engine::general_purpose::STANDARD.encode(format!("{}:{}", self.user, self.pw));
        self.agent
            .request(method, &format!("{}{}", self.server, url))
            .set("authorization", &format!("Basic {auth}"))
            .timeout(Duration::from_secs(secs))
    }

    /// the office's version there: {pin, apps}, null when there is none (an osada before 0.3.40: 401, 404)
    pub fn craft(&self) -> Res<serde_json::Value> {
        let (code, resp) = send(self.req("GET", "/api/craft", 12), None)?;
        if code == 502 || code == 503 || code == 504 {
            return Err(Err { status: 0, msg: "no answer from osada".into() });
        }
        if code != 200 {
            return Err(fail(code, resp));
        }
        resp.into_json().map_err(net)
    }

    /// a question or an order of osada's own (JSON both ways)
    pub fn post(&self, url: &str, body: &serde_json::Value) -> Res<serde_json::Value> {
        let (code, resp) = send(self.req("POST", url, 60).set("x-shelf", "1").set("content-type", "application/json"), Some(body.to_string().as_bytes()))?;
        if resp.header("x-shelf-offline").is_some() || matches!(code, 502 | 504) {
            return Err(Err { status: 0, msg: "no answer from osada".into() });
        }
        if !(200..300).contains(&code) {
            return Err(fail(code, resp));
        }
        let t = resp.into_string().map_err(net)?;
        Ok(serde_json::from_str(&t).unwrap_or_default())
    }

    /// a request as an app of the office's made it: (status, etag, body); 0 when it got nowhere, or
    /// a copy answered instead of osada (an edge without its home)
    pub fn raw(&self, method: &str, url: &str, headers: &[(String, String)], body: &[u8]) -> (u16, Option<String>, Vec<u8>) {
        let secs = if body.len() < 60_000 && !url.starts_with("/api/raw/") { 30 } else { 600 };
        let mut r = self.req(method, url, secs).set("x-shelf", "1");
        for (k, v) in headers {
            r = r.set(k, v);
        }
        let Ok((code, resp)) = send(r, (method != "GET").then_some(body)) else { return (0, None, Vec::new()) };
        let json = resp.header("content-type").is_some_and(|t| t.contains("json"));
        if resp.header("x-shelf-offline").is_some() || matches!(code, 502 | 504) && !json {
            return (0, None, Vec::new());
        }
        let etag = resp.header("etag").map(str::to_string);
        let mut v = Vec::new();
        match std::io::Read::read_to_end(&mut resp.into_reader(), &mut v) {
            Ok(_) => (code, etag, v),
            Err(_) => (0, None, Vec::new()),
        }
    }

    /// osada's live events (text/event-stream): they come until it ends; a word every 25 s at least
    pub fn live(&self) -> Res<Box<dyn std::io::Read + Send + Sync>> {
        let a = ureq::AgentBuilder::new().timeout_connect(Duration::from_secs(8)).timeout_read(Duration::from_secs(70)).redirects(0).build();
        let auth = base64::engine::general_purpose::STANDARD.encode(format!("{}:{}", self.user, self.pw));
        let r = a.get(&format!("{}/api/live", self.server)).set("authorization", &format!("Basic {auth}")).set("accept", "text/event-stream");
        let (code, resp) = send(r, None)?;
        if code != 200 {
            return Err(fail(code, resp));
        }
        Ok(resp.into_reader())
    }

    fn json<T: serde::de::DeserializeOwned>(&self, url: &str) -> Res<T> {
        let (code, resp) = send(self.req("GET", url, 60), None)?;
        if code != 200 {
            return Err(fail(code, resp));
        }
        resp.into_json().map_err(|e| Err { status: 0, msg: format!("osada's answer: {e}") })
    }

    pub fn me(&self) -> Res<Me> {
        self.json("/api/desktop/me")
    }

    pub fn who(&self, loc: &str, path: &str) -> Res<Who> {
        let p = enc_path(path);
        self.json(&format!("/api/desktop/who/{}{}{p}", enc(loc), if p.is_empty() { "" } else { "/" }))
    }

    /// what a folder holds (PROPFIND, depth 1), folders first
    pub fn list(&self, loc: &str, path: &str) -> Res<Vec<Entry>> {
        let mut h = href(loc, path);
        if !h.ends_with('/') {
            h.push('/');
        }
        let body = r#"<?xml version="1.0" encoding="utf-8"?><D:propfind xmlns:D="DAV:"><D:prop><D:resourcetype/><D:getcontentlength/><D:getlastmodified/></D:prop></D:propfind>"#;
        let (code, resp) = send(self.req("PROPFIND", &h, 60).set("depth", "1").set("content-type", "application/xml; charset=utf-8"), Some(body.as_bytes()))?;
        if code != 207 {
            return Err(fail(code, resp));
        }
        let text = resp.into_string().map_err(net)?;
        let doc = roxmltree::Document::parse(&text).map_err(|e| Err { status: 0, msg: format!("osada's answer: {e}") })?;
        let me = percent_decode_str(h.trim_end_matches('/')).decode_utf8_lossy().to_string();
        let mut out = Vec::new();
        let mut itself = false;
        for r in doc.descendants().filter(|n| n.tag_name().name() == "response") {
            let Some(href) = r.descendants().find(|n| n.tag_name().name() == "href").and_then(|n| n.text()) else { continue };
            let path = percent_decode_str(href).decode_utf8_lossy().to_string();
            let path = path.split_once("://").map(|(_, rest)| rest.find('/').map(|i| rest[i..].to_string()).unwrap_or_default()).unwrap_or(path);
            if path.trim_end_matches('/') == me {
                itself = !r.descendants().any(|n| n.tag_name().name() == "collection");
                continue;
            }
            let name = path.trim_end_matches('/').rsplit('/').next().unwrap_or("").to_string();
            if name.is_empty() {
                continue;
            }
            let dir = r.descendants().any(|n| n.tag_name().name() == "collection");
            let size = r.descendants().find(|n| n.tag_name().name() == "getcontentlength").and_then(|n| n.text()).and_then(|t| t.trim().parse().ok()).unwrap_or(0);
            let modified = r.descendants().find(|n| n.tag_name().name() == "getlastmodified").and_then(|n| n.text()).unwrap_or("").to_string();
            out.push(Entry { name, dir, size, modified, itself: false });
        }
        if itself && out.is_empty() {
            let w = self.who(loc, path)?;
            out.push(Entry { name: w.name, dir: false, size: w.size, modified: String::new(), itself: true });
        }
        out.sort_by(|a, b| b.dir.cmp(&a.dir).then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase())));
        Ok(out)
    }

    pub fn get(&self, h: &str) -> Res<(Vec<u8>, String)> {
        let (code, resp) = send(self.req("GET", h, 600), None)?;
        if code != 200 {
            return Err(fail(code, resp));
        }
        let etag = resp.header("etag").unwrap_or("").to_string();
        let mut v = Vec::new();
        std::io::Read::read_to_end(&mut resp.into_reader(), &mut v).map_err(net)?;
        Ok((v, etag))
    }

    /// the bytes up: (status, etag); 412: it changed there meanwhile (or the name is taken, with
    /// `create`); 423: someone else's lock
    pub fn put(&self, h: &str, bytes: &[u8], token: &str, etag: &str, create: bool) -> Res<(u16, String)> {
        let mut r = self.req("PUT", h, 600).set("content-type", "application/octet-stream");
        if !token.is_empty() {
            r = r.set("if", &format!("(<{token}>)"));
        }
        if !etag.is_empty() {
            r = r.set("if-match", etag);
        }
        if create {
            r = r.set("if-none-match", "*");
        }
        let (code, resp) = send(r, Some(bytes))?;
        Ok((code, resp.header("etag").unwrap_or("").to_string()))
    }

    fn owner(&self, app: &str) -> String {
        let host = hostname();
        format!("{}: {} on {host} (osada desktop)", self.user, if app.is_empty() { "a program" } else { app })
    }

    /// a lock for `secs`: Some(token), None when someone else has it
    pub fn lock(&self, h: &str, app: &str, secs: u64) -> Res<Option<String>> {
        let o = self.owner(app).replace('&', "&amp;").replace('<', "&lt;");
        let body = format!(r#"<?xml version="1.0" encoding="utf-8"?><D:lockinfo xmlns:D="DAV:"><D:lockscope><D:exclusive/></D:lockscope><D:locktype><D:write/></D:locktype><D:owner>{o}</D:owner></D:lockinfo>"#);
        let r = self.req("LOCK", h, 60).set("content-type", "application/xml; charset=utf-8").set("depth", "0").set("timeout", &format!("Second-{secs}"));
        let (code, resp) = send(r, Some(body.as_bytes()))?;
        if code == 423 {
            return Ok(None);
        }
        if !(200..300).contains(&code) {
            return Err(fail(code, resp));
        }
        let t = resp.header("lock-token").unwrap_or("").trim_start_matches('<').trim_end_matches('>').to_string();
        if t.is_empty() {
            return Err(Err { status: 500, msg: "osada gave no lock token".into() });
        }
        Ok(Some(t))
    }

    /// the lock again: false when osada no longer has it
    pub fn refresh(&self, h: &str, token: &str, secs: u64) -> Res<bool> {
        let r = self.req("LOCK", h, 60).set("if", &format!("(<{token}>)")).set("timeout", &format!("Second-{secs}"));
        let (code, resp) = send(r, None)?;
        match code {
            200..=299 => Ok(true),
            404 | 409 | 412 => Ok(false),
            _ => Err(fail(code, resp)),
        }
    }

    pub fn unlock(&self, h: &str, token: &str) -> Res<bool> {
        let (code, _) = send(self.req("UNLOCK", h, 60).set("lock-token", &format!("<{token}>")), None)?;
        Ok((200..300).contains(&code) || code == 409)
    }

    pub fn copy(&self, from: &str, to: &str) -> Res<u16> {
        let r = self.req("COPY", from, 600).set("destination", &format!("{}{to}", self.server)).set("overwrite", "F").set("depth", "0");
        Ok(send(r, None)?.0)
    }

    pub fn mv(&self, from: &str, to: &str) -> Res<u16> {
        let r = self.req("MOVE", from, 600).set("destination", &format!("{}{to}", self.server)).set("overwrite", "F");
        Ok(send(r, None)?.0)
    }

    pub fn mkcol(&self, h: &str) -> Res<u16> {
        Ok(send(self.req("MKCOL", h, 60), None)?.0)
    }

    pub fn delete(&self, h: &str) -> Res<u16> {
        Ok(send(self.req("DELETE", h, 600), None)?.0)
    }
}

pub fn hostname() -> String {
    let mut b = [0u8; 256];
    // SAFETY: gethostname writes at most b.len() bytes into the buffer
    let r = unsafe { libc::gethostname(b.as_mut_ptr() as *mut libc::c_char, b.len()) };
    if r != 0 {
        return "this computer".into();
    }
    let n = b.iter().position(|&c| c == 0).unwrap_or(b.len());
    String::from_utf8_lossy(&b[..n]).split('.').next().unwrap_or("this computer").to_string()
}

/// Signing in with the account's password, a WebDAV password of its own for this computer:
/// (user, password). osada keeps only its hash; it is removed in osada's settings.
pub fn make_password(server: &str, user: &str, account_pw: &str, name: &str) -> Res<(String, String)> {
    let server = server.trim_end_matches('/');
    let a = agent();
    let login = a.post(&format!("{server}/api/login")).set("x-shelf", "1").set("content-type", "application/json").timeout(Duration::from_secs(60));
    let (code, resp) = send(login, Some(serde_json::json!({ "username": user, "password": account_pw }).to_string().as_bytes()))?;
    if !(200..300).contains(&code) {
        let mut e = fail(code, resp);
        if e.status == 401 {
            e.status = 403;
            if e.msg.is_empty() {
                e.msg = "the user name or the password is wrong".into();
            }
        }
        return Err(e);
    }
    let mk = a.post(&format!("{server}/api/account/dav-passwords")).set("x-shelf", "1").set("content-type", "application/json").timeout(Duration::from_secs(60));
    let (code, resp) = send(mk, Some(serde_json::json!({ "name": name }).to_string().as_bytes()))?;
    if !(200..300).contains(&code) {
        return Err(fail(code, resp));
    }
    let v: serde_json::Value = resp.into_json().map_err(net)?;
    let pw = v.get("password").and_then(|p| p.as_str()).unwrap_or("").to_string();
    let u = v.get("user").and_then(|p| p.as_str()).unwrap_or(user).to_string();
    if pw.is_empty() {
        return Err(Err { status: 500, msg: "osada made no password".into() });
    }
    let _ = a.post(&format!("{server}/api/logout")).set("x-shelf", "1").call();
    Ok((u, pw))
}
