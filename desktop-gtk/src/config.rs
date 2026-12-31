//! Settings (~/.config/osada-desktop/settings.json, 0600) and the password: in the system's keyring
//! through secret-tool (libsecret) when there is one, else in a 0600 file beside the settings.
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};

/// How a file opens: "office" (osada's office, with everyone in it: its app here, else the browser),
/// "browser" (osada's office there in any case), "program"
/// (`app`, a desktop entry's id), "system" (the system's program for its type), "ask".
#[derive(Serialize, Deserialize, Clone, Default, Debug, PartialEq)]
#[serde(default)]
pub struct Choice {
    pub how: String,
    pub app: String,
    #[serde(alias = "appName")]
    pub app_name: String,
}

#[derive(Serialize, Deserialize, Clone, Default, Debug)]
#[serde(default)]
pub struct Config {
    /// the osada (its origin, no trailing /) and who this computer is paired as there
    pub server: String,
    pub user: String,
    /// the password is in a file, not the keyring (no Secret Service here)
    pub pw_in_file: bool,
    /// by extension ("odt"), and by file ("<server>\n<loc>\n<path>")
    pub types: BTreeMap<String, Choice>,
    pub files: BTreeMap<String, Choice>,
    /// the browser for osada's office: "" (the system's default browser) or a command
    pub browser: String,
    /// osada's office: "" (its apps on this computer, where they are) or "browser"
    pub office_in: String,
    /// the version of the office's apps osada had the last time (for when there is no connection)
    pub craft_pin: String,
    /// osada in GNOME Files (a GIO WebDAV mount and a bookmark)
    pub files_mount: bool,
    pub autostart: bool,
    /// osada's look here (Round 59): "" as the account has it in osada, "x11", "modern"
    pub look: String,
    /// "" as in osada, "night", "day", "auto" (the system's)
    pub mode: String,
    /// the accent colour, "#rrggbb" ("" osada's green)
    pub accent: String,
}

pub fn config_dir() -> PathBuf {
    std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from).unwrap_or_else(|| home().join(".config")).join("osada-desktop")
}

pub fn data_dir() -> PathBuf {
    std::env::var_os("XDG_DATA_HOME").map(PathBuf::from).unwrap_or_else(|| home().join(".local/share")).join("osada-desktop")
}

pub fn home() -> PathBuf {
    std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("/"))
}

fn file() -> PathBuf {
    config_dir().join("settings.json")
}

pub fn write_private(p: &std::path::Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::os::unix::fs::OpenOptionsExt;
    if let Some(d) = p.parent() {
        std::fs::create_dir_all(d)?;
    }
    let tmp = p.with_extension(format!("tmp{}", std::process::id()));
    let mut f = std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(&tmp)?;
    f.write_all(bytes)?;
    f.sync_all()?;
    std::fs::rename(&tmp, p)
}

impl Config {
    pub fn load() -> Config {
        match std::fs::read(file()) {
            Ok(b) => serde_json::from_slice(&b).unwrap_or_default(),
            Err(_) => Config::from_electron().unwrap_or_default(),
        }
    }
    /// osada desktop 0.2 (Electron) kept its settings in config.json here: the server, the name,
    /// how files open, Files and the session's start carry over (its password was sealed by
    /// Electron: signing in again makes a new one)
    fn from_electron() -> Option<Config> {
        let v: serde_json::Value = serde_json::from_slice(&std::fs::read(config_dir().join("config.json")).ok()?).ok()?;
        let s = |k: &str| v.get(k).and_then(|x| x.as_str()).unwrap_or("").to_string();
        let map = |k: &str| -> BTreeMap<String, Choice> {
            v.get("open").and_then(|o| o.get(k)).and_then(|m| serde_json::from_value(m.clone()).ok()).unwrap_or_default()
        };
        let c = Config {
            server: s("server").trim_end_matches('/').to_string(),
            user: s("user"),
            types: map("types"),
            files: map("files"),
            files_mount: v.get("files").and_then(|x| x.as_bool()).unwrap_or(false),
            autostart: v.get("autostart").and_then(|x| x.as_bool()).unwrap_or(false),
            ..Default::default()
        };
        c.save();
        eprintln!("osada desktop: the settings of osada desktop 0.2 carried over (sign in again)");
        Some(c)
    }
    pub fn save(&self) {
        if let Err(e) = write_private(&file(), &serde_json::to_vec_pretty(self).unwrap_or_default()) {
            eprintln!("osada desktop: {}: {e}", file().display());
        }
    }
    pub fn file_key(&self, loc: &str, path: &str) -> String {
        format!("{}\n{loc}\n{path}", self.server)
    }
}

const SERVICE: &str = "osada-desktop";

fn pw_file() -> PathBuf {
    config_dir().join("password")
}

/// The password kept: in the keyring (false) or the file (true).
pub fn store_password(server: &str, user: &str, pw: &str) -> bool {
    let ok = Command::new("secret-tool")
        .args(["store", "--label=osada desktop", "service", SERVICE, "server", server, "user", user])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .and_then(|mut c| {
            c.stdin.take().map(|mut i| i.write_all(pw.as_bytes()));
            c.wait()
        })
        .map(|s| s.success())
        .unwrap_or(false);
    if ok && lookup_keyring(server, user).as_deref() == Some(pw) {
        let _ = std::fs::remove_file(pw_file());
        return false;
    }
    let _ = write_private(&pw_file(), pw.as_bytes());
    true
}

fn lookup_keyring(server: &str, user: &str) -> Option<String> {
    let o = Command::new("secret-tool")
        .args(["lookup", "service", SERVICE, "server", server, "user", user])
        .stderr(Stdio::null())
        .output()
        .ok()?;
    let s = String::from_utf8(o.stdout).ok()?;
    (o.status.success() && !s.is_empty()).then_some(s)
}

pub fn password(c: &Config) -> String {
    if c.server.is_empty() || c.user.is_empty() {
        return String::new();
    }
    if c.pw_in_file {
        return std::fs::read_to_string(pw_file()).map(|s| s.trim_end_matches('\n').to_string()).unwrap_or_default();
    }
    lookup_keyring(&c.server, &c.user).unwrap_or_default()
}

pub fn forget_password(c: &Config) {
    let _ = Command::new("secret-tool")
        .args(["clear", "service", SERVICE, "server", &c.server, "user", &c.user])
        .stderr(Stdio::null())
        .status();
    let _ = std::fs::remove_file(pw_file());
}
