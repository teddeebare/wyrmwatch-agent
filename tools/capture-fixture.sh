#!/bin/sh
# capture-fixture.sh: describe this machine's hardware as one text stream on stdout,
# for use as a test fixture. It only reads; it writes nothing on this machine.
#
#   sh capture-fixture.sh > capture.txt            (what any user can read)
#   sudo sh capture-fixture.sh > capture.txt       (adds SMART, RAID and DMI data that need root)
#   ssh host 'sh -s' < capture-fixture.sh > capture.txt
#
# Then split it into a tree of files with tools/split-capture.py.
#
# What is left out on purpose: serial numbers, UUIDs, WWNs and SAS addresses, asset tags,
# MAC and IP addresses, the local time (it gives away a time zone), and the machine's name (replaced by "host"). Look through the result
# before sharing it anyway; a machine can surprise you.
#
# Plain POSIX sh, so it runs on a Pi, a Synology (DSM) and a minimal server.

LC_ALL=C
export LC_ALL

HOST_FULL=$(hostname 2>/dev/null)
HOST_SHORT=$(hostname -s 2>/dev/null || echo "$HOST_FULL")

# Nothing read here may carry what is listed above into the capture.
redact() {
    sed \
        -e 's/\([0-9A-Fa-f][0-9A-Fa-f]:\)\{5\}[0-9A-Fa-f][0-9A-Fa-f]/00:00:5e:00:53:00/g' \
        -e 's/\b[0-9A-Fa-f]\{16\}\b/0000000000000000/g' \
        -e 's/^\([[:space:]]*\(Local Time is\|Current Time\|Date and time\)[^:]*:\).*/\1 REDACTED/' \
        -e 's/[0-9][0-9]\/[0-9][0-9]\/[0-9][0-9] [0-9][0-9]:[0-9][0-9]:[0-9][0-9] [A-Z][A-Z][A-Z]*/REDACTED-TIME/g' \
        -e "s/${HOST_FULL:-__none__}/host/g" \
        -e "s/${HOST_SHORT:-__none__}/host/g" \
        -e 's/^\([[:space:]]*[^:=]*\([Ss]erial\|SERIAL\|WWN\|WWID\|wwid\|UUID\|[Uu]uid\|GUID\|[Aa]sset [Tt]ag\|[Uu]nique\|[Ll]ogical [Uu]nit\|EUI\)[^:=]*[:=]\).*/\1 REDACTED/'
}

begin() { printf '@@FILE %s\n' "$1"; }
end() { printf '\n@@END\n'; }

# A file, as it is.
file() {
    [ -f "$1" ] && [ -r "$1" ] || return 0
    begin "$1"
    redact < "$1" 2>/dev/null
    end
}

# Where a link points, for sysfs entries such as a hwmon device.
link() {
    [ -L "$1" ] || return 0
    begin "$1.link"
    readlink "$1" | redact
    end
}

# Every readable regular file directly inside a directory.
files_in() {
    for f in "$1"/*; do
        file "$f"
    done
}

# The output of a command, if it exists.
cmd() {
    cmd_label=$1
    shift
    command -v "$1" > /dev/null 2>&1 || return 0
    begin "cmd/$cmd_label"
    "$@" < /dev/null 2>&1 | redact
    end
}

printf '@@CAPTURE 1\n'
cmd date date -u +%Y-%m-%dT%H:%M:%SZ
cmd arch uname -m
cmd kernel uname -sr
cmd user_id id -u

# --- Machine ---------------------------------------------------------------
for f in sys_vendor product_name product_version bios_vendor bios_version bios_date \
         board_vendor board_name chassis_type; do
    file "/sys/class/dmi/id/$f"
done
file /etc/os-release
file /proc/version
file /proc/meminfo
file /proc/loadavg
cmd lscpu lscpu
# The first logical CPU in full, and how many there are.
if [ -r /proc/cpuinfo ]; then
    begin /proc/cpuinfo
    awk 'BEGIN { RS = "" } NR == 1 { print } END { printf "\nlogical processors: %d\n", NR }' /proc/cpuinfo
    end
fi
if [ -r /proc/modules ]; then
    begin /proc/modules.names
    cut -d' ' -f1 /proc/modules | sort
    end
fi
file /proc/mdstat
file /proc/partitions
file /proc/diskstats
file /proc/spl/kstat/zfs/arcstats

# --- Sensors ----------------------------------------------------------------
for d in /sys/class/hwmon/hwmon*; do
    [ -e "$d" ] || continue
    files_in "$d"
    link "$d/device"
    link "$d/device/driver"
done
for d in /sys/class/thermal/thermal_zone* /sys/class/thermal/cooling_device*; do
    [ -e "$d" ] || continue
    file "$d/type"
    file "$d/temp"
    file "$d/cur_state"
    file "$d/max_state"
done
if [ -d /sys/class/powercap ]; then
    find -L /sys/class/powercap/ -maxdepth 3 -type f \
        \( -name name -o -name energy_uj -o -name max_energy_range_uj -o -name enabled \
           -o -name 'constraint_*' \) 2>/dev/null | sort | while read -r f; do
        file "$f"
    done
fi
for d in /sys/class/power_supply/*; do
    [ -e "$d" ] || continue
    files_in "$d"
done
cmd sensors sensors -u

# --- Management controller, from the inside ---------------------------------
cmd ipmi_devices sh -c 'ls -l /dev/ipmi* /dev/hpilo/* 2>&1 | sed "s/^\([^ ]* *[^ ]* *\)[^ ]* *[^ ]* */\1/"'

# --- Disks --------------------------------------------------------------------
for d in /sys/block/*; do
    name=${d##*/}
    case $name in loop* | ram* | zram* | nbd* | dm-*) continue ;; esac
    for f in size removable stat queue/rotational queue/logical_block_size \
             queue/physical_block_size device/model device/vendor device/rev device/state \
             device/type; do
        file "$d/$f"
    done
done
cmd lsblk lsblk -d -o NAME,SIZE,ROTA,TYPE,MODEL,TRAN,STATE

# --- Network ------------------------------------------------------------------
file /proc/net/dev
for d in /sys/class/net/*; do
    name=${d##*/}
    case $name in veth* | br-* | lo) continue ;; esac
    for f in operstate carrier speed duplex mtu type; do
        file "$d/$f"
    done
    link "$d/device"
    link "$d/device/driver"
    for f in "$d"/statistics/*; do
        file "$f"
    done
    if command -v ethtool > /dev/null 2>&1 && [ -e "$d/device" ]; then
        cmd "ethtool/$name" ethtool "$name"
        cmd "ethtool-i/$name" ethtool -i "$name"
        cmd "ethtool-S/$name" ethtool -S "$name"
    fi
done

# --- PCI ----------------------------------------------------------------------
cmd lspci lspci -nn

# --- Needs root ---------------------------------------------------------------
if [ "$(id -u)" = 0 ]; then
    cmd dmidecode dmidecode -t 0 -t 1 -t 2 -t 3 -t 4 -t 16 -t 17 -t 39
    cmd smartctl_scan smartctl --scan
    for dev in /dev/sd? /dev/nvme?n?; do
        [ -e "$dev" ] || continue
        cmd "smartctl_${dev##*/}" smartctl -x "$dev"
    done
    cmd ssacli_status ssacli ctrl all show status
    cmd ssacli_config ssacli ctrl all show config detail
    cmd ssacli_pd ssacli ctrl all show config
    cmd storcli storcli /call show all
    # The management controller, through the in-band device. Not the network side
    # (no lan, user or sel output), which holds addresses and account names.
    cmd ipmi_mc_info ipmitool mc info
    cmd ipmi_chassis_status ipmitool chassis status
    cmd ipmi_sdr_elist ipmitool sdr elist
    cmd ipmi_sensor ipmitool sensor
    cmd ipmi_dcmi_power ipmitool dcmi power reading
fi

# --- What is installed (names only) -----------------------------------------
for t in ipmitool hponcfg ilorest smartctl ssacli storcli sensors nvidia-smi ethtool docker podman \
         upsc apcaccess snmpd tailscale zpool mdadm vcgencmd; do
    if command -v "$t" > /dev/null 2>&1; then
        printf '@@FILE tools/%s\ninstalled\n@@END\n' "$t"
    fi
done
printf '@@DONE\n'
