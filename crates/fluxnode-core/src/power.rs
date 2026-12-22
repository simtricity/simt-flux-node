//! How power is shared at one moment (SPEC section 4, "Calculation"). All powers are in kW.

/// The source that supplies vehicles first. The others fill any shortfall.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    /// `full-charge` and `match-solar`
    Grid,
    /// `match-load`
    Battery,
    /// `hold`
    Solar,
}

#[derive(Clone, Copy, Debug)]
pub struct PowerInputs {
    /// `D`: what vehicles want, no more than the vehicle output rating.
    pub vehicle_demand: f64,
    /// `S`: solar available now.
    pub solar_available: f64,
    /// `G`: import limit, less the device's own consumption.
    pub import_limit: f64,
    /// `K`: battery converter rating; zero if the battery is out of service.
    pub battery_converter: f64,
    /// `B`: net battery discharge limit.
    pub discharge_limit: f64,
    /// `C`: most power into the battery, from solar and the grid together; zero when it is full.
    pub charge_limit: f64,
    pub first: Source,
    /// Most grid power to put into the battery; zero except in `full-charge`.
    pub grid_to_battery: f64,
    /// False in `hold`: solar the vehicles do not use is switched off.
    pub store_solar: bool,
    /// `X`: most power to send to the grid; zero if the device cannot export.
    pub export_limit: f64,
    /// True in `full-discharge`: the battery supplies the grid too. Otherwise only solar that is not
    /// used or stored goes out.
    pub battery_to_grid: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PowerFlows {
    pub grid_to_vehicles: f64,
    pub grid_to_battery: f64,
    /// Battery converter to vehicles. Includes solar passing through.
    pub battery_to_vehicles: f64,
    pub solar_to_vehicles: f64,
    pub solar_to_battery: f64,
    /// Battery converter to grid. Includes solar passing through.
    pub battery_to_grid: f64,
    pub solar_to_grid: f64,
}

impl PowerFlows {
    /// Power taken from the grid. Never above zero at the same time as `battery_to_grid`.
    pub fn grid(&self) -> f64 {
        self.grid_to_vehicles + self.grid_to_battery
    }
    pub fn vehicles(&self) -> f64 {
        self.grid_to_vehicles + self.battery_to_vehicles
    }
    pub fn solar(&self) -> f64 {
        self.solar_to_vehicles + self.solar_to_battery + self.solar_to_grid
    }
    /// Net battery power: + discharge, - charge.
    pub fn battery(&self) -> f64 {
        self.battery_to_vehicles + self.battery_to_grid - self.solar() - self.grid_to_battery
    }
}

/// `P`: the most the battery converter may give vehicles and the grid.
pub fn battery_path(converter: f64, discharge_limit: f64, solar: f64) -> f64 {
    converter.min(discharge_limit + solar).max(0.0)
}

pub fn share_power(i: &PowerInputs) -> PowerFlows {
    let demand = i.vehicle_demand.max(0.0);
    let solar = i.solar_available.max(0.0);
    let grid = i.import_limit.max(0.0);
    let path = battery_path(i.battery_converter, i.discharge_limit.max(0.0), solar);

    let (from_grid, from_battery) = match i.first {
        Source::Battery => {
            let b = demand.min(path);
            ((demand - b).min(grid), b)
        }
        Source::Grid => {
            let g = demand.min(grid);
            (g, (demand - g).min(path))
        }
        Source::Solar => {
            let s = demand.min(solar).min(path);
            let g = (demand - s).min(grid);
            (g, s + (demand - s - g).min(path - s))
        }
    };

    let solar_to_vehicles = solar.min(from_battery);
    // One converter joins the device to the grid, so power goes one way at a time.
    let export_room =
        if from_grid > 0.0 { 0.0 } else { i.export_limit.min(path - from_battery).max(0.0) };
    let sent_first = if i.battery_to_grid { export_room } else { 0.0 };
    let solar_sent_first = sent_first.min(solar - solar_to_vehicles);

    let spare_solar = solar - solar_to_vehicles - solar_sent_first;
    let charge_limit = i.charge_limit.max(0.0);
    let solar_to_battery = if i.store_solar { spare_solar.min(charge_limit) } else { 0.0 };
    let charge_room = charge_limit - solar_to_battery;
    let solar_sent_last = (spare_solar - solar_to_battery).min(export_room - sent_first);
    let battery_to_grid = sent_first + solar_sent_last;
    let grid_to_battery = if battery_to_grid > 0.0 {
        0.0
    } else {
        i.grid_to_battery.min(grid - from_grid).min(charge_room).max(0.0)
    };

    PowerFlows {
        grid_to_vehicles: from_grid,
        grid_to_battery,
        battery_to_vehicles: from_battery,
        solar_to_vehicles,
        solar_to_battery,
        battery_to_grid,
        solar_to_grid: solar_sent_first + solar_sent_last,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn device(first: Source, demand: f64, solar: f64) -> PowerInputs {
        PowerInputs {
            vehicle_demand: demand,
            solar_available: solar,
            import_limit: 100.0,
            battery_converter: 150.0,
            discharge_limit: 150.0,
            charge_limit: 100.0,
            first,
            grid_to_battery: 0.0,
            store_solar: first != Source::Solar,
            export_limit: 0.0,
            battery_to_grid: false,
        }
    }

    /// Checks every rule that must hold whatever the inputs, over a grid of values.
    #[test]
    fn rules_hold_for_all_combinations() {
        let steps = [0.0, 10.0, 45.0, 100.0, 150.0, 260.0];
        for first in [Source::Grid, Source::Battery, Source::Solar] {
            for d in steps {
                for s in [0.0, 5.0, 30.0] {
                    for g in steps {
                        for b in steps {
                            for c in steps {
                                for gtb in [0.0, 100.0] {
                                    for store in [true, false] {
                                        let mut i = device(first, d, s);
                                        i.import_limit = g;
                                        i.discharge_limit = b;
                                        i.charge_limit = c;
                                        i.grid_to_battery = gtb;
                                        i.store_solar = store;
                                        check(&i);
                                        for (export, out) in [
                                            (20.0, false),
                                            (100.0, false),
                                            (20.0, true),
                                            (100.0, true),
                                        ] {
                                            i.export_limit = export;
                                            i.battery_to_grid = out && first == Source::Battery;
                                            check(&i);
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    fn check(i: &PowerInputs) {
        let f = share_power(i);
        let e = 1e-9;
        assert!(
            (f.grid() + f.solar() + f.battery() - f.vehicles() - f.battery_to_grid).abs() < e,
            "balance {i:?} {f:?}"
        );
        assert!(f.grid() >= 0.0 && f.grid() <= i.import_limit + e, "grid {i:?} {f:?}");
        assert!(f.battery() <= i.discharge_limit + e, "discharge {i:?} {f:?}");
        assert!(
            f.battery_to_vehicles + f.battery_to_grid <= i.battery_converter + e,
            "converter {i:?} {f:?}"
        );
        assert!(
            f.battery_to_grid >= 0.0 && f.battery_to_grid <= i.export_limit + e,
            "export {i:?}"
        );
        assert!(f.battery_to_grid < e || f.grid() < e, "both ways {i:?} {f:?}");
        assert!(f.solar_to_grid <= f.battery_to_grid + e, "solar out {i:?} {f:?}");
        // Unless it is told to, the battery itself never supplies the grid.
        assert!(
            i.battery_to_grid || (f.battery_to_grid - f.solar_to_grid).abs() < e,
            "{i:?} {f:?}"
        );
        assert!(f.solar() <= i.solar_available + e, "solar {i:?} {f:?}");
        assert!(-f.battery() <= i.charge_limit + e, "charge {i:?} {f:?}");
        // The same total is available to vehicles whichever source goes first.
        let available = i.import_limit
            + battery_path(i.battery_converter, i.discharge_limit, i.solar_available);
        assert!((f.vehicles() - i.vehicle_demand.min(available)).abs() < e, "vehicles {i:?} {f:?}");
        // The grid never charges the battery while the battery supplies vehicles.
        assert!(f.grid_to_battery < e || f.battery_to_vehicles < e || i.first != Source::Grid);
    }

    #[test]
    fn no_battery_means_no_solar() {
        let mut i = device(Source::Grid, 200.0, 30.0);
        i.battery_converter = 0.0;
        i.discharge_limit = 0.0;
        i.charge_limit = 0.0;
        let f = share_power(&i);
        assert_eq!((f.vehicles(), f.solar(), f.battery()), (100.0, 0.0, 0.0));
    }
}
