//! Opening one of osada's files: in osada's office (its app on this computer, craft.rs, or the
//! browser: with everyone in it at once), or
//! in a program of this computer (locked, a copy here, saves going up: opened.rs), read only, or as
//! a copy of its own when someone else has it.
use crate::config::Choice;
use crate::remote::{self, Who};
use crate::{apps, dialogs, opened, state};
use gtk::gio;
use gtk::prelude::*;

#[derive(Clone, Debug, Default)]
pub struct Req {
    pub loc: String,
    pub path: String,
    pub name: String,
    pub ro: bool,
}

fn folder_of(path: &str) -> String {
    path.trim_matches('/').rsplit_once('/').map(|(d, _)| d.to_string()).unwrap_or_default()
}

/// the page of osada for a file: the office (office types), else its view
pub fn page_url(r: &Req, ro: bool) -> String {
    let c = state::cfg();
    let p = remote::enc_path(&r.path);
    if apps::is_office(&r.name) && !ro {
        format!("{}/edit/{}/{p}", c.server, remote::enc(&r.loc))
    } else {
        format!("{}/view/{}/{p}?page=1", c.server, remote::enc(&r.loc))
    }
}

pub fn folder_url(loc: &str, path: &str) -> String {
    format!("{}/files/{}/{}", state::cfg().server, remote::enc(loc), remote::enc_path(path))
}

/// what is set for it: the file's own choice, else its type's
pub fn choice_for(r: &Req) -> Option<Choice> {
    let c = state::cfg();
    c.files.get(&c.file_key(&r.loc, &r.path)).or_else(|| c.types.get(&apps::ext_of(&r.name))).cloned()
}

/// a click on a file: what is set for it; else an office file in osada's office, anything else as
/// the system does
pub async fn open(r: Req, force: Option<Choice>) {
    if state::remote().is_none() {
        dialogs::tell("Sign in to osada first", "In the settings: this computer pairs itself with osada (a desktop password of its own).");
        crate::settings::show();
        return;
    }
    let mut how = force.or_else(|| choice_for(&r)).unwrap_or_else(|| Choice {
        how: if apps::is_office(&r.name) { "office" } else { "system" }.into(),
        ..Default::default()
    });
    if how.how == "ask" {
        match ask_how(&r).await {
            Some(c) => how = c,
            None => return,
        }
    }
    if let Err(e) = open_as(r.clone(), how).await {
        state::notify(&format!("{}: {e}", r.name));
    }
}

/// "ask each time": osada's office (office types), the programs for its type, the system's
pub async fn ask_how(r: &Req) -> Option<Choice> {
    let (list, def) = apps::for_name(&r.name);
    let mut choices: Vec<(String, Choice)> = Vec::new();
    if apps::is_office(&r.name) {
        choices.push(("osada's office".into(), Choice { how: "office".into(), ..Default::default() }));
    }
    for a in list.iter().take(5) {
        choices.push((a.name.clone(), Choice { how: "program".into(), app: a.id.clone(), app_name: a.name.clone() }));
    }
    if def.is_none() && list.is_empty() {
        choices.push(("The system's program".into(), Choice { how: "system".into(), ..Default::default() }));
    }
    let mut labels: Vec<&str> = choices.iter().map(|(l, _)| l.as_str()).collect();
    labels.push("Cancel");
    let i = dialogs::ask(&format!("Open {} with", r.name), "", &labels).await?;
    choices.get(i).map(|(_, c)| c.clone())
}

pub async fn open_as(r: Req, how: Choice) -> Result<(), String> {
    match how.how.as_str() {
        "office" | "osada" => office(&r, state::cfg().office_in == "browser").await,
        "browser" => office(&r, true).await,
        _ => in_program(r, how, 0).await,
    }
}

/// osada's office: the app on this computer that goes with osada's version, else the browser
async fn office(r: &Req, browser: bool) -> Result<(), String> {
    if !browser {
        match crate::craft::native(&r.name).await {
            Ok(Some(exe)) => return crate::craft::open(r, exe).await,
            Ok(None) => {}
            Err(e) => state::notify(&e),
        }
    }
    let what = apps::open_url(&state::cfg().browser, &page_url(r, r.ro))?;
    eprintln!("osada desktop: {} in {what}", r.name);
    Ok(())
}

async fn who(loc: &str, path: &str) -> Result<Who, String> {
    let r = state::remote().ok_or("not signed in")?;
    let (l, p) = (loc.to_string(), path.to_string());
    gio::spawn_blocking(move || r.who(&l, &p)).await.map_err(|_| "failed".to_string())?.map_err(|e| e.to_string())
}

/// osada's times are in seconds
fn clock(secs: i64) -> String {
    let t = secs as libc::time_t;
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    // SAFETY: localtime_r fills tm from t
    unsafe { libc::localtime_r(&t, &mut tm) };
    format!("{:02}:{:02}", tm.tm_hour, tm.tm_min)
}

async fn in_program(mut r: Req, how: Choice, mut round: u32) -> Result<(), String> {
    let c = state::cfg();
    if let Some(it) = opened::find(&c.server, &r.loc, &r.path) {
        opened::again(&it.id);
        crate::openwin::show();
        return Ok(());
    }
    let app_name = match how.how.as_str() {
        "program" => apps::by_id(&how.app).map(|a| a.display_name().to_string()).unwrap_or_else(|| if how.app_name.is_empty() { how.app.clone() } else { how.app_name.clone() }),
        _ => apps::for_name(&r.name).1.map(|a| a.name).unwrap_or_else(|| "the system's program".into()),
    };
    loop {
        let w = who(&r.loc, &r.path).await?;
        if w.dir {
            return Err("a folder".into());
        }
        let mut mode = if w.write && !r.ro { "edit" } else { "read" };
        let mut others: Vec<String> = Vec::new();
        if let Some(l) = &w.lock {
            others.push(if l.mine { format!("you, in {}", l.app) } else { format!("{}, in {} (since {})", l.user, l.app, clock(l.since)) });
        }
        for o in &w.open {
            if !o.me && !o.view {
                others.push(format!("{}, in osada (since {})", o.user, clock(o.since)));
            }
        }
        if mode == "edit" && (!others.is_empty() || round > 0) {
            let join = apps::is_office(&r.name) && w.lock.is_none();
            let mut buttons = vec!["Open read only", "Open a copy"];
            if join {
                buttons.push("Join them in osada");
            }
            buttons.push("Cancel");
            let body = format!(
                "{}\n\nOpen it read only, or a copy of it to change{}?",
                if others.is_empty() { "Someone else took it just now.".to_string() } else { others.join("\n") },
                if join { ", or join them in osada's office (everyone in it at once)" } else { "" }
            );
            let b = dialogs::ask(&format!("{} is open", w.name), &body, &buttons).await.map(|i| buttons[i]).unwrap_or("Cancel");
            match b {
                "Cancel" => return Ok(()),
                "Join them in osada" => return office(&Req { ro: false, ..r }, c.office_in == "browser").await,
                "Open a copy" => {
                    let (loc, path, name) = copy_of(&r, &w).await?;
                    r = Req { loc, path, name, ro: false };
                    round = 0;
                    continue;
                }
                _ => mode = "read",
            }
        }
        let rem = state::remote().ok_or("not signed in")?;
        let mut token = String::new();
        if mode == "edit" {
            let (rr, h, a) = (rem.clone(), w.href.clone(), app_name.clone());
            match gio::spawn_blocking(move || rr.lock(&h, &a, opened::LOCK_SECS)).await.map_err(|_| "failed".to_string())?.map_err(|e| e.to_string())? {
                Some(t) => token = t,
                None => {
                    if round < 2 {
                        round += 1;
                        continue;
                    }
                    return Ok(());
                }
            }
        }
        let (rr, h) = (rem.clone(), w.href.clone());
        let got = gio::spawn_blocking(move || rr.get(&h)).await.map_err(|_| "failed".to_string())?;
        let (bytes, etag) = match got {
            Ok(x) => x,
            Err(e) => {
                if !token.is_empty() {
                    let (rr, h, t) = (rem.clone(), w.href.clone(), token.clone());
                    let _ = gio::spawn_blocking(move || rr.unlock(&h, &t)).await;
                }
                return Err(e.to_string());
            }
        };
        let res = opened::begin(opened::Begin {
            loc: r.loc.clone(),
            path: r.path.clone(),
            name: w.name.clone(),
            href: w.href.clone(),
            mode: mode.into(),
            how: how.how.clone(),
            app_id: if how.how == "program" { how.app.clone() } else { String::new() },
            app_name: app_name.clone(),
            token: token.clone(),
            etag,
            bytes,
        });
        if let Err(e) = res {
            if !token.is_empty() {
                let (rr, h, t) = (rem.clone(), w.href.clone(), token.clone());
                let _ = gio::spawn_blocking(move || rr.unlock(&h, &t)).await;
            }
            return Err(e);
        }
        if !w.write {
            state::notify(&format!("{}: read only (shared with you to look at)", w.name));
        }
        return Ok(());
    }
}

/// a copy of it next to it (in the home when that folder is not to be written)
async fn copy_of(r: &Req, w: &Who) -> Result<(String, String, String), String> {
    let rem = state::remote().ok_or("not signed in")?;
    let (stem, ext) = match w.name.rfind('.') {
        Some(i) if i > 0 => (w.name[..i].to_string(), w.name[i..].to_string()),
        _ => (w.name.clone(), String::new()),
    };
    let loc = if w.write { r.loc.clone() } else { "home".to_string() };
    let folder = if w.write { folder_of(&r.path) } else { String::new() };
    for k in 1..30 {
        let name = format!("{stem} (copy{}){ext}", if k > 1 { format!(" {k}") } else { String::new() });
        let p = if folder.is_empty() { name.clone() } else { format!("{folder}/{name}") };
        let (rr, from, to) = (rem.clone(), w.href.clone(), remote::href(&loc, &p));
        let st = gio::spawn_blocking(move || rr.copy(&from, &to)).await.map_err(|_| "failed".to_string())?.map_err(|e| e.to_string())?;
        if st == 412 {
            continue;
        }
        if st != 201 && st != 204 {
            return Err(format!("a copy of {}: osada answered {st}", w.name));
        }
        return Ok((loc, p, name));
    }
    Err("no free name for a copy".into())
}
