//! T-13 and T-19: starting, stopping and refusing to start. Each test runs its own fluxnode.

use fluxnode_modbus::client::Client;
use fluxnode_modbus::map::*;
use std::fs;
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::thread::sleep;
use std::time::Duration;

struct Daemon {
    dir: PathBuf,
    port: u16,
    child: Option<Child>,
}

impl Daemon {
    fn new(name: &str) -> Daemon {
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let port = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        let config = include_str!("../../../config/test.toml")
            .replace("port = 1502", &format!("port = {port}"));
        fs::write(dir.join("fluxnode.toml"), config).unwrap();
        Daemon { dir, port, child: None }
    }

    fn command(&self) -> Command {
        let mut c = Command::new(env!("CARGO_BIN_EXE_fluxnode"));
        c.arg("--config").arg(self.dir.join("fluxnode.toml")).stderr(Stdio::null());
        c
    }

    fn start(&mut self) -> Client {
        self.child = Some(self.command().spawn().unwrap());
        self.connect()
    }

    /// Waits for it to answer.
    fn connect(&self) -> Client {
        for _ in 0..100 {
            if let Ok(c) = Client::connect(&format!("127.0.0.1:{}", self.port), 1) {
                return c;
            }
            sleep(Duration::from_millis(50));
        }
        panic!("fluxnode did not start");
    }

    /// Ends it without warning, as a power cut would.
    fn kill(&mut self) {
        if let Some(mut c) = self.child.take() {
            c.kill().unwrap();
            c.wait().unwrap();
        }
    }

    fn state(&self) -> PathBuf {
        self.dir.join("fluxnode-test-state.toml")
    }
}

impl Drop for Daemon {
    fn drop(&mut self) {
        self.kill();
    }
}

/// Sends a site signal once a second.
fn signal(c: &mut Client, seconds: u16, counter: &mut u16) {
    for _ in 0..seconds {
        *counter += 1;
        c.write(SITE_IMPORT_LIMIT, &[1600, 1600, *counter]).unwrap();
        sleep(Duration::from_secs(1));
    }
}

#[test]
fn a_restart_keeps_the_limits_and_waits_for_the_site() {
    let mut d = Daemon::new("restart");
    let mut c = d.start();
    let command = [Mode::MATCH_LOAD, 300, 250, 400, 0, NONE, 7];
    c.write(MODE, &command).unwrap();
    sleep(Duration::from_millis(1500));
    assert_eq!(c.read(CONTROL_STATE, 1).unwrap(), [1]);
    d.kill();

    let mut c = d.start();
    sleep(Duration::from_millis(1200));
    assert_eq!(c.read(COMMAND.0, COMMAND.1).unwrap(), command);
    assert_eq!(c.read(ACCEPTED_SEQUENCE, 1).unwrap(), [7]);
    // Asked for match-load, using match-solar, starting, site never heard.
    assert_eq!(c.read(MODE_REQUESTED, 4).unwrap(), [Mode::MATCH_LOAD, Mode::MATCH_SOLAR, 0, 0]);
    assert_eq!(c.read(EFFECTIVE_IMPORT_LIMIT, 1).unwrap(), [0]);

    // The saved limits apply once the site has been healthy for the recovery time of 6 seconds.
    let mut counter = 0;
    signal(&mut c, 5, &mut counter);
    assert_eq!(c.read(EFFECTIVE_IMPORT_LIMIT, 1).unwrap(), [0]);
    signal(&mut c, 5, &mut counter);
    assert_eq!(c.read(SITE_SIGNAL_STATE, 1).unwrap(), [1]);
    assert_eq!(c.read(EFFECTIVE_IMPORT_LIMIT, 1).unwrap(), [300]);
    assert_eq!(c.read(EFFECTIVE_DISCHARGE_LIMIT, 1).unwrap(), [0]);

    // Energy counted before a restart is still there after it.
    c.write(SIM_CAR_A_POWER, &[2000]).unwrap();
    signal(&mut c, 5, &mut counter);
    c.write(MODE, &[Mode::MATCH_SOLAR, 300, 250, 400, 0, NONE, 8]).unwrap(); // also saves the counters
    signal(&mut c, 2, &mut counter);
    d.kill();
    let mut c = d.start();
    assert!(c.read(ENERGY_VEHICLES, 2).unwrap()[1] > 0);
}

/// Commands may come every few seconds. Writing each of them would wear out the flash memory.
#[test]
fn quick_commands_are_not_all_saved() {
    let mut d = Daemon::new("quick");
    let mut c = d.start();
    for sequence in 1..=3 {
        c.write(MODE, &[5, NONE, NONE, NONE, NONE, NONE, sequence]).unwrap();
        sleep(Duration::from_millis(1100));
    }
    assert_eq!(c.read(ACCEPTED_SEQUENCE, 1).unwrap(), [3], "they are all obeyed");
    let saved = fs::read_to_string(d.state()).unwrap();
    assert!(saved.contains("sequence = 1"), "{saved}");
}

#[test]
fn an_unreadable_state_file_means_a_safe_start() {
    let mut d = Daemon::new("unreadable");
    fs::write(d.state(), "not a state file").unwrap();
    let mut c = d.start();
    sleep(Duration::from_millis(1200));
    assert_eq!(c.read(MODE_REQUESTED, 1).unwrap(), [0]);
    assert_eq!(c.read(EFFECTIVE_DISCHARGE_LIMIT, 1).unwrap(), [0]);
    assert_eq!(c.read(FAULTS, 2).unwrap(), [0, 1 << 7]);
}

#[test]
fn a_second_copy_does_not_start() {
    let mut d = Daemon::new("second");
    let _c = d.start();
    let Output { status, .. } = d.command().output().unwrap();
    assert!(!status.success());
}

#[test]
fn connections_are_limited_and_come_back() {
    let mut d = Daemon::new("connections");
    let first = d.start();
    let at = format!("127.0.0.1:{}", d.port);
    let mut rest: Vec<Client> = (0..7).map(|_| Client::connect(&at, 1).unwrap()).collect();
    for c in &mut rest {
        c.read(MAP_ID_REG, 1).unwrap();
    }
    let mut ninth = Client::connect(&at, 1).unwrap();
    assert!(ninth.read(MAP_ID_REG, 1).is_err());
    drop(first);
    sleep(Duration::from_millis(200));
    let mut again = Client::connect(&at, 1).unwrap();
    assert_eq!(again.read(MAP_ID_REG, 1).unwrap(), [MAP_ID]);
}

#[test]
fn conflicting_settings_stop_it_starting() {
    let d = Daemon::new("conflict");
    let file = d.dir.join("fluxnode.toml");
    let text = fs::read_to_string(&file).unwrap();
    fs::write(&file, text.replace("reduced_import_limit_a = 60", "reduced_import_limit_a = 600"))
        .unwrap();
    let out = d.command().stderr(Stdio::piped()).output().unwrap();
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("reduced_import_limit_a"));
}

/// Mode codes as the specification gives them.
struct Mode;
impl Mode {
    const MATCH_LOAD: u16 = 3;
    const MATCH_SOLAR: u16 = 4;
}

/// As when the program that keeps the log is restarted.
#[test]
fn it_outlives_the_reader_of_its_log() {
    let mut d = Daemon::new("log");
    let mut child = d.command().stderr(Stdio::piped()).spawn().unwrap();
    drop(child.stderr.take());
    d.child = Some(child);
    let mut c = d.connect();
    for _ in 0..2 {
        c.write(CLEAR.0, &[1]).unwrap(); // the node logs this
        c.read(MAP_ID_REG, 1).unwrap();
    }
    assert!(d.child.as_mut().unwrap().try_wait().unwrap().is_none(), "it stopped");
}
