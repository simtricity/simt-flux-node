//! `vflux ui`: a page for driving the node from a browser on the same machine.
//!
//! A browser cannot speak Modbus TCP, so this program does it for the page. It listens only on
//! 127.0.0.1, and everything the page needs is built in: nothing is ever fetched from the internet.

use crate::device::{Connector, Order};
use crate::hardware::{self, Vendors};
use crate::option;
use crate::session::{NewValue, Session, Supply, Target};
use crate::words::{said, Said};
use fluxnode_core::{Limit, Mode};
use serde::Deserialize;
use std::collections::BTreeMap;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;
use toml::Table;

const PORT: u16 = 8150;
const MAX_HEAD: u64 = 16 * 1024;
const MAX_BODY: usize = 64 * 1024;
const MAX_CONNECTIONS: usize = 32;

/// Used when no settings file is given: short timers. The ratings then come from a hardware file.
const SETTINGS: &str = include_str!("../../../config/test.toml");

const WOFF2: &str = "font/woff2";
const FILES: &[(&str, &str, &[u8])] = &[
    ("/", "text/html; charset=utf-8", include_bytes!("../ui/index.html")),
    ("/style.css", "text/css; charset=utf-8", include_bytes!("../ui/style.css")),
    ("/run.html", "text/html; charset=utf-8", include_bytes!("../ui/run.html")),
    ("/remote.html", "text/html; charset=utf-8", include_bytes!("../ui/remote.html")),
    ("/build.html", "text/html; charset=utf-8", include_bytes!("../ui/build.html")),
    ("/docs.js", "text/javascript; charset=utf-8", include_bytes!("../ui/docs.js")),
    ("/lang/en.json", "application/json", include_bytes!("../ui/lang/en.json")),
    ("/lang/zh-CN.json", "application/json", include_bytes!("../ui/lang/zh-CN.json")),
    ("/app.js", "text/javascript; charset=utf-8", include_bytes!("../ui/app.js")),
    (
        "/gsap.min.js",
        "text/javascript; charset=utf-8",
        include_bytes!("../ui/third-party/gsap.min.js"),
    ),
    ("/mono-400.woff2", WOFF2, include_bytes!("../ui/third-party/ibm-plex-mono-latin-400.woff2")),
    ("/mono-500.woff2", WOFF2, include_bytes!("../ui/third-party/ibm-plex-mono-latin-500.woff2")),
    (
        "/display-600.woff2",
        WOFF2,
        include_bytes!("../ui/third-party/titillium-web-latin-600.woff2"),
    ),
];

/// The browser itself refuses to load or send anything outside this program.
const POLICY: &str = "default-src 'none'; script-src 'self'; style-src 'self'; font-src 'self'; \
                      connect-src 'self'; img-src 'self' data:; base-uri 'none'; \
                      form-action 'none'; frame-ancestors 'none'";

/// What the page can ask for.
#[derive(Debug, Deserialize)]
#[serde(tag = "do", rename_all = "kebab-case", deny_unknown_fields)]
enum Action {
    Command {
        mode: String,
        import: LimitValue,
        export: LimitValue,
        charge: LimitValue,
        discharge: LimitValue,
        stop: Option<f64>,
    },
    Flux {
        on: bool,
    },
    Site {
        on: bool,
        supply: Supply,
    },
    Link {
        on: bool,
    },
    CarArrives {
        connector: Letter,
        kw: f64,
        kwh: Option<f64>,
    },
    CarLeaves {
        connector: Letter,
    },
    Sun {
        kw: f64,
    },
    BatteryLevel {
        kwh: f64,
    },
    Fail {
        names: Vec<String>,
    },
    ClearFaults {},
    Settings {
        hardware: Option<String>,
        values: BTreeMap<String, Option<NewValue>>,
    },
}

/// No limit must be asked for in words, so that a value left out never means unlimited.
#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(untagged)]
enum LimitValue {
    Kw(f64),
    Word(Unlimited),
}

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Unlimited {
    Unlimited,
}

impl From<LimitValue> for Limit {
    fn from(v: LimitValue) -> Limit {
        match v {
            LimitValue::Kw(v) => Limit::Kw(v),
            LimitValue::Word(Unlimited::Unlimited) => Limit::Unlimited,
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Letter {
    A,
    B,
}

impl From<Letter> for Connector {
    fn from(l: Letter) -> Connector {
        match l {
            Letter::A => Connector::A,
            Letter::B => Connector::B,
        }
    }
}

fn perform(s: &Session, a: Action) -> Result<(), Said> {
    match a {
        Action::Command { mode, import, export, charge, discharge, stop } => s.command(Order {
            mode: Mode::from_name(&mode).ok_or(said("say.unknown-mode").with("name", &mode))?,
            import: import.into(),
            export: export.into(),
            charge: charge.into(),
            discharge: discharge.into(),
            stop,
        }),
        Action::Flux { on } => s.flux(on),
        Action::Site { on, supply } => s.site(on, supply),
        Action::Link { on } => s.link(on),
        Action::CarArrives { connector, kw, kwh } => s.car_arrives(connector.into(), kw, kwh),
        Action::CarLeaves { connector } => s.car_leaves(connector.into()),
        Action::Sun { kw } => s.sun(kw),
        Action::BatteryLevel { kwh } => s.battery_level(kwh),
        Action::Fail { names } => s.fail(&names),
        Action::ClearFaults {} => s.clear_faults(),
        Action::Settings { hardware, values } => s.change_settings(hardware.as_deref(), &values),
    }
}

pub fn run(mut args: Vec<String>, at: Option<String>, unit_id: u8) -> Result<(), String> {
    let file = option(&mut args, "--config")?;
    let name = option(&mut args, "--hardware")?;
    let mut vendors = Vendors::new(option(&mut args, "--vendors")?)?;
    let port = match option(&mut args, "--port")? {
        None => PORT,
        Some(p) => p.parse().map_err(|_| "--port must be from 0 to 65535")?,
    };
    let view_only = args.iter().position(|a| a == "--view-only").map(|i| args.remove(i)).is_some();
    if let Some(a) = args.first() {
        return Err(format!("ui does not take {a}. Try --help"));
    }
    let target = match (at, file) {
        (Some(_), Some(_)) => return Err("use --at or --config, not both".into()),
        (Some(_), _) if name.is_some() => {
            return Err(
                "--at joins a node that has its hardware already. Leave out --hardware".into()
            )
        }
        (Some(at), None) => Target::Join(at),
        (None, file) => {
            let text = match &file {
                Some(f) => std::fs::read_to_string(f).map_err(|e| format!("{f}: {e}"))?,
                None => SETTINGS.into(),
            };
            let from = file.as_deref().unwrap_or("the built-in settings");
            let mut settings: Table = text.parse().map_err(|e| format!("{from}: {e}"))?;
            if file.is_none() {
                // The page starts with a site that may not export, so nor may a device that is on its own.
                if let Some(site) = settings.get_mut("site").and_then(|s| s.as_table_mut()) {
                    site.insert("reduced_export_limit_a".into(), 0.into());
                }
            }
            // A settings file names its own ratings, unless other hardware is asked for.
            let name = name.or_else(|| file.is_none().then(|| hardware::DEFAULT.into()));
            if let Some(n) = &name {
                vendors.refresh(|_| Ok(()));
                hardware::fit(&mut settings, vendors.device(n)?);
                vendors.forget();
            }
            Target::Start(settings, name)
        }
    };

    // The page's port first, so that a second copy stops before it touches the node.
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, port)).map_err(|e| {
        format!("port {port}: {e}\nIs the page already open? Use --port for another port")
    })?;
    let port = listener.local_addr().map_err(|e| e.to_string())?.port();
    let session = Session::open(target, unit_id, view_only, vendors)?;
    println!("{}", session.describe());
    println!("open http://127.0.0.1:{port} in a browser on this machine. Press Ctrl-C to stop.");

    let open = Arc::new(AtomicUsize::new(0));
    for stream in listener.incoming() {
        let Ok(stream) = stream else { continue };
        if open.fetch_add(1, Ordering::SeqCst) >= MAX_CONNECTIONS {
            open.fetch_sub(1, Ordering::SeqCst);
            continue;
        }
        let (open, session) = (open.clone(), session.clone());
        std::thread::spawn(move || {
            let _ = connection(stream, port, &session);
            open.fetch_sub(1, Ordering::SeqCst);
        });
    }
    Ok(())
}

struct Request {
    method: String,
    path: String,
    headers: BTreeMap<String, String>,
    body: Vec<u8>,
}

struct Reply {
    status: &'static str,
    kind: &'static str,
    extra: &'static str,
    body: Vec<u8>,
}

fn reply(status: &'static str, kind: &'static str, body: impl Into<Vec<u8>>) -> Reply {
    Reply { status, kind, extra: "", body: body.into() }
}

fn refuse(status: &'static str, why: impl Into<Said>) -> Reply {
    reply(status, "application/json", serde_json::json!({ "error": why.into() }).to_string())
}

fn connection(mut stream: TcpStream, port: u16, session: &Session) -> io::Result<()> {
    stream.set_read_timeout(Some(Duration::from_secs(5)))?;
    stream.set_write_timeout(Some(Duration::from_secs(5)))?;
    let r = match read_request(&stream) {
        Ok(Some(r)) => answer(&r, port, session),
        Ok(None) => return Ok(()),
        Err(e) if e.kind() == io::ErrorKind::InvalidData => {
            refuse("400 Bad Request", e.to_string())
        }
        Err(e) => return Err(e),
    };
    let head = format!(
        "HTTP/1.1 {}\r\nContent-Type: {}\r\nContent-Length: {}\r\nConnection: close\r\n\
         Cache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\n\
         Content-Security-Policy: {POLICY}\r\n{}\r\n",
        r.status,
        r.kind,
        r.body.len(),
        r.extra
    );
    stream.write_all(head.as_bytes())?;
    stream.write_all(&r.body)
}

fn read_request(stream: &TcpStream) -> io::Result<Option<Request>> {
    let bad = |why: &str| io::Error::new(io::ErrorKind::InvalidData, why.to_owned());
    let mut reader = BufReader::new(stream);
    let mut head = Vec::new();
    loop {
        let start = head.len();
        let n = (&mut reader).take(MAX_HEAD - start as u64).read_until(b'\n', &mut head)?;
        if n == 0 && start == 0 {
            return Ok(None);
        }
        if n == 0 || head.last() != Some(&b'\n') {
            return Err(bad("the request is cut short or too long"));
        }
        if matches!(&head[start..], b"\r\n" | b"\n") {
            break;
        }
    }
    let head = String::from_utf8(head).map_err(|_| bad("the request is not text"))?;
    let mut lines = head.lines();
    let mut first = lines.next().unwrap_or("").split(' ');
    let (Some(method), Some(path)) = (first.next(), first.next()) else {
        return Err(bad("not a request"));
    };
    let headers: BTreeMap<String, String> = lines
        .filter_map(|l| l.split_once(':'))
        .map(|(k, v)| (k.to_ascii_lowercase(), v.trim().to_owned()))
        .collect();
    let length = match headers.get("content-length") {
        None => 0,
        Some(l) => l.parse::<usize>().map_err(|_| bad("bad length"))?,
    };
    if length > MAX_BODY || headers.contains_key("transfer-encoding") {
        return Err(bad("the request is too long"));
    }
    let mut body = vec![0; length];
    reader.read_exact(&mut body)?;
    Ok(Some(Request { method: method.into(), path: path.into(), headers, body }))
}

fn answer(r: &Request, port: u16, session: &Session) -> Reply {
    // Another website open in the same browser could try to reach this port. Its requests carry its
    // own name, so they are refused.
    let header = |n: &str| r.headers.get(n).map(String::as_str);
    let hosts = [format!("127.0.0.1:{port}"), format!("localhost:{port}")];
    let ours = header("host").is_some_and(|h| hosts.iter().any(|x| x == h));
    let origin = header("origin");
    let same = origin.is_none_or(|o| hosts.iter().any(|h| o.strip_prefix("http://") == Some(h)));
    if !ours || !same {
        return refuse("403 Forbidden", said("say.own-page-only"));
    }
    match (r.method.as_str(), r.path.as_str()) {
        ("GET", "/api/state") => reply("200 OK", "application/json", session.state().to_string()),
        ("GET", "/api/registers") => {
            reply("200 OK", "application/json", session.registers().to_string())
        }
        ("GET", "/api/fluxnode.toml") => match session.settings_file() {
            Some(text) => Reply {
                extra: "Content-Disposition: attachment; filename=\"fluxnode.toml\"\r\n",
                ..reply("200 OK", "application/toml", text)
            },
            None => refuse("404 Not Found", said("say.not-ours-file")),
        },
        ("GET", "/api/hardware.toml") => match session.hardware_file() {
            Some(text) => Reply {
                extra: "Content-Disposition: attachment; filename=\"my-device.toml\"\r\n",
                ..reply("200 OK", "application/toml", text)
            },
            None => refuse("404 Not Found", said("say.not-ours-file")),
        },
        ("POST", "/api/do") => {
            if header("content-type") != Some("application/json") {
                return refuse("415 Unsupported Media Type", "send application/json");
            }
            let done = serde_json::from_slice(&r.body)
                .map_err(|e| said("say.not-understood").with("why", e))
                .and_then(|a| perform(session, a));
            match done {
                Ok(()) => reply("200 OK", "application/json", session.state().to_string()),
                Err(e) => refuse("400 Bad Request", e),
            }
        }
        ("GET", path) => match FILES.iter().find(|f| f.0 == path) {
            Some((_, kind, body)) => reply("200 OK", kind, *body),
            None => refuse("404 Not Found", "no such page"),
        },
        _ => refuse("405 Method Not Allowed", "not allowed"),
    }
}
