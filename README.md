# wyrmwatch-agent

A small agent for the [Wyrmwatch](https://github.com/teddeebare/monitoringDashboard) homelab dashboard. It reads
the hardware of **the machine it is installed on**, tells the dashboard what it found, and then collects only
what you turn on there.

> **Status: pre-alpha.** Nothing reads hardware yet. This repository holds the sensor model, the agent's
> lifecycle and a draft of the protocol. The plan, with the reasons behind it, is
> [docs/AGENT_PLAN.md](https://github.com/teddeebare/monitoringDashboard/blob/dev/docs/AGENT_PLAN.md) in the
> dashboard repository.

## What it is for

Homelabs are not uniform: a rack server with a management controller, a NAS, a few Raspberry Pis, a Windows PC
and a VPS all have different things worth watching. Instead of a fixed set of figures, the agent:

1. **Discovers** every sensor, device and counter the machine has.
2. **Waits.** It reports what it found and does nothing else until you choose, in the dashboard, what to collect.
3. **Collects** what it is told, at the interval it is told, and sends it in batches. It buffers on disk if the
   dashboard is away and sends the backlog afterwards.

It reads one machine and nothing else, makes only outbound connections, and never runs a command the dashboard
sends it. Devices that cannot run an agent (a NAS over SNMP, a UPS card) are read by a separate program,
[wyrmwatch-snmpagent](https://github.com/teddeebare/wyrmwatch-snmpagent).

Written in Rust: one static file per platform, no runtime, a few megabytes of memory.

## Layout

| Path | What |
|---|---|
| `crates/core` | `wyrmwatch-core`: the sensor model and the agent lifecycle, shared with the poller. No hardware code. |
| `crates/agent` | the `wyrmwatch-agent` binary |
| `docs/PROTOCOL.md` | the draft wire protocol between agents and the dashboard |

Sources of data (`hwmon`, SMART, in-band IPMI, network, Docker, ...) will each be a small crate of their own.

## Building

```
cargo build --release
cargo test --all
```

Targets are Linux (`x86_64`, `aarch64`, `armv7`) first, then Windows. Raspberry Pi and other ARM boards use the
Linux builds.

## Licence

Apache-2.0. See [LICENSE](LICENSE).
