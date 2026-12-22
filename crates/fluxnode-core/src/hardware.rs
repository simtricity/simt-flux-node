//! The interface between the node and the device (SPEC section 9).
//!
//! To run the node on real hardware, implement [`Hardware`] for it. `docs/INTEGRATION.md` explains how.

use crate::power::Source;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GridReading {
    /// + taken from the grid by the whole device, - sent to it, kW.
    pub import_kw: f64,
    /// Size of the current in each phase, whichever way it flows.
    pub current_a: [f64; 3],
    pub voltage_v: [f64; 3],
    /// Seconds since this was measured.
    pub age_s: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BatteryReading {
    /// + discharge, - charge.
    pub power_kw: f64,
    /// Usable energy, kWh.
    pub stored_kwh: f64,
    pub highest_cell_c: f64,
    /// What the battery allows now. Zero charge when full.
    pub charge_allowed_kw: f64,
    pub discharge_allowed_kw: f64,
    /// False if the battery is out of service.
    pub available: bool,
    pub age_s: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Readings {
    pub grid: GridReading,
    pub battery: BatteryReading,
    /// Solar being used now, kW.
    pub solar_kw: f64,
    /// Solar that could be used now, kW.
    pub solar_available_kw: f64,
    pub vehicle_kw: f64,
    /// What the connected vehicles would take if nothing limited them, kW.
    pub vehicle_demand_kw: f64,
    pub vehicles_connected: u16,
    /// Cooling, controls and so on, kW.
    pub own_consumption_kw: f64,
    pub grid_trip_active: bool,
    pub hardware_fault: bool,
}

/// What the node asks of the hardware. Limits are absolute: the hardware keeps within them between
/// messages, as vehicles and sunshine change.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Setpoints {
    /// False: stop the grid converter.
    pub grid_enabled: bool,
    pub import_limit_kw: f64,
    /// Highest current allowed in any phase while importing.
    pub import_limit_a: f64,
    /// Most power to send to the grid. Always zero for a device that cannot export.
    pub export_limit_kw: f64,
    /// Highest current allowed in any phase while exporting.
    pub export_limit_a: f64,
    /// True: the battery supplies the grid too, up to the limits. False: only solar that vehicles do
    /// not use and the battery does not store goes out.
    pub battery_to_grid: bool,
    /// False: no charge, no discharge, no solar.
    pub battery_enabled: bool,
    /// Net discharge: battery converter output less solar.
    pub discharge_limit_kw: f64,
    /// Everything that enters the battery: solar and grid power together.
    pub charge_limit_kw: f64,
    /// The source that supplies vehicles first.
    pub first: Source,
    /// Most grid power to put into the battery, after vehicles and within the charge limit.
    pub grid_to_battery_kw: f64,
    /// False: do not store solar. What vehicles do not use is exported if allowed, or switched off.
    pub store_solar: bool,
    /// The charger keeps total vehicle power within this.
    pub vehicle_available_kw: f64,
}

/// The hardware did not answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HardwareError;

/// Implemented by each kind of hardware. The node calls `read` and then `write` once a second.
/// Neither may block for longer than about 200 ms.
///
/// The hardware must stop its grid converter by itself if neither is called for `device.watchdog_s`,
/// 5 seconds unless set (FN-091). Either call counts. `write` must return an error if the setpoints did
/// not take effect: the node then goes quiet, so that the hardware stops (FN-097).
pub trait Hardware: Send {
    fn read(&mut self) -> Result<Readings, HardwareError>;
    fn write(&mut self, setpoints: &Setpoints) -> Result<(), HardwareError>;
}
