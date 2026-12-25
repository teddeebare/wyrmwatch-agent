use std::collections::BTreeSet;
use std::fs;
use std::io::ErrorKind;
use std::path::PathBuf;
use wyrmwatch_core::{Collector, Kind, Sample, Sensor, SensorId, Tree, ValueType};
use wyrmwatch_hwmon::Hwmon;

const PROLIANT: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../../fixtures/hpe-proliant-dl380-gen9"
);

fn proliant() -> (Hwmon, Vec<Sensor>) {
    let mut hwmon = Hwmon::new(Tree::recorded(PROLIANT));
    let found = hwmon.discover();
    (hwmon, found)
}

fn sensor<'a>(found: &'a [Sensor], id: &str) -> &'a Sensor {
    found
        .iter()
        .find(|sensor| sensor.id.as_str() == id)
        .unwrap_or_else(|| panic!("no sensor {id}"))
}

fn value(hwmon: &Hwmon, id: &str) -> Sample {
    hwmon.read(&SensorId::new(id).unwrap()).unwrap()
}

#[test]
fn the_same_core_on_each_processor_is_two_sensors() {
    let (hwmon, found) = proliant();
    let ids: BTreeSet<_> = found.iter().map(|sensor| &sensor.id).collect();
    assert_eq!(ids.len(), found.len(), "ids repeat");

    // The recording's hwmon1 and hwmon2 are the two processors.
    for (socket, hwmon_number) in [(0, 1), (1, 2)] {
        let id = format!("hwmon:coretemp:coretemp.{socket}:temp2_input");
        let core = sensor(&found, &id);
        assert_eq!(core.label, "Core 0");
        assert_eq!(core.device, format!("coretemp.{socket}"));
        let file = format!("{PROLIANT}/sys/class/hwmon/hwmon{hwmon_number}/temp2_input");
        let raw: f64 = fs::read_to_string(file).unwrap().trim().parse().unwrap();
        assert_eq!(value(&hwmon, &id), Sample::Number(raw / 1000.0));
    }
}

/// `sensors` (lm-sensors) read the same machine for the recording. Every
/// temperature it shows must be here, with the same limits.
#[test]
fn temperatures_and_their_limits_match_lm_sensors() {
    let report = fs::read_to_string(format!("{PROLIANT}/cmd/sensors")).unwrap();
    let mut expected = Vec::new();
    for line in report.lines() {
        let line = line.trim();
        let Some((name, value)) = line.split_once(": ") else {
            continue;
        };
        let value: f64 = match value.parse() {
            Ok(value) => value,
            Err(_) => continue,
        };
        if !name.starts_with("temp") {
            continue;
        }
        if name.ends_with("_input") {
            expected.push((0, 0));
        } else if name.ends_with("_max") {
            expected.last_mut().unwrap().0 = value as i64;
        } else if name.ends_with("_crit") {
            expected.last_mut().unwrap().1 = value as i64;
        }
    }

    let (_, found) = proliant();
    let mut ours: Vec<(i64, i64)> = found
        .iter()
        .filter(|sensor| sensor.kind == Kind::Temperature)
        .map(|sensor| {
            (
                sensor.attributes["max"] as i64,
                sensor.attributes["crit"] as i64,
            )
        })
        .collect();
    expected.sort_unstable();
    ours.sort_unstable();
    assert_eq!(expected.len(), 30);
    assert_eq!(ours, expected);
}

#[test]
fn network_cards_are_told_apart_by_their_slot() {
    let (_, found) = proliant();
    for function in 0..4 {
        sensor(
            &found,
            &format!("hwmon:tg3:0000:02:00.{function}:temp1_input"),
        );
    }
}

#[test]
fn alarms_are_states() {
    let (hwmon, found) = proliant();
    let id = "hwmon:coretemp:coretemp.0:temp1_crit_alarm";
    assert_eq!(sensor(&found, id).value_type, ValueType::State);
    assert_eq!(sensor(&found, id).label, "Package id 0 crit alarm");
    assert_eq!(value(&hwmon, id), Sample::Text("ok".into()));
}

#[test]
fn a_graphics_card_gives_voltage_energy_and_its_power_cap() {
    let (hwmon, found) = proliant();
    let base = "hwmon:i915:0000:86:00.0";

    let energy = format!("{base}:energy1_input");
    assert_eq!(sensor(&found, &energy).value_type, ValueType::Counter);
    assert_eq!(sensor(&found, &energy).unit, "J");
    assert_eq!(value(&hwmon, &energy), Sample::Number(18_704_684.100_769));

    assert_eq!(
        value(&hwmon, &format!("{base}:in0_input")),
        Sample::Number(0.0)
    );
    let cap = format!("{base}:power1_max");
    assert_eq!(value(&hwmon, &cap), Sample::Number(43.0));
    // A rating of 0 means the driver does not know it.
    assert!(!found
        .iter()
        .any(|sensor| sensor.id.as_str().ends_with("power1_rated_max")));
}

/// A machine made up for one test, laid out as a recording.
struct Made(PathBuf);

impl Made {
    fn new(name: &str, files: &[(&str, &str)]) -> Made {
        let root = std::env::temp_dir().join(format!("wyrmwatch-{}-{name}", std::process::id()));
        for (path, text) in files {
            let file = root.join(path);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, format!("{text}\n")).unwrap();
        }
        Made(root)
    }

    fn hwmon(&self) -> (Hwmon, Vec<Sensor>) {
        let mut hwmon = Hwmon::new(Tree::recorded(&self.0));
        let found = hwmon.discover();
        (hwmon, found)
    }
}

impl Drop for Made {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn an_older_driver_keeps_its_files_on_the_device() {
    let made = Made::new(
        "acpi",
        &[
            ("sys/class/hwmon/hwmon0/device.link", "../../../ACPI000D:00"),
            ("sys/class/hwmon/hwmon0/device/name", "power_meter"),
            ("sys/class/hwmon/hwmon0/device/power1_average", "119000000"),
            (
                "sys/class/hwmon/hwmon0/device/power1_average_interval",
                "300000",
            ),
        ],
    );
    let (hwmon, found) = made.hwmon();
    let id = "hwmon:power_meter:ACPI000D:00:power1_average";
    assert_eq!(found.len(), 1);
    assert_eq!(sensor(&found, id).attributes["average_interval_s"], 300.0);
    assert_eq!(value(&hwmon, id), Sample::Number(119.0));
}

#[test]
fn a_disk_the_kernel_numbers_is_named_by_its_slot() {
    let made = Made::new(
        "nvme",
        &[
            ("sys/class/hwmon/hwmon0/name", "nvme"),
            ("sys/class/hwmon/hwmon0/temp1_input", "-5000"),
            ("sys/class/hwmon/hwmon0/device.link", "../../../nvme0"),
            (
                "sys/class/hwmon/hwmon0/device/device.link",
                "../../../0000:05:00.0",
            ),
        ],
    );
    let (hwmon, _) = made.hwmon();
    let id = "hwmon:nvme:0000:05:00.0:temp1_input";
    assert_eq!(value(&hwmon, id), Sample::Number(-5.0));
}

#[test]
fn what_cannot_be_read_is_an_error_and_never_zero() {
    let made = Made::new(
        "bad",
        &[
            ("sys/class/hwmon/hwmon0/name", "odd"),
            ("sys/class/hwmon/hwmon0/fan1_input", ""),
            ("sys/class/hwmon/hwmon0/fan2_input", "900"),
        ],
    );
    let (hwmon, _) = made.hwmon();
    let empty = SensorId::new("hwmon:odd:virtual:fan1_input").unwrap();
    assert_eq!(
        hwmon.read(&empty).unwrap_err().kind(),
        ErrorKind::InvalidData
    );
    fs::remove_file(made.0.join("sys/class/hwmon/hwmon0/fan2_input")).unwrap();
    let gone = SensorId::new("hwmon:odd:virtual:fan2_input").unwrap();
    assert_eq!(hwmon.read(&gone).unwrap_err().kind(), ErrorKind::NotFound);
}

#[test]
fn an_alarm_against_a_limit_nobody_set_is_not_listed() {
    let made = Made::new(
        "unset",
        &[
            ("sys/class/hwmon/hwmon0/name", "board"),
            // Limits left at 0, and the chip complaining about it.
            ("sys/class/hwmon/hwmon0/in1_input", "1000"),
            ("sys/class/hwmon/hwmon0/in1_min", "0"),
            ("sys/class/hwmon/hwmon0/in1_max", "0"),
            ("sys/class/hwmon/hwmon0/in1_alarm", "1"),
            // A real ceiling above a floor of 0.
            ("sys/class/hwmon/hwmon0/in2_input", "720"),
            ("sys/class/hwmon/hwmon0/in2_min", "0"),
            ("sys/class/hwmon/hwmon0/in2_max", "1744"),
            ("sys/class/hwmon/hwmon0/in2_alarm", "0"),
            // A maximum that was set beside a critical limit that was not.
            ("sys/class/hwmon/hwmon0/temp1_input", "40000"),
            ("sys/class/hwmon/hwmon0/temp1_max", "80000"),
            ("sys/class/hwmon/hwmon0/temp1_crit", "0"),
            ("sys/class/hwmon/hwmon0/temp1_max_alarm", "0"),
            ("sys/class/hwmon/hwmon0/temp1_crit_alarm", "1"),
            // No limit files, so nothing to judge the flag by.
            ("sys/class/hwmon/hwmon0/fan1_input", "900"),
            ("sys/class/hwmon/hwmon0/fan1_alarm", "1"),
            // A fault is the chip's own finding and does not depend on a limit.
            ("sys/class/hwmon/hwmon0/fan2_input", "0"),
            ("sys/class/hwmon/hwmon0/fan2_min", "0"),
            ("sys/class/hwmon/hwmon0/fan2_alarm", "0"),
            ("sys/class/hwmon/hwmon0/fan2_fault", "1"),
        ],
    );
    let (hwmon, found) = made.hwmon();
    let flags: Vec<&str> = found
        .iter()
        .filter(|sensor| sensor.value_type == ValueType::State)
        .map(|sensor| sensor.id.as_str().rsplit(':').next().unwrap())
        .collect();
    assert_eq!(
        flags,
        ["fan1_alarm", "fan2_fault", "in2_alarm", "temp1_max_alarm"]
    );
    // The reading and its limits are still sent, for the dashboard to judge.
    let id = "hwmon:board:virtual:in1_input";
    assert_eq!(sensor(&found, id).attributes["max"], 0.0);
    assert_eq!(value(&hwmon, id), Sample::Number(1.0));
}

#[test]
fn a_fans_duty_and_the_intrusion_switch_are_read() {
    let made = Made::new(
        "duty",
        &[
            ("sys/class/hwmon/hwmon0/name", "board"),
            ("sys/class/hwmon/hwmon0/pwm1", "255"),
            ("sys/class/hwmon/hwmon0/pwm1_enable", "5"),
            ("sys/class/hwmon/hwmon0/intrusion0_alarm", "1"),
        ],
    );
    let (hwmon, found) = made.hwmon();
    assert_eq!(found.len(), 2);
    let duty = "hwmon:board:virtual:pwm1";
    assert_eq!(sensor(&found, duty).unit, "%");
    assert_eq!(value(&hwmon, duty), Sample::Number(100.0));
    let switch = "hwmon:board:virtual:intrusion0_alarm";
    assert_eq!(sensor(&found, switch).label, "board intrusion0 alarm");
    assert_eq!(value(&hwmon, switch), Sample::Text("alarm".into()));
}
