//! vflux: drives, demonstrates and tests a running node over Modbus TCP.

// These replace the standard ones in this program. The standard ones crash it when the reader has
// gone, as in `vflux status | head -1`. These end it quietly.
macro_rules! print {
    ($($part:tt)*) => { $crate::write_out(format_args!($($part)*)) };
}
macro_rules! println {
    ($($part:tt)*) => { $crate::write_out(format_args!("{}\n", format_args!($($part)*))) };
}

mod demo;
mod device;
mod hardware;
mod session;
mod tests;
mod ui;
mod words;

use device::{
    control_name, fault_names, in_range, mode_name, site_name, Connector, Device, Live, Order,
    SiteController,
};
use fluxnode_core::{Limit, Mode};
use fluxnode_modbus::map::failures;
use std::process::ExitCode;
use std::time::Duration;

const USAGE: &str = "\
vflux: drives, demonstrates and tests a running node

Usage: vflux [--at <address:port>] [--unit <id>] <command>

Look
  status                          show the device once
  watch                           show it every second

Act as Flux
  set <mode> [--import <kW>] [--export <kW>] [--charge <kW>] [--discharge <kW>] [--stop <kWh>]
                                  mode: full-charge, full-discharge, match-load, match-solar, hold
                                  a limit left out is sent as unlimited

Act as the site controller
  site-controller --import-amps <A> [--export-amps <A>]
                                  send import and export limits every second until stopped. Export is 0 if left out
                                  without this, the node takes nothing from the grid

Drive the virtual hardware
  car <a|b> arrive --kw <kW> [--kwh <kWh>]
                                  a vehicle arrives and draws power; it fills up after --kwh
  car <a|b> leave
  sun <kW>
  battery-level <kWh>
  fail <name>... | fail none      grid-down, battery-out, grid-reading-frozen,
                                  battery-reading-frozen, hardware-silent,
                                  grid-ignores-limit, grid-trip
  clear-faults

Use a browser
  ui [--hardware <name>] [--vendors <folder>] [--config <file>] [--port <n>] [--view-only]
                                  a local page that does all of the above. It starts its own
                                  fluxnode, or joins one that is already running. With --at it
                                  only joins. The page is at http://127.0.0.1:8150

Choose hardware
  settings [--hardware <name>] [--vendors <folder>] [--config <file>]
                                  print a complete settings file for fluxnode. The ratings come from
                                  the hardware file, the rest from --config or config/example.toml
                                  Hardware files are the .toml files in the vendors folder

Run everything
  demo                            a short tour of the modes and of lost contact
  test [--only <T-nn,...>] [--max-wait <s>] [--report <file>]
                                  the acceptance tests of docs/SPEC.md, section 12

  --version                       print the version

The default address is 127.0.0.1:1502, unit id 1.";

fn write_out(text: std::fmt::Arguments) {
    use std::io::{stdout, ErrorKind, Write};
    let mut out = stdout().lock();
    match out.write_fmt(text) {
        Err(e) if e.kind() == ErrorKind::BrokenPipe => std::process::exit(0),
        // fallback: output that cannot be written for another reason, such as a full disk, is lost
        _ => {}
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(args) {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(e) => {
            eprintln!("vflux: {e}");
            ExitCode::FAILURE
        }
    }
}

/// Takes `--name value` out of the arguments.
pub fn option(args: &mut Vec<String>, name: &str) -> Result<Option<String>, String> {
    let Some(i) = args.iter().position(|a| a == name) else { return Ok(None) };
    if i + 1 >= args.len() {
        return Err(format!("{name} needs a value"));
    }
    args.remove(i);
    Ok(Some(args.remove(i)))
}

fn number(text: &str, what: &str) -> Result<f64, String> {
    match text.parse::<f64>() {
        Ok(v) => Ok(in_range(v, what)?),
        _ => Err(format!("{what} must be a number, not {text}")),
    }
}

fn limit(args: &mut Vec<String>, name: &str) -> Result<Limit, String> {
    match option(args, name)?.as_deref() {
        None | Some("unlimited") => Ok(Limit::Unlimited),
        Some(v) => Ok(Limit::Kw(number(v, name)?)),
    }
}

fn run(mut args: Vec<String>) -> Result<bool, String> {
    if args.is_empty() || args.iter().any(|a| a == "--help" || a == "-h") {
        println!("{USAGE}");
        return Ok(true);
    }
    if args.iter().any(|a| a == "--version") {
        println!("vflux {}", env!("CARGO_PKG_VERSION"));
        return Ok(true);
    }
    let given = option(&mut args, "--at")?;
    let at = given.clone().unwrap_or_else(|| "127.0.0.1:1502".into());
    let id = match option(&mut args, "--unit")? {
        None => 1,
        Some(v) => v.parse().map_err(|_| "--unit must be from 1 to 247")?,
    };
    if args.is_empty() {
        return Err("no command given. Try --help".into());
    }
    let command = args.remove(0);

    if command == "ui" {
        return ui::run(args, given, id).map(|()| true);
    }

    if command == "settings" {
        return hardware::write_settings(args).map(|()| true);
    }

    // Read every option before connecting, so a typing mistake never reaches the device.
    let import = limit(&mut args, "--import")?;
    let export = limit(&mut args, "--export")?;
    let charge = limit(&mut args, "--charge")?;
    let discharge = limit(&mut args, "--discharge")?;
    let num = |a: &mut Vec<String>, n: &str| option(a, n)?.map(|v| number(&v, n)).transpose();
    let stop = num(&mut args, "--stop")?;
    let import_amps = num(&mut args, "--import-amps")?;
    let export_amps = num(&mut args, "--export-amps")?.unwrap_or(0.0);
    let kw = num(&mut args, "--kw")?;
    let kwh = num(&mut args, "--kwh")?;
    let max_wait = num(&mut args, "--max-wait")?;
    let only = option(&mut args, "--only")?;
    let report = option(&mut args, "--report")?;
    if let Some(a) = args.iter().find(|a| a.starts_with("--")) {
        return Err(format!("unknown option {a}. Try --help"));
    }

    let mut u = Device::connect(&at, id).map_err(|e| {
        if closed(&e) {
            return format!("the node at {at} closed the connection. It may have as many clients as it allows: see modbus.max_connections");
        }
        format!("no node at {at}: {e}\nStart one with: cargo run -p fluxnode -- --config config/test.toml")
    })?;
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    let say = |r: device::Result<()>, done: String| match r {
        Ok(()) => {
            println!("{done}");
            Ok(true)
        }
        Err(e) => Err(e.to_string()),
    };
    match (command.as_str(), words.as_slice()) {
        ("status", []) => {
            print_status(&mut u).map_err(|e| e.to_string())?;
            Ok(true)
        }
        ("watch", []) => loop {
            println!("{}", line(&u.live().map_err(|e| e.to_string())?));
            std::thread::sleep(Duration::from_secs(1));
        },
        ("set", [mode]) => {
            let mode = Mode::from_name(mode).ok_or(format!("unknown mode {mode}"))?;
            say(
                u.order(&Order { mode, import, export, charge, discharge, stop }).map(|_| ()),
                format!(
                    "{}: import {}, export {}, charge {}, discharge {}",
                    mode.name(),
                    show(import),
                    show(export),
                    show(charge),
                    show(discharge)
                ),
            )
        }
        ("site-controller", []) => {
            let import_amps = import_amps.ok_or("site-controller needs --import-amps")?;
            let _site = SiteController::start(&at, id, import_amps, export_amps)
                .map_err(|e| e.to_string())?;
            println!("sending limits of {import_amps} A per phase import, {export_amps} A export, every second. Press Ctrl-C to stop.");
            loop {
                std::thread::sleep(Duration::from_secs(3600));
            }
        }
        ("car", [connector, what]) => {
            let c = match *connector {
                "a" => Connector::A,
                "b" => Connector::B,
                _ => return Err("the connector is a or b".into()),
            };
            match *what {
                "arrive" => {
                    let kw = kw.filter(|v| *v > 0.0).ok_or("arrive needs --kw, more than zero")?;
                    let energy = kwh.map_or(String::new(), |e| format!(" until it has {e} kWh"));
                    say(
                        u.car_arrives(c, kw, kwh),
                        format!("car {connector} arrived, wanting {kw} kW{energy}"),
                    )
                }
                "leave" => say(u.car_leaves(c), format!("car {connector} left")),
                _ => Err("a car can arrive or leave".into()),
            }
        }
        ("sun", [v]) => say(u.sun(number(v, "sun")?), format!("sun {v} kW")),
        ("battery-level", [v]) => {
            say(u.battery_level(number(v, "battery-level")?), format!("battery at {v} kWh"))
        }
        ("fail", ["none"]) => say(u.fail(0), "everything mended".into()),
        ("fail", names) if !names.is_empty() => {
            let mut bits = 0;
            for n in names {
                let found = failures::NAMES.iter().find(|(name, _)| name == n);
                bits |= found.ok_or(format!("unknown failure {n}. Try --help"))?.1;
            }
            say(u.fail(bits), format!("failing: {}", names.join(", ")))
        }
        ("clear-faults", []) => say(u.clear_faults(), "faults cleared".into()),
        ("demo" | "test", []) if u.site_controller_active().map_err(|e| e.to_string())? => {
            Err(format!(
                "another client is acting as the site controller at {at}, and would disturb the {command}.\n\
                 Stop it, or start another fluxnode on a different port and use --at"
            ))
        }
        ("demo", []) => demo::run(&mut u, &at, id).map(|()| true).map_err(|e| e.to_string()),
        ("test", []) => tests::run(u, &at, id, only, max_wait.unwrap_or(60.0), report),
        _ => Err(format!("cannot make sense of \"{command} {}\". Try --help", words.join(" "))),
    }
}

fn show(l: Limit) -> String {
    match l {
        Limit::Unlimited => "unlimited".into(),
        Limit::Kw(v) => format!("{v} kW"),
    }
}

/// One line for one moment.
pub fn line(l: &Live) -> String {
    let faults =
        if l.faults == 0 { String::new() } else { format!("  FAULT {}", fault_names(l.faults)) };
    format!(
        "{:<12} cars {:>5.0} of {:>3} kW | grid {:>4.0} (limit {:>3.0}) | solar {:>3.0} | battery {:>+5.0} | {:>5.1} kWh | {}, site {}{faults}",
        mode_name(l.mode),
        l.vehicles,
        or_dash(l.demand, 0),
        l.grid,
        l.import_limit,
        l.solar,
        l.battery,
        l.stored,
        control_name(l.control),
        site_name(l.site),
    )
}

/// A number, or a dash if the device does not report it.
fn or_dash(v: f64, places: usize) -> String {
    if v.is_nan() {
        "-".into()
    } else {
        format!("{v:.places$}")
    }
}

/// Something answered, then hung up, as a node does when it has too many clients.
fn closed(e: &fluxnode_modbus::client::Error) -> bool {
    use std::io::ErrorKind::*;
    matches!(e, fluxnode_modbus::client::Error::Io(e)
        if matches!(e.kind(), ConnectionReset | ConnectionAborted | BrokenPipe | UnexpectedEof))
}

fn print_status(u: &mut Device) -> device::Result<()> {
    let id = u.identity()?;
    let l = u.live()?;
    let known = |v: Option<String>| v.unwrap_or("not reported".into());
    println!(
        "Flux Node {}, {} hardware, settings {}, up {} s",
        known(id.software()),
        if id.features & fluxnode_modbus::map::features::SIMULATOR != 0 {
            "VIRTUAL"
        } else {
            "real"
        },
        known(id.checksum()),
        l.uptime
    );
    println!("mode         {} (asked for {})", mode_name(l.mode), mode_name(u.accepted()?.mode));
    let ago = |s: u16| if s >= 65534 { "never".into() } else { format!("{s} s ago") };
    println!("Flux         {}, last command {}", control_name(l.control), ago(l.since_command));
    println!("site signal  {}, last heard {}", site_name(l.site), ago(l.since_site));
    println!("faults       {}", fault_names(l.faults));
    println!(
        "grid         {:.1} kW, limit {:.1} kW ({} A per phase allowed by the site)",
        l.grid,
        l.import_limit,
        or_dash(l.site_import_limit_a, 0)
    );
    if id.export_kw > 0.0 {
        println!(
            "export       limit {:.1} kW ({} A per phase allowed by the site)",
            l.export_limit,
            or_dash(l.site_export_limit_a, 0)
        );
    }
    println!("solar        {:.1} kW", l.solar);
    println!(
        "battery      {:+.1} kW, may charge {:.1} kW, may discharge {:.1} kW, {:.1} of {:.0} kWh, reserve {:.0}",
        l.battery, l.charge_limit, l.discharge_limit, l.stored, id.capacity, id.reserve
    );
    println!(
        "cars         {} connected, taking {:.1} of {} kW wanted, {} kW available",
        l.connected.map_or("-".into(), |n| n.to_string()),
        l.vehicles,
        or_dash(l.demand, 1),
        or_dash(l.available, 1)
    );
    Ok(())
}
