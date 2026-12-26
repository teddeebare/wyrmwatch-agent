use std::fs;
use std::path::PathBuf;
use wyrmwatch_core::{Collector, Sample, Scanner, Sensor, SensorId, Snapshot, Tree};
use wyrmwatch_disk::{Disks, Usage};

const PROLIANT: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../../fixtures/hpe-proliant-dl380-gen9"
);

/// A machine made up for one test, laid out as a recording.
struct Made(PathBuf);

impl Made {
    fn new(name: &str, files: &[(&str, &str)]) -> Made {
        let root =
            std::env::temp_dir().join(format!("wyrmwatch-disk-{}-{name}", std::process::id()));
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
fn drives_report_their_traffic_and_the_array_its_health() {
    let mut disks = Snapshot::new(Disks::new(Tree::recorded(PROLIANT), None));
    let found = disks.discover();
    let file = |name: &str| fs::read_to_string(format!("{PROLIANT}/sys/block/sda/{name}")).unwrap();
    let sectors: f64 = file("size").trim().parse().unwrap();
    assert_eq!(number(&disks, "disk:sda:size"), sectors * 512.0);
    let stat = file("stat");
    let read: f64 = stat.split_whitespace().nth(2).unwrap().parse().unwrap();
    assert_eq!(number(&disks, "disk:sda:read_bytes"), read * 512.0);
    assert_eq!(text(&disks, "raid:md0:state"), "clean");
    assert_eq!(number(&disks, "raid:md0:missing_disks"), 0.0);
    // The optical drive is not a disk.
    assert_eq!(listed(&found, "disk:sr", ""), 0);
}

fn half_full(_: &str) -> std::io::Result<Usage> {
    Ok(Usage {
        size: 100.0,
        free: 50.0,
        available: 45.0,
        files: 10.0,
        files_free: 9.0,
    })
}

#[test]
fn only_local_filesystems_are_asked_how_full_they_are() {
    let mounts = [
        "/dev/sda2 / ext4 rw,relatime 0 0",
        "/dev/sda2 /bound ext4 rw 0 0",
        "/dev/sdb1 /with\\040space xfs ro,noatime 0 0",
        "systemd-1 /share autofs rw 0 0",
        "//nas.example.com/share /share cifs rw 0 0",
        "tank/data@nightly /snapshot zfs ro 0 0",
        "proc /proc proc rw 0 0",
    ]
    .join("\n");
    let made = Made::new(
        "mounts",
        &[
            ("proc/mounts", mounts.as_str()),
            ("proc/spl/kstat/zfs/tank/state", "DEGRADED"),
        ],
    );
    let mut disks = Snapshot::new(Disks::new(Tree::recorded(&made.0), Some(half_full)));
    let found = disks.discover();
    assert_eq!(number(&disks, "filesystem:/:available"), 45.0);
    assert_eq!(text(&disks, "filesystem:/with space:access"), "read-only");
    assert_eq!(text(&disks, "filesystem:/share:type"), "cifs");
    // Sized: the two local ones. Not the share, the snapshot or the bind mount.
    assert_eq!(listed(&found, "filesystem:", ":size"), 2);
    assert_eq!(listed(&found, "filesystem:", ":access"), 3);
    assert_eq!(text(&disks, "zfs:tank:state"), "DEGRADED");
}

#[test]
fn a_sandboxed_service_reports_the_machines_mounts_not_its_own() {
    let made = Made::new(
        "sandbox",
        &[
            ("proc/1/mounts", "/dev/sda2 / ext4 rw,relatime 0 0"),
            ("proc/mounts", "/dev/sda2 / ext4 ro,relatime 0 0"),
        ],
    );
    let mut disks = Snapshot::new(Disks::new(Tree::recorded(&made.0), None));
    disks.discover();
    assert_eq!(text(&disks, "filesystem:/:access"), "read-write");
}
