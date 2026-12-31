//! The settings: pairing with osada, the browser for osada's office, how files open, osada in
//! Files, starting with the session, synced folders (osada-sync), mail and calendar (maildot).
use crate::config::{self, home};
use crate::remote::{self, Remote};
use crate::{apps, dialogs, files, filesmount, opened, state, sync};
use gtk::prelude::*;
use gtk::{gio, glib};
use std::cell::RefCell;

thread_local! {
    static WIN: RefCell<Option<(gtk::Window, gtk::Box)>> = const { RefCell::new(None) };
}

pub fn show() {
    if let Some((w, _)) = WIN.with(|x| x.borrow().clone()) {
        w.present();
        return;
    }
    let Some(app) = state::app() else { return };
    let w = gtk::Window::builder().application(&app).title("osada: settings").default_width(640).default_height(720).build();
    w.set_widget_name("settings-window");
    crate::theme::titlebar(&w, "settings");
    let content = gtk::Box::new(gtk::Orientation::Vertical, 14);
    for m in [&content] {
        m.set_margin_top(16);
        m.set_margin_bottom(16);
        m.set_margin_start(18);
        m.set_margin_end(18);
    }
    let sw = gtk::ScrolledWindow::builder().child(&content).hscrollbar_policy(gtk::PolicyType::Never).build();
    w.set_child(Some(&sw));
    w.connect_close_request(|_| {
        WIN.with(|x| *x.borrow_mut() = None);
        glib::Propagation::Proceed
    });
    WIN.with(|x| *x.borrow_mut() = Some((w.clone(), content)));
    refresh();
    w.present();
}

fn heading(b: &gtk::Box, t: &str) {
    b.append(&crate::theme::heading(t));
}

fn note(t: &str, name: &str) -> gtk::Label {
    let l = gtk::Label::new(Some(t));
    l.set_xalign(0.0);
    l.set_wrap(true);
    l.set_selectable(true);
    l.add_css_class("dim-label");
    if !name.is_empty() {
        l.set_widget_name(name);
    }
    l
}

fn entry(name: &str, text: &str, placeholder: &str) -> gtk::Entry {
    let e = gtk::Entry::new();
    e.set_widget_name(name);
    e.set_text(text);
    e.set_placeholder_text(Some(placeholder));
    e.set_hexpand(true);
    e
}

fn pw_entry(name: &str, placeholder: &str) -> gtk::PasswordEntry {
    let e = gtk::PasswordEntry::new();
    e.set_widget_name(name);
    e.set_show_peek_icon(true);
    e.set_placeholder_text(Some(placeholder));
    e.set_hexpand(true);
    e
}

fn button(label: &str, name: &str, f: impl Fn(&gtk::Button) + 'static) -> gtk::Button {
    let b = gtk::Button::with_label(label);
    b.set_widget_name(name);
    b.connect_clicked(f);
    b
}

fn row(ws: &[&gtk::Widget]) -> gtk::Box {
    let r = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    for w in ws {
        r.append(*w);
    }
    r
}

fn switch_row(label: &str, name: &str, on: bool, f: impl Fn(bool) + 'static) -> gtk::Box {
    let s = gtk::Switch::new();
    s.set_widget_name(name);
    s.set_active(on);
    s.set_valign(gtk::Align::Center);
    s.connect_state_set(move |_, v| {
        f(v);
        glib::Propagation::Proceed
    });
    let l = gtk::Label::new(Some(label));
    l.set_xalign(0.0);
    l.set_wrap(true);
    l.set_hexpand(true);
    row(&[l.upcast_ref(), s.upcast_ref()])
}

fn bare(u: &str) -> String {
    u.trim().trim_end_matches('/').to_string()
}

fn normalize(server: &str) -> String {
    let s = bare(server);
    if s.is_empty() || s.contains("://") { s } else { format!("https://{s}") }
}

pub fn refresh() {
    let Some((_, b)) = WIN.with(|x| x.borrow().clone()) else { return };
    while let Some(c) = b.first_child() {
        b.remove(&c);
    }
    let c = state::cfg();
    let paired = state::remote().is_some();

    heading(&b, "osada");
    let server = entry("server", &c.server, "https://osada.example.org");
    b.append(&row(&[gtk::Label::new(Some("Server")).upcast_ref(), server.upcast_ref()]));
    let status = note(
        &if paired { format!("Paired as {} with {}.", c.user, c.server) } else { "Not signed in. This computer gets a WebDAV password of its own (osada's settings list it, to remove).".into() },
        "pair-status",
    );
    if paired {
        b.append(&status);
        let s2 = status.clone();
        b.append(&row(&[button("Sign out of osada", "unpair", move |_| {
            glib::spawn_future_local(unpair(s2.clone()));
        }).upcast_ref()]));
    } else {
        let user = entry("user", &c.user, "user name");
        let pw = pw_entry("account-pw", "the account's password");
        b.append(&row(&[gtk::Label::new(Some("Name")).upcast_ref(), user.upcast_ref()]));
        b.append(&row(&[gtk::Label::new(Some("Password")).upcast_ref(), pw.upcast_ref()]));
        let (s2, se, ue, pe) = (status.clone(), server.clone(), user.clone(), pw.clone());
        let signin = button("Sign in", "sign-in", move |_| {
            glib::spawn_future_local(pair(se.text().to_string(), ue.text().to_string(), pe.text().to_string(), false, s2.clone()));
        });
        signin.add_css_class("suggested-action");
        b.append(&row(&[signin.upcast_ref()]));
        let dav = pw_entry("dav-pw", "a WebDAV password from osada's settings");
        let (s2, se, ue, de) = (status.clone(), server.clone(), user.clone(), dav.clone());
        let use_it = button("Use it", "use-dav", move |_| {
            glib::spawn_future_local(pair(se.text().to_string(), ue.text().to_string(), de.text().to_string(), true, s2.clone()));
        });
        let ex = gtk::Expander::new(Some("Or a WebDAV password made in osada's settings"));
        ex.set_child(Some(&row(&[dav.upcast_ref(), use_it.upcast_ref()])));
        b.append(&ex);
        b.append(&status);
    }

    look_section(&b);

    heading(&b, "osada's office");
    b.append(&note(
        "Office files open in osada's office, with everyone in them at once: .docx, .xlsx and .pptx in its apps on this computer, where they are installed (the package osada-craft); everything else, and all of them without the apps, in your browser. The system's default browser, unless a browser's command is given here (Firefox, Chromium, Chrome, Edge… not GNOME Web or other WebKit browsers: osada's office does not run in them).",
        "",
    ));
    let pins = crate::craft::pins();
    let now = match (pins.is_empty(), c.craft_pin.as_str()) {
        (true, _) => "Its apps are not on this computer.".to_string(),
        (_, "") => format!("Its apps on this computer: version {}.", pins.join(", ")),
        (_, p) if pins.iter().any(|x| x == p) => format!("Its apps on this computer: version {p}, as osada's."),
        (_, p) => format!("Its apps on this computer: version {}; osada's is {p}: update osada-craft. Until then they open in the browser.", pins.join(", ")),
    };
    b.append(&note(&now, "office-apps"));
    if !pins.is_empty() {
        b.append(&switch_row("In its apps on this computer", "office-in-apps", c.office_in != "browser", |on| {
            state::change(|c| c.office_in = if on { "" } else { "browser" }.into());
        }));
    }
    if c.browser.is_empty() && apps::default_is_webkit() {
        b.append(&note("The default browser here is a WebKit browser: osada's office does not run in it. Name another one below (firefox, chromium…).", "browser-warn"));
    }
    let br = entry("browser", &c.browser, "the system's default browser");
    let now = note(&format!("Opens in: {}", apps::browser(&c.browser).0), "browser-now");
    {
        let now = now.clone();
        br.connect_changed(move |e| {
            let v = e.text().trim().to_string();
            state::change(|c| c.browser = v.clone());
            now.set_text(&format!("Opens in: {}", apps::browser(&v).0));
        });
    }
    b.append(&row(&[gtk::Label::new(Some("Browser")).upcast_ref(), br.upcast_ref()]));
    b.append(&now);

    heading(&b, "How files open");
    if c.types.is_empty() && c.files.is_empty() {
        b.append(&note("As set by nobody: office files in osada's office, anything else in the system's program for it. \"Always open … with\" in a file's menu sets a type.", ""));
    }
    for (ext, ch) in &c.types {
        let what = match ch.how.as_str() {
            "office" | "osada" => "osada's office".to_string(),
            "browser" => "osada's office in the browser".into(),
            "system" => "the system's program".into(),
            "ask" => "ask each time".into(),
            _ => ch.app_name.clone(),
        };
        let l = gtk::Label::new(Some(&format!(".{ext}: {what}")));
        l.set_xalign(0.0);
        l.set_hexpand(true);
        let e = ext.clone();
        b.append(&row(&[
            l.upcast_ref(),
            button("Forget", &format!("forget-type-{ext}"), move |_| {
                state::change(|c| {
                    c.types.remove(&e);
                });
                refresh();
            })
            .upcast_ref(),
        ]));
    }
    for (i, (k, ch)) in c.files.iter().enumerate() {
        let p = k.splitn(3, '\n').nth(2).unwrap_or(k).to_string();
        let l = gtk::Label::new(Some(&format!("{p}: {}", if ch.app_name.is_empty() { &ch.how } else { &ch.app_name })));
        l.set_xalign(0.0);
        l.set_hexpand(true);
        let k = k.clone();
        b.append(&row(&[
            l.upcast_ref(),
            button("Forget", &format!("forget-file-{i}"), move |_| {
                state::change(|c| {
                    c.files.remove(&k);
                });
                refresh();
            })
            .upcast_ref(),
        ]));
    }

    heading(&b, "This computer");
    let fm = note("", "files-msg");
    {
        let fm = fm.clone();
        b.append(&switch_row("osada in Files (a WebDAV place in the side bar)", "files-mount", c.files_mount, move |on| {
            let fm = fm.clone();
            glib::spawn_future_local(async move { fm.set_text(&files_mount(on).await) });
        }));
    }
    b.append(&fm);
    b.append(&switch_row("Start with the session (in the background: open files watched, osada in Files mounted)", "autostart", c.autostart, |on| {
        match filesmount::autostart(on) {
            Ok(()) => state::change(|c| c.autostart = on),
            Err(e) => state::notify(&e),
        }
    }));

    heading(&b, "Synced folders");
    let sbox = gtk::Box::new(gtk::Orientation::Vertical, 8);
    sbox.set_widget_name("sync");
    b.append(&sbox);
    sync_show(sbox);

    heading(&b, "Mail and calendar");
    if apps::which("maildot").is_some() {
        b.append(&note("maildot: osada's mail, calendar and contacts, a program of its own.", ""));
        b.append(&row(&[button("Open maildot", "maildot", |_| {
            if let Err(e) = apps::spawn("maildot", &[]) {
                state::notify(&e);
            }
        })
        .upcast_ref()]));
    } else {
        b.append(&note(
            if cfg!(target_os = "freebsd") { "maildot (osada's mail, calendar and contacts) is not installed. As root: pkg install maildot" } else { "maildot (osada's mail, calendar and contacts) is not installed. As root: dnf install maildot" },
            "maildot-hint",
        ));
    }
}

/// pairing: a WebDAV password of this computer's own (made with the account's password), or one
/// made in osada's settings; tried before it is kept
async fn pair(server: String, user: String, pw: String, is_dav: bool, status: gtk::Label) {
    let server = normalize(&server);
    let user = user.trim().to_string();
    if server.is_empty() || user.is_empty() || pw.is_empty() {
        status.set_text("The server, the name and a password, please.");
        return;
    }
    status.set_text("signing in…");
    let name = format!("osada desktop on {}", remote::hostname());
    let res = gio::spawn_blocking(move || -> Result<(String, String, String), String> {
        let (u, dav) = if is_dav { (user.clone(), pw) } else { remote::make_password(&server, &user, &pw, &name).map_err(|e| e.to_string())? };
        Remote::new(&server, &u, &dav).me().map_err(|e| e.to_string())?;
        Ok((server, u, dav))
    })
    .await;
    match res {
        Ok(Ok((server, user, dav))) => {
            let old = state::cfg();
            if !old.user.is_empty() {
                config::forget_password(&old);
            }
            let in_file = config::store_password(&server, &user, &dav);
            state::change(|c| {
                c.server = server.clone();
                c.user = user.clone();
                c.pw_in_file = in_file;
            });
            state::reset_remote();
            crate::craft::signed_in();
            state::changed();
            refresh();
            files::load_places();
            if in_file {
                state::notify("No keyring here: the password is kept in ~/.config/osada-desktop/password (only you can read it).");
            }
        }
        Ok(Err(e)) => status.set_text(&e),
        Err(_) => status.set_text("failed"),
    }
}

async fn unpair(status: gtk::Label) {
    let Some(0) = dialogs::ask(
        "Sign out of osada?",
        "Open files are saved up and closed first. The password stays in osada's settings until removed there.",
        &["Sign out", "Cancel"],
    )
    .await
    else {
        return;
    };
    let office = crate::craft::close_all().await;
    if !opened::finish_all().await || !office {
        status.set_text("Some open files are not saved to osada yet: not signed out.");
        return;
    }
    let c = state::cfg();
    if c.files_mount {
        let u = filesmount::uri(&c.server, &c.user);
        let _ = gio::spawn_blocking(move || {
            filesmount::unmount(&u);
            filesmount::bookmark(&u, false);
        })
        .await;
    }
    config::forget_password(&c);
    state::change(|c| {
        c.user.clear();
        c.pw_in_file = false;
        c.files_mount = false;
    });
    state::reset_remote();
    crate::craft::signed_in();
    state::changed();
    refresh();
}

/// osada in Files: on (mounted, bookmarked) or off
pub async fn files_mount(on: bool) -> String {
    let c = state::cfg();
    let pw = config::password(&c);
    if on && pw.is_empty() {
        return "Sign in first.".into();
    }
    let u = filesmount::uri(&c.server, &c.user);
    let r = gio::spawn_blocking(move || {
        if on {
            let r = filesmount::mount(&u, &pw);
            filesmount::bookmark(&u, true);
            r.map(|_| format!("{u} is in Files"))
        } else {
            filesmount::unmount(&u);
            filesmount::bookmark(&u, false);
            Ok("not in Files".into())
        }
    })
    .await
    .unwrap_or_else(|_| Err("failed".into()));
    state::change(|c| c.files_mount = on);
    match r {
        Ok(t) => t,
        Err(e) => format!("bookmarked; mounting it: {e}"),
    }
}

/* ---- synced folders ---- */

fn sync_show(sbox: gtk::Box) {
    while let Some(c) = sbox.first_child() {
        sbox.remove(&c);
    }
    sbox.append(&note("asking osada-sync…", "sync-state"));
    glib::spawn_future_local(async move {
        let st = gio::spawn_blocking(sync::status).await.unwrap_or_default();
        sync_fill(&sbox, st);
    });
}

fn sync_work(sbox: &gtk::Box, what: &str, f: impl FnOnce() -> Result<String, String> + Send + 'static) {
    let sbox = sbox.clone();
    let mut c = sbox.first_child();
    while let Some(x) = c {
        x.set_sensitive(false);
        c = x.next_sibling();
    }
    if let Some(m) = find_label(&sbox, "sync-msg") {
        m.set_text(&format!("{what}…"));
    }
    glib::spawn_future_local(async move {
        let r = gio::spawn_blocking(f).await.unwrap_or_else(|_| Err("failed".into()));
        let st = gio::spawn_blocking(sync::status).await.unwrap_or_default();
        sync_fill(&sbox, st);
        if let Some(m) = find_label(&sbox, "sync-msg") {
            m.set_text(&match r {
                Ok(t) => sync::last_line(&t),
                Err(e) => e,
            });
        }
    });
}

fn find_label(w: &gtk::Box, name: &str) -> Option<gtk::Label> {
    let mut c = w.first_child();
    while let Some(x) = c {
        if x.widget_name() == name {
            return x.downcast::<gtk::Label>().ok();
        }
        c = x.next_sibling();
    }
    None
}

fn sync_fill(sbox: &gtk::Box, st: sync::Status) {
    while let Some(c) = sbox.first_child() {
        sbox.remove(&c);
    }
    let c = state::cfg();
    if !st.installed {
        sbox.append(&note(
            if cfg!(target_os = "freebsd") {
                "osada-sync is not on this computer (it keeps folders here in sync with osada, also with this app closed). As root: pkg install osada-sync"
            } else {
                "osada-sync is not on this computer (it keeps folders here in sync with osada, also with this app closed). As root: dnf install osada-sync"
            },
            "sync-state",
        ));
        return;
    }
    let mine = st.configured && bare(&st.server) == bare(&c.server) && st.user == c.user;
    let other = st.configured && !mine;
    sbox.append(&note(
        &if !st.configured {
            format!("osada-sync{}: not set up yet.", if st.version.is_empty() { String::new() } else { format!(" {}", st.version) })
        } else if other {
            format!("osada-sync syncs with {} at {}, not this osada: stop syncing its folders below, then set it up for this one.", st.user, st.server)
        } else {
            format!("osada-sync {}: {} at {}, every {} s.{}", st.version, st.user, st.server, st.interval, if st.error.is_empty() { String::new() } else { format!(" ({})", st.error) })
        },
        "sync-state",
    ));
    if !mine {
        let paired = state::remote().is_some();
        let setup = button("Set up osada-sync for this osada", "sync-setup", {
            let sbox = sbox.clone();
            move |_| {
                let c = state::cfg();
                let pw = config::password(&c);
                sync_work(&sbox, "signing osada-sync in with this computer's password", move || sync::setup(&c.server, &c.user, &pw));
            }
        });
        setup.set_sensitive(paired && !(other && !st.pairs.is_empty()));
        sbox.append(&row(&[setup.upcast_ref()]));
    }
    for (i, p) in st.pairs.iter().enumerate() {
        let t = gtk::Box::new(gtk::Orientation::Vertical, 2);
        t.set_hexpand(true);
        let l = gtk::Label::new(Some(&format!("{}  ⇄  {}", p.local, p.remote)));
        l.set_xalign(0.0);
        l.set_wrap(true);
        t.append(&l);
        t.append(&note(&if p.error.is_empty() { p.last.clone() } else { format!("problem: {}", p.error) }, &format!("sync-pair-{i}")));
        let local = p.local.clone();
        let rm = button("Stop syncing", &format!("sync-remove-{i}"), {
            let sbox = sbox.clone();
            move |_| {
                let l = local.clone();
                sync_work(&sbox, "stopping", move || sync::remove(&l));
            }
        });
        rm.set_tooltip_text(Some("nothing is deleted, here or in osada"));
        rm.set_valign(gtk::Align::Center);
        sbox.append(&row(&[t.upcast_ref(), rm.upcast_ref()]));
    }
    if mine {
        if st.pairs.is_empty() {
            sbox.append(&note("No folders yet: choose one here and where it goes in osada.", ""));
        }
        let local = entry("sync-local", "", "a folder here, e.g. ~/KeePass");
        let rem = entry("sync-remote", "", "in osada: a place and a folder, e.g. Home/KeePass");
        {
            let rem = rem.clone();
            local.connect_changed(move |e| {
                let d = e.text().to_string();
                if let Some(last) = d.split('/').filter(|s| !s.is_empty()).last() {
                    if rem.text().is_empty() || rem.text().starts_with("Home/") {
                        rem.set_text(&format!("Home/{last}"));
                    }
                }
            });
        }
        let pick = button("Choose…", "sync-pick", {
            let local = local.clone();
            move |b| {
                let d = gtk::FileDialog::builder().title("A folder to sync").modal(true).build();
                let local = local.clone();
                d.select_folder(b.root().and_downcast::<gtk::Window>().as_ref(), None::<&gio::Cancellable>, move |r| {
                    if let Some(p) = r.ok().and_then(|f| f.path()) {
                        local.set_text(&p.display().to_string());
                    }
                });
            }
        });
        sbox.append(&row(&[local.upcast_ref(), pick.upcast_ref()]));
        let add = button("Sync it", "sync-add", {
            let (sbox, local, rem) = (sbox.clone(), local.clone(), rem.clone());
            move |_| {
                let mut l = local.text().trim().to_string();
                if let Some(rest) = l.strip_prefix("~/") {
                    l = home().join(rest).display().to_string();
                }
                let r = rem.text().trim().trim_matches('/').to_string();
                let msg = find_label(&sbox, "sync-msg");
                if !l.starts_with('/') {
                    if let Some(m) = msg {
                        m.set_text("a folder here, from / (Choose… finds one)");
                    }
                    return;
                }
                if !r.contains('/') {
                    if let Some(m) = msg {
                        m.set_text("in osada: a place and a folder, e.g. Home/KeePass");
                    }
                    return;
                }
                sync_work(&sbox, "syncing it the first time", move || sync::add(&l, &r));
            }
        });
        sbox.append(&row(&[rem.upcast_ref(), add.upcast_ref()]));
        if st.service == "systemd" {
            let sb = sbox.clone();
            sbox.append(&switch_row("Keep syncing in the background (osada-sync's user service)", "sync-service", st.service_on, move |on| {
                sync_work(&sb, if on { "starting the service" } else { "stopping the service" }, move || sync::set_service(on).map(|_| "done".into()));
            }));
        } else {
            let user = std::env::var("USER").unwrap_or_default();
            sbox.append(&note(
                &format!(
                    "{}{}",
                    if st.running { "osada-sync is running." } else { "osada-sync is not running in the background." },
                    if st.service == "rc" {
                        format!("\nTo have it run from the start, as root:\n  sysrc osada_sync_enable=YES osada_sync_user={user}\n  service osada_sync start")
                    } else {
                        "\nRun \"osada-sync run\" from the session's start, or \"Sync now\" here.".into()
                    }
                ),
                "sync-rc",
            ));
        }
        let now = button("Sync now", "sync-now", {
            let sbox = sbox.clone();
            move |_| sync_work(&sbox, "syncing", sync::once)
        });
        now.set_sensitive(!st.pairs.is_empty());
        sbox.append(&row(&[now.upcast_ref()]));
    }
    sbox.append(&note("", "sync-msg"));
}

/// osada's look here: as the account has it in osada, or x11 / modern, night / day / the system's, the accent
fn look_section(b: &gtk::Box) {
    let c = state::cfg();
    heading(b, "Look");
    b.append(&note("As osada paints itself for you (Settings in osada: the look, night or day), unless chosen here.", ""));
    let looks = [("", "as in osada"), ("x11", "x11: a bar at the top, sharp, monospace"), ("modern", "modern: a menu at the left, soft")];
    let dl = gtk::DropDown::from_strings(&looks.iter().map(|x| x.1).collect::<Vec<_>>());
    dl.set_widget_name("look");
    dl.set_selected(looks.iter().position(|x| x.0 == c.look).unwrap_or(0) as u32);
    dl.connect_selected_notify(move |d| {
        let v = looks.get(d.selected() as usize).map(|x| x.0).unwrap_or("");
        state::change(|c| c.look = v.to_string());
        restyle();
    });
    let modes = [("", "as in osada"), ("night", "night"), ("day", "day"), ("auto", "as the system (dark or light)")];
    let dm = gtk::DropDown::from_strings(&modes.iter().map(|x| x.1).collect::<Vec<_>>());
    dm.set_widget_name("mode-choice");
    dm.set_selected(modes.iter().position(|x| x.0 == c.mode).unwrap_or(0) as u32);
    dm.connect_selected_notify(move |d| {
        let v = modes.get(d.selected() as usize).map(|x| x.0).unwrap_or("");
        state::change(|c| c.mode = v.to_string());
        restyle();
    });
    let cd = gtk::ColorDialog::new();
    cd.set_with_alpha(false);
    let cb = gtk::ColorDialogButton::new(Some(cd));
    cb.set_widget_name("accent");
    let acc = if c.accent.is_empty() { crate::theme::ACCENT.to_string() } else { c.accent.clone() };
    if let Ok(rgba) = gtk::gdk::RGBA::parse(&acc) {
        cb.set_rgba(&rgba);
    }
    cb.connect_rgba_notify(|b| {
        let r = b.rgba();
        let hex = format!("#{:02x}{:02x}{:02x}", (r.red() * 255.0).round() as u8, (r.green() * 255.0).round() as u8, (r.blue() * 255.0).round() as u8);
        if hex != state::cfg().accent {
            state::change(|c| c.accent = hex.clone());
            restyle();
        }
    });
    let lab = |t: &str| {
        let l = gtk::Label::new(Some(t));
        l.set_xalign(0.0);
        l.set_width_chars(8);
        l
    };
    b.append(&row(&[lab("Look").upcast_ref(), dl.upcast_ref()]));
    b.append(&row(&[lab("Mode").upcast_ref(), dm.upcast_ref()]));
    b.append(&row(&[lab("Accent").upcast_ref(), cb.upcast_ref()]));
}

/// the look changed: every window painted again
fn restyle() {
    glib::idle_add_local_once(|| {
        crate::files::restyle();
        if let Some((w, _)) = WIN.with(|x| x.borrow().clone()) {
            crate::theme::titlebar(&w, "settings");
        }
        crate::openwin::restyle();
    });
}
