# Pump skids simulated in OpenModelica

An open alternative to Simcenter Amesim: [OpenModelica](https://openmodelica.org) with the free Modelica
Standard Library (MSL 4.1), headless in Docker. The physics comes from the library's own components,
not from formulas written for the bench, and faults change the plant, not the signals.

`CowpokeSkids.mo` has one skid so far, `CentrifugalSkid`:

- a V/Hz inverter (`Machines.Utilities.VfController` into a three-phase `SignalVoltage`)
- the library's squirrel-cage induction motor (`IM_SquirrelCage`, its 18.5 kW test machine data), with
  quasi-RMS current and voltage sensors, as a drive reports them
- a centrifugal pump (`Fluid.Machines.Pump`, quadratic head curve, affinity laws) on the motor's shaft
- a pipe (100 m, DN150) and a throttle valve into a tank at 2 bar

What a run varies: the speed profile (a new speed every 2–6 min, 35–50 Hz), **impeller wear** (head
lost at every flow), **bearing drag** (N·m per rad/s, from `tFault`), and the **valve** throttled in
from `tFault`. An hour simulates in about 15 s.

```bash
docker run -d --name cp-om -v "$REPO":/src -w /src/bench/foreman/modelica openmodelica/openmodelica:v1.27.1-minimal sleep infinity
docker exec cp-om sh -c 'echo "installPackage(Modelica, \"4.0.0\");" > /tmp/i.mos && omc /tmp/i.mos'   # installs MSL 4.1
# and a rust:1.93-bookworm container `cp-batch` with cowpoke built (see ../plant/README.md)
python3 skids.py      # on the host: 3 healthy hours to learn, then 6 one-hour runs → out/report.txt (~2.5 min)
```

The converter adds transmitter noise (pressures ±0.005 bar, current and flow ±0.4 %). Modelica's values
are exact, and an ideal tank's suction pressure never moves in its last digit. Without noise, Foreman
correctly called that a stuck transmitter 10 minutes into every run.

## First run (2026-11-28, Foreman with the flow model)

The twin is a `pump_vfd` with discharge, suction, flow and output voltage. It learned from three
healthy hours (no holds), then each run starts from that twin with a new speed profile:

| Run | Fault | First hold | Share of steady time held |
|---|---|---|---|
| control | none | none | 0 % |
| impeller wear 10 % | from the start | 1.2 min: ΔP and current creeping low | 89 % |
| impeller wear 5 % | from the start | 5.7 min: current creeping low | 7 % |
| bearing drag 0.15 N·m/(rad/s) | at 30 min | at once: current +4.1σ | 49 % (all of the fault) |
| bearing drag 0.05 | at 30 min | 11.4 min: current creeping +1.1σ | 27 % |
| valve throttled to 50 % | at 30 min | at once: flow −9.8σ, ΔP +4.1σ | 50 % (all of the fault) |

No false holds in four healthy hours at random speeds, and every fault caught. The 5 % wear sits at the
twin's 4 % floor and holds only part of the time, as it should. All of this is one skid with a clean
model, so it's easier than a real plant. Its value is that faults come out of the library's physics,
and it's cheap to make many more.

## Next

- More skids: a lobe pump (PD) with slip, a hydraulic unit with a relief valve (the UCI rig's case), a
  conveyor, a fan. More faults: cavitation (NPSH), a clogged suction strainer, supply sags (the DC bus,
  which the ideal inverter here doesn't have).
- Randomise plant sizes and run many seeds, like `../process/pump_sim.py --dataset`, for the
  year-long benches and for the foreman's training data.
