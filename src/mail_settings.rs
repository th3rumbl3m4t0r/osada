//! admin → mail → settings (Round 50): the settings of a mail instance's Stalwart that every mail
//! server has, and so the ones Stalwart 1.x keeps too (the owner: "only the settings that will exist
//! in both"): the spam filter (on or off, its scores, contacts and replies trusted, greylisting), the
//! checks of incoming senders (SPF, DKIM, DMARC, ARC), the limits of a message (size, recipients),
//! the trash emptied after so many days, IMAP's plain-text sign-in, and the addresses Stalwart
//! blocks (its own list: port scans, failed sign-ins; those that stay until they are removed).
//!
//! osada's names for them are its own and stay; this file maps them onto Stalwart's (0.16 and 1.x)
//! management objects (`x:SpamSettings`, `x:SenderAuth`, `x:MtaStageData`, `x:MtaStageRcpt`,
//! `x:DataRetention`, `x:Imap`, `x:BlockedIp`); 1.x has them as 0.16 had (Round 61).
//!
//! Some are expressions in Stalwart (`{match: {…}, else: …}`). Only the plain forms are read and
//! written: one value for everything, or for incoming mail (`local_port == 25`) with the rest off.
//! Anything else an administrator wrote in Stalwart is `custom`: shown, and never overwritten.

use serde_json::{Value, json};

use crate::mail::Stalwart;

/// What a check of incoming senders does.
const CHECKS: [(&str, &str); 4] = [("spf", "spfFromVerify"), ("dkim", "dkimVerify"), ("dmarc", "dmarcVerify"), ("arc", "arcVerify")];
const MIB: u64 = 1 << 20;
const DAY_MS: u64 = 86_400_000;
const MIN_MS: u64 = 60_000;

/// A check's expression as osada says it: strict, relaxed, off, or custom.
fn check_of(x: &Value) -> &'static str {
    let word = |v: &Value| match v.as_str().map(str::trim) {
        Some("strict") => Some("strict"),
        Some("relaxed") => Some("relaxed"),
        Some("disable") => Some("off"),
        _ => None,
    };
    let m = x["match"].as_object();
    match m.map(|m| m.len()) {
        None | Some(0) => word(&x["else"]).unwrap_or("custom"),
        Some(1) => {
            let only = m.and_then(|m| m.values().next()).cloned().unwrap_or_default();
            let incoming = only["if"].as_str().map(|s| s.split_whitespace().collect::<String>()) == Some("local_port==25".into());
            if incoming && word(&x["else"]) == Some("off") { word(&only["then"]).unwrap_or("custom") } else { "custom" }
        }
        _ => "custom",
    }
}

fn check_expr(v: &str) -> Result<Value, String> {
    let w = match v {
        "strict" => "strict",
        "relaxed" => "relaxed",
        "off" => "disable",
        _ => return Err(format!("a check is strict, relaxed or off, not {v:?}")),
    };
    // for mail that comes in (port 25); what people send through submission is theirs
    Ok(json!({ "match": { "0": { "if": "local_port == 25", "then": w } }, "else": "disable" }))
}

/// A number written as an expression with one value for all; None: custom.
fn number_of(x: &Value) -> Option<u64> {
    if x["match"].as_object().is_some_and(|m| !m.is_empty()) {
        return None;
    }
    match &x["else"] {
        Value::String(s) => s.trim().parse().ok(),
        Value::Number(n) => n.as_u64(),
        _ => None,
    }
}

fn number_expr(n: u64) -> Value {
    json!({ "match": {}, "else": n.to_string() })
}

fn score(v: &Value, what: &str) -> Result<f64, String> {
    match v.as_f64() {
        Some(f) if f.is_finite() && (0.0..=1000.0).contains(&f) => Ok(f),
        _ => Err(format!("{what}: a score from 0 to 1000")),
    }
}

fn whole(v: &Value, what: &str, lo: u64, hi: u64) -> Result<u64, String> {
    match v.as_f64() {
        Some(f) if f.fract() == 0.0 && f >= lo as f64 && f <= hi as f64 => Ok(f as u64),
        _ => Err(format!("{what}: a whole number from {lo} to {hi}")),
    }
}

fn flag(v: &Value, what: &str) -> Result<bool, String> {
    v.as_bool().ok_or_else(|| format!("{what}: on or off (true / false)"))
}

impl Stalwart {
    /// Every setting, as osada names them.
    pub async fn settings(&self) -> Result<Value, String> {
        let one = |o: &str, props: &[&str]| (format!("x:{o}/get"), json!({ "ids": ["singleton"], "properties": props }));
        let calls = [
            one("SpamSettings", &["enable", "scoreSpam", "scoreReject", "scoreDiscard", "trustContacts", "trustReplies", "greylistFor"]),
            one("SenderAuth", &CHECKS.map(|c| c.1)),
            one("MtaStageData", &["maxMessageSize"]),
            one("MtaStageRcpt", &["maxRecipients"]),
            one("DataRetention", &["expungeTrashAfter"]),
            one("Imap", &["allowPlainTextAuth"]),
            ("x:BlockedIp/get".to_string(), json!({ "ids": null })),
        ];
        let r = self.call(calls.iter().map(|(m, a)| (m.as_str(), a.clone())).collect()).await?;
        let first = |i: usize| r[i]["list"][0].clone();
        let (spam, auth, data, rcpt, keep, imap) = (first(0), first(1), first(2), first(3), first(4), first(5));
        let mut checks = serde_json::Map::new();
        for (ours, theirs) in CHECKS {
            checks.insert(ours.into(), json!(check_of(&auth[theirs])));
        }
        let mut blocked: Vec<Value> = r[6]["list"]
            .as_array()
            .cloned()
            .unwrap_or_default()
            .into_iter()
            .map(|b| json!({ "id": b["id"], "address": b["address"], "reason": b["reason"], "since": b["createdAt"], "until": b["expiresAt"] }))
            .collect();
        blocked.sort_by(|a, b| b["since"].as_str().cmp(&a["since"].as_str()));
        Ok(json!({
            "server": "Stalwart",
            "spam": {
                "enabled": spam["enable"].as_bool().unwrap_or(true),
                "junk_score": spam["scoreSpam"],
                // 0: never
                "reject_score": spam["scoreReject"],
                "discard_score": spam["scoreDiscard"],
                "trust_contacts": spam["trustContacts"],
                "trust_replies": spam["trustReplies"],
                "greylist_minutes": spam["greylistFor"].as_u64().map(|ms| ms / MIN_MS),
            },
            "checks": checks,
            "limits": {
                "message_mb": number_of(&data["maxMessageSize"]).map(|b| json!(b / MIB)).unwrap_or(json!("custom")),
                "recipients": number_of(&rcpt["maxRecipients"]).map(|n| json!(n)).unwrap_or(json!("custom")),
            },
            "trash_days": keep["expungeTrashAfter"].as_u64().map(|ms| ms / DAY_MS),
            "imap_plain_login": imap["allowPlainTextAuth"].as_bool().unwrap_or(false),
            "blocked": blocked,
        }))
    }

    /// Changes, by osada's names (`spam.enabled`, `checks.dmarc`, `limits.message_mb`,
    /// `trash_days`, …); a custom one is left alone and said so. Then every setting again.
    pub async fn settings_set(&self, changes: &Value) -> Result<Value, String> {
        let ch = changes.as_object().filter(|c| !c.is_empty()).ok_or("nothing to change")?;
        let now = self.settings().await?;
        let (mut spam, mut auth, mut data, mut rcpt, mut keep, mut imap) =
            (serde_json::Map::new(), serde_json::Map::new(), serde_json::Map::new(), serde_json::Map::new(), serde_json::Map::new(), serde_json::Map::new());
        for (k, v) in ch {
            match k.as_str() {
                "spam.enabled" => _ = spam.insert("enable".into(), json!(flag(v, "the spam filter")?)),
                "spam.junk_score" => _ = spam.insert("scoreSpam".into(), json!(score(v, "to junk from")?)),
                "spam.reject_score" => _ = spam.insert("scoreReject".into(), json!(score(v, "refused from")?)),
                "spam.discard_score" => _ = spam.insert("scoreDiscard".into(), json!(score(v, "thrown away from")?)),
                "spam.trust_contacts" => _ = spam.insert("trustContacts".into(), json!(flag(v, "trust contacts")?)),
                "spam.trust_replies" => _ = spam.insert("trustReplies".into(), json!(flag(v, "trust replies")?)),
                "spam.greylist_minutes" => {
                    let ms = if v.is_null() || v.as_f64() == Some(0.0) { Value::Null } else { json!(whole(v, "greylisting", 1, 1440)? * MIN_MS) };
                    spam.insert("greylistFor".into(), ms);
                }
                k if k.starts_with("checks.") => {
                    let ours = &k[7..];
                    let (_, theirs) = CHECKS.iter().find(|c| c.0 == ours).ok_or_else(|| format!("no check {ours:?}"))?;
                    if now["checks"][ours] == "custom" {
                        return Err(format!("{}: written in Stalwart by hand (custom); change it there", ours.to_uppercase()));
                    }
                    auth.insert((*theirs).into(), check_expr(v.as_str().unwrap_or(""))?);
                }
                "limits.message_mb" => {
                    if now["limits"]["message_mb"] == "custom" {
                        return Err("the message size is written in Stalwart by hand (custom); change it there".into());
                    }
                    data.insert("maxMessageSize".into(), number_expr(whole(v, "the largest message (MB)", 1, 2048)? * MIB));
                }
                "limits.recipients" => {
                    if now["limits"]["recipients"] == "custom" {
                        return Err("the recipients' limit is written in Stalwart by hand (custom); change it there".into());
                    }
                    rcpt.insert("maxRecipients".into(), number_expr(whole(v, "recipients of a message", 1, 10_000)?));
                }
                "trash_days" => {
                    let ms = if v.is_null() || v.as_f64() == Some(0.0) { Value::Null } else { json!(whole(v, "the trash is emptied after (days)", 1, 3650)? * DAY_MS) };
                    keep.insert("expungeTrashAfter".into(), ms);
                }
                "imap_plain_login" => _ = imap.insert("allowPlainTextAuth".into(), json!(flag(v, "plain-text sign-in for IMAP")?)),
                other => return Err(format!("no setting {other:?}")),
            }
        }
        let mut calls = Vec::new();
        for (o, m) in [("SpamSettings", spam), ("SenderAuth", auth), ("MtaStageData", data), ("MtaStageRcpt", rcpt), ("DataRetention", keep), ("Imap", imap)] {
            if !m.is_empty() {
                calls.push((format!("x:{o}/set"), json!({ "update": { "singleton": m } })));
            }
        }
        self.call(calls.iter().map(|(m, a)| (m.as_str(), a.clone())).collect()).await?;
        self.settings().await
    }

    /// An address no longer blocked, or one blocked by hand (`address`: an IP address or network).
    pub async fn block(&self, op: &Value) -> Result<Value, String> {
        if let Some(id) = op["unblock"].as_str().filter(|s| !s.is_empty()) {
            self.call(vec![("x:BlockedIp/set", json!({ "destroy": [id] }))]).await?;
        } else {
            let a = op["address"].as_str().unwrap_or("").trim();
            let ok = a.parse::<std::net::IpAddr>().is_ok()
                || a.split_once('/').is_some_and(|(ip, n)| ip.parse::<std::net::IpAddr>().is_ok() && n.parse::<u8>().is_ok_and(|n| n <= 128));
            if !ok {
                return Err(format!("{a:?} is not an IP address or network"));
            }
            self.call(vec![("x:BlockedIp/set", json!({ "create": { "b": { "address": a } } }))]).await?;
        }
        self.settings().await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checks_read_only_their_plain_forms() {
        assert_eq!(check_of(&json!({ "match": {}, "else": "relaxed" })), "relaxed");
        assert_eq!(check_of(&json!({ "match": { "0": { "if": "local_port == 25", "then": "strict" } }, "else": "disable" })), "strict");
        assert_eq!(check_of(&json!({ "match": {}, "else": "disable" })), "off");
        assert_eq!(check_of(&json!({ "match": { "0": { "if": "local_port == 25", "then": "relaxed" } }, "else": "relaxed" })), "custom");
        assert_eq!(check_of(&json!({ "match": { "0": { "if": "is_local_domain(sender_domain)", "then": "strict" } }, "else": "disable" })), "custom");
        assert_eq!(check_of(&check_expr("relaxed").unwrap()), "relaxed");
        assert!(check_expr("maybe").is_err());
        assert_eq!(number_of(&json!({ "match": {}, "else": "104857600" })), Some(104857600));
        assert_eq!(number_of(&json!({ "match": { "0": { "if": "x", "then": "1" } }, "else": "5" })), None);
        assert_eq!(number_of(&number_expr(42)), Some(42));
    }

    /// Against a real Stalwart (as mail::tests): every setting changed, read back, then put back as
    /// it was; an address blocked and unblocked; bad values refused.
    #[tokio::test]
    #[ignore]
    async fn settings_in_a_real_stalwart() {
        let base = std::env::var("OSADA_TEST_STALWART").expect("OSADA_TEST_STALWART");
        let cred = std::fs::read_to_string(std::env::var("OSADA_TEST_STALWART_AUTH").unwrap()).unwrap();
        use base64::Engine;
        let auth = format!("Basic {}", base64::engine::general_purpose::STANDARD.encode(cred.trim()));
        let sw = Stalwart { http: crate::pqtls::http().build().expect("an HTTP client"), base, auth };
        let was = sw.settings().await.unwrap();
        eprintln!("before: {}", serde_json::to_string(&json!({"spam": was["spam"], "checks": was["checks"], "limits": was["limits"], "trash_days": was["trash_days"], "imap": was["imap_plain_login"]})).unwrap());
        let changes = json!({
            "spam.enabled": false, "spam.junk_score": 7.5, "spam.reject_score": 20, "spam.discard_score": 30,
            "spam.trust_contacts": false, "spam.trust_replies": false, "spam.greylist_minutes": 15,
            "checks.spf": "strict", "checks.dkim": "off", "checks.dmarc": "strict", "checks.arc": "off",
            "limits.message_mb": 33, "limits.recipients": 77, "trash_days": 9, "imap_plain_login": true,
        });
        let now = sw.settings_set(&changes).await.unwrap();
        assert_eq!(now["spam"]["enabled"], false);
        assert_eq!(now["spam"]["junk_score"], 7.5);
        assert_eq!(now["spam"]["reject_score"], 20.0);
        assert_eq!(now["spam"]["discard_score"], 30.0);
        assert_eq!(now["spam"]["trust_contacts"], false);
        assert_eq!(now["spam"]["trust_replies"], false);
        assert_eq!(now["spam"]["greylist_minutes"], 15);
        assert_eq!(now["checks"], json!({ "spf": "strict", "dkim": "off", "dmarc": "strict", "arc": "off" }));
        assert_eq!(now["limits"], json!({ "message_mb": 33, "recipients": 77 }));
        assert_eq!(now["trash_days"], 9);
        assert_eq!(now["imap_plain_login"], true);
        // read again, fresh
        assert_eq!(sw.settings().await.unwrap(), now);
        // off and never
        let off = sw.settings_set(&json!({ "spam.greylist_minutes": null, "trash_days": 0, "spam.reject_score": 0 })).await.unwrap();
        assert!(off["spam"]["greylist_minutes"].is_null(), "{}", off["spam"]);
        assert!(off["trash_days"].is_null());
        assert!(off["spam"]["reject_score"].is_null() || off["spam"]["reject_score"] == 0.0, "{}", off["spam"]);
        // refused
        for bad in [json!({ "checks.spf": "maybe" }), json!({ "limits.message_mb": 0 }), json!({ "spam.greylist_minutes": 5000 }), json!({ "nonsense": 1 })] {
            assert!(sw.settings_set(&bad).await.is_err(), "{bad}");
        }
        // blocked addresses
        let b = sw.block(&json!({ "address": "192.0.2.77" })).await.unwrap();
        let one = b["blocked"].as_array().unwrap().iter().find(|x| x["address"] == "192.0.2.77").cloned().expect("blocked");
        assert!(sw.block(&json!({ "address": "not an ip" })).await.is_err());
        let u = sw.block(&json!({ "unblock": one["id"] })).await.unwrap();
        assert!(!u["blocked"].as_array().unwrap().iter().any(|x| x["address"] == "192.0.2.77"));
        // back as it was
        let mut back = serde_json::Map::new();
        for k in ["enabled", "junk_score", "reject_score", "discard_score", "trust_contacts", "trust_replies", "greylist_minutes"] {
            back.insert(format!("spam.{k}"), was["spam"][k].clone());
        }
        for k in ["spf", "dkim", "dmarc", "arc"] {
            if was["checks"][k] != "custom" {
                back.insert(format!("checks.{k}"), was["checks"][k].clone());
            }
        }
        for k in ["message_mb", "recipients"] {
            if was["limits"][k] != "custom" {
                back.insert(format!("limits.{k}"), was["limits"][k].clone());
            }
        }
        back.insert("trash_days".into(), was["trash_days"].clone());
        back.insert("imap_plain_login".into(), was["imap_plain_login"].clone());
        let again = sw.settings_set(&Value::Object(back)).await.unwrap();
        for k in ["spam", "checks", "limits", "trash_days", "imap_plain_login"] {
            assert_eq!(again[k], was[k], "{k}");
        }
    }
}
