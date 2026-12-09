---
title: EtherNet/IP Logix PLC simulator in Docker | Cowpoke
description: Simulate a ControlLogix or CompactLogix PLC on the network in Docker: EtherNet/IP Read Tag and Write Tag by name, free, no Studio 5000.
slug: ethernet-ip-simulator
---

<!-- HELD, not on the site (2026-12-08). Checked against Cowpoke 0.2.0: pycomm3 and pylogix fail to connect
("Forward open failed"; pycomm3 also needs get_plc_info), Ignition and Kepware likely open connections the same way (not tested).
Publish once the simulator answers Forward Open (connected messaging) and the PLC-info request, then re-test
with pycomm3 and pylogix and drop the pycomm3/Ignition claims below if any still fail. -->

# EtherNet/IP simulator: a Logix PLC in Docker

Cowpoke simulates an Allen-Bradley ControlLogix or CompactLogix controller on the network, in Docker, with no hardware and no Studio 5000 licence. Your HMI, SCADA, historian or gateway reads and writes its tags by name over EtherNet/IP, the same way it would talk to the real PLC.

It is for testing everything that talks to the PLC: an Ignition or FactoryTalk project, a Kepware or Node-RED gateway, a pycomm3 or libplctag script. Emulate 5380 and FactoryTalk Logix Echo run your ladder logic; Cowpoke **answers like the PLC on the wire**, runs anywhere Docker runs, and costs nothing.

Define the controller as a service:

```yaml
services:
  - id: filler-plc
    kind: eip
    mode: server
    settings: { port: 44818, product_name: Filler PLC }
    tags:
      - { name: tank_level, datatype: float32, cip_tag: Program:Main.Tank_Level, simulate: { kind: walk, min: 20, max: 80, step: 0.5 } }
      - { name: pump_run, datatype: bool, cip_tag: Pump_Run }
      - { name: bottle_count, datatype: int32, cip_tag: Bottle_Count }
      - { name: batch_id, datatype: string, cip_tag: Batch.ID, initial: "B-0001" }
```

Run the container with the EtherNet/IP port published:

```
docker run -d -p 8080:8080 -p 44818:44818 -e COWPOKE_ADMIN_PASSWORD=change-me ohmsteadhq/cowpoke
```

Point your client at the container's address, slot 0 (any slot works), and read `Program:Main.Tank_Level`.

## What the simulated controller does

- Answers **Read Tag** and **Write Tag** by symbolic name, sent directly or routed through **Unconnected Send** to any slot.
- Handles **Multiple Service Packets**, so clients that batch reads get one answer per tag.
- Answers **ListIdentity**, so the controller shows up when a tool browses the network.
- Speaks the Logix types: BOOL, SINT, INT, DINT, LINT, REAL, LREAL and STRING. Tag names match case-insensitively, like Logix.
- Moves values on its own (waves, walks, ramps, sequences), or takes them from your Python test in real time.

It uses unconnected messaging and single elements. Connected (Forward Open) messaging, whole arrays, UDTs other than STRING and tag browsing are on the roadmap.

## And the client side

The same container reads and writes real ControlLogix and CompactLogix tags by name (`Program:Main.Level`, `Tank[3].Temp`), records them in its historian, raises alarms and draws them on dashboards. A passive monitor on a mirror port lists who reads and writes which tags, Forward Opens, mode changes and file transfers.

## Logix emulators and Cowpoke side by side

| | Studio 5000 Logix Emulate / Logix Echo | Cowpoke |
|---|---|---|
| Runs your ladder logic | Yes | No |
| Answers tag reads and writes on the network | On the Windows host | Yes, from any host |
| Needs Studio 5000 and Windows | Yes | No |
| Runs in Docker, scriptable from Python | No | Yes |
| Other protocols in the same box | No | Modbus, OPC UA, S7, MQTT, IO-Link |
| Price | Licensed | Free (MIT) |

More from Cowpoke: [S7 PLC simulator](/cowpoke/s7-plc-simulator/) · [Modbus TCP simulator](/cowpoke/modbus-tcp-simulator/) · [OPC UA simulator](/cowpoke/opc-ua-simulator/).
