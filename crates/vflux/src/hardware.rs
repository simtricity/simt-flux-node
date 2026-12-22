//! Hardware files: one small TOML file for each kind of device, in a `vendors` folder.
//!
//! Only this program reads them. It copies the ratings into a complete settings file, which is all
//! fluxnode ever sees, so editing a hardware file can never change a device that is running.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;
use toml::{Table, Value};

pub const DEFAULT: &str = "dc-188-280";

/// Used when there is no folder. A file in the folder replaces the one of the same name here.
const BUILT_IN: &[(&str, &str)] = &[
    ("ac-215-100", include_str!("../../../vendors/ac-215-100.toml")),
    ("dc-188-280", include_str!("../../../vendors/dc-188-280.toml")),
    ("example", include_str!("../../../vendors/example.toml")),
];
const MAX_BYTES: u64 = 64 * 1024;

#[derive(Clone, Debug)]
pub struct Hardware {
    pub description: String,
    /// The `[device]` settings, or why the file cannot be used.
    pub device: Result<Table, String>,
}

/// A file as last seen, so that it is read and checked again only when it changes.
type Stamp = (Option<SystemTime>, u64);

pub struct Vendors {
    given: Option<PathBuf>,
    seen: BTreeMap<String, (Option<Stamp>, Hardware)>,
}

impl Vendors {
    pub fn new(given: Option<String>) -> Result<Vendors, String> {
        let given = given.map(PathBuf::from);
        if let Some(g) = given.as_ref().filter(|g| !g.is_dir()) {
            return Err(format!("--vendors: {} is not a folder", g.display()));
        }
        Ok(Vendors { given, seen: BTreeMap::new() })
    }

    /// The folder given, or `vendors` where this was run from, or `vendors` beside the program.
    pub fn folder(&self) -> Option<PathBuf> {
        if self.given.is_some() {
            return self.given.clone();
        }
        let here = std::env::current_dir().ok();
        let beside = std::env::current_exe().ok().and_then(|p| Some(p.parent()?.to_owned()));
        [here, beside].into_iter().flatten().map(|d| d.join("vendors")).find(|d| d.is_dir())
    }

    /// Looks in the folder again. `check` judges the ratings of each new or changed file.
    pub fn refresh(&mut self, check: impl Fn(&Table) -> Result<(), String>) {
        let mut found: BTreeMap<String, Option<(PathBuf, Stamp)>> =
            BUILT_IN.iter().map(|(n, _)| ((*n).to_owned(), None)).collect();
        for f in self.folder().and_then(|d| fs::read_dir(d).ok()).into_iter().flatten().flatten() {
            let path = f.path();
            let (Some(name), Ok(m)) = (file_name(&path), fs::metadata(&path)) else { continue };
            if m.is_file() {
                found.insert(name, Some((path, (m.modified().ok(), m.len()))));
            }
        }
        self.seen.retain(|name, _| found.contains_key(name));
        for (name, file) in found {
            let stamp = file.as_ref().map(|(_, s)| *s);
            if self.seen.get(&name).is_some_and(|(s, _)| *s == stamp) {
                continue;
            }
            let text = match file {
                Some((_, (_, size))) if size > MAX_BYTES => Err("the file is too big".into()),
                Some((path, _)) => fs::read_to_string(path).map_err(|e| e.to_string()),
                None => Ok(built_in(&name).to_owned()),
            };
            let mut h = parse(text);
            h.device = h.device.and_then(|u| check(&u).map(|()| u));
            self.seen.insert(name, (stamp, h));
        }
    }

    /// So that the next look checks every file again.
    pub fn forget(&mut self) {
        self.seen.clear();
    }

    pub fn list(&self) -> impl Iterator<Item = (&str, &Hardware)> {
        self.seen.iter().map(|(n, (_, h))| (n.as_str(), h))
    }

    pub fn device(&self, name: &str) -> Result<Table, String> {
        let Some((_, h)) = self.seen.get(name) else {
            let names: Vec<&str> = self.seen.keys().map(String::as_str).collect();
            return Err(format!("there is no hardware called {name}. Try {}", names.join(", ")));
        };
        h.device.clone().map_err(|e| format!("the hardware file {name}.toml cannot be used: {e}"))
    }

    /// The name of the hardware with exactly these ratings.
    pub fn named(&self, device: &Table) -> Option<String> {
        let same = |h: &Hardware| h.device.as_ref().is_ok_and(|u| same(u, device));
        self.list().find(|(_, h)| same(h)).map(|(n, _)| n.to_owned())
    }
}

fn built_in(name: &str) -> &'static str {
    BUILT_IN.iter().find(|(n, _)| *n == name).map_or("", |(_, t)| t)
}

fn file_name(path: &Path) -> Option<String> {
    let name = path.file_name()?.to_str()?.strip_suffix(".toml")?;
    (!name.is_empty() && !name.starts_with('.')).then(|| name.to_owned())
}

fn parse(text: Result<String, String>) -> Hardware {
    let read = |description: &mut String| -> Result<Table, String> {
        let mut t: Table = text?.parse().map_err(|e: toml::de::Error| {
            let text = e.to_string();
            let place = text.lines().next().unwrap_or("").trim_start_matches("TOML parse error ");
            format!("{} ({place})", e.message())
        })?;
        match t.remove("description") {
            Some(Value::String(s)) => *description = s,
            None => {}
            Some(_) => return Err("description must be text in quotes".into()),
        }
        let device = t.remove("device").ok_or("it has no [device] section")?;
        if let Some(k) = t.keys().next() {
            return Err(format!(
                "\"{k}\" does not belong in a hardware file, only description and [device]"
            ));
        }
        match device {
            Value::Table(u) => Ok(u),
            _ => Err("device must be a section".into()),
        }
    };
    let mut description = String::new();
    let device = read(&mut description);
    Hardware { description, device }
}

/// Whether two sets of ratings are the same, however their numbers are written.
pub fn same(a: &Table, b: &Table) -> bool {
    let plain = |v: &Value| match v {
        Value::Integer(i) => Value::Float(*i as f64),
        v => v.clone(),
    };
    a.len() == b.len() && a.iter().all(|(k, v)| b.get(k).is_some_and(|w| plain(v) == plain(w)))
}

/// Settings with this hardware's ratings in place of any others.
pub fn fit(settings: &mut Table, device: Table) {
    settings.insert("device".into(), Value::Table(device));
    fit_start(settings);
}

/// The virtual battery cannot start with more than it holds.
pub fn fit_start(settings: &mut Table) {
    let num = |v: &Value| v.as_float().or_else(|| v.as_integer().map(|i| i as f64));
    let Some(capacity) = settings.get("device").and_then(|u| u.get("capacity_kwh")).cloned() else {
        return;
    };
    if let Some(Value::Table(s)) = settings.get_mut("simulator") {
        if s.get("start_energy_kwh").and_then(num) > num(&capacity) {
            s.insert("start_energy_kwh".into(), capacity);
        }
    }
}

/// `vflux settings`: a complete settings file for fluxnode, with the hardware's ratings in it.
pub fn write_settings(mut args: Vec<String>) -> Result<(), String> {
    let mut vendors = Vendors::new(crate::option(&mut args, "--vendors")?)?;
    let name = crate::option(&mut args, "--hardware")?.unwrap_or_else(|| DEFAULT.into());
    let config = crate::option(&mut args, "--config")?;
    let invented = config.is_none();
    let text = match config {
        Some(f) => fs::read_to_string(&f).map_err(|e| format!("{f}: {e}"))?,
        None => include_str!("../../../config/example.toml").into(),
    };
    if let Some(a) = args.first() {
        return Err(format!("settings does not take {a}. Try --help"));
    }
    vendors.refresh(|_| Ok(()));
    let mut settings: Table = text.parse().map_err(|e| format!("{e}"))?;
    if invented {
        // The example's site is not this one. Nothing from the grid until someone sets the real limits.
        if let Some(Value::Table(site)) = settings.get_mut("site") {
            for limit in ["max_import_a", "reduced_import_limit_a", "reduced_export_limit_a"] {
                site.insert(limit.into(), Value::Integer(0));
            }
        }
    }
    fit(&mut settings, vendors.device(&name)?);
    let text = toml::to_string(&settings).map_err(|e| e.to_string())?;
    println!("# Settings for fluxnode, for the hardware {name}.\n# Set [site] and [control] for the place it is installed.{}\n# Set hardware.adapter: \"simulator\" is virtual hardware.\n\n{text}", if invented { "\n# The site limits are 0, so it takes nothing from the grid until you set them." } else { "" });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn error(text: &str) -> String {
        parse(Ok(text.into())).device.unwrap_err()
    }

    #[test]
    fn supplied_files_are_read_and_the_default_is_one_of_them() {
        for (name, text) in BUILT_IN {
            let h = parse(Ok((*text).into()));
            assert!(h.device.is_ok() && !h.description.is_empty(), "{name}");
        }
        assert!(!built_in(DEFAULT).is_empty());
    }

    #[test]
    fn a_file_with_a_mistake_says_what_it_is() {
        assert!(error("[device]\ncapacity_kwh = \n").contains("line 2"));
        assert!(error("description = \"x\"").contains("no [device]"));
        assert!(error("[device]\n[site]\nmax_import_a = 5").contains("\"site\" does not belong"));
        assert!(error("description = 5\n[device]").contains("text in quotes"));
    }

    #[test]
    fn ratings_match_however_they_are_written() {
        let t = |s: &str| s.parse::<Table>().unwrap();
        assert!(same(&t("a = 5\nb = true"), &t("b = true\na = 5.0")));
        assert!(!same(&t("a = 5"), &t("a = 6")));
        assert!(!same(&t("a = 5"), &t("a = 5\nb = true")));
    }

    #[test]
    fn a_smaller_battery_starts_no_more_than_full() {
        let mut s: Table = "[simulator]\nstart_energy_kwh = 120".parse().unwrap();
        fit(&mut s, "capacity_kwh = 80".parse().unwrap());
        assert_eq!(s["simulator"]["start_energy_kwh"].as_integer(), Some(80));
    }
}
