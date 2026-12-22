//! fluxnode: controls one device, and serves Modbus TCP to its clients.

mod config;
mod link;
mod registers;
mod sim;
mod store;

use config::{Adapter, Config, TripInput};
use fluxnode_core::{Controller, Hardware, Saved};
use fluxnode_modbus::server;
use link::Link;
use registers::App;
use sim::{Sim, SimHardware};
use std::net::TcpListener;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;
use std::time::{Duration, Instant};
use store::Store;

const CYCLE: Duration = Duration::from_secs(1);
/// Counters are saved this often, and commands no more often, to spare the device's flash memory.
const SAVE_EVERY: Duration = Duration::from_secs(60);

const USAGE: &str = "\
fluxnode: controls a battery and vehicle charging device

Usage: fluxnode --config <file> [--check]

  --config <file>  settings, see config/example.toml
  --check          check the settings and stop
  --version        print the version";

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("fluxnode: {e}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<(), String> {
    let mut path = None;
    let mut check = false;
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--config" => path = Some(PathBuf::from(args.next().ok_or(USAGE)?)),
            "--check" => check = true,
            "--version" => {
                println!("fluxnode {}", env!("CARGO_PKG_VERSION"));
                return Ok(());
            }
            "--help" | "-h" => {
                println!("{USAGE}");
                return Ok(());
            }
            _ => return Err(format!("unknown option {a}\n\n{USAGE}")),
        }
    }
    let config = Config::load(&path.ok_or(USAGE)?)?;
    if check {
        println!("settings are valid, checksum {:08x}", config.checksum());
        return Ok(());
    }
    let settings = config.settings();

    let store = Store::new(&config.storage.path);
    let (saved, storage_failed) = match store.load() {
        Ok(s) => (s.unwrap_or_default(), false),
        Err(e) => {
            // The safe start: both limits at zero until Flux sends a command.
            eprintln!(
                "cannot use {}: {e}. Starting as a new device.",
                config.storage.path.display()
            );
            (Saved::default(), true)
        }
    };

    // Claim the port before touching the hardware, so a second copy cannot take control.
    let address = (config.modbus.listen_address, config.modbus.port);
    let listener = TcpListener::bind(address).map_err(|e| format!("{address:?}: {e}"))?;

    let (mut hardware, simulator): (Box<dyn Hardware>, _) = match config.hardware.adapter {
        Adapter::Simulator => {
            let s = &config.simulator;
            let start = s.start_energy_kwh.unwrap_or(settings.capacity_kwh / 2.0);
            let hardware = SimHardware::start(Sim::new(
                settings,
                config.self_stop(),
                start,
                s.start_solar_kw,
                s.own_consumption_kw,
            ));
            (Box::new(hardware.clone()), Some(hardware))
        }
    };

    let started = Instant::now();
    let mut controller = Controller::new(settings, saved, 0.0);
    controller.set_storage_failed(storage_failed);
    let trip_input = config.site.grid_trip_input != TripInput::None;
    let app = App::new(controller, config.checksum(), trip_input, started, simulator);

    let options = server::Options {
        unit_id: config.modbus.unit_id,
        max_connections: config.modbus.max_connections,
        idle_timeout: Duration::from_secs(config.modbus.idle_timeout_s),
    };
    let registers = app.clone();
    std::thread::spawn(move || {
        let e = server::serve(listener, options, registers);
        // Without Modbus the device cannot be controlled. Stop, and let the hardware make itself safe.
        eprintln!("fluxnode: modbus server stopped: {e}");
        std::process::exit(1);
    });
    eprintln!(
        "fluxnode {} listening on {}:{}, settings checksum {:08x}",
        env!("CARGO_PKG_VERSION"),
        address.0,
        address.1,
        config.checksum()
    );
    if config.hardware.adapter == Adapter::Simulator {
        eprintln!("the hardware is VIRTUAL: hardware.adapter is \"simulator\"");
    }
    control_loop(&app, hardware.as_mut(), &store)
}

fn control_loop(app: &Arc<App>, hardware: &mut dyn Hardware, store: &Store) -> ! {
    let mut next = Instant::now();
    let mut saved_at = Instant::now();
    let mut command_saved_at: Option<Instant> = None;
    let mut shown = None;
    let mut link = Link::default();
    loop {
        // Only for tests: act out a control loop that has stopped while the Modbus server goes on.
        while app.hung() {
            std::thread::sleep(CYCLE / 10);
            next = Instant::now();
        }
        let readings = if link.may_read() { hardware.read().ok() } else { None };
        let answered = readings.is_some();
        let (setpoints, save, status) = {
            let mut shared = app.shared.lock().unwrap();
            let before = shared.controller.saved().grid_not_following;
            let setpoints = shared.controller.step(app.now(), readings);
            let saved = shared.controller.saved();
            let due = std::mem::take(&mut shared.save_now)
                || saved.grid_not_following != before
                || saved_at.elapsed() >= SAVE_EVERY
                || (shared.save_command
                    && command_saved_at.is_none_or(|t| t.elapsed() >= SAVE_EVERY));
            if due && std::mem::take(&mut shared.save_command) {
                command_saved_at = Some(Instant::now());
            }
            app.refresh(&mut shared);
            (setpoints, due.then_some(saved), *shared.controller.status())
        };
        // A failure shows up as missing readings at the next cycle.
        if link.may_write(app.now()) {
            let taken = hardware.write(&setpoints).is_ok();
            if link.wrote(app.now(), answered, taken) {
                eprintln!("the hardware refuses setpoints: leaving it alone so that it stops");
            }
        }

        let state = (status.control_state, status.site_state, status.mode_in_effect, status.faults);
        if shown != Some(state) {
            shown = Some(state);
            eprintln!(
                "now {:?}, site signal {:?}, mode {}, faults {:#x}",
                state.0,
                state.1,
                state.2.name(),
                state.3
            );
        }
        // Saved outside the lock: a slow disk must not hold up the control loop's clients.
        if let Some(s) = save {
            saved_at = Instant::now();
            let result = store.save(&s);
            if let Err(e) = &result {
                eprintln!("cannot save state: {e}");
            }
            app.shared.lock().unwrap().controller.set_storage_failed(result.is_err());
        }

        next += CYCLE;
        let now = Instant::now();
        if next > now {
            std::thread::sleep(next - now);
        } else {
            next = now; // the machine slept, or a cycle overran: do not try to catch up
        }
    }
}
