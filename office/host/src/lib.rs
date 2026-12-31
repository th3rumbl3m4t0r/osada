//! A Craft app opened by osada. Two lines in the app are all it takes: `frame` at the beginning of
//! its per-frame logic, and `others` where it draws the caret. Opened by anyone else the app hears
//! nothing here and is as it is.
//!
//! Who opened it (osada's page in a browser: web.rs; osada's desktop program: native.rs) is its way
//! to osada: it carries out the requests the room makes and passes on what osada says. Each message
//! is a JSON object with a `t`, and bytes when it has any:
//!
//! in: `start` {loc, path, name, edit, shared, seed, kept: n, file: n, etag, bar, texts, author} + what was kept and the
//! file, `event` {e}, `http` {id, status, etag} + body, `online` {edit}, `named` {name}, `save`, `close`,
//! `comments` {ops}; to a program: `front`, and `lost` when who opened it is gone
//! out: `http` {id, method, path, headers} + body, `say` {…}, `keep` {none} + bytes, `commented` {done}, `closed`

use std::cell::RefCell;
use std::collections::VecDeque;

use osada_sync::live::Model;
use osada_sync::room::{Cfg, In, Out, Room};
use serde_json::{json, Value};
use web_time::Instant;

mod bar;
#[cfg(unix)]
mod native;
#[cfg(target_arch = "wasm32")]
pub mod web;
mod who;
pub use who::{colour, Who};

/// One message of a host's: its JSON and its bytes.
type Msg = (Value, Vec<u8>);

/// The way to who opened the app.
#[derive(Default)]
pub(crate) struct Port {
    pub(crate) queue: VecDeque<Msg>,
    #[allow(clippy::type_complexity)]
    pub(crate) out: Option<Box<dyn Fn(&Value, &[u8])>>,
    pub(crate) ctx: Option<egui::Context>,
}

thread_local! {
    pub(crate) static PORT: RefCell<Port> = RefCell::default();
}

fn tell(v: &Value, b: &[u8]) {
    PORT.with(|p| {
        if let Some(o) = &p.borrow().out {
            o(v, b);
        }
    });
}

/// A closing window waits this long for its document to be saved.
const CLOSING: u64 = 25;

/// The document osada opened in the app.
pub struct Host<M: Model> {
    room: Option<Room<M>>,
    /// Which of the app's documents it is.
    doc: u64,
    t0: Instant,
    /// What waits while another of the app's documents is in front.
    held: Vec<In>,
    bar: bar::Bar,
    closing: bool,
    /// The file's name, and whether the app said there is something to save.
    name: String,
    dirty: bool,
    /// The app closed the document, and it goes on here until the file has all of it; the app has no
    /// other one.
    aside: Option<Box<M::App>>,
    alone: bool,
    /// The program's window is closing (native); it may, now.
    leaving: bool,
    left: bool,
    /// Who opened it is gone (native).
    lost: bool,
    /// That long at most (seconds since `t0`).
    until: u64,
    #[cfg(unix)]
    native: native::Native,
}

impl<M: Model> Default for Host<M> {
    fn default() -> Self {
        Host {
            room: None, doc: 0, t0: Instant::now(), held: Vec::new(), bar: bar::Bar::default(), closing: false, name: String::new(), dirty: false, aside: None, alone: false, leaving: false, left: false, lost: false, until: 0,
            #[cfg(unix)]
            native: native::Native::default(),
        }
    }
}

impl<M: Model> Host<M> {
    pub fn room(&self) -> Option<&Room<M>> {
        self.room.as_ref()
    }
    /// The document as the room has it, to draw the others in.
    pub fn model_mut(&mut self) -> Option<(&mut M, &osada_sync::shared::Shared)> {
        self.room.as_mut()?.model_mut()
    }
    /// The app's document `n` is the one osada opened.
    pub fn front(&self, n: u64) -> bool {
        self.doc == n
    }

    /// Before the app's own work in each frame, and between frames when something comes (`ctx`
    /// none). Whether the app's document changed, and whether it was opened just now.
    pub fn frame(&mut self, app: &mut M::App, ctx: Option<&egui::Context>) -> (bool, bool) {
        #[cfg(unix)]
        self.native.start(ctx);
        let msgs = PORT.with(|p| {
            let mut p = p.borrow_mut();
            if p.ctx.is_none() {
                p.ctx = ctx.cloned();
            }
            std::mem::take(&mut p.queue)
        });
        #[cfg(unix)]
        let msgs = msgs.into_iter().chain(self.native.take());
        for (v, b) in msgs {
            self.message(app, v, b, ctx);
        }
        #[cfg(not(target_arch = "wasm32"))]
        if let (true, Some(c)) = (self.lost, ctx) {
            self.bar.show(c);
        }
        let Some(room) = &mut self.room else { return (false, false) };
        if let Some(mut a) = self.aside.take() {
            self.step(&mut a, ctx);
            if self.room.as_ref().is_some_and(|r| r.unsaved() && !(r.kept_all() && !r.at_rest())) && self.t0.elapsed().as_secs() < self.until {
                self.aside = Some(a);
            } else {
                self.over(ctx);
            }
            return (false, false);
        }
        if self.doc != 0 && M::which(app) != self.doc {
            M::allow(true);
            if !M::has(app, self.doc) {
                // closed in the app: that was it, once the file has all of it
                let mut a = M::fresh(app);
                if room.unsaved() && room.aside(&mut a) {
                    room.keep_now();
                    self.held.push(In::Save);
                    self.until = self.t0.elapsed().as_secs() + CLOSING;
                    self.aside = Some(Box::new(a));
                    self.alone = M::which(app) == 0;
                } else {
                    self.alone = M::which(app) == 0;
                    self.over(ctx);
                }
            }
            // another document is in front: this one's app is not there to be changed
            return (false, false);
        }
        // (what was written in the last moment is the room's before the window may close)
        let did = self.step(app, ctx);
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(c) = ctx {
            self.closes(app, c);
        }
        did
    }

    /// The document is closed and all of it is where it belongs.
    fn over(&mut self, ctx: Option<&egui::Context>) {
        self.room = None;
        tell(&json!({ "t": "closed" }), &[]);
        // (a window without a document is of no use to who opened it from osada)
        #[cfg(not(target_arch = "wasm32"))]
        if let (Some(c), true) = (ctx, self.alone) {
            c.send_viewport_cmd(egui::ViewportCommand::Close);
        }
        let _ = ctx;
    }

    /// The program's window is to close: first the file gets what it has not (or it is kept here).
    /// Saving by itself, the app has nothing to ask about.
    #[cfg(not(target_arch = "wasm32"))]
    fn closes(&mut self, app: &mut M::App, c: &egui::Context) {
        let Some(room) = &mut self.room else { return };
        if M::dirty(app) {
            M::saved(app);
        }
        let done = !room.unsaved() || room.kept_all() && !room.at_rest();
        let now = self.t0.elapsed().as_secs();
        if c.input(|i| i.viewport().close_requested()) && !done && !self.left {
            if self.leaving {
                // once more: whatever there is to lose
                return;
            }
            (self.leaving, self.until) = (true, now + CLOSING);
            room.keep_now();
            self.held.push(In::Save);
            c.send_viewport_cmd(egui::ViewportCommand::CancelClose);
        } else if self.leaving && !self.left && (done || now >= self.until) {
            self.left = true;
            c.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }

    fn step(&mut self, app: &mut M::App, ctx: Option<&egui::Context>) -> (bool, bool) {
        let Some(room) = &mut self.room else { return (false, false) };
        // saved in the app: written at once
        let dirty = M::dirty(app);
        if std::mem::replace(&mut self.dirty, dirty) && !dirty && room.unsaved() {
            self.held.push(In::Save);
        }
        let now = Instant::now();
        let ms = now.duration_since(self.t0).as_millis() as u64;
        let front = M::which(app) == self.doc;
        let did = room.frame(app, ms, std::mem::take(&mut self.held));
        let opened = room.open() && self.doc == 0;
        if room.open() && self.aside.is_none() {
            // (what was only looked at is opened anew when it may be written: another document to the app)
            if opened || front {
                self.doc = M::which(app);
            }
            M::named(app, &self.name);
            M::allow(room.writable());
        }
        let mut saved = false;
        for o in room.take_out() {
            match o {
                Out::Http { id, method, path, headers, body } => {
                    saved |= method == "PUT" && path.starts_with("/api/raw/");
                    let h: Vec<Value> = headers.iter().map(|(k, v)| json!([k, v])).collect();
                    tell(&json!({ "t": "http", "id": id, "method": method, "path": path, "headers": h }), &body);
                }
                Out::Say(mut v) => {
                    self.bar.say(&v);
                    v["t"] = json!("say");
                    tell(&v, &[]);
                }
                Out::Commented(d) => tell(&json!({ "t": "commented", "done": d }), &[]),
                Out::Keep(b) => tell(&json!({ "t": "keep", "none": b.is_none(), "pending": room.unsaved() }), &b.unwrap_or_default()),
            }
        }
        if saved {
            room.save_took(now.elapsed().as_millis() as u64);
        }
        if room.open() && !room.unsaved() {
            M::saved(app);
            self.dirty = false;
        }
        if self.closing && (!room.open() || !room.unsaved()) {
            self.closing = false;
            tell(&json!({ "t": "closed" }), &[]);
        }
        if let Some(c) = ctx {
            if did {
                c.request_repaint();
            }
            // (a browser's page calls when it is time: web.rs)
            #[cfg(not(target_arch = "wasm32"))]
            c.request_repaint_after(std::time::Duration::from_millis(if self.leaving { 50 } else if room.unsaved() || !room.at_rest() { 200 } else { 1500 }));
            self.bar.show(c);
        }
        (did, opened)
    }

    fn message(&mut self, app: &mut M::App, v: Value, b: Vec<u8>, ctx: Option<&egui::Context>) {
        let s = |k: &str| v[k].as_str().map(str::to_string);
        let _ = ctx;
        match v["t"].as_str().unwrap_or("") {
            "start" if self.room.is_none() => {
                let n = |k: &str| v[k].as_u64().unwrap_or(0) as usize;
                let (kept, file) = (b.get(..n("kept")).unwrap_or_default(), b.get(n("kept")..).unwrap_or_default());
                self.bar = bar::Bar::new(v["bar"] == true, &v["texts"]);
                // (a file that is itself what is shared has the path / there)
                self.name = s("name").unwrap_or_else(|| v["path"].as_str().and_then(|p| p.rsplit('/').next()).unwrap_or("").to_string());
                self.room = Some(Room::new(Cfg {
                    loc: s("loc").unwrap_or_default(),
                    path: s("path").unwrap_or_default(),
                    name: self.name.clone(),
                    edit: s("edit"),
                    kept: (!kept.is_empty()).then(|| kept.to_vec()),
                    file: s("etag").filter(|_| !file.is_empty()).map(|e| (e, file.to_vec())),
                    shared: v["shared"] == true,
                    seed: s("seed").and_then(|s| s.parse().ok()).unwrap_or_else(|| web_time::SystemTime::now().duration_since(web_time::UNIX_EPOCH).map_or(1, |d| d.as_nanos() as u64)),
                }));
                if let Some(a) = s("author").filter(|a| !a.is_empty()) {
                    M::author(app, &a);
                }
            }
            "event" => self.held.push(In::Event(v["e"].clone())),
            "http" => self.held.push(In::Http { id: v["id"].as_u64().unwrap_or(0) as u32, status: v["status"].as_u64().unwrap_or(0) as u16, etag: s("etag"), body: b }),
            "online" => self.held.push(In::Online(s("edit"))),
            "named" => self.name = s("name").unwrap_or_default(),
            "save" => self.held.push(In::Save),
            "comments" => self.held.push(In::Comments(serde_json::from_value(v["ops"].clone()).unwrap_or_default())),
            #[cfg(not(target_arch = "wasm32"))]
            "front" => {
                if let Some(c) = ctx {
                    c.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
                    c.send_viewport_cmd(egui::ViewportCommand::Focus);
                }
            }
            // the document is the person's own now, to be saved on this computer
            #[cfg(not(target_arch = "wasm32"))]
            "lost" => {
                self.room = None;
                M::allow(true);
                // (its name was osada's: saving it asks where to, from here on)
                if self.doc != 0 && M::which(app) == self.doc {
                    M::lost(app);
                    self.lost = true;
                    self.bar.text("lost", true);
                }
            }
            // (a program's window: as when its person closes it)
            #[cfg(not(target_arch = "wasm32"))]
            "close" if ctx.is_some() => {
                if let Some(c) = ctx {
                    c.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            }
            "close" => {
                self.closing = true;
                self.held.push(In::Save);
            }
            t => log::warn!("osada: what is {t:?}?"),
        }
    }
}

/// What an app's crate (osada-word, …) gives its app: `frame` and what the page calls.
#[macro_export]
macro_rules! app {
    ($model:ty, $app:ty) => {
        thread_local! {
            static HOST: std::cell::RefCell<$crate::Host<$model>> = std::cell::RefCell::default();
            static OPENED: std::cell::RefCell<bool> = const { std::cell::RefCell::new(false) };
        }
        /// Before the app's own work in each frame. True: osada opened its document just now.
        pub fn frame(ctx: &$crate::egui::Context, app: &mut $app) -> bool {
            let opened = HOST.with(|h| h.borrow_mut().frame(app, Some(ctx)).1);
            if OPENED.with(|o| std::mem::take(&mut *o.borrow_mut())) || opened {
                $crate::wake();
                return true;
            }
            false
        }
        /// Between frames: a hidden page has none.
        pub fn tick(app: &mut $app) {
            let (did, opened) = HOST.with(|h| h.borrow_mut().frame(app, None));
            if opened {
                OPENED.with(|o| *o.borrow_mut() = true);
            }
            if did || opened {
                $crate::wake();
            }
        }
        pub use $crate::app_id;
        /// Whether osada opened the app's document.
        pub fn hosted() -> bool {
            HOST.with(|h| h.borrow().room().is_some())
        }
    };
}

pub use egui;

/// The name the desktop knows the app's windows by: the one osada's program gave it, whose icon and
/// title are its own beside an app of the kind this computer has anyway; else `own`.
pub fn app_id(own: &'static str) -> &'static str {
    static ID: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();
    ID.get_or_init(|| std::env::var("OSADA_APP_ID").ok().filter(|i| !i.is_empty())).as_deref().unwrap_or(own)
}

/// The app's window drawn anew.
pub fn wake() {
    PORT.with(|p| {
        if let Some(c) = &p.borrow().ctx {
            c.request_repaint();
        }
    });
}
