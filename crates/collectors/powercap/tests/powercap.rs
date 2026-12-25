use wyrmwatch_core::{Collector, Sample, ValueType};
use wyrmwatch_core::{Sensor, Tree};
use wyrmwatch_powercap::Powercap;

const PROLIANT: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../../fixtures/hpe-proliant-dl380-gen9"
);

fn proliant() -> (Powercap, Vec<Sensor>) {
    let mut powercap = Powercap::new(Tree::recorded(PROLIANT));
    let found = powercap.discover();
    (powercap, found)
}

#[test]
fn each_processor_and_its_memory_are_counted_apart() {
    let (_, found) = proliant();
    let mut ids: Vec<&str> = found.iter().map(|sensor| sensor.id.as_str()).collect();
    ids.sort_unstable();
    assert_eq!(
        ids,
        [
            "powercap:intel-rapl:package-0:dram:energy_uj",
            "powercap:intel-rapl:package-0:energy_uj",
            "powercap:intel-rapl:package-1:dram:energy_uj",
            "powercap:intel-rapl:package-1:energy_uj",
        ]
    );
}

#[test]
fn a_counter_is_sent_as_it_is_with_where_it_wraps() {
    let (powercap, found) = proliant();
    let package = found
        .iter()
        .find(|sensor| sensor.id.as_str() == "powercap:intel-rapl:package-0:energy_uj")
        .unwrap();
    assert_eq!(package.value_type, ValueType::Counter);
    assert_eq!(package.unit, "J");
    assert_eq!(package.label, "package-0 energy");
    assert_eq!(package.device, "package-0");
    assert_eq!(package.wraps_at, Some(262_143.328_850));
    assert!(package.attributes.contains_key("long_term_limit"));
    assert_eq!(
        powercap.read(&package.id).unwrap(),
        Sample::Number(108_541.540_980)
    );
}
