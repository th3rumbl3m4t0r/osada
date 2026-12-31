//! The others in the document, as they are drawn in it.

use std::collections::HashMap;

use egui::{Align2, Color32, CornerRadius, FontId, Painter, Pos2, Rect, Vec2};
use osada_sync::live::Other;
use serde_json::Value;

/// How long a name stands at its caret after that moved.
const NAME_S: f64 = 3.0;

/// The colour of the member in slot `n`; osada's page has the same (web/craft.js).
pub fn colour(n: u32) -> Color32 {
    const C: [u32; 8] = [0x1a73e8, 0xd93025, 0x188038, 0x9334e6, 0xe37400, 0x007b83, 0xc2185b, 0x5f6368];
    let c = C[n as usize % C.len()];
    Color32::from_rgb((c >> 16) as u8, (c >> 8) as u8, c as u8)
}

/// Who is where, and since when.
#[derive(Default)]
pub struct Who {
    pub all: Vec<Other>,
    moved: HashMap<u32, (Value, f64)>,
}

impl Who {
    /// Whether `o` moved a moment ago, so that its name is shown.
    pub fn named(&mut self, ctx: &egui::Context, o: &Other) -> bool {
        let now = ctx.input(|i| i.time);
        let m = self.moved.entry(o.slot).or_insert_with(|| (o.at.clone(), now));
        if m.0 != o.at {
            *m = (o.at.clone(), now);
        }
        let left = m.1 + NAME_S - now;
        if left > 0.0 {
            ctx.request_repaint_after(std::time::Duration::from_secs_f64(left + 0.05));
        }
        left > 0.0
    }
    /// A caret between `a` and `b` (a bar's ends) with its person's name on it.
    pub fn caret(p: &Painter, a: Pos2, b: Pos2, slot: u32, name: Option<&str>) {
        let c = colour(slot);
        p.line_segment([a, b], egui::Stroke::new(2.0, c));
        Self::flag(p, a, slot, name);
    }
    /// The name above `at`, or a dot where it would be.
    pub fn flag(p: &Painter, at: Pos2, slot: u32, name: Option<&str>) {
        let c = colour(slot);
        let Some(name) = name else {
            p.circle_filled(at, 3.0, c);
            return;
        };
        let g = p.layout_no_wrap(name.chars().take(40).collect(), FontId::proportional(11.0), Color32::WHITE);
        let r = Rect::from_min_size(at - Vec2::new(1.0, g.size().y + 3.0), g.size() + Vec2::new(8.0, 3.0));
        p.rect_filled(r, CornerRadius::same(3), c);
        p.galley(Align2::CENTER_CENTER.align_size_within_rect(g.size(), r).min, g, Color32::WHITE);
    }
    /// What `slot` has selected.
    pub fn area(p: &Painter, r: Rect, slot: u32) {
        p.rect_filled(r, CornerRadius::ZERO, colour(slot).gamma_multiply(0.22));
    }
}
