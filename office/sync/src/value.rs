//! JSON values in Loro. Scalars are kept as Loro's own; anything else (and null, and a string that
//! would look like one) is a string: `\u{1}` and its JSON. A value is one thing to a merge: the
//! later of two wins whole.

use loro::LoroValue;
use serde_json::Value;

const MARK: char = '\u{1}';

pub fn to_loro(v: &Value) -> LoroValue {
    match v {
        Value::Bool(b) => LoroValue::Bool(*b),
        Value::Number(n) => match (n.as_i64(), n.as_f64()) {
            // f64 holds these exactly; Loro reads small ones back as they were
            (Some(i), _) if i.unsigned_abs() < (1 << 53) => LoroValue::I64(i),
            (None, Some(f)) if !n.is_u64() && f.is_finite() => LoroValue::Double(f),
            _ => packed(v),
        },
        Value::String(s) if !s.starts_with(MARK) => LoroValue::String(s.as_str().into()),
        _ => packed(v),
    }
}

fn packed(v: &Value) -> LoroValue {
    let mut s = String::from(MARK);
    s.push_str(&sorted(v).to_string());
    LoroValue::String(s.into())
}

/// Object keys in order, whatever serde_json was built with: the same value is the same text on
/// every client.
fn sorted(v: &Value) -> Value {
    match v {
        Value::Object(m) => {
            let mut k: Vec<_> = m.iter().collect();
            k.sort_by(|a, b| a.0.cmp(b.0));
            Value::Object(k.into_iter().map(|(k, v)| (k.clone(), sorted(v))).collect())
        }
        Value::Array(a) => Value::Array(a.iter().map(sorted).collect()),
        v => v.clone(),
    }
}

pub fn from_loro(v: &LoroValue) -> Value {
    match v {
        LoroValue::Null => Value::Null,
        LoroValue::Bool(b) => Value::Bool(*b),
        LoroValue::I64(i) => Value::from(*i),
        LoroValue::Double(f) => Value::from(*f),
        LoroValue::String(s) => match s.strip_prefix(MARK) {
            Some(j) => serde_json::from_str(j).unwrap_or(Value::Null),
            None => Value::String(s.to_string()),
        },
        LoroValue::List(l) => Value::Array(l.iter().map(from_loro).collect()),
        LoroValue::Map(m) => Value::Object(m.iter().map(|(k, v)| (k.to_string(), from_loro(v))).collect()),
        _ => Value::Null,
    }
}
