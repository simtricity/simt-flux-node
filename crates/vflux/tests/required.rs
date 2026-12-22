//! Is the list of required registers long enough? A relay in front of fluxnode makes it look like a
//! maker's own firmware that reports nothing optional. Everything meant for a real device must still work.

use fluxnode_modbus::client::{Client, Error};
use fluxnode_modbus::map::*;
use fluxnode_modbus::server::{serve, Options, Registers};
use fluxnode_modbus::Exception;
use std::collections::HashSet;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const CLIENT: &str = env!("CARGO_BIN_EXE_vflux");

struct Running(Child);
impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

struct Relay(Mutex<Client>);

impl Relay {
    fn ask<T>(&self, f: impl FnOnce(&mut Client) -> Result<T, Error>) -> Result<T, Exception> {
        f(&mut self.0.lock().unwrap()).map_err(|e| match e {
            Error::Exception(2) => Exception::IllegalAddress,
            Error::Exception(3) => Exception::IllegalValue,
            other => panic!("the relay lost fluxnode: {other:?}"),
        })
    }
}

impl Registers for Relay {
    fn read(&self, address: u16, count: u16) -> Result<Vec<u16>, Exception> {
        if address >= SIMULATOR.0 {
            return Err(Exception::IllegalAddress);
        }
        let mut words = self.ask(|c| c.read(address, count))?;
        for (name, start, long) in REGISTERS {
            for a in *start..start + long {
                let Some(word) = a.checked_sub(address).and_then(|i| words.get_mut(usize::from(i)))
                else {
                    continue;
                };
                if a == FEATURES {
                    *word &= !features::SIMULATOR;
                } else if OPTIONAL.contains(start) {
                    let signed = *name == "HIGHEST_CELL_TEMPERATURE";
                    *word = if signed { NONE_SIGNED } else { NONE };
                }
            }
        }
        Ok(words)
    }

    fn write(&self, _: SocketAddr, address: u16, values: &[u16]) -> Result<(), Exception> {
        if address >= SIMULATOR.0 {
            return Err(Exception::IllegalAddress);
        }
        self.ask(|c| c.write(address, values))
    }
}

/// A fluxnode, and the address of a relay to it.
fn bare_device(name: &str) -> (Running, String) {
    let port = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let text = include_str!("../../../config/test.toml");
    let file = dir.join("fluxnode.toml");
    std::fs::write(&file, text.replace("port = 1502", &format!("port = {port}"))).unwrap();
    let fluxnode =
        Path::new(CLIENT).with_file_name(format!("fluxnode{}", std::env::consts::EXE_SUFFIX));
    let d =
        Command::new(fluxnode).arg("--config").arg(&file).stderr(Stdio::null()).spawn().unwrap();
    let d = Running(d);
    let client = (0..100)
        .find_map(|_| {
            std::thread::sleep(Duration::from_millis(50));
            Client::connect(&format!("127.0.0.1:{port}"), 1).ok()
        })
        .expect("fluxnode to start");
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let at = listener.local_addr().unwrap().to_string();
    let options = Options { unit_id: 1, max_connections: 8, idle_timeout: Duration::from_secs(30) };
    std::thread::spawn(move || serve(listener, options, Arc::new(Relay(Mutex::new(client)))));
    (d, at)
}

fn run(at: &str, args: &[&str]) -> String {
    let out = Command::new(CLIENT).args(["--at", at]).args(args).output().unwrap();
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    assert!(out.status.success(), "{args:?}: {text}{}", String::from_utf8_lossy(&out.stderr));
    text
}

/// A value that is not reported must be shown as that, not as a number.
fn no_nonsense(text: &str) {
    for bad in ["NaN", "6553", "65535", "4294967295", "42949672", "ffffffff", "-3276"] {
        assert!(!text.contains(bad), "{bad} in {text}");
    }
}

#[test]
fn a_device_with_only_the_required_registers_passes_the_tests() {
    let (_d, at) = bare_device("required-tests");
    let status = run(&at, &["status"]);
    assert!(status.contains("Flux Node not reported"), "{status}");
    no_nonsense(&status);
    let report = run(&at, &["test"]);
    for test in ["T-04", "T-05", "T-14"] {
        assert!(report.contains(&format!("PASS  {test}")), "{report}");
    }
    assert!(report.contains("3 passed, 0 failed"), "{report}");
    no_nonsense(&report);
}

#[test]
fn the_page_shows_a_device_with_only_the_required_registers() {
    let (_d, at) = bare_device("required-page");
    let port = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let page = Command::new(CLIENT)
        .args(["--at", &at, "ui", "--port", &port.to_string()])
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    let _page = Running(page);
    let state = (0..100)
        .find_map(|_| {
            std::thread::sleep(Duration::from_millis(50));
            let mut s = TcpStream::connect(("127.0.0.1", port)).ok()?;
            write!(
                s,
                "GET /api/state HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n"
            )
            .ok()?;
            let mut text = String::new();
            s.read_to_string(&mut text).ok()?;
            text.contains("\"live\"").then_some(text)
        })
        .expect("the page to show the device");
    no_nonsense(&state);
    let json: serde_json::Value =
        serde_json::from_str(state.split_once("\r\n\r\n").unwrap().1).unwrap();
    assert!(json["live"]["demand"].is_null() && json["identity"]["software"].is_null());
    assert_eq!(json["identity"]["capacity"], 200.0);
    assert!(json["live"]["stored"].as_f64().unwrap() > 0.0);
}

#[test]
fn nothing_that_is_written_is_optional() {
    let names: HashSet<u16> = OPTIONAL.iter().copied().collect();
    assert_eq!(names.len(), OPTIONAL.len());
    for (start, count) in [COMMAND, RESULT, SITE, CLEAR] {
        assert!((start..start + count).all(|a| !names.contains(&a)));
    }
    let real = REGISTERS.iter().filter(|r| r.1 < SIMULATOR.0).count();
    assert_eq!((real - names.len(), names.len()), (49, 31), "change the counts on the page too");
}
