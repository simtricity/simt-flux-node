//! The settings file (SPEC section 10).

use fluxnode_core::Settings;
use serde::Deserialize;
use std::net::IpAddr;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    #[serde(default)]
    pub modbus: Modbus,
    #[serde(default)]
    pub storage: Storage,
    pub site: Site,
    pub control: Control,
    pub device: Device,
    #[serde(default)]
    pub hardware: Hardware,
    #[serde(default)]
    pub simulator: Simulator,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Modbus {
    pub listen_address: IpAddr,
    pub port: u16,
    pub unit_id: u8,
    pub max_connections: usize,
    pub idle_timeout_s: u64,
}

impl Default for Modbus {
    fn default() -> Self {
        Modbus {
            listen_address: IpAddr::from([127, 0, 0, 1]),
            port: 1502,
            unit_id: 1,
            max_connections: 8,
            idle_timeout_s: 30,
        }
    }
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Storage {
    /// Relative to the settings file.
    pub path: PathBuf,
}

impl Default for Storage {
    fn default() -> Self {
        Storage { path: "fluxnode-state.toml".into() }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum TripInput {
    None,
    GridConverter,
    WholeDevice,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Site {
    #[serde(default)]
    pub max_import_a: f64,
    #[serde(default)]
    pub reduced_import_limit_a: f64,
    #[serde(default)]
    pub reduced_export_limit_a: f64,
    #[serde(default = "d4")]
    pub signal_timeout_s: f64,
    #[serde(default = "d3600")]
    pub reduced_limit_hold_s: f64,
    #[serde(default = "d60")]
    pub recovery_s: f64,
    pub ramp_up_a_per_s: f64,
    #[serde(default = "d10")]
    pub response_target_s: f64,
    pub grid_trip_input: TripInput,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Control {
    #[serde(default = "d900")]
    pub command_timeout_s: f64,
    pub reserve_kwh: f64,
    pub reserve_margin_kwh: Option<f64>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Device {
    pub capacity_kwh: f64,
    pub minimum_energy_kwh: f64,
    pub grid_import_kw: f64,
    /// Zero: the device cannot export.
    #[serde(default)]
    pub grid_export_kw: f64,
    pub battery_converter_kw: f64,
    pub battery_charge_kw: f64,
    pub battery_discharge_kw: f64,
    /// Zero: no chargers.
    pub vehicle_output_kw: f64,
    /// Most one vehicle can have while two are charging. No limit of its own if not given.
    pub vehicle_each_kw: Option<f64>,
    #[serde(default = "d3")]
    pub grid_response_s: f64,
    #[serde(default)]
    pub solar_kw: f64,
    #[serde(default = "yes")]
    pub solar_counts_towards_charge_limit: bool,
    #[serde(default)]
    pub control_loop: ControlLoop,
    /// The device stops by itself after this long with nothing from the node. Zero: it has no watchdog.
    #[serde(default = "d5")]
    pub watchdog_s: f64,
    #[serde(default)]
    pub watchdog_reset_by: WatchdogReset,
    /// A trip, separate from the device's controller, that stops it, usually because the watchdog is too slow. Used only
    /// with a remote control loop.
    pub trip_device_s: Option<f64>,
}

/// How the device stops itself when it hears nothing from the node.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SelfStop {
    pub control_loop: ControlLoop,
    pub after_s: f64,
    pub reset_by: WatchdogReset,
}

/// Where the one-second control loop, the node, runs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ControlLoop {
    /// On the device's own controller. It carries on if contact with the site is lost.
    #[default]
    Device,
    /// Remotely, beside the site's controller. The device only gets setpoints, so it must stop without them.
    Remote,
}

/// What keeps a device's watchdog from running out.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum WatchdogReset {
    /// Any message. A read is enough.
    #[default]
    Any,
    /// Only a new setpoint, or a heartbeat value that has changed.
    Change,
}

/// Add a line here for each new kind of hardware. See `docs/INTEGRATION.md`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Adapter {
    #[default]
    Simulator,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Hardware {
    pub adapter: Adapter,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Simulator {
    /// Stored energy at start. Half the capacity if not given.
    pub start_energy_kwh: Option<f64>,
    pub start_solar_kw: f64,
    pub own_consumption_kw: f64,
}

impl Default for Simulator {
    fn default() -> Self {
        Simulator { start_energy_kwh: None, start_solar_kw: 0.0, own_consumption_kw: 0.5 }
    }
}

fn d3() -> f64 {
    3.0
}
fn d4() -> f64 {
    4.0
}
fn d5() -> f64 {
    5.0
}
fn d10() -> f64 {
    10.0
}
fn d60() -> f64 {
    60.0
}
fn d900() -> f64 {
    900.0
}
fn d3600() -> f64 {
    3600.0
}
fn yes() -> bool {
    true
}

/// Longest time the site controller may take to find its own fault, and for a message to reach the
/// hardware (SPEC section 6, "Timing of the reduced limit").
const SITE_FAULT_S: f64 = 1.0;
const ACT_S: f64 = 1.0;
const MESSAGE_S: f64 = 0.1;
const SHORTEST_WATCHDOG_S: f64 = 2.0;

impl Config {
    pub fn load(path: &Path) -> Result<Config, String> {
        let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let mut c = Config::parse(&text)?;
        if let Some(dir) = path.parent() {
            c.storage.path = dir.join(&c.storage.path);
        }
        Ok(c)
    }

    pub fn parse(text: &str) -> Result<Config, String> {
        let c: Config = toml::from_str(text).map_err(|e| e.to_string())?;
        c.check()?;
        Ok(c)
    }

    /// Refuses settings that conflict (FN-041, FN-100).
    fn check(&self) -> Result<(), String> {
        let (s, u, k) = (&self.site, &self.device, &self.control);
        for (name, v) in self.numbers() {
            // Limits must also fit the registers that report them.
            if !v.is_finite() || !(0.0..=6553.4).contains(&v) {
                return Err(format!("{name} is {v}: it must be between 0 and 6553.4"));
            }
        }
        for (name, v) in [
            ("device.capacity_kwh", u.capacity_kwh),
            ("device.grid_import_kw", u.grid_import_kw),
            ("device.battery_converter_kw", u.battery_converter_kw),
            ("site.ramp_up_a_per_s", s.ramp_up_a_per_s),
            ("site.signal_timeout_s", s.signal_timeout_s),
            ("control.command_timeout_s", k.command_timeout_s),
        ] {
            if v == 0.0 {
                return Err(format!("{name} must be more than zero"));
            }
        }
        if s.reduced_import_limit_a > s.max_import_a {
            return Err(format!(
                "site.reduced_import_limit_a ({}) is above site.max_import_a ({})",
                s.reduced_import_limit_a, s.max_import_a
            ));
        }
        if u.grid_export_kw > u.grid_import_kw {
            return Err(format!(
                "device.grid_export_kw ({}) is above device.grid_import_kw ({})",
                u.grid_export_kw, u.grid_import_kw
            ));
        }
        if u.minimum_energy_kwh > u.capacity_kwh {
            return Err("device.minimum_energy_kwh is above device.capacity_kwh".into());
        }
        if k.reserve_kwh < u.minimum_energy_kwh || k.reserve_kwh > u.capacity_kwh {
            return Err(format!(
                "control.reserve_kwh ({}) must be from device.minimum_energy_kwh ({}) to device.capacity_kwh ({})",
                k.reserve_kwh, u.minimum_energy_kwh, u.capacity_kwh
            ));
        }
        let total = SITE_FAULT_S + s.signal_timeout_s + ACT_S + MESSAGE_S + u.grid_response_s;
        if total > s.response_target_s + 1e-9 {
            return Err(format!(
                "a lost site signal would take {total:.1} s to reduce the grid import; \
                 site.response_target_s is {}",
                s.response_target_s
            ));
        }
        let trip = u.trip_device_s.unwrap_or(0.0);
        for (name, v) in [("device.watchdog_s", u.watchdog_s), ("device.trip_device_s", trip)] {
            if v > 0.0 && v < SHORTEST_WATCHDOG_S {
                return Err(format!(
                    "{name} must be at least {SHORTEST_WATCHDOG_S}, because the node sends once a second"
                ));
            }
        }
        let after = self.self_stop().after_s;
        if after.is_infinite() {
            return Err("the device must stop by itself when it hears nothing from the node: set \
                        device.watchdog_s, or device.trip_device_s if the control loop is remote"
                .into());
        }
        let stopped = after + u.grid_response_s;
        if stopped > s.response_target_s + 1e-9 {
            return Err(format!(
                "the device would take {stopped} s to stop when it hears nothing from the node; \
                 site.response_target_s is {}. It needs a shorter device.watchdog_s, or a separate \
                 trip device and device.trip_device_s if the control loop is remote",
                s.response_target_s
            ));
        }
        if !(1..=247).contains(&self.modbus.unit_id) {
            return Err("modbus.unit_id must be from 1 to 247".into());
        }
        if self.modbus.max_connections == 0 || self.modbus.idle_timeout_s == 0 {
            return Err(
                "modbus.max_connections and modbus.idle_timeout_s must be more than zero".into()
            );
        }
        if self.simulator.start_energy_kwh.is_some_and(|e| e > u.capacity_kwh) {
            return Err("simulator.start_energy_kwh is above device.capacity_kwh".into());
        }
        Ok(())
    }

    fn numbers(&self) -> Vec<(&'static str, f64)> {
        let mut v = self.sealed_numbers();
        v.extend([
            ("control.command_timeout_s", self.control.command_timeout_s),
            ("control.reserve_kwh", self.control.reserve_kwh),
            ("control.reserve_margin_kwh", self.reserve_margin()),
            ("simulator.start_energy_kwh", self.simulator.start_energy_kwh.unwrap_or(0.0)),
            ("simulator.start_solar_kw", self.simulator.start_solar_kw),
            ("simulator.own_consumption_kw", self.simulator.own_consumption_kw),
        ]);
        v
    }

    fn sealed_numbers(&self) -> Vec<(&'static str, f64)> {
        let (s, u) = (&self.site, &self.device);
        vec![
            ("site.max_import_a", s.max_import_a),
            ("site.reduced_import_limit_a", s.reduced_import_limit_a),
            ("site.reduced_export_limit_a", s.reduced_export_limit_a),
            ("site.signal_timeout_s", s.signal_timeout_s),
            ("site.reduced_limit_hold_s", s.reduced_limit_hold_s),
            ("site.recovery_s", s.recovery_s),
            ("site.ramp_up_a_per_s", s.ramp_up_a_per_s),
            ("site.response_target_s", s.response_target_s),
            ("device.capacity_kwh", u.capacity_kwh),
            ("device.minimum_energy_kwh", u.minimum_energy_kwh),
            ("device.grid_import_kw", u.grid_import_kw),
            ("device.battery_converter_kw", u.battery_converter_kw),
            ("device.battery_charge_kw", u.battery_charge_kw),
            ("device.battery_discharge_kw", u.battery_discharge_kw),
            ("device.vehicle_output_kw", u.vehicle_output_kw),
            ("device.vehicle_each_kw", self.vehicle_each()),
            ("device.grid_export_kw", u.grid_export_kw),
            ("device.grid_response_s", u.grid_response_s),
            ("device.solar_kw", u.solar_kw),
            ("device.watchdog_s", u.watchdog_s),
            ("device.trip_device_s", u.trip_device_s.unwrap_or(0.0)),
        ]
    }

    /// The sooner of the watchdog and any trip device; never, if a device has neither.
    pub fn self_stop(&self) -> SelfStop {
        let u = &self.device;
        let trip = u.trip_device_s.filter(|_| u.control_loop == ControlLoop::Remote);
        let after_s = [u.watchdog_s, trip.unwrap_or(0.0)]
            .into_iter()
            .filter(|s| *s > 0.0)
            .fold(f64::INFINITY, f64::min);
        SelfStop { control_loop: u.control_loop, after_s, reset_by: u.watchdog_reset_by }
    }

    fn vehicle_each(&self) -> f64 {
        self.device.vehicle_each_kw.unwrap_or(self.device.vehicle_output_kw)
    }

    fn reserve_margin(&self) -> f64 {
        self.control.reserve_margin_kwh.unwrap_or(self.device.capacity_kwh * 0.01)
    }

    /// Changes whenever a sealed setting changes (FN-101). A CRC-32, not a security measure.
    pub fn checksum(&self) -> u32 {
        let mut text = String::new();
        for (name, v) in self.sealed_numbers() {
            text += &format!("{name}={v}\n");
        }
        text += &format!("site.grid_trip_input={:?}\n", self.site.grid_trip_input);
        text += &format!(
            "device.solar_counts_towards_charge_limit={}\n",
            self.device.solar_counts_towards_charge_limit
        );
        text += &format!(
            "device.control_loop={:?}\ndevice.watchdog_reset_by={:?}\n",
            self.device.control_loop, self.device.watchdog_reset_by
        );
        !text.bytes().fold(u32::MAX, |crc, b| {
            (0..8)
                .fold(crc ^ u32::from(b), |c, _| (c >> 1) ^ (0xEDB8_8320 & (c & 1).wrapping_neg()))
        })
    }

    pub fn settings(&self) -> Settings {
        let (s, u, k) = (&self.site, &self.device, &self.control);
        Settings {
            max_import_a: s.max_import_a,
            reduced_import_limit_a: s.reduced_import_limit_a,
            reduced_export_limit_a: s.reduced_export_limit_a,
            signal_timeout_s: s.signal_timeout_s,
            reduced_limit_hold_s: s.reduced_limit_hold_s,
            recovery_s: s.recovery_s,
            ramp_up_a_per_s: s.ramp_up_a_per_s,
            command_timeout_s: k.command_timeout_s,
            reserve_kwh: k.reserve_kwh,
            reserve_margin_kwh: self.reserve_margin(),
            capacity_kwh: u.capacity_kwh,
            minimum_energy_kwh: u.minimum_energy_kwh,
            grid_import_kw: u.grid_import_kw,
            grid_export_kw: u.grid_export_kw,
            battery_converter_kw: u.battery_converter_kw,
            battery_charge_kw: u.battery_charge_kw,
            battery_discharge_kw: u.battery_discharge_kw,
            vehicle_output_kw: u.vehicle_output_kw,
            vehicle_each_kw: self.vehicle_each(),
            grid_response_s: u.grid_response_s,
            solar_kw: u.solar_kw,
            solar_counts_towards_charge_limit: u.solar_counts_towards_charge_limit,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const EXAMPLE: &str = include_str!("../../../config/example.toml");
    const TEST: &str = include_str!("../../../config/test.toml");

    fn refused(from: &str, to: &str) -> String {
        assert!(EXAMPLE.contains(from), "{from}");
        Config::parse(&EXAMPLE.replacen(from, to, 1)).expect_err(to)
    }

    #[test]
    fn supplied_files_are_valid() {
        Config::parse(EXAMPLE).unwrap();
        Config::parse(TEST).unwrap();
    }

    #[test]
    fn conflicting_settings_are_refused() {
        assert!(refused("reduced_import_limit_a = 60", "reduced_import_limit_a = 161")
            .contains("max_import_a"));
        assert!(refused("reserve_kwh = 40", "reserve_kwh = 5").contains("minimum_energy"));
        assert!(refused("reserve_kwh = 40", "reserve_kwh = 201").contains("capacity"));
        assert!(refused("signal_timeout_s = 4", "signal_timeout_s = 5").contains("10.1 s"));
        assert!(refused("max_import_a = 160", "max_import_a = -1").contains("max_import_a"));
        assert!(refused("max_import_a = 160", "max_import_a = nan").contains("max_import_a"));
    }

    #[test]
    fn missing_and_unknown_settings_are_refused() {
        assert!(refused("ramp_up_a_per_s = 10", "").contains("ramp_up_a_per_s"));
        assert!(refused("capacity_kwh = 200", "capacity = 200").contains("capacity"));
        assert!(refused("capacity_kwh = 200", "capacity_kwh = 200\nexport = 50").contains("export"));
    }

    #[test]
    fn export_must_be_asked_for_and_fit_the_converter() {
        assert_eq!(Config::parse(EXAMPLE).unwrap().settings().grid_export_kw, 0.0);
        let more = "grid_export_kw = 101";
        assert!(refused("grid_export_kw = 0", more).contains("grid_import_kw"));
    }

    #[test]
    fn a_device_must_stop_itself_in_time() {
        let bare = EXAMPLE.lines().filter(|l| !l.starts_with("watchdog_s"));
        let bare = bare.collect::<Vec<_>>().join("\n");
        let on = |place: &str, extra: &str| {
            let to = format!("{extra}\ncontrol_loop = \"{place}\"");
            Config::parse(&bare.replacen("control_loop = \"device\"", &to, 1))
        };
        let with = |extra: &str| on("remote", extra);
        for place in ["device", "remote"] {
            let stop = on(place, "").unwrap().self_stop();
            assert_eq!((stop.after_s, stop.reset_by), (5.0, WatchdogReset::Any));
            assert_eq!(on(place, "watchdog_s = 4").unwrap().self_stop().after_s, 4.0);
            assert!(on(place, "watchdog_s = 0").unwrap_err().contains("must stop by itself"));
            assert!(on(place, "watchdog_s = 30").unwrap_err().contains("take 33 s"));
        }
        // A trip device is no help where the limits are kept on the device.
        assert!(on("device", "watchdog_s = 0\ntrip_device_s = 5").is_err());
        assert_eq!(with("watchdog_s = 0\ntrip_device_s = 5").unwrap().self_stop().after_s, 5.0);
        assert!(with("watchdog_s = 1").unwrap_err().contains("at least 2"));
        assert!(with("watchdog_s = 8\nwatchdog_reset_by = \"never\"").is_err());
        let c = with("watchdog_s = 30\ntrip_device_s = 5").unwrap();
        assert_eq!(c.self_stop().after_s, 5.0);
        let base = Config::parse(EXAMPLE).unwrap();
        assert_eq!(
            (base.device.control_loop, base.self_stop().after_s),
            (ControlLoop::Device, 5.0)
        );
        assert_ne!(c.checksum(), base.checksum());
        let change =
            with("watchdog_s = 30\ntrip_device_s = 5\nwatchdog_reset_by = \"change\"").unwrap();
        assert_ne!(c.checksum(), change.checksum());
    }

    #[test]
    fn unset_grid_limits_are_zero() {
        let t = EXAMPLE.replacen("max_import_a = 160", "", 1).replacen(
            "reduced_import_limit_a = 60",
            "",
            1,
        );
        let c = Config::parse(&t).unwrap();
        assert_eq!((c.site.max_import_a, c.site.reduced_import_limit_a), (0.0, 0.0));
    }

    #[test]
    fn checksum_covers_sealed_settings_only() {
        let sum = |a: &str, b: &str| Config::parse(&EXAMPLE.replacen(a, b, 1)).unwrap().checksum();
        let base = sum("", "");
        assert_ne!(base, sum("reduced_import_limit_a = 60", "reduced_import_limit_a = 61"));
        assert_ne!(base, sum("\"none\"", "\"whole-device\""));
        assert_ne!(base, sum("grid_export_kw = 0", "grid_export_kw = 20"));
        assert_ne!(base, sum("reduced_export_limit_a = 0", "reduced_export_limit_a = 5"));
        assert_eq!(base, sum("reserve_kwh = 40", "reserve_kwh = 50"));
    }
}
