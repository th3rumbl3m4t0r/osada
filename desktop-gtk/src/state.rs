//! What the windows share (the main thread only): the settings, the connection to osada, the app,
//! notes for the person (notifications), and answers queued by the tests' debug socket.
use crate::config::{self, Config};
use crate::remote::Remote;
use gtk::gio;
use gtk::prelude::*;
use std::cell::RefCell;
use std::collections::VecDeque;

pub const APP_ID: &str = "io.github.th3rumbl3m4t0r.osada";

thread_local! {
    static CONFIG: RefCell<Config> = RefCell::new(Config::load());
    static REMOTE: RefCell<Option<Remote>> = const { RefCell::new(None) };
    static APP: RefCell<Option<gtk::Application>> = const { RefCell::new(None) };
    static ANSWERS: RefCell<VecDeque<String>> = const { RefCell::new(VecDeque::new()) };
    static NOTES: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    static LISTENERS: RefCell<Vec<Box<dyn Fn()>>> = const { RefCell::new(Vec::new()) };
}

pub fn cfg() -> Config {
    CONFIG.with(|c| c.borrow().clone())
}

/// a change to the settings, saved at once
pub fn change(f: impl FnOnce(&mut Config)) {
    CONFIG.with(|c| {
        let mut c = c.borrow_mut();
        f(&mut c);
        c.save();
    });
}

/// the connection from the settings (none when not paired)
pub fn remote() -> Option<Remote> {
    if let Some(r) = REMOTE.with(|r| r.borrow().clone()) {
        return Some(r);
    }
    let c = cfg();
    let pw = config::password(&c);
    if c.server.is_empty() || c.user.is_empty() || pw.is_empty() {
        return None;
    }
    let r = Remote::new(&c.server, &c.user, &pw);
    REMOTE.with(|x| *x.borrow_mut() = Some(r.clone()));
    Some(r)
}

pub fn reset_remote() {
    REMOTE.with(|x| *x.borrow_mut() = None);
}

pub fn set_app(a: &gtk::Application) {
    APP.with(|x| *x.borrow_mut() = Some(a.clone()));
}

pub fn app() -> Option<gtk::Application> {
    APP.with(|x| x.borrow().clone())
}

pub fn notify(msg: &str) {
    eprintln!("osada desktop: {msg}");
    NOTES.with(|n| {
        let mut n = n.borrow_mut();
        n.push(msg.to_string());
        let len = n.len();
        if len > 50 {
            n.drain(..len - 50);
        }
    });
    if let Some(a) = app() {
        let n = gio::Notification::new("osada");
        n.set_body(Some(msg));
        a.send_notification(None, &n);
    }
}

pub fn notes() -> Vec<String> {
    NOTES.with(|n| n.borrow().clone())
}

/// tests: the next question's answer (a button's number or a text)
pub fn queue_answer(a: String) {
    ANSWERS.with(|q| q.borrow_mut().push_back(a));
}

pub fn next_answer() -> Option<String> {
    ANSWERS.with(|q| q.borrow_mut().pop_front())
}

/// something changed that windows show (the open files, the pairing)
pub fn on_change(f: impl Fn() + 'static) {
    LISTENERS.with(|l| l.borrow_mut().push(Box::new(f)));
}

pub fn changed() {
    LISTENERS.with(|l| {
        for f in l.borrow().iter() {
            f();
        }
    });
}
