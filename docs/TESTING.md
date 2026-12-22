# Testing

## The program

```sh
cargo test                  # control logic, settings, restarts, the browser page: about a minute
./scripts/acceptance.sh     # every client test, on each supplied device: about a minute
```

The script gives each test its own `fluxnode`, on ports from 15020, and runs them side by side. Set
`FLUXNODE_TEST_PORT` to start from another port. Reports and logs are kept in `target/acceptance`.
Tests that do not apply to a device, such as those with cars on a device with no chargers, are skipped and say
why. For your own device, in `vendors/my-device.toml`:

```sh
FLUXNODE_HARDWARE=my-device ./scripts/acceptance.sh
```

This tests the node with virtual hardware of your ratings, not your link. The tests with cars were written for a battery
that can give 60 kW or more, and can fail on a smaller one.

`cargo test` runs the long timers, such as 60 minutes, on a pretend clock. It also checks that
`docs/SPEC.md` and the code give the same address for every register.

## A running node

```sh
vflux test --report report.txt
vflux test --only T-09,T-12
```

Section 12 of the [specification](SPEC.md) says what each test checks. **The tests take control of the
device:** they send commands, act as the site controller and clear faults. Stop any other client first.

| Result | Meaning |
|---|---|
| PASS | every check held |
| FAIL | the line says what was expected, and shows the device at that moment |
| SKIP | not tested, with the reason. This is not a pass |

A test that needs a wait of more than 60 seconds is skipped unless `--max-wait` allows it. With real
timers, `--max-wait 3700` runs them all, and takes several hours.

## A real device

First run your link against a small program that acts as your device: it answers the same registers, follows the setpoint,
and stops if it hears nothing. `vflux test` then runs the few tests that need no virtual hardware, and skips the rest.

Most tests need cars to arrive or parts to fail, which the client can only do with virtual hardware. On a
real device they are skipped. **Do each of them by hand**, using section 12 as the list, while
`vflux watch` shows what the device reports.

Do these three first, because the device's safety rests on them:

1. **Stop fluxnode while a vehicle is charging from the grid** (T-17). The grid converter must stop by itself
   within `device.watchdog_s`, normally 5 seconds, plus the time it takes to respond. **If the node runs remotely, the
   whole device must stop**, or the trip device must stop it. Test that while it is charging, and again while it is
   exporting if it can.
2. **Stop the site controller's signal at full import** (T-09). Measure the current with a separate meter.
   It must be at the reduced limit within 9.1 seconds of the last signal.
3. **Operate the grid trip input**, if fitted (T-18). The grid converter must stop without the node's help.

For the third, stop fluxnode as well and try it again.

## A simulator of your own device

If your own firmware takes the place of the node and you have a simulator for it, the client can run nearly every test
against that. Add the registers for virtual hardware, 900 to 915 in section 7.8 of the [specification](SPEC.md), and
turn on bit 3 of `features`. They let the client make vehicles arrive and parts fail. These tests also check the
[optional registers](SPEC.md#7-modbus-tcp-interface), so the simulator must report those.

**Never put these registers in a real device.** It answers error 02 there, and leaves bit 3 off.
