# Using vflux

`vflux` is the kit for trying out and testing the node. It has a page for your browser, commands for a terminal, and the
acceptance tests, which are in [TESTING.md](TESTING.md).

## From a download

Downloads are on the [Releases page](https://github.com/simtricity/simt-flux-node/releases), for Mac, Windows and Linux.
Unpack one, open a terminal in its folder, and start the test page:

```sh
./vflux ui                      # Mac and Linux
.\vflux ui                      # Windows
```

Then open <http://127.0.0.1:8150>. Where this guide says `target/release/vflux`, use `./vflux`.

**The programs are not signed**, so your computer may refuse to run them the first time:

- Mac: run `xattr -dr com.apple.quarantine .` in the folder.
- Windows: choose *More info*, then *Run anyway*.

Do this only if the download came from the page above. `SHA256SUMS` there lists what each file should be.

## The test page

```sh
./scripts/ui.sh                 # Mac and Linux. Builds what it needs, then runs `vflux ui`
```

Then open <http://127.0.0.1:8150>. On Windows, run `cargo build --release` and then `target\release\vflux ui`.

The page has four levels: the **hardware**, decided when the device is ordered; the **site**, with its supply and
Flux Edge; the **AC side** of the device; and its **DC side**. Each part has its own settings, and buttons to break it.
**Cut the link** and **hang the loop** show what the device does when contact is lost, step by step.

- It starts its own `fluxnode` with virtual hardware and short timers. For other settings, use
  `./scripts/ui.sh --config <file>`.
- It uses port 8150 for the page and 1502 for the node. `--port` moves the page. To move the node, copy
  `config/test.toml`, change its `port`, and pass that with `--config`.
- **Device**, at the top of the page, chooses the kind of device: see below.
- Under **Grid connection**, set the site's import and export limits. Under **Uncontrolled flows**, set the
  other load and solar on the site. The page works out what this device may use from them, as Flux Edge would, and shows what
  crosses the boundary. These take effect at once. **Max load** and **max solar** put them at their worst.
- Settings with a coloured edge are ratings from the hardware file; the others are set for the place. The node reads its settings only when it starts,
  so the page restarts it, then puts the cars, sun and battery level back. Your file is not changed.
- If a node is already running at the same address, the page joins it. It then sends nothing until you
  ask it to, cannot change its settings, and never stops it. On real hardware it only shows.
- The page is in English or Simplified Chinese. It follows your browser's language, and the button at the top right changes
  it. The guides, the node's log and the commands are in English. The Chinese [terms](CHINESE-TERMS.md) have not yet
  been checked by an engineer.
- The page needs no internet. All of it is built into `vflux`, which answers only on this
  machine. Trading and site limits come from `vflux`, so they carry on if you close
  the page. Press Ctrl-C to stop everything.
- The commands below work at the same time. After a `set`, the page stops sending its own command.

## The modes

| Mode | What the battery does | Cars are supplied by |
|---|---|---|
| `full-charge` | fills, from solar and spare grid power | the grid first, then the battery |
| `full-discharge` | empties: to the cars, then to the grid if the device can export | the battery first, then the grid |
| `match-load` | follows the cars | the battery first, then the grid |
| `match-solar` | fills from solar only | the grid first, then the battery |
| `hold` | keeps its level | solar, then the grid, then the battery |

Any limit left out is unlimited, up to the device's rating and the site limits.

## Choose the hardware

Each kind of device is described by one small file in [`vendors`](../vendors):

| File | Device |
|---|---|
| `dc-188-280.toml` | 188 kWh, 280 kW of vehicle charging, solar, cannot export. The node runs on the device. **The page starts with this one** |
| `ac-215-100.toml` | 215 kWh, 100 kW each way, DC-coupled solar, no chargers, can export. The node runs remotely |
| `example.toml` | an invented device, used by the examples in the specification |

**To add yours, copy one, change the ratings and save it in the same folder.** It appears in the page's list
within a second. If it has a mistake, the page says what it is. `grid_export_kw = 0` means the device cannot
export, and `vehicle_output_kw = 0` that it has no chargers. `control_loop` says whether the node runs on the device or
remotely: leave it out, or use `"device"`, if your controller will run it.

```sh
./scripts/ui.sh --hardware ac-215-100                       # start the page with another device
vflux settings --hardware my-device > fluxnode.toml           # a complete settings file for fluxnode
```

`vflux` looks for `vendors` where you run it, then beside the program. `--vendors <folder>` names
another place. The three files above are also built in, so it works without the folder; a file in the folder
is used in place of a built-in one of the same name. Only `vflux` reads these files. `fluxnode` reads one
complete settings file and nothing else.

## Drive it from the command line

**If the test page is open, skip to step 3**, and use `target/release/vflux`: the page has started a node, and is already
acting as Flux Edge.

**1. Start a node** with virtual hardware, and leave it running:

```sh
cargo build --release
target/release/fluxnode --config config/test.toml
```

It has short timers, so that nothing takes long. `config/example.toml` has the timers a real site would use. Below,
`vflux` means `target/release/vflux`.

**2. Act as Flux Edge.** Site limits come first. Leave this running in another terminal, because without it the node takes
nothing from the grid:

```sh
vflux site-controller --import-amps 160 --export-amps 160
```

Then trading, in a third terminal:

```sh
vflux set match-solar
```

With `config/test.toml`, the node changes to its fallback after 20 seconds without a new command. With
`config/example.toml` it waits 15 minutes.

**3. Make a car arrive and draw power:**

```sh
vflux car a arrive --kw 150              # draws until it leaves
vflux car b arrive --kw 60 --kwh 5       # fills up after 5 kWh
vflux watch                              # one line a second; Ctrl-C to stop
vflux car a leave
```

**4. Change something and watch what happens:**

```sh
vflux set hold --discharge 0             # no help from the battery
vflux set full-charge --charge 20        # fill the battery slowly
vflux set match-load --import 0          # battery only
vflux set full-charge --import 50 --stop 150
vflux set full-discharge --export 30      # only on a device that can export
vflux sun 25
vflux battery-level 41
vflux fail grid-down
vflux fail none
```

`vflux --help` lists everything.

`vflux demo` is a two-minute tour. It needs the node from step 1, and nothing else running.
