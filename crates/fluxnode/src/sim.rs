//! Virtual hardware: a battery, a grid converter, solar and two vehicle connectors.
//!
//! It implements the same [`Hardware`] interface that real hardware does, so it also serves as the
//! worked example for a device's maker. It has no randomness: the test client decides when vehicles
//! arrive, how much sun there is and what fails, through the simulator registers.

use crate::config::{ControlLoop, SelfStop, WatchdogReset};
use fluxnode_core::{
    share_power, BatteryReading, GridReading, Hardware, HardwareError, PowerFlows, PowerInputs,
    Readings, Setpoints, Settings,
};
use fluxnode_modbus::map::failures;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// How often the hardware balances itself. Real hardware does this in milliseconds.
const TICK: Duration = Duration::from_millis(50);
/// Energy lost on the way into the battery, and again on the way out.
const EFFICIENCY: f64 = 0.97;
const POWER_FACTOR: f64 = 0.99;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Car {
    /// What the vehicle asks for; zero means nothing is connected.
    pub power_kw: f64,
    /// Energy still wanted, kWh. `None` means it never fills up.
    pub energy_kwh: Option<f64>,
    arrived_wanting: f64,
}

impl Car {
    pub fn new(power_kw: f64, energy_kwh: Option<f64>) -> Car {
        Car { power_kw, energy_kwh, arrived_wanting: energy_kwh.unwrap_or(0.0) }
    }

    /// Vehicles slow down over the last fifth of their charge.
    fn demand(&self) -> f64 {
        match self.energy_kwh {
            None => self.power_kw,
            Some(e) if e <= 0.0 => 0.0,
            Some(e) => self.power_kw * (e / (0.2 * self.arrived_wanting)).clamp(0.1, 1.0),
        }
    }
}

/// What the hardware has stopped by itself because it hears nothing from the node.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u16)]
pub enum Stopped {
    Nothing = 0,
    /// The node is on the device (FN-091).
    GridConverter = 1,
    /// The node runs remotely (FN-095).
    WholeDevice = 2,
}

/// What the hardware is really doing, whether or not the node can see it.
#[derive(Clone, Copy, Debug)]
pub struct Truth {
    pub control_loop: ControlLoop,
    pub silent_s: f64,
    pub stopped: Stopped,
    pub grid_kw: f64,
    pub battery_kw: f64,
    pub solar_kw: f64,
    pub vehicle_kw: f64,
    pub each_vehicle_kw: [f64; 2],
}

pub struct Sim {
    s: Settings,
    self_stop: SelfStop,
    own_kw: f64,
    pub cars: [Car; 2],
    /// Never more than the solar fitted: see `set_solar`.
    pub solar_kw: f64,
    pub stored_kwh: f64,
    pub failures: u16,
    /// The converter's present limit. It takes time to move.
    import_kw: f64,
    /// The same for power sent to the grid.
    export_kw: f64,
    flows: PowerFlows,
    own_from_grid: f64,
    setpoints: Option<Setpoints>,
    silent_s: f64,
    grid_seen: GridReading,
    battery_seen: BatteryReading,
}

impl Sim {
    pub fn new(
        s: Settings,
        self_stop: SelfStop,
        stored_kwh: f64,
        solar_kw: f64,
        own_kw: f64,
    ) -> Sim {
        let mut sim = Sim {
            s,
            self_stop,
            own_kw,
            cars: [Car::default(); 2],
            solar_kw: solar_kw.min(s.solar_kw),
            stored_kwh,
            failures: 0,
            import_kw: 0.0,
            export_kw: 0.0,
            flows: PowerFlows::default(),
            own_from_grid: 0.0,
            setpoints: None,
            silent_s: 0.0,
            grid_seen: GridReading {
                import_kw: 0.0,
                current_a: [0.0; 3],
                voltage_v: [230.0; 3],
                age_s: 0.0,
            },
            battery_seen: BatteryReading {
                power_kw: 0.0,
                stored_kwh,
                highest_cell_c: 25.0,
                charge_allowed_kw: 0.0,
                discharge_allowed_kw: 0.0,
                available: true,
                age_s: 0.0,
            },
        };
        sim.measure(0.0);
        sim
    }

    /// However bright the sun, the panels give no more than their size.
    pub fn set_solar(&mut self, kw: f64) {
        self.solar_kw = kw.min(self.s.solar_kw);
    }

    fn failing(&self, bit: u16) -> bool {
        self.failures & bit != 0
    }

    /// The watchdog, the trip device or the hardware's own check, whichever this device has.
    fn stopped(&self) -> Stopped {
        // Before the first setpoints there is nothing running to stop.
        if self.setpoints.is_none() || self.silent_s < self.self_stop.after_s {
            return Stopped::Nothing;
        }
        match self.self_stop.control_loop {
            ControlLoop::Device => Stopped::GridConverter,
            ControlLoop::Remote => Stopped::WholeDevice,
        }
    }

    pub fn truth(&self) -> Truth {
        Truth {
            control_loop: self.self_stop.control_loop,
            silent_s: self.silent_s,
            stopped: self.stopped(),
            grid_kw: self.grid_kw(),
            battery_kw: self.battery_kw(),
            solar_kw: self.flows.solar(),
            vehicle_kw: self.flows.vehicles(),
            each_vehicle_kw: self.given(),
        }
    }

    /// What each connector is giving. A shortage is shared in proportion to what they would take.
    fn given(&self) -> [f64; 2] {
        let each = self.connectors();
        let wanted: f64 = each.iter().sum();
        let share = if wanted > 0.0 { self.flows.vehicles() / wanted } else { 0.0 };
        each.map(|kw| kw * share)
    }

    /// Whether the node and the hardware can reach each other.
    fn out_of_reach(&self) -> bool {
        self.failing(failures::HARDWARE_SILENT)
    }

    /// Whether the node has stopped working through its cycle.
    pub fn node_hung(&self) -> bool {
        self.failing(failures::NODE_HUNG)
    }

    /// What the battery itself allows: it tapers near full, and stops at its minimum.
    fn battery_allows(&self) -> (f64, f64) {
        if self.failing(failures::BATTERY_OUT) {
            return (0.0, 0.0);
        }
        let room = self.s.capacity_kwh - self.stored_kwh;
        let taper = (room / (0.02 * self.s.capacity_kwh)).clamp(0.0, 1.0);
        let charge = if room < 0.01 { 0.0 } else { self.s.battery_charge_kw * taper.max(0.05) };
        let above = self.stored_kwh - self.s.minimum_energy_kwh;
        (charge, if above > 0.0 { self.s.battery_discharge_kw } else { 0.0 })
    }

    /// What each connector would give if nothing else limited it. Two vehicles share the converters
    /// between the connectors, so neither can have them all.
    fn connectors(&self) -> [f64; 2] {
        let d = self.cars.map(|c| c.demand());
        let most = if d.iter().all(|d| *d > 0.0) {
            self.s.vehicle_each_kw
        } else {
            self.s.vehicle_output_kw
        };
        d.map(|d| d.min(most))
    }

    fn demand(&self) -> f64 {
        self.connectors().iter().sum::<f64>().min(self.s.vehicle_output_kw)
    }

    fn solar_available(&self) -> f64 {
        // Solar enters at the battery, so it is lost with it.
        if self.failing(failures::BATTERY_OUT) {
            0.0
        } else {
            self.solar_kw
        }
    }

    pub fn advance(&mut self, dt: f64) {
        self.silent_s += dt;
        let stopped = self.stopped();
        let backstop = stopped != Stopped::Nothing;
        let asked = self.setpoints;

        // Grid converter: falls quickly, rises more slowly.
        let within = |kw: f64, amps: f64| kw.min(amps * 0.69 * POWER_FACTOR / PHASE_SPREAD[0]);
        let (mut import, mut export) = match asked {
            Some(a) if a.grid_enabled && !backstop => (
                within(a.import_limit_kw, a.import_limit_a),
                within(a.export_limit_kw, a.export_limit_a),
            ),
            _ => (0.0, 0.0),
        };
        let may_run = asked.is_some_and(|a| a.grid_enabled) && !backstop;
        if self.failing(failures::GRID_IGNORES_LIMIT) && may_run {
            (import, export) = (self.s.grid_import_kw, self.s.grid_export_kw);
        }
        let step = self.s.grid_import_kw * dt;
        self.import_kw = import.clamp(self.import_kw - step, self.import_kw + step / 2.0);
        self.export_kw = export.clamp(self.export_kw - step, self.export_kw + step / 2.0);
        if self.failing(failures::GRID_DOWN) || self.failing(failures::GRID_TRIP) {
            (self.import_kw, self.export_kw) = (0.0, 0.0);
        }

        let own = if self.import_kw >= self.own_kw { self.own_kw } else { 0.0 };
        self.own_from_grid = own;
        let (charge, discharge) = self.battery_allows();
        let on = asked.is_some_and(|a| a.battery_enabled) && !self.failing(failures::BATTERY_OUT);
        let asked = asked.filter(|_| stopped != Stopped::WholeDevice);
        // The charger keeps vehicles within what the node allows. A converter that ignores its limit is
        // only seen to do so if something draws the extra power.
        let vehicles = match asked {
            Some(a) if !self.failing(failures::GRID_IGNORES_LIMIT) => {
                self.demand().min(a.vehicle_available_kw)
            }
            _ => self.demand(),
        };
        self.flows = match asked {
            None => PowerFlows::default(),
            Some(a) => share_power(&PowerInputs {
                vehicle_demand: vehicles,
                solar_available: self.solar_available(),
                import_limit: self.import_kw - own,
                battery_converter: if on { self.s.battery_converter_kw } else { 0.0 },
                discharge_limit: a.discharge_limit_kw.min(discharge),
                charge_limit: if on {
                    a.charge_limit_kw.min(self.s.charge_with_solar(charge))
                } else {
                    0.0
                },
                first: a.first,
                grid_to_battery: a.grid_to_battery_kw.min(charge),
                store_solar: a.store_solar,
                export_limit: self.export_kw,
                battery_to_grid: a.battery_to_grid,
            }),
        };

        // Energy.
        let h = dt / 3600.0;
        let net = self.battery_kw();
        self.stored_kwh -= if net > 0.0 { net / EFFICIENCY } else { net * EFFICIENCY } * h;
        self.stored_kwh = self.stored_kwh.clamp(0.0, self.s.capacity_kwh);
        let given = self.given();
        for (car, kw) in self.cars.iter_mut().zip(given) {
            if let Some(e) = &mut car.energy_kwh {
                *e = (*e - kw * h).max(0.0);
            }
        }
        self.measure(dt);
    }

    /// The device runs its own cooling and controls from the battery when there is no grid power.
    fn battery_kw(&self) -> f64 {
        let off = self.failing(failures::BATTERY_OUT) || self.stopped() == Stopped::WholeDevice;
        let own = if off { 0.0 } else { self.own_kw };
        self.flows.battery() + own - self.own_from_grid.min(own)
    }

    fn grid_kw(&self) -> f64 {
        self.flows.grid() + self.own_from_grid - self.flows.battery_to_grid
    }

    fn measure(&mut self, dt: f64) {
        if self.failing(failures::GRID_READING_FROZEN) {
            self.grid_seen.age_s += dt;
        } else {
            let kw = self.grid_kw();
            let volts = if self.failing(failures::GRID_DOWN) { 0.0 } else { 230.0 };
            let amps = kw.abs() / (0.69 * POWER_FACTOR);
            self.grid_seen = GridReading {
                import_kw: kw,
                current_a: PHASE_SPREAD.map(|p| amps * p),
                voltage_v: [volts; 3],
                age_s: 0.0,
            };
        }
        if self.failing(failures::BATTERY_READING_FROZEN) {
            self.battery_seen.age_s += dt;
        } else {
            let (charge, discharge) = self.battery_allows();
            self.battery_seen = BatteryReading {
                power_kw: self.battery_kw(),
                stored_kwh: self.stored_kwh,
                highest_cell_c: 25.0 + self.battery_kw().abs() * 0.05,
                charge_allowed_kw: charge,
                discharge_allowed_kw: discharge,
                available: !self.failing(failures::BATTERY_OUT),
                age_s: 0.0,
            };
        }
    }

    fn readings(&self) -> Readings {
        Readings {
            grid: self.grid_seen,
            battery: self.battery_seen,
            solar_kw: self.flows.solar(),
            solar_available_kw: self.solar_available(),
            vehicle_kw: self.flows.vehicles(),
            vehicle_demand_kw: self.demand(),
            vehicles_connected: self.cars.iter().filter(|c| c.power_kw > 0.0).count() as u16,
            own_consumption_kw: self.own_kw,
            grid_trip_active: self.failing(failures::GRID_TRIP),
            hardware_fault: false,
        }
    }
}

/// The phases are never perfectly balanced. The first is the most loaded.
const PHASE_SPREAD: [f64; 3] = [1.01, 1.0, 0.99];

/// A handle on virtual hardware that runs in its own thread, as real hardware would.
#[derive(Clone)]
pub struct SimHardware(pub Arc<Mutex<Sim>>);

impl SimHardware {
    pub fn start(sim: Sim) -> SimHardware {
        let shared = Arc::new(Mutex::new(sim));
        let sim = shared.clone();
        std::thread::spawn(move || {
            let mut last = Instant::now();
            loop {
                std::thread::sleep(TICK);
                let now = Instant::now();
                // After the machine has slept, carry on from where it was.
                let dt = (now - last).as_secs_f64().min(1.0);
                last = now;
                sim.lock().unwrap().advance(dt);
            }
        });
        SimHardware(shared)
    }
}

impl Hardware for SimHardware {
    fn read(&mut self) -> Result<Readings, HardwareError> {
        let mut sim = self.0.lock().unwrap();
        if sim.out_of_reach() {
            return Err(HardwareError);
        }
        if sim.self_stop.reset_by == WatchdogReset::Any {
            sim.silent_s = 0.0;
        }
        Ok(sim.readings())
    }

    fn write(&mut self, setpoints: &Setpoints) -> Result<(), HardwareError> {
        let mut sim = self.0.lock().unwrap();
        if sim.out_of_reach() {
            return Err(HardwareError);
        }
        sim.setpoints = Some(*setpoints);
        sim.silent_s = 0.0;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use fluxnode_core::Source;

    fn sim() -> Sim {
        let text = include_str!("../../../config/example.toml");
        let c = crate::config::Config::parse(text).unwrap();
        let mut sim = Sim::new(c.settings(), c.self_stop(), 120.0, 0.0, 0.5);
        sim.setpoints = Some(Setpoints {
            grid_enabled: true,
            import_limit_kw: 100.0,
            import_limit_a: 160.0,
            battery_enabled: true,
            discharge_limit_kw: 150.0,
            charge_limit_kw: 100.0,
            first: Source::Grid,
            export_limit_kw: 0.0,
            export_limit_a: 0.0,
            battery_to_grid: false,
            grid_to_battery_kw: 0.0,
            store_solar: true,
            vehicle_available_kw: 250.0,
        });
        sim
    }

    /// Runs with fresh setpoints every second, as the node gives them.
    fn run(sim: &mut Sim, seconds: u32) {
        for _ in 0..seconds {
            sim.silent_s = 0.0;
            for _ in 0..20 {
                sim.advance(0.05);
            }
        }
    }

    #[test]
    fn hardware_stops_its_own_grid_converter_after_silence() {
        let mut s = sim();
        s.cars[0] = Car::new(80.0, None);
        run(&mut s, 5);
        assert!((s.readings().grid.import_kw - 80.5).abs() < 0.1);
        s.silent_s = 0.0;
        for _ in 0..(20 * 4) {
            s.advance(0.05);
        }
        assert!((s.readings().grid.import_kw - 80.5).abs() < 0.1, "it stopped too soon");
        for _ in 0..(20 * 3) {
            s.advance(0.05);
        }
        assert_eq!(s.readings().grid.import_kw, 0.0);
        assert!((s.readings().vehicle_kw - 80.0).abs() < 0.1, "the battery carries on");
    }

    #[test]
    fn a_device_run_from_the_site_stops_altogether_and_comes_back() {
        let mut s = sim();
        s.self_stop = SelfStop {
            control_loop: ControlLoop::Remote,
            after_s: 5.0,
            reset_by: WatchdogReset::Any,
        };
        s.solar_kw = 20.0;
        s.setpoints.as_mut().unwrap().grid_to_battery_kw = 50.0;
        run(&mut s, 5);
        assert!(s.truth().battery_kw < -49.0 && s.truth().grid_kw > 49.0);
        s.silent_s = 0.0;
        for _ in 0..(20 * 4) {
            s.advance(0.05);
        }
        assert_eq!(s.truth().stopped, Stopped::Nothing, "it stopped too soon");
        for _ in 0..(20 * 3) {
            s.advance(0.05);
        }
        let t = s.truth();
        assert_eq!(t.stopped, Stopped::WholeDevice);
        assert_eq!((t.grid_kw, t.battery_kw, t.solar_kw), (0.0, 0.0, 0.0));
        run(&mut s, 5);
        assert!(s.truth().battery_kw < -49.0, "it did not come back");
    }

    /// Something that goes on reading keeps one kind of watchdog content, but not the other.
    #[test]
    fn only_an_easy_watchdog_is_satisfied_by_reading() {
        for control_loop in [ControlLoop::Device, ControlLoop::Remote] {
            for (reset_by, after) in [(WatchdogReset::Any, 0.0), (WatchdogReset::Change, 4.0)] {
                let mut s = sim();
                s.self_stop = SelfStop { control_loop, after_s: 5.0, reset_by };
                s.silent_s = 4.0;
                let mut link = SimHardware(Arc::new(Mutex::new(s)));
                link.read().unwrap();
                assert_eq!(link.0.lock().unwrap().silent_s, after);
            }
        }
    }

    #[test]
    fn a_car_draws_slows_and_fills_up() {
        let mut s = sim();
        s.cars[0] = Car::new(120.0, Some(2.0));
        run(&mut s, 5);
        assert!((s.readings().vehicle_kw - 120.0).abs() < 0.1);
        run(&mut s, 60);
        assert!(s.readings().vehicle_kw < 60.0);
        run(&mut s, 600);
        assert_eq!(s.readings().vehicle_kw, 0.0);
        assert_eq!(s.readings().vehicles_connected, 1);
    }

    #[test]
    fn two_cars_share_the_connectors() {
        let mut s = sim();
        s.s.vehicle_each_kw = 125.0;
        s.cars[0] = Car::new(200.0, None);
        run(&mut s, 5);
        assert!((s.readings().vehicle_kw - 200.0).abs() < 0.1, "one car alone");
        s.cars[1] = Car::new(20.0, None);
        run(&mut s, 5);
        assert_eq!(s.readings().vehicle_demand_kw, 145.0);
        assert!((s.readings().vehicle_kw - 145.0).abs() < 0.1);
    }

    #[test]
    fn export_ends_when_the_grid_or_the_node_goes() {
        let mut s = sim();
        s.s.grid_export_kw = 100.0;
        let a = s.setpoints.as_mut().unwrap();
        (a.export_limit_kw, a.export_limit_a, a.battery_to_grid) = (80.0, 160.0, true);
        a.first = Source::Battery;
        run(&mut s, 5);
        // The device's own 0.5 kW comes off what reaches the grid.
        assert!((s.readings().grid.import_kw + 79.5).abs() < 0.1);
        assert!((s.readings().battery.power_kw - 80.0).abs() < 0.1);
        assert!(s.readings().grid.current_a[0] > 100.0);
        s.failures = failures::GRID_DOWN;
        s.advance(0.05);
        assert_eq!(s.readings().grid.import_kw, 0.0);
        s.failures = 0;
        run(&mut s, 5);
        s.silent_s = 0.0;
        for _ in 0..(20 * 7) {
            s.advance(0.05);
        }
        assert_eq!(s.readings().grid.import_kw, 0.0);
    }

    #[test]
    fn stored_energy_follows_battery_power_with_losses() {
        let mut s = sim();
        s.cars[0] = Car::new(150.0, None);
        s.setpoints.as_mut().unwrap().first = Source::Battery;
        run(&mut s, 5);
        let before = s.stored_kwh;
        run(&mut s, 60);
        let lost = before - s.stored_kwh;
        assert!((lost - 150.0 / 60.0 / EFFICIENCY).abs() < 0.02, "{lost}");
    }
}
