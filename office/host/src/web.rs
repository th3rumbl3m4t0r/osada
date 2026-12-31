//! In a browser: osada's page has the app in its own document and calls these.

use std::cell::RefCell;

use wasm_bindgen::prelude::*;

thread_local! {
    static TICK: RefCell<Option<Box<dyn Fn()>>> = const { RefCell::new(None) };
}

/// How the app is got at between its frames (the page calls `osada_tick`).
pub fn ticker(f: impl Fn() + 'static) {
    TICK.with(|t| *t.borrow_mut() = Some(Box::new(f)));
}

/// Where the app's messages go: `out(json, bytes)`.
#[wasm_bindgen]
pub fn osada_out(out: js_sys::Function) {
    crate::PORT.with(|p| {
        p.borrow_mut().out = Some(Box::new(move |v, b| {
            let bytes = if b.is_empty() { JsValue::NULL } else { js_sys::Uint8Array::from(b).into() };
            if let Err(e) = out.call2(&JsValue::NULL, &v.to_string().into(), &bytes) {
                log::error!("osada: the page did not take a message: {e:?}");
            }
        }));
    });
}

/// A message to the app.
#[wasm_bindgen]
pub fn osada_in(json: &str, bytes: Option<Vec<u8>>) {
    match serde_json::from_str(json) {
        Ok(v) => crate::PORT.with(|p| p.borrow_mut().queue.push_back((v, bytes.unwrap_or_default()))),
        Err(e) => log::error!("osada: no JSON: {e}"),
    }
}

/// What came is taken in, and what is due done. The page calls it after `osada_in` and a few times
/// a second: a page nobody looks at draws no frames.
#[wasm_bindgen]
pub fn osada_tick() {
    TICK.with(|t| {
        if let Some(f) = &*t.borrow() {
            f();
        }
    });
}
