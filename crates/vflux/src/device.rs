//! Reads and writes a running node in ordinary units.

use crate::words::{said, Said};
use fluxnode_core::{Limit, Mode};
use fluxnode_modbus::client::{Client, Error};
use fluxnode_modbus::map::*;
use std::sync::atomic::{AtomicBool, AtomicU16, Ordering};
use std::sync::Arc;
use std::time::Duration;

pub type Result<T> = std::result::Result<T, Error>;

/// A number the device does not report is NaN, here and in [`Live`].
#[derive(Clone, Debug)]
pub struct Identity {
    pub software: (u16, u16, u16),
    pub checksum: u32,
    pub features: u16,
    pub capacity: f64,
    pub minimum: f64,
    pub reserve: f64,
    pub import_kw: f64,
    pub charge_kw: f64,
    pub discharge_kw: f64,
    pub converter_kw: f64,
    pub solar_kw: f64,
    pub vehicle_kw: f64,
    pub max_import_a: f64,
    pub reduced_import_a: f64,
    /// Zero: the device cannot export.
    pub export_kw: f64,
    pub reduced_export_a: f64,
    pub signal_timeout_s: f64,
    pub hold_s: f64,
    pub recovery_s: f64,
    pub command_timeout_s: f64,
    pub response_s: f64,
}

/// Everything in the live block, from one control cycle.
#[derive(Clone, Copy, Debug)]
pub struct Live {
    pub mode_requested: u16,
    pub mode: u16,
    pub control: u16,
    pub site: u16,
    pub since_site: u16,
    pub since_command: u16,
    pub faults: u32,
    pub limited_by: u16,
    pub import_limit: f64,
    pub site_import_limit_a: f64,
    pub charge_limit: f64,
    pub discharge_limit: f64,
    pub export_limit: f64,
    pub site_export_limit_a: f64,
    pub available: f64,
    pub held_back: f64,
    /// + from the grid, - to it.
    pub grid: f64,
    pub worst_a: f64,
    pub volts: f64,
    pub solar: f64,
    pub battery: f64,
    pub vehicles: f64,
    pub demand: f64,
    pub connected: Option<u16>,
    pub stored: f64,
    pub own: f64,
    /// Grid, solar, charge, discharge, vehicles, boost, export; kWh.
    pub energy: [f64; 7],
    pub uptime: u32,
}

/// A command as read back. `None` means unlimited, or no stop energy.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Accepted {
    pub mode: u16,
    pub import: Option<f64>,
    pub export: Option<f64>,
    pub charge: Option<f64>,
    pub discharge: Option<f64>,
    pub stop: Option<f64>,
    pub sequence: u16,
}

/// What Flux sends, but for the sequence number.
#[derive(Clone, Copy, Debug)]
pub struct Order {
    pub mode: Mode,
    pub import: Limit,
    pub export: Limit,
    /// The most to put into the battery, from solar and the grid together.
    pub charge: Limit,
    /// The most to take out of the battery, less solar.
    pub discharge: Limit,
    pub stop: Option<f64>,
}

/// The virtual hardware's own registers.
#[derive(Clone, Copy, Debug)]
pub struct SimState {
    /// Power wanted, and energy still wanted (`None`: never fills up). Zero power: no car.
    pub cars: [(f64, Option<f64>); 2],
    pub sun: f64,
    pub stored: f64,
    pub failures: u16,
    pub truth: Truth,
}

/// What the virtual hardware is really doing, even when the node has lost touch with it.
#[derive(Clone, Copy, Debug)]
pub struct Truth {
    /// The control loop runs remotely, not on the device.
    pub loop_remote: bool,
    pub since_contact_s: f64,
    /// 0 nothing, 1 the grid converter, 2 the whole device.
    pub stopped: u16,
    pub grid: f64,
    pub battery: f64,
    pub solar: f64,
    pub vehicles: f64,
    pub each_vehicle: [f64; 2],
}

/// `v`, or NaN if the register says that the device does not report it.
fn reported(raw: u16, v: f64) -> f64 {
    if raw == NONE {
        f64::NAN
    } else {
        v
    }
}

impl Identity {
    /// fallback: the normal times of the specification, for a device that does not report its own.
    pub fn or_normal_times(mut self) -> Identity {
        for (time, normal) in [
            (&mut self.signal_timeout_s, 4.0),
            (&mut self.hold_s, 3600.0),
            (&mut self.recovery_s, 60.0),
            (&mut self.command_timeout_s, 900.0),
            (&mut self.response_s, 3.0),
        ] {
            if time.is_nan() {
                *time = normal;
            }
        }
        self
    }

    pub fn software(&self) -> Option<String> {
        let (a, b, c) = self.software;
        (a != NONE).then(|| format!("{a}.{b}.{c}"))
    }

    pub fn checksum(&self) -> Option<String> {
        (self.checksum != NONE_LONG).then(|| format!("{:08x}", self.checksum))
    }
}

/// Every power, energy and current must fit a register.
pub fn in_range(v: f64, what: impl Into<Said>) -> std::result::Result<f64, Said> {
    if (0.0..=6553.4).contains(&v) {
        Ok(v)
    } else {
        Err(said("say.out-of-range").saying("what", what.into()).with("value", v))
    }
}

pub struct Device {
    pub modbus: Client,
}

impl Device {
    pub fn connect(address: &str, unit_id: u8) -> Result<Device> {
        let mut u = Device { modbus: Client::connect(address, unit_id)? };
        if u.modbus.read(MAP_ID_REG, 1)?[0] != MAP_ID {
            return Err(Error::BadAnswer);
        }
        Ok(u)
    }

    pub fn identity(&mut self) -> Result<Identity> {
        let r = self.modbus.read(IDENTITY.0, IDENTITY.1)?;
        let raw = |a: u16| r[usize::from(a)];
        let t = |a: u16| reported(raw(a), from_tenths(raw(a)));
        let n = |a: u16| reported(raw(a), f64::from(raw(a)));
        Ok(Identity {
            software: (r[3], r[4], r[5]),
            checksum: from_words(r[6], r[7]),
            features: r[usize::from(FEATURES)],
            capacity: t(CAPACITY),
            minimum: t(MINIMUM_ENERGY),
            reserve: t(RESERVE),
            import_kw: t(GRID_IMPORT_RATING),
            charge_kw: t(BATTERY_CHARGE_RATING),
            discharge_kw: t(BATTERY_DISCHARGE_RATING),
            converter_kw: t(BATTERY_CONVERTER_RATING),
            solar_kw: t(SOLAR_RATING),
            vehicle_kw: t(VEHICLE_RATING),
            max_import_a: t(MAX_IMPORT),
            reduced_import_a: t(REDUCED_IMPORT_LIMIT),
            export_kw: t(GRID_EXPORT_RATING),
            reduced_export_a: t(REDUCED_EXPORT_LIMIT),
            signal_timeout_s: t(SIGNAL_TIMEOUT),
            hold_s: n(REDUCED_LIMIT_HOLD),
            recovery_s: n(RECOVERY),
            command_timeout_s: n(COMMAND_TIMEOUT),
            response_s: t(GRID_RESPONSE),
        })
    }

    pub fn live(&mut self) -> Result<Live> {
        let r = self.modbus.read(LIVE.0, LIVE.1)?;
        let raw = |a: u16| r[usize::from(a - LIVE.0)];
        let t = |a: u16| reported(raw(a), from_tenths(raw(a)));
        let signed = |a: u16| {
            let v = from_signed_tenths(raw(a));
            if raw(a) == NONE_SIGNED {
                f64::NAN
            } else {
                v
            }
        };
        let two = |a: u16| from_words(raw(a), raw(a + 1));
        let e = |a: u16| if two(a) == NONE_LONG { f64::NAN } else { f64::from(two(a)) / 100.0 };
        Ok(Live {
            mode_requested: raw(MODE_REQUESTED),
            mode: raw(MODE_IN_EFFECT),
            control: raw(CONTROL_STATE),
            site: raw(SITE_SIGNAL_STATE),
            since_site: raw(SINCE_SITE_SIGNAL),
            since_command: raw(SINCE_TRADING_COMMAND),
            faults: two(FAULTS),
            limited_by: raw(LIMITED_BY),
            import_limit: t(EFFECTIVE_IMPORT_LIMIT),
            site_import_limit_a: t(EFFECTIVE_SITE_IMPORT_LIMIT),
            charge_limit: t(EFFECTIVE_CHARGE_LIMIT),
            discharge_limit: t(EFFECTIVE_DISCHARGE_LIMIT),
            export_limit: t(EFFECTIVE_EXPORT_LIMIT),
            site_export_limit_a: t(EFFECTIVE_SITE_EXPORT_LIMIT),
            available: t(VEHICLE_AVAILABLE),
            held_back: t(VEHICLE_HELD_BACK),
            grid: signed(GRID_POWER),
            worst_a: t(GRID_CURRENT_L1).max(t(GRID_CURRENT_L2)).max(t(GRID_CURRENT_L3)),
            volts: t(GRID_VOLTAGE_L1),
            solar: t(SOLAR_POWER),
            battery: signed(BATTERY_POWER),
            vehicles: t(VEHICLE_POWER),
            demand: t(VEHICLE_DEMAND),
            connected: Some(raw(VEHICLES_CONNECTED)).filter(|n| *n != NONE),
            stored: t(STORED_ENERGY),
            own: t(OWN_CONSUMPTION),
            energy: [
                e(ENERGY_IMPORT),
                e(ENERGY_SOLAR),
                e(ENERGY_CHARGE),
                e(ENERGY_DISCHARGE),
                e(ENERGY_VEHICLES),
                e(ENERGY_BOOST),
                e(ENERGY_EXPORT),
            ],
            uptime: two(UPTIME),
        })
    }

    /// The last command the node accepted, from any client.
    pub fn accepted(&mut self) -> Result<Accepted> {
        let r = self.modbus.read(COMMAND.0, COMMAND.1)?;
        let value = |r: u16| (r != NONE).then(|| from_tenths(r));
        Ok(Accepted {
            mode: r[0],
            import: value(r[1]),
            export: value(r[2]),
            charge: value(r[3]),
            discharge: value(r[4]),
            stop: value(r[5]),
            sequence: r[6],
        })
    }

    /// Simulator only.
    pub fn sim(&mut self) -> Result<SimState> {
        let r = self.modbus.read(SIMULATOR.0, SIMULATOR.1)?;
        let car = |i: usize| (from_tenths(r[i]), (r[i + 1] != NONE).then(|| from_tenths(r[i + 1])));
        Ok(SimState {
            cars: [car(0), car(2)],
            sun: from_tenths(r[4]),
            stored: from_tenths(r[5]),
            failures: r[6],
            truth: Truth {
                loop_remote: r[7] == 1,
                since_contact_s: from_tenths(r[8]),
                stopped: r[9],
                grid: from_signed_tenths(r[10]),
                battery: from_signed_tenths(r[11]),
                solar: from_tenths(r[12]),
                vehicles: from_tenths(r[13]),
                each_vehicle: [from_tenths(r[14]), from_tenths(r[15])],
            },
        })
    }

    /// Whether some client is acting as the site controller now. Takes over a second.
    pub fn site_controller_active(&mut self) -> Result<bool> {
        let before = self.modbus.read(SITE_COUNTER, 1)?;
        std::thread::sleep(Duration::from_millis(1500));
        Ok(self.modbus.read(SITE_COUNTER, 1)? != before)
    }

    /// A command that sets no limit on export or on charging.
    pub fn command(
        &mut self,
        mode: Mode,
        import: Limit,
        discharge: Limit,
        stop: Option<f64>,
    ) -> Result<u16> {
        let (export, charge) = (Limit::Unlimited, Limit::Unlimited);
        self.order(&Order { mode, import, export, charge, discharge, stop })
    }

    /// Sends a command as Flux would, with the next free sequence number, and returns the number.
    pub fn order(&mut self, o: &Order) -> Result<u16> {
        let sequence = self.modbus.read(ACCEPTED_SEQUENCE, 1)?[0].wrapping_add(1);
        let limit = |l: Limit| match l {
            Limit::Unlimited => NONE,
            Limit::Kw(v) => tenths(v),
        };
        let stop = o.stop.map_or(NONE, tenths);
        let words = [
            o.mode as u16,
            limit(o.import),
            limit(o.export),
            limit(o.charge),
            limit(o.discharge),
            stop,
            sequence,
        ];
        self.modbus.write(MODE, &words)?;
        Ok(sequence)
    }

    /// Simulator only. A vehicle arrives wanting `kw`, and `kwh` if it is to fill up.
    pub fn car_arrives(&mut self, connector: Connector, kw: f64, kwh: Option<f64>) -> Result<()> {
        self.modbus.write(connector.address(), &[tenths(kw), kwh.map_or(NONE, tenths)])
    }

    /// Simulator only.
    pub fn car_leaves(&mut self, connector: Connector) -> Result<()> {
        self.modbus.write(connector.address(), &[0])
    }

    /// Simulator only.
    pub fn sun(&mut self, kw: f64) -> Result<()> {
        self.modbus.write(SIM_SOLAR, &[tenths(kw)])
    }

    /// Simulator only.
    pub fn battery_level(&mut self, kwh: f64) -> Result<()> {
        self.modbus.write(SIM_STORED_ENERGY, &[tenths(kwh)])
    }

    /// Simulator only. Bits from [`failures`]; zero mends everything.
    pub fn fail(&mut self, bits: u16) -> Result<()> {
        self.modbus.write(SIM_FAILURES, &[bits])
    }

    pub fn clear_faults(&mut self) -> Result<()> {
        self.modbus.write(CLEAR_FAULTS, &[1])
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Connector {
    A,
    B,
}

impl Connector {
    fn address(self) -> u16 {
        match self {
            Connector::A => SIM_CAR_A_POWER,
            Connector::B => SIM_CAR_B_POWER,
        }
    }
}

/// Acts as the site controller: sends its limits and a rising counter once a second until dropped.
pub struct SiteController {
    import_amps: Arc<AtomicU16>,
    export_amps: Arc<AtomicU16>,
    quiet: Arc<AtomicBool>,
    frozen: Arc<AtomicBool>,
    stop: Arc<AtomicBool>,
}

impl SiteController {
    pub fn start(
        address: &str,
        unit_id: u8,
        import_amps: f64,
        export_amps: f64,
    ) -> Result<SiteController> {
        let mut client = Client::connect(address, unit_id)?;
        let mut counter = client.read(SITE_COUNTER, 1)?[0];
        let s = SiteController {
            import_amps: Arc::new(AtomicU16::new(tenths(import_amps))),
            export_amps: Arc::new(AtomicU16::new(tenths(export_amps))),
            quiet: Arc::default(),
            frozen: Arc::default(),
            stop: Arc::default(),
        };
        let (import_amps, export_amps) = (s.import_amps.clone(), s.export_amps.clone());
        let (quiet, frozen, stop) = (s.quiet.clone(), s.frozen.clone(), s.stop.clone());
        let address = address.to_owned();
        std::thread::spawn(move || {
            let mut ticks = 0u32;
            while !stop.load(Ordering::SeqCst) {
                // Checks four times a second, sends once a second.
                if ticks % 4 == 0 && !quiet.load(Ordering::SeqCst) {
                    if !frozen.load(Ordering::SeqCst) {
                        counter = counter.wrapping_add(1);
                    }
                    let limits = [&import_amps, &export_amps].map(|a| a.load(Ordering::SeqCst));
                    let sent = client.write(SITE_IMPORT_LIMIT, &[limits[0], limits[1], counter]);
                    if sent.is_err() {
                        if let Ok(c) = Client::connect(&address, unit_id) {
                            client = c;
                        }
                    }
                }
                ticks += 1;
                std::thread::sleep(Duration::from_millis(250));
            }
        });
        Ok(s)
    }

    pub fn set_import_amps(&self, import_amps: f64) {
        self.import_amps.store(tenths(import_amps), Ordering::SeqCst);
    }
    pub fn set_export_amps(&self, export_amps: f64) {
        self.export_amps.store(tenths(export_amps), Ordering::SeqCst);
    }
    /// Stops sending, as if contact were lost.
    pub fn set_quiet(&self, quiet: bool) {
        self.quiet.store(quiet, Ordering::SeqCst);
    }
    /// Keeps sending, but with a counter that no longer changes.
    pub fn set_frozen(&self, frozen: bool) {
        self.frozen.store(frozen, Ordering::SeqCst);
    }
}

impl Drop for SiteController {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
    }
}

pub fn mode_name(code: u16) -> &'static str {
    Mode::from_code(code).map_or("none", Mode::name)
}

pub fn control_name(code: u16) -> &'static str {
    ["starting", "following Flux", "offline"].get(usize::from(code)).copied().unwrap_or("?")
}

pub fn site_name(code: u16) -> &'static str {
    ["never heard", "healthy", "lost, reduced limit", "lost, no grid", "recovering"]
        .get(usize::from(code))
        .copied()
        .unwrap_or("?")
}

/// What sets the import, export, charge and discharge limits now. The words are under "by." in `ui/lang`.
pub fn limit_names(bits: u16) -> [Vec<&'static str>; 4] {
    const IMPORT: [(u16, &str); 6] = [
        (0, "trading-or-fallback"),
        (1, "site-limit"),
        (2, "maximum-import"),
        (3, "rating"),
        (7, "ramping-up"),
        (8, "no-grid"),
    ];
    const CHARGE: [(u16, &str); 2] = [(13, "trading"), (14, "battery")];
    const DISCHARGE: [(u16, &str); 3] = [(4, "trading"), (5, "reserve"), (6, "battery")];
    const EXPORT: [(u16, &str); 5] = [
        (8, "no-grid"),
        (9, "trading-or-fallback"),
        (10, "site-limit"),
        (11, "rating"),
        (12, "ramping-up"),
    ];
    let on = |list: &[(u16, &'static str)]| {
        list.iter().filter(|(bit, _)| bits & (1 << bit) != 0).map(|(_, n)| *n).collect()
    };
    [on(&IMPORT), on(&EXPORT), on(&CHARGE), on(&DISCHARGE)]
}

pub fn faults(bits: u32) -> Vec<&'static str> {
    const NAMES: [&str; 8] = [
        "grid_reading_stale",
        "battery_reading_stale",
        "hardware_link_lost",
        "grid_not_following",
        "battery_unavailable",
        "grid_trip_active",
        "hardware_fault",
        "storage_failed",
    ];
    NAMES.iter().enumerate().filter(|(i, _)| bits & (1 << i) != 0).map(|(_, n)| *n).collect()
}

pub fn fault_names(bits: u32) -> String {
    let on = faults(bits);
    if on.is_empty() {
        "none".into()
    } else {
        on.join(", ")
    }
}
