//! Disks and what is built on them: each drive's traffic, software RAID, ZFS
//! pools and mounted filesystems. SMART, which has to be asked of the drive
//! itself, is not here.

mod filesystems;

pub use filesystems::{live_space, Space, Usage};
use wyrmwatch_core::{Measure, Sample, Scan, Scanner, Tree};

/// The longest a drive's own name may be to go into an id.
const MAX_KEY_BYTES: usize = 150;

/// The columns of a drive's `stat` file that are reported: which one, what it
/// is called, and how many of the file's own units make one reported. Sectors there are always 512 bytes
/// and times are in milliseconds.
const COLUMNS: [(usize, &str, Measure, f64); 13] = [
    (0, "reads", Measure::COUNT_TOTAL, 1.0),
    (2, "read_bytes", Measure::BYTES_TOTAL, 1.0 / 512.0),
    (3, "read_time", Measure::SECONDS_TOTAL, 1000.0),
    (4, "writes", Measure::COUNT_TOTAL, 1.0),
    (6, "written_bytes", Measure::BYTES_TOTAL, 1.0 / 512.0),
    (7, "write_time", Measure::SECONDS_TOTAL, 1000.0),
    (8, "requests_in_flight", Measure::COUNT, 1.0),
    (9, "busy_time", Measure::SECONDS_TOTAL, 1000.0),
    (10, "queued_time", Measure::SECONDS_TOTAL, 1000.0),
    (11, "discards", Measure::COUNT_TOTAL, 1.0),
    (13, "discarded_bytes", Measure::BYTES_TOTAL, 1.0 / 512.0),
    (15, "flushes", Measure::COUNT_TOTAL, 1.0),
    (16, "flush_time", Measure::SECONDS_TOTAL, 1000.0),
];

pub struct Disks {
    tree: Tree,
    /// How to ask how full a filesystem is; `None` for a recording.
    space: Option<Space>,
}

impl Disks {
    pub fn new(tree: Tree, space: Option<Space>) -> Disks {
        Disks { tree, space }
    }

    fn drives(&self, out: &mut Scan) {
        for name in self.tree.list("sys/block") {
            if ["loop", "ram", "sr", "fd"]
                .iter()
                .any(|p| name.starts_with(p))
            {
                continue;
            }
            let dir = format!("sys/block/{name}");
            let read = |file: &str| self.tree.read(&format!("{dir}/{file}")).ok();
            let sectors = read("size").and_then(|text| text.parse::<f64>().ok());
            // An empty slot, such as an unused network block device.
            let Some(sectors) = sectors.filter(|sectors| *sectors > 0.0) else {
                continue;
            };
            let key = read("wwid")
                .or_else(|| read("device/wwid"))
                .or_else(|| read("dm/name"))
                .map(|text| text.split_whitespace().collect::<Vec<_>>().join("_"))
                .filter(|key| !key.is_empty() && key.len() <= MAX_KEY_BYTES)
                .unwrap_or_else(|| name.clone());
            let mut add = |what, measure, value| {
                out.add("disk", &key, &name, what, measure, value);
            };
            add("size", Measure::BYTES, Sample::Number(sectors * 512.0));
            if let Some(model) = read("device/model").filter(|m| !m.trim().is_empty()) {
                add(
                    "model",
                    Measure::TEXT,
                    Sample::Text(model.trim().to_owned()),
                );
            }
            let stat = read("stat").unwrap_or_default();
            let columns: Vec<Option<f64>> = stat
                .split_ascii_whitespace()
                .map(|word| word.parse().ok())
                .collect();
            for (column, what, measure, per_unit) in COLUMNS {
                if let Some(Some(value)) = columns.get(column) {
                    add(what, measure, Sample::Number(value / per_unit));
                }
            }
        }
    }

    /// Linux software RAID.
    fn arrays(&self, out: &mut Scan) {
        for name in self.tree.list("sys/block") {
            let read = |file: &str| self.tree.read(&format!("sys/block/{name}/md/{file}")).ok();
            out.text("raid", &name, "state", Measure::STATE, read("array_state"));
            let degraded = read("degraded").and_then(|text| text.parse().ok());
            out.number("raid", &name, "missing_disks", Measure::COUNT, degraded);
            out.text(
                "raid",
                &name,
                "activity",
                Measure::STATE,
                read("sync_action"),
            );
        }
    }

    /// Whether each ZFS pool is `ONLINE`, `DEGRADED` or worse.
    fn pools(&self, out: &mut Scan) {
        for pool in self.tree.list("proc/spl/kstat/zfs") {
            let state = self.tree.read(&format!("proc/spl/kstat/zfs/{pool}/state"));
            out.text("zfs", &pool, "state", Measure::STATE, state.ok());
        }
    }
}

impl Scanner for Disks {
    fn scan(&self) -> Scan {
        let mut out = Scan::default();
        self.drives(&mut out);
        self.arrays(&mut out);
        self.pools(&mut out);
        filesystems::scan(&self.tree, self.space, &mut out);
        out
    }
}
