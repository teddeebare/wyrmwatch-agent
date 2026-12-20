# Agent protocol, version 2 (draft)

Status: a draft to be argued with, written before any of it is built. It will change. The reasons for each
choice are in the [plan](https://github.com/teddeebare/monitoringDashboard/blob/dev/docs/AGENT_PLAN.md).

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
  "id": "hwmon:coretemp:Package id 0:temp1_input",
  "kind": "temperature",
  "value_type": "gauge",
  "unit": "C",
  "label": "Package id 0",
  "source": "hwmon",
  "device": "cpu0"
}
```

- `kind`: `temperature`, `fan`, `voltage`, `current`, `power`, `energy`, `percent`, `bytes`, `rate`, `count`,
  `state`, `text`.
- `value_type`: `gauge` (a value now), `counter` (a running total that only grows, sent raw; the dashboard works
  out the rate), `state` (one of a fixed set of values) or `text`.
- `id` is stable and says what the sensor is, not where the kernel put it: kernel numbering changes between
  boots. Parts are separated by `:`. At most 200 bytes, no control characters, no leading or trailing space.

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

Which sensors to collect and how often. Nothing else: the dashboard cannot send a command line, only a choice
from what the agent reported it can read.

```json
{ "revision": 3, "sensors": [ { "id": "net:eth0:rx_errors", "interval_s": 30 } ] }
```

The agent keeps the last configuration on disk and keeps running on it if the dashboard is away.

### Samples: `POST /api/agent/v2/samples`, every 10 to 15 seconds

Readings grouped by sensor, each point `[unix milliseconds, value]`. The value is a number, or text for a state
or text sensor.

```json
{ "series": [ { "id": "hwmon:coretemp:Package id 0:temp1_input", "points": [[1700000000000, 51.0]] } ] }
```

If the dashboard is unreachable the agent keeps collecting into a bounded on-disk buffer (for example 24 hours)
and sends the backlog afterwards with the original timestamps. The dashboard ignores a point it already has.

## Security (to be specified)

- Each agent has its own Ed25519 key. Requests are signed over the body, a timestamp and a nonce, in the way the
  classic agent's signed HTTP does, so they stay authentic over plain private HTTP. HTTPS provides privacy.
- An admin approves each new agent. Keys can be replaced from the dashboard.
- Configuration is signed by the dashboard and checked by the agent.
- Releases are signed (SSH signatures, the same release key and trusted-signers file as the dashboard) and
  verified before an update replaces the running file.
- Credentials for polled devices go only to the poller that needs them, never to an agent.

## Open

- The exact signing scheme, and clock-skew handling when a backlog is sent.
- Compression and maximum batch size.
- How a poller names the devices it reads.
- Versioning: how a newer agent and an older dashboard agree on what they both understand.
