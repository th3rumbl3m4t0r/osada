//! The files window: osada's places and folders, files opened by a double click (what is set for
//! their type: osada's office or a program here), a menu on the right button, files dropped in
//! going up.
use crate::config::Choice;
use crate::open::{self, Req};
use crate::remote::{self, Entry, Place};
use crate::{apps, dialogs, openwin, state, theme};
use gtk::prelude::*;
use gtk::{gdk, gio, glib};
use std::cell::RefCell;
use std::rc::Rc;

#[derive(Default)]
struct View {
    places: Vec<Place>,
    loc: String,
    path: String,
    entries: Vec<Entry>,
    back: Vec<(String, String)>,
}

struct Ui {
    win: gtk::ApplicationWindow,
    places: gtk::Box,
    model: gtk::StringList,
    sel: gtk::SingleSelection,
    list: gtk::ColumnView,
    status: gtk::Label,
    who: gtk::Label,
    title: gtk::Label,
    back: gtk::Button,
    up: gtk::Button,
    openb: gtk::Button,
    view: RefCell<View>,
}

thread_local! {
    static UI: RefCell<Option<Rc<Ui>>> = const { RefCell::new(None) };
}

fn ui() -> Option<Rc<Ui>> {
    UI.with(|u| u.borrow().clone())
}

pub fn window() -> Option<gtk::ApplicationWindow> {
    ui().map(|u| u.win.clone())
}

fn say(t: &str) {
    if let Some(u) = ui() {
        u.status.set_text(t);
    }
}

fn human(n: u64) -> String {
    let f = n as f64;
    if n < 1024 {
        format!("{n} B")
    } else if f < 1048576.0 {
        format!("{:.0} kB", f / 1024.0)
    } else if f < 1073741824.0 {
        format!("{:.1} MB", f / 1048576.0)
    } else {
        format!("{:.1} GB", f / 1073741824.0)
    }
}

fn join(dir: &str, name: &str) -> String {
    if dir.is_empty() { name.to_string() } else { format!("{dir}/{name}") }
}

pub fn show() {
    if let Some(u) = ui() {
        u.win.present();
        return;
    }
    let Some(app) = state::app() else { return };
    let u = Rc::new(build(&app));
    UI.with(|x| *x.borrow_mut() = Some(u.clone()));
    {
        u.win.connect_close_request(|_| {
            UI.with(|x| *x.borrow_mut() = None);
            glib::Propagation::Proceed
        });
    }
    u.win.present();
    refresh_open_count();
    load_places();
}

fn bar_button(label: &str, name: &str, tip: &str) -> gtk::Button {
    let b = gtk::Button::with_label(&theme::caps(label));
    b.set_widget_name(name);
    if !tip.is_empty() {
        b.set_tooltip_text(Some(tip));
    }
    b
}

/// an entry of the modern look's menu: osada's icon, its name
fn sb_button(icon: &str, label: &str, name: &str) -> gtk::Button {
    let b = gtk::Button::new();
    b.add_css_class("sb");
    b.set_widget_name(name);
    let bx = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    bx.append(&theme::icon(icon, "dim", 20));
    let l = gtk::Label::new(Some(label));
    l.set_xalign(0.0);
    l.set_ellipsize(gtk::pango::EllipsizeMode::End);
    bx.append(&l);
    b.set_child(Some(&bx));
    b.set_tooltip_text(Some(label));
    b
}

fn mode_label() -> String {
    if theme::current().night { "night".into() } else { "day".into() }
}

fn build(app: &gtk::Application) -> Ui {
    let look = theme::current();
    let modern = look.base == "modern";
    let win = gtk::ApplicationWindow::builder().application(app).title("osada").default_width(980).default_height(620).build();
    win.set_widget_name("files-window");
    win.add_css_class(if modern { "look-modern" } else { "look-x11" });

    // the menu (≡): what is not a button of the bar
    let menu = gio::Menu::new();
    menu.append(Some("This folder in the browser"), Some("app.folder-in-browser"));
    menu.append(Some("About osada desktop"), Some("app.about"));
    menu.append(Some("Quit"), Some("app.quit"));
    let mb = gtk::MenuButton::builder().icon_name("open-menu-symbolic").menu_model(&menu).build();
    mb.set_tooltip_text(Some("Menu"));
    mb.set_widget_name("menu");

    let back = gtk::Button::from_icon_name("go-previous-symbolic");
    back.set_tooltip_text(Some("Back"));
    back.set_widget_name("back");
    let up = gtk::Button::from_icon_name("go-up-symbolic");
    up.set_tooltip_text(Some("Up a folder"));
    up.set_widget_name("up");
    let title = gtk::Label::new(None);
    title.add_css_class("crumb");
    title.set_ellipsize(gtk::pango::EllipsizeMode::Start);
    title.set_xalign(0.0);
    title.set_hexpand(true);
    title.set_widget_name("title");
    let reload = bar_button("Refresh", "refresh", "Read the folder again");
    let mkdir = bar_button("New folder", "new-folder", "A new folder here");
    let upload = bar_button("Upload", "upload", "Upload files here (or drop them on the list)");
    let openb;
    let places = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    places.set_widget_name("places");
    let modeb;

    // the folder's bar: back, up, where, what can be done here
    let tools = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    tools.add_css_class("toolbar");
    tools.append(&back);
    tools.append(&up);
    tools.append(&title);
    tools.append(&reload);
    tools.append(&mkdir);
    tools.append(&upload);

    let settingsb;
    let mailb;
    let root = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    let page = gtk::Box::new(gtk::Orientation::Vertical, 0);
    page.add_css_class("page");
    page.set_hexpand(true);
    if modern {
        // no title bar of the system's: the menu at the left, the window's buttons at the right of the folder's bar
        win.set_titlebar(Some(&gtk::Box::new(gtk::Orientation::Horizontal, 0)));
        let sb = gtk::Box::new(gtk::Orientation::Vertical, 2);
        sb.add_css_class("sidebar");
        sb.set_width_request(if look.narrow { 68 } else { 232 });
        let brand = gtk::Label::new(Some("osada"));
        brand.add_css_class("brand");
        brand.set_xalign(0.0);
        let bh = gtk::WindowHandle::new();
        bh.set_child(Some(&brand));
        sb.append(&bh);
        places.set_orientation(gtk::Orientation::Vertical);
        places.set_spacing(2);
        sb.append(&places);
        let sep = gtk::Box::new(gtk::Orientation::Vertical, 2);
        sep.add_css_class("sb-sep");
        sep.set_vexpand(true);
        sep.set_valign(gtk::Align::End);
        openb = sb_button("app", "Open files", "open-files");
        sep.append(&openb);
        mailb = sb_button("mail", "Mail and calendar", "maildot");
        sep.append(&mailb);
        settingsb = sb_button("settings", "Settings", "settings");
        sep.append(&settingsb);
        modeb = sb_button(if look.night { "night" } else { "day" }, &if look.night { "Night".to_string() } else { "Day".to_string() }, "mode");
        sep.append(&modeb);
        sb.append(&sep);
        root.append(&sb);
        let hh = gtk::WindowHandle::new();
        let hb = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        hb.append(&tools);
        tools.set_hexpand(true);
        tools.remove_css_class("toolbar");
        hb.add_css_class("toolbar");
        hb.append(&mb);
        hb.append(&gtk::WindowControls::new(gtk::PackType::End));
        hh.set_child(Some(&hb));
        page.append(&hh);
    } else {
        // osada's top bar as the window's title bar: OSADA // desktop, the places as tags, the rest
        let tb = gtk::Box::new(gtk::Orientation::Horizontal, 10);
        tb.add_css_class("topbar");
        let bb = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        bb.add_css_class("brand-box");
        let brand = gtk::Label::new(Some("OSADA"));
        brand.add_css_class("brand");
        let small = gtk::Label::new(Some("// desktop"));
        small.add_css_class("brand-small");
        bb.append(&brand);
        bb.append(&small);
        tb.append(&bb);
        tb.append(&places);
        let sp = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        sp.set_hexpand(true);
        tb.append(&sp);
        openb = bar_button("Open files", "open-files", "osada's files open in programs here");
        tb.append(&openb);
        mailb = bar_button("Mail", "maildot", "Mail and calendar (maildot)");
        tb.append(&mailb);
        settingsb = bar_button("Settings", "settings", "");
        tb.append(&settingsb);
        modeb = bar_button(&mode_label(), "mode", "toggle night / day");
        modeb.add_css_class("x11-mode");
        tb.append(&modeb);
        tb.append(&mb);
        tb.append(&gtk::WindowControls::new(gtk::PackType::End));
        let th = gtk::WindowHandle::new();
        th.set_child(Some(&tb));
        win.set_titlebar(Some(&th));
        page.append(&tools);
    }

    let model = gtk::StringList::new(&[]);
    let sel = gtk::SingleSelection::new(Some(model.clone()));
    sel.set_autoselect(false);
    sel.set_can_unselect(true);
    let cv = gtk::ColumnView::new(Some(sel.clone()));
    cv.set_widget_name("list");
    cv.set_show_row_separators(false);
    let col = |title: &str, which: u8, expand: bool| {
        let f = gtk::SignalListItemFactory::new();
        f.connect_setup(move |_, li| {
            let li = li.downcast_ref::<gtk::ListItem>().unwrap();
            let l = gtk::Label::new(None);
            l.set_xalign(if which == 1 { 1.0 } else { 0.0 });
            l.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
            l.set_hexpand(true);
            let child: gtk::Widget = if which == 0 {
                let b = gtk::Box::new(gtk::Orientation::Horizontal, 7);
                b.append(&gtk::Image::new());
                b.append(&l);
                b.upcast()
            } else {
                l.add_css_class(if which == 1 { "size" } else { "time" });
                l.clone().upcast()
            };
            child.set_hexpand(true);
            child.set_halign(gtk::Align::Fill);
            li.set_child(Some(&child));
        });
        f.connect_bind(move |_, li| {
            let li = li.downcast_ref::<gtk::ListItem>().unwrap();
            let Some(u) = ui() else { return };
            let i = li.position() as usize;
            let v = u.view.borrow();
            let Some(e) = v.entries.get(i) else { return };
            let child = li.child().unwrap();
            // the row's number, for the right button (files.rs row_at)
            child.set_widget_name(&format!("row-{i}"));
            match which {
                0 => {
                    let img = child.first_child().and_downcast::<gtk::Image>().unwrap();
                    if e.dir {
                        img.set_icon_name(Some("folder-symbolic"));
                    } else {
                        img.set_from_gicon(&gio::content_type_get_symbolic_icon(&apps::ctype(&e.name)));
                    }
                    child.last_child().and_downcast::<gtk::Label>().unwrap().set_text(&if e.dir { format!("{}/", e.name) } else { e.name.clone() });
                }
                1 => child.downcast_ref::<gtk::Label>().unwrap().set_text(&if e.dir { String::new() } else { human(e.size) }),
                _ => child.downcast_ref::<gtk::Label>().unwrap().set_text(&e.modified),
            }
        });
        let t = if theme::x11() { title.to_lowercase() } else { title.to_string() };
        let c = gtk::ColumnViewColumn::new(Some(&t), Some(f));
        c.set_expand(expand);
        c.set_resizable(true);
        if which == 1 {
            c.set_fixed_width(100);
        } else if which == 2 {
            c.set_fixed_width(170);
        }
        c
    };
    cv.append_column(&col("Name", 0, true));
    cv.append_column(&col("Size", 1, false));
    cv.append_column(&col("Modified", 2, false));
    cv.connect_activate(|_, i| activate(i));
    // the right button: the menu of the row under it (picked first, as a file manager does), or
    // the folder's where there is no row
    {
        let g = gtk::GestureClick::builder().button(gdk::BUTTON_SECONDARY).build();
        g.connect_pressed(|g, _, x, y| {
            g.set_state(gtk::EventSequenceState::Claimed);
            let Some(w) = g.widget() else { return };
            match row_at(&w, x, y) {
                Some(i) => context_menu(i, &w, x, y),
                None => folder_menu(&w, x, y),
            }
        });
        cv.add_controller(g);
    }
    let sw = gtk::ScrolledWindow::builder().child(&cv).vexpand(true).build();

    let status = gtk::Label::new(None);
    status.set_xalign(0.0);
    status.set_widget_name("status");
    status.set_ellipsize(gtk::pango::EllipsizeMode::End);
    status.set_hexpand(true);
    let sbar = gtk::Box::new(gtk::Orientation::Horizontal, 14);
    sbar.add_css_class("statusbar");
    sbar.append(&status);
    let who = gtk::Label::new(None);
    who.set_widget_name("who");
    sbar.append(&who);
    page.append(&sw);
    page.append(&sbar);
    root.append(&page);
    win.set_child(Some(&root));

    let drop = gtk::DropTarget::new(gdk::FileList::static_type(), gdk::DragAction::COPY);
    drop.connect_drop(|_, v, _, _| {
        if let Ok(fl) = v.get::<gdk::FileList>() {
            let files: Vec<std::path::PathBuf> = fl.files().iter().filter_map(|f| f.path()).collect();
            glib::spawn_future_local(upload_files(files));
            return true;
        }
        false
    });
    cv.add_controller(drop);

    back.connect_clicked(|_| {
        let Some(u) = ui() else { return };
        let prev = u.view.borrow_mut().back.pop();
        if let Some((l, p)) = prev {
            go_to(&l, &p, false);
        }
    });
    up.connect_clicked(|_| {
        let Some(u) = ui() else { return };
        let (l, p) = {
            let v = u.view.borrow();
            (v.loc.clone(), v.path.trim_matches('/').rsplit_once('/').map(|(d, _)| d.to_string()).unwrap_or_default())
        };
        go_to(&l, &p, true);
    });
    reload.connect_clicked(|_| load_places());
    mkdir.connect_clicked(|_| {
        glib::spawn_future_local(new_folder());
    });
    openb.connect_clicked(|_| openwin::show());
    settingsb.connect_clicked(|_| crate::settings::show());
    mailb.connect_clicked(|_| {
        if let Err(e) = apps::spawn("maildot", &[]) {
            say(&format!("{e}: install maildot (Settings say how)"));
        }
    });
    modeb.connect_clicked(|_| {
        // night / day here (the settings' mode), then the window painted again
        let night = theme::current().night;
        state::change(|c| c.mode = if night { "day".into() } else { "night".into() });
        restyle();
    });
    upload.connect_clicked(|_| {
        let d = gtk::FileDialog::builder().title("Upload to osada").modal(true).build();
        d.open_multiple(window().as_ref(), None::<&gio::Cancellable>, |r| {
            if let Ok(m) = r {
                let files: Vec<std::path::PathBuf> = (0..m.n_items()).filter_map(|i| m.item(i).and_downcast::<gio::File>()).filter_map(|f| f.path()).collect();
                glib::spawn_future_local(upload_files(files));
            }
        });
    });
    Ui { win, places, model, sel, list: cv, status, who, title, back, up, openb, view: RefCell::new(View::default()) }
}

/// the look changed (here or in osada): osada's colours again, the window built again where it was
pub fn restyle() {
    theme::apply();
    let Some(u) = ui() else { return };
    let (loc, path, back, places, entries) = {
        let v = u.view.borrow();
        (v.loc.clone(), v.path.clone(), v.back.clone(), v.places.clone(), v.entries.clone())
    };
    let was_x11 = u.win.has_css_class("look-x11");
    if was_x11 == theme::x11() {
        // the same shape: the colours are enough, the words of the bar too
        if let Some(m) = find(&u.win.clone().upcast(), "mode").and_downcast::<gtk::Button>() {
            if theme::x11() {
                m.set_label(&mode_label());
            } else if let Some(bx) = m.child().and_downcast::<gtk::Box>() {
                if let Some(img) = bx.first_child() {
                    bx.remove(&img);
                }
                bx.prepend(&theme::icon(if theme::current().night { "night" } else { "day" }, "dim", 20));
                if let Some(l) = bx.last_child().and_downcast::<gtk::Label>() {
                    l.set_text(if theme::current().night { "Night" } else { "Day" });
                }
            }
        }
        fill_places();
        return;
    }
    let Some(app) = state::app() else { return };
    let (w, h) = (u.win.width(), u.win.height());
    let old = u.win.clone();
    let nu = Rc::new(build(&app));
    nu.win.set_default_size(w.max(400), h.max(300));
    {
        let mut v = nu.view.borrow_mut();
        v.loc = loc;
        v.path = path;
        v.back = back;
        v.places = places;
        v.entries = entries;
    }
    UI.with(|x| *x.borrow_mut() = Some(nu.clone()));
    nu.win.connect_close_request(|_| {
        UI.with(|x| *x.borrow_mut() = None);
        glib::Propagation::Proceed
    });
    nu.win.present();
    old.destroy();
    refresh_open_count();
    fill_places();
    let (l, p) = here();
    go_to(&l, &p, false);
}

/// a widget by name under another
pub fn find(w: &gtk::Widget, name: &str) -> Option<gtk::Widget> {
    if w.widget_name() == name {
        return Some(w.clone());
    }
    let mut c = w.first_child();
    while let Some(x) = c {
        if let Some(f) = find(&x, name) {
            return Some(f);
        }
        c = x.next_sibling();
    }
    None
}

/// the places as the look shows them: tags in x11's bar, entries of the modern menu
fn fill_places() {
    let Some(u) = ui() else { return };
    while let Some(c) = u.places.first_child() {
        u.places.remove(&c);
    }
    let (places, cur) = {
        let v = u.view.borrow();
        (v.places.clone(), v.loc.clone())
    };
    let modern = !theme::x11();
    if modern && !places.is_empty() {
        let h = gtk::Label::new(Some("Places"));
        h.add_css_class("sb-head");
        h.set_xalign(0.0);
        u.places.append(&h);
    }
    for (i, p) in places.iter().enumerate() {
        let b = if modern {
            let icon = if i == 0 { "home" } else if p.loc.starts_with('s') && p.loc[1..].chars().all(|c| c.is_ascii_digit()) { "shared" } else { "files" };
            sb_button(icon, &p.name, &format!("place-{i}"))
        } else {
            let b = gtk::Button::with_label(&p.name);
            b.add_css_class("nav");
            b.set_widget_name(&format!("place-{i}"));
            b
        };
        if p.loc == cur {
            b.add_css_class("on");
        }
        let loc = p.loc.clone();
        b.connect_clicked(move |_| go_to(&loc, "", true));
        u.places.append(&b);
    }
}

pub fn refresh_open_count() {
    if let Some(u) = ui() {
        let n = crate::opened::count() + crate::craft::snapshot().len();
        let t = if n > 0 { format!("Open files ({n})") } else { "Open files".into() };
        match u.openb.child().and_downcast::<gtk::Box>() {
            Some(bx) => {
                if let Some(l) = bx.last_child().and_downcast::<gtk::Label>() {
                    l.set_text(&t);
                }
            }
            None => u.openb.set_label(&theme::caps(&t)),
        }
    }
}

/// the places (again) and the folder shown (again)
pub fn load_places() {
    let Some(r) = state::remote() else {
        say("Not signed in: Settings, in the menu.");
        return;
    };
    say("asking osada…");
    glib::spawn_future_local(async move {
        let me = gio::spawn_blocking(move || r.me()).await;
        let Some(u) = ui() else { return };
        let me = match me {
            Ok(Ok(m)) => m,
            Ok(Err(e)) => return say(&e.to_string()),
            Err(_) => return say("failed"),
        };
        let mut all = me.places.clone();
        all.extend(me.shared.iter().cloned());
        let cur = u.view.borrow().loc.clone();
        u.view.borrow_mut().places = all.clone();
        let host = state::cfg().server.split("://").nth(1).unwrap_or_default().to_string();
        u.who.set_text(&format!("{} @ {}", me.user, host));
        // osada's look of the account (a change there: the window painted again)
        if theme::from_server(me.look.clone()) {
            restyle();
        }
        let Some(u) = ui() else { return };
        let (loc, path) = if !cur.is_empty() && all.iter().any(|p| p.loc == cur) {
            (cur, u.view.borrow().path.clone())
        } else {
            (all.first().map(|p| p.loc.clone()).unwrap_or_else(|| "home".into()), String::new())
        };
        u.view.borrow_mut().loc = loc.clone();
        fill_places();
        go_to(&loc, &path, false);
    });
}

/// a folder of a place
pub fn go_to(loc: &str, path: &str, remember: bool) {
    let Some(u) = ui() else { return };
    let Some(r) = state::remote() else { return };
    {
        let mut v = u.view.borrow_mut();
        if remember && !v.loc.is_empty() && (v.loc != loc || v.path != path) {
            let prev = (v.loc.clone(), v.path.clone());
            v.back.push(prev);
        }
        v.loc = loc.to_string();
        v.path = path.trim_matches('/').to_string();
    }
    let place = u.view.borrow().places.iter().find(|p| p.loc == loc).map(|p| p.name.clone()).unwrap_or_else(|| loc.to_string());
    u.title.set_text(&if path.trim_matches('/').is_empty() { format!("{place} /") } else { format!("{place} / {} /", path.trim_matches('/').replace('/', " / ")) });
    u.sel.set_selected(gtk::INVALID_LIST_POSITION);
    u.up.set_sensitive(!path.trim_matches('/').is_empty());
    u.back.set_sensitive(!u.view.borrow().back.is_empty());
    {
        let mut c = u.places.first_child();
        let i = u.view.borrow().places.iter().position(|p| p.loc == loc);
        while let Some(x) = c {
            let on = i.map(|i| x.widget_name() == format!("place-{i}").as_str()).unwrap_or(false);
            if on { x.add_css_class("on") } else { x.remove_css_class("on") }
            c = x.next_sibling();
        }
    }
    say("…");
    let (l, p) = (loc.to_string(), path.to_string());
    glib::spawn_future_local(async move {
        let res = gio::spawn_blocking(move || r.list(&l, &p)).await;
        let Some(u) = ui() else { return };
        match res {
            Ok(Ok(list)) => {
                let n = list.len();
                u.view.borrow_mut().entries = list;
                let idx: Vec<String> = (0..n).map(|i| i.to_string()).collect();
                u.model.splice(0, u.model.n_items(), &idx.iter().map(String::as_str).collect::<Vec<_>>());
                say(&format!("{n} item{}", if n == 1 { "" } else { "s" }));
            }
            Ok(Err(e)) => say(&e.to_string()),
            Err(_) => say("failed"),
        }
    });
}

pub fn here() -> (String, String) {
    ui().map(|u| {
        let v = u.view.borrow();
        (v.loc.clone(), v.path.clone())
    })
    .unwrap_or_default()
}

pub fn entries() -> Vec<Entry> {
    ui().map(|u| u.view.borrow().entries.clone()).unwrap_or_default()
}

fn entry(i: u32) -> Option<Entry> {
    ui().and_then(|u| u.view.borrow().entries.get(i as usize).cloned())
}

fn req_of(e: &Entry) -> Req {
    let (loc, path) = here();
    Req { loc, path: if e.itself { path } else { join(&path, &e.name) }, name: e.name.clone(), ro: false }
}

fn activate(i: u32) {
    let Some(e) = entry(i) else { return };
    if e.dir {
        let (loc, path) = here();
        go_to(&loc, &join(&path, &e.name), true);
    } else {
        glib::spawn_future_local(open::open(req_of(&e), None));
    }
}

/// by name (the tests): a folder entered, a file opened as a double click does
pub fn activate_name(name: &str) -> bool {
    match entries().iter().position(|e| e.name == name) {
        Some(i) => {
            activate(i as u32);
            true
        }
        None => false,
    }
}

struct Item {
    label: String,
    name: String,
    f: Rc<dyn Fn()>,
}

fn add(v: &mut Vec<Item>, label: &str, name: &str, f: impl Fn() + 'static) {
    v.push(Item { label: label.to_string(), name: name.to_string(), f: Rc::new(f) });
}

thread_local! {
    static POP: RefCell<Option<gtk::PopoverMenu>> = const { RefCell::new(None) };
}

/// the menu open now (the tests: what it shows)
pub fn popover() -> Option<gtk::PopoverMenu> {
    POP.with(|p| p.borrow().clone())
}

/// a menu of GTK's own (a PopoverMenu on the list) at the pointer, its choices in sections
fn show_menu(w: &gtk::Widget, x: f64, y: f64, items: Vec<Item>) {
    let Some(u) = ui() else { return };
    let cv: gtk::Widget = u.list.clone().upcast();
    if let Some(old) = popover() {
        old.popdown();
    }
    let menu = gio::Menu::new();
    let ag = gio::SimpleActionGroup::new();
    let mut sec = gio::Menu::new();
    let mut last = 0u8;
    for (k, it) in items.iter().enumerate() {
        let s = section_of(&it.name);
        if s != last && sec.n_items() > 0 {
            menu.append_section(None, &sec);
            sec = gio::Menu::new();
        }
        last = s;
        let a = gio::SimpleAction::new(&format!("i{k}"), None);
        let f = it.f.clone();
        a.connect_activate(move |_, _| f());
        ag.add_action(&a);
        let mi = gio::MenuItem::new(Some(&it.label), Some(&format!("ctx.i{k}")));
        mi.set_attribute_value("osada-name", Some(&it.name.to_variant()));
        sec.append_item(&mi);
    }
    if sec.n_items() > 0 {
        menu.append_section(None, &sec);
    }
    cv.insert_action_group("ctx", Some(&ag));
    let pop = gtk::PopoverMenu::from_model(Some(&menu));
    pop.set_widget_name("context");
    pop.set_parent(&cv);
    pop.set_has_arrow(false);
    pop.set_halign(gtk::Align::Start);
    let p = w.compute_point(&cv, &gtk::graphene::Point::new(x as f32, y as f32)).map(|p| (p.x() as f64, p.y() as f64)).unwrap_or((x, y));
    pop.set_pointing_to(Some(&gdk::Rectangle::new(p.0 as i32, p.1 as i32, 1, 1)));
    pop.connect_closed(|p| {
        let p = p.clone();
        glib::idle_add_local_once(move || {
            POP.with(|x| {
                let mut x = x.borrow_mut();
                if x.as_ref() == Some(&p) {
                    *x = None;
                }
            });
            p.unparent();
        });
    });
    POP.with(|x| *x.borrow_mut() = Some(pop.clone()));
    pop.popup();
}

fn section_of(name: &str) -> u8 {
    match name {
        "ctx-remember" | "ctx-download" | "ctx-browser" | "f-browser" => 1,
        "ctx-rename" | "ctx-delete" => 2,
        "f-new-folder" | "f-upload" | "f-refresh" => 3,
        _ => 0,
    }
}

/// the row (its number) drawn at x, y of the list
fn row_at(cv: &gtk::Widget, x: f64, y: f64) -> Option<u32> {
    let mut p = cv.pick(x, y, gtk::PickFlags::DEFAULT);
    while let Some(w) = p {
        if &w == cv {
            break;
        }
        // the cell's child has the number (a cell: its child; a row: its first cell's)
        let mut c = Some(w.clone());
        for _ in 0..3 {
            let Some(x) = c else { break };
            if let Some(n) = x.widget_name().strip_prefix("row-") {
                return n.parse().ok();
            }
            c = x.first_child();
        }
        p = w.parent();
    }
    None
}

fn context_menu(i: u32, w: &gtk::Widget, x: f64, y: f64) {
    let Some(e) = entry(i) else { return };
    if let Some(u) = ui() {
        u.sel.set_selected(i);
    }
    show_menu(w, x, y, menu_items(&e));
}

/// the right button on no row: what can be done in the folder
fn folder_menu(w: &gtk::Widget, x: f64, y: f64) {
    let mut v = Vec::new();
    add(&mut v, "New folder…", "f-new-folder", || {
        glib::spawn_future_local(new_folder());
    });
    add(&mut v, "Upload files…", "f-upload", || {
        if let Some(b) = window().and_then(|w| find(&w.upcast(), "upload")).and_downcast::<gtk::Button>() {
            b.emit_clicked();
        }
    });
    add(&mut v, "Refresh", "f-refresh", load_places);
    add(&mut v, "This folder in the browser", "f-browser", || {
        let (l, p) = here();
        if let Err(e) = apps::open_url(&state::cfg().browser, &open::folder_url(&l, &p)) {
            say(&e);
        }
    });
    show_menu(w, x, y, v);
}

/// the context menu's choices, by name (the tests click them: "ctx-…")
fn menu_items(e: &Entry) -> Vec<Item> {
    let mut v = Vec::new();
    let r = req_of(e);
    if e.dir {
        let (loc, path) = (r.loc.clone(), r.path.clone());
        add(&mut v, "Open", "ctx-open", move || go_to(&loc, &path, true));
    } else {
        if apps::is_office(&e.name) {
            let r2 = r.clone();
            add(&mut v, "In osada's office (with everyone)", "ctx-office", move || {
                glib::spawn_future_local(open::open(r2.clone(), Some(Choice { how: "office".into(), ..Default::default() })));
            });
        }
        if crate::craft::app_for(&e.name).is_some() && state::cfg().office_in != "browser" && !crate::craft::pins().is_empty() {
            let r2 = r.clone();
            add(&mut v, "In osada's office in the browser", "ctx-office-browser", move || {
                glib::spawn_future_local(open::open(r2.clone(), Some(Choice { how: "browser".into(), ..Default::default() })));
            });
        }
        let (list, def) = apps::for_name(&e.name);
        for a in list.iter().take(6) {
            let r2 = r.clone();
            let c = Choice { how: "program".into(), app: a.id.clone(), app_name: a.name.clone() };
            let label = if def.as_ref().map(|d| d.id == a.id).unwrap_or(false) { format!("In {} (the system's)", a.name) } else { format!("In {}", a.name) };
            add(&mut v, &label, &format!("ctx-app-{}", a.id), move || {
                glib::spawn_future_local(open::open(r2.clone(), Some(c.clone())));
            });
        }
        if list.is_empty() {
            let r2 = r.clone();
            add(&mut v, "As the system opens it", "ctx-system", move || {
                glib::spawn_future_local(open::open(r2.clone(), Some(Choice { how: "system".into(), ..Default::default() })));
            });
        }
        let mut ro = r.clone();
        ro.ro = true;
        let ro_how = if apps::is_office(&e.name) { None } else { Some(Choice { how: "system".into(), ..Default::default() }) };
        add(&mut v, "Read only", "ctx-read", move || {
            let (ro, h) = (ro.clone(), ro_how.clone());
            glib::spawn_future_local(async move {
                let h = h.or_else(|| open::choice_for(&ro)).filter(|c| !["office", "browser", "ask"].contains(&c.how.as_str())).unwrap_or(Choice { how: "system".into(), ..Default::default() });
                if let Err(e) = open::open_as(ro.clone(), h).await {
                    state::notify(&e);
                }
            });
        });
        let ext = apps::ext_of(&e.name);
        if !ext.is_empty() {
            let r2 = r.clone();
            add(&mut v, &format!("Always open .{ext} with…"), "ctx-remember", move || {
                let r2 = r2.clone();
                let ext = ext.clone();
                glib::spawn_future_local(async move {
                    if let Some(c) = open::ask_how(&r2).await {
                        state::change(|cfg| {
                            cfg.types.insert(ext.clone(), c.clone());
                        });
                        say(&format!(".{ext}: {}", if c.how == "office" { "osada's office".to_string() } else { c.app_name.clone() }));
                        open::open(r2, Some(c)).await;
                    }
                });
            });
        }
        let r2 = r.clone();
        add(&mut v, "Download…", "ctx-download", move || download(r2.clone()));
        let r2 = r.clone();
        add(&mut v, "Check out or in…", "ctx-checkout", move || {
            glib::spawn_future_local(check_out(r2.clone()));
        });
    }
    let r2 = r.clone();
    let dir = e.dir;
    add(&mut v, "In the browser", "ctx-browser", move || {
        let url = if dir { open::folder_url(&r2.loc, &r2.path) } else { open::page_url(&r2, true) };
        if let Err(e) = apps::open_url(&state::cfg().browser, &url) {
            say(&e);
        }
    });
    let e2 = e.clone();
    add(&mut v, "Rename…", "ctx-rename", move || {
        glib::spawn_future_local(rename(e2.clone()));
    });
    let e2 = e.clone();
    add(&mut v, "Delete", "ctx-delete", move || {
        glib::spawn_future_local(delete(e2.clone()));
    });
    v
}

/// the context menu's choice by its name, for an entry by name (the tests)
pub fn menu_choice(name: &str, choice: &str) -> bool {
    let Some(e) = entries().into_iter().find(|e| e.name == name) else { return false };
    match menu_items(&e).into_iter().find(|i| i.name == choice) {
        Some(i) => {
            (i.f)();
            true
        }
        None => false,
    }
}

/// The file for this person alone for some days (osada's own lock), or given back.
async fn check_out(r: Req) {
    let Some(rem) = state::remote() else { return };
    let (rr, l, p) = (rem.clone(), r.loc.clone(), r.path.clone());
    let w = match gio::spawn_blocking(move || rr.who(&l, &p)).await {
        Ok(Ok(w)) => w,
        Ok(Err(e)) => return say(&e.to_string()),
        Err(_) => return say("failed"),
    };
    let at = serde_json::json!({ "loc": r.loc, "path": r.path });
    let (url, body, done) = match &w.lock {
        Some(k) if k.mine && k.checkout.is_some() => {
            let b = dialogs::ask(&format!("{} is checked out by you", r.name), "Checked in, the others can write it again.", &["Check in", "Cancel"]).await;
            if b != Some(0) {
                return;
            }
            ("/api/checkout/end", at, format!("{}: checked in", r.name))
        }
        Some(k) => return dialogs::tell(&format!("{} is not free", r.name), &format!("{} has it in {}.", if k.mine { "Your own program" } else { &k.user }, k.app)),
        None if !w.write => return say(&format!("{}: read only for you", r.name)),
        None => {
            let days = [3, 14, 30];
            let b = dialogs::ask(
                &format!("Check out {}", r.name),
                "Only you can write it for as long as you have it, also without a connection. The others read it, and see that you have it and until when.",
                &["3 days", "14 days", "30 days", "Cancel"],
            )
            .await;
            let Some(n) = b.and_then(|i| days.get(i)) else { return };
            let mut at = at;
            at["days"] = serde_json::json!(n);
            ("/api/checkout", at, format!("{}: checked out for {n} days", r.name))
        }
    };
    match gio::spawn_blocking(move || rem.post(url, &body)).await {
        Ok(Ok(_)) => say(&done),
        Ok(Err(e)) => say(&e.to_string()),
        Err(_) => say("failed"),
    }
}

fn download(r: Req) {
    let d = gtk::FileDialog::builder().title("Save a copy").initial_name(r.name.as_str()).modal(true).build();
    d.save(window().as_ref(), None::<&gio::Cancellable>, move |res| {
        let Ok(f) = res else { return };
        let Some(to) = f.path() else { return };
        let Some(rem) = state::remote() else { return };
        let h = remote::href(&r.loc, &r.path);
        say("downloading…");
        glib::spawn_future_local(async move {
            let got = gio::spawn_blocking(move || rem.get(&h).map_err(|e| e.to_string()).and_then(|(b, _)| std::fs::write(&to, b).map_err(|e| e.to_string()))).await;
            say(&match got {
                Ok(Ok(())) => "downloaded".to_string(),
                Ok(Err(e)) => e,
                Err(_) => "failed".into(),
            });
        });
    });
}

async fn new_folder() {
    let Some(name) = dialogs::prompt("New folder", "Its name:", "").await else { return };
    let name = name.trim().to_string();
    if name.is_empty() || name.contains('/') {
        return;
    }
    let (loc, path) = here();
    let Some(rem) = state::remote() else { return };
    let h = remote::href(&loc, &join(&path, &name));
    let st = gio::spawn_blocking(move || rem.mkcol(&h)).await;
    match st {
        Ok(Ok(201)) => go_to(&loc, &path, false),
        Ok(Ok(405)) => say(&format!("{name}: there is one already")),
        Ok(Ok(s)) => say(&format!("{name}: osada answered {s}")),
        Ok(Err(e)) => say(&e.to_string()),
        Err(_) => say("failed"),
    }
}

async fn rename(e: Entry) {
    let Some(name) = dialogs::prompt(&format!("Rename {}", e.name), "Its new name:", &e.name).await else { return };
    let name = name.trim().to_string();
    if name.is_empty() || name.contains('/') || name == e.name {
        return;
    }
    let (loc, path) = here();
    let Some(rem) = state::remote() else { return };
    let (from, to) = (remote::href(&loc, &join(&path, &e.name)), remote::href(&loc, &join(&path, &name)));
    let st = gio::spawn_blocking(move || rem.mv(&from, &to)).await;
    match st {
        Ok(Ok(201 | 204)) => go_to(&loc, &path, false),
        Ok(Ok(412)) => say(&format!("{name}: there is one already")),
        Ok(Ok(423)) => say(&format!("{}: someone has it open", e.name)),
        Ok(Ok(s)) => say(&format!("{}: osada answered {s}", e.name)),
        Ok(Err(er)) => say(&er.to_string()),
        Err(_) => say("failed"),
    }
}

async fn delete(e: Entry) {
    let what = if e.dir { "the folder and everything in it" } else { "the file" };
    let Some(0) = dialogs::ask(&format!("Delete {}?", e.name), &format!("Deletes {what} in osada (its trash keeps it a while, where osada has one)."), &["Delete", "Cancel"]).await else {
        return;
    };
    let (loc, path) = here();
    let Some(rem) = state::remote() else { return };
    let h = remote::href(&loc, &join(&path, &e.name));
    let st = gio::spawn_blocking(move || rem.delete(&h)).await;
    match st {
        Ok(Ok(200 | 204)) => go_to(&loc, &path, false),
        Ok(Ok(423)) => say(&format!("{}: someone has it open", e.name)),
        Ok(Ok(s)) => say(&format!("{}: osada answered {s}", e.name)),
        Ok(Err(er)) => say(&er.to_string()),
        Err(_) => say("failed"),
    }
}

/// files from here up into the folder shown; one there by that name already: "<stem> (2)<ext>"
pub async fn upload_files(files: Vec<std::path::PathBuf>) {
    let (loc, path) = here();
    let Some(rem) = state::remote() else { return };
    let mut n = 0;
    for f in files {
        let Some(name) = f.file_name().map(|s| s.to_string_lossy().to_string()) else { continue };
        if f.is_dir() {
            say(&format!("{name}: folders go up with synced folders (settings), not here"));
            continue;
        }
        say(&format!("uploading {name}…"));
        let (rr, l, p) = (rem.clone(), loc.clone(), path.clone());
        let res = gio::spawn_blocking(move || -> Result<String, String> {
            let bytes = std::fs::read(&f).map_err(|e| e.to_string())?;
            let (stem, ext) = match name.rfind('.') {
                Some(i) if i > 0 => (name[..i].to_string(), name[i..].to_string()),
                _ => (name.clone(), String::new()),
            };
            for k in 1..50 {
                let nm = if k == 1 { name.clone() } else { format!("{stem} ({k}){ext}") };
                let (st, _) = rr.put(&remote::href(&l, &join(&p, &nm)), &bytes, "", "", true).map_err(|e| e.to_string())?;
                if st == 412 {
                    continue;
                }
                if !(200..300).contains(&st) {
                    return Err(format!("{nm}: osada answered {st}"));
                }
                return Ok(nm);
            }
            Err(format!("{name}: no free name"))
        })
        .await;
        match res {
            Ok(Ok(_)) => n += 1,
            Ok(Err(e)) => {
                say(&e);
                return;
            }
            Err(_) => return,
        }
    }
    go_to(&loc, &path, false);
    say(&format!("{n} uploaded"));
}

pub fn status_text() -> String {
    ui().map(|u| u.status.text().to_string()).unwrap_or_default()
}
