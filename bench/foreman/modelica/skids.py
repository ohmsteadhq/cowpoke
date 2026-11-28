#!/usr/bin/env python3
"""Pump skids simulated in OpenModelica (Modelica Standard Library physics) through Foreman's twins.

CowpokeSkids.mo has three skids, each a V/Hz inverter and the library's squirrel-cage induction motor:
  CentrifugalSkid  a centrifugal pump into a pipe and a throttle valve (impeller wear, bearing drag, throttling)
  LobeSkid         a lobe pump through a 4:1 gearbox, pushing through a pipe, a heat exchanger and a valve
                   (lobe wear = more slip, a blockage downstream)
  HydraulicUnit    a gear pump at fixed speed, a relief valve at ~186 bar and a load valve stepping every
                   minute, like the UCI rig (internal leakage = more slip). Two twins: one with the flow
                   meter at the pump, one with it behind the relief valve's tee, where the UCI rig has it.

Runs in two containers (no Python in the OpenModelica image):
  docker run -d --name cp-om -v "$REPO":/src -w /src/bench/foreman/modelica openmodelica/openmodelica:v1.27.1-minimal sleep infinity
  docker exec cp-om sh -c 'echo "installPackage(Modelica, \\"4.0.0\\");" > /tmp/i.mos && omc /tmp/i.mos'
  docker run -d --name cp-batch -v "$REPO":/src -v cowpoke-target:/target ... rust:1.93-bookworm sleep infinity  (cowpoke built)
  python3 skids.py [skid ...]    # on the host: simulate, replay, report → out/report.txt
"""
import csv
import gzip
import json
import os
import random
import shutil
import subprocess
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
OUT = os.path.join(HERE, "out")
IN_OM = "/src/bench/foreman/modelica"
COWPOKE = os.environ.get("COWPOKE_BIN", "/target/batch-holds/release/cowpoke")
T0 = 1_767_225_600
HOUR = 3600
FAULT_AT = 1800  # into the hour, for faults that start mid-run
TRAIN_HOURS = 3

# Modelica's values are exact, and an ideal tank's pressure never moves in its last digit, which Foreman
# rightly calls a stuck transmitter: each signal gets a real transmitter's noise, absolute or relative.
SKIDS = {
    "centrifugal": {
        "model": "CentrifugalSkid",
        "speed": "random",
        "signals": {"freq_hz": ("skid/freq", "abs", 0.0), "current_a": ("skid/current", "rel", 0.004),
                    "out_voltage": ("skid/out_voltage", "rel", 0.001), "dc_bus": ("skid/dc_bus", "rel", 0.001), "discharge_bar": ("skid/discharge", "abs", 0.005),
                    "suction_bar": ("skid/suction", "abs", 0.005), "flow_m3h": ("skid/flow", "rel", 0.004)},
        "twins": """\
twins:
  - {name: P-1, description: centrifugal pump on a VFD, kind: pump_vfd, freq: skid/freq, current: skid/current,
     discharge: skid/discharge, suction: skid/suction, flow: skid/flow, out_voltage: skid/out_voltage, dc_bus: skid/dc_bus, f_base: 50}
""",
        "runs": [
            ("control", {}, None),
            ("wear10", {"wear": 0.10}, 0),
            ("wear5", {"wear": 0.05}, 0),
            ("bearing", {"drag": 0.15, "tFault": FAULT_AT}, FAULT_AT),
            ("bearing_mild", {"drag": 0.05, "tFault": FAULT_AT}, FAULT_AT),
            ("throttled", {"valveOpen": 0.5, "tFault": FAULT_AT}, FAULT_AT),
            ("tank_drawdown", {"suctionDrop": 0.75, "tFault": FAULT_AT}, FAULT_AT),
            ("strainer_clog", {"strainerClog": 12, "tFault": FAULT_AT}, FAULT_AT),
            ("sag_short", {"sagDepth": 0.25, "sagLength": 0.5, "tSag": FAULT_AT}, FAULT_AT),
            ("sag_long", {"sagDepth": 0.15, "sagLength": 20, "tSag": FAULT_AT}, FAULT_AT),
        ],
    },
    "lobe": {
        "model": "LobeSkid",
        "speed": "random",
        "signals": {"freq_hz": ("lobe/freq", "abs", 0.0), "current_a": ("lobe/current", "rel", 0.004),
                    "out_voltage": ("lobe/out_voltage", "rel", 0.001), "dc_bus": ("lobe/dc_bus", "rel", 0.001), "discharge_bar": ("lobe/discharge", "abs", 0.005),
                    "suction_bar": ("lobe/suction", "abs", 0.005), "flow_m3h": ("lobe/flow", "rel", 0.004)},
        "twins": """\
twins:
  - {name: P-2, description: lobe pump on a VFD, kind: pump_pd_vfd, freq: lobe/freq, current: lobe/current,
     discharge: lobe/discharge, suction: lobe/suction, flow: lobe/flow, out_voltage: lobe/out_voltage, dc_bus: lobe/dc_bus, f_base: 50}
""",
        "runs": [
            ("control", {}, None),
            ("lobes_worn", {"lobeWear": 2.5}, 0),
            ("lobes_wearing", {"lobeWear": 1.5}, 0),
            ("blockage", {"valveOpen": 0.6, "tFault": FAULT_AT}, FAULT_AT),
            ("sag_short", {"sagDepth": 0.25, "sagLength": 0.5, "tSag": FAULT_AT}, FAULT_AT),
        ],
    },
    "hydraulic": {
        "model": "HydraulicUnit",
        "speed": "fixed",
        "signals": {"freq_hz": ("hpu/freq", "abs", 0.0), "current_a": ("hpu/current", "rel", 0.004),
                    "out_voltage": ("hpu/out_voltage", "rel", 0.001), "dc_bus": ("hpu/dc_bus", "rel", 0.001), "discharge_bar": ("hpu/discharge", "abs", 0.3),
                    "flow_pump_lmin": ("hpu/flow_pump", "rel", 0.004), "flow_load_lmin": ("hpu/flow_load", "abs", 0.03)},
        "twins": """\
twins:
  - {name: HPU-pump-meter, description: gear pump with the flow meter at its outlet, kind: drive_load, freq: hpu/freq,
     current: hpu/current, discharge: hpu/discharge, flow: hpu/flow_pump, out_voltage: hpu/out_voltage, dc_bus: hpu/dc_bus, inputs: [hpu/discharge], f_base: 50}
  - {name: HPU-load-meter, description: gear pump with the flow meter behind the relief tee, kind: drive_load, freq: hpu/freq,
     current: hpu/current, discharge: hpu/discharge, flow: hpu/flow_load, out_voltage: hpu/out_voltage, dc_bus: hpu/dc_bus, inputs: [hpu/discharge], f_base: 50}
""",
        "runs": [
            ("control", {}, None),
            ("leak_severe", {"leakage": 3}, 0),
            ("leak_weak", {"leakage": 2}, 0),
            ("sag_short", {"sagDepth": 0.25, "sagLength": 0.5, "tSag": FAULT_AT}, FAULT_AT),
        ],
    },
}


def speed_table(skid, seed, stop=HOUR):
    """45 Hz to start (the skid starts running), then a new speed every 2-6 min, 35-50 Hz; or 50 Hz throughout."""
    if SKIDS[skid]["speed"] == "fixed":
        return f"[0, 50; {stop + 1}, 50]"
    rnd = random.Random(seed)
    rows, t, f = [(0, 45)], 0, 45
    while t < stop:
        t += rnd.uniform(120, 360)
        rows.append((min(t, stop), f))
        f = round(rnd.uniform(35, 50), 1)
        rows.append((min(t, stop) + 0.01, f))
    return "[" + "; ".join(f"{a:.2f}, {b}" for a, b in rows) + "]"


def simulate(skid, name, seed, **plant):
    cfg = SKIDS[skid]
    mods = ", ".join([f"speedTable = {speed_table(skid, seed)}"] + [f"{k} = {v}" for k, v in plant.items()])
    with open(os.path.join(OUT, f"{name}.mo"), "w") as fh:
        fh.write(f"model {name}\n  extends CowpokeSkids.{cfg['model']}({mods});\nend {name};\n")
    with open(os.path.join(OUT, f"{name}.mos"), "w") as fh:
        fh.write(f'loadModel(Modelica, {{"4.1.0"}}); loadFile("CowpokeSkids.mo"); loadFile("out/{name}.mo");\n'
                 f'r := simulate({name}, stopTime={HOUR}, numberOfIntervals={HOUR * 10}, outputFormat="csv", '
                 f'variableFilter="{"|".join(cfg["signals"])}", fileNamePrefix="out/{name}"); getErrorString();\n'
                 'print(r.messages);\n')
    res = subprocess.run(["docker", "exec", "cp-om", "omc", f"out/{name}.mos"], capture_output=True, text=True)
    if "finished successfully" not in res.stdout:
        raise SystemExit(f"{name}: simulation failed\n{res.stdout[-2000:]}")


def convert(skid, name, start, seed):
    """OpenModelica's result CSV → a Cowpoke replay CSV at 10 Hz from `start` (Unix s), with transmitter noise."""
    sig = SKIDS[skid]["signals"]
    rnd = random.Random(seed)
    dst = os.path.join(OUT, f"{name}.csv.gz")
    with open(os.path.join(OUT, f"{name}_res.csv")) as fh, gzip.open(dst, "wt") as out:
        out.write("t," + ",".join(tag for tag, _, _ in sig.values()) + "\n")
        last = None
        for row in csv.DictReader(fh):
            t = float(row["time"])
            if t == last:
                continue  # events repeat a time stamp
            last = t
            vals = []
            for k, (_, kind, sd) in sig.items():
                v = float(row[k])
                vals.append(v + rnd.gauss(0, sd) * (abs(v) if kind == "rel" else 1))
            out.write(f"{start + t:.1f}," + ",".join(f"{v:.4f}" for v in vals) + "\n")
    return dst


def replay(data, path):
    res = subprocess.run(["docker", "exec", "-e", f"COWPOKE_DATA={IN_OM}/{os.path.relpath(data, HERE)}", "-e", "COWPOKE_LOG=warn",
                          "-w", IN_OM, "cp-batch", COWPOKE, "twins", "replay", os.path.relpath(path, HERE)],
                         capture_output=True, text=True, check=True)
    return json.loads(res.stdout)[0]["twins"]


def bench(skid):
    cfg = SKIDS[skid]
    lines = [f"== {skid} ({cfg['model']})"]
    train = os.path.join(OUT, f"{skid}-train")
    shutil.rmtree(train, ignore_errors=True)
    os.makedirs(train)
    with open(os.path.join(train, "twins.yaml"), "w") as fh:
        fh.write(cfg["twins"])
    for h in range(TRAIN_HOURS):
        name = f"{skid}_healthy{h}"
        simulate(skid, name, seed=h)
        for tname, tw in replay(train, convert(skid, name, T0 + h * HOUR, seed=h)).items():
            lines.append(f"{name} {tname}: learned {tw['learned']} s, holding {tw['holding']} of {tw['steady']} steady ticks, "
                         f"retrained {[r['model'] + ': ' + ', '.join(r['inputs']) for r in tw.get('retrained', [])]}")
    for tname, t in json.load(open(os.path.join(train, "twins.json"))).items():
        lines.append(f"{tname} after {TRAIN_HOURS} h: " + ", ".join(f"{k} rmse {v['mse'] ** 0.5:.3f}" for k, v in t["models"].items() if v.get("mse")))
    lines += ["", f"each run: 1 h from the trained twins, a new speed profile; '+30 min' faults start at minute {FAULT_AT // 60}", ""]
    for i, (name, plant, onset) in enumerate(cfg["runs"]):
        run = f"{skid}_{name}"
        data = os.path.join(OUT, f"{skid}-run-{name}")
        shutil.rmtree(data, ignore_errors=True)
        shutil.copytree(train, data)
        simulate(skid, run, seed=100 + i, **plant)
        start = T0 + TRAIN_HOURS * HOUR
        for tname, tw in replay(data, convert(skid, run, start, seed=100 + i)).items():
            eps = tw["episodes"]
            share = tw["holding"] / max(tw["steady"], 1)
            if onset is None:
                verdict = f"{len(eps)} hold episodes"
            else:
                first = next((e for e in eps if e["to"] - start >= onset), None)
                before = sum(1 for e in eps if e["to"] - start < onset)
                verdict = (f"held {(max(first['from'] - start, onset) - onset) / 60:.1f} min after it began: {first['why']}" if first else "not caught") \
                    + (f"; {before} holds before it" if onset else "")
            blips = [b for b in tw.get("blips", []) if onset is not None and b["t"] - start >= onset]
            if blips:
                verdict += f"; {len(blips)} blip(s), first {(blips[0]['t'] - start - onset):.1f} s in: {blips[0]['model']} {blips[0]['z']:+}σ"
            lines.append(f"  {name:14} {tname:15} {json.dumps(plant):34} held {share:5.1%}; {verdict}")
    return lines


def main():
    os.makedirs(OUT, exist_ok=True)
    lines = []
    for skid in sys.argv[1:] or list(SKIDS):
        got = bench(skid)
        print("\n".join(got) + "\n", flush=True)
        lines += got + [""]
    with open(os.path.join(OUT, "report.txt"), "w") as fh:
        fh.write("\n".join(lines) + "\n")


if __name__ == "__main__":
    main()
