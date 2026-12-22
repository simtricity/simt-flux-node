//! What this program says to people, in a form the page can show in its own language.
//!
//! The words are in `ui/lang`, one file for each language. The commands print the English ones.

use serde::{Serialize, Serializer};
use std::collections::BTreeMap;
use std::fmt;
use std::sync::OnceLock;

/// Either words from the files, by name, with their {parts} filled in; or plain text from somewhere else,
/// such as fluxnode or the operating system.
#[derive(Clone, Debug)]
pub struct Said {
    name: Option<&'static str>,
    parts: Vec<(&'static str, Said)>,
    text: String,
}

pub fn said(name: &'static str) -> Said {
    Said { name: Some(name), parts: Vec::new(), text: String::new() }
}

impl Said {
    /// Fills in a part with a number, a name or other plain text.
    pub fn with(self, part: &'static str, value: impl ToString) -> Said {
        self.saying(part, value.to_string().into())
    }

    /// Fills in a part with something that has words of its own.
    pub fn saying(mut self, part: &'static str, value: Said) -> Said {
        self.parts.push((part, value));
        self
    }
}

fn english(name: &str) -> &'static str {
    static WORDS: OnceLock<BTreeMap<String, String>> = OnceLock::new();
    let words = WORDS.get_or_init(|| {
        serde_json::from_str(include_str!("../ui/lang/en.json")).expect("checked by a test")
    });
    words.get(name).map_or("?", String::as_str)
}

impl fmt::Display for Said {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        let Some(name) = self.name else { return f.write_str(&self.text) };
        // One pass, so that what is filled in is never itself taken for a part.
        let mut rest = english(name);
        while let Some((before, after)) = rest.split_once('{') {
            f.write_str(before)?;
            let (part, after) = after.split_once('}').unwrap_or((after, ""));
            match self.parts.iter().find(|(p, _)| *p == part) {
                Some((_, value)) => value.fmt(f)?,
                None => write!(f, "{{{part}}}")?,
            }
            rest = after;
        }
        f.write_str(rest)
    }
}

/// `text` is always the English, for anything that is not the page.
impl Serialize for Said {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let parts: BTreeMap<&str, &Said> = self.parts.iter().map(|(p, v)| (*p, v)).collect();
        serde_json::json!({ "text": self.to_string(), "name": self.name, "parts": parts })
            .serialize(s)
    }
}

impl From<String> for Said {
    fn from(text: String) -> Said {
        Said { name: None, parts: Vec::new(), text }
    }
}
impl From<&str> for Said {
    fn from(text: &str) -> Said {
        text.to_owned().into()
    }
}
impl From<Said> for String {
    fn from(s: Said) -> String {
        s.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fills_in_the_parts() {
        let range =
            |v: f64| said("say.out-of-range").saying("what", said("say.what.sun")).with("value", v);
        assert_eq!(range(-1.5).to_string(), "sun must be from 0 to 6553.4, not -1.5");
        let odd = said("say.unknown-mode").with("name", "{name}");
        assert_eq!(odd.to_string(), "unknown mode {name}");
        let json = serde_json::to_value(range(9e9)).unwrap();
        assert_eq!(json["parts"]["what"]["name"], "say.what.sun");
        assert_eq!(
            serde_json::to_value(Said::from("plain")).unwrap()["name"],
            serde_json::Value::Null
        );
    }
}
