//! In a window of its own: osada's desktop program started the app and listens at the socket
//! OSADA_ROOM names. Both ways: the JSON's length and the bytes' (4 bytes each, little endian),
//! the JSON, the bytes.

use std::io::{BufReader, Read, Write};
use std::os::unix::net::UnixStream;
use std::sync::mpsc::{channel, Receiver};

use serde_json::{json, Value};

use crate::Msg;

const MAX: usize = 1 << 30;

#[derive(Default)]
pub struct Native {
    begun: bool,
    got: Option<Receiver<Msg>>,
}

fn read(r: &mut impl Read) -> std::io::Result<Msg> {
    let mut h = [0u8; 8];
    r.read_exact(&mut h)?;
    let n = |i: usize| u32::from_le_bytes([h[i], h[i + 1], h[i + 2], h[i + 3]]) as usize;
    if n(0) > MAX || n(4) > MAX {
        return Err(std::io::Error::other("too long"));
    }
    let (mut j, mut b) = (vec![0; n(0)], vec![0; n(4)]);
    r.read_exact(&mut j)?;
    r.read_exact(&mut b)?;
    Ok((serde_json::from_slice(&j)?, b))
}

fn write(w: &mut impl Write, v: &Value, b: &[u8]) -> std::io::Result<()> {
    let j = v.to_string();
    let mut m = Vec::with_capacity(8 + j.len() + b.len());
    m.extend_from_slice(&(j.len() as u32).to_le_bytes());
    m.extend_from_slice(&(b.len() as u32).to_le_bytes());
    m.extend_from_slice(j.as_bytes());
    m.extend_from_slice(b);
    w.write_all(&m)
}

impl Native {
    pub fn start(&mut self, ctx: Option<&egui::Context>) {
        let (false, Some(ctx)) = (self.begun, ctx) else { return };
        self.begun = true;
        let Some(at) = std::env::var_os("OSADA_ROOM") else { return };
        // (what the app starts itself, a browser for a link, is not in the room)
        std::env::remove_var("OSADA_ROOM");
        let s = match UnixStream::connect(&at) {
            Ok(s) => s,
            Err(e) => {
                log::error!("osada: {}: {e}", at.to_string_lossy());
                return;
            }
        };
        let (Ok(from), mut to) = (s.try_clone(), s) else { return };
        let (tx, rx) = channel();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let mut r = BufReader::new(from);
            while let Ok(m) = read(&mut r) {
                if tx.send(m).is_err() {
                    return;
                }
                ctx.request_repaint();
            }
            // osada's program is gone, and with it where the document is saved
            let _ = tx.send((json!({ "t": "lost" }), Vec::new()));
            ctx.request_repaint();
        });
        // written aside: a full socket must not hold the window up
        let (out, outs) = channel::<Msg>();
        std::thread::spawn(move || {
            for (v, b) in outs {
                if write(&mut to, &v, &b).is_err() {
                    return;
                }
            }
        });
        let _ = out.send((json!({ "t": "ready", "app": env!("CARGO_PKG_VERSION") }), Vec::new()));
        crate::PORT.with(|p| {
            p.borrow_mut().out = Some(Box::new(move |v, b| {
                let _ = out.send((v.clone(), b.to_vec()));
            }));
        });
        self.got = Some(rx);
    }
    pub fn take(&self) -> Vec<Msg> {
        self.got.iter().flat_map(|r| r.try_iter()).collect()
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_message_there_and_back() {
        let mut b = Vec::new();
        super::write(&mut b, &serde_json::json!({ "t": "save" }), b"xyz").unwrap();
        super::write(&mut b, &serde_json::json!({ "t": "ž" }), b"").unwrap();
        let mut r = b.as_slice();
        assert_eq!(super::read(&mut r).unwrap(), (serde_json::json!({ "t": "save" }), b"xyz".to_vec()));
        assert_eq!(super::read(&mut r).unwrap(), (serde_json::json!({ "t": "ž" }), vec![]));
        assert!(super::read(&mut r).is_err());
    }
}
