//! Time each processor has spent in each mode, its clock and its throttling,
//! and what the scheduler has counted.

use crate::number;
use wyrmwatch_core::{Measure, Scan, Tree};

/// The columns of a `cpu` line in `/proc/stat`. The two after these, guest
/// time, are already part of `user` and `nice`.
const MODES: [&str; 8] = [
    "user", "nice", "system", "idle", "iowait", "irq", "softirq", "steal",
];

/// `/proc/stat` counts in `USER_HZ`, which is 100 to programs on every common
/// architecture.
const TICKS_PER_SECOND: f64 = 100.0;

pub(crate) fn scan(tree: &Tree, out: &mut Scan) {
    let model = tree.read("proc/cpuinfo").ok().and_then(|text| {
        let line = text.lines().find(|l| l.starts_with("model name"))?;
        Some(line.split_once(':')?.1.trim().to_owned())
    });
    out.text("cpu", "cpu", "model", Measure::TEXT, model);

    let Ok(stat) = tree.read("proc/stat") else {
        return;
    };
    for line in stat.lines() {
        let mut words = line.split_ascii_whitespace();
        let Some(name) = words.next() else { continue };
        // "cpu" is all of them together; "cpu0" and on are each one.
        if let Some(index) = name.strip_prefix("cpu") {
            for (mode, ticks) in MODES.into_iter().zip(words) {
                let seconds = ticks.parse::<f64>().ok().map(|t| t / TICKS_PER_SECOND);
                let what = format!("{mode}_time");
                out.number("cpu", name, &what, Measure::SECONDS_TOTAL, seconds);
            }
            if !index.is_empty() {
                each(tree, name, out);
            }
            continue;
        }
        let (what, measure) = match name {
            "intr" => ("interrupts", Measure::COUNT_TOTAL),
            "ctxt" => ("context_switches", Measure::COUNT_TOTAL),
            "processes" => ("processes_started", Measure::COUNT_TOTAL),
            "procs_running" => ("processes_running", Measure::COUNT),
            "procs_blocked" => ("processes_blocked", Measure::COUNT),
            _ => continue,
        };
        let value = words.next().and_then(|word| word.parse().ok());
        out.number("system", "system", what, measure, value);
    }
}

/// What only a single processor has.
fn each(tree: &Tree, name: &str, out: &mut Scan) {
    let dir = format!("sys/devices/system/cpu/{name}");
    let clock = number(tree, &format!("{dir}/cpufreq/scaling_cur_freq")).map(|khz| khz * 1e3);
    out.number("cpu", name, "clock", Measure::HERTZ, clock);
    for (file, what) in [
        ("core_throttle_count", "core_throttles"),
        ("package_throttle_count", "package_throttles"),
    ] {
        let count = number(tree, &format!("{dir}/thermal_throttle/{file}"));
        out.number("cpu", name, what, Measure::COUNT_TOTAL, count);
    }
}
