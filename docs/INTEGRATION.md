# Connecting your hardware

For a device whose link to the node you write yourself. The node can run on the device's own controller, or on another
controller at the site. **The work is the same two functions either way.** The Modbus side, towards Flux Edge, is already
done.

- What the node is told and what can be read from it: the **On the device** page of `vflux`.
- What a device must accept and measure to be driven from outside: the **Remote** page.

## Before you start

Check these about your device:

1. Does its controller run Linux, and is there room for a program of about 1 MB? If not, run the node
   [remotely](#if-the-node-is-to-run-remotely).
2. Can grid import be reduced to a new limit within 3 seconds?
3. Can total vehicle power be changed during a session? How quickly, and what is the lowest power that keeps a session
   alive?
4. Is solar fitted? Does it count towards the battery charge limit?
5. Can the device export? If so, how much, and can that be cut to a new limit within 3 seconds?
6. Can the hardware reduce battery charging at once when vehicle demand rises?
7. Is there, or could there be, an input that stops only the grid converter?
8. How is usable stored energy measured, and how accurate is it?
9. After how long without a message does the device stop by itself? Is a read enough to keep it running, and can the time
   be set?
10. Can vehicles go on charging from the battery when the grid has failed?

Some answers are settings, in the hardware file. A "no" to 2, 6 or 9 has to be solved before the device goes on a real site.

The node meets the device in one place: the `Hardware` interface in
[`crates/fluxnode-core/src/hardware.rs`](../crates/fluxnode-core/src/hardware.rs).

```rust
pub trait Hardware: Send {
    fn read(&mut self) -> Result<Readings, HardwareError>;
    fn write(&mut self, setpoints: &Setpoints) -> Result<(), HardwareError>;
}
```

Once a second the node calls `read`, decides, and calls `write`. The virtual hardware in
[`crates/fluxnode/src/sim.rs`](../crates/fluxnode/src/sim.rs) is a complete example.

## Steps

1. Add a file beside `sim.rs`, such as `my_device.rs`:

   ```rust
   use fluxnode_core::{Hardware, HardwareError, Readings, Setpoints};

   pub struct MyDevice;

   impl Hardware for MyDevice {
       fn read(&mut self) -> Result<Readings, HardwareError> {
           todo!("ask the device, and fill in every reading")
       }
       fn write(&mut self, setpoints: &Setpoints) -> Result<(), HardwareError> {
           todo!("send them, and return an error if the device refused")
       }
   }
   ```

2. Add `MyDevice` to `Adapter` in `config.rs`. In a settings file its name is then `my-device`.
   If your link needs settings of its own, such as the device's address, add them to `Hardware`, just below, and pass
   them in at step 3.
3. In `main.rs`, add `mod my_device;` at the top, and a line beside `Adapter::Simulator`:

   ```rust
   Adapter::MyDevice => (Box::new(my_device::MyDevice), None),
   ```

   `None` means there is no simulator, so the simulator registers disappear.
4. Describe your device in a hardware file, `vendors/my-device.toml`. Copy one of those supplied. Then make its
   settings file:

   ```sh
   target/release/vflux settings --hardware my-device > fluxnode.toml
   ```

   In it:

   - Set `adapter = "my-device"` under `[hardware]`. **If you forget, the node runs virtual hardware and looks healthy.**
     It says `VIRTUAL` when it starts, and so does `vflux status`.
   - Set `[site]` for the place the device is installed. The three limits in it start at 0, so the node takes nothing from
     the grid. The site's designer must give you the real ones.
   - Check `[control]`. Its values are only examples.
5. Work through [TESTING.md](TESTING.md).

If your firmware is not in Rust, the file in step 1 can pass the same readings and setpoints to it over
whatever link you prefer.

## Using your own firmware instead

You can also leave `fluxnode` out and build the same behaviour into your own firmware. Flux Edge
cannot tell the difference if it serves the same registers and follows sections 3 to 8 of the
[specification](SPEC.md). That includes the modes, both lost-contact timers and the fallback, not only the
registers. Start with the **Build your own** page, `/build.html` on the test page. It says which registers are required,
and gives a build order. `vflux --at <address:port> test` then tests your device over Modbus.

## What to give the node: `Readings`

| Reading | Notes |
|---|---|
| Grid power, current and voltage | for the whole device, measured at its supply. Power is + import, - export |
| Battery power | + discharge, - charge |
| Stored energy | usable kWh, to 0.5 % of capacity or better |
| Charge and discharge allowed now | from the battery management. Zero charge when full |
| Solar used, and solar available | both zero if none is fitted |
| Vehicle power, and vehicle demand | demand is what they would take if nothing limited them |
| Own consumption | cooling, controls and so on |
| `available` | false if the battery **cannot** run. Do not set it false only because the device is stopped, or the node will never start it |
| `hardware_fault` | reported to Flux Edge, and nothing more. If the battery cannot run, set `available` to false as well |
| `grid_trip_active` | true while a separate trip input holds the grid converter off |
| Highest cell temperature, number of vehicles | only reported |
| `age_s` | how old the grid and battery readings are |

`age_s` matters. If your code hands over the last known value because a new one has not arrived, it must
say how old it is. At 3 seconds the node stops relying on that part of the device. Return `HardwareError` if
nothing can be read at all.

## What the node asks for: `Setpoints`

Limits are absolute. **Your hardware keeps within them between messages**, because vehicles and sunshine
change faster than once a second.

| Setpoint | What the hardware does |
|---|---|
| `grid_enabled` | false: stop the grid converter |
| `import_limit_kw`, `import_limit_a` | keep total import within both. The current limit is for the most loaded phase |
| `export_limit_kw`, `export_limit_a` | the same for export. Both are zero if the device cannot export, or must not now |
| `battery_to_grid` | true: supply the grid from the battery, up to the limits. False: only export solar that is neither used nor stored |
| `battery_enabled` | false: no charge, no discharge, no solar |
| `discharge_limit_kw` | limit on net discharge: battery converter output less solar |
| `charge_limit_kw` | limit on everything that enters the battery: solar and grid power together |
| `first` | the source that supplies vehicles first; the others fill any shortfall |
| `grid_to_battery_kw` | after vehicles are supplied, put up to this much grid power into the battery, within the charge limit |
| `store_solar` | false: do not store solar. Export what vehicles do not use, or switch it off |
| `vehicle_available_kw` | the charger keeps total vehicle power within this |

`share_power` in [`power.rs`](../crates/fluxnode-core/src/power.rs) turns these into power flows. The
virtual hardware calls it 20 times a second. You can use it too, or follow the same rules in your own
control loop.

## What your hardware must do by itself

- **Stop the grid converter if neither `read` nor `write` has been called for 5 seconds.** Either one counts, so a
  read alone keeps it running. Set another time with `device.watchdog_s`. It may go on supplying
  vehicles from the battery. This is what stops grid power if the node stops.
- **Return an error from `write` if the device did not accept the setpoints.** A Modbus acknowledgement is enough to call
  them accepted: the node checks the grid power itself. After three in a row the node stops calling
  both, so that your hardware stops by itself. It then tries one `write` a minute.
- **Reduce grid import, and export, to a new lower limit within 3 seconds.** If yours needs a different time, set
  `device.grid_response_s`. The node refuses to start if the total no longer meets `site.response_target_s`.
- **Reduce battery charging at once when a vehicle draws more**, so that import stays within its limit.
- **Protect the battery, vehicles and people** whatever the node asks for.

## If the node is to run remotely

The normal choice is the device's own controller, `control_loop = "device"`: the device then looks after itself when contact
with the site is lost. `control_loop = "remote"` is for a device whose controller cannot run the node. The node then runs on
another controller at the site, and your `read` and `write` drive the device over its own registers.

Most such devices take one power setpoint, but `write` is given limits. `share_power` in
[`power.rs`](../crates/fluxnode-core/src/power.rs) turns limits into power flows, and `battery()` on its result is the
battery's part: + discharge, - charge. `sim.rs` shows how to fill in its inputs from `Setpoints`.

**Allow for the device's own consumption**, such as cooling. The import limit covers it too, so take it off
`import_limit` first. When there is no room to import it, the battery must supply it: add it to the discharge setpoint, as
`battery_kw` in `sim.rs` does. Otherwise the device goes on importing when it may not, and the node reports
`grid_not_following`. If the device does not measure it, and has no solar or chargers, it is grid import plus battery
discharge.

`crates/fluxnode-modbus` has a small Modbus TCP client, with functions 03 and 16. Use
`Client::connect_within` with a timeout of about 100 ms, because neither `read` nor `write` may take more than about 200 ms.
**After a timeout, drop the client and connect again.** Otherwise a late answer is taken for the answer to the next
request.

What a remote link must get right:

- **The device must stop altogether when it hears nothing**, by a watchdog, a separate trip device or both. Give their
  times in the hardware file: `device.watchdog_s` is 5 unless you say otherwise. The node refuses to start if the sooner of them is slower than the site allows.
- **If the watchdog resets only on a change**, `write` must also send a heartbeat value that is different every time.
- **Send nothing outside `read` and `write`.** If the node's cycle stops, they are no longer called, and the watchdog can
  do its work. A separate thread that kept polling the device would hide the fault.

`vendors/ac-215-100.toml` is an example. The virtual hardware acts out all of it.

## Running it on the device

- `cargo build --release` gives one program, `target/release/fluxnode`, and it needs one settings file.
- Start it with the device and restart it if it stops. It ends with an error if its settings are wrong or
  its port is taken, and says why on standard error.
- It writes one small state file about once a minute, however often commands come.
- `fluxnode --config <file> --check` checks a settings file and stops.
- By default only programs on the same machine can reach it. `modbus.listen_address` changes that. Whoever
  can reach the port can control the device.
