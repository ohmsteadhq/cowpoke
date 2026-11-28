#!/usr/bin/env python3
"""Pump skids simulated in OpenModelica (Modelica Standard Library physics) through Foreman's twins.

CowpokeSkids.mo: a V/Hz inverter drives the library's squirrel-cage induction motor, which turns a
centrifugal pump (Modelica.Fluid, quadratic head curve) into a pipe and a throttle valve. A run varies
the speed profile and the plant: impeller wear, a failing bearing's drag, a valve throttled in.

Runs in two containers (no Python in the OpenModelica image):
  docker run -d --name cp-om -v "$REPO":/src -w /src/bench/foreman/modelica openmodelica/openmodelica:v1.27.1-minimal sleep infinity
  docker exec cp-om sh -c 'echo "installPackage(Modelica, \\"4.0.0\\");" > /tmp/i.mos && omc /tmp/i.mos'
  docker run -d --name cp-batch -v "$REPO":/src -v cowpoke-target:/target ... rust:1.93-bookworm sleep infinity  (cowpoke built)
  python3 skids.py     # on the host: simulate, replay, report → out/report.txt
"""
import csv
import gzip
import json
import os
import random
import shutil
import subprocess

HERE = os.path.dirname(os.path.abspath(__file__))
OUT = os.path.join(HERE, "out")
IN_OM = "/src/bench/foreman/modelica"
COWPOKE = os.environ.get("COWPOKE_BIN", "/target/batch-holds/release/cowpoke")
T0 = 1_767_225_600
HOUR = 3600
TAGS = {"freq_hz": "skid/freq", "current_a": "skid/current", "out_voltage": "skid/out_voltage",
        "discharge_bar": "skid/discharge", "suction_bar": "skid/suction", "flow_m3h": "skid/flow"}
TWINS_YAML = """\
twins:
  - name: P-1
    description: centrifugal pump on a VFD (OpenModelica)
    kind: pump_vfd
    freq: skid/freq
    current: skid/current
    discharge: skid/discharge
    suction: skid/suction
    flow: skid/flow
    out_voltage: skid/out_voltage
    f_base: 50
"""
FAULT_AT = 1800  # into the hour
# What a real transmitter adds: Modelica's values are exact, and an ideal tank's pressure never moves in
# its last digit, which Foreman rightly calls a stuck transmitter. Absolute (pressures, bar) or relative.
NOISE = {"discharge_bar": ("abs", 0.005), "suction_bar": ("abs", 0.005), "current_a": ("rel", 0.004),
         "flow_m3h": ("rel", 0.004), "out_voltage": ("rel", 0.001), "freq_hz": ("abs", 0.0)}


def speed_table(seed, stop=HOUR):
    """45 Hz to start (the skid starts running), then a new speed every 2-6 min, 35-50 Hz."""
    rnd = random.Random(seed)
    rows, t, f = [(0, 45)], 0, 45
    while t < stop:
        t += rnd.uniform(120, 360)
        rows.append((min(t, stop), f))
        f = round(rnd.uniform(35, 50), 1)
        rows.append((min(t, stop) + 0.01, f))
    return "[" + "; ".join(f"{a:.2f}, {b}" for a, b in rows) + "]"


def simulate(name, seed, **plant):
    mods = ", ".join([f"speedTable = {speed_table(seed)}"] + [f"{k} = {v}" for k, v in plant.items()])
    with open(os.path.join(OUT, f"{name}.mo"), "w") as fh:
        fh.write(f"model {name}\n  extends CowpokeSkids.CentrifugalSkid({mods});\nend {name};\n")
    with open(os.path.join(OUT, f"{name}.mos"), "w") as fh:
        fh.write(f'loadModel(Modelica, {{"4.1.0"}}); loadFile("CowpokeSkids.mo"); loadFile("out/{name}.mo");\n'
                 f'r := simulate({name}, stopTime={HOUR}, numberOfIntervals={HOUR * 10}, outputFormat="csv", '
                 f'variableFilter="{"|".join(TAGS)}", fileNamePrefix="out/{name}"); getErrorString();\n'
                 'print(r.messages);\n')
    res = subprocess.run(["docker", "exec", "cp-om", "omc", f"out/{name}.mos"], capture_output=True, text=True)
    if "finished successfully" not in res.stdout:
        raise SystemExit(f"{name}: simulation failed\n{res.stdout[-2000:]}")


def convert(name, start, seed):
    """OpenModelica's result CSV → a Cowpoke replay CSV at 10 Hz, starting at `start` (Unix s), with
    transmitter noise."""
    rnd = random.Random(seed)
    src = os.path.join(OUT, f"{name}_res.csv")
    dst = os.path.join(OUT, f"{name}.csv.gz")
    with open(src) as fh, gzip.open(dst, "wt") as out:
        r = csv.DictReader(fh)
        out.write("t," + ",".join(TAGS.values()) + "\n")
        last = None
        for row in r:
            t = float(row["time"])
            if t == last:
                continue  # events repeat a time stamp
            last = t
            vals = []
            for k in TAGS:
                v = float(row[k])
                kind, sd = NOISE[k]
                vals.append(v + rnd.gauss(0, sd) * (abs(v) if kind == "rel" else 1))
            out.write(f"{start + t:.1f}," + ",".join(f"{v:.4f}" for v in vals) + "\n")
    return dst


def replay(data, path):
    rel = os.path.relpath(path, HERE)
    res = subprocess.run(["docker", "exec", "-e", f"COWPOKE_DATA={IN_OM}/{os.path.relpath(data, HERE)}", "-e", "COWPOKE_LOG=warn",
                          "-w", IN_OM, "cp-batch", COWPOKE, "twins", "replay", rel], capture_output=True, text=True, check=True)
    return json.loads(res.stdout)[0]["twins"]["P-1"]


def main():
    os.makedirs(OUT, exist_ok=True)
    lines = []
    train = os.path.join(OUT, "train")
    shutil.rmtree(train, ignore_errors=True)
    os.makedirs(train)
    with open(os.path.join(train, "twins.yaml"), "w") as fh:
        fh.write(TWINS_YAML)
    for h in range(3):
        name = f"healthy{h}"
        simulate(name, seed=h)
        tw = replay(train, convert(name, T0 + h * HOUR, seed=h))
        lines.append(f"{name}: learned {tw['learned']} s, holding {tw['holding']} of {tw['steady']} steady ticks, "
                     f"retrained {[r['model'] + ': ' + ', '.join(r['inputs']) for r in tw.get('retrained', [])]}")
    trained = json.load(open(os.path.join(train, "twins.json")))
    lines.append("models after 3 h: " + ", ".join(f"{k} rmse {v['mse'] ** 0.5:.3f}" for k, v in trained["P-1"]["models"].items() if v.get("mse")))
    lines += ["", f"each run: 1 h from the trained twin, a new speed profile, the fault from minute {FAULT_AT // 60}", ""]
    runs = [
        ("control", {}),
        ("wear10", {"wear": 0.10}),
        ("wear5", {"wear": 0.05}),
        ("bearing", {"drag": 0.15, "tFault": FAULT_AT}),
        ("bearing_mild", {"drag": 0.05, "tFault": FAULT_AT}),
        ("throttled", {"valveOpen": 0.5, "tFault": FAULT_AT}),
    ]
    for i, (name, plant) in enumerate(runs):
        data = os.path.join(OUT, f"run-{name}")
        shutil.rmtree(data, ignore_errors=True)
        shutil.copytree(train, data)
        simulate(name, seed=100 + i, **plant)
        start = T0 + 3 * HOUR
        tw = replay(data, convert(name, start, seed=100 + i))
        onset = 0 if "wear" in name else (FAULT_AT if plant else None)
        eps = tw["episodes"]
        first = next((e for e in eps if onset is not None and e["to"] - start >= onset), None)
        before = [e for e in eps if onset is None or e["to"] - start < onset]
        caught = f"held {(first['from'] - start - onset) / 60:+.1f} min after it began: {first['why']}" if first else "not caught"
        lines.append(f"{name:13} {json.dumps(plant):40} holding {tw['holding'] / max(tw['steady'], 1):5.1%} of steady ticks; "
                     + (caught if onset is not None else f"{len(eps)} hold episodes") + (f"; {len(before)} holds before the fault" if onset else ""))
        for e in eps[:4]:
            lines.append(f"    {(e['from'] - start) / 60:5.1f}-{(e['to'] - start) / 60:5.1f} min  peak {e['peak_z']}σ  {e['why']}")
    text = "\n".join(lines)
    print(text)
    with open(os.path.join(OUT, "report.txt"), "w") as fh:
        fh.write(text + "\n")


if __name__ == "__main__":
    main()
