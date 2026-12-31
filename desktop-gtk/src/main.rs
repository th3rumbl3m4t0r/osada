//! osada desktop: your osada's files on this computer. A GTK 4 app (no web engine of its own):
//! the files window, files opened in this computer's programs (locked in osada while open, each save
//! going up), office files in osada's office (its apps here, else the browser: everyone in them at once), osada
//! in Files, synced folders (osada-sync). Mail and calendar are maildot's.
mod apps;
mod config;
mod craft;
mod debug;
mod dialogs;
mod files;
mod filesmount;
mod icons;
mod open;
mod opened;
mod openwin;
mod remote;
mod settings;
mod state;
mod sync;
mod theme;

use gtk::prelude::*;
use gtk::{gio, glib};
use std::cell::RefCell;

const VERSION: &str = env!("CARGO_PKG_VERSION");

thread_local! {
    static HOLD_BG: RefCell<Option<gio::ApplicationHoldGuard>> = const { RefCell::new(None) };
    static HOLD_OPEN: RefCell<Option<gio::ApplicationHoldGuard>> = const { RefCell::new(None) };
}

fn actions(app: &gtk::Application) {
    let add = |name: &str, f: fn()| {
        let a = gio::SimpleAction::new(name, None);
        a.connect_activate(move |_, _| f());
        app.add_action(&a);
    };
    add("settings", settings::show);
    add("files", files::show);
    add("open-files", openwin::show);
    add("folder-in-browser", || {
        let (loc, path) = files::here();
        if loc.is_empty() {
            return;
        }
        if let Err(e) = apps::open_url(&state::cfg().browser, &open::folder_url(&loc, &path)) {
            state::notify(&e);
        }
    });
    add("maildot", || {
        if let Err(e) = apps::spawn("maildot", &[]) {
            dialogs::tell(
                "maildot is not installed",
                &format!("{e}. maildot is osada's mail, calendar and contacts. As root: {}", if cfg!(target_os = "freebsd") { "pkg install maildot" } else { "dnf install maildot" }),
            );
        }
    });
    add("about", || {
        let d = gtk::AboutDialog::builder()
            .program_name("osada desktop")
            .version(VERSION)
            .logo_icon_name(state::APP_ID)
            .comments("Your osada's files on this computer: opened in its programs, saved back to osada; office files in osada's office, with everyone in them at once.")
            .license_type(gtk::License::Agpl30Only)
            .website("https://wiki.th3rumbl3.com/desktop/")
            .modal(true)
            .build();
        if let Some(w) = state::app().and_then(|a| a.active_window()) {
            d.set_transient_for(Some(&w));
        }
        d.present();
    });
    add("quit", || {
        glib::spawn_future_local(async {
            let office = craft::close_all().await;
            if !opened::finish_all().await || !office {
                let r = dialogs::ask("Quit anyway?", "Some open files are not saved to osada yet. They stay here: osada desktop saves them up when it starts again (what is open in osada's office, when you open it there again).", &["Quit", "Cancel"]).await;
                if r != Some(0) {
                    return;
                }
            }
            if let Some(a) = state::app() {
                HOLD_BG.with(|h| h.borrow_mut().take());
                HOLD_OPEN.with(|h| h.borrow_mut().take());
                a.quit();
            }
        });
    });
    app.set_accels_for_action("app.quit", &["<Ctrl>q"]);
}

/// kept running while files are open in programs (their saves go up), windows or not
fn hold_while_open() {
    let n = opened::count() + craft::running();
    HOLD_OPEN.with(|h| {
        let mut h = h.borrow_mut();
        if n > 0 && h.is_none() {
            *h = state::app().map(|a| a.hold());
        } else if n == 0 {
            h.take();
        }
    });
}

fn startup(app: &gtk::Application) {
    state::set_app(app);
    // osada's look (x11 or modern, night or day) before the first window
    theme::apply();
    actions(app);
    state::on_change(|| {
        hold_while_open();
        files::refresh_open_count();
        openwin::refresh();
    });
    opened::start();
    craft::start();
    hold_while_open();
    // 0.2's (Electron) start with the session ran a program that is gone now
    let old = std::env::var_os("XDG_CONFIG_HOME").map(std::path::PathBuf::from).unwrap_or_else(|| config::home().join(".config")).join("autostart/osada-desktop.desktop");
    if old.exists() {
        let _ = std::fs::remove_file(&old);
        if state::cfg().autostart {
            let _ = filesmount::autostart(true);
        }
    }
    debug::start();
    let c = state::cfg();
    if c.files_mount && state::remote().is_some() {
        glib::spawn_future_local(async {
            let t = settings::files_mount(true).await;
            eprintln!("osada desktop: {t}");
        });
    }
}

fn front() {
    if state::remote().is_some() {
        files::show();
    } else {
        settings::show();
    }
}

fn main() -> glib::ExitCode {
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "--version") {
        println!("osada desktop {VERSION}");
        return glib::ExitCode::SUCCESS;
    }
    if args.iter().any(|a| a == "--help" || a == "-h") {
        println!("osada desktop {VERSION}: your osada's files on this computer\n\n  osada-desktop               the files (the settings when not signed in)\n  osada-desktop --settings    the settings\n  osada-desktop --open-files  the files open in programs here\n  osada-desktop --background  no window (the session's start: open files watched, osada in Files)");
        return glib::ExitCode::SUCCESS;
    }
    let app = gtk::Application::builder().application_id(state::APP_ID).flags(gio::ApplicationFlags::HANDLES_COMMAND_LINE).build();
    app.connect_startup(startup);
    app.connect_activate(|_| front());
    app.connect_command_line(|app, cl| {
        let a: Vec<String> = cl.arguments().iter().map(|s| s.to_string_lossy().to_string()).collect();
        if a.iter().any(|x| x == "--background") {
            HOLD_BG.with(|h| {
                if h.borrow().is_none() {
                    *h.borrow_mut() = Some(app.hold());
                }
            });
        } else if a.iter().any(|x| x == "--settings") {
            settings::show();
        } else if a.iter().any(|x| x == "--open-files") {
            openwin::show();
        } else {
            front();
        }
        glib::ExitCode::SUCCESS
    });
    app.run()
}
