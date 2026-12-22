//! Flux Node control logic.
//!
//! This crate decides how a device shares power between grid, battery, solar and vehicles. It does no
//! input or output and never reads a clock: the caller passes in the time and the latest readings,
//! and gets back what to ask of the hardware. That makes every timer testable without waiting.
//!
//! - [`power`] shares power between the sources (SPEC section 4)
//! - [`controller`] applies limits, timers and faults (SPEC sections 3, 5, 6 and 8)
//! - [`hardware`] is the interface a device's maker implements (SPEC section 9)
#![no_std]

#[cfg(test)]
extern crate std;

pub mod controller;
pub mod hardware;
pub mod power;

pub use controller::{
    faults, limited_by, Command, ControlState, Controller, Counters, Limit, Mode, Reject, Saved,
    Settings, SiteLimits, SiteState, Status,
};
pub use hardware::{BatteryReading, GridReading, Hardware, HardwareError, Readings, Setpoints};
pub use power::{share_power, PowerFlows, PowerInputs, Source};
