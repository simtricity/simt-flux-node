//! The words of the test page: every language has all of them, and nothing is said that is not there.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::process::Command;

type Words = BTreeMap<String, String>;

const PAGE: &str = include_str!("../ui/index.html");
const SCRIPT: &str = include_str!("../ui/app.js");

fn english() -> Words {
    serde_json::from_str(include_str!("../ui/lang/en.json")).unwrap()
}
fn others() -> [(&'static str, Words); 1] {
    [("zh-CN", serde_json::from_str(include_str!("../ui/lang/zh-CN.json")).unwrap())]
}

fn parts(text: &str) -> BTreeSet<&str> {
    text.split('{').skip(1).map(|p| p.split('}').next().unwrap()).collect()
}

/// The quoted text after each `before` in `source`.
fn quoted<'a>(source: &'a str, before: &str) -> Vec<&'a str> {
    source.split(before).skip(1).filter_map(|r| r.split('"').next()).collect()
}

/// Whether `said` is `text` with something in place of each {part}, as the page decides it.
fn matches(text: &str, said: &str) -> bool {
    let fixed: Vec<&str> = text
        .split('{')
        .enumerate()
        .map(|(i, p)| if i == 0 { p } else { p.split_once('}').unwrap().1 })
        .collect();
    let Some(mut rest) = said.strip_prefix(fixed[0]) else { return false };
    for (i, f) in fixed.iter().enumerate().skip(1) {
        let last = i + 1 == fixed.len();
        let at = if last {
            rest.len().checked_sub(f.len()).filter(|_| rest.ends_with(f))
        } else {
            rest.find(f)
        };
        match at {
            Some(at) if at > 0 => rest = &rest[at + f.len()..],
            _ => return false,
        }
    }
    rest.is_empty()
}

fn known(said: &str) -> bool {
    english().iter().any(|(name, text)| name.starts_with("other.") && matches(text, said))
}

#[test]
fn every_language_has_the_same_words_with_the_same_parts() {
    let en = english();
    for (language, words) in others() {
        let missing: Vec<&String> = en.keys().filter(|k| !words.contains_key(*k)).collect();
        let extra: Vec<&String> = words.keys().filter(|k| !en.contains_key(*k)).collect();
        assert!(
            missing.is_empty() && extra.is_empty(),
            "{language}: missing {missing:?}, extra {extra:?}"
        );
        for (name, text) in &en {
            assert_eq!(parts(text), parts(&words[name]), "{language}: {name}");
            assert!(!words[name].trim().is_empty(), "{language}: {name} is empty");
            assert_eq!(
                text.matches('*').count(),
                words[name].matches('*').count(),
                "{language}: {name}"
            );
        }
    }
}

#[test]
fn the_page_has_no_words_of_its_own() {
    let mut left = PAGE;
    let mut own = String::new();
    while let Some((text, rest)) = left.split_once('<') {
        own += text;
        own.push('\n');
        left = rest.split_once('>').unwrap().1;
    }
    let units = ["kW", "kWh"];
    let own: Vec<&str> =
        own.lines().map(str::trim).filter(|l| l.chars().any(char::is_alphabetic)).collect();
    assert!(own.iter().all(|l| units.contains(l)), "{own:?}");
    for a in [" placeholder=", " title=", " alt=", " aria-label="] {
        assert!(!PAGE.contains(a), "{a}");
    }
}

#[test]
fn everything_the_program_says_has_words() {
    let en = english();
    let has = |name: &str, whence: &str| assert!(en.contains_key(name), "{whence}: {name}");
    for n in quoted(PAGE, "data-t=\"") {
        has(n, "index.html");
    }
    for n in quoted(PAGE, "data-t-aria-label=\"")
        .into_iter()
        .chain(quoted(PAGE, "data-t-placeholder=\""))
    {
        has(n, "index.html");
    }
    // Every name in the script: those it is given whole, and those it chooses between.
    for n in SCRIPT.split('"').skip(1).step_by(2) {
        let group = n.split('.').next().unwrap();
        if n.contains('.')
            && !n.ends_with('.')
            && !n.contains(' ')
            && en.keys().any(|k| k.starts_with(&format!("{group}.")))
        {
            has(n, "app.js");
        }
    }
    for source in [
        include_str!("../src/session.rs"),
        include_str!("../src/hardware.rs"),
        include_str!("../src/device.rs"),
        include_str!("../src/ui.rs"),
    ] {
        for n in quoted(source, "said(\"") {
            has(n, "src");
        }
    }
}

/// The page can only put fluxnode's own messages into another language if it knows them.
#[test]
fn what_fluxnode_says_about_settings_is_known() {
    let program = Path::new(env!("CARGO_BIN_EXE_vflux"))
        .with_file_name(format!("fluxnode{}", std::env::consts::EXE_SUFFIX));
    assert!(program.exists(), "build fluxnode first, with: cargo build");
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("words");
    std::fs::create_dir_all(&dir).unwrap();
    let good: toml::Table = include_str!("../../../config/test.toml").parse().unwrap();
    for (section, key, value) in [
        ("device", "capacity_kwh", 9000.0),
        ("device", "capacity_kwh", 0.0),
        ("site", "reduced_import_limit_a", 600.0),
        ("device", "grid_export_kw", 5000.0),
        ("device", "minimum_energy_kwh", 5000.0),
        ("control", "reserve_kwh", 1.0),
        ("site", "signal_timeout_s", 60.0),
        ("device", "watchdog_s", 0.5),
        ("device", "watchdog_s", 0.0),
        ("device", "watchdog_s", 30.0),
        ("simulator", "start_energy_kwh", 5000.0),
    ] {
        let mut t = good.clone();
        t[section].as_table_mut().unwrap().insert(key.into(), value.into());
        let file = dir.join(format!("{key}-{value}.toml"));
        std::fs::write(&file, t.to_string()).unwrap();
        let out = Command::new(&program).args(["--check", "--config"]).arg(&file).output().unwrap();
        assert!(!out.status.success(), "{key} = {value}");
        let said = String::from_utf8_lossy(&out.stderr);
        let said = said.trim().trim_start_matches("fluxnode: ");
        assert!(known(said), "{key} = {value}: {said}");
    }
    assert!(!known("something else"));
}

#[test]
fn the_supplied_hardware_has_words() {
    for (name, text) in [
        ("ac-215-100", include_str!("../../../vendors/ac-215-100.toml")),
        ("dc-188-280", include_str!("../../../vendors/dc-188-280.toml")),
        ("example", include_str!("../../../vendors/example.toml")),
    ] {
        let t: toml::Table = text.parse().unwrap();
        assert_eq!(t["description"].as_str(), Some(english()[&format!("other.{name}")].as_str()));
    }
}
