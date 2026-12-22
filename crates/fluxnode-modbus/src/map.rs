//! Register addresses and number formats. Addresses are zero-based.
//!
//! `REGISTERS` lists every register. A test checks that `docs/SPEC.md` says the same.

/// Unlimited in a limit, none in the stop energy, not available in a measurement.
pub const NONE: u16 = 0xFFFF;
/// Not available, in a signed measurement.
pub const NONE_SIGNED: u16 = 0x8000;
/// Not available, in a 32-bit value.
pub const NONE_LONG: u32 = 0xFFFF_FFFF;
pub const MAP_ID: u16 = 0x464E;
pub const MAP_VERSION: (u16, u16) = (0, 4);

macro_rules! registers {
    ($($name:ident = $addr:literal, $words:literal;)*) => {
        $(pub const $name: u16 = $addr;)*
        /// Name, address and number of 16-bit words.
        pub const REGISTERS: &[(&str, u16, u16)] = &[$((stringify!($name), $addr, $words),)*];
    };
}

registers! {
    MAP_ID_REG = 0, 1;
    MAP_MAJOR = 1, 1;
    MAP_MINOR = 2, 1;
    SOFTWARE_MAJOR = 3, 1;
    SOFTWARE_MINOR = 4, 1;
    SOFTWARE_PATCH = 5, 1;
    SETTINGS_CHECKSUM = 6, 2;
    FEATURES = 8, 1;
    CAPACITY = 9, 1;
    MINIMUM_ENERGY = 10, 1;
    RESERVE = 11, 1;
    GRID_IMPORT_RATING = 12, 1;
    BATTERY_CHARGE_RATING = 13, 1;
    BATTERY_DISCHARGE_RATING = 14, 1;
    BATTERY_CONVERTER_RATING = 15, 1;
    SOLAR_RATING = 16, 1;
    VEHICLE_RATING = 17, 1;
    MAX_IMPORT = 18, 1;
    REDUCED_IMPORT_LIMIT = 19, 1;
    SIGNAL_TIMEOUT = 20, 1;
    REDUCED_LIMIT_HOLD = 21, 1;
    RECOVERY = 22, 1;
    COMMAND_TIMEOUT = 23, 1;
    GRID_RESPONSE = 24, 1;
    GRID_EXPORT_RATING = 25, 1;
    REDUCED_EXPORT_LIMIT = 26, 1;

    MODE = 100, 1;
    TRADING_IMPORT_LIMIT = 101, 1;
    TRADING_EXPORT_LIMIT = 102, 1;
    BATTERY_CHARGE_LIMIT = 103, 1;
    BATTERY_DISCHARGE_LIMIT = 104, 1;
    STOP_ENERGY = 105, 1;
    SEQUENCE = 106, 1;

    ACCEPTED_SEQUENCE = 110, 1;
    REJECT_REASON = 111, 1;

    SITE_IMPORT_LIMIT = 120, 1;
    SITE_EXPORT_LIMIT = 121, 1;
    SITE_COUNTER = 122, 1;

    CLEAR_FAULTS = 130, 1;

    MODE_REQUESTED = 200, 1;
    MODE_IN_EFFECT = 201, 1;
    CONTROL_STATE = 202, 1;
    SITE_SIGNAL_STATE = 203, 1;
    SINCE_SITE_SIGNAL = 204, 1;
    SINCE_TRADING_COMMAND = 205, 1;
    FAULTS = 206, 2;
    LIMITED_BY = 208, 1;
    EFFECTIVE_IMPORT_LIMIT = 209, 1;
    EFFECTIVE_SITE_IMPORT_LIMIT = 210, 1;
    EFFECTIVE_DISCHARGE_LIMIT = 211, 1;
    EFFECTIVE_CHARGE_LIMIT = 212, 1;
    VEHICLE_AVAILABLE = 213, 1;
    VEHICLE_HELD_BACK = 214, 1;
    EFFECTIVE_EXPORT_LIMIT = 215, 1;
    EFFECTIVE_SITE_EXPORT_LIMIT = 216, 1;

    GRID_POWER = 220, 1;
    GRID_CURRENT_L1 = 221, 1;
    GRID_CURRENT_L2 = 222, 1;
    GRID_CURRENT_L3 = 223, 1;
    GRID_VOLTAGE_L1 = 224, 1;
    GRID_VOLTAGE_L2 = 225, 1;
    GRID_VOLTAGE_L3 = 226, 1;
    SOLAR_POWER = 227, 1;
    BATTERY_POWER = 228, 1;
    VEHICLE_POWER = 229, 1;
    VEHICLE_DEMAND = 230, 1;
    VEHICLES_CONNECTED = 231, 1;
    STORED_ENERGY = 232, 1;
    STATE_OF_CHARGE = 233, 1;
    HIGHEST_CELL_TEMPERATURE = 234, 1;
    READING_AGE = 235, 1;
    OWN_CONSUMPTION = 236, 1;

    ENERGY_IMPORT = 240, 2;
    ENERGY_SOLAR = 242, 2;
    ENERGY_CHARGE = 244, 2;
    ENERGY_DISCHARGE = 246, 2;
    ENERGY_VEHICLES = 248, 2;
    ENERGY_BOOST = 250, 2;
    ENERGY_EXPORT = 252, 2;
    UPTIME = 254, 2;

    SIM_CAR_A_POWER = 900, 1;
    SIM_CAR_A_ENERGY = 901, 1;
    SIM_CAR_B_POWER = 902, 1;
    SIM_CAR_B_ENERGY = 903, 1;
    SIM_SOLAR = 904, 1;
    SIM_STORED_ENERGY = 905, 1;
    SIM_FAILURES = 906, 1;
    SIM_CONTROL_LOOP = 907, 1;
    SIM_SINCE_CONTACT = 908, 1;
    SIM_STOPPED = 909, 1;
    SIM_GRID_POWER = 910, 1;
    SIM_BATTERY_POWER = 911, 1;
    SIM_SOLAR_POWER = 912, 1;
    SIM_VEHICLE_POWER = 913, 1;
    SIM_CAR_A_GIVEN = 914, 1;
    SIM_CAR_B_GIVEN = 915, 1;
}

/// Registers that a maker's own firmware may report as not available (FN-058). The node reports them all.
pub const OPTIONAL: &[u16] = &[
    SOFTWARE_MAJOR,
    SOFTWARE_MINOR,
    SOFTWARE_PATCH,
    SETTINGS_CHECKSUM,
    MINIMUM_ENERGY,
    SIGNAL_TIMEOUT,
    REDUCED_LIMIT_HOLD,
    RECOVERY,
    COMMAND_TIMEOUT,
    GRID_RESPONSE,
    MODE_REQUESTED,
    EFFECTIVE_SITE_IMPORT_LIMIT,
    VEHICLE_AVAILABLE,
    VEHICLE_HELD_BACK,
    EFFECTIVE_SITE_EXPORT_LIMIT,
    GRID_VOLTAGE_L1,
    GRID_VOLTAGE_L2,
    GRID_VOLTAGE_L3,
    VEHICLE_DEMAND,
    VEHICLES_CONNECTED,
    STATE_OF_CHARGE,
    HIGHEST_CELL_TEMPERATURE,
    READING_AGE,
    OWN_CONSUMPTION,
    ENERGY_IMPORT,
    ENERGY_SOLAR,
    ENERGY_CHARGE,
    ENERGY_DISCHARGE,
    ENERGY_VEHICLES,
    ENERGY_BOOST,
    ENERGY_EXPORT,
];

/// First address and length of each block. A read must lie inside one block.
pub const IDENTITY: (u16, u16) = (0, 27);
pub const COMMAND: (u16, u16) = (100, 7);
pub const RESULT: (u16, u16) = (110, 2);
pub const SITE: (u16, u16) = (120, 3);
pub const CLEAR: (u16, u16) = (130, 1);
pub const LIVE: (u16, u16) = (200, 56);
/// Present only with the virtual hardware.
pub const SIMULATOR: (u16, u16) = (900, 16);

pub mod features {
    pub const SOLAR: u16 = 1 << 0;
    pub const EXPORT: u16 = 1 << 1;
    pub const GRID_TRIP_INPUT: u16 = 1 << 2;
    pub const SIMULATOR: u16 = 1 << 3;
}

/// Failures the virtual hardware can act out (register 906).
pub mod failures {
    pub const GRID_DOWN: u16 = 1 << 0;
    pub const BATTERY_OUT: u16 = 1 << 1;
    pub const GRID_READING_FROZEN: u16 = 1 << 2;
    pub const BATTERY_READING_FROZEN: u16 = 1 << 3;
    pub const HARDWARE_SILENT: u16 = 1 << 4;
    pub const GRID_IGNORES_LIMIT: u16 = 1 << 5;
    pub const GRID_TRIP: u16 = 1 << 6;
    pub const NODE_HUNG: u16 = 1 << 7;

    pub const NAMES: &[(&str, u16)] = &[
        ("grid-down", GRID_DOWN),
        ("battery-out", BATTERY_OUT),
        ("grid-reading-frozen", GRID_READING_FROZEN),
        ("battery-reading-frozen", BATTERY_READING_FROZEN),
        ("hardware-silent", HARDWARE_SILENT),
        ("grid-ignores-limit", GRID_IGNORES_LIMIT),
        ("grid-trip", GRID_TRIP),
        ("node-hung", NODE_HUNG),
    ];
}

/// A value in tenths, held below the special value.
pub fn tenths(v: f64) -> u16 {
    (v * 10.0).round().clamp(0.0, 65534.0) as u16
}

pub fn signed_tenths(v: f64) -> u16 {
    (v * 10.0).round().clamp(-32767.0, 32767.0) as i16 as u16
}

pub fn whole(v: f64) -> u16 {
    v.round().clamp(0.0, 65534.0) as u16
}

pub fn from_tenths(r: u16) -> f64 {
    f64::from(r) / 10.0
}

pub fn from_signed_tenths(r: u16) -> f64 {
    f64::from(r as i16) / 10.0
}

pub fn words(v: u32) -> [u16; 2] {
    [(v >> 16) as u16, v as u16]
}

pub fn from_words(high: u16, low: u16) -> u32 {
    u32::from(high) << 16 | u32::from(low)
}

/// An energy counter in 0.01 kWh, wrapping to zero at the top of the range.
pub fn counter(kwh: f64) -> [u16; 2] {
    words(((kwh * 100.0) as u64 & 0xFFFF_FFFF) as u32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn number_formats() {
        assert_eq!(tenths(12.34), 123);
        assert_eq!(tenths(1e9), 65534);
        assert_eq!(tenths(-1.0), 0);
        assert_eq!(from_signed_tenths(signed_tenths(-90.5)), -90.5);
        assert_eq!(from_words(0x1234, 0x5678), 0x1234_5678);
        assert_eq!(words(0x1234_5678), [0x1234, 0x5678]);
        assert_eq!(counter(42_949_672.96), [0, 0]);
    }

    /// The specification and the code must give the same address for every register.
    #[test]
    fn specification_matches() {
        let spec = include_str!("../../../docs/SPEC.md");
        for (name, address, words) in REGISTERS {
            let name = name.trim_end_matches("_REG").to_lowercase();
            let kind = if *words == 2 { "u32" } else { "16" };
            let start = format!("| {address} | `{name}` |");
            let line = spec.lines().find(|l| l.starts_with(&start));
            let line = line.unwrap_or_else(|| panic!("docs/SPEC.md has no line {start:?}"));
            assert!(line.contains(kind), "wrong type in {line:?}");
            let optional = line.contains("*optional*");
            assert_eq!(optional, OPTIONAL.contains(address), "optional or not? {line:?}");
        }
        let rows = spec
            .lines()
            .filter(|l| {
                let mut cell = l.split('|').map(str::trim).skip(1);
                cell.next().is_some_and(|c| c.parse::<u16>().is_ok())
                    && cell.next().is_some_and(|c| c.starts_with('`'))
                    && (l.contains("| u16 |") || l.contains("| i16 |") || l.contains("| u32 |"))
            })
            .count();
        assert_eq!(rows, REGISTERS.len(), "docs/SPEC.md lists a register the code does not have");
    }
}
