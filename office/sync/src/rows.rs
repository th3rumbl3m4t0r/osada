//! Collections of small records (styles, lists, comments, settings): by key, each a map of its
//! fields, so two people changing different fields, or different records, both have their way.

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};

use loro::{Container, LoroMap, LoroResult, ValueOrContainer};
use serde::{de::DeserializeOwned, Serialize};
use serde_json::{json, Map, Value};

use crate::value::{from_loro, to_loro};

pub type Fields = BTreeMap<String, Value>;
pub type Rows = BTreeMap<String, Fields>;
/// The field that keeps a record's place where the model has an order.
pub const ORDER: &str = "#";

/// `null` in a field that is something else when it isn't there (a chart has a legend unless it
/// says it has none).
fn nothing() -> Value {
    json!({ "null": true })
}
/// A value as the model has it.
pub fn plain(v: Value) -> Value {
    if v.get("null") == Some(&Value::Bool(true)) { Value::Null } else { v }
}

/// Whether a field's `null` is not what it is when the field is left out. (Asked once of each.)
fn matters<T: Serialize + DeserializeOwned>(m: &Map<String, Value>, k: &str) -> bool {
    thread_local!(static KNOWN: RefCell<HashMap<(&'static str, String), bool>> = RefCell::default());
    let key = (std::any::type_name::<T>(), format!("{} {k}", m.get("type").and_then(Value::as_str).unwrap_or("")));
    if let Some(b) = KNOWN.with(|n| n.borrow().get(&key).copied()) {
        return b;
    }
    let mut without = m.clone();
    without.remove(k);
    let Ok(t) = serde_json::from_value::<T>(Value::Object(without)) else { return false };
    let is = serde_json::to_value(t).is_ok_and(|v| v.get(k).is_some_and(|v| !v.is_null()));
    KNOWN.with(|n| n.borrow_mut().insert(key, is));
    is
}

/// A record's fields: what serde writes of it.
pub fn fields<T: Serialize + DeserializeOwned>(v: &T) -> Fields {
    match serde_json::to_value(v) {
        Ok(Value::Object(m)) => {
            let none: Vec<&String> = m.iter().filter(|x| x.1.is_null() && matters::<T>(&m, x.0)).map(|x| x.0).collect();
            let none: Fields = none.into_iter().map(|k| (k.clone(), nothing())).collect();
            m.into_iter().filter(|(_, v)| !v.is_null()).chain(none).collect()
        }
        Ok(v) => [(String::new(), v)].into(),
        Err(_) => Fields::new(),
    }
}

/// The record again; `None` when its fields don't make one.
pub fn record<T: DeserializeOwned>(f: &Fields) -> Option<T> {
    let v = match f.get("") {
        Some(v) => v.clone(),
        _ => Value::Object(f.iter().filter(|(k, _)| *k != ORDER).map(|(k, v)| (k.clone(), plain(v.clone()))).collect()),
    };
    serde_json::from_value(v).ok()
}

/// The record of these fields; a field that doesn't fit the model (two people's changes that don't
/// go together) is left out rather than all of them.
pub fn lenient<T: DeserializeOwned>(f: Fields) -> Option<T> {
    if let Some(t) = record(&f) {
        return Some(t);
    }
    let mut good = f;
    for k in good.keys().cloned().collect::<Vec<_>>() {
        let v = good.remove(&k);
        if let Some(t) = record(&good) {
            log::warn!("osada: the value of {k} is left out: it isn't one");
            return Some(t);
        }
        good.extend(v.map(|v| (k, v)));
    }
    None
}

pub fn write_fields(m: &LoroMap, old: &Fields, new: &Fields) -> LoroResult<bool> {
    let mut did = false;
    for (k, v) in new {
        if old.get(k) != Some(v) {
            m.insert(k, to_loro(v))?;
            did = true;
        }
    }
    for k in old.keys().filter(|k| !new.contains_key(*k)) {
        m.delete(k)?;
        did = true;
    }
    Ok(did)
}

pub fn read_fields(m: &LoroMap) -> Fields {
    let mut f = Fields::new();
    m.for_each(|k, v| {
        if let ValueOrContainer::Value(v) = v {
            f.insert(k.to_string(), from_loro(&v));
        }
    });
    f
}

/// The map under `key`, made when it isn't there.
pub fn child(m: &LoroMap, key: &str) -> LoroResult<LoroMap> {
    match m.get(key) {
        Some(ValueOrContainer::Container(Container::Map(c))) => Ok(c),
        _ => m.insert_container(key, LoroMap::new()),
    }
}

/// `drop`: records no longer there are taken out.
pub fn write(m: &LoroMap, old: &Rows, new: &Rows, drop: bool) -> LoroResult<bool> {
    let mut did = false;
    let none = Fields::new();
    for (k, f) in new {
        let o = old.get(k);
        if o != Some(f) {
            did |= write_fields(&child(m, k)?, o.unwrap_or(&none), f)? | o.is_none();
        }
    }
    if drop {
        for k in old.keys().filter(|k| !new.contains_key(*k)) {
            m.delete(k)?;
            did = true;
        }
    }
    Ok(did)
}

pub fn read(m: &LoroMap) -> Rows {
    let mut r = Rows::new();
    m.for_each(|k, v| {
        if let ValueOrContainer::Container(Container::Map(c)) = v {
            r.insert(k.to_string(), read_fields(&c));
        }
    });
    r
}

/// The records of a list in their order: each its key and fields, its place kept as it was while
/// that still puts it in order.
pub fn ordered(old: &Rows, items: Vec<(String, Fields)>) -> Rows {
    let mut out = Rows::new();
    let place = |k: &str| old.get(k).and_then(|f| f.get(ORDER)).and_then(Value::as_f64);
    let mut keys: Vec<String> = Vec::with_capacity(items.len());
    let mut seen = std::collections::HashSet::new();
    for (k, _) in &items {
        let mut k = k.clone();
        while !seen.insert(k.clone()) {
            k.push('\'');
        }
        keys.push(k);
    }
    let mut last = 0.0f64;
    for (i, (_, mut f)) in items.into_iter().enumerate() {
        let at = match place(&keys[i]) {
            Some(p) if p > last => p,
            _ => match keys[i + 1..].iter().find_map(|k| place(k).filter(|p| *p > last)) {
                Some(next) => (last + next) / 2.0,
                None => last + 1.0,
            },
        };
        last = at;
        f.insert(ORDER.into(), Value::from(at));
        out.insert(keys[i].clone(), f);
    }
    out
}

/// The records of a list as they stand in it.
pub fn in_order<T: DeserializeOwned>(r: &Rows) -> Vec<T> {
    let mut v: Vec<(f64, &String, &Fields)> = r.iter().map(|(k, f)| (f.get(ORDER).and_then(Value::as_f64).unwrap_or(0.0), k, f)).collect();
    v.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(b.1)));
    v.into_iter().filter_map(|x| lenient(x.2.clone())).collect()
}
