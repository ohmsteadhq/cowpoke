# Pump skids simulated in OpenModelica

An open alternative to Simcenter Amesim: [OpenModelica](https://openmodelica.org) with the free Modelica
Standard Library (MSL 4.1), headless in Docker. The physics comes from the library's own components,
not from formulas written for the bench, and faults change the plant, not the signals.

Every skid in `CowpokeSkids.mo` is driven the same way (`VfdMotor`): a speed table into a V/Hz inverter
(`Machines.Utilities.VfController` and a three-phase `SignalVoltage`), the library's squirrel-cage
induction motor (`IM_SquirrelCage`, its 18.5 kW test machine), and quasi-RMS current and voltage, as a
drive reports them. The skids:

| Skid | Pump | System | Faults |
|---|---|---|---|
| `CentrifugalSkid` | centrifugal (`Fluid.Machines.Pump`, quadratic head curve, affinity laws) | pipe, throttle valve, tank at 2 bar | impeller wear, bearing drag, valve throttled in |
| `LobeSkid` | lobe (`PDPump`) through a 4:1 gearbox | pipe, heat exchanger, valve | lobe wear (slip ×1.5, ×2.5), a blockage downstream |
| `HydraulicUnit` | gear pump (`PDPump`) at a fixed 50 Hz | relief valve at ~186 bar; a load valve stepping every minute, shut for 9 s of it | internal leakage (slip ×2, ×3) |

`PDPump` is written here (the library has no rotary displacement pump): flow = displacement × speed −
slip × ΔP, and shaft torque = displacement × ΔP / 2π over a mechanical efficiency. Wear and internal
leakage open the slip path. The hydraulic unit has two flow meters: one at the pump's outlet, and one
behind the relief valve's tee, where the UCI rig has its meter (`../hydraulic/`). Each gets its own
twin.

```bash
docker run -d --name cp-om -v "$REPO":/src -w /src/bench/foreman/modelica openmodelica/openmodelica:v1.27.1-minimal sleep infinity
docker exec cp-om sh -c 'echo "installPackage(Modelica, \"4.0.0\");" > /tmp/i.mos && omc /tmp/i.mos'   # installs MSL 4.1
# and a rust:1.93-bookworm container `cp-batch` with cowpoke built (see ../plant/README.md)
python3 skids.py [centrifugal|lobe|hydraulic ...]   # on the host → out/report.txt (all three: ~8 min)
```

Each skid's twins learn from three healthy hours (varying speeds, except the fixed-speed hydraulic
unit). Then each run starts from those twins for one hour with a new speed profile: a healthy control,
then the faults, either from the start or from minute 30. An hour simulates in about 15 s. The
converter adds transmitter noise (pressures ±0.005 bar, or ±0.3 bar at hydraulic pressures; current
and flow ±0.4 %). Modelica's values are exact, and an ideal tank's suction pressure never moves in its
last digit. Without noise, Foreman correctly called that a stuck transmitter 10 minutes into every run.

## Results (2026-11-28, Foreman with the flow model)

No false holds anywhere: in 9 healthy training hours and 4 healthy control hours (5 twins), not one.

| Skid | Fault | First hold | Share of steady time held |
|---|---|---|---|
| centrifugal | impeller wear 10 % | 1.2 min: ΔP and current creeping low | 89 % |
| | impeller wear 5 % | 5.7 min: current creeping low | 7 % |
| | bearing drag 0.15 N·m/(rad/s), from 30 min | at once: current +4.1σ | 49 % (all of the fault) |
| | bearing drag 0.05, from 30 min | 11.4 min: current creeping up | 27 % |
| | valve throttled to 50 %, from 30 min | at once: flow −9.8σ, ΔP +4.1σ | 50 % (all of the fault) |
| lobe | lobes worn (slip ×2.5) | 1.0 min: ΔP creeping low | 89 % |
| | lobes wearing (slip ×1.5) | 5.4 min: ΔP creeping low | 76 % |
| | blockage (valve to 60 %), from 30 min | at once: ΔP +8.6σ | 50 % (all of the fault) |
| hydraulic, meter at the pump | severe leakage (−7 % of flow) | 2.0 min: flow creeping low | 97 % |
| | weak leakage (−3.8 %) | 4.1 min: flow creeping low | 1.6 % |
| hydraulic, meter behind the relief tee | severe / weak leakage | not caught | 0 % |

- **Where the flow meter sits decides whether leakage can be seen.** With the meter at the pump,
  severe leakage held almost all hour. Behind the relief tee, the same twin's flow model can't fit the
  relief step (the meter reads 0 while the pump still delivers), so it learned an error of 1.4 l/min,
  against 0.11 at the pump, and a 1–2 l/min leak hides inside that. That's the UCI rig's situation
  (`../hydraulic/README.md`): there, the twin warmed up on cleaner cycles and held every minute instead.
  Either way, a flow meter behind a relief or bypass can't tell a pump's leakage apart.
- **3–5 % is the edge.** Weak leakage (−3.8 %) and 5 % impeller wear sit at the twins' 4 % floor (a
  motor's load and a pump's pressure move a few percent with product and weather). They're caught, but
  hold only part of the time.
- **Sizing matters in the model too.** A first hydraulic unit had a load valve too small for its pump,
  so it sat on the relief valve all hour. Leakage then changed the pressures, so the runs weren't
  comparable. Check a skid's healthy operating points before reading its fault results.

These are clean skids, each a single machine with a well-fitting model, so they're easier than a real
plant (`../plant/`, `../hydraulic/`). Their value is that faults come out of the library's physics, and
they're cheap to make in quantity.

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

- Cavitation (NPSH with a falling suction tank), a clogged suction strainer, supply sags (the ideal
  inverter here has no DC bus), a conveyor and a fan.
- Randomise plant sizes and run many seeds, like `../process/pump_sim.py --dataset`, for the year-long
  benches and for the foreman's training data.
