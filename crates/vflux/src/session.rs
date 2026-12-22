//! What the browser page needs kept going while it is open or closed: the Flux command, the site
//! controller's signal, and a fluxnode of its own that can be restarted on new settings.
//!
//! Everything it does to the node goes through [`Device`], as the commands do.

use crate::device::*;
use crate::hardware::{self, Vendors};
use fluxnode_core::{Limit, Mode};
use fluxnode_modbus::map::{self, failures, features};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use toml::{Table, Value as Toml};

type Told<T> = std::result::Result<T, String>;

/// A setting the page can change, and where the node reports it.
struct Setting {
    section: &'static str,
    key: &'static str,
    label: &'static str,
    unit: &'static str,
    group: &'static str,
    reported: fn(&Identity) -> Option<f64>,
}

macro_rules! settings {
    ($($group:literal: $($section:ident.$key:ident $label:literal $unit:literal $reported:expr;)+)+) => {
        &[$($(Setting {
            section: stringify!($section), key: stringify!($key), label: $label, unit: $unit,
            group: $group, reported: $reported,
        },)+)+]
    };
}

/// Each group is shown in the part of the page it belongs to. The word after the slash says who decides
/// it: `hardware` settings come from the hardware file, the others are set for the place.
const SETTINGS: &[Setting] = settings! {
    "device/hardware":
        device.control_loop "Flux Node (the control loop) runs" "" |_| None;
    "grid/hardware":
        device.grid_import_kw "Import rating" "kW" |i| Some(i.import_kw);
        device.grid_export_kw "Export rating, 0 if none" "kW" |i| Some(i.export_kw);
        device.grid_response_s "Responds in" "s" |i| Some(i.response_s);
    "grid/site":
        site.max_import_a "Maximum import, per phase" "A" |i| Some(i.max_import_a);
        site.ramp_up_a_per_s "Power rises by" "A/s" |_| None;
    "site-limits/site":
        site.signal_timeout_s "Lost after" "s" |i| Some(i.signal_timeout_s);
        site.reduced_import_limit_a "Then import up to" "A" |i| Some(i.reduced_import_a);
        site.reduced_export_limit_a "Then export up to" "A" |i| Some(i.reduced_export_a);
        site.reduced_limit_hold_s "No grid power after a further" "s" |i| Some(i.hold_s);
        site.recovery_s "Healthy again after" "s" |i| Some(i.recovery_s);
    "trading/site":
        control.command_timeout_s "Then the fallback after" "s" |i| Some(i.command_timeout_s);
    "watchdog/hardware":
        device.watchdog_s "Watchdog times out after" "s" |_| None;
        device.watchdog_reset_by "Kept alive by" "" |_| None;
        device.trip_device_s "Trip device acts after" "s" |_| None;
    "battery/hardware":
        device.capacity_kwh "Capacity" "kWh" |i| Some(i.capacity);
        device.minimum_energy_kwh "Minimum" "kWh" |i| Some(i.minimum);
        device.battery_charge_kw "Charge" "kW" |i| Some(i.charge_kw);
        device.battery_discharge_kw "Discharge" "kW" |i| Some(i.discharge_kw);
        device.battery_converter_kw "Converter" "kW" |i| Some(i.converter_kw);
    "battery/site":
        control.reserve_kwh "Reserve" "kWh" |i| Some(i.reserve);
    "cars/hardware":
        device.vehicle_output_kw "Chargers together, 0 if none" "kW" |i| Some(i.vehicle_kw);
        device.vehicle_each_kw "Each car, when there are two" "kW" |_| None;
    "solar/hardware":
        device.solar_kw "Solar size, 0 if none" "kW" |i| Some(i.solar_kw);
};

/// What a setting in words may be, with what the page calls it. The first is the default.
fn choices(key: &str) -> &'static [(&'static str, &'static str)] {
    match key {
        "control_loop" => &[("device", "on the device"), ("remote", "remotely")],
        "watchdog_reset_by" => &[("any", "any read"), ("change", "only a new value")],
        _ => &[],
    }
}

/// A new value for a setting, as the page gives it.
#[derive(Clone, Debug, Deserialize)]
#[serde(untagged)]
pub enum NewValue {
    Number(f64),
    Word(String),
}

impl NewValue {
    fn for_setting(&self, s: &Setting) -> Told<Toml> {
        let words = choices(s.key);
        match self {
            NewValue::Number(v) if words.is_empty() => Ok(number(*v)),
            NewValue::Word(w) if words.iter().any(|(n, _)| n == w) => Ok(Toml::String(w.clone())),
            _ => Err(format!("{}.{} cannot be set to that", s.section, s.key)),
        }
    }
}

/// The site's supply, and the load and solar on it that nothing controls. From these the page works out
/// the limits for this device, as the site limits half of Flux Edge would.
#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Supply {
    /// The most the site may import and export: MIC and MEC.
    pub import_kw: f64,
    pub export_kw: f64,
    pub load_kw: f64,
    pub load_max_kw: f64,
    pub solar_kw: f64,
    pub solar_max_kw: f64,
}

/// Kept clear of the agreed limits.
const MARGIN: f64 = 0.98;
/// kW per amp at 230 V, with the power factor and the most loaded phase of the virtual hardware.
const KW_PER_A: f64 = 0.69 * 0.99 / 1.01;

impl Supply {
    const START: Supply = Supply {
        import_kw: 150.0,
        export_kw: 0.0,
        load_kw: 10.0,
        load_max_kw: 27.0,
        solar_kw: 0.0,
        solar_max_kw: 30.0,
    };

    fn check(&self) -> Told<()> {
        in_range(self.import_kw, "the import limit")?;
        in_range(self.export_kw, "the export limit")?;
        for (now, most, what) in
            [(self.load_kw, self.load_max_kw, "load"), (self.solar_kw, self.solar_max_kw, "solar")]
        {
            in_range(now, &format!("the uncontrolled {what}"))?;
            in_range(most, &format!("the most uncontrolled {what}"))?;
            if now > most {
                return Err(format!("the uncontrolled {what} cannot be above its most"));
            }
        }
        Ok(())
    }

    /// What the uncontrolled part of the site takes, or gives if it is below zero.
    fn uncontrolled(&self) -> f64 {
        self.load_kw - self.solar_kw
    }

    /// What this device may import and export now, kW.
    fn allows(&self) -> (f64, f64) {
        let rest = self.uncontrolled();
        ((self.import_kw * MARGIN - rest).max(0.0), (self.export_kw * MARGIN + rest).max(0.0))
    }

    /// The same in amps per phase, rounded down to what a register holds.
    fn amps(&self) -> (f64, f64) {
        let a = |kw: f64| ((kw / KW_PER_A * 10.0).floor() / 10.0).min(6553.4);
        let (import, export) = self.allows();
        (a(import), a(export))
    }

    /// Why the limits used when contact is lost are not safe here, if they are not. Nobody is then
    /// watching the rest of the site, so it must be taken at its worst: all of its load and none of
    /// its solar for import, and the other way round for export.
    fn unsafe_when_lost(&self, i: &Identity) -> Option<String> {
        let import = (i.reduced_import_a.min(i.max_import_a) * KW_PER_A).min(i.import_kw);
        let export = (i.reduced_export_a * KW_PER_A).min(i.export_kw);
        if import > 0.0 && import + self.load_max_kw > self.import_kw * MARGIN {
            Some(format!(
                "If contact is lost, this device's {import:.0} kW and {:.0} kW of uncontrolled load \
                 could pass the import limit. Lower \"Then import up to\".",
                self.load_max_kw
            ))
        } else if export > 0.0 && export + self.solar_max_kw > self.export_kw * MARGIN {
            Some(format!(
                "If contact is lost, this device's {export:.0} kW and {:.0} kW of uncontrolled solar \
                 could pass the export limit. Lower \"Then export up to\".",
                self.solar_max_kw
            ))
        } else {
            None
        }
    }
}

/// A fluxnode started by this program, on a working copy of the settings.
struct Daemon {
    program: PathBuf,
    dir: PathBuf,
    /// The settings as given, with the page's changes. Never written over the original file.
    settings: Table,
    /// The hardware file the ratings came from.
    hardware: Option<String>,
    child: Child,
    guard: Option<Child>,
}

impl Daemon {
    fn start(settings: Table, hardware: Option<String>) -> Told<Daemon> {
        let program = std::env::current_exe()
            .map_err(|e| e.to_string())?
            .with_file_name(format!("fluxnode{}", std::env::consts::EXE_SUFFIX));
        if !program.exists() {
            return Err(format!(
                "fluxnode is not beside this program, in {}. Build both with: cargo build",
                program.parent().unwrap_or(Path::new(".")).display()
            ));
        }
        let dir = std::env::temp_dir().join(format!("vflux-ui-{}", std::process::id()));
        fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        write_working_copy(&dir.join("fluxnode.toml"), &settings)?;
        check(&program, &dir.join("fluxnode.toml"))?;
        let (child, guard) = spawn(&program, &dir)?;
        Ok(Daemon { program, dir, settings, hardware, child, guard })
    }

    fn stop(&mut self) {
        // The guard first, so that it can never act on a process number used again.
        if let Some(mut g) = self.guard.take() {
            let _ = g.kill();
            let _ = g.wait();
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }

    /// Judges the ratings in a hardware file, whatever the site's own settings.
    fn check_device(&self, device: &Table) -> Told<()> {
        let mut t: Table = "[site]\nramp_up_a_per_s = 1\ngrid_trip_input = \"none\"\n\
                            response_target_s = 6000\n[control]\nreserve_kwh = 0"
            .parse()
            .expect("written above");
        if let Some(e) = device.get("minimum_energy_kwh") {
            set(&mut t, "control", "reserve_kwh", Some(e.clone()));
        }
        t.insert("device".into(), Toml::Table(device.clone()));
        let file = self.dir.join("hardware.toml");
        write_working_copy(&file, &t)?;
        // The reason is on the last line. Any line before it is about this working copy.
        check(&self.program, &file).map_err(|e| e.lines().last().unwrap_or("").to_owned())
    }

    fn log(&self) -> Vec<String> {
        let text = fs::read(self.dir.join("fluxnode.log")).unwrap_or_default();
        let tail = String::from_utf8_lossy(&text[text.len().saturating_sub(4096)..]).into_owned();
        let lines: Vec<&str> = tail.lines().collect();
        lines[lines.len().saturating_sub(8)..].iter().map(|l| (*l).to_owned()).collect()
    }
}

impl Drop for Daemon {
    fn drop(&mut self) {
        self.stop();
        let _ = fs::remove_dir_all(&self.dir);
    }
}

/// The working copy only listens on this machine, and keeps its saved state beside it.
fn write_working_copy(path: &Path, settings: &Table) -> Told<()> {
    let mut t = settings.clone();
    set(&mut t, "modbus", "listen_address", Some(Toml::String("127.0.0.1".into())));
    set(&mut t, "storage", "path", Some(Toml::String("vflux-ui-state.toml".into())));
    let text = toml::to_string(&t).map_err(|e| e.to_string())?;
    fs::write(path, text).map_err(|e| format!("{}: {e}", path.display()))
}

/// fluxnode itself decides whether settings are valid.
fn check(program: &Path, file: &Path) -> Told<()> {
    let out = Command::new(program)
        .args(["--check", "--config"])
        .arg(file)
        .output()
        .map_err(|e| format!("{}: {e}", program.display()))?;
    if out.status.success() {
        return Ok(());
    }
    let why = String::from_utf8_lossy(&out.stderr);
    Err(why.trim().trim_start_matches("fluxnode: ").to_owned())
}

fn spawn(program: &Path, dir: &Path) -> Told<(Child, Option<Child>)> {
    let log = File::create(dir.join("fluxnode.log")).map_err(|e| e.to_string())?;
    let child = Command::new(program)
        .arg("--config")
        .arg(dir.join("fluxnode.toml"))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(log)
        .spawn()
        .map_err(|e| format!("{}: {e}", program.display()))?;
    let guard = guard(child.id());
    Ok((child, guard))
}

/// Stops fluxnode if this program ends in any way, even if it is killed: its end of the pipe closes,
/// and the waiting shell goes on to the next command.
#[cfg(unix)]
fn guard(pid: u32) -> Option<Child> {
    use std::os::unix::process::CommandExt;
    Command::new("/bin/sh")
        .args(["-c", "read _; kill \"$0\"", &pid.to_string()])
        .process_group(0)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .ok()
}

/// The same with Windows' own shell: `set /p` waits for a line, or for the pipe to close.
#[cfg(windows)]
fn guard(pid: u32) -> Option<Child> {
    use std::os::windows::process::CommandExt;
    const NEW_PROCESS_GROUP: u32 = 0x0200;
    const NO_WINDOW: u32 = 0x0800_0000;
    Command::new("cmd.exe")
        .raw_arg(format!("/d /c \"set /p _= & taskkill /f /pid {pid}\""))
        .creation_flags(NEW_PROCESS_GROUP | NO_WINDOW)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .ok()
}

#[cfg(not(any(unix, windows)))]
fn guard(_: u32) -> Option<Child> {
    None
}

fn get(t: &Table, section: &str, key: &str) -> Option<f64> {
    let v = t.get(section)?.get(key)?;
    v.as_float().or_else(|| v.as_integer().map(|i| i as f64))
}

fn set(t: &mut Table, section: &str, key: &str, value: Option<Toml>) {
    let s = t.entry(section).or_insert_with(|| Toml::Table(Table::new()));
    if let Toml::Table(s) = s {
        match value {
            Some(v) => s.insert(key.into(), v),
            None => s.remove(key),
        };
    }
}

fn number(v: f64) -> Toml {
    if v.fract() == 0.0 {
        Toml::Integer(v as i64)
    } else {
        Toml::Float(v)
    }
}

/// The command this program repeats, as Flux would.
struct Flux {
    on: bool,
    command: Order,
    sequence: Option<u16>,
    sent: Instant,
    /// Another client has sent a command since, so this program stopped repeating its own.
    taken_over: bool,
}

struct Inner {
    at: String,
    unit_id: u8,
    asked_view_only: bool,
    device: Option<Device>,
    identity: Option<Identity>,
    daemon: Option<Daemon>,
    flux: Flux,
    site: Option<SiteController>,
    supply: Supply,
    /// The link between site and device is cut: whether trading and the site limits were being sent before.
    cut: Option<(bool, bool)>,
    /// The virtual node is acting out a hung control loop, so its live values stand still.
    hung: bool,
    site_stopped: Instant,
    vendors: Vendors,
}

pub struct Session {
    inner: Mutex<Inner>,
    shown: Mutex<Value>,
}

/// How to reach the node.
pub enum Target {
    /// Only join a node that is already running.
    Join(String),
    /// Start a fluxnode on these settings, unless one is already running at their address. The name is
    /// of the hardware they came from.
    Start(Table, Option<String>),
}

impl Session {
    pub fn open(
        target: Target,
        unit_id: u8,
        view_only: bool,
        vendors: Vendors,
    ) -> Told<Arc<Session>> {
        let (at, unit_id, settings) = match target {
            Target::Join(at) => (at, unit_id, None),
            Target::Start(t, name) => {
                let adapter = t.get("hardware").and_then(|h| h.get("adapter")?.as_str());
                if adapter.is_some_and(|a| a != "simulator") {
                    return Err("this page starts fluxnode with virtual hardware only. \
                                Start fluxnode yourself, then use --at"
                        .into());
                }
                let port = get(&t, "modbus", "port").unwrap_or(1502.0);
                let id = get(&t, "modbus", "unit_id").unwrap_or(1.0);
                (format!("127.0.0.1:{port}"), id as u8, Some((t, name)))
            }
        };
        let running = Device::connect(&at, unit_id);
        let daemon = match (running, settings) {
            (Ok(_), _) => None,
            (Err(_), Some((t, name))) => Some(Daemon::start(t, name)?),
            (Err(e), None) => return Err(format!("no node at {at}: {e}")),
        };
        let mut inner = Inner {
            at,
            unit_id,
            asked_view_only: view_only,
            device: None,
            identity: None,
            daemon,
            flux: Flux {
                on: false,
                command: Order {
                    mode: Mode::MatchSolar,
                    import: Limit::Unlimited,
                    export: Limit::Unlimited,
                    charge: Limit::Unlimited,
                    discharge: Limit::Unlimited,
                    stop: None,
                },
                sequence: None,
                sent: Instant::now(),
                taken_over: false,
            },
            site: None,
            supply: Supply::START,
            cut: None,
            hung: false,
            site_stopped: Instant::now(),
            vendors,
        };
        inner.reach()?;
        inner.look_for_hardware();
        if let Some(d) = inner.daemon.as_mut().filter(|d| d.hardware.is_none()) {
            let device = d.settings.get("device").and_then(Toml::as_table);
            d.hardware = device.and_then(|u| inner.vendors.named(u));
        }
        // On its own fluxnode the page is ready to use at once. On another's, it sends nothing until
        // someone asks it to.
        if inner.daemon.is_some() && !inner.view_only() {
            inner.send()?;
            inner.site_on()?;
        }
        let session =
            Arc::new(Session { shown: Mutex::new(Value::Null), inner: Mutex::new(inner) });
        session.look();
        let s = session.clone();
        std::thread::spawn(move || loop {
            std::thread::sleep(Duration::from_millis(500));
            s.look();
        });
        Ok(session)
    }

    /// The state for the page. However many pages are open, the node is read twice a second.
    pub fn state(&self) -> Value {
        self.shown.lock().unwrap().clone()
    }

    /// Every block as it is on the wire, for the page that explains the registers. It only reads.
    pub fn registers(&self) -> Value {
        const BLOCKS: [(u16, u16); 6] =
            [map::IDENTITY, map::COMMAND, map::RESULT, map::SITE, map::CLEAR, map::LIVE];
        let mut i = self.inner.lock().unwrap();
        let simulator = i.simulator();
        let read = i.with(|u| {
            BLOCKS
                .into_iter()
                .chain(simulator.then_some(map::SIMULATOR))
                .map(|(start, count)| Ok((start, u.modbus.read(start, count)?)))
                .collect::<Result<Vec<_>>>()
        });
        json!({ "at": i.at, "simulator": simulator, "blocks": read.ok() })
    }

    fn look(&self) {
        let state = self.inner.lock().unwrap().look();
        *self.shown.lock().unwrap() = state;
    }

    pub fn describe(&self) -> String {
        let i = self.inner.lock().unwrap();
        match (&i.daemon, i.view_only()) {
            (Some(_), _) => format!("started fluxnode with virtual hardware at {}", i.at),
            (None, false) => format!("joined the node already running at {}", i.at),
            (None, true) => format!("joined the node at {}, view only", i.at),
        }
    }

    /// Runs `f` unless the page may only look, then refreshes what the page sees.
    fn act(&self, f: impl FnOnce(&mut Inner) -> Told<()>) -> Told<()> {
        let result = {
            let mut i = self.inner.lock().unwrap();
            if i.view_only() {
                return Err("this page is view only".into());
            }
            f(&mut i)
        };
        self.look();
        result
    }

    fn drive(&self, f: impl FnOnce(&mut Device) -> Result<()>) -> Told<()> {
        self.act(|i| i.with(f))
    }

    pub fn command(&self, o: Order) -> Told<()> {
        let limits = [
            (o.import, "import limit"),
            (o.export, "export limit"),
            (o.charge, "charge limit"),
            (o.discharge, "discharge limit"),
        ];
        for (l, what) in limits {
            if let Limit::Kw(v) = l {
                in_range(v, what)?;
            }
        }
        if let Some(v) = o.stop {
            in_range(v, "stop energy")?;
        }
        self.act(|i| {
            i.joined()?;
            i.flux.command = o;
            i.send()
        })
    }

    /// Repeats the last command, or goes quiet as if contact with Flux were lost.
    pub fn flux(&self, on: bool) -> Told<()> {
        self.act(|i| {
            if on {
                i.joined()?;
                i.send()
            } else {
                i.flux.on = false;
                Ok(())
            }
        })
    }

    pub fn site(&self, on: bool, supply: Supply) -> Told<()> {
        supply.check()?;
        self.act(|i| {
            if on {
                i.joined()?;
            }
            i.supply = supply;
            match (&i.site, on) {
                (Some(s), true) => {
                    let (import, export) = supply.amps();
                    s.set_import_amps(import);
                    s.set_export_amps(export);
                }
                (None, true) => i.site_on()?,
                (_, false) => i.site_off(),
            }
            Ok(())
        })
    }

    /// Cuts the link between the site and the device, or joins it again. Which messages that stops
    /// depends on where the control loop runs.
    pub fn link(&self, on: bool) -> Told<()> {
        self.act(|i| {
            if i.loop_remote()? {
                let now = i.with(Device::sim)?.failures;
                let bit = failures::HARDWARE_SILENT;
                return i.with(|u| u.fail(if on { now & !bit } else { now | bit }));
            }
            match (on, i.cut) {
                (false, None) => {
                    i.cut = Some((i.flux.on, i.site.is_some()));
                    i.flux.on = false;
                    i.site_off();
                }
                (true, Some(_)) => i.join()?,
                _ => {}
            }
            Ok(())
        })
    }

    pub fn car_arrives(&self, c: Connector, kw: f64, kwh: Option<f64>) -> Told<()> {
        if in_range(kw, "car power")? < 0.1 {
            return Err("a car must want more than zero kW".into());
        }
        if let Some(e) = kwh {
            in_range(e, "car energy")?;
        }
        self.drive(|u| u.car_arrives(c, kw, kwh))
    }

    pub fn car_leaves(&self, c: Connector) -> Told<()> {
        self.drive(|u| u.car_leaves(c))
    }

    pub fn sun(&self, kw: f64) -> Told<()> {
        in_range(kw, "sun")?;
        self.drive(|u| u.sun(kw))
    }

    pub fn battery_level(&self, kwh: f64) -> Told<()> {
        in_range(kwh, "battery level")?;
        self.drive(|u| u.battery_level(kwh))
    }

    pub fn fail(&self, names: &[String]) -> Told<()> {
        let mut bits = 0;
        for n in names {
            let found = failures::NAMES.iter().find(|(name, _)| name == n);
            bits |= found.ok_or(format!("unknown failure {n}"))?.1;
        }
        self.drive(|u| u.fail(bits))
    }

    pub fn clear_faults(&self) -> Told<()> {
        self.drive(Device::clear_faults)
    }

    /// Changes hardware, settings or both, and restarts fluxnode. Settings that fluxnode refuses change
    /// nothing.
    pub fn change_settings(
        &self,
        hardware: Option<&str>,
        changes: &BTreeMap<String, Option<NewValue>>,
    ) -> Told<()> {
        self.act(|i| {
            if i.daemon.is_none() {
                return Err(
                    "this page did not start fluxnode, so it cannot change its settings".into()
                );
            }
            if let Some(s) = self.shown.lock().unwrap().as_object_mut() {
                s.insert("restarting".into(), true.into());
            }
            i.restart(hardware, changes)
        })
    }

    /// The device in use, as a hardware file.
    pub fn hardware_file(&self) -> Option<String> {
        let i = self.inner.lock().unwrap();
        let d = i.daemon.as_ref()?;
        let mut t = Table::new();
        let about = match &d.hardware {
            Some(n) => format!("Saved from the test page. It began as {n}"),
            None => "Saved from the test page".into(),
        };
        t.insert("description".into(), Toml::String(about));
        t.insert("device".into(), d.settings.get("device")?.clone());
        let text = toml::to_string(&t).ok()?;
        Some(format!("# Rename this file and put it in the vendors folder.\n\n{text}"))
    }

    /// The settings in use, as a file for fluxnode.
    pub fn settings_file(&self) -> Option<String> {
        let i = self.inner.lock().unwrap();
        let text = toml::to_string(&i.daemon.as_ref()?.settings).ok()?;
        Some(format!("# Settings for fluxnode, saved from the test page.\n\n{text}"))
    }
}

impl Inner {
    fn view_only(&self) -> bool {
        // Real hardware is never driven from this page.
        self.asked_view_only || !self.simulator()
    }

    fn simulator(&self) -> bool {
        self.identity.as_ref().is_some_and(|i| i.features & features::SIMULATOR != 0)
    }

    fn connect(&mut self) -> Result<()> {
        let mut u = Device::connect(&self.at, self.unit_id)?;
        self.identity = Some(u.identity()?);
        self.device = Some(u);
        Ok(())
    }

    /// Waits for a fluxnode that has just been started.
    fn reach(&mut self) -> Told<()> {
        let started = Instant::now();
        loop {
            let e = match self.connect() {
                Ok(()) => return Ok(()),
                Err(e) => e,
            };
            let ended =
                self.daemon.as_mut().is_some_and(|d| matches!(d.child.try_wait(), Ok(Some(_))));
            if ended {
                let log = self.daemon.as_ref().map(Daemon::log).unwrap_or_default();
                return Err(format!("fluxnode stopped: {}", log.join(" ")));
            }
            if started.elapsed() > Duration::from_secs(5) {
                return Err(format!("no node at {}: {e}", self.at));
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    fn with<T>(&mut self, f: impl FnOnce(&mut Device) -> Result<T>) -> Told<T> {
        if self.device.is_none() {
            self.connect().map_err(|e| format!("no node at {}: {e}", self.at))?;
        }
        let result = f(self.device.as_mut().expect("just connected"));
        if matches!(result, Err(fluxnode_modbus::client::Error::Io(_))) {
            self.device = None;
        }
        result.map_err(|e| e.to_string())
    }

    fn send(&mut self) -> Told<()> {
        let order = self.flux.command;
        let n = self.with(|u| u.order(&order))?;
        self.flux = Flux {
            on: true,
            sequence: Some(n),
            sent: Instant::now(),
            taken_over: false,
            ..self.flux
        };
        Ok(())
    }

    fn site_off(&mut self) {
        if self.site.take().is_some() {
            self.site_stopped = Instant::now();
        }
    }

    fn loop_remote(&mut self) -> Told<bool> {
        Ok(self.with(Device::sim)?.truth.loop_remote)
    }

    /// Refuses to send anything while the link is cut.
    fn joined(&self) -> Told<()> {
        match self.cut {
            Some(_) => {
                Err("the link is cut, so nothing reaches the device. Join it again first".into())
            }
            None => Ok(()),
        }
    }

    /// Joins a cut link, and goes on sending what was being sent before.
    fn join(&mut self) -> Told<()> {
        let Some((flux, site)) = self.cut.take() else { return Ok(()) };
        if site && self.site.is_none() {
            self.site_on()?;
        }
        if flux {
            self.send()?;
        }
        Ok(())
    }

    fn site_on(&mut self) -> Told<()> {
        if self.other_site_controller()? {
            return Err("another client is already acting as the site controller".into());
        }
        let (import, export) = self.supply.amps();
        let s = SiteController::start(&self.at, self.unit_id, import, export)
            .map_err(|e| format!("cannot start the site controller: {e}"))?;
        self.site = Some(s);
        Ok(())
    }

    /// Whether the site signal is being kept up by someone else.
    fn other_site_controller(&mut self) -> Told<bool> {
        let since = self.with(Device::live)?.since_site;
        Ok(self.site.is_none()
            && !self.hung
            && since < 2
            && self.site_stopped.elapsed().as_secs() > 4)
    }

    /// Often enough that one lost message does not start the fallback.
    fn repeat_every(&self) -> f64 {
        self.identity
            .clone()
            .map_or(10.0, |i| (i.or_normal_times().command_timeout_s / 3.0).clamp(1.0, 60.0))
    }

    /// Reads the node, repeats the command if it is due, and describes both.
    fn look(&mut self) -> Value {
        self.look_for_hardware();
        let simulator = self.simulator();
        let read = self.with(|u| {
            let sim = if simulator { Some(u.sim()?) } else { None };
            Ok((u.live()?, u.accepted()?, sim))
        });
        let mut problem = None;
        let seen = match read {
            Ok(x) => Some(x),
            Err(e) => {
                problem = Some(e);
                None
            }
        };
        if let Some((_, accepted, _)) = &seen {
            if self.flux.on && self.flux.sequence != Some(accepted.sequence) {
                self.flux.on = false;
                self.flux.taken_over = true;
            }
        }
        self.hung = seen
            .as_ref()
            .and_then(|(_, _, sim)| sim.as_ref())
            .is_some_and(|s| s.failures & failures::NODE_HUNG != 0);
        if self.flux.on && self.flux.sent.elapsed().as_secs_f64() >= self.repeat_every() {
            problem = self.send().err().or(problem);
        }
        let other_site = seen.as_ref().is_some_and(|(l, _, _)| {
            self.site.is_none()
                && !self.hung
                && l.since_site < 2
                && self.site_stopped.elapsed().as_secs() > 4
        });

        let (may_import, may_export) = self.supply.allows();
        let (import_amps, export_amps) = self.supply.amps();
        let mut state = json!({
            "connected": seen.is_some(),
            "problem": problem,
            "restarting": false,
            "at": self.at,
            "own": self.daemon.is_some(),
            "view_only": self.view_only(),
            "simulator": simulator,
            "flux": {
                "on": self.flux.on,
                "taken_over": self.flux.taken_over,
                "every_s": self.repeat_every(),
            },
            "cut": self.cut.is_some(),
            "site": {
                "on": self.site.is_some(), "other": other_site,
                "import_kw": self.supply.import_kw, "export_kw": self.supply.export_kw,
                "load_kw": self.supply.load_kw, "load_max_kw": self.supply.load_max_kw,
                "solar_kw": self.supply.solar_kw, "solar_max_kw": self.supply.solar_max_kw,
                "uncontrolled_kw": self.supply.uncontrolled(),
                "may_import_kw": may_import, "may_export_kw": may_export,
                "import_amps": import_amps, "export_amps": export_amps,
                "warning": self.identity.as_ref().and_then(|i| self.supply.unsafe_when_lost(i)),
            },
            "log": self.daemon.as_ref().map(Daemon::log),
            "settings": self.settings(),
            "hardware": self.hardware(),
        });
        let s = state.as_object_mut().expect("an object");
        if let Some(i) = &self.identity {
            s.insert(
                "identity".into(),
                json!({
                    "software": i.software(), "checksum": i.checksum(),
                    "capacity": i.capacity, "reserve": i.reserve, "solar_kw": i.solar_kw,
                    "import_kw": i.import_kw, "vehicle_kw": i.vehicle_kw, "export_kw": i.export_kw,
                    "each_kw": self.each_vehicle_kw().unwrap_or(i.vehicle_kw),
                    "reduced_export_a": i.reduced_export_a,
                    "max_import_a": i.max_import_a, "reduced_import_a": i.reduced_import_a,
                    "signal_timeout_s": i.signal_timeout_s, "recovery_s": i.recovery_s,
                    "command_timeout_s": i.command_timeout_s, "hold_s": i.hold_s,
                }),
            );
        }
        if let Some((l, a, sim)) = seen {
            let ago = |s: u16| (s < 65534).then_some(s);
            let control = ["starting", "following", "offline"].get(usize::from(l.control));
            let site = ["never", "healthy", "lost", "no-grid", "recovering"];
            let site = site.get(usize::from(l.site));
            let [import_by, export_by, charge_by, discharge_by] = limit_names(l.limited_by);
            s.insert(
                "live".into(),
                json!({
                    "mode": mode_name(l.mode),
                    "control": control,
                    "site": site,
                    "since_site": ago(l.since_site), "since_command": ago(l.since_command),
                    "faults": if l.faults == 0 { None } else { Some(fault_names(l.faults)) },
                    "import_limited_by": import_by, "export_limited_by": export_by,
                    "charge_limited_by": charge_by, "discharge_limited_by": discharge_by,
                    "export_limit": l.export_limit, "charge_limit": l.charge_limit,
                    "import_limit": l.import_limit, "site_import_limit_a": l.site_import_limit_a,
                    "discharge_limit": l.discharge_limit,
                    "available": l.available, "held_back": l.held_back,
                    "grid": l.grid, "amps": l.worst_a, "volts": l.volts,
                    "solar": l.solar, "battery": l.battery,
                    "vehicles": l.vehicles, "demand": l.demand,
                    "stored": l.stored, "own": l.own,
                    "uptime": l.uptime,
                }),
            );
            s.insert(
                "command".into(),
                json!({
                    "mode": mode_name(a.mode), "import": a.import, "export": a.export,
                    "charge": a.charge, "discharge": a.discharge, "stop": a.stop, "sequence": a.sequence,
                }),
            );
            if let Some(sim) = sim {
                let car = |c: (f64, Option<f64>)| json!({ "kw": c.0, "kwh": c.1 });
                let on = failures::NAMES.iter().filter(|(_, b)| sim.failures & b != 0);
                s.insert(
                    "sim".into(),
                    json!({
                        "cars": [car(sim.cars[0]), car(sim.cars[1])], "sun": sim.sun, "stored": sim.stored,
                        "failures": on.map(|(n, _)| *n).collect::<Vec<_>>(),
                        "loop_remote": sim.truth.loop_remote,
                        "since_contact": sim.truth.since_contact_s, "stopped": sim.truth.stopped,
                        "grid": sim.truth.grid, "battery": sim.truth.battery,
                        "solar": sim.truth.solar, "vehicles": sim.truth.vehicles, "each_vehicle": sim.truth.each_vehicle,
                    }),
                );
            }
        }
        state
    }

    /// The most each vehicle can have while two are charging, where the page knows it.
    fn each_vehicle_kw(&self) -> Option<f64> {
        get(&self.daemon.as_ref()?.settings, "device", "vehicle_each_kw")
    }

    /// Notices hardware files that were added, changed or taken away.
    fn look_for_hardware(&mut self) {
        if let Some(d) = &self.daemon {
            self.vendors.refresh(|device| d.check_device(device));
        }
    }

    /// The hardware in use and what else there is to choose from.
    fn hardware(&self) -> Value {
        let Some(d) = &self.daemon else { return Value::Null };
        let device = d.settings.get("device").and_then(Toml::as_table);
        let file = d.hardware.as_ref().and_then(|n| self.vendors.device(n).ok());
        let list = self.vendors.list().map(|(name, h)| {
            json!({
                "name": name, "description": h.description,
                "error": h.device.as_ref().err(), "device": h.device.as_ref().ok(),
            })
        });
        json!({
            "name": d.hardware,
            "changed": !device.zip(file.as_ref()).is_some_and(|(a, b)| hardware::same(a, b)),
            "folder": self.vendors.folder(),
            "list": list.collect::<Vec<_>>(),
        })
    }

    /// Each setting's value in the file, and what the node reports is in use.
    fn settings(&self) -> Value {
        let file = self.daemon.as_ref().map(|d| &d.settings);
        SETTINGS
            .iter()
            .map(|s| {
                json!({
                    "name": format!("{}.{}", s.section, s.key),
                    "label": s.label, "unit": s.unit, "group": s.group,
                    "value": file.and_then(|t| t.get(s.section)?.get(s.key)),
                    "choices": choices(s.key),
                    "in_use": self.identity.as_ref().and_then(s.reported),
                })
            })
            .collect()
    }

    fn restart(
        &mut self,
        name: Option<&str>,
        changes: &BTreeMap<String, Option<NewValue>>,
    ) -> Told<()> {
        self.look_for_hardware();
        let d = self.daemon.as_mut().ok_or("no fluxnode to restart")?;
        let mut new = d.settings.clone();
        if let Some(n) = name {
            hardware::fit(&mut new, self.vendors.device(n)?);
        }
        for (name, value) in changes {
            let s = SETTINGS
                .iter()
                .find(|s| name.split_once('.') == Some((s.section, s.key)))
                .ok_or(format!("the page cannot change {name}"))?;
            let value = value.as_ref().map(|v| v.for_setting(s)).transpose()?;
            set(&mut new, s.section, s.key, value);
        }
        // The page puts the battery level back itself, so the level to start at need only be valid.
        hardware::fit_start(&mut new);
        let candidate = d.dir.join("candidate.toml");
        write_working_copy(&candidate, &new)?;
        check(&d.program, &candidate)?;

        let before = self.with(Device::sim).ok();
        let capacity = self.identity.as_ref().map_or(0.0, |i| i.capacity);
        let d = self.daemon.as_mut().expect("checked above");
        let old = std::mem::replace(&mut d.settings, new);
        self.device = None;
        if let Err(e) = self.start_again() {
            // fallback: go back to the settings that worked, so that the page still has a node.
            self.daemon.as_mut().expect("checked above").settings = old;
            self.start_again()?;
            self.put_back(before);
            return Err(format!("{e}. The old settings are back"));
        }
        let id = self.identity.as_ref().expect("just connected");
        // Other hardware keeps the level as a share of its battery, not as an amount of energy.
        let scale = match name {
            Some(_) if capacity > 0.0 => id.capacity / capacity,
            _ => 1.0,
        };
        // A restart cures a hung control loop. Another device also starts with its link joined.
        let mended =
            failures::NODE_HUNG | if name.is_some() { failures::HARDWARE_SILENT } else { 0 };
        self.put_back(before.map(|s| SimState {
            stored: s.stored * scale,
            failures: s.failures & !mended,
            ..s
        }));
        if let Some(n) = name {
            self.daemon.as_mut().expect("checked above").hardware = Some(n.to_owned());
        }
        if self.flux.on {
            self.send()?;
        }
        if name.is_some() {
            self.join()?;
        }
        Ok(())
    }

    fn start_again(&mut self) -> Told<()> {
        let d = self.daemon.as_mut().expect("only called with one");
        d.stop();
        write_working_copy(&d.dir.join("fluxnode.toml"), &d.settings)?;
        (d.child, d.guard) = spawn(&d.program, &d.dir)?;
        self.reach()
    }

    /// The virtual hardware starts afresh with fluxnode. Puts cars, sun, battery and failures back.
    fn put_back(&mut self, before: Option<SimState>) {
        let Some(s) = before else { return };
        let capacity = self.identity.as_ref().map_or(0.0, |i| i.capacity);
        let _ = self.with(|u| {
            u.battery_level(s.stored.min(capacity))?;
            u.sun(s.sun)?;
            for (c, (kw, kwh)) in [Connector::A, Connector::B].into_iter().zip(s.cars) {
                if kw > 0.0 {
                    u.car_arrives(c, kw, kwh)?;
                }
            }
            u.fail(s.failures)
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_device_may_have_what_the_rest_of_the_site_leaves() {
        let s = Supply::START;
        assert_eq!(s.allows(), (137.0, 10.0));
        assert_eq!(s.amps().0, 202.5);
        // More than the supply is already in use: nothing is left, and never less than nothing.
        let full = Supply { load_kw: 200.0, load_max_kw: 200.0, ..s };
        assert_eq!(full.amps().0, 0.0);
        // Uncontrolled solar leaves more to import, and less room to export.
        let sunny = Supply { solar_kw: 30.0, export_kw: 50.0, ..s };
        assert_eq!(sunny.allows(), (167.0, 29.0));
        assert_eq!(Supply { solar_kw: 30.0, ..s }.allows().1, 0.0);
        assert!(Supply { load_kw: 30.0, ..s }.check().is_err());
        assert!(Supply { solar_kw: 31.0, ..s }.check().is_err());
        assert!(Supply { import_kw: -1.0, ..s }.check().is_err());
        assert!(Supply { export_kw: f64::NAN, ..s }.check().is_err());
    }

    #[test]
    fn every_setting_in_words_has_its_choices() {
        let find = |key: &str| SETTINGS.iter().find(|s| s.key == key).unwrap();
        let word = |w: &str| NewValue::Word(w.into());
        assert!(word("remote").for_setting(find("control_loop")).is_ok());
        assert!(word("cloud").for_setting(find("control_loop")).is_err());
        assert!(NewValue::Number(3.0).for_setting(find("control_loop")).is_err());
        assert!(word("remote").for_setting(find("watchdog_s")).is_err());
        assert!(NewValue::Number(3.0).for_setting(find("watchdog_s")).is_ok());
    }
}
