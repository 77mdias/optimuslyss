//! Fails if a fixture carries data of the machine that recorded it. Strings are
//! also checked concatenated per field across the whole file, because streamed
//! deltas split a path into tokens that look harmless one by one.
// Fixtures on disk, not agent tools: the A-05 lint does not apply.
#![allow(clippy::disallowed_methods)]

use std::collections::BTreeMap;
use std::path::Path;

use serde_json::Value;

const DIR: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures");

fn collect(v: &Value, path: &str, acc: &mut BTreeMap<String, String>) {
    match v {
        Value::Object(m) => m
            .iter()
            .for_each(|(k, x)| collect(x, &format!("{path}/{k}"), acc)),
        Value::Array(a) => a
            .iter()
            .for_each(|x| collect(x, &format!("{path}/[]"), acc)),
        Value::String(s) => acc.entry(path.to_owned()).or_default().push_str(s),
        _ => {}
    }
}

/// UUIDs other than the sanitizer's `00000000-0000-0000-0000-NNNNNNNNNNNN`.
fn has_real_uuid(s: &str) -> bool {
    s.as_bytes().windows(36).any(|w| {
        let shape = w.iter().enumerate().all(|(j, c)| match j {
            8 | 13 | 18 | 23 => *c == b'-',
            _ => c.is_ascii_hexdigit(),
        });
        shape && !w.starts_with(b"00000000-0000-0000-0000-")
    })
}

/// Whole-word, case-sensitive match (a user "ana" must not hit "banana").
fn has_word(hay: &str, word: &str) -> bool {
    hay.match_indices(word).any(|(i, _)| {
        let before = hay[..i].chars().next_back();
        let after = hay[i + word.len()..].chars().next();
        let edge = |c: Option<char>| c.is_none_or(|c| !c.is_alphanumeric() && c != '_');
        edge(before) && edge(after)
    })
}

fn machine_terms() -> Vec<(&'static str, String)> {
    let mut terms = Vec::new();
    for var in ["USER", "LOGNAME"] {
        if let Some(v) = std::env::var(var).ok().filter(|v| v.len() >= 3) {
            terms.push(("user", v));
        }
    }
    if let Some(home) = std::env::var("HOME").ok().filter(|h| h.len() > 1) {
        terms.push(("home", home));
    }
    if let Ok(host) = std::fs::read_to_string("/proc/sys/kernel/hostname") {
        let host = host.trim().to_owned();
        if host.len() >= 3 && host != "localhost" {
            terms.push(("hostname", host));
        }
    }
    terms
}

fn jsonl_files(dir: &Path, out: &mut Vec<std::path::PathBuf>) {
    for e in std::fs::read_dir(dir).unwrap() {
        let p = e.unwrap().path();
        if p.is_dir() {
            jsonl_files(&p, out);
        } else if p.extension().is_some_and(|x| x == "jsonl") {
            out.push(p);
        }
    }
}

#[test]
fn fixtures_carry_no_machine_data() {
    let terms = machine_terms();
    let mut files = Vec::new();
    jsonl_files(Path::new(DIR), &mut files);
    assert!(!files.is_empty());
    let mut problems = Vec::new();
    for file in files {
        let raw = std::fs::read_to_string(&file).unwrap();
        let mut fields = BTreeMap::new();
        for line in raw.lines().filter(|l| !l.trim().is_empty()) {
            collect(&serde_json::from_str(line).unwrap(), "", &mut fields);
        }
        let name = file.strip_prefix(DIR).unwrap().display().to_string();
        for blob in std::iter::once(&raw).chain(fields.values()) {
            for (what, term) in &terms {
                if has_word(blob, term) {
                    problems.push(format!("{name}: contains the current {what}"));
                }
            }
            if has_real_uuid(blob) {
                problems.push(format!("{name}: contains a non-synthetic UUID"));
            }
        }
    }
    problems.dedup();
    // The terms themselves are not printed.
    assert!(problems.is_empty(), "{problems:#?}");
}

#[test]
fn detectors_work() {
    assert!(has_real_uuid("x 12345678-9abc-def0-1234-56789abcdef0 y"));
    assert!(!has_real_uuid("00000000-0000-0000-0000-000000000042"));
    assert!(has_word("/home/ana/x", "ana") && !has_word("banana", "ana"));
}
