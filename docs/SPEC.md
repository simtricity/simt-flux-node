# Flux Node specification

**Draft 0.4, 22 December 2026.** Built in this repository. Register addresses may change until
version 1.0.

"Shall" marks a requirement. Each has a number (FN-001 and so on) that the tests in section 12
refer to.

## 1. Purpose

A **device** is one piece of equipment that Flux controls. Here it is a cabinet containing a battery and a grid converter, with optional solar input and
optional vehicle chargers, joined by a DC bus. **Flux** is Simtricity's system for deciding how energy is used at a
site. **Flux Node**, called **the node** below, is the control loop in this repository, which runs every second. It connects
the two. It normally runs on the device's controller; section 9 covers devices that it runs remotely instead.

**vflux** is the kit for trying out and testing the node: a test page, guides, commands and the tests in section 12.

The node is both sample code and a program that can be deployed. It reads a settings file, serves Modbus
TCP to clients, and controls hardware through one interface. The hardware supplied is virtual, and a
device's maker replaces it with their own. A maker may instead build the same behaviour into their own firmware;
sections 2 to 8 and FN-091 to 094 then apply to that firmware. **The Modbus port is the edge of the node.** How a client
reaches it is not part of this specification.

**One node controls one device.** It knows nothing of other devices or of the rest of the site, and expects
nothing above it to share power between devices. Two devices need two nodes, each with its own commands and
limits.

| Layer | How often | Decides |
|---|---|---|
| Flux Edge, trading | every few seconds to 10 minutes | which mode to use, and how much grid and battery power is allowed |
| Flux Edge, site limits | every second | how much grid power this device may use, given the rest of the site |
| The node | every second | how to share power between grid, battery, solar and vehicles |
| Device hardware | milliseconds | DC bus balance, vehicle communication, cell protection |

**Flux Edge** is the part of Flux at the site. It does two jobs, and sends the node a separate message for each:

- **Trading** chooses the mode and Flux's own limits. In this document "Flux" means this message.
- **Site limits** hold the whole site within the import and export agreed with its network operator. In the UK this can be
  a limitation scheme under Engineering Recommendation G100; other countries have their own rules. In this document whatever sends this message is the **site
  controller**.

They may share one Modbus connection, but the node treats them as two separate signals. Each can fail alone,
and a site may use other equipment for the second job.

## 2. The device

```
                 +--> vehicles (DC bus)
 grid <-> grid converter             ^
                 +--> battery --> battery converter
                         ^
            solar -------+
```

- Grid power can go to the vehicles, to the battery, or to both. One converter rating covers both.
- Solar can only enter at the battery. It reaches vehicles through the battery converter.
- A device **can export** only if its export rating is above zero. Exported power comes from the battery side,
  through the battery converter and then the grid converter, so it shares the battery converter with
  vehicles.
- One converter joins the device to the grid, so power goes one way at a time: a device never exports while it
  is taking grid power for vehicles or the battery.
- A device may have no chargers. Its vehicle output rating is then zero.
- If the battery is out of service, solar is too.

The examples use an invented **example device**: battery 200 kWh, reserve 40 kWh, grid converter
100 kW, battery converter 150 kW, battery charge 100 kW, battery discharge 150 kW, solar 30 kW,
vehicles 250 kW in total, no export. Examples ignore losses.

## 3. What Flux sends

- **FN-001** Each command shall carry a mode, an import limit, an export limit, a battery charge limit, a
  battery discharge limit, a stop energy and a sequence number.
- **FN-002** The node shall accept a command as a whole or reject it as a whole. A rejected command
  shall change nothing.
- **FN-003** Each limit shall be a power in kW, zero, or **unlimited**. Unlimited means Flux adds no
  limit of its own; every other limit in this document still applies.
- **FN-004** All four limits shall stay in force until an accepted command changes them, or until the
  fallback in section 6 begins. The node shall never treat a missing value as unlimited.
- **FN-005** The import limit shall cover everything the device imports, including battery
  charging and the device's own consumption.
- **FN-006** The battery discharge limit shall apply to **net** discharge: power leaving the battery
  converter less solar arriving at the same moment. At a limit of zero, solar can still reach the
  vehicles but the battery level shall not fall to supply them. With no grid power the device may run
  its own cooling and controls from the battery; the limit does not cover that.
- **FN-007** The stop energy is optional. In full-charge, the node shall stop charging from the grid at
  or above it. In match-load and full-discharge, it shall stop using the battery first at or
  below it. In both cases it
  shall then act as match-solar until the next command. Other modes ignore it.
- **FN-008** The export limit shall apply to the power that reaches the grid. A device that cannot export shall
  accept any export limit and shall still not export.
- **FN-009** The battery charge limit shall apply to everything that enters the battery: solar and grid power
  together. Solar goes in first. Solar above the limit is exported or switched off, as in section 4. At a limit of zero
  the battery can still supply vehicles.

## 4. Modes

| Mode | Order in which vehicles are supplied | Battery | Solar |
|---|---|---|---|
| `full-charge` | grid, then battery | charges from spare grid power | supplies any vehicle shortfall, rest stored |
| `match-load` | battery, then grid | discharges to follow the vehicles | used first, rest stored |
| `match-solar` | grid, then battery | charges from solar only | supplies any vehicle shortfall, rest stored |
| `hold` | solar, then grid, then battery | level stays flat unless vehicles need more | used by vehicles, rest switched off |
| `full-discharge` | battery, then grid | supplies vehicles, then exports as much as the limits allow | used first, rest stored |

Where the device can export, solar that is neither used nor stored is **exported** up to the export limit,
in every mode. Only what is left after that is switched off. In `hold` that is all the solar vehicles do
not use; in the other modes it is what the battery has no room for. Only `full-discharge` exports from the
battery.

- **FN-010** Vehicles shall always come before battery charging in the use of grid power.
- **FN-011** Where vehicles need more than the first source can give, the node shall use the next one,
  within the limits. Battery power used this way in `full-charge`, `match-solar` and `hold` is
  called **boost**.
- **FN-012** On a device that cannot export, vehicles are the only place to discharge to, so
  `full-discharge` shall act as `match-load`. The node shall report `full-discharge` as requested and `match-load` as in
  effect.
- **FN-013** At or below the **reserve**, net battery discharge shall be zero in every mode, boost
  and export included. `match-load` and `full-discharge` shall then act as `match-solar`. Discharge shall resume only once the
  battery is above the reserve by the configured margin.
- **FN-014** When vehicles want more than the limits allow, they shall charge more slowly. The node
  shall publish the total power available to vehicles, and the charger shall keep them within it.
  The charger decides how to share it between vehicles.
- **FN-015** The change from one mode to another shall not interrupt vehicle charging.
- **FN-016** The node shall accept commands as often as once a second.
- **FN-017** On a device with no chargers there is no load to match, so `match-load` shall act as `hold`.

### Calculation

Each second, with:

- `D` vehicle demand, no more than the vehicle output rating
- `S` solar available
- `G` effective import limit (section 5), less the device's own consumption
- `K` battery converter rating
- `A` what the battery allows now, within its charge rating; zero when it is full
- `C` battery charge limit: the lower of Flux's limit and `A`. Where solar does not count towards the battery's own
  limit, the solar rating is added to `A` first, unless `A` is zero
- `X` effective export limit (section 5); zero if the device cannot export
- `B` battery discharge limit: the lower of Flux's limit and what the battery allows now; zero at
  or below the reserve

```
P = min(K, B + S)                          most the battery converter may give

match-load:    b = min(D, P)               battery converter to vehicles
               g = min(D - b, G)           grid to vehicles

hold:          s = min(D, S, K)            solar passed through
               g = min(D - s, G)
               b = s + min(D - s - g, P - s)

match-solar,   g = min(D, G)
full-charge:   b = min(D - g, P)

room to export:  e = 0 if g > 0, otherwise min(X, P - b)
solar left:      r = S - min(S, b)

full-discharge:  export = e, from solar first and then the battery
                 solar stored = min(r - solar exported, C)

other modes:     solar stored = 0 in hold, otherwise min(r, C)
                 export = min(r - solar stored, e)

grid to battery = 0, except in full-charge: min(G - g, A, C - solar stored)
```

The power available to vehicles is the same in every mode: the lower of the vehicle output rating
and `G + P`. The battery charge limit does not change it.

### Worked examples, example device

Battery above its reserve and not full, with no charge limit from Flux. The battery limit is the one for discharge. Battery is shown as + for discharge and - for charge. All in kW.

| Mode | Import limit | Battery limit | Vehicles want | Solar | Vehicles get | From grid | Battery |
|---|---|---|---|---|---|---|---|
| hold | unlimited | unlimited | 200 | 20 | 200 | 100 | +80 |
| hold | unlimited | 0 | 200 | 20 | 120 | 100 | 0 |
| hold | unlimited | unlimited | 60 | 30 | 60 | 30 | 0 |
| hold | unlimited | unlimited | 0 | 20 | 0 | 0 | 0 (solar off) |
| match-solar | unlimited | unlimited | 60 | 30 | 60 | 60 | -30 |
| match-solar | unlimited | 0 | 200 | 30 | 130 | 100 | 0 |
| match-solar | 0 | 0 | 120 | 20 | 20 | 0 | 0 |
| match-load | 0 | unlimited | 120 | 0 | 120 | 0 | +120 |
| match-load | unlimited | 70 | 120 | 0 | 120 | 50 | +70 |
| match-load | unlimited | unlimited | 200 | 20 | 200 | 50 | +130 |
| full-charge | 50 | unlimited | 0 | 0 | 0 | 50 | -50 |
| full-charge | unlimited | unlimited | 40 | 30 | 40 | 100 | -90 |
| full-charge | unlimited | unlimited | 180 | 0 | 180 | 100 | +80 |

### Worked examples, a device that can export

The device in `vendors/ac-215-100.toml`: one 100 kW converter each way, battery charge and discharge 100 kW,
solar 100 kW, no chargers. The grid column is + for import and - for export. The battery limit is the one for discharge. All in kW.

| Mode | Export limit | Battery limit | Solar | Grid | Battery |
|---|---|---|---|---|---|
| full-discharge | unlimited | unlimited | 0 | -100 | +100 |
| full-discharge | unlimited | unlimited | 60 | -100 | +40 |
| full-discharge | 30 | unlimited | 0 | -30 | +30 |
| full-discharge | 30 | unlimited | 60 | -30 | -30 |
| full-discharge | unlimited | 0 | 60 | -60 | 0 |
| match-solar | unlimited | unlimited | 60 | 0 | -60 |
| match-solar, battery full | unlimited | unlimited | 60 | -60 | 0 |
| hold, or match-load | unlimited | unlimited | 60 | -60 | 0 |
| hold | 20 | unlimited | 60 | -20 | 0 (40 kW of solar off) |
| hold | 0 | unlimited | 60 | 0 | 0 (solar off) |
| full-charge | unlimited | unlimited | 60 | +40 | -100 |

### Worked examples of the battery charge limit

The same device, solar 100 kW, with no other limit from Flux.

| Mode | Charge limit | Solar | Grid | Battery |
|---|---|---|---|---|
| full-charge | unlimited | 0 | +100 | -100 |
| full-charge | 40 | 0 | +40 | -40 |
| full-charge | 40 | 30 | +10 | -40 |
| match-solar | 40 | 100 | -60 | -40 |
| match-solar | 0 | 100 | -100 | 0 |

A device that cannot export switches the last two rows' surplus off instead.

## 5. The import and export limits

- **FN-020** The effective import limit shall be the lowest of: Flux's import limit, the site
  controller's live limit, the device's maximum import setting, and the grid import rating.
- **FN-021** Nothing sent by Flux shall raise the limit above what the site controller and the
  settings allow.
- **FN-022** Site limits are in amps per phase. The node shall hold the **highest** phase current within
  them, using measured current.
- **FN-023** A lower limit shall take effect on the next one-second cycle, without a ramp. A higher
  limit shall be approached at the configured ramp rate.
- **FN-024** If vehicle demand rises while the battery is charging from the grid, the hardware shall
  reduce battery charging at once and shall not wait for the next cycle of the node.
- **FN-025** If measured import stays above the effective limit by more than 2 % of the rating for
  longer than the device's response time plus one second (4 seconds by default), the node shall tell the
  hardware to stop the grid converter and shall raise the fault `grid_not_following`. The fault shall
  stay, through a restart, until it is cleared (section 8).
- **FN-026** While any phase of the grid has less than half its normal voltage, the effective import limit
  shall be zero, so that vehicles are not offered power that is not there. The effective export limit shall
  be zero too.
- **FN-027** The effective export limit shall be the lowest of: the device's export rating, Flux's export
  limit and the site controller's live export limit. Neither Flux nor the site controller can raise it
  above the rating.
- **FN-028** FN-022, FN-023 and FN-025 shall apply to export as they do to import. Import and export limits
  are held apart: lowering one does not change the other.

## 6. When contact is lost

The node keeps two separate timers. It judges contact only by what is written to its registers. These are
the default times.

| Signal | Lost after | What the node does |
|---|---|---|
| Site controller | 4 seconds | uses the **reduced limit** |
| Site controller | 60 minutes | takes nothing from the grid, and exports nothing |
| Flux command | 15 minutes | changes to the **fallback** |

Each rule below that names the reduced limit or a site limit applies to import and to export. Export has its
own reduced limit, `site.reduced_export_limit_a`, which is zero unless it is set.

- **FN-030** The site controller signal is an import limit, an export limit and a counter. It shall be treated as fresh only
  when the counter changes.
- **FN-031** When that signal is lost, the site limit shall become the lower of the last live limit
  and the reduced limit setting. Flux's import limit and mode shall stay in force beneath it.
- **FN-032** After the configured hold time without that signal, grid import and export shall be zero.
- **FN-033** When the signal returns, the node shall wait until it has been healthy for 60 seconds
  without a break, then return to the live limit at the ramp rate. A live limit lower than the one
  in force shall apply at once.
- **FN-034** The Flux timer shall restart only on an accepted command with a new sequence number. A
  repeat of the last command shall not restart it.
- **FN-035** The fallback shall be: mode `match-solar`, import limit equal to the reduced import limit
  setting, export limit equal to the reduced export limit setting, no battery charge limit, battery discharge unlimited down to the
  reserve, no stop energy. A Flux import limit of zero
  therefore rises to the reduced limit, and never to unlimited. The site limit still applies.
- **FN-036** An accepted command shall end the fallback at once.
- **FN-037** The last accepted command shall be saved within a minute, so that it survives a restart. Commands
  that come more often than once a minute shall not each be saved, to spare the flash memory. After a restart,
  grid import and export shall be zero until the site controller signal has been healthy for 60 seconds. Until
  a new command arrives, the node shall use `match-solar` with the saved limits, and the Flux timer
  shall start from the restart.
- **FN-038** A device that has never accepted a command shall start with all four limits at zero.
- **FN-039** While a limit is being held without contact, the node shall report it, with the time since
  each signal was last heard.

A client that restarts should read `accepted_sequence` and send the next number.

**If the grid itself fails**, the battery can go on supplying vehicles down to the reserve, whether
or not either signal is present.

### Timing of the reduced limit

| Step | Longest time |
|---|---|
| Site controller finds a fault and stops sending | 1 s |
| The node's timer | 4 s |
| The node acts | 1 s |
| Message to the hardware | 0.1 s |
| Device reduces its import | 3 s |
| **Total** | **9.1 s** |

These times run from the site controller's last write reaching the node. Whoever deploys it adds any
delay on the way. The target is 10 seconds. In the UK, G100 itself allows 15; some network operators ask for 10. A 5-second timer
would take 10.1 seconds.

- **FN-040** The device shall reduce its grid import to a new lower limit within 3 seconds.
- **FN-041** The node shall refuse to start if the configured timings add up to more than the configured
  target.

### Choosing the reduced limit

The site's designer sets it, so that this is true with every device out of contact:

```
sum of all reduced limits + largest other demand on the site  <=  site import limit - 2 %
```

Export is the same, with the largest other solar in place of demand.

The default is zero, which is safe before anyone has set it. A reduced limit above zero may put the
site's limitation scheme into its failed state while contact is lost. That is for the site's
designer to agree with the network operator.

### What the node does not do

- The node alone does not make a site comply with G100, or with any other rule. That depends on the whole scheme, its tests and
  the network operator's agreement.
- **FN-042** The device should have a **grid trip input** that works without the node and stops only the
  grid converter, so that vehicles can go on charging from the battery. The settings shall state
  whether it is fitted and what it stops.

## 7. Modbus TCP interface

- **FN-050** The node shall serve Modbus TCP on the configured address and port. By default it shall
  listen only on the local machine, on port 1502.
- **FN-051** Supported functions shall be 03 (read holding registers) and 16 (write multiple
  registers). Any other function shall return exception 01.
- **FN-052** Addresses below are zero-based. 32-bit values shall have the high word first. Signed
  values are two's complement.
- **FN-053** Any connected client may read and write. If several send commands, the latest accepted
  one is in force. The node shall log where each command came from.
- **FN-054** The node shall serve up to the configured number of connections and refuse more. It shall
  close a connection that has been idle for the configured time, so that a client which vanished does
  not keep its place.
- **FN-055** All values in one read shall come from the same one-second cycle.
- **FN-056** Unused addresses inside a block shall read as zero. A read that is not wholly inside one
  block, and a write to a register that cannot be written, shall return exception 02.
- **FN-057** The node shall answer to its configured unit id and to 255. Any other shall return
  exception 11.

**Special value:** `0xFFFF` means *unlimited* in a limit, *none* in the stop energy, and *not
available* in a measurement. Zero always means zero. A signed measurement that is not available
reads `0x8000`, and a 32-bit value `0xFFFFFFFF`.

- **FN-058** A register marked *optional* below may be reported as not available for as long as the device runs.
  Every other register shall hold a true value, except that a measurement may be not available while its
  reading is stale. This is for a maker's own firmware: the node reports them all. An optional register still has
  its place in the block, and is still read.

**Protection.** Modbus has no login or encryption: whoever can reach the port can control the device.
Whoever deploys the node decides who can reach it.

### 7.1 Command block (write)

- **FN-060** The seven registers shall be written in one function 16 request, starting at 100. Any
  other write to them shall return exception 03 and change nothing. They read back as the last
  accepted command.

| Address | Name | Type | Unit | Values |
|---|---|---|---|---|
| 100 | `mode` | u16 | | 1 full-charge, 2 full-discharge, 3 match-load, 4 match-solar, 5 hold |
| 101 | `trading_import_limit` | u16 | 0.1 kW | 0 to 65534, or 0xFFFF for unlimited |
| 102 | `trading_export_limit` | u16 | 0.1 kW | 0 to 65534, or 0xFFFF for unlimited |
| 103 | `battery_charge_limit` | u16 | 0.1 kW | 0 to 65534, or 0xFFFF for unlimited |
| 104 | `battery_discharge_limit` | u16 | 0.1 kW | 0 to 65534, or 0xFFFF for unlimited |
| 105 | `stop_energy` | u16 | 0.1 kWh | minimum energy to capacity, or 0xFFFF for none |
| 106 | `sequence` | u16 | | any value different from the last accepted command |

- **FN-061** A limit above the device's rating shall be accepted and has the same effect as unlimited.
- **FN-062** A repeat of the last command, with the same sequence number and the same contents, shall
  succeed and change nothing. The same sequence number with different contents shall be rejected.
- **FN-063** A rejected command shall return exception 03 and set `reject_reason`.

| Address | Name | Type | Values |
|---|---|---|---|
| 110 | `accepted_sequence` | u16 | read only |
| 111 | `reject_reason` | u16 | read only. 0 none, 1 incomplete write, 2 unknown mode, 3 bad stop energy, 4 sequence reused |

### 7.2 Site block, from the site controller (write)

- **FN-064** The three registers shall be written in one function 16 request, once a second.

| Address | Name | Type | Unit | Notes |
|---|---|---|---|---|
| 120 | `site_import_limit` | u16 | 0.1 A per phase | 0xFFFF is not allowed here |
| 121 | `site_export_limit` | u16 | 0.1 A per phase | the same, for export. Send 0 if there is none |
| 122 | `site_counter` | u16 | | changes on every write; wraps to 0 |

### 7.3 Clear fault (write)

| Address | Name | Type | Notes |
|---|---|---|---|
| 130 | `clear_faults` | u16 | write 1 to clear faults whose cause has gone |

### 7.4 Identity and settings (read)

| Address | Name | Type | Device or meaning |
|---|---|---|---|
| 0 | `map_id` | u16 | always 0x464E |
| 1 | `map_major` | u16 | version of this register map |
| 2 | `map_minor` | u16 |  |
| 3 | `software_major` | u16 | *optional* |
| 4 | `software_minor` | u16 | *optional* |
| 5 | `software_patch` | u16 | *optional* |
| 6 | `settings_checksum` | u32 | changes when a sealed setting changes; *optional* |
| 8 | `features` | u16 | bit 0 solar, 1 export, 2 grid trip input, 3 virtual hardware |
| 9 | `capacity` | u16 | 0.1 kWh |
| 10 | `minimum_energy` | u16 | 0.1 kWh; *optional* |
| 11 | `reserve` | u16 | 0.1 kWh |
| 12 | `grid_import_rating` | u16 | 0.1 kW |
| 13 | `battery_charge_rating` | u16 | 0.1 kW |
| 14 | `battery_discharge_rating` | u16 | 0.1 kW |
| 15 | `battery_converter_rating` | u16 | 0.1 kW |
| 16 | `solar_rating` | u16 | 0.1 kW |
| 17 | `vehicle_rating` | u16 | 0.1 kW, all connectors together |
| 18 | `max_import` | u16 | 0.1 A per phase |
| 19 | `reduced_import_limit` | u16 | 0.1 A per phase |
| 20 | `signal_timeout` | u16 | 0.1 s; *optional* |
| 21 | `reduced_limit_hold` | u16 | s; *optional* |
| 22 | `recovery` | u16 | s; *optional* |
| 23 | `command_timeout` | u16 | s; *optional* |
| 24 | `grid_response` | u16 | 0.1 s; *optional* |
| 25 | `grid_export_rating` | u16 | 0.1 kW; 0 if the device cannot export |
| 26 | `reduced_export_limit` | u16 | 0.1 A per phase |

### 7.5 Status (read)

- **FN-065** Registers 200 to 255 are one block and can be read in one request.

| Address | Name | Type | Device or meaning |
|---|---|---|---|
| 200 | `mode_requested` | u16 | as `mode`; 0 if none; *optional* |
| 201 | `mode_in_effect` | u16 | as `mode` |
| 202 | `control_state` | u16 | 0 starting, 1 following Flux, 2 offline (using the fallback) |
| 203 | `site_signal_state` | u16 | 0 never heard, 1 healthy, 2 lost and using the reduced limit, 3 lost and grid import zero, 4 recovering |
| 204 | `since_site_signal` | u16 | s; stops at 65534, which also means never |
| 205 | `since_trading_command` | u16 | s; as above |
| 206 | `faults` | u32 | bits, section 8 |
| 208 | `limited_by` | u16 | which limits set the figures below: bit 0 Flux import limit or fallback, 1 site import limit, 2 maximum import, 3 import rating, 4 Flux discharge limit, 5 reserve, 6 what the battery can give, 7 import ramp, 8 no grid, or grid converter stopped by a fault. On a device that can export: 9 Flux export limit or fallback, 10 site export limit, 11 export rating, 12 export ramp. On every device: 13 Flux charge limit, 14 what the battery can take |
| 209 | `effective_import_limit` | u16 | 0.1 kW |
| 210 | `effective_site_import_limit` | u16 | 0.1 A per phase; *optional* |
| 211 | `effective_discharge_limit` | u16 | 0.1 kW |
| 212 | `effective_charge_limit` | u16 | 0.1 kW, solar and grid together |
| 213 | `vehicle_available` | u16 | 0.1 kW, power available to vehicles; *optional* |
| 214 | `vehicle_held_back` | u16 | 0.1 kW, demand less power available; *optional* |
| 215 | `effective_export_limit` | u16 | 0.1 kW |
| 216 | `effective_site_export_limit` | u16 | 0.1 A per phase; *optional* |

### 7.6 Measurements (read)

| Address | Name | Type | Device or meaning |
|---|---|---|---|
| 220 | `grid_power` | i16 | 0.1 kW, + import, - export |
| 221 | `grid_current_l1` | u16 | 0.1 A, whichever way it flows |
| 222 | `grid_current_l2` | u16 | 0.1 A |
| 223 | `grid_current_l3` | u16 | 0.1 A |
| 224 | `grid_voltage_l1` | u16 | 0.1 V; *optional* |
| 225 | `grid_voltage_l2` | u16 | 0.1 V; *optional* |
| 226 | `grid_voltage_l3` | u16 | 0.1 V; *optional* |
| 227 | `solar_power` | u16 | 0.1 kW used |
| 228 | `battery_power` | i16 | 0.1 kW, + discharge, - charge |
| 229 | `vehicle_power` | u16 | 0.1 kW |
| 230 | `vehicle_demand` | u16 | 0.1 kW; *optional* |
| 231 | `vehicles_connected` | u16 | *optional* |
| 232 | `stored_energy` | u16 | 0.1 kWh |
| 233 | `state_of_charge` | u16 | 0.1 %; *optional* |
| 234 | `highest_cell_temperature` | i16 | 0.1 °C; *optional* |
| 235 | `reading_age` | u16 | 0.1 s, the older of the grid and battery readings; *optional* |
| 236 | `own_consumption` | u16 | 0.1 kW; *optional* |

### 7.7 Energy counters (read)

- **FN-070** Counters shall only rise while the node runs, shall survive a restart, and shall wrap to zero
  at the top of the range. They are saved at least once a minute, so a sudden
  restart may lose up to the last minute.

| Address | Name | Type | Device or meaning |
|---|---|---|---|
| 240 | `energy_import` | u32 | 0.01 kWh; *optional* |
| 242 | `energy_solar` | u32 | 0.01 kWh; *optional* |
| 244 | `energy_charge` | u32 | 0.01 kWh; *optional* |
| 246 | `energy_discharge` | u32 | 0.01 kWh; *optional* |
| 248 | `energy_vehicles` | u32 | 0.01 kWh; *optional* |
| 250 | `energy_boost` | u32 | 0.01 kWh, battery discharge used for boost; *optional* |
| 252 | `energy_export` | u32 | 0.01 kWh; *optional* |
| 254 | `uptime` | u32 | s |

These counters are for control, not for billing.

### 7.8 Virtual hardware (read and write)

- **FN-071** These registers shall exist only with the virtual hardware. With real hardware they shall
  return exception 02. Any of 900 to 906 may be written alone.

| Address | Name | Type | Device or meaning |
|---|---|---|---|
| 900 | `sim_car_a_power` | u16 | 0.1 kW the vehicle on connector A asks for. Writing a value makes it arrive; 0 makes it leave |
| 901 | `sim_car_a_energy` | u16 | 0.1 kWh it still wants. 0xFFFF means it never fills up |
| 902 | `sim_car_b_power` | u16 | as connector A |
| 903 | `sim_car_b_energy` | u16 | as connector A |
| 904 | `sim_solar` | u16 | 0.1 kW of solar available. More than the solar fitted is held to that |
| 905 | `sim_stored_energy` | u16 | 0.1 kWh in the battery |
| 906 | `sim_failures` | u16 | bit 0 grid down, 1 battery out of service, 2 grid reading frozen, 3 battery reading frozen, 4 hardware silent, 5 grid converter ignores its limit, 6 grid trip input active, 7 node hung: its one-second cycle stops while its Modbus server goes on |
| 907 | `sim_control_loop` | u16 | read only: 0 the control loop is on the device, 1 remote |
| 908 | `sim_since_contact` | u16 | read only: 0.1 s since the hardware last heard from the node |
| 909 | `sim_stopped` | u16 | read only: what the hardware has stopped by itself. 0 nothing, 1 the grid converter, 2 the whole device |
| 910 | `sim_grid_power` | i16 | read only: 0.1 kW, + import |
| 911 | `sim_battery_power` | i16 | read only: 0.1 kW, + discharge |
| 912 | `sim_solar_power` | u16 | read only: 0.1 kW used |
| 913 | `sim_vehicle_power` | u16 | read only: 0.1 kW |
| 914 | `sim_car_a_given` | u16 | read only: 0.1 kW the vehicle on connector A is getting |
| 915 | `sim_car_b_given` | u16 | read only: as connector A |

907 to 915 say what the virtual hardware is really doing, even when the node has lost touch with it.

## 8. Faults

| Bit | Name | Cause | What the node does |
|---|---|---|---|
| 0 | `grid_reading_stale` | no new grid reading for 3 s | grid import and export zero |
| 1 | `battery_reading_stale` | no new battery reading for 3 s | no battery charge or discharge, solar off |
| 2 | `hardware_link_lost` | no message from the hardware for 3 s | asks for zero grid import and export; the hardware must also act by itself (FN-091) |
| 3 | `grid_not_following` | FN-025 | grid converter stopped until cleared |
| 4 | `battery_unavailable` | reported by the hardware | vehicles from grid only, solar off |
| 5 | `grid_trip_active` | reported by the hardware | vehicles from battery only |
| 6 | `hardware_fault` | reported by the hardware | as the hardware allows |
| 7 | `storage_failed` | the last command or counters cannot be saved | goes on running and reports it |

- **FN-080** Every fault except `grid_not_following` shall clear by itself when its cause goes.
- **FN-081** No fault in the grid part shall stop the battery supplying vehicles, and no fault in the
  battery part shall stop the grid supplying them, unless the hardware requires it.

## 9. Hardware interface

One Rust interface, `Hardware` in `crates/fluxnode-core/src/hardware.rs`, joins the node to the device. It has
two functions, `read` and `write`, each called once a second. This is the only part a device's maker has
to write. [INTEGRATION.md](INTEGRATION.md) explains how. The virtual hardware is one implementation of
it.

**From the hardware, every second:** grid power and its direction, and current and voltage per phase; solar power now
and the most available; battery power, stored energy, highest cell temperature, and the charge and
discharge power the battery allows now; vehicle power, demand and number connected; the device's own
consumption; the state of the grid converter, battery and grid trip input; faults.

**To the hardware, every second:** grid import and export limits in amps per phase and in kW; whether the
battery may supply the grid; whether the grid
converter may run; the source to use first (grid, battery or solar); battery charge limit, and net discharge limit;
grid-to-battery power; whether to store or switch off surplus solar; power available to vehicles.

- **FN-090** Limits sent to the hardware are absolute. It shall keep within them between messages.
- **FN-091** With the control loop on the device, if the hardware hears nothing from the node for
  `device.watchdog_s`, 5 seconds unless set, it shall stop the grid converter by itself. Any message from the node counts,
  and a read is enough, unless `device.watchdog_reset_by` says otherwise. It may go on supplying vehicles from the battery.
- **FN-092** The hardware shall protect the battery, vehicles and people whatever the node sends, and
  when the node sends nothing.
- **FN-093** The hardware shall keep vehicle power within the power available, and shall reduce it
  before any other limit is broken. If the power available is below what a vehicle needs to stay
  connected, the charger may pause or end that session.
- **FN-094** Stored energy shall be usable energy in kWh, to 0.5 % of capacity or better.

### Where the control loop runs

`device.control_loop` says where the node runs.

| | `device` | `remote` |
|---|---|---|
| The node runs | on the device's own controller | on another controller at the site |
| What crosses the link to the device | the two messages in section 7 | a power setpoint every second |
| If that link is lost | The node carries on, by section 6 | the device must stop |
| If the hardware hears nothing from the node | it stops its grid converter (FN-091) | the whole device stops (FN-095) |

A device run remotely has nothing on board that knows the import and export limits, so it must not carry on with its last
setpoint. Two things can stop it:

- a **watchdog** in the device, which runs out after `device.watchdog_s` without contact. `device.watchdog_reset_by` says
  what counts as contact: `any` message, so that a read is enough, or only a setpoint or heartbeat value that has a
  `change`. `any` is the standard;
- a **trip device**, separate from the device's controller, which acts after `device.trip_device_s`. It is needed
  where the watchdog is slower than the site's limit allows.

- **FN-095** With a remote control loop, the whole device shall stop, neither charging nor discharging, when
  the sooner of the two runs out. It shall start again when contact returns.
- **FN-096** If the node's cycle stops, the node shall send the device nothing at all, not even a read. A watchdog that any
  message satisfies would otherwise never run out.
- **FN-097** If the hardware answers reads but refuses three setpoints in a row, the node shall send it nothing, so that
  it stops by itself. The node shall then try one setpoint a minute, and read again only when one is accepted.

## 10. Settings

Settings are read from one TOML file at start. No setting can be changed over Modbus. **Sealed**
settings should be changed only on the device, at commissioning, and are covered by the checksum.

| Setting | Default | Sealed |
|---|---|---|
| `modbus.listen_address` | 127.0.0.1 | |
| `modbus.port` | 1502 | |
| `modbus.unit_id` | 1 | |
| `modbus.max_connections` | 8 | |
| `modbus.idle_timeout_s` | 30 | |
| `storage.path` | `fluxnode-state.toml`, beside the settings file | |
| `site.max_import_a` | 0 | yes |
| `site.reduced_import_limit_a` | 0 | yes |
| `site.reduced_export_limit_a` | 0 | yes |
| `site.signal_timeout_s` | 4 | yes |
| `site.reduced_limit_hold_s` | 3600 | yes |
| `site.recovery_s` | 60 | yes |
| `site.ramp_up_a_per_s` | must be set | yes |
| `site.response_target_s` | 10 | yes |
| `site.grid_trip_input` | must be set: `none`, `grid-converter` or `whole-device` | yes |
| `control.command_timeout_s` | 900 | |
| `control.reserve_kwh` | must be set | |
| `control.reserve_margin_kwh` | 1 % of capacity | |
| `device.capacity_kwh` | must be set | yes |
| `device.minimum_energy_kwh` | must be set | yes |
| `device.grid_import_kw` | must be set | yes |
| `device.grid_export_kw` | 0, meaning it cannot export | yes |
| `device.battery_converter_kw` | must be set | yes |
| `device.battery_charge_kw` | must be set | yes |
| `device.battery_discharge_kw` | must be set | yes |
| `device.vehicle_output_kw` | must be set; 0 means no chargers | yes |
| `device.vehicle_each_kw` | the vehicle output | yes |
| `device.grid_response_s` | 3 | yes |
| `device.solar_kw` | 0, meaning not fitted | yes |
| `device.solar_counts_towards_charge_limit` | true | yes |
| `device.control_loop` | `device`; or `remote` | yes |
| `device.watchdog_s` | 5; or 0 for no watchdog | yes |
| `device.watchdog_reset_by` | `any`, for which a read is enough; or `change` | yes |
| `device.trip_device_s` | no trip device. Used only with `remote` | yes |
| `hardware.adapter` | `simulator` | |
| `simulator.start_energy_kwh` | half the capacity | |
| `simulator.start_solar_kw` | 0 | |
| `simulator.own_consumption_kw` | 0.5 | |

`device.vehicle_each_kw` is the most each vehicle can have while two are charging. The chargers keep to it, not
the node, so only the virtual hardware uses it.

The `[device]` settings are facts about the hardware. For each kind of device they are kept in a **hardware
file** in the `vendors` folder, from which `vflux` fills in a settings file. `fluxnode` reads only the
settings file, so a change to a hardware file can never change a device that is running.

- **FN-100** The node shall refuse to start, and say why, if a required setting is missing, a setting is
  unknown, the reduced import limit is above the maximum import, the reserve is outside minimum energy to
  capacity, the export rating is above the grid import rating, FN-041 fails, or the
  device would take longer than `site.response_target_s` to stop by itself, or never would. That time is the sooner of
  the watchdog and any trip device, plus `device.grid_response_s`.
- **FN-101** The settings checksum shall cover every sealed setting, so that a change can be seen
  remotely.
- **FN-102** A device shall be treated as unable to export unless its settings give an export rating.
- **FN-103** The node shall go on controlling the device if its log cannot be written.

## 11. Virtual hardware

- **FN-110** The virtual hardware shall model battery energy with losses, a grid converter that takes
  time to respond in either direction, solar, and two vehicle connectors that share the vehicle output. A vehicle that wants a set amount of energy shall
  slow down over the last fifth of it and then stop.
- **FN-111** It shall be able to act out loss of the grid, battery, readings and hardware link, the grid
  trip input, a grid converter that ignores its limit, and a node that has hung.
- **FN-112** Nothing in it shall be random. Clients decide when vehicles arrive, how much sun there is
  and what fails, through the registers in section 7.8.
- **FN-113** It shall contain no measurements from a real site.
- **FN-114** It shall balance its power faster than the node's one-second cycle, and stop its own grid
  converter after `device.watchdog_s` without hearing from the node, as real hardware must. With a remote control
  loop it shall stop altogether instead (FN-095).

## 12. Acceptance tests

`vflux test` runs these over Modbus and writes a pass or fail report. A test that needs the
virtual hardware is reported as skipped on a real device, never as passed, and must be done there by
hand. Tests marked C are run by `cargo test`; those marked H are done by hand on real hardware.

| Test | Checks | Requirements |
|---|---|---|
| T-01 | every worked example in section 4 | FN-005, 006, 010 to 012 |
| T-02 | power in equals power out plus losses | section 2 |
| T-03 | limits are never exceeded as vehicle demand and solar step up and down | FN-020 to 024 |
| T-04 | incomplete, unknown and repeated commands | FN-001, 002, 060 to 063 |
| T-05 | limits hold from one command to the next; unlimited must be sent | FN-003, 004 |
| T-06 | stop energy in full-charge and match-load | FN-007 |
| T-07 | the reserve holds in every mode | FN-013 |
| T-08 | mode changes, seconds apart, do not interrupt charging | FN-015, 016 |
| T-09 | site signal stops, or its counter freezes: reduced limit reached in time | FN-030, 031, 040 |
| T-10 | site signal stays lost: grid import goes to zero | FN-032 |
| T-11 | site signal returns, with and without breaks | FN-033 |
| T-12 | Flux commands stop: fallback begins; a zero import limit rises only to the reduced limit | FN-034 to 036 |
| T-13 (C) | restart in every state | FN-037, 038 |
| T-14 | unsupported function, bad address, wrong unit id, two clients at once; the connection limit is C | FN-050 to 057 |
| T-15 | grid converter ignores its limit | FN-025 |
| T-16 | loss of grid, battery, readings and hardware link | FN-026, 080, 081, 091 |
| T-17 (H) | the node's process stopped: the grid converter stops by itself | FN-091 |
| T-18 | grid trip input, where fitted | FN-042 |
| T-19 (C) | conflicting or missing settings are refused; the node outlives its log | FN-041, 100 to 103 |
| T-20 | counters agree with measured power, and survive a restart | FN-070 |
| T-21 | every worked example of export; the reserve stops it | FN-008, 012, 013, 017 |
| T-22 | export stays within the rating, Flux's limit and the site's; none to a dead grid; a converter that ignores its limit is stopped | FN-025 to 028 |
| T-23 | contact lost: export reduced in time, then none, then back; the fallback | FN-031 to 035, 040 |
| T-24 | a device that cannot export never does, whatever it is asked | FN-008, 102 |
| T-25 (C) | a device run remotely stops altogether in time, and starts again | FN-095, 096, 100, 101 |
| T-26 | the battery charge limit covers solar and the grid together, and zero stops charging only | FN-009 |
