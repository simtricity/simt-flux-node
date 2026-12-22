//! Runs `vflux ui` as a tester would, and uses it the way the page does.

use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

const CLIENT: &str = env!("CARGO_BIN_EXE_vflux");

fn fluxnode() -> PathBuf {
    let p = Path::new(CLIENT).with_file_name(format!("fluxnode{}", std::env::consts::EXE_SUFFIX));
    assert!(p.exists(), "build fluxnode first, with: cargo build");
    p
}

fn free_port() -> u16 {
    TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port()
}

/// The supplied test settings on a free port, in a file of their own.
fn settings(name: &str) -> (PathBuf, u16) {
    let port = free_port();
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let text = include_str!("../../../config/test.toml");
    let file = dir.join("fluxnode.toml");
    std::fs::write(&file, text.replace("port = 1502", &format!("port = {port}"))).unwrap();
    (file, port)
}

struct Running(Child);
impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

struct Page {
    _child: Running,
    port: u16,
}

impl Page {
    fn open(before: &[&str], after: &[&str]) -> Page {
        fluxnode();
        let mut child = Command::new(CLIENT)
            .args(before)
            .args(["ui", "--port", "0"])
            .args(after)
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
        let child = Running(child);
        let port = lines
            .find_map(|l| {
                l.unwrap().split_once("127.0.0.1:").and_then(|(_, r)| {
                    r.split(' ')
                        .next()
                        .filter(|_| r.contains("browser"))
                        .map(|p| p.parse().unwrap())
                })
            })
            .expect("the page's address");
        Page { _child: child, port }
    }

    fn raw(&self, request: &str) -> (u16, String) {
        let mut s = TcpStream::connect(("127.0.0.1", self.port)).unwrap();
        s.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
        s.write_all(request.as_bytes()).unwrap();
        let mut answer = Vec::new();
        s.read_to_end(&mut answer).unwrap();
        let answer = String::from_utf8_lossy(&answer).into_owned();
        (answer[9..12].parse().unwrap(), answer)
    }

    fn get(&self, path: &str) -> (u16, String) {
        self.raw(&format!("GET {path} HTTP/1.1\r\nHost: 127.0.0.1:{}\r\n\r\n", self.port))
    }

    fn state(&self) -> Value {
        let (_, answer) = self.get("/api/state");
        serde_json::from_str(answer.split_once("\r\n\r\n").unwrap().1).unwrap()
    }

    fn post(&self, body: &str, headers: &str) -> (u16, String) {
        self.raw(&format!(
            "POST /api/do HTTP/1.1\r\nHost: 127.0.0.1:{}\r\n{headers}Content-Length: {}\r\n\r\n{body}",
            self.port,
            body.len()
        ))
    }

    /// `Err` holds the reason the page would show.
    fn ask(&self, action: Value) -> Result<(), String> {
        let (status, answer) = self.post(&action.to_string(), "Content-Type: application/json\r\n");
        if status == 200 {
            return Ok(());
        }
        let v: Value = serde_json::from_str(answer.split_once("\r\n\r\n").unwrap().1).unwrap();
        Err(v["error"]["text"].as_str().unwrap().to_owned())
    }

    fn wait(&self, what: &str, seconds: u64, ok: impl Fn(&Value) -> bool) -> Value {
        let started = Instant::now();
        loop {
            let s = self.state();
            if ok(&s) {
                return s;
            }
            assert!(started.elapsed().as_secs() < seconds, "waited {seconds} s for {what}: {s:#}");
            std::thread::sleep(Duration::from_millis(100));
        }
    }
}

/// The site's own limits, and its uncontrolled load.
fn supply(import_kw: f64, export_kw: f64, load_kw: f64) -> Value {
    json!({"import_kw": import_kw, "export_kw": export_kw, "load_kw": load_kw, "load_max_kw": 27,
        "solar_kw": 0, "solar_max_kw": 30})
}

fn near(v: &Value, want: f64) -> bool {
    v.as_f64().is_some_and(|v| (v - want).abs() < 1.5)
}

fn client(port: u16, args: &[&str]) -> (bool, String) {
    let out = Command::new(CLIENT)
        .args(["--at", &format!("127.0.0.1:{port}")])
        .args(args)
        .output()
        .unwrap();
    let text = [out.stdout, out.stderr].concat();
    (out.status.success(), String::from_utf8_lossy(&text).into_owned())
}

#[test]
fn drives_the_node_and_shares_it_with_the_command_line() {
    let (file, port) = settings("drives");
    let p = Page::open(&[], &["--config", file.to_str().unwrap()]);
    p.wait("the site signal", 12, |s| {
        s["live"]["site"] == "healthy" && near(&s["live"]["import_limit"], 100.0)
    });

    p.ask(json!({"do": "car-arrives", "connector": "a", "kw": 150, "kwh": null})).unwrap();
    p.wait("car A to draw", 5, |s| near(&s["live"]["vehicles"], 150.0));
    p.ask(
        json!({"do": "command", "mode": "hold", "import": "unlimited", "export": 0, "charge": 25, "discharge": 0, "stop": null}),
    )
    .unwrap();
    let s = p.wait("no boost", 5, |s| {
        near(&s["live"]["vehicles"], 99.5) && near(&s["live"]["battery"], 0.0)
    });
    assert_eq!(s["command"]["discharge"], 0.0);
    assert_eq!((&s["command"]["charge"], &s["live"]["charge_limit"]), (&json!(25.0), &json!(25.0)));
    assert_eq!(s["command"]["import"], Value::Null);
    p.ask(json!({"do": "sun", "kw": 20})).unwrap();
    p.wait("the sun", 5, |s| near(&s["live"]["solar"], 20.0));
    p.ask(json!({"do": "battery-level", "kwh": 90})).unwrap();
    p.wait("the battery level", 5, |s| near(&s["live"]["stored"], 90.0));

    // The command line works alongside, and the page sees what it did.
    assert!(client(port, &["car", "b", "arrive", "--kw", "60"]).0);
    p.wait("car B", 3, |s| s["sim"]["cars"][1]["kw"] == 60.0);
    for run in ["demo", "test"] {
        let (ok, why) = client(port, &[run]);
        assert!(!ok && why.contains("another client is acting as the site controller"), "{why}");
    }
    assert!(client(port, &["set", "match-load"]).0);
    let s = p.wait("the page to step back", 3, |s| s["flux"]["taken_over"] == true);
    assert_eq!((&s["flux"]["on"], &s["command"]["mode"]), (&json!(false), &json!("match-load")));

    // It never leaves out a limit without saying so, and passes on what the node refuses.
    let e = p
        .ask(json!({"do": "command", "mode": "hold", "import": 10, "export": 0, "stop": null}))
        .unwrap_err();
    assert!(e.contains("charge"), "{e}");
    assert!(p.ask(json!({"do": "car-arrives", "connector": "a", "kw": -5, "kwh": null})).is_err());
    assert!(p.ask(json!({"do": "battery-level", "kwh": 500})).is_err());
    assert!(p.ask(json!({"do": "fail", "names": ["nonsense"]})).is_err());
    p.ask(json!({"do": "car-leaves", "connector": "a"})).unwrap();
    p.wait("car A to leave", 3, |s| s["sim"]["cars"][0]["kw"] == 0.0);
}

#[test]
fn signals_repeat_and_can_go_quiet() {
    let (file, _) = settings("signals");
    let p = Page::open(&[], &["--config", file.to_str().unwrap()]);
    p.wait("the site signal", 12, |s| s["live"]["site"] == "healthy");
    p.ask(json!({"do": "site", "on": false, "supply": supply(150.0, 0.0, 10.0)})).unwrap();
    p.wait("the reduced limit", 8, |s| {
        s["live"]["site"] == "lost" && near(&s["live"]["site_import_limit_a"], 60.0)
    });
    p.ask(json!({"do": "site", "on": true, "supply": supply(100.0, 0.0, 27.0)})).unwrap();
    p.wait("the signal to return", 12, |s| {
        // 100 kW less 2 %, less 27 kW, in amps on the busiest phase.
        s["live"]["site"] == "healthy" && near(&s["live"]["site_import_limit_a"], 105.0)
    });
    // By now the 20 s timer would have ended without repeated commands.
    let s = p.wait("25 s to pass", 26, |s| s["live"]["uptime"].as_u64() >= Some(25));
    assert_eq!(s["live"]["control"], "following");
    assert!(s["command"]["sequence"].as_u64().unwrap() >= 3, "{s:#}");
    p.ask(json!({"do": "flux", "on": false})).unwrap();
    p.wait("the fallback", 25, |s| s["live"]["control"] == "offline");
    p.ask(json!({"do": "flux", "on": true})).unwrap();
    p.wait("Flux to return", 3, |s| s["live"]["control"] == "following");
}

#[test]
fn changes_settings_by_restarting() {
    let (file, _) = settings("changes");
    let given = std::fs::read_to_string(&file).unwrap();
    let p = Page::open(&[], &["--config", file.to_str().unwrap()]);
    p.ask(json!({"do": "car-arrives", "connector": "b", "kw": 60, "kwh": 30})).unwrap();
    p.ask(json!({"do": "sun", "kw": 15})).unwrap();
    p.ask(json!({"do": "battery-level", "kwh": 90})).unwrap();
    p.ask(json!({"do": "fail", "names": ["grid-down"]})).unwrap();

    let set = |v: Value| p.ask(json!({"do": "settings", "values": v}));
    let uptime = p.wait("it to run a while", 5, |s| s["live"]["uptime"].as_u64() > Some(2));
    let e = set(json!({"control.reserve_kwh": 5})).unwrap_err();
    assert!(e.contains("reserve_kwh (5) must be from"), "{e}");
    assert!(set(json!({"modbus.port": 502})).is_err());
    let s = p.state();
    assert_eq!(s["identity"]["reserve"], 40.0);
    assert!(s["live"]["uptime"].as_u64() >= uptime["live"]["uptime"].as_u64(), "it was restarted");

    // A smaller battery than the level it was to start at is fine: the page sets the level itself.
    set(json!({"control.reserve_kwh": 80, "site.reduced_import_limit_a": 30.5, "device.capacity_kwh": 100}))
        .unwrap();
    let s = p.wait("the first cycle", 3, |s| near(&s["live"]["stored"], 90.0));
    assert_eq!(s["identity"]["reserve"], 80.0);
    assert_eq!(s["identity"]["reduced_import_a"], 30.5);
    assert_eq!(s["sim"]["sun"], 15.0);
    assert_eq!(s["sim"]["cars"][1]["kw"], 60.0);
    assert!(near(&s["sim"]["cars"][1]["kwh"], 30.0));
    assert_eq!(s["sim"]["failures"], json!(["grid-down"]));
    // Less solar than there was sun: the sun comes down with it.
    set(json!({"device.solar_kw": 10})).unwrap();
    assert_eq!(p.state()["sim"]["sun"], 10.0);
    p.wait("the site signal to return", 14, |s| s["live"]["site"] == "healthy");

    assert_eq!(std::fs::read_to_string(&file).unwrap(), given, "the file given is never changed");
    let (_, saved) = p.get("/api/fluxnode.toml");
    let saved = saved.split_once("\r\n\r\n").unwrap().1;
    let copy = file.with_file_name("saved.toml");
    std::fs::write(&copy, saved).unwrap();
    assert!(saved.contains("reserve_kwh = 80"));
    let check = Command::new(fluxnode()).args(["--check", "--config"]).arg(&copy).status().unwrap();
    assert!(check.success());
}

/// Files with a page of their own, so that adding to the folder disturbs nothing.
#[test]
fn picks_hardware_from_the_folder() {
    let (file, _) = settings("hardware");
    let vendors = file.with_file_name("vendors");
    std::fs::create_dir(&vendors).unwrap();
    let args = ["--config", file.to_str().unwrap(), "--vendors", vendors.to_str().unwrap()];
    let p = Page::open(&[], &args);
    let find = |s: &Value, name: &str| {
        let list = s["hardware"]["list"].as_array().unwrap();
        list.iter().find(|h| h["name"] == name).cloned()
    };
    // The settings file has the ratings of the example, and the supplied files are built in.
    let s = p.state();
    assert_eq!(
        (&s["hardware"]["name"], &s["hardware"]["changed"]),
        (&json!("example"), &json!(false))
    );
    for name in ["ac-215-100", "dc-188-280"] {
        assert_eq!(find(&s, name).unwrap()["error"], Value::Null, "{name}");
    }

    // The level is kept as a share of the battery. Cars and limits outside the device stay.
    p.ask(json!({"do": "battery-level", "kwh": 100})).unwrap();
    p.ask(json!({"do": "car-arrives", "connector": "a", "kw": 60, "kwh": null})).unwrap();
    let set = |h: Value, v: Value| p.ask(json!({"do": "settings", "hardware": h, "values": v}));
    set(json!("ac-215-100"), json!({})).unwrap();
    let s = p.wait("the first cycle", 3, |s| near(&s["live"]["stored"], 107.5));
    assert_eq!(
        (&s["identity"]["export_kw"], &s["identity"]["vehicle_kw"]),
        (&json!(100.0), &json!(0.0))
    );
    assert_eq!(
        (&s["identity"]["max_import_a"], &s["identity"]["reserve"]),
        (&json!(185.0), &json!(40.0))
    );
    assert_eq!(s["hardware"]["name"], "ac-215-100");
    assert_eq!(s["sim"]["loop_remote"], true);
    p.ask(json!({"do": "site", "on": true, "supply": supply(150.0, 60.0, 10.0)})).unwrap();
    p.ask(json!({"do": "command", "mode": "full-discharge", "import": "unlimited",
        "export": 40, "charge": "unlimited", "discharge": "unlimited", "stop": null}))
        .unwrap();
    let s = p.wait("export", 14, |s| near(&s["live"]["grid"], -39.5));
    assert_eq!(s["live"]["export_limited_by"], json!(["trading-or-fallback"]));
    p.ask(json!({"do": "site", "on": true, "supply": supply(150.0, 0.0, 0.0)})).unwrap();
    p.wait("the site to stop export", 5, |s| near(&s["live"]["grid"], 0.0));

    // A file added while it runs appears, and one with a mistake says so and cannot be chosen.
    let text = include_str!("../../../vendors/dc-188-280.toml");
    let add = |name: &str, text: String| std::fs::write(vendors.join(name), text).unwrap();
    add("mine.toml", text.replace("capacity_kwh = 188", "capacity_kwh = 94"));
    add("bad.toml", text.replace("capacity_kwh", "capacity"));
    add("worse.toml", text.replace("grid_export_kw = 0 ", "grid_export_kw = 500 "));
    add("notes.txt", "not hardware".into());
    let s =
        p.wait("the files", 3, |s| ["mine", "bad", "worse"].iter().all(|n| find(s, n).is_some()));
    assert!(find(&s, "notes").is_none());
    assert!(find(&s, "bad").unwrap()["error"]["text"]
        .as_str()
        .unwrap()
        .contains("unknown field `capacity`"));
    assert!(find(&s, "worse").unwrap()["error"]["text"]
        .as_str()
        .unwrap()
        .contains("grid_import_kw"));
    assert!(set(json!("bad"), json!({})).unwrap_err().contains("bad.toml cannot be used"));
    assert!(set(json!("nothing"), json!({})).unwrap_err().contains("there is no hardware"));
    assert_eq!(p.state()["hardware"]["name"], "ac-215-100", "a refusal changes nothing");

    // Choose it with one rating changed, save it, and put it back in the folder.
    set(json!("mine"), json!({"device.solar_kw": 25})).unwrap();
    let s = p.wait("the first cycle", 3, |s| near(&s["live"]["stored"], 47.0));
    assert_eq!((&s["hardware"]["name"], &s["hardware"]["changed"]), (&json!("mine"), &json!(true)));
    assert_eq!(s["identity"]["solar_kw"], 25.0);
    let (_, saved) = p.get("/api/hardware.toml");
    add("saved.toml", saved.split_once("\r\n\r\n").unwrap().1.to_owned());
    let s = p.wait("the saved file", 3, |s| find(s, "saved").is_some());
    let saved = find(&s, "saved").unwrap();
    assert_eq!((&saved["error"], &saved["device"]["solar_kw"]), (&Value::Null, &json!(25)));

    // A file in the folder takes the place of the one built in, and gives it back when it goes.
    add("example.toml", text.replace("capacity_kwh = 188", "capacity_kwh = 77"));
    p.wait("the folder's own", 3, |s| find(s, "example").unwrap()["device"]["capacity_kwh"] == 77);
    std::fs::remove_file(vendors.join("example.toml")).unwrap();
    p.wait("the built-in one", 3, |s| find(s, "example").unwrap()["device"]["capacity_kwh"] == 200);
}

/// The two kinds of device do opposite things when the link is cut.
#[test]
fn cutting_the_link_does_what_the_kind_of_device_must() {
    let run = |name: &str, device: &str| {
        let (file, _) = settings(name);
        let p = Page::open(&[], &["--config", file.to_str().unwrap(), "--hardware", device]);
        p.ask(json!({"do": "sun", "kw": 20})).unwrap();
        p.wait("a healthy start", 12, |s| {
            s["live"]["site"] == "healthy" && near(&s["live"]["battery"], -20.0)
        });
        p
    };
    std::thread::scope(|t| {
        // On the device: the node loses both messages, and carries on.
        t.spawn(|| {
            let p = run("link-device", "dc-188-280");
            p.ask(json!({"do": "link", "on": false})).unwrap();
            let e = p.ask(json!({"do": "flux", "on": true})).unwrap_err();
            assert!(e.contains("the link is cut"), "{e}");
            let s = p.wait("the reduced limit", 8, |s| s["live"]["site"] == "lost");
            assert_eq!((&s["cut"], &s["sim"]["stopped"]), (&json!(true), &json!(0)));
            assert!(near(&s["sim"]["battery"], -20.0), "it should still store solar: {s:#}");
            p.ask(json!({"do": "link", "on": true})).unwrap();
            let s = p.wait("both messages", 12, |s| s["live"]["site"] == "healthy");
            assert_eq!((&s["flux"]["on"], &s["site"]["on"]), (&json!(true), &json!(true)));
            // A hung loop: the hardware stops only its grid converter.
            p.ask(json!({"do": "fail", "names": ["node-hung"]})).unwrap();
            let s = p.wait("the grid converter to stop", 8, |s| s["sim"]["stopped"] == 1);
            assert!(s["sim"]["since_contact"].as_f64().unwrap() >= 5.0);
        });
        // At the site: nothing reaches the device, so all of it stops after 5 s.
        t.spawn(|| {
            let p = run("link-site", "ac-215-100");
            for (broken, mended) in [
                (json!({"do": "link", "on": false}), json!({"do": "link", "on": true})),
                (json!({"do": "fail", "names": ["node-hung"]}), json!({"do": "fail", "names": []})),
            ] {
                p.ask(broken).unwrap();
                let s = p.wait("the device to stop", 8, |s| s["sim"]["stopped"] == 2);
                assert!(s["sim"]["since_contact"].as_f64().unwrap() >= 5.0);
                assert_eq!((&s["sim"]["battery"], &s["sim"]["solar"]), (&json!(0.0), &json!(0.0)));
                p.ask(mended).unwrap();
                p.wait("the device to start again", 8, |s| near(&s["sim"]["battery"], -20.0));
            }
        });
    });
}

/// Settings in words, and a device that would not stop in time.
#[test]
fn moves_the_control_loop_only_if_the_device_can_stop_itself() {
    let (file, _) = settings("moves");
    let p = Page::open(&[], &["--config", file.to_str().unwrap()]);
    let set = |v: Value| p.ask(json!({"do": "settings", "values": v}));
    let e = set(json!({"device.control_loop": "remote", "device.watchdog_s": 0})).unwrap_err();
    assert!(e.contains("must stop by itself"), "{e}");
    let e = set(json!({"device.control_loop": "remote", "device.watchdog_s": 30})).unwrap_err();
    assert!(e.contains("33 s"), "{e}");
    assert!(set(json!({"device.control_loop": "cloud"})).unwrap_err().contains("cannot be set"));
    assert!(set(json!({"device.watchdog_s": "soon"})).is_err());
    assert_eq!(p.state()["sim"]["loop_remote"], false, "a refusal changes nothing");
    // A hung loop is cured by the restart.
    p.ask(json!({"do": "fail", "names": ["node-hung"]})).unwrap();
    set(json!({"device.control_loop": "remote", "device.watchdog_s": 30, "device.trip_device_s": 5}))
        .unwrap();
    let s = p.wait("the first cycle", 3, |s| s["live"]["uptime"].as_u64() >= Some(1));
    assert_eq!((&s["sim"]["loop_remote"], &s["sim"]["failures"]), (&json!(true), &json!([])));
    let (_, saved) = p.get("/api/hardware.toml");
    assert!(saved.contains("control_loop = \"remote\"") && saved.contains("trip_device_s = 5"));
}

/// The page looks up every part of itself by name.
#[test]
fn every_part_the_script_names_is_on_the_page() {
    let (page, script) = (include_str!("../ui/index.html"), include_str!("../ui/app.js"));
    for id in script.split("$(\"").skip(1).map(|r| r.split('"').next().unwrap()) {
        assert_eq!(page.matches(&format!(" id=\"{id}\"")).count(), 1, "#{id}");
    }
}

#[test]
fn writes_a_settings_file_fluxnode_accepts() {
    let dir = settings("writes").0.with_file_name("out.toml");
    for name in ["ac-215-100", "dc-188-280", "example"] {
        let out = Command::new(CLIENT).args(["settings", "--hardware", name]).output().unwrap();
        assert!(out.status.success(), "{name}");
        // The example's site limits must not reach a real site by accident.
        let text = String::from_utf8_lossy(&out.stdout);
        for limit in ["max_import_a", "reduced_import_limit_a", "reduced_export_limit_a"] {
            assert!(text.contains(&format!("\n{limit} = 0\n")), "{name}: {limit}");
        }
        std::fs::write(&dir, out.stdout).unwrap();
        let check =
            Command::new(fluxnode()).args(["--check", "--config"]).arg(&dir).output().unwrap();
        assert!(check.status.success(), "{name}: {}", String::from_utf8_lossy(&check.stderr));
    }
    let out = Command::new(CLIENT).args(["settings", "--hardware", "none"]).output().unwrap();
    assert!(!out.status.success());
}

#[test]
fn joins_a_running_node_without_taking_it_over() {
    let (file, port) = settings("joins");
    let mut d = Running(
        Command::new(fluxnode()).arg("--config").arg(&file).stderr(Stdio::null()).spawn().unwrap(),
    );
    let at = format!("127.0.0.1:{port}");
    while TcpStream::connect(&at).is_err() {
        std::thread::sleep(Duration::from_millis(50));
    }
    let p = Page::open(&["--at", &at], &[]);
    std::thread::sleep(Duration::from_secs(3));
    let s = p.state();
    assert_eq!((&s["own"], &s["command"]["sequence"]), (&json!(false), &json!(0)));
    assert_eq!(s["live"]["site"], "never", "it sends nothing until asked");
    let e = p.ask(json!({"do": "settings", "values": {"control.reserve_kwh": 50}})).unwrap_err();
    assert!(e.contains("did not start fluxnode"), "{e}");
    assert_eq!(p.get("/api/fluxnode.toml").0, 404);
    drop(p);
    std::thread::sleep(Duration::from_millis(500));
    assert!(d.0.try_wait().unwrap().is_none(), "it stopped a fluxnode it did not start");

    let looking = Page::open(&["--at", &at], &["--view-only"]);
    let e = looking.ask(json!({"do": "car-arrives", "connector": "a", "kw": 50, "kwh": null}));
    assert!(e.unwrap_err().contains("view only"));
    assert_eq!(looking.state()["sim"]["cars"][0]["kw"], 0.0);
}

#[test]
fn its_fluxnode_stops_with_it() {
    let (file, port) = settings("stops");
    let p = Page::open(&[], &["--config", file.to_str().unwrap()]);
    assert!(TcpStream::connect(("127.0.0.1", port)).is_ok());
    drop(p); // killed, with no chance to tidy up
    let started = Instant::now();
    while TcpStream::connect(("127.0.0.1", port)).is_ok() {
        assert!(started.elapsed().as_secs() < 5, "fluxnode is still running");
        std::thread::sleep(Duration::from_millis(100));
    }
}

#[test]
fn only_its_own_page_may_use_it() {
    let (file, _) = settings("refuses");
    let p = Page::open(&[], &["--config", file.to_str().unwrap()]);
    let json = "Content-Type: application/json\r\n";
    let body = r#"{"do":"sun","kw":9}"#;
    let own = format!("{json}Origin: http://127.0.0.1:{}\r\n", p.port);
    assert_eq!(p.post(body, &own).0, 200);
    assert_eq!(p.post(body, &format!("{json}Origin: http://example.com\r\n")).0, 403);
    assert_eq!(p.post(body, "Content-Type: text/plain\r\n").0, 415);
    let other = "GET /api/state HTTP/1.1\r\nHost: example.com\r\n\r\n";
    assert_eq!(p.raw(other).0, 403);
    assert_eq!(p.raw("GET / HTTP/1.1\r\n\r\n").0, 403);
    assert_eq!(p.raw("nonsense\r\n\r\n").0, 400);
    // Too long: it closes the connection without reading the rest, and carries on.
    let mut long = TcpStream::connect(("127.0.0.1", p.port)).unwrap();
    let _ = long.write_all(format!("GET /{} HTTP/1.1\r\n", "a".repeat(100_000)).as_bytes());
    let _ = long.read_to_end(&mut Vec::new());
    assert_eq!(p.get("/../Cargo.toml").0, 404);
    assert_eq!(p.post("{", json).0, 400);
    assert_eq!(p.state()["sim"]["sun"], 9.0);
}

/// Everything the page uses is built in: no file it is made of names another address to load from.
#[test]
fn nothing_comes_from_the_internet() {
    let (file, _) = settings("offline");
    let p = Page::open(&[], &["--config", file.to_str().unwrap()]);
    let (status, page) = p.get("/");
    assert_eq!(status, 200);
    assert!(page.contains("Content-Security-Policy: default-src 'none'"));
    for path in [
        "/style.css",
        "/app.js",
        "/run.html",
        "/remote.html",
        "/build.html",
        "/docs.js",
        "/lang/en.json",
        "/lang/zh-CN.json",
        "/gsap.min.js",
        "/mono-400.woff2",
        "/mono-500.woff2",
        "/display-600.woff2",
    ] {
        assert_eq!(p.get(path).0, 200, "{path}");
    }
    for own in
        ["/", "/style.css", "/app.js", "/run.html", "/remote.html", "/build.html", "/docs.js"]
            .map(|f| p.get(f).1)
    {
        let text = own.replace("http://www.w3.org/2000/svg", ""); // a name, never fetched
        assert!(!text.contains("http://") && !text.contains("https://"));
    }
}

#[test]
fn ends_quietly_when_nobody_reads_its_output() {
    for args in [["--help", ""], ["settings", "--hardware=example"], ["--version", ""]] {
        let args: Vec<&str> =
            args.iter().flat_map(|a| a.split('=')).filter(|a| !a.is_empty()).collect();
        let mut c = Command::new(CLIENT)
            .args(&args)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        drop(c.stdout.take());
        let out = c.wait_with_output().unwrap();
        assert_eq!(String::from_utf8_lossy(&out.stderr), "", "{args:?}");
        assert!(out.status.success(), "{args:?}");
    }
}

/// Every package in the lock file is either in the notices, or only used while building.
#[test]
fn licence_notices_are_up_to_date() {
    let notices = include_str!("../../../LICENCES-RUST.txt").replace("\r\n", "\n");
    let lock: toml::Table = include_str!("../../../Cargo.lock").parse().unwrap();
    for p in lock["package"].as_array().unwrap() {
        let (name, version) = (p["name"].as_str().unwrap(), p["version"].as_str().unwrap());
        let ours = p.get("source").is_none();
        let building =
            ["proc-macro2", "quote", "serde_derive", "syn", "unicode-ident"].contains(&name);
        if !ours && !building {
            let entry = format!("\n{name} {version}\n");
            assert!(notices.contains(&entry), "{name} {version}: run scripts/licences.py");
        }
    }
}
