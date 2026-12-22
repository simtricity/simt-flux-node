//! The Flux Node register map (SPEC section 7) and a small Modbus TCP server and client.

/// Writes a line to the log, which is standard error. `eprintln!` would stop the whole program if whatever
/// reads the log had gone away, and a control loop must outlive its log.
#[macro_export]
macro_rules! log {
    ($($part:tt)*) => {{
        use std::io::Write;
        let _ = writeln!(std::io::stderr(), $($part)*);
    }};
}

pub mod client;
pub mod map;
pub mod server;

pub const READ_HOLDING: u8 = 3;
pub const WRITE_MULTIPLE: u8 = 16;

/// Modbus exception codes that the node uses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Exception {
    IllegalFunction = 1,
    IllegalAddress = 2,
    IllegalValue = 3,
    /// Wrong unit id.
    GatewayTargetFailed = 11,
}
