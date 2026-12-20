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
| Management controller | iLO 4. Its data is reached from the inside: `/dev/ipmi0` and the `hpilo` driver are present, both root only |
| Storage controller | HPE Smart HBA H240ar, firmware 7.20, **in HBA mode** (`hpsa` driver): no hardware RAID, every disk appears on its own. It reports its own temperature (47 C) |
| Disks | 7 SATA SSDs and 1 SATA HDD in two 4-bay cages (Crucial MX500, Samsung 870, a Seagate 2.5-inch HDD), plus a DVD drive. SMART works directly on each, and the controller reports each drive's temperature too |
| Software RAID | `md0`, RAID 1, on two of the 250 GB SSDs |
| Other storage tools | `zpool` (ZFS), `mdadm`, `smartctl` and `ssacli` are installed; `smartctl` and `ssacli` need root |
| Network | 4 × Broadcom BCM5719 1 GbE (`tg3`, all down); 2 × Broadcom BCM57810 10 GbE (`bnx2x`, one up at 10 Gb/s); a WireGuard interface; Docker bridges |
| Graphics | Matrox G200EH (the iLO's), Intel Arc A380 (`i915`) |
| UPS | the NUT client (`upsc`) is installed |
| Containers | Docker |
| Not installed | `ipmitool`, `nvidia-smi`, `hpasmcli` |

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

- **The ACPI power meter (`hwmon0`, `ACPI000D`) gives nothing.** It has no readings even for root, so it is
  not a source of server power.
- **`ipmitool` is not installed**, so nothing from the iLO is captured yet: server power, fans, inlet and
  exhaust temperature and power supply state have to come from the IPMI device itself (`/dev/ipmi0`, root
  only). The agent will speak to it directly, and its own recording becomes the fixture. This is the first
  real piece of collector work.
- **No fans and no board temperatures** appear in `hwmon`. On this machine they exist only in the iLO.

## To record

| Machine | Notes |
|---|---|
| Synology NAS | model, DSM version, CPU architecture, whether SNMP is on, an SNMP walk |
| Raspberry Pi | model, OS, throttling and voltage flags |
| Windows PC | version, hardware, what the performance counters give |
