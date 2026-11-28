# A real hydraulic rig through Foreman's twins

Real data rather than a simulator: ZeMA's hydraulic test rig ([UCI "Condition monitoring of hydraulic
systems"](https://archive.ics.uci.edu/dataset/447), CC BY 4.0; Helwig, Pignanelli and Schütze, I2MTC
2015, doi:10.1109/I2MTC.2015.7151267). The rig repeats one 60 s load cycle (a pressure staircase,
146–191 bar) 2,205 times, about 37 h in order, while four components are degraded in steps:

| Component | Levels (first is nominal) |
|---|---|
| Cooler | 100 %, 20 %, 3 % (close to total failure) |
| Switching valve | 100 %, 90 %, 80 %, 73 % (close to total failure) |
| Main pump, internal leakage | none, weak, severe |
| Accumulator gas pressure | 130, 115, 100, 90 bar |

It's a factorial experiment, not a machine wearing out: the conditions change every 10 cycles. The run
starts with the cooler at 3 %, and only 20 cycles have every component nominal.

```bash
python3 hydraulic.py fetch    # out/raw/: the UCI zip (77 MB), unpacked (git-ignored)
python3 hydraulic.py run      # 10 Hz Cowpoke CSVs, replayed in 7 parts of 5.25 h, then scored → out/report.txt
```

**The twin.** The main pump runs on a fixed-speed motor, and the data has its power (EPS1), not its
current or speed. The twin gets a constant 50 Hz and a current worked out from the power (400 V,
cos φ 0.85). It is a `drive_load` twin modelling current² against the pump's outlet pressure (PS1) and
the oil temperature (TS1), the two things that set the motor's load. Flow (FS1) is context only: a
leaking pump moves it, so as an input it would explain the fault away. Foreman retrains after each
part, as it would nightly.

## What happened (2026-11-28, commit 80f226c)

- **Warm-up:** 24 cycles, under cooler 3 %. The rig's own pressure staircase is in every cycle, so the
  operating points stopped widening fast. Retrains settled on PS1, PS1² and TS1 (error 0.02–0.09 A on a
  ~4.2 A motor).
- **One hold in 37 h** (pump severe leakage with the accumulator at 90 bar, +4.0σ for under a minute).
  The cooler going from 3 % to 20 % to 100 % moved the oil temperature from ~57 °C to ~35 °C without a
  single false hold.
- **None of the four faults was caught.** That isn't a gate set too loose. It's physics: with pressure
  and temperature known, the faults barely move the motor's current. Fitted offline on the nominal
  cycles (valve 100 %, no leakage, accumulator 130 bar), the mean residual by level is:

| Fault | Current at the same pressure and temperature | Against the 4 % floor |
|---|---|---|
| Pump leakage, weak / severe | +0.027 / +0.056 A (+0.6 / +1.3 %) | 0.16 / 0.33σ |
| Valve lag, down to 73 % | within ±0.003 A of nominal | none |
| Accumulator, down to 90 bar | within ±0.013 A of nominal | none |

  Leakage does show, just not in current: the pump's **flow drops 12 %** at weak leakage (6.54 →
  5.79 l/min) and 14 % at severe, at the same pressure. A positive-displacement pump's flow should
  follow its speed, so a model of flow against speed and pressure (volumetric efficiency) would catch
  it. No twin kind models flow yet.

## What this taught

- **A clean negative is worth having.** On real data with large swings in load and oil temperature, the
  twin held once in 37 h, and that once was on a real fault.
- **Motor current can't see everything.** A leaking pump, a lagging valve and a flat accumulator change
  the hydraulics, not the motor's torque. A pump twin that also models flow would catch leakage; valve
  and accumulator faults would need the pressure *dynamics* (how fast PS1 steps), which the twin
  doesn't look at.
