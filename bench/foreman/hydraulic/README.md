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
python3 hydraulic.py run --flow   # the same, with a flow model on FS1 (below: it holds every cycle)
```

**The twin.** The main pump runs on a fixed-speed motor, and the data has its power (EPS1), not its
current or speed. The twin gets a constant 50 Hz and a current worked out from the power (400 V,
cos φ 0.85). It is a `drive_load` twin modelling current² against the pump's outlet pressure (PS1) and
the oil temperature (TS1), the two things that set the motor's load. Flow (FS1) is never an input: a
leaking pump moves it, so it would explain the fault away. Foreman retrains after each part, as it
would nightly.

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

  Leakage shows in flow more than in current, but not by much. At the same pressure step, flow drops
  3 % at weak leakage and 5 % at severe (7.85 → 7.60 → 7.49 l/min at 140–150 bar). An earlier version
  of this page said 12–14 %; that compared whole-cycle averages, not the same pressure.

## With a flow model (`--flow`)

Pump twins now model flow when they have a flow transmitter: a displacement pump's Q = a + b·speed +
c·ΔP (slip), a centrifugal pump's Q² from speed² and ΔP (its curve). Here the twin got PS1 as its
discharge pressure and FS1 as its flow. **It held 4–5 % of every part, in every condition, healthy or
not** (flow up to +89σ). That's because of where FS1 sits. For ~9 s of each cycle the load valve is
shut at 190 bar, the pump's flow goes over the relief valve, and FS1, behind the load valve, reads 0.
No smooth function of speed and pressure gives 7.7 l/min at 166 bar and 0 at 190, so the twin calls it
a deadheaded pump once a minute. A flow model needs the pump's own flow, before any relief or bypass.
On this rig that meter doesn't exist, so the bench runs without it by default. With a pump-side meter,
leakage at 3–5 % would sit right at the 4 % floor anyway: caught on the trend gate, if at all.

## What this taught

- **A clean negative is worth having.** On real data with large swings in load and oil temperature, the
  twin held once in 37 h, and that once was on a real fault.
- **Motor current can't see everything.** A leaking pump, a lagging valve and a flat accumulator change
  the hydraulics, not the motor's torque. Valve and accumulator faults would need the pressure
  *dynamics* (how fast PS1 steps), which the twin doesn't look at.
- **A flow model is only as good as where the meter is.** On the buttercream plant, P-301's meter carries
  all of the pump's flow, and its flow model caught lobe wear sooner (`../plant/README.md`). Here the
  meter is behind a relief valve, and the flow model held every cycle.
