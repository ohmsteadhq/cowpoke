#!/usr/bin/env python3
"""Play a simulated skid run into a running Cowpoke, live: each row of a replay CSV (as `skids.py` writes
them, 10 Hz) goes into a Modbus server's holding registers as float32 (big-endian words), one row
every 100 ms. Cowpoke's own Modbus client polls them back as tags, as a SCADA would read a real skid,
and the twin on those tags learns and holds live.

  python3 feed.py out/centrifugal_throttled.csv.gz --from-min 27 [--host 127.0.0.1 --port 5030 --speed 1]

Columns after `t` go to registers 0, 2, 4, ... in file order. No dependencies (raw Modbus TCP).
"""
import argparse
import csv
import gzip
import socket
import struct
import time


def write_registers(sock, tid, start, words, unit=1):
    pdu = struct.pack(">BHHB", 0x10, start, len(words), len(words) * 2) + b"".join(struct.pack(">H", w) for w in words)
    sock.sendall(struct.pack(">HHHB", tid & 0xFFFF, 0, len(pdu) + 1, unit) + pdu)
    head = sock.recv(7)
    if len(head) < 7:
        raise ConnectionError("the Modbus server closed the connection")
    body = sock.recv(struct.unpack(">H", head[4:6])[0] - 1)
    if body[0] & 0x80:
        raise RuntimeError(f"Modbus exception {body[1]}")


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("file")
    ap.add_argument("--host", default="127.0.0.1")
    ap.add_argument("--port", type=int, default=5030)
    ap.add_argument("--from-min", type=float, default=0, help="start this far into the run")
    ap.add_argument("--speed", type=float, default=1, help="1 = real time")
    a = ap.parse_args()
    rows = csv.reader(gzip.open(a.file, "rt") if a.file.endswith(".gz") else open(a.file))
    cols = next(rows)[1:]
    print(f"feeding {a.file} from minute {a.from_min}: {', '.join(f'{c} → {2 * i}' for i, c in enumerate(cols))}", flush=True)
    sock = socket.create_connection((a.host, a.port))
    t0 = None
    start = time.monotonic()
    for n, row in enumerate(rows):
        t = float(row[0])
        if t0 is None:
            t0 = t
        el = t - t0
        if el < a.from_min * 60:
            continue
        due = start + (el - a.from_min * 60) / a.speed
        time.sleep(max(0.0, due - time.monotonic()))
        words = []
        for v in row[1:]:
            hi, lo = struct.unpack(">HH", struct.pack(">f", float(v)))
            words += [hi, lo]
        write_registers(sock, n, 0, words)
        if n % 600 == 0:
            print(f"minute {el / 60:5.1f}: " + ", ".join(f"{c}={float(v):.2f}" for c, v in zip(cols, row[1:])), flush=True)
    print("done", flush=True)


if __name__ == "__main__":
    main()
