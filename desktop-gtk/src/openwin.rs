//! The open files: osada's files open in programs here, how each is (saved, not saved yet, a copy
//! after someone else took it), and "done" for a program that cannot be watched.
use crate::opened::{self, Item};
use crate::{dialogs, state};
use gtk::glib;
use gtk::prelude::*;
use std::cell::RefCell;

thread_local! {
    static WIN: RefCell<Option<(gtk::Window, gtk::ListBox)>> = const { RefCell::new(None) };
}

fn clock(ms: i64) -> String {
    let t = (ms / 1000) as libc::time_t;
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    // SAFETY: localtime_r fills tm from t
    unsafe { libc::localtime_r(&t, &mut tm) };
    format!("{:02}:{:02}", tm.tm_hour, tm.tm_min)
}

pub fn describe(it: &Item) -> String {
    let mut s = if it.mode == "read" { format!("read only, in {}", it.app_name) } else { format!("in {}", it.app_name) };
    if it.lost && !it.copy_name.is_empty() {
        s += &format!("; your saves go to {}", it.copy_name);
    }
    if it.pending {
        s += &format!("; not saved to osada yet: {}", it.error);
    } else if it.saved_at > 0 {
        s += &format!("; saved to osada at {}", clock(it.saved_at));
    }
    if it.unknown {
        s += "; press done when you have closed it";
    }
    s
}

pub fn show() {
    if let Some((w, _)) = WIN.with(|x| x.borrow().clone()) {
        w.present();
        return;
    }
    let Some(app) = state::app() else { return };
    let w = gtk::Window::builder().application(&app).title("osada: open files").default_width(560).default_height(320).build();
    w.set_widget_name("open-window");
    crate::theme::titlebar(&w, "open files");
    let list = gtk::ListBox::new();
    list.set_selection_mode(gtk::SelectionMode::None);
    list.add_css_class("boxed-list");
    let sw = gtk::ScrolledWindow::builder().child(&list).vexpand(true).build();
    sw.set_margin_top(12);
    sw.set_margin_bottom(12);
    sw.set_margin_start(12);
    sw.set_margin_end(12);
    w.set_child(Some(&sw));
    w.connect_close_request(|_| {
        WIN.with(|x| *x.borrow_mut() = None);
        glib::Propagation::Proceed
    });
    WIN.with(|x| *x.borrow_mut() = Some((w.clone(), list)));
    refresh();
    w.present();
}

fn button(label: &str, name: &str, tip: &str, f: impl Fn() + 'static) -> gtk::Button {
    let b = gtk::Button::with_label(label);
    b.set_widget_name(name);
    b.set_tooltip_text(Some(tip));
    b.set_valign(gtk::Align::Center);
    b.connect_clicked(move |_| f());
    b
}

/// a row: the file and how it is
fn line(name: &str, state: &str) -> (gtk::Box, gtk::Label) {
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    row.set_margin_top(8);
    row.set_margin_bottom(8);
    row.set_margin_start(10);
    row.set_margin_end(10);
    let text = gtk::Box::new(gtk::Orientation::Vertical, 2);
    text.set_hexpand(true);
    let n = gtk::Label::new(Some(name));
    n.set_xalign(0.0);
    n.add_css_class("heading");
    let d = gtk::Label::new(Some(state));
    d.set_xalign(0.0);
    d.set_wrap(true);
    d.add_css_class("dim-label");
    text.append(&n);
    text.append(&d);
    row.append(&text);
    (row, d)
}

pub fn refresh() {
    let Some((_, list)) = WIN.with(|x| x.borrow().clone()) else { return };
    list.remove_all();
    let items = opened::snapshot();
    let office = crate::craft::snapshot();
    if items.is_empty() && office.is_empty() {
        let l = gtk::Label::new(Some("Nothing of osada's is open in a program here."));
        l.add_css_class("dim-label");
        l.set_margin_top(20);
        l.set_margin_bottom(20);
        list.append(&l);
        return;
    }
    for it in office {
        let (row, d) = line(&it.name, &it.state);
        d.set_widget_name(&format!("state-{}", it.id));
        let id = it.id.clone();
        if it.running {
            row.append(&button("Show", &format!("show-{}", it.id), "its window", move || crate::craft::front(&id)));
            let id = it.id.clone();
            row.append(&button("Close", &format!("close-{}", it.id), "its window closes; osada has everything first", move || crate::craft::close(&id)));
        } else {
            let (forget, name) = (it.id.clone(), it.name.clone());
            row.append(&button("Forget…", &format!("forget-{}", it.id), "what is kept here and not in osada goes", move || {
                let (id, name) = (forget.clone(), name.clone());
                glib::spawn_future_local(async move {
                    let q = dialogs::ask(&format!("Forget what is kept of {name}?"), "osada does not have these changes: they are gone then. The file in osada stays as it is.", &["Forget", "Cancel"]).await;
                    if q == Some(0) {
                        crate::craft::forget(&id);
                    }
                });
            }));
            let b = button("Open", &format!("open-{}", it.id), "in its app: osada gets the changes when there is a connection", move || crate::craft::again(&id));
            b.add_css_class("suggested-action");
            row.append(&b);
        }
        list.append(&row);
    }
    for it in items {
        let (row, d) = line(&it.name, &describe(&it));
        d.set_widget_name(&format!("state-{}", it.id));
        let id = it.id.clone();
        row.append(&button("Show", &format!("show-{}", it.id), "the folder of the copy here", move || opened::show(&id)));
        let id = it.id.clone();
        row.append(&button("Again", &format!("again-{}", it.id), "open it in its program again", move || opened::again(&id)));
        let id = it.id.clone();
        let done = button("Done", &format!("done-{}", it.id), "the last save up to osada, its lock ended", move || {
            glib::spawn_future_local(opened::done(id.clone()));
        });
        done.add_css_class("suggested-action");
        row.append(&done);
        list.append(&row);
    }
}

/// the look changed: osada's bar again
pub fn restyle() {
    if let Some((w, _)) = WIN.with(|x| x.borrow().clone()) {
        crate::theme::titlebar(&w, "open files");
    }
}
