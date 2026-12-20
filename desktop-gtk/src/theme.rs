//! osada's two looks in the app, as its pages paint them (static1/x11.css, static1/skin.css):
//!   x11     one bar of menus at the top, a monospace face, sharp corners, night (dark brown) or
//!           day (cool grey), one accent colour;
//!   modern  a menu at the left with osada's icons, a quiet sans-serif, soft corners, night
//!           (deep blue-grey) or day (white on light grey).
//! Which one: as the account has it in osada (/api/desktop/me "look", Round 59), unless set here
//! (settings: look, mode, accent).
use crate::state;
use gtk::prelude::*;
use gtk::{gdk, gio, glib};
use std::cell::RefCell;

#[derive(Clone, Debug, PartialEq)]
pub struct Look {
    /// "x11" or "modern"
    pub base: String,
    pub night: bool,
    /// "#rrggbb"
    pub accent: String,
    /// the left menu narrowed to its icons (modern)
    pub narrow: bool,
}

/// what osada said of the account's look (base, mode, sidebar)
#[derive(Clone, Debug, Default, serde::Deserialize)]
#[serde(default)]
pub struct ServerLook {
    pub base: String,
    pub mode: Option<String>,
    pub sidebar: String,
}

pub const ACCENT: &str = "#3b8a3e";

thread_local! {
    static SERVER: RefCell<Option<ServerLook>> = const { RefCell::new(None) };
    static PROVIDER: RefCell<Option<gtk::CssProvider>> = const { RefCell::new(None) };
    static CUR: RefCell<Option<Look>> = const { RefCell::new(None) };
}

/// osada told the account's look: kept, and the look painted again if it changes what is shown
pub fn from_server(l: Option<ServerLook>) -> bool {
    SERVER.with(|s| *s.borrow_mut() = l);
    let was = CUR.with(|c| c.borrow().clone());
    let now = resolve();
    if was.as_ref() != Some(&now) {
        apply();
        return true;
    }
    false
}

fn hex_ok(s: &str) -> bool {
    s.len() == 7 && s.starts_with('#') && s[1..].chars().all(|c| c.is_ascii_hexdigit())
}

/// the system's preference (the desktop portal's color-scheme: 1 dark, 2 light)
fn system_dark() -> Option<bool> {
    let bus = gio::bus_get_sync(gio::BusType::Session, None::<&gio::Cancellable>).ok()?;
    let r = bus
        .call_sync(
            Some("org.freedesktop.portal.Desktop"),
            "/org/freedesktop/portal/desktop",
            "org.freedesktop.portal.Settings",
            "ReadOne",
            Some(&("org.freedesktop.appearance", "color-scheme").to_variant()),
            None,
            gio::DBusCallFlags::NONE,
            800,
            None::<&gio::Cancellable>,
        )
        .ok()?;
    let v = r.child_value(0);
    let v = v.as_variant().unwrap_or(v);
    match v.get::<u32>()? {
        1 => Some(true),
        2 => Some(false),
        _ => None,
    }
}

/// the look to paint: the settings' choice, else the account's in osada, else x11 at night
pub fn resolve() -> Look {
    let c = state::cfg();
    let srv = SERVER.with(|s| s.borrow().clone()).unwrap_or_default();
    let base = match c.look.as_str() {
        "x11" | "modern" => c.look.clone(),
        _ if srv.base == "modern" => "modern".into(),
        _ => "x11".into(),
    };
    let mode = match c.mode.as_str() {
        "night" | "day" | "auto" => c.mode.clone(),
        _ => srv.mode.clone().unwrap_or_else(|| "night".into()),
    };
    let night = match mode.as_str() {
        "day" => false,
        "auto" => system_dark().unwrap_or(true),
        _ => true,
    };
    let accent = if hex_ok(&c.accent) { c.accent.clone() } else { ACCENT.into() };
    Look { base, night, accent, narrow: srv.sidebar == "narrow" }
}

pub fn current() -> Look {
    CUR.with(|c| c.borrow().clone()).unwrap_or_else(resolve)
}

pub fn x11() -> bool {
    current().base != "modern"
}

/// a button's or a heading's words as the look writes them: x11 in lower case
pub fn caps(s: &str) -> String {
    if x11() { s.to_lowercase() } else { s.to_string() }
}

struct Pal {
    bg: &'static str,
    panel: &'static str,
    panel2: &'static str,
    fg: &'static str,
    dim: &'static str,
    border: &'static str,
    titlebar: &'static str,
    sb: &'static str,
    hover: &'static str,
    ok: &'static str,
    warn: &'static str,
    danger: &'static str,
}

fn pal(l: &Look) -> Pal {
    match (l.base == "modern", l.night) {
        (false, true) => Pal { bg: "#17110c", panel: "#201810", panel2: "#281f16", fg: "#ddd2c4", dim: "#8c7f6d", border: "#4a3c2d", titlebar: "#120d08", sb: "#201810", hover: "#281f16", ok: "#7bbf6a", warn: "#d0a040", danger: "#c0473b" },
        (false, false) => Pal { bg: "#ccd2da", panel: "#dbe0e6", panel2: "#e9edf1", fg: "#1f262e", dim: "#5a636f", border: "#a6afbb", titlebar: "#bfc7d1", sb: "#dbe0e6", hover: "#e9edf1", ok: "#2f7a2a", warn: "#8a6300", danger: "#a8322a" },
        (true, true) => Pal { bg: "#0f1217", panel: "#161a21", panel2: "#1c212a", fg: "#e6e9ef", dim: "#8f98a8", border: "#262d38", titlebar: "#161a21", sb: "#12161c", hover: "rgba(255,255,255,0.055)", ok: "#5cc08a", warn: "#e3b04f", danger: "#ef6b6b" },
        (true, false) => Pal { bg: "#f3f5f8", panel: "#ffffff", panel2: "#f4f6f9", fg: "#1a1f27", dim: "#5c6777", border: "#e1e5eb", titlebar: "#ffffff", sb: "#ffffff", hover: "rgba(15,23,42,0.05)", ok: "#1d8a4b", warn: "#946200", danger: "#c72f2f" },
    }
}

/// the colours of the look (for icons drawn in them)
pub fn colour(which: &str) -> String {
    let l = current();
    let p = pal(&l);
    match which {
        "accent" => l.accent,
        "fg" => p.fg.into(),
        "bg" => p.bg.into(),
        _ => p.dim.into(),
    }
}

fn css(l: &Look) -> String {
    let p = pal(l);
    let modern = l.base == "modern";
    let (r, rs) = if modern { ("12px", "8px") } else { ("0", "0") };
    let font = if modern {
        "\"Inter\", \"Cantarell\", \"Noto Sans\", \"DejaVu Sans\", sans-serif"
    } else {
        "\"DejaVu Sans Mono\", \"JetBrains Mono\", \"IBM Plex Mono\", \"Liberation Mono\", monospace"
    };
    let size = if modern { "14px" } else { "13px" };
    let bsize = if modern { "13px" } else { "12px" };
    let bpad = if modern { "6px 13px" } else { "4px 7px" };
    let on_accent = if modern { "#ffffff" } else { p.bg };
    let mut s = format!(
        r#"
@define-color osbg {bg};
@define-color ospanel {panel};
@define-color ospanel2 {panel2};
@define-color osfg {fg};
@define-color osdim {dim};
@define-color osborder {border};
@define-color ostitlebar {titlebar};
@define-color ossb {sb};
@define-color osaccent {accent};
@define-color osok {ok};
@define-color oswarn {warn};
@define-color osdanger {danger};
@define-color window_bg_color {bg};
@define-color window_fg_color {fg};
@define-color view_bg_color {bg};
@define-color view_fg_color {fg};
@define-color accent_bg_color {accent};
@define-color accent_color {accent};
@define-color accent_fg_color {on_accent};
@define-color popover_bg_color {panel};
@define-color popover_fg_color {fg};
@define-color headerbar_bg_color {panel};
@define-color headerbar_fg_color {fg};
@define-color card_bg_color {panel};
@define-color dialog_bg_color {panel};

window, window.background, dialog, .background {{ background-color: @osbg; color: @osfg; font-family: {font}; font-size: {size}; }}
label {{ color: inherit; }}
.dim-label, label.dim {{ color: @osdim; opacity: 1; }}
label.ok {{ color: @osok; }} label.warn {{ color: @oswarn; }} label.bad {{ color: @osdanger; }}
selection, text selection, label selection {{ background-color: alpha(@osaccent, 0.6); color: @osfg; }}
separator {{ background-color: @osborder; min-width: 1px; min-height: 1px; }}
tooltip, tooltip.background {{ background-color: @ospanel; color: @osfg; border: 1px solid @osborder; border-radius: {rs}; box-shadow: none; }}
tooltip > box {{ padding: 3px 7px; }}

/* buttons: osada's */
button, menubutton > button, dropdown > button, button.toggle {{
  font-family: {font}; font-size: {bsize}; color: @osfg; background: @ospanel2; background-image: none;
  border: 1px solid @osborder; border-radius: {rs}; padding: {bpad}; min-height: 0; min-width: 0;
  box-shadow: none; text-shadow: none; -gtk-icon-shadow: none; outline: none;
}}
button.image-button {{ padding: 4px 6px; }}
button:hover, menubutton > button:hover, dropdown > button:hover {{ border-color: @osaccent; color: @osaccent; }}
button:active, button:checked {{ background: alpha(@osaccent, 0.22); }}
button:disabled {{ opacity: 0.4; color: @osfg; border-color: @osborder; }}
button.primary, button.suggested-action {{ border-color: @osaccent; color: @osaccent; }}
button.primary:hover, button.suggested-action:hover {{ background: @osaccent; color: {on_accent}; }}
button.danger:hover, button.destructive-action:hover {{ border-color: @osdanger; color: @osdanger; }}
button.flat {{ background: transparent; border-color: transparent; }}
button.flat:hover {{ border-color: @osborder; color: @osaccent; }}

entry, spinbutton, passwordentry, textview, text {{ color: @osfg; caret-color: @osaccent; }}
entry, spinbutton, passwordentry {{ background: {entrybg}; border: 1px solid @osborder; border-radius: {rs}; padding: {epad}; min-height: 0; box-shadow: none; outline: none; }}
entry:focus-within, passwordentry:focus-within, spinbutton:focus-within {{ border-color: @osaccent; {focusring} }}
entry image, passwordentry image {{ color: @osdim; }}
textview, textview text {{ background: @ospanel2; }}
checkbutton {{ color: @osfg; }}
checkbutton check, checkbutton radio {{ background: @ospanel2; border: 1px solid @osborder; border-radius: {rs}; box-shadow: none; color: {on_accent}; }}
checkbutton check:checked, checkbutton radio:checked {{ background: @osaccent; border-color: @osaccent; }}
switch {{ background: @ospanel2; border: 1px solid @osborder; border-radius: {swr}; box-shadow: none; }}
switch:checked {{ background: @osaccent; border-color: @osaccent; }}
switch > slider {{ background: @osfg; border-radius: {swr}; box-shadow: none; border: none; min-width: 18px; min-height: 18px; margin: 2px; }}
switch:checked > slider {{ background: {on_accent}; }}
scale trough {{ background: @osborder; }} scale highlight {{ background: @osaccent; }}
progressbar trough {{ background: @ospanel2; border: 1px solid @osborder; border-radius: {rs}; }}
progressbar progress {{ background: @osaccent; border-radius: {rs}; }}
expander title, expander-widget title {{ color: @osfg; }}
expander title > arrow {{ color: @osdim; }}

/* scrollbars: thin, the border's colour */
scrollbar {{ background: transparent; border: none; }}
scrollbar slider {{ background: @osborder; border: none; border-radius: {rs}; min-width: 6px; min-height: 6px; }}
scrollbar slider:hover {{ background: @osdim; }}

/* popovers and menus */
popover > contents, popover.menu > contents, popover.background > contents {{
  background: @ospanel; color: @osfg; border: 1px solid @osborder; border-radius: {r};
  box-shadow: {popshadow}; padding: 4px;
}}
popover > arrow {{ background: @ospanel; border: 1px solid @osborder; }}
popover.menu modelbutton, popover.menu menuitem {{ color: @osfg; padding: {mpad}; border-radius: {rs}; min-height: 0; }}
popover.menu modelbutton:hover, popover.menu modelbutton:focus, popover.menu modelbutton:selected {{ background: {mhover}; color: {mhoverfg}; }}
popover.menu separator {{ margin: 4px 2px; }}
popover.menu label {{ color: inherit; }}
popover listview, popover list {{ background: transparent; color: @osfg; }}
popover listview row:hover, popover list row:hover {{ background: alpha(@osaccent, 0.22); }}

/* lists: osada's file table */
columnview, listview, list, columnview > listview {{ background: @osbg; color: @osfg; }}
columnview > header {{ background: {thbg}; border-bottom: 1px solid @osborder; }}
columnview > header > button {{ background: transparent; border: none; border-radius: 0; color: @osdim; font-size: {thsize}; {thweight} padding: {thpad}; box-shadow: none; }}
columnview > header > button:hover {{ color: @osaccent; }}
columnview > listview > row {{ border-bottom: 1px solid alpha(@osborder, 0.45); }}
columnview > listview > row > cell {{ padding: {tdpad}; }}
columnview > listview > row:hover {{ background: {rowhover}; }}
columnview > listview > row:selected {{ background: alpha(@osaccent, 0.22); color: @osfg; }}
columnview label.size, columnview label.time {{ color: @osdim; }}
columnview image {{ color: @osdim; }}
list > row, listview > row {{ color: @osfg; }}

/* osada's bars */
.topbar {{ background: @ospanel; border-bottom: 1px solid @osborder; padding: 5px 9px; }}
.brand {{ color: @osaccent; font-weight: bold; letter-spacing: {brandls}; padding-right: 8px; }}
.brand-small {{ color: @osdim; }}
.brand-box {{ border-right: 1px solid @osborder; padding-right: 6px; margin-right: 4px; }}
button.nav {{ background: transparent; border: 1px solid transparent; color: @osdim; padding: 1px 7px; font-size: {size}; }}
button.nav:hover {{ color: @osaccent; border-color: @osborder; }}
button.nav.on, button.nav.on:hover {{ color: @osbg; background: @osaccent; border-color: @osaccent; }}
.toolbar {{ background: {tbbg}; border-bottom: 1px solid @osborder; padding: {tbpad}; }}
.crumb {{ color: @osfg; }}
.crumb.dim {{ color: @osdim; }}
.statusbar {{ background: {stbg}; border-top: 1px solid @osborder; padding: {stpad}; color: @osdim; font-size: {stsize}; }}
.statusbar label {{ color: @osdim; }}
.titlebar {{ background: {ttbg}; color: {ttfg}; font-size: {ttsize}; {ttweight} letter-spacing: {ttls}; padding: {ttpad}; border-bottom: 1px solid @osborder; border-top: 1px solid @osborder; }}
.win {{ background: @ospanel; border: 1px solid @osborder; border-radius: {r}; {winshadow} }}
.page {{ background: @osbg; }}
windowcontrols button {{ background: transparent; border: 1px solid transparent; padding: 2px; min-width: 22px; min-height: 22px; border-radius: {rs}; color: @osdim; }}
windowcontrols button:hover {{ color: @osaccent; border-color: @osborder; }}
windowcontrols button.close:hover {{ color: @osdanger; border-color: @osdanger; }}
headerbar {{ background: @ospanel; color: @osfg; border-bottom: 1px solid @osborder; box-shadow: none; min-height: 0; padding: 3px 6px; }}
headerbar .title {{ color: @osfg; font-weight: bold; }}
"#,
        bg = p.bg,
        panel = p.panel,
        panel2 = p.panel2,
        fg = p.fg,
        dim = p.dim,
        border = p.border,
        titlebar = p.titlebar,
        sb = p.sb,
        accent = l.accent,
        ok = p.ok,
        warn = p.warn,
        danger = p.danger,
        font = font,
        size = size,
        bsize = bsize,
        bpad = bpad,
        r = r,
        rs = rs,
        on_accent = on_accent,
        entrybg = if modern { "@ospanel" } else { "@ospanel2" },
        epad = if modern { "5px 10px" } else { "3px 7px" },
        focusring = if modern { "box-shadow: 0 0 0 3px alpha(@osaccent, 0.22);" } else { "" },
        swr = if modern { "999px" } else { "0" },
        popshadow = if modern { if l.night { "0 10px 40px rgba(0,0,0,0.5)" } else { "0 12px 40px rgba(15,23,42,0.18)" } } else { "none" },
        mpad = if modern { "6px 10px" } else { "3px 9px" },
        mhover = if modern { p.hover } else { "@osaccent" },
        mhoverfg = if modern { "@osfg" } else { "@osbg" },
        thbg = if modern { "@osbg" } else { "@ospanel" },
        thsize = if modern { "12px" } else { "10px" },
        thweight = if modern { "font-weight: 600;" } else { "" },
        thpad = if modern { "8px 10px" } else { "4px 7px" },
        tdpad = if modern { "6px 10px" } else { "2px 7px" },
        rowhover = if modern { p.hover } else { "@ospanel2" },
        brandls = if modern { "0" } else { "2px" },
        tbbg = if modern { "@osbg" } else { "@osbg" },
        tbpad = if modern { "8px 16px" } else { "4px 9px" },
        stbg = if modern { "@osbg" } else { "@ostitlebar" },
        stpad = if modern { "6px 24px" } else { "3px 9px" },
        stsize = if modern { "12px" } else { "11px" },
        ttbg = if modern { "transparent" } else { "@ostitlebar" },
        ttfg = if modern { "@osfg" } else { "@osaccent" },
        ttsize = if modern { "14px" } else { "11px" },
        ttweight = if modern { "font-weight: 600;" } else { "" },
        ttls = if modern { "0" } else { "1.5px" },
        ttpad = if modern { "11px 16px" } else { "3px 8px" },
        winshadow = if modern { if l.night { "box-shadow: 0 1px 2px rgba(0,0,0,0.35), 0 6px 24px rgba(0,0,0,0.22);" } else { "box-shadow: 0 1px 2px rgba(15,23,42,0.06), 0 6px 20px rgba(15,23,42,0.06);" } } else { "" },
    );
    if modern {
        s.push_str(&format!(
            r#"
/* the modern look's menu at the left */
.sidebar {{ background: @ossb; border-right: 1px solid @osborder; padding: 14px 10px 12px; }}
.sidebar .brand {{ padding: 0 12px 10px 12px; font-size: 16px; }}
button.sb {{ background: transparent; border: none; border-radius: 8px; color: @osdim; min-height: 38px; padding: 0 12px; font-weight: 500; font-size: 14px; }}
button.sb:hover {{ background: {hover}; color: @osfg; }}
button.sb.on, button.sb.on:hover {{ background: alpha(@osaccent, 0.22); color: @osfg; font-weight: 600; }}
.sb-sep {{ border-top: 1px solid @osborder; margin-top: 10px; padding-top: 10px; }}
.sb-head {{ color: @osdim; font-size: 12px; padding: 10px 12px 4px 12px; }}
"#,
            hover = p.hover
        ));
    }
    s
}

/// the look painted: osada's colours over the whole app, GTK's own dark or light under them
pub fn apply() {
    let l = resolve();
    let Some(d) = gdk::Display::default() else { return };
    if let Some(s) = gtk::Settings::default() {
        s.set_gtk_application_prefer_dark_theme(l.night);
    }
    PROVIDER.with(|pr| {
        let mut pr = pr.borrow_mut();
        let p = pr.get_or_insert_with(|| {
            let p = gtk::CssProvider::new();
            gtk::style_context_add_provider_for_display(&d, &p, gtk::STYLE_PROVIDER_PRIORITY_APPLICATION);
            p
        });
        p.load_from_string(&css(&l));
    });
    CUR.with(|c| *c.borrow_mut() = Some(l));
}

/// one of osada's icons (skin.css) in a colour of the look ("dim", "fg", "accent"), `px` square
pub fn icon(name: &str, colour_of: &str, px: i32) -> gtk::Image {
    let img = gtk::Image::new();
    img.set_pixel_size(px);
    let Some((_, svg)) = crate::icons::ICONS.iter().find(|(n, _)| *n == name) else { return img };
    let svg = svg.replace("#000", &colour(colour_of)).replacen("<svg ", "<svg width='48' height='48' ", 1);
    let bytes = glib::Bytes::from_owned(svg.into_bytes());
    if let Ok(t) = gdk::Texture::from_bytes(&bytes) {
        img.set_paintable(Some(&t));
    }
    img
}

/// osada's bar as a window's title bar: OSADA // what, the window's buttons
pub fn titlebar(win: &impl IsA<gtk::Window>, what: &str) {
    let tb = gtk::Box::new(gtk::Orientation::Horizontal, 10);
    tb.add_css_class("topbar");
    let bb = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    bb.add_css_class("brand-box");
    let brand = gtk::Label::new(Some(if x11() { "OSADA" } else { "osada" }));
    brand.add_css_class("brand");
    let small = gtk::Label::new(Some(&format!("// {what}")));
    small.add_css_class("brand-small");
    bb.append(&brand);
    bb.append(&small);
    tb.append(&bb);
    let sp = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    sp.set_hexpand(true);
    tb.append(&sp);
    tb.append(&gtk::WindowControls::new(gtk::PackType::End));
    let th = gtk::WindowHandle::new();
    th.set_child(Some(&tb));
    win.set_titlebar(Some(&th));
}

/// a section's heading as osada's window titles are
pub fn heading(t: &str) -> gtk::Label {
    let l = gtk::Label::new(Some(&if x11() { t.to_uppercase() } else { t.to_string() }));
    l.set_xalign(0.0);
    l.add_css_class("titlebar");
    l.set_margin_top(6);
    l
}
