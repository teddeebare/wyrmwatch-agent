# wyrmwatch-agent

Install it on a server or a remote machine to monitor it, and choose how much you get: a few basics or every
sensor. It is a small agent for the [Wyrmwatch](https://github.com/teddeebare/monitoringDashboard) homelab
dashboard, and it reads **the machine it is installed on**.

> **Status: pre-alpha.** On Linux it reads the `hwmon` sensors (temperatures, fans, voltages, currents, power),
> RAPL energy counters, what a management controller (iLO, iDRAC, BMC) reports over IPMI, and how the machine is
> doing: processors, memory, drives, filesystems, network and error counts. It joins a dashboard over HTTPS, and
> under **Settings → New agent** you switch its modules on or off and choose which readings are saved. The rest of
> the dashboard does not use them yet, and there is no installer. The plan, with the reasons behind it, is
> [docs/AGENT_PLAN.md](https://github.com/teddeebare/monitoringDashboard/blob/dev/docs/AGENT_PLAN.md) in the
> dashboard repository.

Measured on a 48-thread rack server, run as a normal user (so without the management controller or the power
counters): 1,182 sensors, 2.4 MB of memory, about 0.5% of one core, and an 82 KB report every ten seconds.
That report is only sent while someone is looking at the machine in the dashboard. Otherwise a report carries just
the saved readings.

## What it is for

Homelabs are not uniform: a rack server with a management controller, a NAS, a few Raspberry Pis, a Windows PC
and a VPS all have different things worth watching. Instead of a fixed set of figures, the agent:

1. **Discovers** every sensor, device and counter the machine has.
2. **Sends** what is wanted. Its parts are modules, each switched on or off per machine and read at its own
   rhythm. Everything is sent while you are looking; otherwise only the readings you save.
3. **Keeps up** when the dashboard is away: it holds the saved readings and sends them afterwards.

It reads one machine and nothing else, makes only outbound connections, and never runs a command the dashboard
sends it. Devices that cannot run an agent (a NAS over SNMP, a UPS card) are read by a separate program,
[wyrmwatch-snmpagent](https://github.com/teddeebare/wyrmwatch-snmpagent).

Written in Rust: one static file, no runtime, a few megabytes of memory.

## Layout

| Path | What |
|---|---|
| `crates/core` | `wyrmwatch-core`: the sensor model and the agent lifecycle, shared with the poller. No hardware code. |
| `crates/collectors/hwmon` | temperatures, fans, voltages, currents and power from the `hwmon` class |
| `crates/collectors/powercap` | energy used by processors and memory (RAPL); needs root |
| `crates/collectors/ipmi` | temperatures, fans, power supplies, drive bays and power draw from the management controller; needs root |
| `crates/collectors/system` | processor time, clocks and throttling, memory and its errors, load, pressure, PCI Express errors |
| `crates/collectors/disk` | drive traffic, software RAID, ZFS pools and filesystems |
| `crates/collectors/net` | each interface's traffic, errors and link, and TCP and UDP counts |
| `crates/link` | `wyrmwatch-link`: the machine's key, TLS to one certificate, and signed requests |
| `crates/agent` | the `wyrmwatch-agent` binary |
| `docs/PROTOCOL.md` | the draft wire protocol between agents and the dashboard |

Each source of data (drive health, graphics and others to come) is a small crate of its own. Collectors read the
machine directly and run no other programs: the IPMI one speaks to the kernel's IPMI device itself, and can
only ask the controller to read. What is taken from other projects is listed in
[THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md).

## Trying it

```
cargo run -p wyrmwatch-agent -- read                 # this machine
cargo run -p wyrmwatch-agent -- discover             # the same sensors as a JSON catalogue
cargo run -p wyrmwatch-agent -- read --recorded fixtures/hpe-proliant-dl380-gen9
```

## Joining a dashboard

In the dashboard, switch receiving on under **Settings → New agent**. It shows the command to run on the
machine:

```
sudo ./wyrmwatch-agent join 192.168.1.10:9096 <fingerprint>
```

Approve it in the dashboard once the short fingerprint there matches the one printed, and start it:

```
sudo ./wyrmwatch-agent run
```

Choose the machine's data source and the readings to save on the same page. Only those are saved, and the agent
holds them in memory until the dashboard says they are.

### As a service\n\nJoin first, as above, then install the service file from `deploy/`:\n\n```\nsudo install -m 755 wyrmwatch-agent /usr/local/bin/\nsudo install -m 644 deploy/wyrmwatch-agent-rs.service /etc/systemd/system/\nsudo systemctl enable --now wyrmwatch-agent-rs\njournalctl -u wyrmwatch-agent-rs -f\n```\n\nIt can run beside the dashboard's Python agent, which is `wyrmwatch-agent.service`.\n\nThe key and settings are kept in `/var/lib/wyrmwatch-agent` (`--state DIR` to change it). Root is needed only for
the management controller and the power counters: with a `--state` folder of its own it runs as any user and reads
the rest.

## Building

```
cargo build --release
cargo test --all
```

The TLS library compiles some C, so a C compiler is needed (on Windows, the Visual Studio Build Tools or MinGW's
`gcc`). For the static Linux binary from any machine, including Windows, `tools/build-linux.sh` uses
[Zig](https://ziglang.org) as that compiler.

Targets are Linux (`x86_64`, `aarch64`, `armv7`) first, then Windows. Raspberry Pi and other ARM boards will use
the Linux builds. Only `x86_64` has been built so far.

## Licence

Apache-2.0. See [LICENSE](LICENSE).
