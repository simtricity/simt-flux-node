//! The Flux Node register map (SPEC section 7) and a small Modbus TCP server and client.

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
