# Pump skids simulated in OpenModelica

An open alternative to Simcenter Amesim: [OpenModelica](https://openmodelica.org) with the free Modelica
Standard Library (MSL 4.1), headless in Docker. The physics comes from the library's own components,
not from formulas written for the bench, and faults change the plant, not the signals.

Every skid in `CowpokeSkids.mo` is driven the same way (`VfdMotor`): a speed table into a V/Hz inverter
(`Machines.Utilities.VfController` and a three-phase `SignalVoltage`), the library's squirrel-cage
induction motor (`IM_SquirrelCage`, its 18.5 kW test machine), and quasi-RMS current and voltage, as a
drive reports them. The drive has a DC bus too: the rectified supply, drooping ~3 % at full load,
smoothed by the bus capacitors. The inverter can't put out more than the bus allows (line RMS ≈
Vdc/√2), so in a supply sag a fast motor loses flux and draws more current. Any skid can take a sag
(`sagDepth`, `sagLength`, `tSag`). The skids:

| Skid | Pump | System | Faults |
|---|---|---|---|
| `CentrifugalSkid` | centrifugal (`Fluid.Machines.Pump`, quadratic head curve, affinity laws) | suction tank and strainer; pipe, throttle valve, tank at 2 bar | impeller wear, bearing drag, valve throttled in, the suction tank drawing down, the strainer clogging (both end in cavitation) |
| `LobeSkid` | lobe (`PDPump`) through a 4:1 gearbox | pipe, heat exchanger, valve | lobe wear (slip ×1.5, ×2.5), a blockage downstream |
| `HydraulicUnit` | gear pump (`PDPump`) at a fixed 50 Hz | relief valve at ~186 bar; a load valve stepping every minute, shut for 9 s of it | internal leakage (slip ×2, ×3) |

Cavitation: the pump needs a net positive suction head (NPSHr, 3 m + 4 m × (flow/nominal)²). When
the head available at its inlet (suction pressure less water's vapour pressure) falls below that,
collapsing bubbles cost head in proportion to the shortfall. They cost it raggedly: a sum of
incommensurate sines, so the solver sees no events. `Loss` (a pressure drop set from outside) puts
that lost head after the impeller, where the discharge transmitter reads. The strainer is another
`Loss`, about 0.05 bar clean.

`PDPump` is written here (the library has no rotary displacement pump): flow = displacement × speed −
slip × ΔP, and shaft torque = displacement × ΔP / 2π over a mechanical efficiency. Wear and internal
leakage open the slip path. The hydraulic unit has two flow meters: one at the pump's outlet, and one
behind the relief valve's tee, where the UCI rig has its meter (`../hydraulic/`). Each gets its own
twin.

```bash
docker run -d --name cp-om -v "$REPO":/src -w /src/bench/foreman/modelica openmodelica/openmodelica:v1.27.1-minimal sleep infinity
docker exec cp-om sh -c 'echo "installPackage(Modelica, \"4.0.0\");" > /tmp/i.mos && omc /tmp/i.mos'   # installs MSL 4.1
# and a rust:1.93-bookworm container `cp-batch` with cowpoke built (see ../plant/README.md)
python3 skids.py [centrifugal|lobe|hydraulic ...]   # on the host → out/report.txt (all three: ~11 min)
```

Each skid's twins learn from three healthy hours (varying speeds, except the fixed-speed hydraulic
unit). Then each run starts from those twins for one hour with a new speed profile: a healthy control,
then the faults, either from the start or from minute 30. An hour simulates in about 15 s. The
converter adds transmitter noise (pressures ±0.005 bar, or ±0.3 bar at hydraulic pressures; current
and flow ±0.4 %). Modelica's values are exact, and an ideal tank's suction pressure never moves in its
last digit. Without noise, Foreman correctly called that a stuck transmitter 10 minutes into every run.

## Results (2026-11-28, Foreman with the flow model; DC bus on every drive)

No false holds anywhere: in 9 healthy training hours and 4 healthy control hours (5 twins), not one.
Adding the DC bus (and a bus model on each twin) moved the earlier results a little: 5 % wear now holds 12 % of the time (was 7 %), and weak leakage is caught at 3.1 min (was 4.1).

| Skid | Fault | First hold | Share of steady time held |
|---|---|---|---|
| centrifugal | impeller wear 10 % | 1.3 min: ΔP and current creeping low | 89 % |
| | impeller wear 5 % | 5.6 min: current creeping low | 12 % |
| | bearing drag 0.15 N·m/(rad/s), from 30 min | at once: current +4.0σ | 49 % (all of the fault) |
| | bearing drag 0.05, from 30 min | 11.3 min: current creeping up | 29 % |
| | valve throttled to 50 %, from 30 min | at once: flow −9.8σ, ΔP +4.0σ | 50 % (all of the fault) |
| | suction tank drawing down 0.75 bar over 10 min, from 30 min | 5.5 min (as NPSH runs out): flow −9.3σ, current creeping low | 41 % |
| | suction strainer clogging to 12× over 10 min, from 30 min | 8.1 min: flow −4.2σ, current creeping low | 12.5 % |
| | supply sag 25 % for 0.5 s, at 30 min | a blip, DC bus −15.7σ; no hold | 0 % |
| | supply sag 15 % for 20 s, at 30 min | at once: DC bus −11.2σ | 3 % (the 20 s) |
| lobe | lobes worn (slip ×2.5) | 1.0 min: ΔP creeping low | 89 % |
| | lobes wearing (slip ×1.5) | 5.5 min: ΔP creeping low | 75 % |
| | blockage (valve to 60 %), from 30 min | at once: ΔP +8.6σ | 50 % (all of the fault) |
| | supply sag 25 % for 0.5 s | a blip, DC bus −15.9σ; no hold | 0 % |
| hydraulic, meter at the pump | severe leakage (−7 % of flow) | 2.0 min: flow creeping low | 97 % |
| | weak leakage (−3.8 %) | 3.1 min: flow creeping low | 1.9 % |
| hydraulic, meter behind the relief tee | severe / weak leakage | not caught | 0 % |
| hydraulic, both twins | supply sag 25 % for 0.5 s | a blip, DC bus −16.2σ; no hold | 0 % |

- **Where the flow meter sits decides whether leakage can be seen.** With the meter at the pump,
  severe leakage held almost all hour. Behind the relief tee, the same twin's flow model can't fit the
  relief step (the meter reads 0 while the pump still delivers), so it learned an error of 1.4 l/min,
  against 0.11 at the pump, and a 1–2 l/min leak hides inside that. That's the UCI rig's situation
  (`../hydraulic/README.md`): there, the twin warmed up on cleaner cycles and held every minute instead.
  Either way, a flow meter behind a relief or bypass can't tell a pump's leakage apart.
- **A short sag is a blip, not a fault.** Half a second on the bus shows as one −16σ sample and no
  hold: the machine is fine, and on a plant Foreman groups such blips on several drives into one
  `supply` event (`../plant/`). A 20 s brownout holds for as long as it lasts.
- **Cavitation shows before it's loud.** The drawdown held 5.5 min into a 10-minute fall in suction
  pressure, about when the NPSH margin went negative, on the flow first. The clogging strainer starves
  the pump the same way, more slowly.
- **3–5 % is the edge.** Weak leakage (−3.8 %) and 5 % impeller wear sit at the twins' 4 % floor (a
  motor's load and a pump's pressure move a few percent with product and weather). They're caught, but
  hold only part of the time.
- **Sizing matters in the model too.** A first hydraulic unit had a load valve too small for its pump,
  so it sat on the relief valve all hour. Leakage then changed the pressures, so the runs weren't
  comparable. Check a skid's healthy operating points before reading its fault results.

These are clean skids, each a single machine with a well-fitting model, so they're easier than a real
plant (`../plant/`, `../hydraulic/`). Their value is that faults come out of the library's physics, and
they're cheap to make in quantity.

## Randomised plants

`python3 skids.py --random N [seed0]` draws a plant per seed: centrifugal or lobe, with random sizes
(the centrifugal: head curve ×0.85–1.1, pipe 50–200 m of DN120–200, valve 1–3 bar, suction tank
1.1–1.6 bar, delivery 1.5–3 bar; the lobe: slip ×0.5–1.5, pipe 30–120 m of DN50–80, exchanger
ζ 20–60, delivery 1.2–2.5 bar). A healthy hour is simulated first, and the plant is drawn again if it
would cavitate when healthy (NPSH margin under 0.5 m) or overload the motor (over 105 A). Its twin
learns from three healthy hours (each with its own speed profile), then gets a test hour. About one
test hour in five is healthy. The rest get one fault at a random severity, from the start or from a
random minute between 15 and 45. ~42 s a plant.

**40 plants (seeds 1000–1039, harsher severities than now): 33 of 33 faults caught, and no false holds.** That covers 7 healthy test
hours, the hours before each fault, and 120 training hours: not one hold.

| Fault | Severities drawn | Caught | Median time to hold |
|---|---|---|---|
| lobe wear (from the start) | slip ×1.7–2.8 | 8 of 8 | 1.2 min |
| supply sag, 5–30 s | 13–23 % | 7 of 7 | at once |
| blockage (lobe) | valve to 41–78 % | 5 of 5 | 1.0 min |
| valve throttled (centrifugal) | to 46–76 % | 5 of 5 | at once |
| strainer clog, over 10 min | 9–17× | 5 of 5 | 7.7 min (up to 18 min at 9×) |
| bearing drag | 0.066 | 1 of 1 | 1.5 min |
| tank drawdown, over 10 min | 0.75 bar | 1 of 1 | 2.3 min |
| impeller wear (from the start) | 4.8 % | 1 of 1 | 25 min (it sits at the 4 % floor) |

That's encouraging, not proof. Each plant is one clean machine with transmitter noise and nothing else
going on: no product changes, no neighbours, no slow drifts. The severity ranges also start above
where the twins struggle (the smallest drawn wear, 4.8 %, took 25 min). Some faults came up only once
in 40 draws. Next would be wider and milder severities, many more seeds, and plants with the process
variation the buttercream bench has.

### Milder faults: where catches stop (100 plants, seeds 2000–2099)

The severity ranges now run from barely there to severe (wear 0.5–12 %, bearing drag 0.005–0.15
N·m/(rad/s), valves to 60–98 % open, tank drawdown 0.05–0.9 bar, strainer 1.5–20×, sags 2–25 % for
1–30 s, lobe slip ×1.03–2.5). `out/random-report.txt` adds a catch rate per third of each range.

**56 of 79 faults caught. No false holds:** none in 21 healthy test hours, none before any fault's
onset, and one 0.1 s hold tick in 300 training hours. Every miss is at the mild end, and each fault has
a clear edge:

| Fault | Missed at | Caught from | Notes |
|---|---|---|---|
| supply sag | 7.6 % and less (bus −10 V or less) | 8.9 % (bus −13 V) | 20 of 26. A drive's supply is good to ±10 %, so the edge is about right |
| bearing drag | 0.041 N·m/(rad/s) and less | 0.073 (6.6 min), 0.084 and up (~1 min) | 6 of 11. 0.04 at ~150 rad/s is ~6 N·m, a few percent of the pump's torque: under the 4 % floor |
| valve throttled (centrifugal) | 89 % open and more | 83 % (1.9 min), 66 % and less at once | 3 of 8. The last 10 % of a valve's travel barely moves a centrifugal pump |
| blockage (lobe) | 92 % open and more | 90 % (27 min), 75 % and less within a minute | 11 of 13. A displacement pump's pressure shows a restriction sooner |
| lobe wear | slip ×1.14 | ×1.49 (1.6 min) | 12 of 13 |
| impeller wear | 3.2 % | 6.3 % (2.6 min) | 2 of 3. Again the 4 % floor |
| tank drawdown | 0.14 bar | 0.6 bar (6.8 min) | 2 of 3. The miss never starved the pump: its suction-head margin stayed +6 m |
| strainer clog | 3.6× and 5.2× | none drawn worse | 0 of 2. Neither starved the pump (margins stayed +0.4 and +2.3 m) |

So the twins catch what changes the machine by more than about 4 % within a minute or two, and miss
what changes it less. Some "misses" weren't faults at all: the three suction faults that were missed
left the pump with suction head to spare, so it was healthy. The 4 % floor is a choice (product and
weather move a real plant that much). On a skid as clean as these, a lower floor would catch the
mild end too, at the cost of false holds on a real plant (`../plant/`).

## Watch a skid live

`feed.py` plays a run into a running Cowpoke in real time. Each row goes into a Modbus server
service's holding registers (float32, registers 0, 2, 4… in column order), and a Modbus client service
polls them back as tags, as a SCADA would read a real skid. A twin on those tags then learns and holds
live. The services to add (ports and tag names are free):

```yaml
  - { id: skid-sim, kind: modbus, mode: server, settings: { port: 5030 }, tags: [freq@0, current@2, out_voltage@4, discharge@6, suction@8, flow@10 as float32] }
  - { id: skid, kind: modbus, mode: client, settings: { host: 127.0.0.1, port: 5030, poll_ms: 100 }, tags: [the same] }
```

Then add the skid's twin to `twins.yaml` (`P-1` above, on `skid/...`), and copy its trained state from
`out/centrifugal-train/twins.json` into the instance's `twins.json` while Cowpoke is stopped. Then:

```bash
python3 feed.py out/centrifugal_throttled.csv.gz --from-min 22    # the valve throttles in 8 min later
```

First try (2026-11-28): P-1 learned live at z ≈ 0, then held within a minute of the valve throttling in
(flow −9.1σ, ΔP +4.5σ, current −4.5σ). That matches the replay.

## Next

- A conveyor and a fan.
- Randomise plant sizes and run many seeds, like `../process/pump_sim.py --dataset`, for the year-long
  benches and for the foreman's training data.
