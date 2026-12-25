use std::fs;
use std::path::PathBuf;
use wyrmwatch_core::{Collector, Sample, Scanner, Sensor, SensorId, Snapshot, Tree};
use wyrmwatch_system::System;

const PROLIANT: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../../fixtures/hpe-proliant-dl380-gen9"
);

/// A machine made up for one test, laid out as a recording.
struct Made(PathBuf);

impl Made {
    fn new(name: &str, files: &[(&str, &str)]) -> Made {
        let root =
            std::env::temp_dir().join(format!("wyrmwatch-system-{}-{name}", std::process::id()));
        let made = Made(root);
        for (path, text) in files {
            made.write(path, text);
        }
        made
    }

    fn write(&self, path: &str, text: &str) {
        let file = self.0.join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, format!("{text}\n")).unwrap();
    }
}

impl Drop for Made {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn number<S: Scanner>(source: &Snapshot<S>, id: &str) -> f64 {
    match source.read(&SensorId::new(id).unwrap()) {
        Ok(Sample::Number(value)) => value,
        other => panic!("{id}: {other:?}"),
    }
}

fn text<S: Scanner>(source: &Snapshot<S>, id: &str) -> String {
    match source.read(&SensorId::new(id).unwrap()) {
        Ok(Sample::Text(value)) => value,
        other => panic!("{id}: {other:?}"),
    }
}

fn listed(found: &[Sensor], start: &str, end: &str) -> usize {
    found
        .iter()
        .filter(|s| s.id.as_str().starts_with(start) && s.id.as_str().ends_with(end))
        .count()
}

fn proliant() -> (Snapshot<System>, Vec<Sensor>) {
    let mut system = Snapshot::new(System::new(Tree::recorded(PROLIANT)));
    let found = system.discover();
    (system, found)
}

/// The first number after `name` on its own line of a recorded file.
fn recorded(file: &str, name: &str) -> f64 {
    let text = fs::read_to_string(format!("{PROLIANT}/{file}")).unwrap();
    let line = text
        .lines()
        .find_map(|line| line.strip_prefix(name))
        .unwrap();
    line.split_whitespace().next().unwrap().parse().unwrap()
}

#[test]
fn every_processor_reports_its_time_clock_and_throttling() {
    let (system, found) = proliant();
    for what in [
        ":idle_time",
        ":clock",
        ":core_throttles",
        ":package_throttles",
    ] {
        let each = if what == ":idle_time" { 49 } else { 48 };
        assert_eq!(listed(&found, "cpu:", what), each, "{what}");
    }
    let ticks = recorded("proc/stat", "cpu0 ");
    assert_eq!(number(&system, "cpu:cpu0:user_time"), ticks / 100.0);
    assert!(text(&system, "cpu:cpu:model").contains("Xeon"));
}

#[test]
fn memory_is_broken_down_under_the_kernels_names() {
    let (system, found) = proliant();
    let total = recorded("proc/meminfo", "MemTotal:");
    assert_eq!(number(&system, "memory:memory:MemTotal"), total * 1024.0);
    let pages = found.iter().find(|s| s.label == "HugePages Total").unwrap();
    assert_eq!(pages.unit, "");
    assert!(number(&system, "memory:zfs_arc:size") > 0.0);
    assert_eq!(number(&system, "memory:memory:out_of_memory_kills"), 0.0);
}

#[test]
fn memory_errors_are_counted_for_each_module() {
    let (system, found) = proliant();
    assert_eq!(listed(&found, "memory:mc", "/dimm0:corrected_errors"), 4);
    assert_eq!(listed(&found, "memory:mc", ":slot"), 6);
    assert_eq!(number(&system, "memory:mc0:uncorrected_errors"), 0.0);
    assert!(text(&system, "memory:mc0/dimm0:slot").contains("DIMM"));
}

#[test]
fn the_bus_pressure_and_load_are_reported() {
    let (system, found) = proliant();
    assert_eq!(listed(&found, "pci:", ":correctable_errors"), 39);
    assert_eq!(listed(&found, "pci:", ":fatal_errors"), 39);
    let stalled = number(&system, "pressure:memory:some_stalled_time");
    assert!((stalled - 250.939_086).abs() < 1e-6, "{stalled}");
    assert_eq!(
        number(&system, "system:system:uptime"),
        recorded("proc/uptime", "")
    );
    assert!(number(&system, "system:system:threads") > 0.0);
}

#[test]
fn a_fresh_look_replaces_the_old_one_and_what_has_gone_is_not_zero() {
    let made = Made::new("fresh", &[("proc/meminfo", "MemFree: 4 kB")]);
    let mut system = Snapshot::new(System::new(Tree::recorded(&made.0)));
    assert_eq!(system.discover().len(), 1);
    let id = "memory:memory:MemFree";
    assert_eq!(number(&system, id), 4096.0);
    made.write("proc/meminfo", "MemFree: 8 kB");
    system.refresh();
    assert_eq!(number(&system, id), 8192.0);
    fs::remove_file(made.0.join("proc/meminfo")).unwrap();
    system.refresh();
    assert!(system.read(&SensorId::new(id).unwrap()).is_err());
}
