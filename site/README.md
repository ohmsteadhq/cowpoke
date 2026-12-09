# Site drafts

Search-landing pages for the Cowpoke site, written against what the binary does today (see the
top-level README). All but the held one are on ohmstead.io/cowpoke/. The image name `ohmsteadhq/cowpoke` is the
Docker Hub listing, synced from `dockerhub.md`.

| Page | Search it targets |
|---|---|
| `modbus-tcp-simulator.md` | modbus tcp simulator docker |
| `opc-ua-simulator.md` | opc ua server simulator free / docker |
| `neuron-alternative.md` | neuron open source alternative, modbus/opc ua to mqtt gateway |
| `s7-plc-simulator.md` | simulate siemens s7 plc without hardware, plcsim alternative |
| `sparkplug-b-simulator.md` | sparkplug b simulator, mqtt edge node simulator docker |
| `io-link-simulator.md` | io-link master simulator, ifm iot core simulator |
| `ethernet-ip-simulator.md` | ethernet/ip simulator, controllogix plc simulator. **Held**: needs Forward Open support first (see the note in the file) |
| `dockerhub.md` | the Docker Hub overview for `ohmsteadhq/cowpoke` |

The hub page, ohmstead.io/cowpoke/, has no draft here: it is written directly in
`ohmstead-site/src/pages/cowpoke/index.astro`. The pages above are converted into
`ohmstead-site/src/pages/cowpoke/*.astro`; keep the pairs in step when editing.
