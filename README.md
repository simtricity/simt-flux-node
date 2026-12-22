# Flux Node

**Flux Node is an open-source control loop for batteries, solar and vehicle chargers.** It lets
[Simtricity](https://simtricity.com) Flux control a device: a cabinet with a battery and a grid converter, with or without
solar and chargers.

If you make such devices, this repository is for you. Try the node on virtual hardware on your own computer, then connect it
to your device. It is MIT licensed: what you build with it is yours.

![The test page: the node sharing power between the grid, a battery, two charging cars and solar](docs/test-page.png)

## What it does

| Part | How often | What it decides |
|---|---|---|
| **Flux Edge**, at the site | every few seconds to 10 minutes | what to use the battery for: *fill it, empty it, run the cars from it…* |
| | every second | how much grid power the device may use, so that the site stays within its connection |
| **Flux Node**, this repository | every second | how to share power between grid, battery, solar and cars |
| **Your hardware** | milliseconds | balancing, talking to the cars, protecting the battery |

Flux Edge is a separate product, and is not in this repository. You don't need it to build or test: `vflux` plays its part.

There are two programs:

- **`fluxnode`** is the node. It is one small program with one settings file, and serves Modbus TCP.
- **`vflux`** is the kit for trying it out: a test page, virtual devices, guides, commands and tests. It stays on your
  computer.

## Try it

**Without building anything:** when the [Releases page](https://github.com/simtricity/simt-flux-node/releases) has a download
for your computer, unpack it and follow [these steps](docs/USING.md#from-a-download).

**From source**, you need [Rust](https://rustup.rs) 1.85 or later, and git.

```sh
git clone https://github.com/simtricity/simt-flux-node
cd simt-flux-node
./scripts/ui.sh
```

Open <http://127.0.0.1:8150>. On Windows, replace the last line with `cargo build --release` and then
`target\release\vflux ui`. The page works offline, and only your own computer can reach it.

Then:

1. **Make a car arrive**, and watch where its power comes from.
2. **Change the mode** under *Flux Edge: trading*, such as `match-solar` to `full-charge`.
3. **Break something.** *Cut the link* shows how the device stays within safe limits when it loses contact with the site.

[docs/USING.md](docs/USING.md) has the rest, including the same things from a terminal.

## Connect your device

There are three ways. Each has a guide in the menu at the top of the test page.

| | Choose it if | You write |
|---|---|---|
| **On the device** | the device's controller can run a Linux program | two functions, `read` and `write`, for your hardware, and a small settings file |
| **Remote** | it cannot, but the device takes commands over Modbus or similar | the same two functions, talking to the device from another controller at the site |
| **Build your own** | you want the behaviour in your own firmware | the registers and the whole control loop |

**On the device is best if you can.** The control loop is already written, and the device carries on when contact with the site
is lost. Start with [docs/INTEGRATION.md](docs/INTEGRATION.md).

## Before you use it on a real site

- **It has been tested on virtual hardware only.** [docs/TESTING.md](docs/TESTING.md) says what to test on your device, and
  which three tests to do first.
- **It is control software, not a safety device.** Battery management, electrical protection and emergency stop must all work
  without it.
- **It is not certified, and does not make a site comply with any rule by itself.** That includes G100 in the UK. The whole
  scheme needs a competent designer, and the network operator's agreement.
- **Modbus has no login.** Whoever can reach the port can control the device. It answers only its own machine until you change
  that; then let only Flux Edge through.
- **It is version 0.4.** Register addresses may change until 1.0.

## Where things are

| | |
|---|---|
| [docs/USING.md](docs/USING.md) | the test page, hardware files and commands |
| [docs/INTEGRATION.md](docs/INTEGRATION.md) | connecting your hardware |
| [docs/TESTING.md](docs/TESTING.md) | testing the programs, and a real device |
| [docs/SPEC.md](docs/SPEC.md) | the full specification: modes, limits, lost contact, registers, settings |
| [AGENTS.md](AGENTS.md) | the same ground for AI coding agents |
| [`vendors`](vendors) | one small file for each kind of device |

It builds on Mac, Linux and Windows. Every change is tested on all three, with virtual hardware.

## Questions and problems

Open an issue. If it is about security, use **Report a vulnerability** on the repository's **Security** tab, so that it stays
private until it is fixed.

## Licence

[MIT](LICENSE). Copyright (c) 2026 Simtricity Limited.

The test page also contains GSAP and two fonts, which have licences of their own. GSAP is free to use, including in
commercial work, but it is not open source: its terms are at <https://gsap.com/standard-license>. `fluxnode` contains none of
these. See [THIRD-PARTY.md](THIRD-PARTY.md).
