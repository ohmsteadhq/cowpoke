---
title: Sparkplug B edge node simulator and MQTT broker in Docker | Cowpoke
description: Simulate a Sparkplug B edge node with its own MQTT broker in Docker: NBIRTH, DBIRTH, data by alias, NDEATH and NCMD writes. Free and open source.
slug: sparkplug-b-simulator
---

# Sparkplug B simulator: an edge node and broker in Docker

Cowpoke simulates a Sparkplug B edge node, and the MQTT broker it publishes to, in one Docker container. Your Ignition MQTT Engine, historian, UNS or any Sparkplug host connects to the broker and sees a node come online with its metrics, values that change, and a clean death when it stops.

It is for testing the host side before the real edge devices exist: tag paths in Ignition, alias handling, rebirths, what your dashboards do when a node dies. You don't need a separate broker, a Python script hand-building protobufs, or a gateway in the lab.

Define the node as a service:

```yaml
services:
  - id: line1
    kind: mqtt
    mode: server
    settings:
      port: 1883
      prefix: plant/line1
      sparkplug: { group_id: Plant, edge_node: Line1, device: Tank1 }
    tags:
      - { name: level, datatype: float64, metric: Tank/Level, simulate: { kind: sine, min: 30, max: 70, period_ms: 60000 } }
      - { name: pump_run, datatype: bool, metric: Pump/Run }
      - { name: recipe, datatype: string, initial: "IPA-70", writable: false }
```

Run the container with the MQTT port published:

```
docker run -d -p 8080:8080 -p 1883:1883 -e COWPOKE_ADMIN_PASSWORD=change-me ohmsteadhq/cowpoke
```

Point your Sparkplug host at port 1883. The node publishes its births when it starts and again whenever a host asks for a rebirth, which Ignition does when it connects; values follow on `spBv1.0/Plant/DDATA/Line1/Tank1`.

## What the simulated edge node does

- Publishes **NBIRTH** and **DBIRTH** with every metric, its datatype and an alias, then **NDATA/DDATA** on change by alias.
- Publishes **NDEATH** when it stops, and sets it as its MQTT will so an outside broker announces the death too.
- Takes writes and **rebirth** requests through **NCMD/DCMD**.
- Publishes to its own built-in broker and, optionally, to an outside one (`sparkplug.broker`) such as Mosquitto, EMQX or HiveMQ.
- Also publishes every value as plain MQTT on `<prefix>/<tag>` (retained), and takes writes on `<topic>/set`, for clients that don't speak Sparkplug.
- Other clients publish and subscribe to anything else, as with any broker.

Sparkplug datasets and templates, primary-host STATE awareness, MQTT 5 and TLS on the built-in broker are on the roadmap.

## And the host side

In client mode the same container is a Sparkplug host: it reads an edge node's or device's metrics from births and data (aliases included), marks tags bad on death, asks for a rebirth and writes through NCMD/DCMD. It also subscribes to plain MQTT topics and picks values out of JSON payloads with JSON pointers. Everything it reads goes into the historian, alarms and dashboards.

## Simulators and Cowpoke side by side

| | A script or a single-protocol simulator | Cowpoke |
|---|---|---|
| Sparkplug B births, data by alias, death, NCMD/DCMD | Write it yourself | Built in |
| MQTT broker included | No | Yes |
| Values that move on their own, or from Python in real time | Write it yourself | Built in |
| Same tags also on Modbus, OPC UA, EtherNet/IP, S7 | No | Yes |
| Price | | Free (MIT) |

More from Cowpoke: [OPC UA simulator](/cowpoke/opc-ua-simulator/) · [Modbus TCP simulator](/cowpoke/modbus-tcp-simulator/) · [EtherNet/IP simulator](/cowpoke/ethernet-ip-simulator/) · [S7 PLC simulator](/cowpoke/s7-plc-simulator/) · [IO-Link simulator](/cowpoke/io-link-simulator/) · [Neuron alternative](/cowpoke/neuron-alternative/).
