//! The acceptance tests of docs/SPEC.md, section 12.
//!
//! They use only Modbus, and take expected values from the specification and from the ratings the
//! device reports, never from the control logic itself.

use crate::device::{Connector, Device, Identity, Live, Order, SiteController};
use crate::line;
use fluxnode_core::faults::*;
use fluxnode_core::Limit::{self, *};
use fluxnode_core::Mode;
use fluxnode_modbus::client::{Client, Error};
use fluxnode_modbus::map::*;
use std::fmt::Write as _;
use std::time::{Duration, Instant};

enum Failure {
    Failed(String),
    Skipped(String),
}
use Failure::*;

impl From<Error> for Failure {
    fn from(e: Error) -> Self {
        Failed(format!("lost Modbus: {e}"))
    }
}

type Outcome = Result<(), Failure>;
type Test = fn(&mut Bench) -> Outcome;

/// Steady readings may differ from the figures in the specification by this much, for the device's
/// own consumption and rounding.
const NEAR_KW: f64 = 2.0;

macro_rules! check {
    ($ok:expr, $($text:tt)+) => {
        // A comparison with a missing number (NaN) is false, and so fails.
        let ok: bool = $ok;
        if !ok { return Err(Failed(format!($($text)+))); }
    };
}

struct Bench {
    u: Device,
    at: String,
    unit_id: u8,
    id: Identity,
    /// The device reports its timers. Otherwise the normal ones are assumed.
    own_times: bool,
    site: SiteController,
    max_wait: f64,
}

const TESTS: &[(&str, &str, Test)] = &[
    ("T-01", "the worked examples", t01),
    ("T-02", "power in equals power out", t02),
    ("T-03", "limits hold as cars and sun change", t03),
    ("T-04", "bad and repeated commands", t04),
    ("T-05", "limits hold until changed", t05),
    ("T-06", "stop energy", t06),
    ("T-07", "the reserve holds in every mode", t07),
    ("T-08", "mode changes do not interrupt charging", t08),
    ("T-09", "site signal lost: reduced limit in time", t09),
    ("T-10", "site signal stays lost: no grid import", t10),
    ("T-11", "site signal returns", t11),
    ("T-12", "Flux goes quiet: the fallback", t12),
    ("T-14", "Modbus requests that must be refused", t14),
    ("T-15", "a grid converter that ignores its limit", t15),
    ("T-16", "loss of grid, battery, readings and hardware", t16),
    ("T-18", "the grid trip input", t18),
    ("T-20", "energy counters", t20),
    ("T-21", "the worked examples of export", t21),
    ("T-22", "export stays within every limit", t22),
    ("T-23", "lost contact: export reduced in time, then none", t23),
    ("T-24", "a device that cannot export never does", t24),
    ("T-26", "the battery charge limit", t26),
];

/// Tests this client cannot run, and where they are covered.
const ELSEWHERE: &[(&str, &str)] = &[
    ("T-13", "restart: cargo test -p fluxnode, or by hand"),
    ("T-17", "the node stopped: by hand, on real hardware"),
    ("T-19", "conflicting settings: cargo test -p fluxnode"),
];

pub fn run(
    mut u: Device,
    at: &str,
    unit_id: u8,
    only: Option<String>,
    max_wait: f64,
    report: Option<String>,
) -> Result<bool, String> {
    let only: Vec<&str> = only.as_deref().map_or(vec![], |o| o.split(',').collect());
    if let Some(o) = only.iter().find(|o| !TESTS.iter().any(|t| t.0 == **o)) {
        return Err(format!("there is no test {o} for this client to run"));
    }
    let id = u.identity().map_err(|e| e.to_string())?;
    let known = |v: Option<String>| v.unwrap_or("not reported".into());
    let mut text = format!(
        "Flux Node acceptance tests\nFlux Node {}, settings {}, {} hardware\n\n",
        known(id.software()),
        known(id.checksum()),
        if id.features & features::SIMULATOR != 0 { "virtual" } else { "real" }
    );
    print!("{text}");
    let site = SiteController::start(at, unit_id, id.max_import_a, id.max_import_a)
        .map_err(|e| e.to_string())?;
    let own_times = !id.signal_timeout_s.is_nan() && !id.command_timeout_s.is_nan();
    let id = id.or_normal_times();
    let mut bench = Bench { u, at: at.into(), unit_id, id, own_times, site, max_wait };

    let (mut passed, mut failed, mut skipped) = (0, 0, 0);
    for (name, what, test) in TESTS {
        if !only.is_empty() && !only.contains(name) {
            continue;
        }
        let started = Instant::now();
        let outcome = bench.prepare().and_then(|()| test(&mut bench));
        let took = started.elapsed().as_secs();
        let result = match outcome {
            Ok(()) => {
                passed += 1;
                format!("PASS  {name}  {what} ({took} s)\n")
            }
            Err(Skipped(why)) => {
                skipped += 1;
                format!("SKIP  {name}  {what}: {why}\n")
            }
            Err(Failed(why)) => {
                failed += 1;
                format!("FAIL  {name}  {what}: {why}\n")
            }
        };
        print!("{result}");
        text += &result;
    }
    let _ = bench.tidy();
    let mut end = String::new();
    if only.is_empty() {
        for (name, why) in ELSEWHERE {
            let _ = writeln!(end, "----  {name}  not run here: {why}");
        }
    }
    let _ = writeln!(end, "\n{passed} passed, {failed} failed, {skipped} skipped");
    print!("{end}");
    text += &end;
    if let Some(path) = report {
        std::fs::write(&path, text).map_err(|e| format!("{path}: {e}"))?;
        println!("report written to {path}");
    }
    Ok(failed == 0 && passed > 0)
}

impl Bench {
    fn simulated(&mut self) -> Outcome {
        if self.id.features & features::SIMULATOR == 0 {
            return Err(Skipped("needs virtual hardware; do it by hand on a real device".into()));
        }
        // These tests check the optional registers too.
        let l = self.u.live()?;
        let optional = [l.own, l.demand, l.available, l.held_back, l.energy[0]];
        if !self.own_times || optional.iter().any(|v| v.is_nan()) {
            return Err(Skipped("the simulator does not report the optional registers".into()));
        }
        Ok(())
    }

    /// Most tests need cars to draw power.
    fn with_cars(&mut self) -> Outcome {
        self.simulated()?;
        if self.id.vehicle_kw == 0.0 {
            return Err(Skipped("this device has no chargers".into()));
        }
        Ok(())
    }

    fn exports(&mut self) -> Outcome {
        self.simulated()?;
        if self.id.export_kw == 0.0 {
            return Err(Skipped("this device cannot export".into()));
        }
        Ok(())
    }

    fn patience(&self, seconds: f64) -> Outcome {
        if seconds > self.max_wait {
            return Err(Skipped(format!(
                "needs a wait of {seconds:.0} s; allow it with --max-wait"
            )));
        }
        Ok(())
    }

    fn tidy(&mut self) -> Outcome {
        if self.id.features & features::SIMULATOR != 0 {
            self.u.fail(0)?;
            self.u.car_leaves(Connector::A)?;
            self.u.car_leaves(Connector::B)?;
            self.u.sun(0.0)?;
            self.u.battery_level(self.id.capacity * 0.6)?;
        }
        self.u.clear_faults()?;
        self.command(Mode::MatchSolar, Unlimited, Unlimited)
    }

    /// Every test starts from here: no cars, no sun, no faults, and full grid power allowed.
    fn prepare(&mut self) -> Outcome {
        self.site.set_quiet(false);
        self.site.set_frozen(false);
        self.site.set_import_amps(self.id.max_import_a);
        self.site.set_export_amps(self.id.max_import_a);
        self.tidy()?;
        let full = self.full_import();
        let limit = self.id.recovery_s + 30.0;
        if limit > self.max_wait + 30.0 {
            self.patience(self.id.recovery_s)?;
        }
        self.wait("a healthy start", limit, |l| {
            l.site == 1 && l.faults == 0 && l.import_limit >= full - NEAR_KW && l.vehicles < 1.0
        })?;
        Ok(())
    }

    /// The import limit with nothing but the device's and the site's ratings in the way.
    fn full_import(&self) -> f64 {
        self.id.import_kw.min(self.id.max_import_a * 0.65)
    }

    fn command(&mut self, mode: Mode, import: Limit, discharge: Limit) -> Outcome {
        self.u.command(mode, import, discharge, None)?;
        Ok(())
    }

    fn export(&mut self, mode: Mode, export: Limit, discharge: Limit) -> Outcome {
        let (import, charge) = (Unlimited, Unlimited);
        self.u.order(&Order { mode, import, export, charge, discharge, stop: None })?;
        Ok(())
    }

    fn cars(&mut self, kw: f64) -> Outcome {
        if kw > 0.0 {
            self.u.car_arrives(Connector::A, kw, None)?;
        } else {
            self.u.car_leaves(Connector::A)?;
        }
        Ok(())
    }

    /// Waits for two readings in a row, from different cycles, that satisfy `ok`.
    fn wait(
        &mut self,
        what: &str,
        limit_s: f64,
        ok: impl Fn(&Live) -> bool,
    ) -> Result<Live, Failure> {
        let end = Instant::now() + Duration::from_secs_f64(limit_s);
        let mut last = None;
        loop {
            let l = self.u.live()?;
            if ok(&l) {
                if last.is_some_and(|u| u != l.uptime) {
                    return Ok(l);
                }
                last = last.or(Some(l.uptime));
            } else {
                last = None;
            }
            check!(Instant::now() < end, "waited {limit_s:.0} s for {what}, but: {}", line(&l));
            std::thread::sleep(Duration::from_millis(200));
        }
    }

    /// Checks every reading for a time.
    fn always(&mut self, what: &str, seconds: f64, ok: impl Fn(&Live) -> bool) -> Outcome {
        let end = Instant::now() + Duration::from_secs_f64(seconds);
        while Instant::now() < end {
            let l = self.u.live()?;
            check!(ok(&l), "{what} did not hold: {}", line(&l));
            std::thread::sleep(Duration::from_millis(200));
        }
        Ok(())
    }
}

fn near(a: f64, b: f64) -> bool {
    (a - b).abs() <= NEAR_KW
}

fn balanced(l: &Live) -> bool {
    (l.grid + l.solar + l.battery - l.vehicles - l.own).abs() <= 0.5
}

fn t01(b: &mut Bench) -> Outcome {
    b.simulated()?;
    let i = &b.id;
    let ratings =
        (i.import_kw, i.converter_kw, i.charge_kw, i.discharge_kw, i.solar_kw, i.vehicle_kw);
    if ratings != (100.0, 150.0, 100.0, 150.0, 30.0, 250.0) || i.export_kw != 0.0 {
        return Err(Skipped("the examples are for the device in vendors/example.toml".into()));
    }
    // Mode, import limit, battery limit, cars want, sun; cars get, grid, battery.
    type Row = (Mode, Limit, Limit, f64, f64, f64, f64, f64);
    let rows: &[Row] = &[
        (Mode::Hold, Unlimited, Unlimited, 200., 20., 200., 100., 80.),
        (Mode::Hold, Unlimited, Kw(0.), 200., 20., 120., 100., 0.),
        (Mode::Hold, Unlimited, Unlimited, 60., 30., 60., 30., 0.),
        (Mode::Hold, Unlimited, Unlimited, 0., 20., 0., 0., 0.),
        (Mode::MatchSolar, Unlimited, Unlimited, 60., 30., 60., 60., -30.),
        (Mode::MatchSolar, Unlimited, Kw(0.), 200., 30., 130., 100., 0.),
        (Mode::MatchSolar, Kw(0.), Kw(0.), 120., 20., 20., 0., 0.),
        (Mode::MatchLoad, Kw(0.), Unlimited, 120., 0., 120., 0., 120.),
        (Mode::MatchLoad, Unlimited, Kw(70.), 120., 0., 120., 50., 70.),
        (Mode::MatchLoad, Unlimited, Unlimited, 200., 20., 200., 50., 130.),
        (Mode::FullCharge, Kw(50.), Unlimited, 0., 0., 0., 50., -50.),
        (Mode::FullCharge, Unlimited, Unlimited, 40., 30., 40., 100., -90.),
        (Mode::FullCharge, Unlimited, Unlimited, 180., 0., 180., 100., 80.),
    ];
    for (n, (mode, grid, battery, want, sun, cars, from_grid, net)) in rows.iter().enumerate() {
        b.cars(*want)?;
        b.u.sun(*sun)?;
        b.command(*mode, *grid, *battery)?;
        b.wait(&format!("example {}", n + 1), 12.0, |l| {
            l.mode == *mode as u16
                && near(l.vehicles, *cars)
                && near(l.grid, *from_grid)
                && near(l.battery, *net)
        })?;
    }
    b.cars(80.0)?;
    b.u.sun(0.0)?;
    b.command(Mode::FullDischarge, Unlimited, Unlimited)?;
    b.wait("full-discharge to act as match-load", 8.0, |l| {
        l.mode_requested == 2 && l.mode == 3 && near(l.battery, 80.0) && near(l.grid, 0.0)
    })?;
    Ok(())
}

fn t02(b: &mut Bench) -> Outcome {
    b.simulated()?;
    for mode in Mode::ALL {
        b.command(mode, Unlimited, Unlimited)?;
        for (cars, sun) in [(0.0, b.id.solar_kw), (b.id.vehicle_kw, 5.0), (30.0, b.id.solar_kw)] {
            b.cars(cars)?;
            b.u.sun(sun)?;
            let export = b.id.export_kw;
            b.always("power in equal to power out", 2.0, |l| {
                balanced(l) && l.grid >= -export - NEAR_KW && (export > 0.0 || l.grid >= 0.0)
            })?;
        }
    }
    Ok(())
}

fn t03(b: &mut Bench) -> Outcome {
    b.with_cars()?;
    let (grid, battery) = (b.id.import_kw * 0.5, b.id.discharge_kw * 0.3);
    for mode in [Mode::FullCharge, Mode::MatchLoad, Mode::Hold, Mode::MatchSolar] {
        b.command(mode, Kw(grid), Kw(battery))?;
        b.wait("the limits to apply", 8.0, |l| {
            l.mode == mode as u16 && l.grid <= grid + NEAR_KW && l.battery <= battery + NEAR_KW
        })?;
        for (cars, sun) in [
            (b.id.vehicle_kw, 0.0),
            (10.0, b.id.solar_kw),
            (b.id.vehicle_kw, b.id.solar_kw),
            (0.0, 0.0),
        ] {
            b.cars(cars)?;
            b.u.sun(sun)?;
            b.always("both limits", 2.0, |l| {
                l.grid <= grid + NEAR_KW
                    && l.battery <= battery + NEAR_KW
                    && l.vehicles <= l.available + NEAR_KW
            })?;
        }
    }
    // The site's limit is held in amps, on the most loaded phase.
    b.cars(b.id.vehicle_kw)?;
    b.command(Mode::MatchSolar, Unlimited, Unlimited)?;
    let amps = b.id.max_import_a * 0.4;
    b.site.set_import_amps(amps);
    b.wait("the site limit", 8.0, |l| {
        l.worst_a <= amps * 1.02 && l.worst_a > amps * 0.8 && l.limited_by & 2 != 0
    })?;
    b.always("the site limit", 3.0, |l| l.worst_a <= amps * 1.02)
}

fn t04(b: &mut Bench) -> Outcome {
    b.command(Mode::Hold, Kw(20.0), Kw(10.0))?;
    let kept = b.u.modbus.read(COMMAND.0, COMMAND.1)?;
    let next = kept[6].wrapping_add(1);
    let too_much = tenths(b.id.capacity + 10.0);
    let bad: [(&str, u16, Vec<u16>, u16); 6] = [
        ("one register", MODE, vec![4], 1),
        ("six registers", MODE, vec![4, NONE, NONE, NONE, NONE, NONE], 1),
        (
            "a write from the middle",
            TRADING_IMPORT_LIMIT,
            vec![NONE, NONE, NONE, NONE, NONE, next],
            1,
        ),
        ("an unknown mode", MODE, vec![6, NONE, NONE, NONE, NONE, NONE, next], 2),
        ("a stop energy above capacity", MODE, vec![1, NONE, NONE, NONE, NONE, too_much, next], 3),
        ("a sequence number used again", MODE, vec![1, NONE, NONE, NONE, NONE, NONE, kept[6]], 4),
    ];
    for (what, address, values, reason) in bad {
        match b.u.modbus.write(address, &values) {
            Err(Error::Exception(3)) => {}
            other => return Err(Failed(format!("{what}: expected exception 03, got {other:?}"))),
        }
        let got = b.u.modbus.read(REJECT_REASON, 1)?[0];
        check!(got == reason, "{what}: reject_reason {got}, expected {reason}");
        let now = b.u.modbus.read(COMMAND.0, COMMAND.1)?;
        check!(now == kept, "{what} changed the command to {now:?}");
    }
    b.u.modbus.write(MODE, &kept)?;
    check!(b.u.modbus.read(REJECT_REASON, 1)?[0] == 0, "a repeat of the last command was refused");
    b.wait("the good command to stay in force", 5.0, |l| {
        l.mode == Mode::Hold as u16 && l.import_limit <= 20.1 && l.discharge_limit <= 10.1
    })?;
    Ok(())
}

fn t05(b: &mut Bench) -> Outcome {
    b.command(Mode::MatchSolar, Kw(0.0), Kw(0.0))?;
    b.wait("limits of zero", 5.0, |l| l.import_limit == 0.0 && l.discharge_limit == 0.0)?;
    // An incomplete write must not turn a zero into unlimited.
    let _ = b.u.modbus.write(TRADING_IMPORT_LIMIT, &[NONE]);
    let hold = (b.id.command_timeout_s - 8.0).clamp(1.0, 8.0);
    b.always("limits of zero", hold, |l| l.import_limit == 0.0 && l.discharge_limit == 0.0)?;
    b.command(Mode::MatchSolar, Unlimited, Unlimited)?;
    let full = b.full_import();
    b.wait("unlimited to apply", 30.0, |l| {
        l.import_limit > full - NEAR_KW && l.discharge_limit > 0.0
    })?;
    Ok(())
}

fn t06(b: &mut Bench) -> Outcome {
    b.simulated()?;
    let middle = (b.id.capacity * 0.6).round();
    b.u.battery_level(middle - 0.1)?;
    b.u.command(Mode::FullCharge, Unlimited, Unlimited, Some(middle))?;
    let some = (b.id.charge_kw * 0.3).min(50.0);
    b.wait("charging to start", 6.0, |l| l.mode == 1 && l.battery < -some)?;
    let l = b.wait("charging to stop", 15.0, |l| l.mode == 4 && near(l.battery, 0.0))?;
    check!(l.stored >= middle && l.stored < middle + 0.5, "stopped at {} kWh", l.stored);

    if b.id.vehicle_kw == 0.0 {
        return Ok(()); // no load to match
    }
    b.cars(80.0)?;
    b.u.battery_level(middle + 0.1)?;
    b.u.command(Mode::MatchLoad, Unlimited, Unlimited, Some(middle))?;
    b.wait("the battery to supply the car", 6.0, |l| l.mode == 3 && near(l.battery, 80.0))?;
    let l = b.wait("the grid to take over", 15.0, |l| {
        l.mode == 4 && near(l.grid, 80.0) && near(l.battery, 0.0) && near(l.vehicles, 80.0)
    })?;
    check!(l.stored <= middle && l.stored > middle - 0.5, "stopped at {} kWh", l.stored);
    Ok(())
}

fn t07(b: &mut Bench) -> Outcome {
    b.with_cars()?;
    let want = b.id.import_kw + 60.0;
    let reserve = b.id.reserve;
    for mode in [Mode::MatchLoad, Mode::Hold, Mode::MatchSolar, Mode::FullCharge] {
        b.u.battery_level(b.id.capacity * 0.6)?;
        b.cars(want)?;
        b.command(mode, Unlimited, Unlimited)?;
        b.wait("the battery to help", 8.0, |l| l.mode == mode as u16 && l.battery > 50.0)?;
        b.u.battery_level(reserve + 0.1)?;
        let full = b.id.import_kw;
        let l = b.wait("discharge to stop at the reserve", 20.0, |l| {
            l.discharge_limit == 0.0 && l.battery <= NEAR_KW && near(l.vehicles, full)
        })?;
        check!(l.stored > reserve - 0.3, "{} fell to {} kWh", mode.name(), l.stored);
        check!(l.held_back > 50.0, "power held back is not reported");
    }
    Ok(())
}

fn t08(b: &mut Bench) -> Outcome {
    b.with_cars()?;
    b.cars(60.0)?;
    b.u.sun(b.id.solar_kw)?;
    b.wait("the car to charge", 6.0, |l| near(l.vehicles, 60.0))?;
    for mode in Mode::ALL.into_iter().chain([Mode::Hold, Mode::FullCharge, Mode::MatchLoad]) {
        b.command(mode, Unlimited, Unlimited)?;
        b.always("steady charging", 2.5, |l| near(l.vehicles, 60.0))?;
    }
    Ok(())
}

/// Seconds allowed from the last good signal to the device being inside its reduced limit.
fn reduce_within(i: &Identity) -> f64 {
    i.signal_timeout_s + 1.0 + 0.1 + i.response_s
}

fn t09(b: &mut Bench) -> Outcome {
    b.with_cars()?;
    let within = reduce_within(&b.id);
    b.patience(within + b.id.recovery_s)?;
    let amps = b.id.reduced_import_a;
    for frozen in [false, true] {
        b.cars(b.id.vehicle_kw)?;
        b.command(Mode::MatchSolar, Unlimited, Unlimited)?;
        b.wait("import above the reduced limit", b.id.recovery_s + 15.0, |l| {
            l.site == 1 && l.worst_a > amps * 1.2
        })?;
        if frozen {
            b.site.set_frozen(true);
        } else {
            b.site.set_quiet(true);
        }
        // The last good signal went out no later than this.
        let quiet = Instant::now();
        std::thread::sleep(Duration::from_secs_f64(b.id.signal_timeout_s * 0.5));
        let early = b.u.live()?;
        check!(early.site == 1, "the signal was given up too soon: {}", line(&early));
        // Allows for the live block being up to one cycle old.
        let left = within + 1.2 - quiet.elapsed().as_secs_f64();
        std::thread::sleep(Duration::from_secs_f64(left.max(0.0)));
        let l = b.u.live()?;
        check!(l.site == 2, "the loss was not reported: {}", line(&l));
        check!(l.worst_a <= amps * 1.02, "still {} A after {within:.1} s", l.worst_a);
        check!(l.worst_a > amps * 0.8, "the reduced limit is not being used: {} A", l.worst_a);
        check!(
            l.mode == Mode::MatchSolar as u16 && l.battery > 50.0,
            "the battery did not carry on"
        );
        b.site.set_quiet(false);
        b.site.set_frozen(false);
    }
    // A Flux limit that is already lower must not rise to the reduced limit.
    b.command(Mode::MatchSolar, Kw(5.0), Unlimited)?;
    b.wait("recovery", b.id.recovery_s + 10.0, |l| l.site == 1 && l.import_limit <= 5.1)?;
    b.site.set_quiet(true);
    b.always("the lower Flux limit", (within + 1.0).min(b.id.hold_s), |l| l.import_limit <= 5.1)
}

fn t10(b: &mut Bench) -> Outcome {
    b.with_cars()?;
    b.patience(b.id.hold_s)?;
    b.cars(80.0)?;
    b.site.set_quiet(true);
    b.wait("the reduced limit", reduce_within(&b.id) + 2.0, |l| l.site == 2 && l.grid > 10.0)?;
    // Keep Flux in contact: this test is about the site signal alone.
    b.command(Mode::MatchSolar, Unlimited, Unlimited)?;
    b.wait("grid import to stop", b.id.hold_s + 5.0, |l| {
        l.site == 3 && l.grid == 0.0 && l.import_limit == 0.0 && near(l.vehicles, 80.0)
    })?;
    Ok(())
}

fn t11(b: &mut Bench) -> Outcome {
    b.with_cars()?;
    let recovery = b.id.recovery_s;
    b.patience(recovery * 3.0)?;
    b.cars(b.id.vehicle_kw)?;
    let amps = b.id.reduced_import_a;
    b.site.set_quiet(true);
    b.wait("the reduced limit", reduce_within(&b.id) + 2.0, |l| {
        l.site == 2 && l.worst_a <= amps * 1.02
    })?;
    // A return that does not last must not count.
    b.site.set_quiet(false);
    b.always("the reduced limit in recovery", recovery * 0.6, |l| l.worst_a <= amps * 1.02)?;
    b.site.set_quiet(true);
    std::thread::sleep(Duration::from_secs_f64(b.id.signal_timeout_s + 1.5));
    b.site.set_quiet(false);
    // Keep Flux in contact: this test is about the site signal alone.
    b.command(Mode::MatchSolar, Unlimited, Unlimited)?;
    b.always("the reduced limit after a break", recovery - 1.0, |l| {
        l.site != 1 && l.worst_a <= amps * 1.02
    })?;
    b.wait("full power again", 20.0, |l| l.site == 1 && l.worst_a > amps * 1.5)?;
    Ok(())
}

fn t12(b: &mut Bench) -> Outcome {
    b.with_cars()?;
    let timeout = b.id.command_timeout_s;
    b.patience(timeout)?;
    b.cars(b.id.vehicle_kw)?;
    b.u.command(Mode::FullCharge, Kw(0.0), Kw(0.0), None)?;
    let sent = Instant::now();
    b.wait("both limits at zero", 5.0, |l| {
        l.control == 1 && l.grid == 0.0 && near(l.vehicles, 0.0)
    })?;
    // Repeating the same command is not contact with Flux.
    let same = b.u.modbus.read(COMMAND.0, COMMAND.1)?;
    let left = timeout - 1.5 - sent.elapsed().as_secs_f64();
    b.u.modbus.write(COMMAND.0, &same)?;
    b.always("the last limits", left.max(0.0), |l| l.control == 1 && l.import_limit == 0.0)?;
    let amps = b.id.reduced_import_a;
    b.wait("the fallback", 12.0, |l| {
        l.control == 2
            && l.mode == Mode::MatchSolar as u16
            && l.worst_a > amps * 0.8
            && l.battery > 50.0
    })?;
    b.always("the reduced limit in the fallback", 3.0, |l| l.worst_a <= amps * 1.02)?;
    b.command(Mode::Hold, Unlimited, Unlimited)?;
    b.wait("the next command to end it", 3.0, |l| l.control == 1 && l.mode == Mode::Hold as u16)?;
    Ok(())
}

fn t14(b: &mut Bench) -> Outcome {
    let refused = |r: Result<Vec<u8>, Error>, code: u8, what: &str| match r {
        Err(Error::Exception(c)) if c == code => Ok(()),
        other => Err(Failed(format!("{what}: expected exception {code:02}, got {other:?}"))),
    };
    let mut c = Client::connect(&b.at, b.unit_id)?;
    refused(c.request(&[4, 0, 200, 0, 1]), 1, "read input registers")?;
    refused(c.request(&[6, 0, 100, 0, 1]), 1, "write single register")?;
    refused(c.request(&[3, 0, 50, 0, 1]), 2, "read an address that does not exist")?;
    refused(c.request(&[3, 0, 200, 0, 60]), 2, "read past the end of a block")?;
    refused(c.request(&[3, 0, 200, 0, 0]), 3, "read nothing")?;
    refused(c.request(&[16, 0, 200, 0, 1, 2, 0, 0]), 2, "write a status register")?;
    refused(c.request(&[16, 0, 9, 0, 1, 2, 0, 0]), 2, "write a setting")?;
    refused(c.request(&[16, 0, 120, 0, 2, 4, 0, 0, 0, 1]), 3, "write part of the site signal")?;
    for limits in [[255, 255, 0, 0], [0, 0, 255, 255]] {
        let [a, b, c_, d] = limits;
        let write = [16, 0, 120, 0, 3, 6, a, b, c_, d, 0, 1];
        refused(c.request(&write), 3, "an unlimited site signal")?;
    }
    refused(c.request(&[16, 0, 130, 0, 1, 2, 0, 9]), 3, "clear faults with the wrong value")?;
    let mut wrong = Client::connect(&b.at, b.unit_id.wrapping_add(1))?;
    refused(wrong.request(&[3, 0, 0, 0, 1]), 11, "the wrong unit id")?;
    // Several clients on one machine work side by side.
    check!(c.read(MAP_ID_REG, 1)?[0] == MAP_ID, "a second client was not served");
    b.command(Mode::Hold, Unlimited, Unlimited)?;
    check!(c.read(MODE, 1)?[0] == Mode::Hold as u16, "one client cannot see another's command");
    Ok(())
}

fn t15(b: &mut Bench) -> Outcome {
    b.with_cars()?;
    let limit = b.id.import_kw * 0.2;
    b.cars(b.id.vehicle_kw)?;
    b.wait("full import", 8.0, |l| l.grid > limit * 3.0)?;
    b.u.fail(failures::GRID_IGNORES_LIMIT)?;
    b.command(Mode::MatchSolar, Kw(limit), Unlimited)?;
    // FN-025 allows the response time plus a second. Add a cycle each for the command, for noticing
    // and for acting, then the converter's own response, then this client's second reading.
    let allowed = (b.id.response_s + 1.0) + 3.0 + b.id.response_s + 2.0;
    let l = b.wait("the grid converter to be stopped", allowed, |l| {
        l.faults & GRID_NOT_FOLLOWING != 0 && l.grid == 0.0
    })?;
    check!(l.vehicles > 50.0, "the battery did not carry on: {}", line(&l));
    b.u.fail(0)?;
    b.always("the fault until it is cleared", 3.0, |l| l.faults & GRID_NOT_FOLLOWING != 0)?;
    b.u.clear_faults()?;
    b.wait("the grid to return", 8.0, |l| l.faults == 0 && near(l.grid, limit))?;
    Ok(())
}

fn t16(b: &mut Bench) -> Outcome {
    b.with_cars()?;
    b.cars(80.0)?;
    let cases: [(&str, u16, u32, bool, bool); 5] = [
        // Name, failure, fault expected, grid works, battery works.
        ("grid down", failures::GRID_DOWN, 0, false, true),
        ("battery out", failures::BATTERY_OUT, BATTERY_UNAVAILABLE, true, false),
        ("grid reading frozen", failures::GRID_READING_FROZEN, GRID_READING_STALE, false, true),
        (
            "battery reading frozen",
            failures::BATTERY_READING_FROZEN,
            BATTERY_READING_STALE,
            true,
            false,
        ),
        ("hardware silent", failures::HARDWARE_SILENT, HARDWARE_LINK_LOST, false, false),
    ];
    for (name, failure, fault, grid, battery) in cases {
        b.command(Mode::MatchSolar, Unlimited, Unlimited)?;
        b.wait("a steady start", 12.0, |l| l.faults == 0 && near(l.grid, 80.0))?;
        b.u.fail(failure)?;
        b.wait(name, 10.0, |l| {
            let reported = fault == 0 || l.faults & fault != 0;
            // A frozen reading says nothing about the grid; the limit shows what was asked for.
            let grid_ok = if failure == failures::GRID_DOWN {
                l.grid == 0.0 && l.volts == 0.0 && l.import_limit == 0.0 && near(l.vehicles, 80.0)
            } else {
                (l.import_limit > 0.0) == grid
            };
            let battery_ok = (l.discharge_limit > 0.0) == battery;
            // With the hardware silent the old readings stay, so do not judge by them.
            let cars_ok = fault == HARDWARE_LINK_LOST || near(l.vehicles, 80.0);
            reported && grid_ok && battery_ok && cars_ok
        })?;
        b.u.fail(0)?;
        b.wait("recovery", 12.0, |l| l.faults == 0 && near(l.grid, 80.0))?;
    }
    Ok(())
}

fn t18(b: &mut Bench) -> Outcome {
    if b.id.features & features::GRID_TRIP_INPUT == 0 {
        return Err(Skipped("no grid trip input is fitted".into()));
    }
    b.with_cars()?;
    b.cars(80.0)?;
    b.wait("import", 8.0, |l| near(l.grid, 80.0))?;
    b.u.fail(failures::GRID_TRIP)?;
    b.wait("the battery to take over", 5.0, |l| {
        l.faults & GRID_TRIP_ACTIVE != 0 && l.grid == 0.0 && near(l.vehicles, 80.0)
    })?;
    b.u.fail(0)?;
    b.wait("the grid to return", 10.0, |l| l.faults == 0 && near(l.grid, 80.0))?;
    Ok(())
}

fn t20(b: &mut Bench) -> Outcome {
    b.with_cars()?;
    b.cars(b.id.import_kw + 60.0)?;
    b.u.sun(b.id.solar_kw)?;
    b.command(Mode::MatchSolar, Unlimited, Unlimited)?;
    let start = b.wait("steady power", 10.0, |l| l.battery > 20.0 && l.solar > 20.0)?;
    std::thread::sleep(Duration::from_secs(10));
    let end = b.u.live()?;
    let hours = f64::from(end.uptime - start.uptime) / 3600.0;
    let names = ["grid", "solar", "charge", "discharge", "vehicles", "boost", "export"];
    let power = [start.grid, start.solar, 0.0, start.battery, start.vehicles, start.battery, 0.0];
    for i in 0..names.len() {
        let got = end.energy[i] - start.energy[i];
        // One cycle either way, and one step of the register.
        let slack = power[i] * 1.5 / 3600.0 + 0.011;
        check!(
            (got - power[i] * hours).abs() <= slack,
            "{}: counted {got:.2} kWh, expected {:.2}",
            names[i],
            power[i] * hours
        );
    }
    Ok(())
}

fn t21(b: &mut Bench) -> Outcome {
    b.exports()?;
    let i = &b.id;
    let ratings =
        (i.import_kw, i.converter_kw, i.charge_kw, i.discharge_kw, i.solar_kw, i.export_kw);
    if ratings != (100.0, 100.0, 100.0, 100.0, 100.0, 100.0) || i.vehicle_kw != 0.0 {
        return Err(Skipped("the examples are for the device in vendors/ac-215-100.toml".into()));
    }
    // Mode asked for and in effect, export limit, battery limit, sun; grid, battery, solar used.
    type Row = (Mode, Mode, Limit, Limit, f64, f64, f64, f64);
    use Mode::*;
    let rows: &[Row] = &[
        (FullDischarge, FullDischarge, Unlimited, Unlimited, 0., -100., 100., 0.),
        (FullDischarge, FullDischarge, Unlimited, Unlimited, 60., -100., 40., 60.),
        (FullDischarge, FullDischarge, Kw(30.), Unlimited, 0., -30., 30., 0.),
        (FullDischarge, FullDischarge, Kw(30.), Unlimited, 60., -30., -30., 60.),
        (FullDischarge, FullDischarge, Unlimited, Kw(0.), 60., -60., 0., 60.),
        (MatchSolar, MatchSolar, Unlimited, Unlimited, 60., 0., -60., 60.),
        (Hold, Hold, Unlimited, Unlimited, 60., -60., 0., 60.),
        (Hold, Hold, Kw(20.), Unlimited, 60., -20., 0., 20.),
        (Hold, Hold, Kw(0.), Unlimited, 60., 0., 0., 0.),
        (MatchLoad, Hold, Unlimited, Unlimited, 60., -60., 0., 60.),
        (FullCharge, FullCharge, Unlimited, Unlimited, 60., 40., -100., 60.),
    ];
    for (n, (mode, effect, export, battery, sun, grid, net, solar)) in rows.iter().enumerate() {
        b.u.sun(*sun)?;
        b.export(*mode, *export, *battery)?;
        b.wait(&format!("example {}", n + 1), 12.0, |l| {
            l.mode_requested == *mode as u16
                && l.mode == *effect as u16
                && near(l.grid, *grid)
                && near(l.battery, *net)
                && near(l.solar, *solar)
        })?;
    }
    b.export(MatchSolar, Unlimited, Unlimited)?;
    b.u.battery_level(b.id.capacity)?;
    b.wait("solar to go out when the battery is full", 8.0, |l| {
        near(l.grid, -60.0) && near(l.battery, 0.0)
    })?;
    b.export(FullDischarge, Unlimited, Unlimited)?;
    b.u.sun(0.0)?;
    b.u.battery_level(b.id.reserve + 0.1)?;
    let reserve = b.id.reserve;
    let l = b.wait("export to stop at the reserve", 20.0, |l| {
        l.discharge_limit == 0.0 && l.grid >= 0.0 && near(l.battery, 0.0)
    })?;
    check!(l.stored > reserve - 0.3, "fell to {} kWh", l.stored);
    Ok(())
}

fn t22(b: &mut Bench) -> Outcome {
    b.exports()?;
    let most = b.id.export_kw;
    b.export(Mode::FullDischarge, Unlimited, Unlimited)?;
    b.wait("full export", 10.0, |l| near(l.grid, -most))?;
    b.export(Mode::FullDischarge, Kw(most + 50.0), Unlimited)?;
    for sun in [b.id.solar_kw, 0.0, b.id.solar_kw * 0.5] {
        b.u.sun(sun)?;
        b.always("the device's export rating", 2.0, |l| {
            l.grid >= -most - 0.1 && l.export_limit <= most
        })?;
    }
    let limit = most * 0.3;
    for mode in Mode::ALL {
        b.export(mode, Kw(limit), Unlimited)?;
        b.wait("the Flux limit", 6.0, |l| l.export_limit <= limit + 0.1 && l.grid >= -limit - 0.1)?;
        for sun in [0.0, b.id.solar_kw] {
            b.u.sun(sun)?;
            b.always("the Flux limit", 1.5, |l| l.grid >= -limit - 0.1)?;
        }
    }
    // The site's limits are in amps, and import and export are held apart.
    b.export(Mode::FullDischarge, Unlimited, Unlimited)?;
    let amps = 50.0;
    b.site.set_export_amps(amps);
    let l = b.wait("the site's export limit", 8.0, |l| {
        l.grid < -10.0 && l.worst_a <= amps * 1.02 && l.worst_a > amps * 0.8
    })?;
    check!(l.import_limit > b.full_import() - NEAR_KW, "the import limit fell too: {}", line(&l));
    b.site.set_export_amps(b.id.max_import_a);
    b.wait("full export", 10.0, |l| near(l.grid, -most))?;
    b.u.fail(failures::GRID_DOWN)?;
    b.wait("no export to a dead grid", 4.0, |l| l.grid == 0.0 && l.export_limit == 0.0)?;
    b.u.fail(0)?;
    b.wait("export to return", 15.0, |l| near(l.grid, -most))?;

    // A converter that ignores a lower limit is stopped (FN-025).
    b.u.fail(failures::GRID_IGNORES_LIMIT)?;
    b.export(Mode::FullDischarge, Kw(limit), Unlimited)?;
    b.wait("the grid converter to be stopped", 2.0 * b.id.response_s + 6.0, |l| {
        l.faults & GRID_NOT_FOLLOWING != 0 && l.grid == 0.0
    })?;
    b.u.fail(0)?;
    Ok(())
}

fn t23(b: &mut Bench) -> Outcome {
    b.exports()?;
    let within = reduce_within(&b.id);
    b.patience(b.id.hold_s.max(b.id.command_timeout_s))?;
    let (amps, most) = (b.id.reduced_export_a, b.id.export_kw);
    b.export(Mode::FullDischarge, Unlimited, Unlimited)?;
    b.wait("full export", 10.0, |l| near(l.grid, -most))?;
    b.site.set_quiet(true);
    let quiet = Instant::now();
    std::thread::sleep(Duration::from_secs_f64(b.id.signal_timeout_s * 0.5));
    let early = b.u.live()?;
    check!(early.site == 1 && near(early.grid, -most), "reduced too soon: {}", line(&early));
    let left = within + 1.2 - quiet.elapsed().as_secs_f64();
    std::thread::sleep(Duration::from_secs_f64(left.max(0.0)));
    let l = b.u.live()?;
    check!(l.site == 2 && l.worst_a <= amps * 1.02 + 0.5, "not reduced in time: {}", line(&l));
    check!(amps == 0.0 || l.grid < 0.0, "the reduced limit is not being used: {}", line(&l));
    b.export(Mode::FullDischarge, Unlimited, Unlimited)?;
    b.wait("export to stop", b.id.hold_s + 5.0, |l| {
        l.site == 3 && l.export_limit == 0.0 && l.grid >= 0.0
    })?;
    b.site.set_quiet(false);
    b.wait("export to return", b.id.recovery_s + 10.0, |l| l.site == 1 && near(l.grid, -most))?;

    // Flux quiet: solar that does not fit goes out only up to the reduced limit.
    b.export(Mode::FullDischarge, Unlimited, Unlimited)?;
    b.u.sun(b.id.solar_kw)?;
    b.u.battery_level(b.id.capacity)?;
    b.wait("the fallback", b.id.command_timeout_s + 5.0, |l| {
        l.control == 2 && l.mode == Mode::MatchSolar as u16 && l.worst_a <= amps * 1.02 + 0.5
    })?;
    Ok(())
}

fn t24(b: &mut Bench) -> Outcome {
    b.simulated()?;
    if b.id.export_kw > 0.0 {
        return Err(Skipped("this device can export".into()));
    }
    check!(b.id.features & features::EXPORT == 0, "it reports that it can export");
    for full in [false, true] {
        b.u.battery_level(b.id.capacity * if full { 1.0 } else { 0.6 })?;
        for mode in Mode::ALL {
            b.export(mode, Unlimited, Unlimited)?;
            for sun in [b.id.solar_kw, 0.0] {
                b.u.sun(sun)?;
                b.always("no export", 1.2, |l| l.grid >= 0.0 && l.export_limit == 0.0)?;
            }
        }
    }
    Ok(())
}

fn t26(b: &mut Bench) -> Outcome {
    b.simulated()?;
    let sun = b.id.solar_kw.min(b.id.charge_kw * 0.3);
    let exports = b.id.export_kw > 0.0;
    b.u.battery_level(b.id.capacity * 0.6)?;
    b.u.sun(sun)?;
    let charge = |b: &mut Bench, mode, charge| {
        let (import, export, discharge) = (Unlimited, Unlimited, Unlimited);
        b.u.order(&Order { mode, import, export, charge, discharge, stop: None })
    };
    // Solar and the grid together are held to it, and solar goes in first.
    for limit in [sun + 15.0, sun * 0.4, 0.0] {
        charge(b, Mode::FullCharge, Kw(limit))?;
        b.wait("full-charge within the charge limit", 10.0, |l| {
            near(l.battery, -limit) && l.charge_limit <= limit + 0.1 && l.limited_by & 1 << 13 != 0
        })?;
        b.always("the charge limit", 2.0, |l| l.battery >= -limit - NEAR_KW)?;
    }
    // Some solar is stored. The rest is exported, or switched off if it cannot be.
    let limit = sun * 0.4;
    charge(b, Mode::MatchSolar, Kw(limit))?;
    b.wait("match-solar within the charge limit", 10.0, |l| {
        let (out, used) = if exports { (sun - limit, sun) } else { (0.0, limit) };
        near(l.battery, -limit) && near(l.grid, -out) && near(l.solar, used)
    })?;
    if b.id.vehicle_kw > 0.0 {
        charge(b, Mode::MatchSolar, Kw(0.0))?;
        let want = b.id.import_kw + 50.0;
        b.cars(want)?;
        b.wait("the battery to supply cars at a charge limit of zero", 10.0, |l| {
            near(l.vehicles, want) && l.battery > 5.0
        })?;
        b.cars(0.0)?;
    }
    charge(b, Mode::MatchSolar, Unlimited)?;
    b.wait("unlimited to apply", 10.0, |l| near(l.battery, -sun))?;
    Ok(())
}
