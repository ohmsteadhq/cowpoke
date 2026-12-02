# A buttercream plant, learned one day at a time

The whole loop on a real plant drawing: Ohmstead → Cowpoke tags → Foreman's twins learning from
production days, retraining their regressions every night, flagging faults.

1. **Ohmstead.** A large real project (a buttercream frosting plant: 255 components, 900 wires, a
   268-item P&ID, six areas) is loaded into Ohmstead. `export_io_points` gives its PLC I/O;
   `export_twins` gives every motor on a drive (22), what each turns, the instruments on a pump's
   piping and the transmitters nearby. Eight direct-on-line motors are skipped with the reason.
2. **Cowpoke config** (`config`): the services and tags a site would have. Drive data for areas 100–300
   comes through the PLC with legacy names (`VFD_301_OutFreq`, decoys like `VFD_301_FreqCmd`); areas
   400–600 drives are their own Modbus services (`vfd-401/OutputFreq`); area 400's instruments keep old
   PLC names (`Skid4.PT401_PV`). The line's recipe number is a PLC tag (`Line_RecipeNo`).
3. **Matching** (`match`): `cowpoke twins match` and `apply`. All 22 twins, all 122 roles (the recipe
   tag is found by name and offered to every twin), no hand edits.
4. **Production days** (`day`, `train`): batches in the premix every hour, a continuous line
   06:00–22:00 (timing pump, scraped-surface heater and cooler, aerator, filler feed pump, four
   conveyors), CIP at night, utilities around the clock, Sundays off. 2 s samples, 24 h a day, 126
   columns named as in Cowpoke.
5. **Training** (`train`): each day is replayed through Foreman's twins (`cowpoke twins replay`), which
   carry what they learned into the next day and retrain their regressions every night. The report
   compares what they flagged with the answer key (`EVENTS`), which they never see.

```bash
# the Ohmstead exports go in out/ (git-ignored: the drawing is a real project used as test data)
python3 buttercream.py config
python3 buttercream.py match
python3 buttercream.py train --days 28     # ~8 min; writes out/train-report.txt, out/timeline.png
```

## What happened in 28 days (seed 0)

The days are 2 s samples; live twins tick every 100 ms whatever the polling rate, and their warm-up,
steadiness window, learning rate, trend and roughness all count ticks. `cowpoke twins replay` holds each
row until the next on that clock (20 ticks a row here), so this is what the twins would do live. Until
2026-11-28 it ticked once per row instead: one learned sample per 20 s of data, a 10-minute warm-up that
took ~3.3 h of running, and a "60 s" trend that was 20 min long. The right-hand column is that run, from
the same exports (it matches what this page used to say).

- **Warm-up:** all 22 twins past warm-up on day 0 (was 16, and 22 by day 8). A warm-up runs until the
  operating points (speed and every input) have stopped widening, so the two batch machines learned a
  whole charge first: the scraper agitator 28 min, the high-shear mixer 42 min. Each warm-up ends with a
  retrain. The scraper took the batch weight and temperature, plus temperature² (error 1.64 → 0.22 A).
  The mixer took the batch temperature × speed², temperature² and temperature (0.45 → 0.13 A).
- **Night 1, Foreman retrained 3 more twins** from nearby transmitters: the aerator from the product's
  density × speed (error 0.44 → 0.11 A), the cooler from its outlet temperature (0.41 → 0.20 A), and
  the heater from its outlet temperature × speed² (0.16 → 0.10 A).

| Event (answer key) | Days | Live timing | Was (one tick per 2 s row) |
|---|---|---|---|
| Supply sag, 0.4 s | 6 | held on 14 drives (DC bus −81σ), one `supply` event: the sag fills a 2 s row, so the twins see 2 s of it | a −81σ DC bus blip on 13 drives |
| Chocolate recipe (normal) | 9–11 | blips only on days 9 and 11. P-301 held late on day 10. Recipe 2 was learned over a whole batch, and Foreman kept AG-201's own model for it (3.6 A → 0.16 A), and the scraper's and the line machines' too | no holds; AG-201 kept its own model (3.3 A → 0.37 A) |
| Cooler freeze-up, worse each day | 15–18 | HX-302 caught every day: 496 min in, then 365 min, then at once | 520 min in, then at once |
| Glycol fixed (normal) | 20 | HX-302 held while it re-learned | same |
| Timing pump lobe wear | 16–24 | P-301 caught every day: 52–65 min in on days 16–18, 2 min on day 20 and 29 on day 21 (its flow model: the worn lobes slip, so less flow at the same speed), at once from day 22 | ~70 min in on days 16–17, then at once |
| Lobes replaced (normal) | 25 | P-301 held while it re-learned | same |
| Filler nozzle blockage, 40 min | 18 | P-401 at 37σ at once; the drive then tripped | same |
| Mixer bearing, worse each day | 22–27 | blips on day 22. Held from day 23: 175 min in, 647 min on day 24, then 41 and 37 min | held from day 24 |
| Conveyor jam | 25 | CV-412 at 9σ a minute in, before the drive tripped | at 20σ a minute in |
| Air in the glycol loop | 26 | P-602 within a minute | within 25 min |
| Thick batch slug (travels down the line) | 4 | P-301, HX-301, HX-302, AE-401, P-401 within 2 min: one event that started at P-301 | P-301 then the line over 18 min: one event that started at P-301 |
| Thick batch slug, on a day P-301 already holds for lobe wear | 23 | P-301 → HX-301 → HX-302 → AE-401 → P-401 within 2 min: one event, "too close to tell where it started" | HX-301, HX-302, P-401 within 12 s: one event, "too close to tell where it started" |

**31 holds in 28 days matched no event (was 4 at one tick per row): P-301 (15), HX-302 (11), P-401 (2),
AG-201, SC-101 and CV-412 (1 each).** P-301's timing pump now has a flow model too (FT-301 against speed
and ΔP). It caught the lobe wear sooner on days 20 and 21, and P-301 had 5 fewer holds that matched
nothing (36 in all before it). The first live-clock run had 1,239. The scraper agitator AG-202
(998) and the high-shear mixer AG-201 (206) held on every batch. Their load follows the batch: the
weight climbs from ~300 to 1,500 kg over each charge. A 10-minute warm-up covered part of one charge,
and the full batch then read ~4.6σ high. A twin learns nothing while it holds, and the nightly retrain
only sees what was learned, so it never got out. Two changes fixed it:

- **A warm-up spans the machine's range.** It ends after `warmup_s` learned *and* once speed and every
  input have stopped widening for half that long, capped at 12 warm-ups. A range widens when it grows
  by a tenth or 1 %, so noise doesn't count. Then it retrains, so the batch inputs are in the model
  before anything is judged against it. Alone this fixed AG-201 (206 → 19) and AG-202 still held 799 times.
- **An input can be squared.** Over a full batch, the best fit from x, x·speed and x·speed² still read
  +2.8σ at minutes 6–9 of each charge and −2σ at 15–18, enough for the 60 s trend gate.
  The product's viscosity curves with its temperature; with temperature² the worst 3-minute stretch is
  0.8σ. AG-202: 799 → 0.

## The plant, not just the machines

Ohmstead exports each twin's `downstream` machines from the P&ID's process lines (through valves, tanks
and off-page connectors). Foreman uses them to group what the twins report (`plant_events`, printed as
`PLANT` lines in the report):

- **Supply:** a DC bus blip on 3+ drives within 2 s. Day 6's sag is one event on 13 drives, not 13.
- **One upset along the line:** holds starting within 15 min on machines up to two apart. It says where
  it started and whether it went down the line or backed up, or, when the holds are under 2 min apart,
  that it can't tell (a strong residual crosses its threshold before a weak one that arrived first).
- **Conditions at start-up aren't chained:** a hold already there within 5 min of a machine starting
  (worn lobes, a frozen cooler) is what that machine started with. Without this rule, lobe wear and the
  freeze-up were grouped just because both showed at 06:00.

## What this taught (and what changed because of it)

- **A noise floor must scale with the motor.** A 0.3 A floor (right for a 40 hp pump) hid a jam that
  tripled a 1 hp conveyor's current. Now: 0.05 A, plus 4 % of the expected value.
- **Inputs must be causes, not other machines' outputs.** Trained on P-401's discharge pressure, the
  aerator's twin raised a false alarm when P-401 tripped. Ohmstead now offers only temperatures,
  weights, densities, levels and analyzers as candidates.
- **A slow fault can slip under the gate.** The bearing crept in a few percent a day and the mixer's
  twin partly learned it; its rising error showed it first. A vibration transmitter would find it weeks
  sooner.
- **Normal changes need context.** Before the recipe tag, the chocolate days held five twins for three
  days, and accepting chocolate as the new normal made vanilla look wrong afterwards. Now each twin keeps
  a model per recipe, and Foreman drops the split where the recipe makes no difference.
- **Short events need fast data.** The 0.4 s sag is one sample at 2 s polling, and a replay holds a
  sample until the next, so the twins see a 2 s sag and hold on it. At 100 ms it would be a blip. The
  drives' own fault logs see more.
- **A batch machine's warm-up must span a batch,** and its model must fit the whole batch, not just
  its average. See the 1,239 holds above (found once the replay ran on the live clock).

## Foreman's own synthetic data (a year, five shares)

*Measured before the replay ran on the live clock (one tick per 2 s row: learning, warm-up and the
trend windows 20× slower than live). Not rerun yet; read the comparisons between shares, not the
absolute numbers.*

`year.py` runs 365 days with ~120 seeded events on top of production (wear, process faults, faulty
sensors, comms dropouts, recipe runs, repairs). With `synthetic:` in `twins.yaml`, once a twin has run
30 days Foreman freezes its models every night and, the next day, mixes samples made from them into what
the twin learns: a real sample's inputs at a speed drawn from the range the twin has run at, what the
models say it should read, and noise as large as the twin's error. The nightly retrain gets the same
share in its fitting rows; its held-out check stays real.

```bash
for s in 0 0.1 0.25 0.5 0.75; do python3 year.py run --out synth-$(python3 -c "print(int($s*100))") --synthetic $s & done; wait
python3 compare_synth.py     # out/synth-compare.txt and .png
```

Three seeds (three different years of events), each run against its own seed's run with none, days
30–364 (`python3 compare_synth.py` pools every `out/synth-<share>[-s<seed>]` it finds):

| Synthetic | Faults caught | Wear vs. none, same events | Holds no event explains, by seed | Retrains that changed a model, by seed | Model error (mean) |
|---|---|---|---|---|---|
| none | 201 of 224 | — | 35, 145, 39 | 27, 23, 7 | 1.000 |
| 10 %¹ | 202 of 223 | +0.0 d (1 sooner, 2 later of 55) | 35, 147, 39 | 28, 12, 9 | 1.000 |
| 25 % | 203 of 225 | −0.2 d (1 sooner, 0 later) | 34, 122, 38 | 22, 11, 6 | 1.003 |
| 50 % | 202 of 224 | −0.2 d (3 sooner, 1 later) | 34, 105, 39 | 18, 9, 6 | 1.016 |
| 75 % | 202 of 224 | −0.0 d (4 sooner, 2 later) | 34, 120, 37 | 10, 11, 5 | 1.026 |

¹ run before the two fixes below.

- **Samples made from a twin's own model teach it nothing new about the machine,** and it shows:
  the catch rate doesn't move at any share. Wear is held a few hours sooner at 25–50 %.
- **It makes Foreman reluctant to change a model.** The made-up rows follow the current inputs, so a
  new input has to beat them too: retrains fall as the share rises. Model error rises a little with
  the share (the made-up samples carry noise as large as the twin's error).
- **Two fixes made high shares safe.** At first 50 % and 75 % raised hundreds of false holds
  (75 %: 341, 204, 148 by seed). The cause was memory: every learned sample ages out a little of
  what came before, so at 75 % a twin remembered a quarter of the real running it should, followed
  whichever recipe was on, and after a recipe run crept into a trend hold it never learned out of.
  Now a made-up sample moves the model without touching its memory (`Rls::nudge`: no forgetting, no
  added certainty), and a change of recipe drops last night's teacher and waits `recipe_days` (3)
  into the new run before making samples again. The wait alone barely helped (75 %: 256, 855, 132);
  the memory fix did. Earlier runs are kept in `out/no-recipe-wait/`, `out/per-recipe-wait/` and
  `out/run-wait/`.
- **Verdict: safe up to 75 % now, but it buys little.** If it's on, 25–50 %; off is fine.
- Seed 2's 145 holds with none are a separate problem: the CIP pump P-501 in months 10–11.
