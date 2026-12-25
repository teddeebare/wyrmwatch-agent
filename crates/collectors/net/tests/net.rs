use std::fs;
use std::path::PathBuf;
use wyrmwatch_core::{Collector, Sample, Scanner, Sensor, SensorId, Snapshot, Tree};
use wyrmwatch_net::Network;

const PROLIANT: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../../fixtures/hpe-proliant-dl380-gen9"
);

/// A machine made up for one test, laid out as a recording.
struct Made(PathBuf);

impl Made {
    fn new(name: &str, files: &[(&str, &str)]) -> Made {
        let root =
            std::env::temp_dir().join(format!("wyrmwatch-net-{}-{name}", std::process::id()));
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

#[test]
fn interfaces_and_protocols_report_what_the_kernel_counted() {
    let mut net = Snapshot::new(Network::new(Tree::recorded(PROLIANT)));
    let found = net.discover();
    let file = format!("{PROLIANT}/sys/class/net/eno1/statistics/rx_bytes");
    let bytes: f64 = fs::read_to_string(file).unwrap().trim().parse().unwrap();
    assert_eq!(number(&net, "net:eno1:received_bytes"), bytes);
    assert_eq!(listed(&found, "net:lo:", ""), 0);
    assert_eq!(number(&net, "net:sockets:tcp_in_use"), 30.0);
    assert_eq!(number(&net, "net:sockets:tcp_retransmitted"), 99_271.0);
    assert!(listed(&found, "net:", ":link_changes") >= 8);
}

#[test]
fn a_link_that_is_down_has_no_speed() {
    let made = Made::new(
        "down",
        &[
            ("sys/class/net/eth0/operstate", "down"),
            ("sys/class/net/eth0/speed", "-1"),
            ("sys/class/net/eth1/operstate", "up"),
            ("sys/class/net/eth1/speed", "1000"),
            ("sys/class/net/veth12/operstate", "up"),
        ],
    );
    let mut net = Snapshot::new(Network::new(Tree::recorded(&made.0)));
    let found = net.discover();
    assert_eq!(listed(&found, "net:", ":link_speed"), 1);
    assert_eq!(number(&net, "net:eth1:link_speed"), 125e6);
    assert_eq!(listed(&found, "net:veth", ""), 0);
    assert_eq!(text(&net, "net:eth0:state"), "down");
}
