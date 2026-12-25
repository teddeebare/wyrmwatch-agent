//! Where the memory has gone, what the kernel has had to do to find more, and
//! the errors the memory controllers have counted.

use crate::number;
use wyrmwatch_core::{Measure, Scan, Tree};

pub(crate) fn scan(tree: &Tree, out: &mut Scan) {
    breakdown(tree, out);
    arc(tree, out);
    paging(tree, out);
    errors(tree, out);
}

/// Every line of `/proc/meminfo`, under the kernel's own names.
fn breakdown(tree: &Tree, out: &mut Scan) {
    let Ok(text) = tree.read("proc/meminfo") else {
        return;
    };
    for line in text.lines() {
        let Some((name, rest)) = line.split_once(':') else {
            continue;
        };
        let mut words = rest.split_ascii_whitespace();
        let Some(Ok(value)) = words.next().map(str::parse::<f64>) else {
            continue;
        };
        // "kB" means KiB here. Without it the line is a count of pages.
        let (measure, value) = match words.next() {
            Some("kB") => (Measure::BYTES, value * 1024.0),
            _ => (Measure::COUNT, value),
        };
        out.number("memory", "memory", name, measure, Some(value));
    }
}

/// The ZFS cache, which the kernel counts as used memory although most of it
/// is given back when something else needs it.
fn arc(tree: &Tree, out: &mut Scan) {
    let Ok(text) = tree.read("proc/spl/kstat/zfs/arcstats") else {
        return;
    };
    for line in text.lines() {
        let mut words = line.split_ascii_whitespace();
        let (Some(name), Some(_), Some(value)) = (words.next(), words.next(), words.next()) else {
            continue;
        };
        let measure = match name {
            "size" | "c" | "c_min" | "c_max" => Measure::BYTES,
            "hits" | "misses" => Measure::COUNT_TOTAL,
            _ => continue,
        };
        out.number("memory", "zfs_arc", name, measure, value.parse().ok());
    }
}

/// Signs of running short: faults, swapping and processes killed for memory.
fn paging(tree: &Tree, out: &mut Scan) {
    let Ok(text) = tree.read("proc/vmstat") else {
        return;
    };
    for (name, value) in text.lines().filter_map(|line| line.split_once(' ')) {
        let what = match name {
            "pgfault" => "page_faults",
            "pgmajfault" => "major_page_faults",
            "pswpin" => "pages_swapped_in",
            "pswpout" => "pages_swapped_out",
            "oom_kill" => "out_of_memory_kills",
            _ => continue,
        };
        let value = value.parse().ok();
        out.number("memory", "memory", what, Measure::COUNT_TOTAL, value);
    }
}

/// Corrected and uncorrected errors, by controller and by module (EDAC).
fn errors(tree: &Tree, out: &mut Scan) {
    const EDAC: &str = "sys/devices/system/edac/mc";
    let numbered = |name: &str, prefix: &str| {
        let rest = name.strip_prefix(prefix);
        rest.is_some_and(|n| n.parse::<u32>().is_ok())
    };
    for controller in tree.list(EDAC) {
        if !numbered(&controller, "mc") {
            continue;
        }
        let dir = format!("{EDAC}/{controller}");
        for (file, what) in [
            ("ce_count", "corrected_errors"),
            ("ue_count", "uncorrected_errors"),
        ] {
            let count = number(tree, &format!("{dir}/{file}"));
            out.number("memory", &controller, what, Measure::COUNT_TOTAL, count);
        }
        for module in tree.list(&dir) {
            // Modules are `dimm0` or, with some drivers, `rank0`.
            if !numbered(&module, "dimm") && !numbered(&module, "rank") {
                continue;
            }
            let device = format!("{controller}/{module}");
            let slot = tree.read(&format!("{dir}/{module}/dimm_label")).ok();
            out.text("memory", &device, "slot", Measure::TEXT, slot);
            for (file, what) in [
                ("dimm_ce_count", "corrected_errors"),
                ("dimm_ue_count", "uncorrected_errors"),
            ] {
                let count = number(tree, &format!("{dir}/{module}/{file}"));
                out.number("memory", &device, what, Measure::COUNT_TOTAL, count);
            }
        }
    }
}
