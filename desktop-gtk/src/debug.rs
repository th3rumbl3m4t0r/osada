//! The tests' handle on the app: with OSADA_DESKTOP_DEBUG=<a socket's path>, one JSON line per
//! connection, one JSON answer. Widgets by their names (click, set, get); a password entry's text
//! is never given out.
use crate::open::{self, Req};
use crate::config::Choice;
use crate::{files, opened, openwin, settings, state};
use gtk::glib;
use gtk::prelude::*;
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Write};

pub fn start() {
    let Some(path) = std::env::var_os("OSADA_DESKTOP_DEBUG") else { return };
    let _ = std::fs::remove_file(&path);
    let l = match std::os::unix::net::UnixListener::bind(&path) {
        Ok(l) => l,
        Err(e) => return eprintln!("osada desktop: debug socket: {e}"),
    };
    eprintln!("osada desktop: debug socket {}", std::path::Path::new(&path).display());
    let (tx, rx) = async_channel::unbounded::<(Value, std::sync::mpsc::Sender<Value>)>();
    std::thread::spawn(move || {
        for s in l.incoming().flatten() {
            let mut line = String::new();
            if BufReader::new(&s).read_line(&mut line).is_err() {
                continue;
            }
            let v: Value = serde_json::from_str(&line).unwrap_or(Value::Null);
            let (rtx, rrx) = std::sync::mpsc::channel();
            if tx.send_blocking((v, rtx)).is_err() {
                break;
            }
            let ans = rrx.recv_timeout(std::time::Duration::from_secs(300)).unwrap_or(json!({"error": "no answer"}));
            let mut s = s;
            let _ = writeln!(s, "{ans}");
        }
    });
    glib::spawn_future_local(async move {
        while let Ok((v, rtx)) = rx.recv().await {
            glib::spawn_future_local(async move {
                let ans = handle(v).await;
                let _ = rtx.send(ans);
            });
        }
    });
}

fn walk(w: &gtk::Widget, name: &str) -> Option<gtk::Widget> {
    if w.widget_name() == name {
        return Some(w.clone());
    }
    let mut c = w.first_child();
    while let Some(x) = c {
        if let Some(f) = walk(&x, name) {
            return Some(f);
        }
        c = x.next_sibling();
    }
    None
}

fn widget(name: &str) -> Option<gtk::Widget> {
    for t in gtk::Window::list_toplevels() {
        if let Some(w) = walk(&t, name) {
            return Some(w);
        }
    }
    None
}

fn text_of(w: &gtk::Widget) -> Option<String> {
    if w.is::<gtk::PasswordEntry>() {
        return None;
    }
    if let Some(l) = w.downcast_ref::<gtk::Label>() {
        return Some(l.text().to_string());
    }
    if let Some(e) = w.downcast_ref::<gtk::Entry>() {
        return Some(e.text().to_string());
    }
    if let Some(b) = w.downcast_ref::<gtk::Button>() {
        return Some(b.label().map(|s| s.to_string()).unwrap_or_default());
    }
    if let Some(s) = w.downcast_ref::<gtk::Switch>() {
        return Some(s.is_active().to_string());
    }
    if let Some(d) = w.downcast_ref::<gtk::DropDown>() {
        return Some(d.selected().to_string());
    }
    None
}

fn s(v: &Value, k: &str) -> String {
    v.get(k).and_then(|x| x.as_str()).unwrap_or("").to_string()
}

async fn handle(v: Value) -> Value {
    if v.get("state").is_some() {
        let c = state::cfg();
        let (loc, path) = files::here();
        let office: Vec<Value> = crate::craft::snapshot()
            .iter()
            .map(|i| json!({"id": i.id, "name": i.name, "loc": i.loc, "path": i.path, "app": i.app, "running": i.running, "pending": i.pending, "view": i.view, "state": i.state, "said": i.said}))
            .collect();
        let open: Vec<Value> = opened::snapshot()
            .iter()
            .map(|i| {
                json!({"id": i.id, "name": i.name, "loc": i.loc, "path": i.path, "mode": i.mode, "how": i.how, "app_id": i.app_id, "app_name": i.app_name,
                       "locked": !i.token.is_empty(), "lost": i.lost, "pending": i.pending, "error": i.error, "seen": i.seen, "unknown": i.unknown,
                       "copy_name": i.copy_name, "local": i.local, "saved_at": i.saved_at, "state": openwin::describe(i)})
            })
            .collect();
        let wins: Vec<String> = gtk::Window::list_toplevels().iter().filter(|w| w.is_visible()).map(|w| w.widget_name().to_string()).collect();
        return json!({"server": c.server, "user": c.user, "paired": state::remote().is_some(), "pw_in_file": c.pw_in_file, "browser": c.browser,
                      "types": serde_json::to_value(&c.types).unwrap_or_default(), "files_mount": c.files_mount, "autostart": c.autostart,
                      "open": open, "office": office, "pins": crate::craft::pins(), "office_in": c.office_in, "notes": state::notes(), "here": [loc, path],
                      "entries": files::entries().iter().map(|e| json!({"name": e.name, "dir": e.dir, "size": e.size})).collect::<Vec<_>>(),
                      "status": files::status_text(), "windows": wins});
    }
    if let Some(a) = v.get("answer") {
        let a = a.as_str().map(String::from).unwrap_or_else(|| a.to_string());
        state::queue_answer(a);
        return json!({"ok": true});
    }
    if let Some(w) = v.get("show").and_then(|x| x.as_str()) {
        match w {
            "settings" => settings::show(),
            "open" => openwin::show(),
            _ => files::show(),
        }
        return json!({"ok": true});
    }
    if let Some(g) = v.get("go").and_then(|x| x.as_array()) {
        files::show();
        let (l, p) = (g.first().and_then(|x| x.as_str()).unwrap_or("home"), g.get(1).and_then(|x| x.as_str()).unwrap_or(""));
        files::go_to(l, p, true);
        return json!({"ok": true});
    }
    if let Some(n) = v.get("activate").and_then(|x| x.as_str()) {
        return json!({"ok": files::activate_name(n)});
    }
    if let Some(m) = v.get("menu").and_then(|x| x.as_array()) {
        let (n, c) = (m.first().and_then(|x| x.as_str()).unwrap_or(""), m.get(1).and_then(|x| x.as_str()).unwrap_or(""));
        return json!({"ok": files::menu_choice(n, c)});
    }
    if let Some(o) = v.get("open") {
        let r = Req { loc: s(o, "loc"), path: s(o, "path"), name: Some(s(o, "name")).filter(|n| !n.is_empty()).unwrap_or_else(|| s(o, "path").rsplit('/').next().unwrap_or("").to_string()), ro: o.get("ro").and_then(|x| x.as_bool()).unwrap_or(false) };
        let how = s(o, "how");
        let force = (!how.is_empty()).then(|| Choice { how, app: s(o, "app"), app_name: s(o, "app") });
        open::open(r, force).await;
        return json!({"ok": true});
    }
    if let Some(id) = v.get("done").and_then(|x| x.as_str()) {
        return json!({"ok": opened::done(id.to_string()).await});
    }
    if let Some(id) = v.get("drop_lock").and_then(|x| x.as_str()) {
        // the lock ended behind the app's back (as when it is lost to someone else)
        return json!({"ok": opened::drop_lock(id).await});
    }
    if let Some(u) = v.get("upload").and_then(|x| x.as_array()) {
        files::upload_files(u.iter().filter_map(|x| x.as_str()).map(std::path::PathBuf::from).collect()).await;
        return json!({"ok": true, "status": files::status_text()});
    }
    if let Some(n) = v.get("click").and_then(|x| x.as_str()) {
        let Some(w) = widget(n) else { return json!({"error": format!("no {n}")}) };
        if let Some(b) = w.downcast_ref::<gtk::Button>() {
            b.emit_clicked();
        } else if let Some(sw) = w.downcast_ref::<gtk::Switch>() {
            sw.set_active(!sw.is_active());
        } else {
            return json!({"error": format!("{n}: not a button")});
        }
        return json!({"ok": true});
    }
    if let Some(a) = v.get("set").and_then(|x| x.as_array()) {
        let n = a.first().and_then(|x| x.as_str()).unwrap_or("");
        let val = a.get(1).and_then(|x| x.as_str()).unwrap_or("");
        let Some(w) = widget(n) else { return json!({"error": format!("no {n}")}) };
        if let Some(e) = w.downcast_ref::<gtk::Entry>() {
            e.set_text(val);
        } else if let Some(e) = w.downcast_ref::<gtk::PasswordEntry>() {
            e.set_text(val);
        } else if let Some(sw) = w.downcast_ref::<gtk::Switch>() {
            sw.set_active(val == "true");
        } else {
            return json!({"error": format!("{n}: not settable")});
        }
        return json!({"ok": true});
    }
    if let Some(n) = v.get("get").and_then(|x| x.as_str()) {
        return match widget(n) {
            Some(w) => json!({"text": text_of(&w), "sensitive": w.is_sensitive()}),
            None => json!({"error": format!("no {n}")}),
        };
    }
    // where a list entry's name is drawn, in the window's surface (the tests point at it)
    if let Some(n) = v.get("where").and_then(|x| x.as_str()) {
        let Some(w) = files::window() else { return json!({"error": "no window"}) };
        let Some(l) = find_label(&w.clone().upcast(), n) else { return json!({"error": format!("no {n} shown")}) };
        let p = l.compute_point(&w, &gtk::graphene::Point::new(l.width() as f32 / 2.0, l.height() as f32 / 2.0));
        let (sx, sy) = w.surface_transform();
        return match p {
            Some(p) => json!({"x": p.x() as f64 + sx, "y": p.y() as f64 + sy, "win": [w.width(), w.height()]}),
            None => json!({"error": "not placed"}),
        };
    }
    // the menu open now: its choices as drawn (mapped, with a size)
    if v.get("popover").is_some() {
        let Some(p) = files::popover() else { return json!({"open": false}) };
        let mut labels = Vec::new();
        collect_labels(&p.clone().upcast(), &mut labels);
        return json!({"open": p.is_visible() && p.is_mapped(), "w": p.width(), "h": p.height(), "items": labels});
    }
    if let Some(k) = v.get("popkey").and_then(|x| x.as_str()) {
        let Some(p) = files::popover() else { return json!({"error": "no menu"}) };
        // a choice by its words, as a click on it does
        let mut found = None;
        find_button(&p.clone().upcast(), k, &mut found);
        return match found {
            Some(b) => {
                b.activate();
                json!({"ok": true})
            }
            None => json!({"error": format!("no {k}")}),
        };
    }
    if v.get("look").is_some() {
        let l = crate::theme::current();
        return json!({"base": l.base, "night": l.night, "accent": l.accent, "narrow": l.narrow,
                      "windows": gtk::Window::list_toplevels().iter().filter(|w| w.is_visible()).map(|w| json!({"name": w.widget_name().to_string(), "classes": w.css_classes().iter().map(|c| c.to_string()).collect::<Vec<_>>()})).collect::<Vec<_>>()});
    }
    // a picture of the files window (PNG), for its colours
    if let Some(path) = v.get("shot").and_then(|x| x.as_str()) {
        let Some(w) = files::window() else { return json!({"error": "no window"}) };
        let pt = gtk::WidgetPaintable::new(Some(&w));
        let (wd, ht) = (w.width(), w.height());
        let snap = gtk::Snapshot::new();
        pt.snapshot(&snap, wd as f64, ht as f64);
        let Some(node) = snap.to_node() else { return json!({"error": "nothing drawn"}) };
        let Some(r) = w.native().and_then(|n| n.renderer()) else { return json!({"error": "no renderer"}) };
        let t = r.render_texture(&node, None);
        return match t.save_to_png(path) {
            Ok(_) => json!({"ok": true, "w": wd, "h": ht}),
            Err(e) => json!({"error": e.to_string()}),
        };
    }
    if v.get("quit").is_some() {
        let ok = crate::craft::close_all().await & opened::finish_all().await;
        if let Some(a) = state::app() {
            glib::idle_add_local_once(move || a.quit());
        }
        return json!({"ok": ok});
    }
    json!({"error": "what?"})
}

fn find_label(w: &gtk::Widget, text: &str) -> Option<gtk::Widget> {
    if let Some(l) = w.downcast_ref::<gtk::Label>() {
        if l.text() == text && l.is_mapped() {
            return Some(w.clone());
        }
    }
    let mut c = w.first_child();
    while let Some(x) = c {
        if let Some(f) = find_label(&x, text) {
            return Some(f);
        }
        c = x.next_sibling();
    }
    None
}

fn collect_labels(w: &gtk::Widget, out: &mut Vec<Value>) {
    if let Some(l) = w.downcast_ref::<gtk::Label>() {
        if l.is_mapped() && !l.text().is_empty() {
            let fg = l.color();
            out.push(json!({"text": l.text().to_string(), "w": l.width(), "h": l.height(), "fg": format!("#{:02x}{:02x}{:02x}", (fg.red() * 255.0) as u8, (fg.green() * 255.0) as u8, (fg.blue() * 255.0) as u8)}));
        }
    }
    let mut c = w.first_child();
    while let Some(x) = c {
        collect_labels(&x, out);
        c = x.next_sibling();
    }
}

fn find_button(w: &gtk::Widget, text: &str, out: &mut Option<gtk::Widget>) {
    if out.is_some() {
        return;
    }
    if let Some(l) = w.downcast_ref::<gtk::Label>() {
        if l.text() == text {
            let mut p = l.parent();
            while let Some(x) = p {
                if x.type_().name() == "GtkModelButton" {
                    *out = Some(x);
                    return;
                }
                p = x.parent();
            }
        }
    }
    let mut c = w.first_child();
    while let Some(x) = c {
        find_button(&x, text, out);
        c = x.next_sibling();
    }
}
