//! Limits, timers, fallback and faults (SPEC sections 3, 5, 6 and 8).
//!
//! Times are seconds on any clock that only moves forward. Powers are kW, energies kWh.

use crate::hardware::{Readings, Setpoints};
use crate::power::{battery_path, Source};

/// A reading older than this is not used to justify running (SPEC section 8).
const STALE_AFTER_S: f64 = 3.0;
/// Allowance for measurement and control, as a share of the rating (FN-025).
const TOLERANCE: f64 = 0.02;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    FullCharge = 1,
    FullDischarge = 2,
    MatchLoad = 3,
    MatchSolar = 4,
    Hold = 5,
}

impl Mode {
    pub const ALL: [Mode; 5] =
        [Mode::FullCharge, Mode::FullDischarge, Mode::MatchLoad, Mode::MatchSolar, Mode::Hold];

    pub fn from_code(code: u16) -> Option<Mode> {
        Mode::ALL.into_iter().find(|m| *m as u16 == code)
    }
    pub fn name(self) -> &'static str {
        match self {
            Mode::FullCharge => "full-charge",
            Mode::FullDischarge => "full-discharge",
            Mode::MatchLoad => "match-load",
            Mode::MatchSolar => "match-solar",
            Mode::Hold => "hold",
        }
    }
    pub fn from_name(name: &str) -> Option<Mode> {
        Mode::ALL.into_iter().find(|m| m.name() == name)
    }
}

/// A limit set by Flux. `Unlimited` adds no limit; every other limit still applies.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Limit {
    Unlimited,
    Kw(f64),
}

impl Limit {
    fn kw(self) -> f64 {
        match self {
            Limit::Unlimited => f64::INFINITY,
            Limit::Kw(v) => v,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Command {
    pub mode: Mode,
    pub import_limit: Limit,
    pub export_limit: Limit,
    /// Everything that enters the battery: solar and grid power together.
    pub charge_limit: Limit,
    /// Net of solar.
    pub discharge_limit: Limit,
    pub stop_energy: Option<f64>,
    pub sequence: u16,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reject {
    IncompleteWrite = 1,
    UnknownMode = 2,
    BadStopEnergy = 3,
    SequenceReused = 4,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ControlState {
    /// Restarted, and no command accepted since.
    Starting = 0,
    Following = 1,
    /// Using the fallback.
    Offline = 2,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SiteState {
    NeverHeard = 0,
    Healthy = 1,
    Reduced = 2,
    Stopped = 3,
    Recovering = 4,
}

/// Fault bits (SPEC section 8).
pub mod faults {
    pub const GRID_READING_STALE: u32 = 1 << 0;
    pub const BATTERY_READING_STALE: u32 = 1 << 1;
    pub const HARDWARE_LINK_LOST: u32 = 1 << 2;
    pub const GRID_NOT_FOLLOWING: u32 = 1 << 3;
    pub const BATTERY_UNAVAILABLE: u32 = 1 << 4;
    pub const GRID_TRIP_ACTIVE: u32 = 1 << 5;
    pub const HARDWARE_FAULT: u32 = 1 << 6;
    pub const STORAGE_FAILED: u32 = 1 << 7;
}

/// Which limit sets the figure in force now (register 208).
pub mod limited_by {
    pub const FLUX_IMPORT: u16 = 1 << 0;
    pub const SITE_IMPORT: u16 = 1 << 1;
    pub const MAX_IMPORT: u16 = 1 << 2;
    pub const IMPORT_RATING: u16 = 1 << 3;
    pub const FLUX_DISCHARGE: u16 = 1 << 4;
    pub const RESERVE: u16 = 1 << 5;
    pub const BATTERY_DISCHARGE: u16 = 1 << 6;
    pub const IMPORT_RAMP: u16 = 1 << 7;
    /// The grid has no voltage, or a fault has stopped the grid converter.
    pub const NO_GRID: u16 = 1 << 8;
    /// These four set the export limit. They stay clear on a device that cannot export.
    pub const FLUX_EXPORT: u16 = 1 << 9;
    pub const SITE_EXPORT: u16 = 1 << 10;
    pub const EXPORT_RATING: u16 = 1 << 11;
    pub const EXPORT_RAMP: u16 = 1 << 12;
    /// These two set the battery charge limit.
    pub const FLUX_CHARGE: u16 = 1 << 13;
    pub const BATTERY_CHARGE: u16 = 1 << 14;
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    pub max_import_a: f64,
    pub reduced_import_limit_a: f64,
    pub reduced_export_limit_a: f64,
    pub signal_timeout_s: f64,
    pub reduced_limit_hold_s: f64,
    pub recovery_s: f64,
    pub ramp_up_a_per_s: f64,
    pub command_timeout_s: f64,
    pub reserve_kwh: f64,
    pub reserve_margin_kwh: f64,
    pub capacity_kwh: f64,
    pub minimum_energy_kwh: f64,
    pub grid_import_kw: f64,
    /// Zero: the device cannot export.
    pub grid_export_kw: f64,
    pub battery_converter_kw: f64,
    pub battery_charge_kw: f64,
    pub battery_discharge_kw: f64,
    pub vehicle_output_kw: f64,
    /// Most one vehicle can have while two are charging. The hardware keeps to it.
    pub vehicle_each_kw: f64,
    pub grid_response_s: f64,
    pub solar_kw: f64,
    pub solar_counts_towards_charge_limit: bool,
}

impl Settings {
    /// Most power into the battery from solar and the grid together, when the battery allows `charge`.
    /// Where solar does not count towards that, it comes on top.
    pub fn charge_with_solar(&self, charge: f64) -> f64 {
        if self.solar_counts_towards_charge_limit || charge <= 0.0 {
            charge
        } else {
            charge + self.solar_kw
        }
    }
}

/// Energy totals, kWh. They only rise.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Counters {
    /// Taken from the grid.
    pub import: f64,
    /// Sent to the grid.
    pub export: f64,
    pub solar: f64,
    pub charge: f64,
    pub discharge: f64,
    pub vehicles: f64,
    pub boost: f64,
}

/// What must survive a restart (FN-037, FN-070, FN-025).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Saved {
    pub command: Option<Command>,
    pub counters: Counters,
    pub grid_not_following: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Status {
    pub control_state: ControlState,
    pub site_state: SiteState,
    pub mode_in_effect: Mode,
    pub since_site_signal_s: Option<f64>,
    pub since_command_s: Option<f64>,
    pub faults: u32,
    pub limited_by: u16,
    pub import_limit_kw: f64,
    pub site_import_limit_a: f64,
    pub export_limit_kw: f64,
    pub site_export_limit_a: f64,
    pub discharge_limit_kw: f64,
    pub charge_limit_kw: f64,
    pub vehicle_available_kw: f64,
    pub vehicle_held_back_kw: f64,
}

/// Amps per phase that the site controller allows, or did.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SiteLimits {
    pub import_a: f64,
    pub export_a: f64,
}

impl SiteLimits {
    fn min(self, o: SiteLimits) -> SiteLimits {
        SiteLimits {
            import_a: self.import_a.min(o.import_a),
            export_a: self.export_a.min(o.export_a),
        }
    }
}

struct Site {
    state: SiteState,
    counter: Option<u16>,
    heard_at: Option<f64>,
    live: SiteLimits,
    /// In force while the signal is lost or recovering. Zero after a restart.
    held: SiteLimits,
    lost_since: f64,
    healthy_since: f64,
}

pub struct Controller {
    s: Settings,
    command: Option<Command>,
    control_state: ControlState,
    /// Last accepted command, or the restart.
    command_at: f64,
    command_seen: bool,
    stop_reached: bool,
    site: Site,
    at_reserve: bool,
    ramped_import_kw: f64,
    ramped_export_kw: f64,
    readings: Option<Readings>,
    started_at: f64,
    read_at: Option<f64>,
    stepped_at: Option<f64>,
    over_since: Option<f64>,
    not_following: bool,
    storage_failed: bool,
    counters: Counters,
    asked: Option<Setpoints>,
    status: Status,
}

impl Controller {
    pub fn new(settings: Settings, saved: Saved, now: f64) -> Self {
        Controller {
            s: settings,
            command: saved.command,
            control_state: ControlState::Starting,
            command_at: now,
            command_seen: false,
            stop_reached: false,
            site: Site {
                state: SiteState::NeverHeard,
                counter: None,
                heard_at: None,
                live: SiteLimits::default(),
                held: SiteLimits::default(),
                lost_since: now,
                healthy_since: now,
            },
            at_reserve: false,
            ramped_import_kw: 0.0,
            ramped_export_kw: 0.0,
            readings: None,
            started_at: now,
            read_at: None,
            stepped_at: None,
            over_since: None,
            not_following: saved.grid_not_following,
            storage_failed: false,
            counters: saved.counters,
            asked: None,
            status: Status {
                control_state: ControlState::Starting,
                site_state: SiteState::NeverHeard,
                mode_in_effect: Mode::MatchSolar,
                since_site_signal_s: None,
                since_command_s: None,
                faults: 0,
                limited_by: 0,
                import_limit_kw: 0.0,
                site_import_limit_a: 0.0,
                export_limit_kw: 0.0,
                site_export_limit_a: 0.0,
                discharge_limit_kw: 0.0,
                charge_limit_kw: 0.0,
                vehicle_available_kw: 0.0,
                vehicle_held_back_kw: 0.0,
            },
        }
    }

    pub fn settings(&self) -> &Settings {
        &self.s
    }
    pub fn status(&self) -> &Status {
        &self.status
    }
    pub fn counters(&self) -> &Counters {
        &self.counters
    }
    pub fn readings(&self) -> Option<&Readings> {
        self.readings.as_ref()
    }
    pub fn command(&self) -> Option<&Command> {
        self.command.as_ref()
    }
    /// The last live limits and counter from the site controller.
    pub fn site_signal(&self) -> (SiteLimits, u16) {
        (self.site.live, self.site.counter.unwrap_or(0))
    }
    pub fn saved(&self) -> Saved {
        Saved {
            command: self.command,
            counters: self.counters,
            grid_not_following: self.not_following,
        }
    }

    /// Accepts or rejects a command as a whole (FN-002). `Ok(false)` is a harmless repeat.
    pub fn accept(&mut self, c: Command, now: f64) -> Result<bool, Reject> {
        if let Some(e) = c.stop_energy {
            // Half a register step, so that a value rounded for Modbus is not refused.
            let slack = 0.05;
            if e < self.s.minimum_energy_kwh - slack || e > self.s.capacity_kwh + slack {
                return Err(Reject::BadStopEnergy);
            }
        }
        if let Some(last) = self.command {
            if last.sequence == c.sequence {
                return if last == c { Ok(false) } else { Err(Reject::SequenceReused) };
            }
        }
        self.command = Some(c);
        self.command_at = now;
        self.command_seen = true;
        self.control_state = ControlState::Following;
        self.stop_reached = false;
        Ok(true)
    }

    /// The site controller's limits and counter. Only a changed counter counts (FN-030).
    pub fn hear_site(&mut self, limits: SiteLimits, counter: u16, now: f64) {
        if self.site.counter == Some(counter) {
            return;
        }
        // Catch a loss that ended between two cycles.
        self.update_site(now);
        self.site.counter = Some(counter);
        self.site.live =
            SiteLimits { import_a: limits.import_a.max(0.0), export_a: limits.export_a.max(0.0) };
        self.site.heard_at = Some(now);
        if !matches!(self.site.state, SiteState::Healthy | SiteState::Recovering) {
            self.site.state = SiteState::Recovering;
            self.site.healthy_since = now;
        }
        if self.site.state == SiteState::Recovering {
            self.site.held = self.site.held.min(self.site.live);
        }
    }

    /// Clears faults whose cause has gone. A converter that still ignores its limit faults again.
    pub fn clear_faults(&mut self) {
        self.not_following = false;
        self.over_since = None;
    }

    pub fn set_storage_failed(&mut self, failed: bool) {
        self.storage_failed = failed;
    }

    fn update_site(&mut self, now: f64) {
        let silent = self.site.heard_at.is_none_or(|t| now - t >= self.s.signal_timeout_s);
        let reduced = SiteLimits {
            import_a: self.s.reduced_import_limit_a,
            export_a: self.s.reduced_export_limit_a,
        };
        let site = &mut self.site;
        match site.state {
            SiteState::Healthy if silent => {
                site.held = site.live.min(reduced);
                site.lost_since = site.heard_at.unwrap_or(now);
                site.state = SiteState::Reduced;
            }
            SiteState::Recovering if silent => site.state = SiteState::Reduced,
            SiteState::Recovering if now - site.healthy_since >= self.s.recovery_s => {
                site.state = SiteState::Healthy;
            }
            _ => {}
        }
        // A broken recovery does not restart the hold time.
        if site.state == SiteState::Reduced && now - site.lost_since >= self.s.reduced_limit_hold_s
        {
            site.state = SiteState::Stopped;
            site.held = SiteLimits::default();
        }
    }

    fn site_limits(&self) -> SiteLimits {
        match self.site.state {
            SiteState::Healthy => self.site.live,
            SiteState::Reduced | SiteState::Recovering => self.site.held,
            SiteState::NeverHeard | SiteState::Stopped => SiteLimits::default(),
        }
    }

    /// Converts amps per phase to kW for the most loaded phase (FN-022).
    fn kw_per_amp(&self) -> f64 {
        const NOMINAL: f64 = 3.0 * 230.0 / 1000.0;
        let Some(r) = &self.readings else { return NOMINAL * 0.95 };
        let volts: f64 = r.grid.voltage_v.iter().sum();
        // With no grid voltage nothing can be imported; the nominal figure keeps the sums finite.
        let full = if grid_present(r) { volts / 1000.0 } else { NOMINAL };
        let worst = worst_phase(r);
        if worst > 10.0 {
            (r.grid.import_kw.abs() / worst).clamp(full * 0.7, full)
        } else {
            full * 0.95
        }
    }

    fn update_faults(&mut self, now: f64) -> u32 {
        let mut f = 0;
        let heard = self.read_at.unwrap_or(self.started_at);
        let silent_s = now - heard;
        if silent_s >= STALE_AFTER_S {
            f |= faults::HARDWARE_LINK_LOST;
        }
        if let Some(r) = &self.readings {
            let set = |on: bool, bit: u32| if on { bit } else { 0 };
            f |= set(r.grid.age_s + silent_s >= STALE_AFTER_S, faults::GRID_READING_STALE);
            f |= set(r.battery.age_s + silent_s >= STALE_AFTER_S, faults::BATTERY_READING_STALE);
            f |= set(!r.battery.available, faults::BATTERY_UNAVAILABLE);
            f |= set(r.grid_trip_active, faults::GRID_TRIP_ACTIVE);
            f |= set(r.hardware_fault, faults::HARDWARE_FAULT);

            if let Some(asked) = &self.asked {
                let exporting = r.grid.import_kw < 0.0;
                let (kw, amps) = if exporting {
                    (asked.export_limit_kw, asked.export_limit_a)
                } else {
                    (asked.import_limit_kw, asked.import_limit_a)
                };
                let over = r.grid.import_kw.abs() > kw + TOLERANCE * self.s.grid_import_kw
                    || worst_phase(r) > amps + TOLERANCE * self.s.max_import_a.max(1.0);
                if over && f & faults::GRID_READING_STALE == 0 {
                    let since = *self.over_since.get_or_insert(now);
                    if now - since >= self.s.grid_response_s + 1.0 {
                        self.not_following = true;
                    }
                } else {
                    self.over_since = None;
                }
            }
        }
        if self.not_following {
            f |= faults::GRID_NOT_FOLLOWING;
        }
        if self.storage_failed {
            f |= faults::STORAGE_FAILED;
        }
        f
    }

    fn count_energy(&mut self, dt_s: f64) {
        let Some(r) = &self.readings else { return };
        let h = dt_s / 3600.0;
        let c = &mut self.counters;
        c.import += r.grid.import_kw.max(0.0) * h;
        c.export += (-r.grid.import_kw).max(0.0) * h;
        c.solar += r.solar_kw.max(0.0) * h;
        c.vehicles += r.vehicle_kw.max(0.0) * h;
        c.charge += (-r.battery.power_kw).max(0.0) * h;
        let out = r.battery.power_kw.max(0.0) * h;
        c.discharge += out;
        if self.asked.is_some_and(|a| a.first != Source::Battery) {
            c.boost += out;
        }
    }

    /// One control cycle. `readings` is `None` if the hardware did not answer.
    pub fn step(&mut self, now: f64, readings: Option<Readings>) -> Setpoints {
        let dt = self.stepped_at.map_or(0.0, |t| (now - t).max(0.0));
        self.stepped_at = Some(now);
        if let Some(r) = readings {
            self.readings = Some(r);
            self.read_at = Some(now);
            // A long gap (the machine slept, say) is not evidence that power flowed throughout.
            self.count_energy(dt.min(STALE_AFTER_S));
        }

        self.update_site(now);
        if now - self.command_at >= self.s.command_timeout_s {
            self.control_state = ControlState::Offline;
        }
        let f = self.update_faults(now);
        let has = |bit: u32| f & bit != 0;
        let r = self.readings;

        // Mode in effect.
        if let Some(r) = &r {
            let e = r.battery.stored_kwh;
            if e <= self.s.reserve_kwh {
                self.at_reserve = true;
            } else if e > self.s.reserve_kwh + self.s.reserve_margin_kwh {
                self.at_reserve = false;
            }
            if let (ControlState::Following, Some(Command { mode, stop_energy: Some(stop), .. })) =
                (self.control_state, self.command)
            {
                self.stop_reached |= match mode {
                    Mode::FullCharge => e >= stop,
                    Mode::MatchLoad | Mode::FullDischarge => e <= stop,
                    _ => false,
                };
            }
        }
        let mode = match (self.control_state, self.command) {
            (ControlState::Following, Some(c)) if !self.stop_reached => match c.mode {
                // Without export, vehicles are the only place to discharge to (FN-012).
                Mode::FullDischarge if self.s.grid_export_kw == 0.0 => Mode::MatchLoad,
                m => m,
            },
            _ => Mode::MatchSolar,
        };
        let mode = match mode {
            // With no vehicle outputs there is no load to match (FN-017).
            Mode::MatchLoad if self.s.vehicle_output_kw == 0.0 => Mode::Hold,
            Mode::MatchLoad | Mode::FullDischarge if self.at_reserve => Mode::MatchSolar,
            m => m,
        };

        // Import and export limits: the lowest wins (FN-020, FN-027).
        let kw_per_a = self.kw_per_amp();
        let site = self.site_limits();
        let site_a = site.import_a.min(self.s.max_import_a);
        let (flux_import, flux_export, flux_charge, flux_discharge) =
            match (self.control_state, self.command) {
                (ControlState::Offline, _) => (
                    self.s.reduced_import_limit_a * kw_per_a,
                    self.s.reduced_export_limit_a * kw_per_a,
                    f64::INFINITY,
                    f64::INFINITY,
                ),
                (_, Some(c)) => (
                    c.import_limit.kw(),
                    c.export_limit.kw(),
                    c.charge_limit.kw(),
                    c.discharge_limit.kw(),
                ),
                (_, None) => (0.0, 0.0, 0.0, 0.0),
            };
        let mut why = 0;
        let (mut import, mut import_why) = lowest(&[
            (self.s.grid_import_kw, limited_by::IMPORT_RATING),
            (self.s.max_import_a * kw_per_a, limited_by::MAX_IMPORT),
            (site.import_a * kw_per_a, limited_by::SITE_IMPORT),
            (flux_import, limited_by::FLUX_IMPORT),
        ]);
        let (mut export, mut export_why) = lowest(&[
            (self.s.grid_export_kw, limited_by::EXPORT_RATING),
            (site.export_a * kw_per_a, limited_by::SITE_EXPORT),
            (flux_export, limited_by::FLUX_EXPORT),
        ]);
        let grid_enabled = r.is_some()
            && !has(faults::GRID_READING_STALE
                | faults::HARDWARE_LINK_LOST
                | faults::GRID_NOT_FOLLOWING
                | faults::GRID_TRIP_ACTIVE);
        // With no grid there is nothing to promise the vehicles (FN-026).
        if !grid_enabled || !r.is_some_and(|r| grid_present(&r)) {
            (import, export) = (0.0, 0.0);
            (import_why, export_why) = (limited_by::NO_GRID, limited_by::NO_GRID);
        }
        // Down at once, up at the ramp rate (FN-023).
        let rise = self.s.ramp_up_a_per_s * kw_per_a * dt;
        if import > self.ramped_import_kw + rise + 1e-9 {
            import = self.ramped_import_kw + rise;
            import_why = limited_by::IMPORT_RAMP;
        }
        if export > self.ramped_export_kw + rise + 1e-9 {
            export = self.ramped_export_kw + rise;
            export_why = limited_by::EXPORT_RAMP;
        }
        (self.ramped_import_kw, self.ramped_export_kw) = (import, export);
        why |= import_why;
        if self.s.grid_export_kw > 0.0 {
            why |= export_why;
        }

        // Battery limits.
        let battery_enabled = r.is_some_and(|r| r.battery.available)
            && !has(faults::BATTERY_READING_STALE | faults::HARDWARE_LINK_LOST);
        let (mut discharge, mut charge, mut from_grid) = (0.0, 0.0, 0.0);
        let (mut charge_why, mut discharge_why) =
            (limited_by::BATTERY_CHARGE, limited_by::BATTERY_DISCHARGE);
        if let (true, Some(r)) = (battery_enabled, &r) {
            discharge = self.s.battery_discharge_kw.min(r.battery.discharge_allowed_kw).max(0.0);
            from_grid = self.s.battery_charge_kw.min(r.battery.charge_allowed_kw).max(0.0);
            charge = self.s.charge_with_solar(from_grid);
            if flux_charge < charge {
                charge = flux_charge;
                charge_why = limited_by::FLUX_CHARGE;
            }
            if flux_discharge < discharge {
                discharge = flux_discharge;
                discharge_why = limited_by::FLUX_DISCHARGE;
            }
            if self.at_reserve {
                discharge = 0.0;
                discharge_why = limited_by::RESERVE;
            }
        }
        why |= charge_why | discharge_why;

        let own = r.map_or(0.0, |r| r.own_consumption_kw);
        let solar = r.map_or(0.0, |r| r.solar_available_kw).min(self.s.solar_kw);
        let converter = if battery_enabled { self.s.battery_converter_kw } else { 0.0 };
        let available = ((import - own).max(0.0) + battery_path(converter, discharge, solar))
            .min(self.s.vehicle_output_kw);

        let setpoints = Setpoints {
            grid_enabled,
            import_limit_kw: import,
            import_limit_a: if grid_enabled { site_a } else { 0.0 },
            export_limit_kw: export,
            export_limit_a: if grid_enabled { site.export_a } else { 0.0 },
            battery_to_grid: mode == Mode::FullDischarge,
            battery_enabled,
            discharge_limit_kw: discharge,
            charge_limit_kw: charge,
            first: match mode {
                Mode::MatchLoad | Mode::FullDischarge => Source::Battery,
                Mode::Hold => Source::Solar,
                Mode::FullCharge | Mode::MatchSolar => Source::Grid,
            },
            grid_to_battery_kw: if mode == Mode::FullCharge { from_grid.min(charge) } else { 0.0 },
            store_solar: mode != Mode::Hold,
            vehicle_available_kw: available,
        };
        self.asked = Some(setpoints);
        self.status = Status {
            control_state: self.control_state,
            site_state: self.site.state,
            mode_in_effect: mode,
            since_site_signal_s: self.site.heard_at.map(|t| now - t),
            since_command_s: self.command_seen.then_some(now - self.command_at),
            faults: f,
            limited_by: why,
            import_limit_kw: import,
            site_import_limit_a: site_a,
            export_limit_kw: export,
            site_export_limit_a: site.export_a,
            discharge_limit_kw: discharge,
            charge_limit_kw: charge,
            vehicle_available_kw: available,
            vehicle_held_back_kw: r.map_or(0.0, |r| (r.vehicle_demand_kw - available).max(0.0)),
        };
        setpoints
    }
}

/// The lowest limit, and what set it.
fn lowest(limits: &[(f64, u16)]) -> (f64, u16) {
    limits.iter().copied().fold((f64::INFINITY, 0), |low, l| if l.0 < low.0 { l } else { low })
}

/// Every phase above half its nominal 230 V.
fn grid_present(r: &Readings) -> bool {
    r.grid.voltage_v.iter().all(|v| *v > 115.0)
}

fn worst_phase(r: &Readings) -> f64 {
    r.grid.current_a.iter().fold(0.0, |a: f64, b| a.max(*b))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hardware::{BatteryReading, GridReading};

    fn settings() -> Settings {
        Settings {
            max_import_a: 160.0,
            reduced_import_limit_a: 60.0,
            reduced_export_limit_a: 0.0,
            signal_timeout_s: 4.0,
            reduced_limit_hold_s: 3600.0,
            recovery_s: 60.0,
            ramp_up_a_per_s: 1000.0,
            command_timeout_s: 900.0,
            reserve_kwh: 40.0,
            reserve_margin_kwh: 2.0,
            capacity_kwh: 200.0,
            minimum_energy_kwh: 10.0,
            grid_import_kw: 100.0,
            grid_export_kw: 0.0,
            battery_converter_kw: 150.0,
            battery_charge_kw: 100.0,
            battery_discharge_kw: 150.0,
            vehicle_output_kw: 250.0,
            vehicle_each_kw: 250.0,
            grid_response_s: 3.0,
            solar_kw: 30.0,
            solar_counts_towards_charge_limit: true,
        }
    }

    fn readings(stored: f64) -> Readings {
        Readings {
            grid: GridReading {
                import_kw: 0.0,
                current_a: [0.0; 3],
                voltage_v: [230.0; 3],
                age_s: 0.0,
            },
            battery: BatteryReading {
                power_kw: 0.0,
                stored_kwh: stored,
                highest_cell_c: 25.0,
                charge_allowed_kw: 100.0,
                discharge_allowed_kw: 150.0,
                available: true,
                age_s: 0.0,
            },
            solar_kw: 0.0,
            solar_available_kw: 0.0,
            vehicle_kw: 0.0,
            vehicle_demand_kw: 0.0,
            vehicles_connected: 0,
            own_consumption_kw: 0.0,
            grid_trip_active: false,
            hardware_fault: false,
        }
    }

    fn command(mode: Mode, sequence: u16) -> Command {
        Command {
            mode,
            import_limit: Limit::Unlimited,
            export_limit: Limit::Unlimited,
            charge_limit: Limit::Unlimited,
            discharge_limit: Limit::Unlimited,
            stop_energy: None,
            sequence,
        }
    }

    fn both(a: f64) -> SiteLimits {
        SiteLimits { import_a: a, export_a: a }
    }

    /// A battery that can export, with no vehicle outputs.
    fn exporter() -> Settings {
        Settings {
            grid_export_kw: 100.0,
            reduced_export_limit_a: 20.0,
            vehicle_output_kw: 0.0,
            ..settings()
        }
    }

    /// A controller with a pretend clock, and a site controller that can go quiet.
    struct Bench {
        c: Controller,
        now: f64,
        counter: u16,
        site_a: Option<f64>,
        r: Option<Readings>,
        out: Setpoints,
    }

    impl Bench {
        fn new(saved: Saved) -> Bench {
            Bench::on(settings(), saved)
        }
        fn on(settings: Settings, saved: Saved) -> Bench {
            let mut c = Controller::new(settings, saved, 0.0);
            let r = Some(readings(100.0));
            let out = c.step(0.0, r);
            Bench { c, now: 0.0, counter: 0, site_a: Some(160.0), r, out }
        }
        /// Site signal healthy and following `mode`.
        fn running(mode: Mode) -> Bench {
            Bench::running_on(settings(), mode)
        }
        fn running_on(settings: Settings, mode: Mode) -> Bench {
            let mut b = Bench::on(settings, Saved::default());
            b.run(62);
            b.c.accept(command(mode, 1), b.now).unwrap();
            b.run(2);
            assert_eq!(b.c.status().site_state, SiteState::Healthy);
            b
        }
        fn run(&mut self, seconds: u32) {
            for _ in 0..seconds {
                self.now += 1.0;
                if let Some(a) = self.site_a {
                    self.counter = self.counter.wrapping_add(1);
                    self.c.hear_site(both(a), self.counter, self.now);
                }
                self.out = self.c.step(self.now, self.r);
            }
        }
        fn grid(&self) -> f64 {
            self.out.import_limit_kw
        }
        fn state(&self) -> SiteState {
            self.c.status().site_state
        }
    }

    /// 60 A at 230 V and the power factor assumed when nothing is measured.
    const REDUCED_KW: f64 = 60.0 * 0.69 * 0.95;

    fn close(a: f64, b: f64) {
        assert!((a - b).abs() < 0.01, "{a} is not {b}");
    }

    #[test]
    fn new_device_takes_nothing_until_commanded() {
        let mut b = Bench::new(Saved::default());
        b.run(120);
        assert_eq!(b.state(), SiteState::Healthy);
        assert_eq!((b.grid(), b.out.discharge_limit_kw), (0.0, 0.0));
    }

    #[test]
    fn limits_hold_until_changed_and_lowest_wins() {
        let mut b = Bench::running(Mode::Hold);
        close(b.grid(), 100.0);
        let mut c = command(Mode::Hold, 2);
        c.import_limit = Limit::Kw(30.0);
        c.discharge_limit = Limit::Kw(0.0);
        b.c.accept(c, b.now).unwrap();
        b.run(300);
        assert_eq!((b.grid(), b.out.discharge_limit_kw), (30.0, 0.0));
        b.c.accept(command(Mode::Hold, 3), b.now).unwrap();
        b.run(2);
        assert_eq!((b.grid(), b.out.discharge_limit_kw), (100.0, 150.0));
        b.site_a = Some(20.0);
        b.run(1);
        close(b.grid(), 20.0 * 0.69 * 0.95);
    }

    #[test]
    fn commands_are_checked_as_a_whole() {
        let mut b = Bench::running(Mode::Hold);
        assert_eq!(b.c.accept(command(Mode::Hold, 1), b.now), Ok(false));
        assert_eq!(b.c.accept(command(Mode::MatchLoad, 1), b.now), Err(Reject::SequenceReused));
        let mut c = command(Mode::FullCharge, 2);
        c.stop_energy = Some(500.0);
        assert_eq!(b.c.accept(c, b.now), Err(Reject::BadStopEnergy));
        c.stop_energy = Some(5.0);
        assert_eq!(b.c.accept(c, b.now), Err(Reject::BadStopEnergy));
        assert_eq!(b.c.command(), Some(&command(Mode::Hold, 1)));
    }

    #[test]
    fn lost_site_signal_reduces_then_stops_then_recovers() {
        let mut b = Bench::running(Mode::MatchSolar);
        b.site_a = None;
        b.run(3);
        close(b.grid(), 100.0);
        b.run(1);
        assert_eq!(b.state(), SiteState::Reduced);
        close(b.grid(), REDUCED_KW);
        b.c.accept(command(Mode::MatchSolar, 2), b.now).unwrap();
        b.run(3595);
        close(b.grid(), REDUCED_KW);
        b.run(1);
        assert_eq!((b.state(), b.grid()), (SiteState::Stopped, 0.0));

        // A break during recovery starts the 60 seconds again.
        b.site_a = Some(160.0);
        b.run(50);
        assert_eq!((b.state(), b.grid()), (SiteState::Recovering, 0.0));
        b.site_a = None;
        b.run(5);
        assert_eq!((b.state(), b.grid()), (SiteState::Stopped, 0.0));
        b.site_a = Some(160.0);
        b.run(60);
        assert_eq!(b.grid(), 0.0);
        b.run(2);
        assert_eq!(b.state(), SiteState::Healthy);
        close(b.grid(), REDUCED_KW); // Flux is offline by now
    }

    #[test]
    fn the_charge_limit_covers_solar_and_the_grid() {
        // Where solar comes on top of the battery's own limit, and where it does not.
        for (counts, most) in [(true, 100.0), (false, 130.0)] {
            let s = Settings { solar_counts_towards_charge_limit: counts, ..settings() };
            let mut b = Bench::running_on(s, Mode::FullCharge);
            assert_eq!((b.out.charge_limit_kw, b.out.grid_to_battery_kw), (most, 100.0));
            assert_ne!(b.c.status().limited_by & limited_by::BATTERY_CHARGE, 0);
            let mut c = command(Mode::FullCharge, 2);
            for (n, kw) in [(2, 25.0), (3, 0.0)] {
                (c.sequence, c.charge_limit) = (n, Limit::Kw(kw));
                b.c.accept(c, b.now).unwrap();
                b.run(1);
                assert_eq!((b.out.charge_limit_kw, b.out.grid_to_battery_kw), (kw, kw));
                assert_eq!(b.out.discharge_limit_kw, 150.0, "it is no limit on discharge");
                assert_ne!(b.c.status().limited_by & limited_by::FLUX_CHARGE, 0);
            }
            // It carries over, until the fallback.
            b.run(890);
            assert_eq!(b.out.charge_limit_kw, 0.0);
            b.run(15);
            assert_eq!(b.out.charge_limit_kw, most);
            // A full battery takes nothing from either.
            b.r.as_mut().unwrap().battery.charge_allowed_kw = 0.0;
            b.run(1);
            assert_eq!(b.out.charge_limit_kw, 0.0);
        }
    }

    #[test]
    fn last_limit_is_kept_if_lower_than_the_reduced_limit() {
        let mut b = Bench::running(Mode::MatchSolar);
        b.site_a = Some(10.0);
        b.run(2);
        b.site_a = None;
        b.run(10);
        close(b.grid(), 10.0 * 0.69 * 0.95);
    }

    #[test]
    fn a_lower_live_limit_applies_during_recovery() {
        let mut b = Bench::running(Mode::MatchSolar);
        b.site_a = None;
        b.run(5);
        b.site_a = Some(15.0);
        b.run(1);
        assert_eq!(b.state(), SiteState::Recovering);
        close(b.grid(), 15.0 * 0.69 * 0.95);
    }

    #[test]
    fn a_frozen_counter_is_a_lost_signal() {
        let mut b = Bench::running(Mode::MatchSolar);
        b.site_a = None;
        for _ in 0..5 {
            b.c.hear_site(both(160.0), b.counter, b.now);
            b.run(1);
        }
        assert_eq!(b.state(), SiteState::Reduced);
    }

    #[test]
    fn hold_time_counts_from_the_first_loss() {
        let mut b = Bench::running(Mode::MatchSolar);
        // Heard for one second in every ten: never healthy for long enough.
        for _ in 0..361 {
            b.site_a = None;
            b.run(9);
            b.site_a = Some(160.0);
            b.run(1);
        }
        b.site_a = None;
        b.run(5);
        assert_eq!(b.state(), SiteState::Stopped);
    }

    #[test]
    fn flux_silence_starts_the_fallback() {
        let mut b = Bench::running(Mode::FullCharge);
        let mut c = command(Mode::FullCharge, 2);
        c.import_limit = Limit::Kw(0.0);
        c.discharge_limit = Limit::Kw(0.0);
        b.c.accept(c, b.now).unwrap();
        b.run(800);
        assert_eq!(b.c.accept(c, b.now), Ok(false)); // a repeat does not restart the timer
        b.run(99);
        assert_eq!(b.c.status().control_state, ControlState::Following);
        assert_eq!(b.grid(), 0.0);
        b.run(2);
        let s = *b.c.status();
        assert_eq!(s.control_state, ControlState::Offline);
        assert_eq!(s.mode_in_effect, Mode::MatchSolar);
        close(s.import_limit_kw, REDUCED_KW);
        assert_eq!(s.discharge_limit_kw, 150.0);
        b.c.accept(command(Mode::Hold, 3), b.now).unwrap();
        b.run(1);
        assert_eq!(b.c.status().control_state, ControlState::Following);
        assert_eq!(b.c.status().mode_in_effect, Mode::Hold);
    }

    #[test]
    fn restart_keeps_limits_and_waits_for_the_site() {
        let mut c = command(Mode::MatchLoad, 7);
        c.import_limit = Limit::Kw(50.0);
        c.discharge_limit = Limit::Kw(20.0);
        let mut b = Bench::new(Saved { command: Some(c), ..Saved::default() });
        b.run(60);
        assert_eq!(b.grid(), 0.0);
        b.run(2);
        let s = *b.c.status();
        assert_eq!((s.import_limit_kw, s.discharge_limit_kw), (50.0, 20.0));
        assert_eq!(s.control_state, ControlState::Starting);
        assert_eq!(s.mode_in_effect, Mode::MatchSolar);
        b.run(900);
        assert_eq!(b.c.status().control_state, ControlState::Offline);
    }

    #[test]
    fn reserve_stops_discharge_in_every_mode() {
        for mode in Mode::ALL {
            let mut b = Bench::running(mode);
            b.r = Some(readings(40.0));
            b.run(1);
            assert_eq!(b.out.discharge_limit_kw, 0.0, "{mode:?}");
            assert_ne!(b.out.first, Source::Battery);
            b.r = Some(readings(41.5));
            b.run(1);
            assert_eq!(b.out.discharge_limit_kw, 0.0, "inside the margin");
            b.r = Some(readings(42.5));
            b.run(1);
            assert_eq!(b.out.discharge_limit_kw, 150.0);
        }
    }

    #[test]
    fn stop_energy_ends_the_mode_until_the_next_command() {
        for (mode, before, after) in
            [(Mode::FullCharge, 119.0, 120.0), (Mode::MatchLoad, 121.0, 120.0)]
        {
            let mut b = Bench::running(mode);
            let mut c = command(mode, 2);
            c.stop_energy = Some(120.0);
            b.c.accept(c, b.now).unwrap();
            b.r = Some(readings(before));
            b.run(1);
            assert_eq!(b.c.status().mode_in_effect, mode);
            b.r = Some(readings(after));
            b.run(1);
            assert_eq!(b.c.status().mode_in_effect, Mode::MatchSolar);
            b.r = Some(readings(before));
            b.run(5);
            assert_eq!(b.c.status().mode_in_effect, Mode::MatchSolar);
        }
    }

    #[test]
    fn full_discharge_acts_as_match_load() {
        let b = Bench::running(Mode::FullDischarge);
        assert_eq!(b.c.status().mode_in_effect, Mode::MatchLoad);
        assert_eq!(b.out.first, Source::Battery);
    }

    #[test]
    fn a_converter_that_ignores_its_limit_is_stopped() {
        let mut b = Bench::running(Mode::MatchSolar);
        let mut c = command(Mode::MatchSolar, 2);
        c.import_limit = Limit::Kw(20.0);
        b.c.accept(c, b.now).unwrap();
        let mut r = readings(100.0);
        r.grid.import_kw = 90.0;
        r.grid.current_a = [131.0; 3];
        b.r = Some(r);
        b.run(4);
        assert!(b.out.grid_enabled);
        b.run(2);
        assert!(!b.out.grid_enabled);
        assert_ne!(b.c.status().faults & faults::GRID_NOT_FOLLOWING, 0);
        assert_eq!(b.out.discharge_limit_kw, 150.0, "battery carries on");
        b.r = Some(readings(100.0));
        b.run(30);
        assert!(!b.out.grid_enabled, "stays stopped until cleared");
        assert!(b.c.saved().grid_not_following);
        b.c.clear_faults();
        b.run(1);
        assert!(b.out.grid_enabled);
    }

    #[test]
    fn stale_readings_stop_only_their_own_part() {
        let mut b = Bench::running(Mode::MatchSolar);
        let mut r = readings(100.0);
        r.grid.age_s = 3.0;
        b.r = Some(r);
        b.run(1);
        assert!(!b.out.grid_enabled && b.out.battery_enabled);
        r.grid.age_s = 0.0;
        r.battery.age_s = 3.0;
        b.r = Some(r);
        b.run(2);
        assert!(b.out.grid_enabled && !b.out.battery_enabled);
        b.r = None;
        b.run(4);
        assert!(!b.out.grid_enabled && !b.out.battery_enabled);
        assert_ne!(b.c.status().faults & faults::HARDWARE_LINK_LOST, 0);
        b.r = Some(readings(100.0));
        b.run(2);
        assert_eq!(b.c.status().faults, 0, "clears by itself");
    }

    #[test]
    fn a_dead_grid_is_not_offered_to_vehicles() {
        let mut b = Bench::running(Mode::MatchSolar);
        assert_eq!(b.out.vehicle_available_kw, 250.0);
        let mut r = readings(100.0);
        r.vehicle_demand_kw = 200.0;
        r.grid.voltage_v = [230.0, 0.0, 230.0];
        b.r = Some(r);
        b.run(1);
        assert_eq!((b.grid(), b.out.vehicle_available_kw), (0.0, 150.0));
        let s = *b.c.status();
        assert_eq!((s.vehicle_held_back_kw, s.faults), (50.0, 0));
        assert_ne!(s.limited_by & limited_by::NO_GRID, 0);
        b.r = Some(readings(100.0));
        b.run(2);
        assert_eq!(b.grid(), 100.0);
    }

    #[test]
    fn higher_limits_are_approached_at_the_ramp_rate() {
        let mut b = Bench::running(Mode::MatchSolar);
        b.c.s.ramp_up_a_per_s = 10.0;
        b.site_a = Some(0.0);
        b.run(1);
        assert_eq!(b.grid(), 0.0);
        b.site_a = Some(160.0);
        b.run(1);
        close(b.grid(), 10.0 * 0.69 * 0.95);
        assert_ne!(b.c.status().limited_by & limited_by::IMPORT_RAMP, 0);
        b.run(20);
        assert_eq!(b.grid(), 100.0);
    }

    #[test]
    fn counters_add_up() {
        let mut b = Bench::running(Mode::MatchSolar);
        let before = *b.c.counters();
        let mut r = readings(100.0);
        r.grid.import_kw = 36.0;
        r.vehicle_kw = 72.0;
        r.battery.power_kw = 36.0;
        b.r = Some(r);
        b.run(100);
        let c = *b.c.counters();
        close(c.import - before.import, 1.0);
        close(c.vehicles - before.vehicles, 2.0);
        close(c.boost - before.boost, 1.0);
        close(c.discharge - before.discharge, 1.0);
        assert_eq!(c.charge, before.charge);
    }

    #[test]
    fn the_lowest_export_limit_wins_and_none_passes_the_rating() {
        let mut b = Bench::running_on(exporter(), Mode::FullDischarge);
        b.site_a = Some(500.0);
        b.run(2);
        assert_eq!(b.c.status().mode_in_effect, Mode::FullDischarge);
        assert!(b.out.battery_to_grid);
        assert_eq!(b.out.export_limit_kw, 100.0);
        assert_ne!(b.c.status().limited_by & limited_by::EXPORT_RATING, 0);
        let mut c = command(Mode::FullDischarge, 2);
        c.export_limit = Limit::Kw(30.0);
        b.c.accept(c, b.now).unwrap();
        b.run(300);
        assert_eq!((b.out.export_limit_kw, b.grid()), (30.0, 100.0));
        b.site_a = Some(10.0);
        b.run(1);
        close(b.out.export_limit_kw, 10.0 * 0.69 * 0.95);
        assert_ne!(b.c.status().limited_by & limited_by::SITE_EXPORT, 0);
    }

    #[test]
    fn a_device_that_cannot_export_never_does() {
        for mode in Mode::ALL {
            let b = Bench::running(mode);
            assert_eq!(b.out.export_limit_kw, 0.0);
            assert!(!b.out.battery_to_grid);
            let export = limited_by::FLUX_EXPORT
                | limited_by::SITE_EXPORT
                | limited_by::EXPORT_RATING
                | limited_by::EXPORT_RAMP;
            assert_eq!(b.c.status().limited_by & export, 0, "nothing to report about export");
        }
    }

    #[test]
    fn lost_contact_reduces_export_then_stops_it() {
        let reduced = 20.0 * 0.69 * 0.95;
        let mut b = Bench::running_on(exporter(), Mode::FullDischarge);
        b.site_a = None;
        b.run(4);
        assert_eq!(b.state(), SiteState::Reduced);
        close(b.out.export_limit_kw, reduced);
        b.run(3600);
        assert_eq!((b.state(), b.out.export_limit_kw), (SiteState::Stopped, 0.0));

        // Flux lost, site healthy: the fallback uses the same reduced limit.
        let mut b = Bench::running_on(exporter(), Mode::FullDischarge);
        b.run(900);
        assert_eq!(b.c.status().mode_in_effect, Mode::MatchSolar);
        close(b.out.export_limit_kw, reduced);
        assert!(!b.out.battery_to_grid);
    }

    #[test]
    fn a_dead_grid_or_a_new_device_exports_nothing() {
        let mut b = Bench::on(exporter(), Saved::default());
        b.run(120);
        assert_eq!(b.out.export_limit_kw, 0.0);
        let mut b = Bench::running_on(exporter(), Mode::FullDischarge);
        let mut r = readings(100.0);
        r.grid.voltage_v = [0.0; 3];
        b.r = Some(r);
        b.run(1);
        assert_eq!(b.out.export_limit_kw, 0.0);
    }

    #[test]
    fn export_stops_at_the_reserve() {
        let mut b = Bench::running_on(exporter(), Mode::FullDischarge);
        b.r = Some(readings(40.0));
        b.run(1);
        assert_eq!(b.c.status().mode_in_effect, Mode::MatchSolar);
        assert_eq!(b.out.discharge_limit_kw, 0.0);
        assert!(!b.out.battery_to_grid);
    }

    #[test]
    fn with_no_vehicle_outputs_there_is_no_load_to_match() {
        let b = Bench::running_on(exporter(), Mode::MatchLoad);
        assert_eq!(b.c.status().mode_in_effect, Mode::Hold);
        let b =
            Bench::running_on(Settings { grid_export_kw: 0.0, ..exporter() }, Mode::FullDischarge);
        assert_eq!(b.c.status().mode_in_effect, Mode::Hold);
    }

    #[test]
    fn a_converter_that_exports_too_much_is_stopped() {
        let mut b = Bench::running_on(exporter(), Mode::FullDischarge);
        let mut c = command(Mode::FullDischarge, 2);
        c.export_limit = Limit::Kw(20.0);
        b.c.accept(c, b.now).unwrap();
        let mut r = readings(100.0);
        r.grid.import_kw = -90.0;
        r.grid.current_a = [131.0; 3];
        b.r = Some(r);
        b.run(6);
        assert!(!b.out.grid_enabled);
        assert_ne!(b.c.status().faults & faults::GRID_NOT_FOLLOWING, 0);
    }

    #[test]
    fn export_has_its_own_counter() {
        let mut b = Bench::running_on(exporter(), Mode::FullDischarge);
        let mut r = readings(100.0);
        r.grid.import_kw = -36.0;
        b.r = Some(r);
        b.run(100);
        close(b.c.counters().export, 1.0);
        assert_eq!(b.c.counters().import, 0.0);
    }
}
