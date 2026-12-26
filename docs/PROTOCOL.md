# Agent protocol, version 2 (draft)

Status: a draft to be argued with. It will change. Built so far: joining, approval, the catalogue and samples,
saving of the chosen sensors, and holding their readings until saved. Heartbeats, configuration, sending other
readings only on demand, and pausing are not built. The reasons for each choice are in the [plan](https://github.com/teddeebare/monitoringDashboard/blob/dev/docs/AGENT_PLAN.md).

The older ("classic") Python agent keeps using `POST /api/report`. That endpoint is left exactly as it is. This
protocol is new and lives beside it under `/api/agent/v2/`. The dashboard turns a classic report into sensors,
so its pages use one model.

## Who talks to whom

- An **agent** reads the machine it runs on.
- A **poller** ([wyrmwatch-snmpagent](https://github.com/teddeebare/wyrmwatch-snmpagent)) reads other devices
  over the network. To the dashboard it looks like an agent whose sensors belong to the devices it polls.
- The **dashboard** stores and organises data. Pages read it.

All requests are made by the agent or poller to the dashboard. Nothing connects in.

## States

An agent is always in one of these, and the dashboard shows which.

| State | Meaning | Collects |
|---|---|---|
| `pending` | contacted the dashboard, waiting for an admin to approve it | no |
| `discovered` | approved; has sent its catalogue; waiting to be configured | no |
| `configured` | an admin chose sensors and intervals | no |
| `running` | collecting and sending | yes |

Pausing a running agent returns it to `discovered`. In every state the agent sends heartbeats, its version and
capabilities and its own health, and checks for updates.

## Sensors

Everything is a sensor (see `crates/core/src/sensor.rs`).

```json
{
  "id": "hwmon:coretemp:coretemp.0:temp1_input",
  "kind": "temperature",
  "value_type": "gauge",
  "unit": "C",
  "label": "Package id 0",
  "source": "hwmon:coretemp",
  "device": "coretemp.0",
  "attributes": { "max": 85.0, "crit": 95.0 }
}
```

- `kind`: `temperature`, `fan`, `voltage`, `current`, `power`, `energy`, `percent`, `bytes`, `rate`, `time`,
  `frequency`, `count`, `state`, `text`.
- `value_type`: `gauge` (a value now), `counter` (a running total that only grows, sent raw; the dashboard works
  out the rate), `state` (one of a fixed set of values) or `text`.
- `id` is stable and says what the sensor is, not where the kernel put it: kernel numbering changes between
  boots. An id is one opaque string: the `:` between its parts is for people, and a part may hold one. At most
  200 bytes, no control characters, no leading or trailing space.
- `unit`: `C`, `rpm`, `V`, `A`, `W`, `J`, `%`, `B`, `B/s`, `s`, `Hz`, or empty for a count or a state.
- `wraps_at` (optional, counters): the value after which the counter starts again at zero. A reading lower than
  the one before it has wrapped.
- `attributes` (optional): facts from the hardware that do not change, such as the limits `max` and `crit`, in
  `unit`. A name ending in `_s` is in seconds.
- Every sensor found is sent. Which to show, ignore or alarm on is chosen in the dashboard. The one thing left out
  is a chip's own alarm flag when the limit behind it was never set (it reads 0), because such a flag stays raised
  for good. The reading and the limit are still sent.

## Messages

Bodies are JSON. Examples use documentation addresses only. The paths are provisional.

### Enrol: `POST /api/agent/v2/enrol`

The agent generates its own key pair at install and presents the public half.

```json
{ "name": "server-01", "public_key": "<ed25519 public key>", "version": "0.0.1", "platform": "linux-x86_64" }
```

The agent is `pending` until an admin approves it in the dashboard.

### Heartbeat: `POST /api/agent/v2/heartbeat`, every 30 seconds

```json
{ "state": "discovered", "config_revision": 0, "catalogue_hash": "<hash>", "health": { "rss_bytes": 4194304 } }
```

The reply carries the current `config_revision` and any commands (`rescan`, `pause`, `check_now`, `update`).
If the revision is newer than the agent's, the agent fetches the configuration.

### Catalogue: `PUT /api/agent/v2/catalogue`

Every sensor and device found. Sent after the first discovery, when it changes (the hash differs) and on a
`rescan` command. A list of sensors as above.

### Configuration: `GET /api/agent/v2/config`

Not built: the choices arrive in the reply to each report, below.

Which sensors the dashboard is tracking, and how often. Nothing else: the dashboard cannot send a command line,
only a choice from what the agent reported it can read.

```json
{ "revision": 3, "sensors": [ { "id": "net:eth0:rx_errors", "interval_s": 30 } ] }
```

The agent keeps the last configuration on disk and keeps running on it if the dashboard is away.

### Samples: `POST /api/agent/v2/samples`, every 10 to 15 seconds

Readings grouped by sensor, each point `[unix milliseconds, value]`. The value is a number, or text for a state
or text sensor.

```json
{ "series": [ { "id": "hwmon:coretemp:coretemp.0:temp1_input", "points": [[1700000000000, 51.0]] } ] }
```

**Only tracked sensors are stored.** For the rest the dashboard holds the latest value in memory, to show live,
and never saves it. An admin chooses what is tracked, up to a limit per machine set in Settings.

Everything is sent only while someone is looking. The reply says `"watching": true` while a page is asking for
this machine's readings (and for 15 seconds after it last did), and the agent then reads and sends every module
that is on, every 10 seconds, starting at once. Otherwise it sends only the tracked sensors, each at its module's
interval, with `"partial": true`, so the dashboard keeps the last value of the others. An empty report still goes
every 10 seconds, to hear the reply. An agent told nothing about `watching` sends everything.

The reply tells the agent what to hold:

```json
{ "ok": true, "left_out": 0, "want_catalogue": false, "saved": true,
  "hold": { "sensors": ["hwmon:coretemp:coretemp.0:temp1_input"], "seconds": 86400 },
  "watching": false, "modules": { "processor": 0, "controller": 60 } }
```

`modules` is the admin's choice where it is not the usual: the seconds between a module's readings while nobody is
looking, or 0 for off. A module it does not name is on, every 10 seconds. The agent takes 10 to 3600, remembers
the choice across restarts, and neither searches nor reads a module that is off.

`hold` names the sensors whose readings the dashboard saves. The agent keeps their readings in memory until a
reply says `saved`, meaning they are on the dashboard's disk; `saved` is false when they could not be written.
If the dashboard is unreachable they wait, for at most `seconds`, and are sent afterwards with their original
times: the oldest first, up to 100 points of a sensor in each report, with the current reading last. The other
sensors are sent as they are read and never kept. The dashboard ignores a point it already has, and does not
show a late one as the current reading.

The agent takes no more than 50 sensors, 72 hours and 200,000 points in all, whatever it is told. It writes no
readings to disk; it does remember the list of what to hold, so that it can start holding after a restart while
the dashboard is away. A restart of the agent loses what was still waiting.

### Modules: `PUT /api/agent/v2/modules`

The agent is made of modules; the reasons and the list are in section 4a of the plan. It sends what it has after
the catalogue, and again after it has looked for new sensors.

```json
{ "modules": [ { "name": "storage", "sources": ["disk", "filesystem", "raid"], "sensors": 137,
                 "cost_ms": 5.3, "why_not": "" } ] }
```

The modules are `sensors`, `controller` (where there is one), `power`, `processor`, `memory`, `storage`,
`network` and `expansion`. `sources` is the first part of the `source` of each of its sensors, which is how a
sensor is matched to its module. `cost_ms` is what the last full reading of it took, and `why_not` says why it
could not look. A module that is private, when there is one, will stay off unless allowed on the machine, whatever
the dashboard says.

## Inventory and events (not built)

Each arrives with the first module that has some. These messages are signed and checked like the others.

### Inventory: `PUT /api/agent/v2/inventory`

One module's whole list, sent when it changes.

```json
{ "module": "drive_health",
  "items": [ { "id": "disk:<wwid>", "device": "sdc", "facts": { "model": "<model>", "firmware": "<version>" } } ] }
```

### Events: `POST /api/agent/v2/events`

```json
{ "events": [ { "id": "1700000000-41", "time": 1700000050000, "module": "kernel_errors", "severity": "serious",
                "device": "sdc", "text": "I/O error, sector 2048" } ] }
```

`severity` is `info`, `warning` or `serious`. The reply names what the dashboard has stored,
`{"confirmed": ["1700000000-41"]}`; the agent keeps an event until it is confirmed, and the dashboard ignores one
it already has. The text is only ever data.

## Security

**Encrypted.** Agents use HTTPS, TLS 1.3 only, on a port of the dashboard's own (9096 unless changed) that serves
nothing but these routes. No public certificate or domain name is needed: the dashboard makes its own
certificate, the agent is given its SHA-256 fingerprint when it joins and accepts no other, so an inspecting
firewall cannot read it either. (Accepting a public certificate behind a reverse proxy is not built.)

**One key per machine.** Each agent makes an Ed25519 key when it joins. The private half stays on that machine,
readable only by its owner. The dashboard holds public halves only, so a stolen dashboard database cannot be
used to pose as an agent. An agent's id is the SHA-256 of its public key.

**Approval.** A new agent is `pending` until an admin approves it, after checking that the first 16 digits of its
id are the same on the machine and in the dashboard. At most 20 wait at once, each for a day. A revoked key is
remembered and cannot ask again.

**Every request is signed**, enrolment too, with four headers: `X-Agent-Id`, `X-Agent-Time` (unix seconds),
`X-Agent-Nonce` (32 hex digits) and `X-Agent-Signature`, the Ed25519 signature of these lines joined by `\n`:

```
wyrmwatch-agent/2
<method>
<path>
<time>
<nonce>
<SHA-256 of the body, hex>
```

The dashboard refuses it if the key is unknown or revoked, the clock is more than 90 seconds out, it was signed
before the dashboard started, the number has been used before, or the body is too large or too slow.

**Everything received is hostile until proven otherwise.** Bodies are parsed only after the signature holds
(enrolment's, at most 4 KB, to find the key). A sensor or reading that is not the expected shape is left out and
counted in the reply (`left_out`), so one odd label does not blind a whole machine.

**Closed until opened.** The port does not exist until an admin switches it on. Switching, approving, revoking
and every request to join are written to the audit log.

**Nothing comes back to run.** A reply holds a state, counts and `want_catalogue`. No reply carries a command
line, a path or a file.

Releases are signed (SSH signatures, the same release key and trusted-signers file as the dashboard) and
verified before an update replaces the running file: not built yet. Credentials for polled devices go only to
the poller that needs them, never to an agent.

## Open

- The states above were drawn for collecting only what is configured. With modules that are on by default an
  approved agent can start at once, so `discovered` and `configured` may not be needed.
- Compression and maximum batch size.
- Post-quantum key exchange. The agent's TLS library (`ring`) offers none, nor does the OpenSSL on an
  older dashboard host. `aws-lc-rs` does, at the cost of a heavier build. Revisit.
- How a poller names the devices it reads.
- Versioning: how a newer agent and an older dashboard agree on what they both understand.
