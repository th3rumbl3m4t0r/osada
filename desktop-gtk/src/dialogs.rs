//! Questions and a text prompt. Both take a queued answer first (the tests' debug socket), so the
//! tests never wait for a person.
use crate::state;
use gtk::glib;
use gtk::prelude::*;

fn parent() -> Option<gtk::Window> {
    state::app().and_then(|a| a.active_window())
}

/// a question with buttons: the chosen one's number (None: closed / cancelled)
pub async fn ask(heading: &str, body: &str, buttons: &[&str]) -> Option<usize> {
    if let Some(a) = state::next_answer() {
        eprintln!("osada desktop: asked \"{heading}\" ({}), answered {a}", buttons.join(" / "));
        return a.trim().parse::<usize>().ok().filter(|i| *i < buttons.len());
    }
    let d = gtk::AlertDialog::builder().modal(true).message(heading).detail(body).buttons(buttons.to_vec()).build();
    if let Some(i) = buttons.iter().position(|b| *b == "Cancel") {
        d.set_cancel_button(i as i32);
    }
    d.set_default_button(0);
    d.choose_future(parent().as_ref()).await.ok().map(|i| i as usize)
}

pub fn tell(heading: &str, body: &str) {
    let (h, b) = (heading.to_string(), body.to_string());
    glib::spawn_future_local(async move {
        ask(&h, &b, &["OK"]).await;
    });
}

/// a line of text (None: cancelled)
pub async fn prompt(heading: &str, label: &str, initial: &str) -> Option<String> {
    if let Some(a) = state::next_answer() {
        eprintln!("osada desktop: prompted \"{heading}\", answered {a}");
        return if a == "\u{0}" { None } else { Some(a) };
    }
    let (tx, rx) = async_channel::bounded::<Option<String>>(1);
    let w = gtk::Window::builder().title(heading).modal(true).default_width(380).resizable(false).build();
    if let Some(p) = parent() {
        w.set_transient_for(Some(&p));
    }
    let b = gtk::Box::new(gtk::Orientation::Vertical, 10);
    b.set_margin_top(16);
    b.set_margin_bottom(16);
    b.set_margin_start(16);
    b.set_margin_end(16);
    let l = gtk::Label::new(Some(label));
    l.set_xalign(0.0);
    l.set_wrap(true);
    let e = gtk::Entry::new();
    e.set_text(initial);
    e.set_widget_name("prompt-entry");
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    row.set_halign(gtk::Align::End);
    let cancel = gtk::Button::with_label("Cancel");
    let ok = gtk::Button::with_label("OK");
    ok.add_css_class("suggested-action");
    row.append(&cancel);
    row.append(&ok);
    b.append(&l);
    b.append(&e);
    b.append(&row);
    w.set_child(Some(&b));
    let done = {
        let (w, tx) = (w.clone(), tx.clone());
        move |v: Option<String>| {
            let _ = tx.try_send(v);
            w.close();
        }
    };
    {
        let (d, e) = (done.clone(), e.clone());
        ok.connect_clicked(move |_| d(Some(e.text().to_string())));
    }
    {
        let d = done.clone();
        e.connect_activate(move |e| d(Some(e.text().to_string())));
    }
    {
        let d = done.clone();
        cancel.connect_clicked(move |_| d(None));
    }
    {
        let tx = tx.clone();
        w.connect_close_request(move |_| {
            let _ = tx.try_send(None);
            glib::Propagation::Proceed
        });
    }
    w.present();
    if let Some(dot) = initial.rfind('.').filter(|i| *i > 0) {
        e.select_region(0, initial[..dot].chars().count() as i32);
    } else {
        e.grab_focus();
    }
    rx.recv().await.ok().flatten()
}
