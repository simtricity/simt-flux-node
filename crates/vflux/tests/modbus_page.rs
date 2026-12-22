//! The pages that explain the registers must agree with the registers.

use fluxnode_modbus::client::Client;
use fluxnode_modbus::map::*;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::Duration;

/// For those who build their own: every register of a real device.
const PAGE: &str = include_str!("../ui/build.html");
/// For those who run the node: only what the node is told, and what it says.
const RUN: &str = include_str!("../ui/run.html");
/// For those whose device the node drives from outside. It lists no registers.
const REMOTE: &str = include_str!("../ui/remote.html");
const SPEC: &str = include_str!("../../../docs/SPEC.md");

/// The text between `from` and the next `to`.
fn between<'a>(text: &'a str, from: &str, to: &str) -> &'a str {
    let rest = text.split_once(from).unwrap_or_else(|| panic!("the page has no {from}")).1;
    rest.split_once(to).unwrap().0
}

fn plain(html: &str) -> String {
    let mut inside = false;
    html.chars()
        .filter(|c| {
            let keep = !inside && *c != '<';
            inside = if *c == '<' { true } else { inside && *c != '>' };
            keep
        })
        .collect()
}

#[test]
fn explains_every_register_and_no_others() {
    let real = || REGISTERS.iter().filter(|r| r.1 < SIMULATOR.0);
    for (name, address, _) in real() {
        let name = name.trim_end_matches("_REG").to_lowercase();
        let row = between(PAGE, &format!("<tr id=\"{name}\""), "</tr>");
        let optional = row.starts_with(" data-optional");
        assert_eq!(optional, OPTIONAL.contains(address), "{name}: optional or not?");
        assert!(row.contains(&format!("<td>{address}</td>")), "{name} is not at {address}");
        let kind = between(row, "<td class=\"type\">", "</td>");
        let start = format!("| {address} | `{name}` | ");
        let line = SPEC.lines().find_map(|l| l.strip_prefix(start.as_str())).unwrap();
        assert_eq!(&kind[..3], &line[..3], "{name} has another type in docs/SPEC.md");
        // Units are written the same way in both, where the specification gives one.
        for unit in ["0.1 kWh", "0.1 kW", "0.1 A per phase", "0.1 A", "0.1 V", "0.1 s", "0.01 kWh"]
        {
            if line[3..].trim_start_matches(" | ").starts_with(unit) {
                assert!(kind.ends_with(unit), "{name} is in {unit}, not {kind}");
                break;
            }
        }
        let text = plain(between(row, "<p>", "</p>"));
        assert!(text.len() > 12, "{name} is not explained: {text}");
    }
    let rows = PAGE.matches("<td class=\"type\">").count();
    assert_eq!(rows, real().count(), "the page explains a register that does not exist");
    let optional = between(PAGE, "<h3 id=\"optional\">", "</section>");
    assert_eq!(optional.matches(" data-optional").count(), OPTIONAL.len());
    assert_eq!(PAGE.matches(" data-optional").count(), OPTIONAL.len(), "one is out of its place");
    let count = format!("{} of the {} registers", rows - OPTIONAL.len(), rows);
    assert!(PAGE.contains(&count) && PAGE.contains(&format!("other {} are", OPTIONAL.len())));
}

#[test]
fn every_link_leads_somewhere() {
    for (from, start, to) in [
        (PAGE, "href=\"#", PAGE),
        (RUN, "href=\"#", RUN),
        (REMOTE, "href=\"#", REMOTE),
        (RUN, "href=\"build.html#", PAGE),
    ] {
        for link in from.split(start).skip(1) {
            let id = link.split('"').next().unwrap();
            assert_eq!(to.matches(&format!(" id=\"{id}\"")).count(), 1, "#{id}");
        }
    }
}

/// The page for those who run the node shows a few registers, the same as the full page does.
#[test]
fn the_short_page_agrees_with_the_long_one() {
    let mut shown = 0;
    for (name, address, _) in REGISTERS {
        let name = name.trim_end_matches("_REG").to_lowercase();
        let start = format!("<tr id=\"{name}\"");
        if !RUN.contains(&start) {
            let sent = (COMMAND.0..COMMAND.0 + COMMAND.1).contains(address)
                || (SITE.0..SITE.0 + SITE.1).contains(address);
            assert!(!sent, "{name} is sent to the node, and is not on the page");
            continue;
        }
        shown += 1;
        assert!(!OPTIONAL.contains(address), "{name} is optional");
        let (short, long) = (between(RUN, &start, "</tr>"), between(PAGE, &start, "</tr>"));
        for part in ["<td>", "<td class=\"type\">"] {
            assert_eq!(between(short, part, "</td>"), between(long, part, "</td>"), "{name}");
        }
        let numbers = |row: &str, kind: &str| -> Vec<String> {
            row.split(kind).skip(1).map(|r| r.split('"').next().unwrap().to_owned()).collect()
        };
        for kind in ["data-v=\"", "data-special=\""] {
            assert_eq!(numbers(short, kind), numbers(long, kind), "{name}");
        }
    }
    assert_eq!(RUN.matches("<td class=\"type\">").count(), shown);
}

/// Both pages share one stylesheet, and a register can have any name.
#[test]
fn no_style_for_the_test_page_reaches_a_register() {
    let css = include_str!("../ui/style.css");
    for (name, ..) in REGISTERS {
        let name = name.trim_end_matches("_REG").to_lowercase();
        for rest in css.split(&format!("#{name}")).skip(1) {
            let next = rest.chars().next().unwrap();
            assert!(next.is_alphanumeric() || "-_".contains(next), "style.css has #{name}");
        }
    }
}

#[test]
fn versions_and_fault_names_are_right() {
    for page in [PAGE, RUN] {
        let version = format!("Register list version {}.{}", MAP_VERSION.0, MAP_VERSION.1);
        assert!(page.contains(&version));
    }
    assert!(PAGE.contains(&format!("Always {MAP_ID} (0x{MAP_ID:X})")));
    for (bit, row) in PAGE.split("<tr data-fault=\"").skip(1).enumerate() {
        let name = between(row, "<code>", "</code>");
        assert!(SPEC.contains(&format!("| {bit} | `{name}` |")), "{name}");
        assert!(RUN.contains(&format!("<li data-b=\"{bit}\"><b>{bit}</b> {name}</li>")), "{name}");
    }
}

/// The bytes shown in an example.
fn bytes(id: &str) -> Vec<u8> {
    let table = between(PAGE, &format!("id=\"{id}\""), "</table>");
    let hex: Vec<&str> =
        table.split("<tr><td><code>").skip(1).map(|r| r.split('<').next().unwrap()).collect();
    hex.join(" ").split(' ').map(|b| u8::from_str_radix(b, 16).unwrap()).collect()
}

/// Sends the bytes on the page to a real fluxnode, which must answer with the bytes on the page.
#[test]
fn the_examples_are_what_the_node_says() {
    let port = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("modbus-page");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let text = include_str!("../../../config/test.toml");
    let file = dir.join("fluxnode.toml");
    std::fs::write(&file, text.replace("port = 1502", &format!("port = {port}"))).unwrap();
    let fluxnode = Path::new(env!("CARGO_BIN_EXE_vflux"))
        .with_file_name(format!("fluxnode{}", std::env::consts::EXE_SUFFIX));
    let mut d =
        Command::new(fluxnode).arg("--config").arg(&file).stderr(Stdio::null()).spawn().unwrap();

    let outcome = std::panic::catch_unwind(|| {
        let mut s = (0..100)
            .find_map(|_| {
                std::thread::sleep(Duration::from_millis(50));
                TcpStream::connect(("127.0.0.1", port)).ok()
            })
            .expect("fluxnode to start");
        s.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
        let mut exchange = |ask: &[u8], want: &[u8], what: &str| {
            s.write_all(ask).unwrap();
            let mut got = vec![0; want.len()];
            s.read_exact(&mut got).unwrap();
            assert_eq!(got, want, "{what}");
        };
        for name in ["command", "result", "site"] {
            let id = format!("example-{name}");
            exchange(&bytes(&id), &bytes(&format!("{id}-reply")), name);
        }
        // The same sequence number with another mode is refused.
        let mut changed = bytes("example-command");
        changed[14] = 5;
        exchange(&changed, &bytes("example-refused-reply"), "a refusal");

        let mut c = Client::connect(&format!("127.0.0.1:{port}"), 1).unwrap();
        assert_eq!(c.read(COMMAND.0, COMMAND.1).unwrap(), [4, 800, 0, NONE, NONE, NONE, 8]);
        assert_eq!(c.read(SITE.0, SITE.1).unwrap(), [1600, 0, 42]);
        assert_eq!(c.read(REJECT_REASON, 1).unwrap(), [4]);
    });
    d.kill().unwrap();
    d.wait().unwrap();
    outcome.unwrap();
}
