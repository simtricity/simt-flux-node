//! A short tour, told from the outside: only Modbus is used.

use crate::device::{Connector, Device, Result, SiteController};
use crate::line;
use fluxnode_core::{Limit::*, Mode};
use fluxnode_modbus::client::Error;
use fluxnode_modbus::map::features;
use std::time::Duration;

fn watch(u: &mut Device, seconds: u32) -> Result<()> {
    for _ in 0..seconds {
        std::thread::sleep(Duration::from_secs(1));
        println!("  {}", line(&u.live()?));
    }
    Ok(())
}

pub fn run(u: &mut Device, at: &str, unit_id: u8) -> Result<()> {
    let id = u.identity()?;
    if id.features & features::SIMULATOR == 0 {
        eprintln!("The demo drives virtual hardware, and this device has real hardware.");
        return Err(Error::Exception(2));
    }
    if id.vehicle_kw == 0.0 {
        eprintln!("The demo is about cars, and this device has no chargers. Try the browser page.");
        return Err(Error::Exception(2));
    }
    let say = |text: &str| println!("\n{text}");
    let max = id.max_import_a;

    say("The site controller starts sending its limit. The node waits until it is sure of it.");
    u.fail(0)?;
    u.clear_faults()?;
    u.car_leaves(Connector::A)?;
    u.car_leaves(Connector::B)?;
    u.sun(0.0)?;
    u.battery_level(id.capacity * 0.6)?;
    u.command(Mode::MatchSolar, Unlimited, Unlimited, None)?;
    let site = SiteController::start(at, unit_id, max, 0.0)?;
    let recovery = id.recovery_s as u32 + 3;
    if recovery > 20 {
        println!("  This device waits {recovery} s. config/test.toml has shorter timers.");
    }
    watch(u, recovery)?;

    say("full-charge: power is cheap, so the battery fills from the grid.");
    u.command(Mode::FullCharge, Unlimited, Unlimited, None)?;
    watch(u, 4)?;

    say("A car arrives wanting 60 kW. Cars come first, so the battery gets what is left.");
    u.car_arrives(Connector::A, 60.0, None)?;
    watch(u, 4)?;

    say("match-load: power is dear, so the battery runs the car instead of the grid.");
    u.command(Mode::MatchLoad, Unlimited, Unlimited, None)?;
    watch(u, 4)?;

    say("The sun comes out. It goes to the car, and the battery does less.");
    u.sun(id.solar_kw)?;
    watch(u, 3)?;

    say("hold, and a second car arrives wanting 120 kW. The grid is not enough, so the battery boosts.");
    u.command(Mode::Hold, Unlimited, Unlimited, None)?;
    u.car_arrives(Connector::B, 120.0, None)?;
    watch(u, 4)?;

    say("Same again with the battery limit at 0. No boost: the cars charge more slowly.");
    u.command(Mode::Hold, Unlimited, Kw(0.0), None)?;
    watch(u, 4)?;

    say("The site controller goes quiet. After its timer, the import limit drops to the reduced limit.");
    u.command(Mode::Hold, Unlimited, Unlimited, None)?;
    watch(u, 2)?;
    site.set_quiet(true);
    watch(u, id.signal_timeout_s as u32 + 3)?;

    say("It comes back. The node waits until it has been healthy for a while, then goes back up.");
    site.set_quiet(false);
    watch(u, recovery.min(20))?;

    if id.command_timeout_s <= 60.0 {
        say(
            "Flux goes quiet with the import limit at 0. After its timer, the node uses the fallback.",
        );
        u.command(Mode::MatchLoad, Kw(0.0), Unlimited, None)?;
        watch(u, id.command_timeout_s as u32 + 3)?;
    }

    say("The cars leave.");
    u.car_leaves(Connector::A)?;
    u.car_leaves(Connector::B)?;
    u.command(Mode::MatchSolar, Unlimited, Unlimited, None)?;
    watch(u, 2)
}
