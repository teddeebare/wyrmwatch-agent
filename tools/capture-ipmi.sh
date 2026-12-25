#!/bin/sh
# Records what a management controller says in its own bytes, beside what
# ipmitool makes of them, so that the decoding in a collector can be tested
# without the machine.
#
#   sudo sh tools/capture-ipmi.sh > ipmi.txt
#   python tools/split-capture.py ipmi.txt fixtures/my-machine
#
# Every file it adds is named cmd/ipmi_*, so it goes into the same folder as the
# machine's other recording.
#
# It only asks for sensor records and readings, through the local IPMI device.
# Nothing is set, and nothing about the controller's network, users or event log
# is asked for.

export LC_ALL=C
# ipmitool prints clock times in local time, which gives away where the machine is.
export TZ=UTC0

if [ "$(id -u)" != 0 ]; then
    echo "capture-ipmi.sh: run it with sudo; the IPMI device needs root" >&2
    exit 1
fi
command -v ipmitool > /dev/null 2>&1 || {
    echo "capture-ipmi.sh: ipmitool is not installed" >&2
    exit 1
}

dump=$(mktemp) || exit 1
trap 'rm -f "$dump"' EXIT

# A command's output, errors included, as one file of the recording.
section() {
    printf '@@FILE cmd/%s\n' "$1"
    shift
    "$@" < /dev/null 2>&1
    printf '\n@@END\n'
}

# Each sensor's reading as the bytes the controller answers with.
readings() {
    ipmitool sdr elist 2> /dev/null |
        awk -F'|' '{ n = $2; gsub(/[ h]/, "", n); if (n != "") print n }' |
        sort -u |
        while read -r n; do
            printf '%s:' "$n"
            ipmitool raw 0x04 0x2d "0x$n" < /dev/null 2>&1
        done
}

printf '@@CAPTURE 1\n'
section ipmi_date date -u +%Y-%m-%dT%H:%M:%SZ
section ipmi_mc_info ipmitool mc info
# The sensor records: how many there are, then all of them.
section ipmi_sdr_info ipmitool raw 0x0a 0x20
ipmitool sdr dump "$dump" > /dev/null 2>&1
section ipmi_sdr_raw od -v -An -tx1 "$dump"
# Readings in bytes, and the same ones as ipmitool decodes them, close together.
section ipmi_readings_raw readings
section ipmi_sensor ipmitool sensor
section ipmi_sdr_elist ipmitool sdr elist
# Power as the controller measures it (DCMI).
section ipmi_dcmi_raw ipmitool raw 0x2c 0x02 0xdc 0x01 0x00 0x00
section ipmi_dcmi_power ipmitool dcmi power reading
printf '@@DONE\n'
