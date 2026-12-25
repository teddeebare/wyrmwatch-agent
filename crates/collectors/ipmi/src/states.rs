//! What the bits of a sensor that reports states stand for (IPMI 2.0, tables
//! 42-2 and 42-3). The wording is `ipmitool`'s, so the two can be compared; its
//! licence is in `THIRD-PARTY-NOTICES.md`.

/// The names for one kind of sensor, by bit. Empty when the specification
/// leaves the meaning to the maker.
fn names(event_type: u8, sensor_type: u8) -> &'static [&'static str] {
    match (event_type, sensor_type) {
        (0x03, _) => &["State Deasserted", "State Asserted"],
        (0x07, _) => &[
            "Transition to OK",
            "Transition to Non-critical from OK",
            "Transition to Critical from less severe",
            "Transition to Non-recoverable from less severe",
            "Transition to Non-critical from more severe",
            "Transition to Critical from Non-recoverable",
            "Transition to Non-recoverable",
            "Monitor",
            "Informational",
        ],
        (0x08, _) => &["Device Absent", "Device Present"],
        (0x09, _) => &["Device Disabled", "Device Enabled"],
        (0x0a, _) => &[
            "Transition to Running",
            "Transition to In Test",
            "Transition to Power Off",
            "Transition to On Line",
            "Transition to Off Line",
            "Transition to Off Duty",
            "Transition to Degraded",
            "Transition to Power Save",
            "Install Error",
        ],
        (0x0b, _) => &[
            "Fully Redundant",
            "Redundancy Lost",
            "Redundancy Degraded",
            "Non-Redundant: Sufficient from Redundant",
            "Non-Redundant: Sufficient from Insufficient",
            "Non-Redundant: Insufficient Resources",
            "Redundancy Degraded from Fully Redundant",
            "Redundancy Degraded from Non-Redundant",
        ],
        (0x6f, 0x08) => &[
            "Presence detected",
            "Failure detected",
            "Predictive failure",
            "Power Supply AC lost",
            "AC lost or out-of-range",
            "AC out-of-range, but present",
            "Config Error",
            "Power Supply Inactive",
        ],
        (0x6f, 0x09) => &[
            "Power off/down",
            "Power cycle",
            "240VA power down",
            "Interlock power down",
            "AC lost",
            "Soft-power control failure",
            "Failure detected",
            "Predictive failure",
        ],
        (0x6f, 0x0c) => &[
            "Correctable ECC",
            "Uncorrectable ECC",
            "Parity",
            "Memory Scrub Failed",
            "Memory Device Disabled",
            "Correctable ECC logging limit reached",
            "Presence Detected",
            "Configuration Error",
            "Spare",
            "Throttled",
            "Critical Overtemperature",
        ],
        (0x6f, 0x0d) => &[
            "Drive Present",
            "Drive Fault",
            "Predictive Failure",
            "Hot Spare",
            "Parity Check In Progress",
            "In Critical Array",
            "In Failed Array",
            "Rebuild In Progress",
            "Rebuild Aborted",
        ],
        (0x6f, 0x29) => &["Low", "Failed", "Presence Detected"],
        _ => &[],
    }
}

/// The states that are set, in words. A bit without a name is given by number.
pub fn describe(event_type: u8, sensor_type: u8, bits: u16) -> String {
    let names = names(event_type, sensor_type);
    let set: Vec<String> = (0..15)
        .filter(|bit| bits & (1 << bit) != 0)
        .map(|bit| match names.get(bit) {
            Some(name) => (*name).to_owned(),
            None => format!("state {bit}"),
        })
        .collect();
    if set.is_empty() {
        "none".to_owned()
    } else {
        set.join(", ")
    }
}
