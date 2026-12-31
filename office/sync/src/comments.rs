//! Comments made on osada's page of a file while nobody had it open (src/osada1/comments.rs keeps
//! them waiting): a document that is open takes them in, as said by who said it. A comment is known
//! by a key made of who wrote what, the same as LibreOffice's side makes (office_comments.js).

use serde::Deserialize;
use serde_json::Value;

/// One of those waiting.
#[derive(Deserialize, Clone, Debug, Default)]
#[serde(default)]
pub struct Op {
    pub id: String,
    /// `add`, `reply`, `resolve`, `reopen`, `delete`
    pub kind: String,
    pub by: String,
    pub name: String,
    /// Milliseconds since 1970.
    pub at: u64,
    pub text: String,
    pub anchor: Value,
    /// The key of the comment it is about, or the id of one that waits too.
    pub target: Option<String>,
}

/// What became of one: its id, and the key of its comment in the document (none: nothing there).
pub type Done = (String, Option<String>);

impl Op {
    pub fn author(&self) -> &str {
        if self.name.trim().is_empty() { &self.by } else { &self.name }
    }
    pub fn initials(&self) -> String {
        self.author().split_whitespace().filter_map(|w| w.chars().next()).take(4).flat_map(char::to_uppercase).collect()
    }
    /// ISO 8601, UTC.
    pub fn date(&self) -> String {
        let s = self.at / 1000;
        let (z, t) = ((s / 86_400) as i64 + 719_468, s % 86_400);
        let (era, doe) = (z.div_euclid(146_097), z.rem_euclid(146_097));
        let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let (d, m) = (doy - (153 * mp + 2) / 5 + 1, if mp < 10 { mp + 3 } else { mp - 9 });
        let y = yoe + era * 400 + i64::from(m <= 2);
        format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z", t / 3600, t / 60 % 60, t % 60)
    }
    pub fn at_str(&self, k: &str) -> &str {
        self.anchor[k].as_str().unwrap_or("")
    }
    pub fn at_num(&self, k: &str) -> f64 {
        self.anchor[k].as_f64().filter(|n| n.is_finite()).unwrap_or(0.0)
    }
    /// An answer where the format has no place for one: in the text itself.
    pub fn answer(&self, text: &str) -> String {
        let who: String = self.author().chars().map(|c| if c == '\n' || c == ':' { ' ' } else { c }).take(80).collect();
        format!("{text}\n— {who}: {}", self.text)
    }
}

/// The first author's text, without the answers put into it.
pub fn first(text: &str) -> &str {
    let mut from = 0;
    while let Some(i) = text[from..].find("\n— ").map(|i| i + from) {
        let rest = &text[i + "\n— ".len()..];
        let line = rest.split('\n').next().unwrap_or("");
        if line.split_once(": ").is_some_and(|(w, _)| !w.is_empty() && !w.contains(':') && w.chars().count() <= 80) {
            return &text[..i];
        }
        from = i + 1;
    }
    text
}

/// The key of each of `raw` (in the document's order), after `prefix`.
pub fn keys<'a>(prefix: &str, raw: impl IntoIterator<Item = (&'a str, &'a str)>) -> Vec<String> {
    let mut seen = std::collections::HashMap::<String, u32>::new();
    raw.into_iter()
        .map(|(a, b)| {
            let mut h = 0x811c_9dc5_u32;
            for u in a.encode_utf16().chain([1]).chain(b.encode_utf16()) {
                h = (h ^ u32::from(u)).wrapping_mul(0x0100_0193);
            }
            let mut s = Vec::new();
            loop {
                s.push(char::from_digit(h % 36, 36).unwrap_or('0'));
                h /= 36;
                if h == 0 {
                    break;
                }
            }
            let k: String = prefix.chars().chain(s.into_iter().rev()).collect();
            let n = seen.entry(k.clone()).and_modify(|n| *n += 1).or_insert(0);
            if *n > 0 { format!("{k}.{n}") } else { k }
        })
        .collect()
}

/// One after another: `one` does an op whose target is a key, and says the key of what it made or
/// changed. An answer to one that waited too goes to what that became.
pub fn each(ops: &[Op], mut one: impl FnMut(&Op) -> Option<String>) -> Vec<Done> {
    let mut made = std::collections::HashMap::<String, String>::new();
    ops.iter()
        .map(|o| {
            let mut o = o.clone();
            if let Some(k) = o.target.as_ref().and_then(|t| made.get(t)) {
                o.target = Some(k.clone());
            }
            let k = one(&o);
            if let Some(k) = &k {
                made.insert(o.id.clone(), k.clone());
            }
            (o.id, k)
        })
        .collect()
}

/// White space as one blank each, and where each byte of it was (one more: the end).
fn even(t: &str) -> (String, Vec<usize>) {
    let (mut s, mut at) = (String::new(), Vec::new());
    for (i, c) in t.char_indices() {
        if c == '\u{fffc}' {
            continue;
        }
        if c.is_whitespace() {
            if !s.is_empty() && !s.ends_with(' ') {
                s.push(' ');
                at.push(i);
            }
            continue;
        }
        s.push(c);
        at.resize(s.len(), i);
    }
    at.push(t.len());
    (s, at)
}

/// Where in the paragraphs `text` the words are that a comment of the page is on: which, and from
/// where to where (bytes). Of several places the one with the same words around.
pub fn find(text: &[&str], op: &Op) -> Option<(usize, usize, usize)> {
    let quote = even(op.at_str("quote")).0;
    let quote = quote.trim();
    if quote.is_empty() {
        return None;
    }
    let line = even(op.at_str("quote").trim().split('\n').next().unwrap_or("")).0;
    let few = quote.split(' ').take(6).collect::<Vec<_>>().join(" ");
    let tail = |s: String, n: usize| s.trim().chars().rev().take(n).collect::<Vec<_>>().into_iter().rev().collect::<String>();
    let (before, after) = (tail(even(op.at_str("before")).0, 20), even(op.at_str("after")).0.trim().chars().take(20).collect::<String>());
    let all: Vec<_> = text.iter().map(|t| even(t)).collect();
    for q in [quote, line.trim(), &few] {
        if q.is_empty() {
            continue;
        }
        let mut best = None;
        for (n, (s, at)) in all.iter().enumerate() {
            for (i, _) in s.match_indices(q) {
                let j = i + q.len();
                let near = |around: &str, there: &str, end: bool| {
                    // (the page's lines are not the document's paragraphs: what there is of it)
                    let (a, t) = (around.trim(), there.trim());
                    !a.is_empty() && !t.is_empty() && if end { t.ends_with(a) || a.ends_with(t) } else { t.starts_with(a) || a.starts_with(t) }
                };
                let score = u8::from(near(&before, &s[..i], true)) + u8::from(near(&after, &s[j..], false));
                if best.as_ref().is_none_or(|(b, _)| score > *b) {
                    let last = s[i..j].chars().next_back().map_or(0, char::len_utf8);
                    let end = at[j - last] + text[n][at[j - last]..].chars().next().map_or(0, char::len_utf8);
                    best = Some((score, (n, at[i], end)));
                }
            }
        }
        if let Some((_, b)) = best {
            return Some(b);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn keys_as_the_page_makes_them() {
        // node: hash() of office_comments.js
        assert_eq!(keys("k", [("Anna", "hi"), ("Anna", "hi"), ("Žofie", "čau 😀")]), KEYS);
    }
    const KEYS: [&str; 3] = ["k1uxgkg1", "k1uxgkg1.1", "k17570rg"];

    #[test]
    fn dates() {
        let d = |at| Op { at, ..Default::default() }.date();
        assert_eq!(d(0), "1970-01-01T00:00:00Z");
        assert_eq!(d(1_709_210_096_000), "2024-02-29T12:34:56Z");
        assert_eq!(d(1_798_761_599_999), "2026-12-31T23:59:59Z");
    }

    #[test]
    fn answers_in_the_text() {
        let o = Op { name: "Bob: B".into(), text: "no".into(), ..Default::default() };
        assert_eq!(o.answer("so?"), "so?\n— Bob  B: no");
        assert_eq!(first(&o.answer("so?\n— a list")), "so?\n— a list");
        assert_eq!(first("a\n— no answer"), "a\n— no answer");
    }

    #[test]
    fn the_words_with_the_same_around() {
        let t = ["one cat here", "a  cat\tsits on the\u{fffc} mat", "the cat ran"];
        let f = |a| find(&t, &Op { anchor: a, ..Default::default() }).map(|(n, a, b)| (n, &t[n][a..b]));
        assert_eq!(f(json!({ "quote": "cat sits  on" })), Some((1, "cat\tsits on")));
        assert_eq!(f(json!({ "quote": "cat", "before": "x\nthe ", "after": " ran" })), Some((2, "cat")));
        assert_eq!(f(json!({ "quote": "the mat" })), Some((1, "the\u{fffc} mat")));
        assert_eq!(f(json!({ "quote": "cat" })), Some((0, "cat")));
        assert_eq!(f(json!({ "quote": "dog" })), None);
        assert_eq!(f(json!({})), None);
    }
}
