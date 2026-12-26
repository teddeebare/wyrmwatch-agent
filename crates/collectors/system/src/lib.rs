//! What the machine as a whole is doing: processor time and clocks, memory and
//! its errors, load, pressure, and errors on the PCI bus. Every figure is one
//! the kernel reports; rates and percentages are left to whoever holds the
//! history.

mod memory;
mod processor;

use wyrmwatch_core::{Measure, Scan, Scanner, Tree};

/// One area of the machine, so that each can be switched on its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Part {
    /// Processor time and clocks, load and pressure.
    Processor,
    Memory,
    /// Errors on the PCI Express bus.
    Expansion,
}

pub struct System {
    tree: Tree,
    /// Every part when none is named.
    only: Option<Part>,
}

impl System {
    pub fn new(tree: Tree) -> System {
        System { tree, only: None }
    }

    pub fn part(tree: Tree, only: Part) -> System {
        System {
            tree,
            only: Some(only),
        }
    }
}

impl Scanner for System {
    fn scan(&self) -> Scan {
        let wanted = |part| self.only.map_or(true, |only| only == part);
        let mut out = Scan::default();
        if wanted(Part::Processor) {
            processor::scan(&self.tree, &mut out);
            overview(&self.tree, &mut out);
            pressure(&self.tree, &mut out);
        }
        if wanted(Part::Memory) {
            memory::scan(&self.tree, &mut out);
        }
        if wanted(Part::Expansion) {
            pci(&self.tree, &mut out);
        }
        out
    }
}

/// The number a file holds.
fn number(tree: &Tree, path: &str) -> Option<f64> {
    tree.read(path).ok()?.trim().parse().ok()
}

fn overview(tree: &Tree, out: &mut Scan) {
    let device = "system";
    // The nth word of a file.
    let word = |path: &str, nth: usize| {
        let text = tree.read(path).ok()?;
        text.split_ascii_whitespace().nth(nth).map(str::to_owned)
    };
    let figure = |path: &str, nth: usize| word(path, nth)?.parse::<f64>().ok();

    let uptime = figure("proc/uptime", 0);
    out.number("system", device, "uptime", Measure::SECONDS, uptime);
    for (nth, what) in ["load_1m", "load_5m", "load_15m"].into_iter().enumerate() {
        let load = figure("proc/loadavg", nth);
        out.number("system", device, what, Measure::COUNT, load);
    }
    // "1/389": running and existing threads.
    let threads = word("proc/loadavg", 3).and_then(|w| w.split_once('/')?.1.parse().ok());
    out.number("system", device, "threads", Measure::COUNT, threads);
    let files = figure("proc/sys/fs/file-nr", 0);
    out.number("system", device, "open_files", Measure::COUNT, files);
    let kernel = tree.read("proc/sys/kernel/osrelease").ok();
    out.text("system", device, "kernel", Measure::TEXT, kernel);
    let os = tree.read("etc/os-release").ok().and_then(|text| {
        let name = text.lines().find_map(|l| l.strip_prefix("PRETTY_NAME="))?;
        Some(name.trim_matches('"').to_owned())
    });
    out.text("system", device, "os", Measure::TEXT, os);
}

/// Pressure stall information: how much of the time work was held up waiting.
fn pressure(tree: &Tree, out: &mut Scan) {
    for resource in ["cpu", "memory", "io"] {
        let Ok(text) = tree.read(&format!("proc/pressure/{resource}")) else {
            continue;
        };
        for line in text.lines() {
            let mut words = line.split_ascii_whitespace();
            // "some" or "full", then name=value pairs.
            let Some(share) = words.next() else { continue };
            for (name, value) in words.filter_map(|w| w.split_once('=')) {
                let Ok(value) = value.parse::<f64>() else {
                    continue;
                };
                let (what, measure, value) = match name {
                    "total" => (
                        format!("{share}_stalled_time"),
                        Measure::SECONDS_TOTAL,
                        value / 1e6,
                    ),
                    average => (format!("{share}_{average}"), Measure::PERCENT, value),
                };
                out.number("pressure", resource, &what, measure, Some(value));
            }
        }
    }
}

/// Errors the PCI Express bus has counted against each device.
fn pci(tree: &Tree, out: &mut Scan) {
    for address in tree.list("sys/bus/pci/devices") {
        for (file, line, what) in [
            ("aer_dev_correctable", "TOTAL_ERR_COR", "correctable_errors"),
            ("aer_dev_nonfatal", "TOTAL_ERR_NONFATAL", "nonfatal_errors"),
            ("aer_dev_fatal", "TOTAL_ERR_FATAL", "fatal_errors"),
        ] {
            let Ok(text) = tree.read(&format!("sys/bus/pci/devices/{address}/{file}")) else {
                continue;
            };
            let total = text
                .lines()
                .find_map(|l| l.strip_prefix(line)?.trim().parse().ok());
            out.number("pci", &address, what, Measure::COUNT_TOTAL, total);
        }
    }
}
