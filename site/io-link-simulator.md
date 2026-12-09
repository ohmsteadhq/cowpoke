---
title: IO-Link master simulator (ifm IoT Core) in Docker | Cowpoke
description: Simulate an ifm IO-Link master's IoT Core JSON API in Docker: process data in and out, device info and getdatamulti, with sensor values that move. Free.
slug: io-link-simulator
---

# IO-Link master simulator: an ifm IoT Core master in Docker

Cowpoke simulates an ifm IO-Link master's IoT Core JSON API in Docker, with sensors on its ports whose values move. Your gateway, Node-RED flow, edge app or script reads process data and device info from it exactly as it would from an AL13xx-style master, before the master and sensors are on the bench.

Define the master and its devices as a service:

```yaml
services:
  - id: iolink-sim
    kind: iolink
    mode: server
    settings:
      port: 8081
      ports: 8
      devices:
        - { port: 1, product_name: TV7105, vendor_id: 310, device_id: 1076, pdin_bytes: 4 }
        - { port: 2, product_name: Signal lamp, vendor_id: 310, device_id: 2001, pdout_bytes: 1 }
    tags:
      - { name: temperature, datatype: int16, port: 1, pd: in, bit_offset: 16, bit_length: 16, scale: 0.1, units: "°C", simulate: { kind: sine, min: 19, max: 25, period_ms: 90000 } }
      - { name: out1, datatype: bool, port: 1, pd: in, bit_offset: 0 }
      - { name: lamp_green, datatype: bool, port: 2, pd: out, bit_offset: 0 }
```

Run the container with the master's port published:

```
docker run -d -p 8080:8080 -p 8081:8081 -e COWPOKE_ADMIN_PASSWORD=change-me ohmsteadhq/cowpoke
```

Read port 1's process data the way you would on the real master:

```
curl -s localhost:8081 -d '{"code":"request","cid":1,"adr":"/iolinkmaster/port[1]/iolinkdevice/pdin/getdata"}'
```

## What the simulated master does

- Answers the IoT Core JSON requests for **pdin** and **pdout** on each port, **device info** (product name, vendor and device id) and **getdatamulti** for several reads at once.
- Packs each tag into the process data by **IODD bit offset and length**, counted from the least significant bit of the last byte, so the bytes match what the real sensor sends.
- Scales raw values to engineering units, and moves them on their own (waves, walks, ramps, sequences) or from your Python test in real time.
- Takes writes to **pdout**, so you can check that your code switches an output.

It simulates ifm's IoT Core API; masters from other vendors are on the roadmap.

## And the client side

The same container reads real sensors through a real ifm IoT Core master by IODD bit offset, and writes `pdout`. It records the values in its historian, raises alarms and draws them on dashboards, and it can pass them on over Modbus, OPC UA or MQTT from the same container.

## Why not just wait for the hardware

| | A real master and sensors | Cowpoke |
|---|---|---|
| Available before the parts arrive | No | Yes |
| Values you control (out of range, stuck, noisy) | Hard | From YAML or Python |
| Runs in CI, one fresh master per test | No | Yes |
| Same values also on Modbus, OPC UA, MQTT | Through a gateway | Built in |
| Price | Hardware | Free (MIT) |

More from Cowpoke: [Modbus TCP simulator](/cowpoke/modbus-tcp-simulator/) · [Sparkplug B simulator](/cowpoke/sparkplug-b-simulator/) · [S7 PLC simulator](/cowpoke/s7-plc-simulator/) · [EtherNet/IP simulator](/cowpoke/ethernet-ip-simulator/) · [OPC UA simulator](/cowpoke/opc-ua-simulator/) · [Neuron alternative](/cowpoke/neuron-alternative/).
