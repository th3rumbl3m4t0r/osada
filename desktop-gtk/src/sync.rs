//! Synced folders through osada-sync (a program of its own: the folders stay in sync when this app
//! is closed). Its commands, run as this user (blocking: from gio::spawn_blocking): status --json,
//! setup (the password on its standard input), add, remove, once; the systemd user service on
//! Linux; on FreeBSD rc.d (root's), whose two lines the settings show.
use crate::apps::which;
use std::io::Write;
use std::process::{Command, Stdio};

#[derive(Clone, Debug, Default)]
pub struct Pair {
    pub local: String,
    pub remote: String,
    pub last: String,
    pub error: String,
}

#[derive(Clone, Debug, Default)]
pub struct Status {
    pub installed: bool,
    pub version: String,
    pub configured: bool,
    pub server: String,
    pub user: String,
    pub interval: i64,
    pub pairs: Vec<Pair>,
    pub error: String,
    /// "systemd" | "rc" | "none"
    pub service: String,
    pub service_on: bool,
    pub running: bool,
}

fn run(args: &[&str], input: Option<&str>) -> Result<String, String> {
    let exe = which("osada-sync").ok_or("osada-sync is not installed")?;
    let mut c = Command::new(exe).args(args).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().map_err(|e| e.to_string())?;
    if let Some(mut i) = c.stdin.take() {
        let _ = i.write_all(input.unwrap_or("").as_bytes());
    }
    let o = c.wait_with_output().map_err(|e| e.to_string())?;
    let out = String::from_utf8_lossy(&o.stdout).to_string();
    if o.status.success() {
        return Ok(out);
    }
    let err = String::from_utf8_lossy(&o.stderr).to_string();
    let last = if err.trim().is_empty() { &out } else { &err }.trim().lines().last().unwrap_or("").trim_start_matches("osada-sync: ").to_string();
    Err(if last.is_empty() { format!("osada-sync {}: failed", args[0]) } else { last })
}

fn sh(cmd: &str, args: &[&str]) -> (bool, String, String) {
    match which(cmd).map(|p| Command::new(p).args(args).stdin(Stdio::null()).output()) {
        Some(Ok(o)) => (o.status.success(), String::from_utf8_lossy(&o.stdout).trim().to_string(), String::from_utf8_lossy(&o.stderr).trim().to_string()),
        _ => (false, String::new(), format!("{cmd}: not found")),
    }
}

fn uid() -> String {
    // SAFETY: getuid has no preconditions
    unsafe { libc::getuid() }.to_string()
}

pub fn status() -> Status {
    let mut s = Status { installed: which("osada-sync").is_some(), service: "none".into(), ..Default::default() };
    if !s.installed {
        return s;
    }
    match run(&["status", "--json"], None).and_then(|t| serde_json::from_str::<serde_json::Value>(&t).map_err(|e| e.to_string())) {
        Ok(v) => {
            let st = |k: &str| v.get(k).and_then(|x| x.as_str()).unwrap_or("").to_string();
            s.version = st("version");
            s.configured = v.get("configured").and_then(|x| x.as_bool()).unwrap_or(false);
            s.server = st("server");
            s.user = st("user");
            s.interval = v.get("interval").and_then(|x| x.as_i64()).unwrap_or(0);
            for p in v.get("pairs").and_then(|x| x.as_array()).cloned().unwrap_or_default() {
                let g = |k: &str| p.get(k).and_then(|x| x.as_str()).unwrap_or("").to_string();
                let last = match (g("last_pass"), g("last")) {
                    (a, b) if !a.is_empty() => format!("{a}: {b}"),
                    _ => "not synced yet".into(),
                };
                s.pairs.push(Pair { local: g("local"), remote: g("remote"), last, error: g("error") });
            }
        }
        Err(e) => s.error = e,
    }
    if cfg!(target_os = "linux") && which("systemctl").is_some() {
        let (_, active, e1) = sh("systemctl", &["--user", "is-active", "osada-sync"]);
        let (_, enabled, e2) = sh("systemctl", &["--user", "is-enabled", "osada-sync"]);
        let e = format!("{e1}{e2}");
        if e.contains("Failed to connect") || e.contains("DBUS_SESSION_BUS_ADDRESS") || e.contains("not been booted") || e.contains("No medium") {
            s.service = "none".into();
        } else {
            s.service = "systemd".into();
            s.service_on = enabled == "enabled";
            s.running = active == "active";
        }
    } else if cfg!(target_os = "freebsd") {
        s.service = "rc".into();
    }
    if s.service != "systemd" {
        s.running = sh("pgrep", &["-u", &uid(), "-x", "osada-sync"]).1.lines().any(|l| !l.trim().is_empty());
    }
    s
}

fn reload() {
    let st = status();
    if st.service == "systemd" && st.running {
        sh("systemctl", &["--user", "reload", "osada-sync"]);
    } else if st.running {
        sh("pkill", &["-HUP", "-u", &uid(), "-x", "osada-sync"]);
    }
}

pub fn setup(server: &str, user: &str, pw: &str) -> Result<String, String> {
    run(&["setup", server, user], Some(&format!("{pw}\n")))
}

pub fn add(local: &str, remote: &str) -> Result<String, String> {
    let r = run(&["add", local, remote], None)?;
    reload();
    Ok(r)
}

pub fn remove(local: &str) -> Result<String, String> {
    let r = run(&["remove", local], None)?;
    reload();
    Ok(r)
}

pub fn once() -> Result<String, String> {
    run(&["once"], None)
}

pub fn set_service(on: bool) -> Result<(), String> {
    let (ok, out, err) = sh("systemctl", &["--user", if on { "enable" } else { "disable" }, "--now", "osada-sync"]);
    if !ok {
        return Err(if err.is_empty() { out } else { err }.lines().last().unwrap_or("systemctl failed").to_string());
    }
    if on {
        // without it the service ends with the last session: harmless to ask, it may be refused
        let user = std::env::var("USER").unwrap_or_default();
        if !user.is_empty() {
            sh("loginctl", &["enable-linger", &user]);
        }
    }
    Ok(())
}

pub fn last_line(s: &str) -> String {
    s.trim().lines().last().unwrap_or("done").to_string()
}
