//! The energy used by processors and memory, from the kernel's `powercap` class
//! (RAPL, on Intel and AMD).
//!
//! These are running totals in the hardware. They are sent as they are, so the
//! dashboard can work out the average power between any two readings without
//! missing what happened in between. Only root can read them.

use std::collections::BTreeMap;
use std::io;
use wyrmwatch_core::{Collector, Kind, Sample, Sensor, SensorId, Tree, ValueType};

const CLASS: &str = "sys/class/powercap";

/// The files count in millionths: microjoules and microwatts.
const PER_UNIT: f64 = 1e6;

pub struct Powercap {
    tree: Tree,
    /// Each sensor's energy counter file.
    sources: BTreeMap<SensorId, String>,
}

impl Powercap {
    pub fn new(tree: Tree) -> Powercap {
        Powercap {
            tree,
            sources: BTreeMap::new(),
        }
    }

    /// One zone, such as `intel-rapl:0:1`: domain 1 of package 0, under the
    /// `intel-rapl` control. `None` for anything that is not an energy counter.
    fn zone(&self, zone: &str) -> Option<(String, Sensor)> {
        let (control, _) = zone.split_once(':')?;
        let dir = format!("{CLASS}/{zone}");
        if !self.tree.list(&dir).iter().any(|file| file == "energy_uj") {
            return None;
        }

        // The zone's name after its parents': "package-0", "dram". Every
        // package has a "dram", so its own name is not enough.
        let mut names = Vec::new();
        let mut at = zone;
        while let Some((above, _)) = at.rsplit_once(':') {
            names.insert(0, self.tree.read(&format!("{CLASS}/{at}/name")).ok()?);
            at = above;
        }

        let sensor = Sensor {
            id: SensorId::new(&format!("powercap:{control}:{}:energy_uj", names.join(":"))).ok()?,
            kind: Kind::Energy,
            value_type: ValueType::Counter,
            unit: "J".to_owned(),
            label: format!("{} energy", names.join(" ")),
            source: format!("powercap:{control}"),
            device: names.first()?.clone(),
            wraps_at: self.number(&format!("{dir}/max_energy_range_uj")).ok(),
            attributes: self.limits(&dir),
        };
        Some((format!("{dir}/energy_uj"), sensor))
    }

    /// The power limits set on a zone, in watts, named as the kernel names them.
    fn limits(&self, dir: &str) -> BTreeMap<String, f64> {
        (0..)
            .map_while(|n| {
                let name = self.tree.read(&format!("{dir}/constraint_{n}_name"));
                Some((n, name.ok()?))
            })
            .filter_map(|(n, name)| {
                let file = format!("{dir}/constraint_{n}_power_limit_uw");
                Some((format!("{name}_limit"), self.number(&file).ok()?))
            })
            .collect()
    }

    fn number(&self, path: &str) -> io::Result<f64> {
        let raw: u64 = self
            .tree
            .read(path)?
            .parse()
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "not a number"))?;
        Ok(raw as f64 / PER_UNIT)
    }
}

impl Collector for Powercap {
    fn discover(&mut self) -> Vec<Sensor> {
        self.sources.clear();
        let mut found = Vec::new();
        for zone in self.tree.list(CLASS) {
            if let Some((path, sensor)) = self.zone(&zone) {
                self.sources.insert(sensor.id.clone(), path);
                found.push(sensor);
            }
        }
        found
    }

    fn read(&self, id: &SensorId) -> io::Result<Sample> {
        let path = self
            .sources
            .get(id)
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "not discovered"))?;
        self.number(path).map(Sample::Number)
    }
}
