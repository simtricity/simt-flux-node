# Instructions for AI agents

Flux Node is a one-second control loop for a battery device, with optional solar and vehicle chargers. **It controls equipment
that can hurt people and overload a building's supply. Read "Rules" before you change anything.**

- `fluxnode`: the node. Settings file in, Modbus TCP out, hardware behind one Rust trait.
- `vflux`: the kit. Test page, virtual devices, guides, commands, acceptance tests. Talks to a node over Modbus only.
- **Flux Edge**: the sender of commands at the site. Not in this repository; `vflux` plays its part.

If you have the two programs but no source, get the source of the same version:

```sh
fluxnode --version       # for example 0.4.0
git clone https://github.com/simtricity/simt-flux-node
```

Then check out the tag `v` plus that version, if there is one.

## Commands

```sh
cargo build --release                        # target/release/fluxnode and target/release/vflux
cargo test                                   # everything but acceptance: about a minute
./scripts/acceptance.sh                      # needs a shell. Real timers, all supplied devices: about a minute
./scripts/acceptance.sh T-05 T-09            # only these
cargo fmt --check && cargo clippy --all-targets      # both must be clean
./scripts/licences.py                        # after any change to Cargo.lock
./scripts/ui.sh                              # test page on 127.0.0.1:8150, with its own node on 1502. Runs until stopped
```

To try a change without a browser, in the background:

```sh
target/release/fluxnode --config config/test.toml &                            # short timers, port 1502
target/release/vflux site-controller --import-amps 160 --export-amps 0 &       # without this: no grid power
target/release/vflux set match-solar
target/release/vflux car a arrive --kw 60
target/release/vflux status
```

`site-controller`, `watch`, `ui` and `fluxnode` never end by themselves. Stop what you started. `config/test.toml` saves its
state in `config/fluxnode-test-state.toml`, which git ignores.

## Where things are

| To change or learn | Look in |
|---|---|
| how it must behave, with numbered requirements (`FN-nnn`) | `docs/SPEC.md`. **This decides, not the code** |
| modes, limits, timers, faults | `crates/fluxnode-core/src/controller.rs` |
| how power is shared | `crates/fluxnode-core/src/power.rs` |
| the hardware trait, `Readings`, `Setpoints` | `crates/fluxnode-core/src/hardware.rs` |
| register addresses and names | `crates/fluxnode-modbus/src/map.rs` |
| what each register holds | `crates/fluxnode/src/registers.rs` |
| settings and their checks | `crates/fluxnode/src/config.rs` |
| virtual hardware, the worked example of the trait | `crates/fluxnode/src/sim.rs` |
| acceptance tests (`T-nn`) | `crates/vflux/src/tests.rs`, listed in section 12 of `docs/SPEC.md` |
| every word on the test page, in English and Chinese | `crates/vflux/ui/lang`. The Chinese terms are in `docs/CHINESE-TERMS.md` |
| the test page and the three guides | `crates/vflux/ui`. Plain HTML, CSS and JavaScript, no build step |

## Task: connect a device's hardware

This is the usual job. Follow "Steps" in `docs/INTEGRATION.md`; they have the code. In short:

1. **Ask the person for the device's facts first**: the list under "Before you start" in `docs/INTEGRATION.md`, all its
   ratings in a `vendors/` file, and its register list or driver. For a remote device, also the list in
   `crates/vflux/ui/remote.html`. Do not guess ratings, register addresses, signs or scales.
2. Copy a file in `vendors/`, put in the device's ratings, and see it in the test page. No Rust is needed for this.
3. Write `read` and `write` in a new file beside `sim.rs`. Add the adapter to `config.rs` and `main.rs`.
4. Test the conversion between registers and `Readings`/`Setpoints` with unit tests: signs, scales, missing values.
5. Write a small program that acts as the device, and run your link against it: charge, discharge, node stopped, setpoint
   refused, late answers. **Never start it against a real device unless the person tells you to, that time.**
6. Give the person the by-hand tests in `docs/TESTING.md`. You cannot do those.

Mistakes that matter most:

- **Signs.** Grid + is import. Battery + is discharge. Many devices use the opposite.
- **Old values.** If a new reading did not arrive, raise `age_s`. Never return the last value as new.
- **Hidden errors.** If `write` did not take effect, return `HardwareError`. Do not retry inside it.
- **Polling from another thread.** Send the device nothing outside `read` and `write`, or its watchdog never runs out.
- **Own consumption.** The import limit covers it. See "If the node is to run remotely" in `docs/INTEGRATION.md`.
- **Reusing a Modbus connection after a timeout.** Drop it and connect again.
- **Invented site limits.** `vflux settings` writes 0. Leave them until the person gives you real ones.
- **Blocking.** Neither function may take more than about 200 ms.
- **Limits, not a power.** `Setpoints` holds limits. For a device that takes one power setpoint, use `share_power`.

## Task: change a register

A register is described in four places, and `cargo test` fails until they agree: `map.rs`, section 7 of `docs/SPEC.md`,
`ui/build.html`, and `registers.rs`, which fills it. `ui/run.html` shows the main ones too. Changing the meaning of an
address breaks every client: raise `MAP_VERSION`.

## Rules

- **Never weaken a limit, timer or fallback to make a test pass.** If a test and `docs/SPEC.md` disagree, say so and ask.
- **When unsure, less power.** Missing, old or invalid data must never lead to more grid power. "No limit" is only ever
  something a client sent.
- Trading limits express a wish; site limits protect the connection. The lowest always wins, and nothing trading sends may
  raise a site limit.
- `fluxnode-core` does no input or output, and is given the time. Keep it so: that is how hours are tested in milliseconds.
- Do not add dependencies to `fluxnode`, `fluxnode-core` or `fluxnode-modbus` without asking. They have only `serde` and
  `toml`.
- In `fluxnode` and `fluxnode-modbus`, log with `log!`, never `eprintln!`, which stops the node if its log goes away.
- `vflux` must work offline and answer only on 127.0.0.1.
- Keep the virtual registers, 900 to 915, out of any real device.
- Do not say that this software, or a site using it, is certified or complies with G100 or any other rule. A pass on virtual
  hardware says nothing about a real device.
- If you change behaviour, change `docs/SPEC.md` and a test in the same commit.
- Put no words in `index.html`, `app.js` or the errors of `vflux`: name them, and add them to **both** files in `ui/lang`. If you
  change what a `fluxnode` setting error or a supplied hardware file says, change its `other.` entry too. Tests check all
  of this. `fluxnode`, the commands, the log and the documents are in English only.
- `ui/third-party` is other people's work: do not edit it, or remove its notices.

## Words

- **device**: the maker's cabinet, with its battery and grid converter. The word is G100's. **unit**: only a unit of
  measurement, or a Modbus unit id. **node**: this program. **site**: everything behind one grid connection.
- **trading**: the slow message, with a mode and four limits. **site limits**: the every-second message, in amps per phase.
- **reduced limit**: used when site limits stop arriving. **fallback**: used when trading stops.
- Write plainly, in British English. Say "the node" for the control loop, and `vflux` only for the kit.

## GitHub

`.github/workflows/build.yml` tests pull requests and `main`, and builds and tries the programs for Windows and Linux. A tag
such as `v0.4.1` also makes a **draft** release. The Mac downloads are made on a Mac and added to it, and `SHA256SUMS` made
again: build with `--target aarch64-apple-darwin`, run `scripts/acceptance.sh` with `FLUXNODE_BIN`, then
`scripts/package.sh aarch64-apple-darwin mac-apple`; the same for `x86_64-apple-darwin` and `mac-intel`. A person publishes it. Do not push, tag or publish unless you are told to.
