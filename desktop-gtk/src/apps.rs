//! The computer's programs for a file's type (GIO's desktop entries and MIME database), and the
//! browser osada's office opens in.
use gtk::gio;
use gtk::prelude::*;
use std::path::{Path, PathBuf};

/// the types osada's office opens (with everyone in the file at once)
pub const OFFICE: &[&str] = &[
    "odt", "ott", "ods", "ots", "odp", "otp", "odg", "docx", "dotx", "docm", "doc", "xlsx", "xlsm", "xls", "pptx", "pptm", "ppt", "csv", "rtf",
];

pub fn ext_of(name: &str) -> String {
    match name.rfind('.') {
        Some(i) if i > 0 => name[i + 1..].to_lowercase(),
        _ => String::new(),
    }
}

pub fn is_office(name: &str) -> bool {
    OFFICE.contains(&ext_of(name).as_str())
}

pub fn ctype(name: &str) -> String {
    gio::content_type_guess(Some(name), None).0.to_string()
}

#[derive(Clone, Debug)]
pub struct App {
    pub id: String,
    pub name: String,
}

fn app_of(a: &gio::AppInfo) -> Option<App> {
    Some(App { id: a.id()?.to_string(), name: a.display_name().to_string() })
}

/// the programs for the file's type, and the system's choice among them
pub fn for_name(name: &str) -> (Vec<App>, Option<App>) {
    let ct = ctype(name);
    let mut v: Vec<App> = gio::AppInfo::all_for_type(&ct).iter().filter_map(app_of).collect();
    v.dedup_by(|a, b| a.id == b.id);
    let def = gio::AppInfo::default_for_type(&ct, false).as_ref().and_then(app_of);
    (v, def)
}

pub fn by_id(id: &str) -> Option<gio::AppInfo> {
    gio::AppInfo::all().into_iter().find(|a| a.id().map(|i| i == id).unwrap_or(false))
}

pub fn launch(id: &str, path: &Path) -> Result<(), String> {
    let a = by_id(id).ok_or_else(|| format!("{id} is no longer on this computer"))?;
    a.launch(&[gio::File::for_path(path)], None::<&gio::AppLaunchContext>).map_err(|e| e.to_string())
}

pub fn launch_default(path: &Path) -> Result<(), String> {
    gio::AppInfo::launch_default_for_uri(&gio::File::for_path(path).uri(), None::<&gio::AppLaunchContext>).map_err(|e| e.to_string())
}

pub fn which(cmd: &str) -> Option<PathBuf> {
    if cmd.contains('/') {
        return Path::new(cmd).exists().then(|| PathBuf::from(cmd));
    }
    let path = std::env::var_os("PATH").unwrap_or_else(|| "/usr/local/bin:/usr/bin:/bin".into());
    std::env::split_paths(&path).map(|d| d.join(cmd)).find(|p| {
        use std::os::unix::fs::PermissionsExt;
        p.metadata().map(|m| m.is_file() && m.permissions().mode() & 0o111 != 0).unwrap_or(false)
    })
}

/// WebKit's browsers cannot run osada's office (no WebGL in its workers): said in the settings
pub const WEBKIT: &[&str] = &["epiphany", "org.gnome.Epiphany", "midori", "surf", "luakit", "badwolf"];

/// which browser osada's pages open in: (what, a command, or None for the system's default)
pub fn browser(setting: &str) -> (String, Option<PathBuf>) {
    if !setting.is_empty() {
        return match which(setting) {
            Some(p) => (setting.to_string(), Some(p)),
            None => (format!("{setting} (not found: the system's default browser)"), None),
        };
    }
    let name = gio::AppInfo::default_for_uri_scheme("https").map(|a| a.display_name().to_string());
    match name {
        Some(n) => (format!("the system's default browser ({n})"), None),
        None => ("the system's default browser".into(), None),
    }
}

/// the system's default browser is one of WebKit's (osada's office does not run in it)
pub fn default_is_webkit() -> bool {
    gio::AppInfo::default_for_uri_scheme("https")
        .map(|a| {
            let id = a.id().map(|s| s.to_lowercase()).unwrap_or_default();
            WEBKIT.iter().any(|w| id.contains(&w.to_lowercase()))
        })
        .unwrap_or(false)
}

/// a page of osada in the browser
pub fn open_url(setting: &str, url: &str) -> Result<String, String> {
    let (what, cmd) = browser(setting);
    match cmd {
        Some(p) => {
            let mut c = std::process::Command::new(&p);
            c.arg(url).stdin(std::process::Stdio::null());
            let child = c.spawn().map_err(|e| format!("{what}: {e}"))?;
            reap(child);
            Ok(what)
        }
        None => gio::AppInfo::launch_default_for_uri(url, None::<&gio::AppLaunchContext>).map(|_| what).map_err(|e| e.to_string()),
    }
}

/// a program of this computer by command (maildot, osada-sync), for "open" buttons
pub fn spawn(cmd: &str, args: &[&str]) -> Result<(), String> {
    let p = which(cmd).ok_or_else(|| format!("{cmd} is not installed"))?;
    let child = std::process::Command::new(p).args(args).stdin(std::process::Stdio::null()).spawn().map_err(|e| e.to_string())?;
    reap(child);
    Ok(())
}

/// a started program's exit collected in a thread of its own (no zombie; nothing waits for it)
pub fn reap(mut child: std::process::Child) {
    std::thread::spawn(move || {
        let _ = child.wait();
    });
}
