//! Connects the control logic to the Modbus register map.

use crate::config::ControlLoop;
use crate::sim::{Car, SimHardware};
use fluxnode_core::{Command, Controller, Limit, Mode, Reject, SiteLimits};
use fluxnode_modbus::log;
use fluxnode_modbus::map::{self, *};
use fluxnode_modbus::server::Registers;
use fluxnode_modbus::Exception;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::Instant;

pub struct Shared {
    pub controller: Controller,
    /// The live block as of the last cycle, so one read never mixes two cycles (FN-055).
    live: Vec<u16>,
    reject: u16,
    /// Something changed that should be saved now rather than at the next minute.
    pub save_now: bool,
    /// There is a new command to save, which can wait if commands come quickly.
    pub save_command: bool,
}

pub struct App {
    pub shared: Mutex<Shared>,
    identity: Vec<u16>,
    started: Instant,
    sim: Option<SimHardware>,
}

impl App {
    pub fn new(
        controller: Controller,
        checksum: u32,
        trip_input: bool,
        started: Instant,
        sim: Option<SimHardware>,
    ) -> Arc<App> {
        let s = *controller.settings();
        let version: Vec<u16> =
            env!("CARGO_PKG_VERSION").split('.').map(|v| v.parse().unwrap_or(0)).collect();
        let mut id = vec![0; usize::from(IDENTITY.1)];
        let sum = words(checksum);
        let flag = |on: bool, bit: u16| if on { bit } else { 0 };
        for (address, value) in [
            (MAP_ID_REG, MAP_ID),
            (MAP_MAJOR, MAP_VERSION.0),
            (MAP_MINOR, MAP_VERSION.1),
            (SOFTWARE_MAJOR, version[0]),
            (SOFTWARE_MINOR, version[1]),
            (SOFTWARE_PATCH, version[2]),
            (SETTINGS_CHECKSUM, sum[0]),
            (SETTINGS_CHECKSUM + 1, sum[1]),
            (
                FEATURES,
                flag(s.solar_kw > 0.0, features::SOLAR)
                    | flag(s.grid_export_kw > 0.0, features::EXPORT)
                    | flag(trip_input, features::GRID_TRIP_INPUT)
                    | flag(sim.is_some(), features::SIMULATOR),
            ),
            (CAPACITY, tenths(s.capacity_kwh)),
            (MINIMUM_ENERGY, tenths(s.minimum_energy_kwh)),
            (RESERVE, tenths(s.reserve_kwh)),
            (GRID_IMPORT_RATING, tenths(s.grid_import_kw)),
            (BATTERY_CHARGE_RATING, tenths(s.battery_charge_kw)),
            (BATTERY_DISCHARGE_RATING, tenths(s.battery_discharge_kw)),
            (BATTERY_CONVERTER_RATING, tenths(s.battery_converter_kw)),
            (SOLAR_RATING, tenths(s.solar_kw)),
            (VEHICLE_RATING, tenths(s.vehicle_output_kw)),
            (MAX_IMPORT, tenths(s.max_import_a)),
            (REDUCED_IMPORT_LIMIT, tenths(s.reduced_import_limit_a)),
            (SIGNAL_TIMEOUT, tenths(s.signal_timeout_s)),
            (REDUCED_LIMIT_HOLD, whole(s.reduced_limit_hold_s)),
            (RECOVERY, whole(s.recovery_s)),
            (COMMAND_TIMEOUT, whole(s.command_timeout_s)),
            (GRID_RESPONSE, tenths(s.grid_response_s)),
            (GRID_EXPORT_RATING, tenths(s.grid_export_kw)),
            (REDUCED_EXPORT_LIMIT, tenths(s.reduced_export_limit_a)),
        ] {
            id[usize::from(address)] = value;
        }
        let app = App {
            shared: Mutex::new(Shared {
                controller,
                live: vec![],
                reject: 0,
                save_now: false,
                save_command: false,
            }),
            identity: id,
            started,
            sim,
        };
        app.refresh(&mut app.shared.lock().unwrap());
        Arc::new(app)
    }

    /// Seconds since fluxnode started.
    pub fn now(&self) -> f64 {
        self.started.elapsed().as_secs_f64()
    }

    /// Whether the virtual hardware is acting out a node that has stopped working.
    pub fn hung(&self) -> bool {
        self.sim.as_ref().is_some_and(|s| s.0.lock().unwrap().node_hung())
    }

    /// Rebuilds the live block after a control cycle.
    pub fn refresh(&self, shared: &mut Shared) {
        let c = &shared.controller;
        let st = c.status();
        let mut live = vec![0; usize::from(LIVE.1)];
        let mut put = |address: u16, value: u16| live[usize::from(address - LIVE.0)] = value;
        let since = |s: Option<f64>| whole(s.unwrap_or(f64::INFINITY));

        put(MODE_REQUESTED, c.command().map_or(0, |c| c.mode as u16));
        put(MODE_IN_EFFECT, st.mode_in_effect as u16);
        put(CONTROL_STATE, st.control_state as u16);
        put(SITE_SIGNAL_STATE, st.site_state as u16);
        put(SINCE_SITE_SIGNAL, since(st.since_site_signal_s));
        put(SINCE_TRADING_COMMAND, since(st.since_command_s));
        put(FAULTS, words(st.faults)[0]);
        put(FAULTS + 1, words(st.faults)[1]);
        put(LIMITED_BY, st.limited_by);
        put(EFFECTIVE_IMPORT_LIMIT, tenths(st.import_limit_kw));
        put(EFFECTIVE_SITE_IMPORT_LIMIT, tenths(st.site_import_limit_a));
        put(EFFECTIVE_DISCHARGE_LIMIT, tenths(st.discharge_limit_kw));
        put(EFFECTIVE_CHARGE_LIMIT, tenths(st.charge_limit_kw));
        put(VEHICLE_AVAILABLE, tenths(st.vehicle_available_kw));
        put(VEHICLE_HELD_BACK, tenths(st.vehicle_held_back_kw));
        put(EFFECTIVE_EXPORT_LIMIT, tenths(st.export_limit_kw));
        put(EFFECTIVE_SITE_EXPORT_LIMIT, tenths(st.site_export_limit_a));

        if let Some(r) = c.readings() {
            put(GRID_POWER, signed_tenths(r.grid.import_kw));
            for i in 0..3u16 {
                put(GRID_CURRENT_L1 + i, tenths(r.grid.current_a[usize::from(i)]));
                put(GRID_VOLTAGE_L1 + i, tenths(r.grid.voltage_v[usize::from(i)]));
            }
            put(SOLAR_POWER, tenths(r.solar_kw));
            put(BATTERY_POWER, signed_tenths(r.battery.power_kw));
            put(VEHICLE_POWER, tenths(r.vehicle_kw));
            put(VEHICLE_DEMAND, tenths(r.vehicle_demand_kw));
            put(VEHICLES_CONNECTED, r.vehicles_connected);
            put(STORED_ENERGY, tenths(r.battery.stored_kwh));
            put(STATE_OF_CHARGE, tenths(100.0 * r.battery.stored_kwh / c.settings().capacity_kwh));
            put(HIGHEST_CELL_TEMPERATURE, signed_tenths(r.battery.highest_cell_c));
            put(READING_AGE, tenths(r.grid.age_s.max(r.battery.age_s)));
            put(OWN_CONSUMPTION, tenths(r.own_consumption_kw));
        } else {
            for a in GRID_POWER..=OWN_CONSUMPTION {
                let signed = matches!(a, GRID_POWER | BATTERY_POWER | HIGHEST_CELL_TEMPERATURE);
                put(a, if signed { NONE_SIGNED } else { NONE });
            }
        }

        let e = c.counters();
        for (address, value) in [
            (ENERGY_IMPORT, map::counter(e.import)),
            (ENERGY_SOLAR, map::counter(e.solar)),
            (ENERGY_CHARGE, map::counter(e.charge)),
            (ENERGY_DISCHARGE, map::counter(e.discharge)),
            (ENERGY_VEHICLES, map::counter(e.vehicles)),
            (ENERGY_BOOST, map::counter(e.boost)),
            (ENERGY_EXPORT, map::counter(e.export)),
            (UPTIME, words(self.now() as u32)),
        ] {
            put(address, value[0]);
            put(address + 1, value[1]);
        }
        shared.live = live;
    }

    fn write_command(&self, from: SocketAddr, address: u16, v: &[u16]) -> Result<(), Exception> {
        let now = self.now();
        let mut guard = self.shared.lock().unwrap();
        let shared = &mut *guard;
        let limit = |r: u16| if r == NONE { Limit::Unlimited } else { Limit::Kw(from_tenths(r)) };
        let result = if (address, v.len()) != (COMMAND.0, usize::from(COMMAND.1)) {
            Err(Reject::IncompleteWrite)
        } else if let Some(mode) = Mode::from_code(v[0]) {
            let command = Command {
                mode,
                import_limit: limit(v[1]),
                export_limit: limit(v[2]),
                charge_limit: limit(v[3]),
                discharge_limit: limit(v[4]),
                stop_energy: (v[5] != NONE).then(|| from_tenths(v[5])),
                sequence: v[6],
            };
            shared.controller.accept(command, now).map(|new| (command, new))
        } else {
            Err(Reject::UnknownMode)
        };
        match result {
            Ok((c, new)) => {
                shared.reject = 0;
                if new {
                    shared.save_command = true;
                    log!(
                        "command {} from {from}: {} import {:?} export {:?} charge {:?} discharge {:?} stop {:?}",
                        c.sequence,
                        c.mode.name(),
                        c.import_limit,
                        c.export_limit,
                        c.charge_limit,
                        c.discharge_limit,
                        c.stop_energy
                    );
                }
                Ok(())
            }
            Err(e) => {
                shared.reject = e as u16;
                log!("command from {from} rejected: {e:?}");
                Err(Exception::IllegalValue)
            }
        }
    }

    fn read_sim(&self) -> Option<Vec<u16>> {
        let sim = self.sim.as_ref()?.0.lock().unwrap();
        let energy = |c: &Car| c.energy_kwh.map_or(NONE, tenths);
        let truth = sim.truth();
        Some(vec![
            tenths(sim.cars[0].power_kw),
            energy(&sim.cars[0]),
            tenths(sim.cars[1].power_kw),
            energy(&sim.cars[1]),
            tenths(sim.solar_kw),
            tenths(sim.stored_kwh),
            sim.failures,
            u16::from(truth.control_loop == ControlLoop::Remote),
            tenths(truth.silent_s),
            truth.stopped as u16,
            signed_tenths(truth.grid_kw),
            signed_tenths(truth.battery_kw),
            tenths(truth.solar_kw),
            tenths(truth.vehicle_kw),
            tenths(truth.each_vehicle_kw[0]),
            tenths(truth.each_vehicle_kw[1]),
        ])
    }

    fn write_sim(&self, address: u16, values: &[u16]) -> Result<(), Exception> {
        let Some(sim) = &self.sim else { return Err(Exception::IllegalAddress) };
        // From here on they only report.
        if usize::from(address) + values.len() > usize::from(SIM_CONTROL_LOOP) {
            return Err(Exception::IllegalAddress);
        }
        let capacity = self.shared.lock().unwrap().controller.settings().capacity_kwh;
        for (a, v) in (address..).zip(values) {
            let ok = match a {
                SIM_STORED_ENERGY => from_tenths(*v) <= capacity,
                SIM_FAILURES => *v < 1 << failures::NAMES.len(),
                SIM_CAR_A_ENERGY | SIM_CAR_B_ENERGY => true,
                _ => *v != NONE,
            };
            if !ok {
                return Err(Exception::IllegalValue);
            }
        }
        let mut sim = sim.0.lock().unwrap();
        for (a, v) in (address..).zip(values) {
            match a {
                SIM_CAR_A_POWER | SIM_CAR_B_POWER => {
                    let car = &mut sim.cars[usize::from(a == SIM_CAR_B_POWER)];
                    // Zero power means the vehicle left. A new arrival never fills up unless the
                    // energy register says otherwise.
                    if *v == 0 {
                        *car = Car::default();
                    } else {
                        car.power_kw = from_tenths(*v);
                    }
                }
                SIM_CAR_A_ENERGY | SIM_CAR_B_ENERGY => {
                    let car = &mut sim.cars[usize::from(a == SIM_CAR_B_ENERGY)];
                    *car = Car::new(car.power_kw, (*v != NONE).then(|| from_tenths(*v)));
                }
                SIM_SOLAR => sim.set_solar(from_tenths(*v)),
                SIM_STORED_ENERGY => sim.stored_kwh = from_tenths(*v),
                _ => sim.failures = *v,
            }
        }
        Ok(())
    }
}

fn inside(address: u16, count: u16, block: (u16, u16)) -> Option<std::ops::Range<usize>> {
    let start = address.checked_sub(block.0)?;
    let end = u32::from(start) + u32::from(count);
    (end <= u32::from(block.1)).then_some(usize::from(start)..end as usize)
}

impl Registers for App {
    fn read(&self, address: u16, count: u16) -> Result<Vec<u16>, Exception> {
        if let Some(r) = inside(address, count, IDENTITY) {
            return Ok(self.identity[r].to_vec());
        }
        if let Some(r) = inside(address, count, SIMULATOR) {
            return self.read_sim().map(|v| v[r].to_vec()).ok_or(Exception::IllegalAddress);
        }
        let shared = self.shared.lock().unwrap();
        if let Some(r) = inside(address, count, LIVE) {
            return Ok(shared.live[r].to_vec());
        }
        let c = &shared.controller;
        let limit = |l: Limit| match l {
            Limit::Unlimited => NONE,
            Limit::Kw(v) => tenths(v),
        };
        let command = c.command().map_or([0; 7], |c| {
            [
                c.mode as u16,
                limit(c.import_limit),
                limit(c.export_limit),
                limit(c.charge_limit),
                limit(c.discharge_limit),
                c.stop_energy.map_or(NONE, tenths),
                c.sequence,
            ]
        });
        let (site, counter) = c.site_signal();
        for (block, values) in [
            (COMMAND, &command[..]),
            (RESULT, &[command[6], shared.reject]),
            (SITE, &[tenths(site.import_a), tenths(site.export_a), counter]),
            (CLEAR, &[0]),
        ] {
            if let Some(r) = inside(address, count, block) {
                return Ok(values[r].to_vec());
            }
        }
        Err(Exception::IllegalAddress)
    }

    fn write(&self, from: SocketAddr, address: u16, v: &[u16]) -> Result<(), Exception> {
        let count = v.len() as u16;
        // Anything that touches the command block must be a whole command (FN-060).
        let end = u32::from(address) + u32::from(count);
        if end > u32::from(COMMAND.0) && address < COMMAND.0 + COMMAND.1 {
            return self.write_command(from, address, v);
        }
        if inside(address, count, SIMULATOR).is_some() {
            return self.write_sim(address, v);
        }
        let mut shared = self.shared.lock().unwrap();
        if inside(address, count, SITE).is_some() {
            if v.len() != 3 || v[0] == NONE || v[1] == NONE {
                return Err(Exception::IllegalValue);
            }
            let limits = SiteLimits { import_a: from_tenths(v[0]), export_a: from_tenths(v[1]) };
            shared.controller.hear_site(limits, v[2], self.now());
            return Ok(());
        }
        if (address, count) == CLEAR {
            if v[0] != 1 {
                return Err(Exception::IllegalValue);
            }
            shared.controller.clear_faults();
            shared.save_now = true;
            log!("faults cleared by {from}");
            return Ok(());
        }
        Err(Exception::IllegalAddress)
    }
}
