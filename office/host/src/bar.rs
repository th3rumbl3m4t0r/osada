//! A line over the document when something is to be known about it: no connection, somebody has it
//! locked, only to be looked at. The browser's page says so itself; the desktop program has it shown
//! here, with its texts.

use egui::{Align2, Color32, CornerRadius, Frame, Margin, Order, RichText, Vec2};
use serde_json::Value;

#[derive(Default)]
pub struct Bar {
    on: bool,
    texts: Value,
    text: Option<String>,
    bad: bool,
}

impl Bar {
    pub fn new(on: bool, texts: &Value) -> Bar {
        Bar { on, texts: texts.clone(), ..Default::default() }
    }
    pub fn say(&mut self, v: &Value) {
        let phase = v["phase"].as_str().unwrap_or("");
        let key = match phase {
            "error" if v["error"] == "other" => "other",
            "error" => "error",
            "gone" => "gone",
            "opening" => "opening",
            _ if !v["lock"].is_null() => "locked",
            "offline" if v["write"] == true && (v["checkout"] == true || v["shared"] != true) => "offline",
            "offline" if v["write"] == true => "waiting",
            "offline" => "readonly",
            "live" if v["write"] != true => "looking",
            _ => "",
        };
        let who = v["lock"]["user"].as_str().unwrap_or("");
        let why = v["error"].as_str().unwrap_or("");
        self.text(key, matches!(key, "error" | "gone" | "readonly" | "locked" | "other"));
        self.text = self.text.take().map(|t| t.replace("{who}", who).replace("{error}", why));
    }
    /// What it says: one of the texts, or nothing.
    pub fn text(&mut self, key: &str, bad: bool) {
        self.bad = bad;
        self.text = (!key.is_empty()).then(|| self.texts[key].as_str().unwrap_or(key).to_string());
    }
    pub fn show(&self, ctx: &egui::Context) {
        let (true, Some(t)) = (self.on, &self.text) else { return };
        egui::Area::new(egui::Id::unique("osada")).order(Order::Foreground).anchor(Align2::CENTER_BOTTOM, Vec2::new(0.0, -44.0)).interactable(false).show(ctx, |ui| {
            let c = if self.bad { Color32::from_rgb(0xb3, 0x26, 0x1e) } else { Color32::from_rgb(0x3c, 0x40, 0x43) };
            Frame::new().fill(c).corner_radius(CornerRadius::same(6)).inner_margin(Margin::symmetric(14, 8)).show(ui, |ui| {
                // one line, or as wide as the window lets it
                let w = ui.painter().layout_no_wrap(t.clone(), egui::TextStyle::Body.resolve(ui.style()), Color32::WHITE).size().x;
                ui.set_width(w.ceil().min(ctx.content_rect().width() - 60.0).max(80.0));
                ui.label(RichText::new(t).color(Color32::WHITE))
            });
        });
    }
}
