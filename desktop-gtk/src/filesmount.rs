//! osada in GNOME Files (and anything using GIO): a WebDAV mount of davs://<user>@<host>/dav/ and
//! a bookmark in the side bar. GIO's mount ends with the session; the app mounts it again when it
//! starts (with --background from the session's autostart, when that is on). Blocking.
use crate::config::home;
use std::io::Write;
use std::process::{Command, Stdio};

pub fn uri(server: &str, user: &str) -> String {
    let (scheme, rest) = match server.split_once("://") {
        Some(("https", r)) => ("davs", r),
        Some((_, r)) => ("dav", r),
        None => ("davs", server),
    };
    let host = rest.split('/').next().unwrap_or(rest);
    format!("{scheme}://{}@{host}/dav/", crate::remote::enc(user))
}

fn bookmarks() -> std::path::PathBuf {
    std::env::var_os("XDG_CONFIG_HOME").map(std::path::PathBuf::from).unwrap_or_else(|| home().join(".config")).join("gtk-3.0/bookmarks")
}

pub fn bookmark(u: &str, on: bool) {
    let f = bookmarks();
    let mut lines: Vec<String> = std::fs::read_to_string(&f).unwrap_or_default().lines().filter(|l| !l.is_empty()).map(String::from).collect();
    lines.retain(|l| l.split(' ').next() != Some(u));
    if on {
        lines.push(format!("{u} osada"));
    }
    if let Some(d) = f.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    let _ = std::fs::write(&f, lines.join("\n") + "\n");
}

/// gio mount with the password on its standard input
pub fn mount(u: &str, pw: &str) -> Result<(), String> {
    let mut c = Command::new("gio")
        .args(["mount", u])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|_| "gio is not on this computer (glib2)".to_string())?;
    if let Some(mut i) = c.stdin.take() {
        let _ = i.write_all(format!("{pw}\n").as_bytes());
    }
    let o = c.wait_with_output().map_err(|e| e.to_string())?;
    let t = format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr));
    if o.status.success() || t.to_lowercase().contains("already mounted") {
        Ok(())
    } else {
        Err(t.trim().lines().last().unwrap_or("gio mount failed").to_string())
    }
}

pub fn unmount(u: &str) {
    let _ = Command::new("gio").args(["mount", "-u", u]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status();
}

/// starting with the session: ~/.config/autostart/<id>.desktop, in the background
pub fn autostart(on: bool) -> Result<(), String> {
    let f = std::env::var_os("XDG_CONFIG_HOME").map(std::path::PathBuf::from).unwrap_or_else(|| home().join(".config")).join("autostart").join(format!("{}.desktop", crate::state::APP_ID));
    if !on {
        let _ = std::fs::remove_file(&f);
        return Ok(());
    }
    if let Some(d) = f.parent() {
        std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
    }
    let exe = std::env::current_exe().map(|p| p.display().to_string()).unwrap_or_else(|_| "osada-desktop".into());
    std::fs::write(&f, format!("[Desktop Entry]\nType=Application\nName=osada\nExec={exe} --background\nIcon={}\nX-GNOME-Autostart-enabled=true\nNoDisplay=true\n", crate::state::APP_ID))
        .map_err(|e| e.to_string())
}
