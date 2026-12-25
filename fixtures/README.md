# Fixtures

Each folder is a snapshot of what a real machine shows: a copy of the parts of `/sys` and `/proc` an agent
reads, plus the output of a few commands. The agent's collectors are tested by reading these instead of the
machine they run on, so a layout can be tested without owning the hardware.

| Folder | Machine |
|---|---|
| `hpe-proliant-dl380-gen9/` | An HPE ProLiant DL380 Gen9 running Ubuntu 24.04. See [docs/TEST_MACHINES.md](../docs/TEST_MACHINES.md). |

## How a fixture is made

```
sh tools/capture-fixture.sh > capture.txt              # as a normal user
sudo sh tools/capture-fixture.sh > capture.txt         # adds what needs root
python tools/split-capture.py capture.txt fixtures/my-machine
```

The script only reads. It leaves out serial numbers, UUIDs, WWNs, asset tags, MAC and IP addresses, and
replaces the machine's name with `host`. Read through the result before sharing it anyway.

For I2C and SMBus it lists what the kernel already knows. It never scans a bus (`i2cdetect -y`,
`sensors-detect`): that writes to the bus, and on some boards it has upset or damaged a chip.

A management controller (iLO, iDRAC, a BMC) is reached through the IPMI device, not through files, so it has
a script of its own. It records the raw bytes of the sensor records and readings beside what `ipmitool` makes
of them. `ipmitool` is needed to record only.

```
sudo sh tools/capture-ipmi.sh > ipmi.txt
python tools/split-capture.py ipmi.txt fixtures/my-machine
```

## Reading a fixture

- Paths follow the real ones: `fixtures/<machine>/sys/class/hwmon/hwmon1/temp1_input` stands for
  `/sys/class/hwmon/hwmon1/temp1_input`.
- A symlink is stored as a file called `<name>.link` holding the link target.
- Output of a command is under `cmd/`.
- Characters Windows cannot store in a file name are percent-encoded, so `intel-rapl:0` is the folder
  `intel-rapl%3A0`. A reader decodes them.
- A file the capturing user could not read is missing. The ProLiant fixture was captured as root, so it holds
  the RAPL energy counters, SMART data, `ssacli` output and what `ipmitool` reads from the iLO.
