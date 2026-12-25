use std::fs;
use std::io::ErrorKind;
use std::path::PathBuf;
use wyrmwatch_core::{Collector, Kind, Sample, Sensor, SensorId, Tree, ValueType};
use wyrmwatch_ipmi::{Ipmi, Recorded};

const PROLIANT: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../../fixtures/hpe-proliant-dl380-gen9"
);

fn open(root: impl Into<PathBuf>) -> (Ipmi, Vec<Sensor>) {
    let bmc = Recorded::new(&Tree::recorded(root)).expect("a recorded controller");
    let mut ipmi = Ipmi::new(Box::new(bmc));
    let found = ipmi.discover();
    assert_eq!(ipmi.problem(), None);
    (ipmi, found)
}

fn find<'a>(found: &'a [Sensor], id: &str) -> &'a Sensor {
    found
        .iter()
        .find(|sensor| sensor.id.as_str() == id)
        .unwrap_or_else(|| panic!("no sensor {id}"))
}

fn read(ipmi: &Ipmi, id: &str) -> std::io::Result<Sample> {
    ipmi.read(&SensorId::new(id).unwrap())
}

fn number(ipmi: &Ipmi, id: &str) -> f64 {
    match read(ipmi, id).unwrap() {
        Sample::Number(number) => number,
        Sample::Text(text) => panic!("{id} is text: {text}"),
    }
}

/// The columns of one of `ipmitool`'s listings of the same controller, taken
/// within seconds of the bytes.
fn listing(name: &str) -> Vec<Vec<String>> {
    fs::read_to_string(format!("{PROLIANT}/cmd/{name}"))
        .unwrap()
        .lines()
        .map(|line| line.split('|').map(|cell| cell.trim().to_owned()).collect())
        .collect()
}

#[test]
fn every_sensor_ipmitool_lists_is_here() {
    let (_, found) = open(PROLIANT);
    let rows = listing("ipmi_sensor");
    assert_eq!(rows.len(), 84);
    for row in rows {
        find(&found, &format!("ipmi:{}", row[0]));
    }
}

#[test]
fn numbers_agree_with_ipmitool_and_nothing_is_made_up() {
    let (ipmi, _) = open(PROLIANT);
    let mut compared = 0;
    for row in listing("ipmi_sensor") {
        let (id, value, unit) = (format!("ipmi:{}", row[0]), &row[1], &row[2]);
        if unit == "discrete" {
            continue;
        }
        let Ok(theirs) = value.parse::<f64>() else {
            assert!(read(&ipmi, &id).is_err(), "{id} has no reading to give");
            continue;
        };
        // The two were read moments apart, so a live figure may have moved.
        let ours = number(&ipmi, &id);
        assert!(
            (ours - theirs).abs() <= 2.0 + theirs * 0.1,
            "{id}: {ours} against {theirs}"
        );
        compared += 1;
    }
    assert!(compared > 45, "only {compared} compared");
}

#[test]
fn limits_are_ipmitools() {
    let (_, found) = open(PROLIANT);
    let columns = ["lemergency", "lcrit", "min", "max", "crit", "emergency"];
    let mut limits = 0;
    for row in listing("ipmi_sensor") {
        if row[2] == "discrete" || row[1] == "na" {
            continue;
        }
        let sensor = find(&found, &format!("ipmi:{}", row[0]));
        for (column, name) in columns.iter().enumerate() {
            let theirs = row[4 + column].parse::<f64>().ok();
            assert_eq!(
                sensor.attributes.get(*name).copied(),
                theirs,
                "{} {name}",
                row[0]
            );
            limits += usize::from(theirs.is_some());
        }
    }
    assert!(limits > 30, "only {limits} limits");
}

#[test]
fn states_are_in_ipmitools_words() {
    let (ipmi, found) = open(PROLIANT);
    let mut compared = 0;
    for row in listing("ipmi_sdr_elist") {
        // Columns: name, number, status, entity, what it says.
        let says = &row[4];
        let id = format!("ipmi:{}", row[0]);
        let sensor = find(&found, &id);
        if sensor.value_type != ValueType::State || says.is_empty() || says == "Disabled" {
            continue;
        }
        assert_eq!(
            read(&ipmi, &id).unwrap(),
            Sample::Text(says.clone()),
            "{id}"
        );
        compared += 1;
    }
    assert!(compared >= 18, "only {compared} compared");
}

#[test]
fn a_fan_gives_its_speed_and_its_state() {
    let (ipmi, found) = open(PROLIANT);
    let fan = find(&found, "ipmi:Fan 1");
    assert_eq!((fan.kind, fan.unit.as_str()), (Kind::Fan, "%"));
    assert_eq!(fan.device, "fan");
    assert_eq!(number(&ipmi, "ipmi:Fan 1"), 12.544);
    assert_eq!(find(&found, "ipmi:Fan 1:state").label, "Fan 1 state");
}

#[test]
fn a_supply_gives_its_watts_and_whether_it_is_well() {
    let (ipmi, found) = open(PROLIANT);
    let supply = find(&found, "ipmi:Power Supply 1");
    assert_eq!((supply.kind, supply.unit.as_str()), (Kind::Power, "W"));
    // The byte is 0x10, in steps of 5 W. (`ipmitool` read 75 W a moment later.)
    assert_eq!(number(&ipmi, "ipmi:Power Supply 1"), 80.0);
    assert_eq!(
        read(&ipmi, "ipmi:Power Supply 1:state").unwrap(),
        Sample::Text("Presence detected".into())
    );
}

#[test]
fn the_machines_power_comes_from_dcmi() {
    let (ipmi, found) = open(PROLIANT);
    for (id, watts) in [
        ("ipmi:dcmi:power", 133.0),
        ("ipmi:dcmi:power_minimum", 109.0),
        ("ipmi:dcmi:power_maximum", 146.0),
        ("ipmi:dcmi:power_average", 113.0),
    ] {
        assert_eq!(number(&ipmi, id), watts);
    }
    let average = find(&found, "ipmi:dcmi:power_average");
    assert_eq!(average.attributes["window_s"], 300.0);
}

/// A controller made up for one test, recorded as the script would.
struct Made(PathBuf);

impl Made {
    fn new(name: &str, records: &[Vec<u8>], readings: &str) -> Made {
        let root = std::env::temp_dir().join(format!("wyrmwatch-{}-{name}", std::process::id()));
        fs::create_dir_all(root.join("cmd")).unwrap();
        let hex: Vec<String> = records
            .iter()
            .flatten()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        fs::write(root.join("cmd/ipmi_sdr_raw"), hex.join(" ")).unwrap();
        fs::write(root.join("cmd/ipmi_readings_raw"), readings).unwrap();
        Made(root)
    }
}

impl Drop for Made {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// A record of the given type: `body` is what follows the header, padded to
/// where the name starts, with sensor 7 of the controller's own.
fn record(id: u8, kind: u8, name_at: usize, name: &str, set: &[(usize, u8)]) -> Vec<u8> {
    let mut record = vec![0; name_at];
    record[0] = id;
    record[3] = kind;
    record[5] = 0x20;
    record[7] = 7;
    for (at, byte) in set {
        record[*at] = *byte;
    }
    record.push(0xc0 | name.len() as u8);
    record.extend(name.bytes());
    record[4] = (record.len() - 5) as u8;
    record
}

#[test]
fn signed_readings_and_negative_factors_convert() {
    // A two's complement reading, M = -5, B = 3 x 10^1, result x 10^-1,
    // degrees C, a threshold sensor with a lower critical limit of raw -2.
    let full = record(
        1,
        0x01,
        47,
        "Cold",
        &[
            (13, 0x01),
            (18, 0x02),
            (20, 0x80),
            (21, 1),
            (24, 0xfb),
            (25, 0xc0),
            (26, 3),
            (29, 0xf1),
            (40, 0xfe),
        ],
    );
    let made = Made::new("signed", &[full], "07: fc c0 c0\n");
    let (ipmi, found) = open(&made.0);
    // (-5 x -4 + 30) / 10
    assert_eq!(number(&ipmi, "ipmi:Cold"), 5.0);
    assert_eq!(find(&found, "ipmi:Cold").attributes["lcrit"], 4.0);
}

#[test]
fn a_shared_compact_record_is_a_run_of_sensors() {
    let compact = record(
        1,
        0x02,
        31,
        "PSU",
        &[
            (8, 0x0a),
            (12, 0x08),
            (13, 0x6f),
            (20, 0xc0),
            (23, 3),
            (24, 1),
        ],
    );
    let made = Made::new("shared", &[compact], "07: 00 c0 01\n08: 00 c0 09\n");
    let (ipmi, found) = open(&made.0);
    assert_eq!(found.len(), 3);
    assert_eq!(
        read(&ipmi, "ipmi:PSU 1").unwrap(),
        Sample::Text("Presence detected".into())
    );
    assert_eq!(
        read(&ipmi, "ipmi:PSU 2").unwrap(),
        Sample::Text("Presence detected, Power Supply AC lost".into())
    );
    // The third is not there to be read.
    assert!(read(&ipmi, "ipmi:PSU 3").is_err());
}

#[test]
fn an_unavailable_reading_is_an_error_and_never_zero() {
    let full = record(1, 0x01, 47, "Gone", &[(13, 0x01), (21, 1), (24, 1)]);
    let made = Made::new("gone", &[full], "07: 00 e0 c0\n");
    let (ipmi, _) = open(&made.0);
    assert_eq!(
        read(&ipmi, "ipmi:Gone").unwrap_err().kind(),
        ErrorKind::NotFound
    );
}
