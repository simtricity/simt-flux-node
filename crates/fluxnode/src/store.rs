//! Saves what must survive a restart (FN-037, FN-070).

use fluxnode_core::{Command, Counters, Limit, Mode, Saved};
use serde::{Deserialize, Serialize};
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

#[derive(Serialize, Deserialize)]
struct Stored {
    grid_not_following: bool,
    counters: StoredCounters,
    command: Option<StoredCommand>,
}

#[derive(Serialize, Deserialize)]
struct StoredCommand {
    mode: String,
    /// kW. Left out if unlimited.
    import_limit_kw: Option<f64>,
    export_limit_kw: Option<f64>,
    battery_charge_limit_kw: Option<f64>,
    battery_discharge_limit_kw: Option<f64>,
    stop_energy_kwh: Option<f64>,
    sequence: u16,
}

#[derive(Serialize, Deserialize)]
struct StoredCounters {
    import_kwh: f64,
    export_kwh: f64,
    solar_kwh: f64,
    charge_kwh: f64,
    discharge_kwh: f64,
    vehicles_kwh: f64,
    boost_kwh: f64,
}

pub struct Store {
    path: PathBuf,
}

impl Store {
    pub fn new(path: &Path) -> Store {
        Store { path: path.to_owned() }
    }

    /// `Ok(None)` for a new device. An error means the file is there but cannot be used.
    pub fn load(&self) -> Result<Option<Saved>, String> {
        let text = match fs::read_to_string(&self.path) {
            Ok(t) => t,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e.to_string()),
        };
        let s: Stored = toml::from_str(&text).map_err(|e| e.to_string())?;
        let limit = |v: Option<f64>| v.map_or(Limit::Unlimited, Limit::Kw);
        let command = match s.command {
            None => None,
            Some(c) => Some(Command {
                mode: Mode::from_name(&c.mode).ok_or("unknown mode")?,
                import_limit: limit(c.import_limit_kw),
                export_limit: limit(c.export_limit_kw),
                charge_limit: limit(c.battery_charge_limit_kw),
                discharge_limit: limit(c.battery_discharge_limit_kw),
                stop_energy: c.stop_energy_kwh,
                sequence: c.sequence,
            }),
        };
        let c = s.counters;
        Ok(Some(Saved {
            command,
            grid_not_following: s.grid_not_following,
            counters: Counters {
                import: c.import_kwh,
                export: c.export_kwh,
                solar: c.solar_kwh,
                charge: c.charge_kwh,
                discharge: c.discharge_kwh,
                vehicles: c.vehicles_kwh,
                boost: c.boost_kwh,
            },
        }))
    }

    /// Writes a new file and then renames it, so a power cut leaves the old one or the new one.
    pub fn save(&self, s: &Saved) -> io::Result<()> {
        let limit = |l: Limit| match l {
            Limit::Unlimited => None,
            Limit::Kw(v) => Some(v),
        };
        let stored = Stored {
            grid_not_following: s.grid_not_following,
            counters: StoredCounters {
                import_kwh: s.counters.import,
                export_kwh: s.counters.export,
                solar_kwh: s.counters.solar,
                charge_kwh: s.counters.charge,
                discharge_kwh: s.counters.discharge,
                vehicles_kwh: s.counters.vehicles,
                boost_kwh: s.counters.boost,
            },
            command: s.command.map(|c| StoredCommand {
                mode: c.mode.name().into(),
                import_limit_kw: limit(c.import_limit),
                export_limit_kw: limit(c.export_limit),
                battery_charge_limit_kw: limit(c.charge_limit),
                battery_discharge_limit_kw: limit(c.discharge_limit),
                stop_energy_kwh: c.stop_energy,
                sequence: c.sequence,
            }),
        };
        let text = toml::to_string(&stored).map_err(io::Error::other)?;
        let new = self.path.with_extension("new");
        let mut f = File::create(&new)?;
        f.write_all(b"# Written by fluxnode. Do not edit.\n")?;
        f.write_all(text.as_bytes())?;
        f.sync_all()?;
        fs::rename(&new, &self.path)
    }
}
