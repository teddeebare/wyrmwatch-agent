# Test machines

The machines the agent is built and tested against, and what each one shows. Hardware only; nothing that
identifies anyone's network.

## HPE ProLiant DL380 Gen9 (the first agent runs here)

Fixture: [`fixtures/hpe-proliant-dl380-gen9/`](../fixtures/hpe-proliant-dl380-gen9/)

| | |
|---|---|
| Platform | HPE ProLiant DL380 Gen9, BIOS P89 (21 Sep 2023), `x86_64` |
| OS | Ubuntu 24.04.5 LTS, kernel 6.8.0-155-generic |
| CPUs | 2 × Intel Xeon E5-2650 v4, 12 cores each, 24 threads each, 48 logical (1.2 to 2.9 GHz) |
| Memory | about 189 GiB visible: 6 × 32 GB HP DDR4-2133 ECC modules in 24 slots |
| Power supplies | 2 × 800 W (HP 720479-B21), both present and OK per the BIOS tables |
| Management controller | iLO 4, firmware 2.82, IPMI 2.0. Reached from the inside through `/dev/ipmi0` (root only); no network access to the iLO is needed |
| Storage controller | HPE Smart HBA H240ar, firmware 7.20, **in HBA mode** (`hpsa` driver): no hardware RAID, every disk appears on its own. It reports its own temperature (47 C) |
| Disks | 7 SATA SSDs and 1 SATA HDD in two 4-bay cages (Crucial MX500, Samsung 870, a Seagate 2.5-inch HDD), plus a DVD drive. SMART works directly on each, and the controller reports each drive's temperature too |
| Software RAID | `md0`, RAID 1, on two of the 250 GB SSDs |
| Other storage tools | `zpool` (ZFS), `mdadm`, `smartctl` and `ssacli` are installed; `smartctl` and `ssacli` need root |
| Network | 4 × Broadcom BCM5719 1 GbE (`tg3`, all down); 2 × Broadcom BCM57810 10 GbE (`bnx2x`, one up at 10 Gb/s); a WireGuard interface; Docker bridges |
| Graphics | Matrox G200EH (the iLO's), Intel Arc A380 (`i915`) |
| UPS | the NUT client (`upsc`) is installed |
| Containers | Docker |
| Not installed | `nvidia-smi`, `hpasmcli`, `hponcfg`, `ilorest` |
| Installed for development | `ipmitool` 1.8.19, to record and cross-check what the iLO reports. The agent will not need it |

### What a normal user can read

- **Temperatures:** both CPU packages and each core (`coretemp`, 13 inputs a socket), the four 1 GbE NICs
  (`tg3`), and `x86_pkg_temp` thermal zones.
- **Intel Arc:** an energy counter and a power cap through `hwmon`.
- **Network counters:** per interface bytes, packets, errors and drops, link state and speed; `ethtool` driver
  and firmware, and the driver's own statistics.
- **Disk:** sizes, rotational flag, model, I/O counters, `mdstat`.
- **Memory, load, CPU model**, DMI (vendor, product, BIOS).

### What needs root (captured)

- RAPL energy counters (`powercap`): package and DRAM for each socket. These are counters, so the agent
  sends the raw value and the server works out watts.
- SMART data for each disk (temperature, power-on hours, reallocated and pending sectors, CRC errors, wear).
- `ssacli`: controller status and temperature, drive cages, and per-drive status and temperature.
- `dmidecode`: the memory modules, the two power supplies, the processors and the BIOS.

### What is not there

- **No fans and no board temperatures** appear in `hwmon`. On this machine they come only from the iLO, below.

### The ACPI power meter

`hwmon0` (`ACPI000D`) does report the server's power: `sensors` read 119 W, averaged over 300 seconds, when the
recording was made. Its files are in `hwmon0/device/`, which the capture script did not copy then, so the
reading is not in the recording. The collector looks there, and the script now does too.

### What the kernel reports besides sensors

The agent reads processor time and throttling for all 48 threads, memory and the ZFS cache, error counts for the
six memory modules and 39 PCI Express devices, pressure, the drives, the RAID array, the pool, filesystems and
network interfaces. On 2026-12-25 its filesystem sizes matched `df` and its memory figures `/proc`.

### The agent on this machine

On 2026-12-25, run as a normal user and reporting every 10 seconds, it used 2.4 MB of memory and about 0.5
percent of one core (about 46 ms of processor time a pass), and had a reading for 1,178 of 1,182 sensors. The
other four are the power counters, which need root. A report was 82 KB, about 0.7 GB a day. It listens on no
port.

### What the iLO reports over IPMI (captured with `ipmitool`)

The agent reads all of this itself, through the IPMI device, without `ipmitool`. On 2026-12-25 it listed 97
sensors here (finding them took about 4 s, one pass of readings about half a second) and agreed with
`ipmitool` run straight afterwards.

| Group | What is there |
|---|---|
| Temperatures | 44 sensors: inlet and front ambient, both CPUs, four DIMM groups, drive maximum, chipset, both power supplies (inlet and internal), voltage regulators, six PCI zones, I/O, battery and iLO zones, the storage controller and the LOM card. Some bays and slots read `Disabled` |
| Fans | 6 fans, each with a duty cycle in percent and a presence flag, and an overall redundancy state |
| Power | Each of the 2 supplies' output in watts, a power meter in watts, a power supplies redundancy state; and the standard DCMI reading: instantaneous, minimum, maximum and average watts over a 300 second window |
| Drives | A presence sensor for each of the 8 bays |
| Chassis | Power state, restore policy, fault and intrusion flags, from `chassis status` |
| Thresholds | Upper critical or non-critical limits for most temperatures, from `ipmitool sensor` |

The iLO is a better source than the OS for server power (131 W instantaneous when captured) and for fans. It also
duplicates some of what Linux shows (disk and chipset temperatures), so the agent should treat those as two
views of one reading and not add them twice.

## To record

| Machine | Notes |
|---|---|
| Synology NAS | model, DSM version, CPU architecture, whether SNMP is on, an SNMP walk |
| Raspberry Pi | model, OS, throttling and voltage flags |
| Windows PC | version, hardware, what the performance counters give |
