//! Temperatures, fans, voltages, currents, power and energy from the kernel's
//! `hwmon` class. The units of the files are set out in the kernel's
//! `Documentation/hwmon/sysfs-interface.rst`.

use std::collections::{BTreeMap, BTreeSet};
use std::io;
use wyrmwatch_core::{Collector, Kind, Sample, Sensor, SensorId, Tree, ValueType};

const CLASS: &str = "sys/class/hwmon";

/// The fixed limits a channel may have, by the end of their file names.
const LIMITS: [&str; 7] = [
    "min",
    "lcrit",
    "max",
    "crit",
    "emergency",
    "cap",
    "rated_max",
];

/// What a channel such as `temp1` measures, its unit, and how many of the
/// file's own units make one of those.
fn measure(prefix: &str) -> Option<(Kind, &'static str, f64)> {
    Some(match prefix {
        "temp" => (Kind::Temperature, "C", 1e3),
        "fan" => (Kind::Fan, "rpm", 1.0),
        "in" => (Kind::Voltage, "V", 1e3),
        "curr" => (Kind::Current, "A", 1e3),
        "power" => (Kind::Power, "W", 1e6),
        "energy" => (Kind::Energy, "J", 1e6),
        "humidity" => (Kind::Percent, "%", 1e3),
        _ => return None,
    })
}

/// How to read one sensor.
enum Source {
    /// An integer in a file, divided down to the sensor's unit.
    Number { path: String, per_unit: f64 },
    /// A file holding 0, or 1 when something is wrong.
    Flag { path: String, raised: &'static str },
}

/// What is said about one sensor, apart from where it is.
struct About {
    kind: Kind,
    value_type: ValueType,
    unit: &'static str,
    label: String,
    attributes: BTreeMap<String, f64>,
}

/// One chip: a `hwmonN` directory.
struct Chip {
    /// The directory its files are in.
    dir: String,
    /// The driver's name for it, such as `coretemp`.
    name: String,
    /// Where it sits, such as `coretemp.0` or a PCI address.
    address: String,
}

pub struct Hwmon {
    tree: Tree,
    sources: BTreeMap<SensorId, Source>,
}

impl Hwmon {
    pub fn new(tree: Tree) -> Hwmon {
        Hwmon {
            tree,
            sources: BTreeMap::new(),
        }
    }

    fn chip(&self, path: &str) -> Option<Chip> {
        // Older drivers, the ACPI power meter among them, keep their files on
        // the device the chip belongs to and not in the chip's own directory.
        let mut dir = path.to_owned();
        if self.tree.read(&format!("{dir}/name")).is_err() {
            dir.push_str("/device");
        }
        let name = self.tree.read(&format!("{dir}/name")).ok()?;
        Some(Chip {
            dir,
            name,
            address: self.address(path),
        })
    }

    /// Where a chip sits. This stays the same across boots; `hwmonN` does not.
    fn address(&self, path: &str) -> String {
        let device = format!("{path}/device");
        let Some(name) = self.tree.link_name(&device) else {
            return "virtual".to_owned();
        };
        // `nvme0` and its like are numbered by the kernel too, so take the slot
        // they are plugged into.
        if !name.contains([':', '.']) {
            if let Some(slot) = self.tree.link_name(&format!("{device}/device")) {
                return slot;
            }
        }
        name
    }

    fn channels(&mut self, chip: &Chip, found: &mut Vec<Sensor>) {
        // ("temp", 1) -> what follows "temp1_" in each of its file names
        let mut channels: BTreeMap<(String, u32), BTreeSet<String>> = BTreeMap::new();
        for file in self.tree.list(&chip.dir) {
            // A fan's duty is the one reading with no `_input`: just `pwm1`.
            if file
                .strip_prefix("pwm")
                .is_some_and(|n| n.parse::<u32>().is_ok())
            {
                self.duty(chip, &file, found);
                continue;
            }
            let Some((channel, attribute)) = file.split_once('_') else {
                continue;
            };
            let prefix = channel.trim_end_matches(|c: char| c.is_ascii_digit());
            if let Ok(number) = channel[prefix.len()..].parse() {
                channels
                    .entry((prefix.to_owned(), number))
                    .or_default()
                    .insert(attribute.to_owned());
            }
        }
        for ((prefix, number), attributes) in &channels {
            // A chassis intrusion switch reads nothing: it only has its flag.
            if prefix == "intrusion" && attributes.contains("alarm") {
                let channel = format!("{prefix}{number}");
                let label = format!("{} {channel}", chip.name);
                self.flag(chip, &channel, "alarm", "alarm", &label, found);
            } else if let Some(measure) = measure(prefix) {
                self.channel(
                    chip,
                    &format!("{prefix}{number}"),
                    measure,
                    attributes,
                    found,
                );
            }
        }
    }

    fn channel(
        &mut self,
        chip: &Chip,
        channel: &str,
        (kind, unit, per_unit): (Kind, &'static str, f64),
        attributes: &BTreeSet<String>,
        found: &mut Vec<Sensor>,
    ) {
        let file = |attribute: &str| format!("{}/{channel}_{attribute}", chip.dir);
        let label = self
            .tree
            .read(&file("label"))
            .unwrap_or_else(|_| format!("{} {channel}", chip.name));
        let value_type = if kind == Kind::Energy {
            ValueType::Counter
        } else {
            ValueType::Gauge
        };

        let mut limits = BTreeMap::new();
        for limit in LIMITS.iter().filter(|limit| attributes.contains(**limit)) {
            if let Ok(value) = number(&self.tree, &file(limit), per_unit) {
                // Drivers write 0 for a rating they do not know.
                if !(*limit == "rated_max" && value == 0.0) {
                    limits.insert((*limit).to_owned(), value);
                }
            }
        }

        let about = |kind, value_type, unit, label, attributes| About {
            kind,
            value_type,
            unit,
            label,
            attributes,
        };

        let readings: Vec<&str> = ["input", "average"]
            .into_iter()
            .filter(|reading| attributes.contains(*reading))
            .collect();

        for reading in &readings {
            let mut facts = limits.clone();
            if *reading == "average" {
                if let Ok(seconds) = number(&self.tree, &file("average_interval"), 1e3) {
                    facts.insert("average_interval_s".to_owned(), seconds);
                }
            }
            let source = Source::Number {
                path: file(reading),
                per_unit,
            };
            let about = about(kind, value_type, unit, label.clone(), facts);
            self.add(chip, &format!("{channel}_{reading}"), about, source, found);
        }

        // A limit with no reading beside it, such as a graphics card's power
        // cap, is still a fact about the machine: report it on its own.
        if readings.is_empty() {
            for limit in limits.keys() {
                let source = Source::Number {
                    path: file(limit),
                    per_unit,
                };
                let label = format!("{label} {limit}");
                let about = about(kind, ValueType::Gauge, unit, label, BTreeMap::new());
                self.add(chip, &format!("{channel}_{limit}"), about, source, found);
            }
        }

        for flag in attributes {
            let raised = match flag.rsplit('_').next() {
                Some("alarm") => "alarm",
                Some("fault") => "fault",
                _ => continue,
            };
            if raised == "alarm" && never_set(flag, &limits) {
                continue;
            }
            self.flag(chip, channel, flag, raised, &label, found);
        }
    }

    fn flag(
        &mut self,
        chip: &Chip,
        channel: &str,
        flag: &str,
        raised: &'static str,
        label: &str,
        found: &mut Vec<Sensor>,
    ) {
        let what = format!("{channel}_{flag}");
        let source = Source::Flag {
            path: format!("{}/{what}", chip.dir),
            raised,
        };
        let about = About {
            kind: Kind::State,
            value_type: ValueType::State,
            unit: "",
            label: format!("{label} {}", flag.replace('_', " ")),
            attributes: BTreeMap::new(),
        };
        self.add(chip, &what, about, source, found);
    }

    /// The share of full power a fan is being given: 0 to 255 in the file.
    fn duty(&mut self, chip: &Chip, file: &str, found: &mut Vec<Sensor>) {
        let source = Source::Number {
            path: format!("{}/{file}", chip.dir),
            per_unit: 2.55,
        };
        let about = About {
            kind: Kind::Percent,
            value_type: ValueType::Gauge,
            unit: "%",
            label: format!("{} {file}", chip.name),
            attributes: BTreeMap::new(),
        };
        self.add(chip, file, about, source, found);
    }

    /// Lists one sensor. Should two chips share a name and an address, the
    /// second is numbered, so that neither is lost.
    fn add(
        &mut self,
        chip: &Chip,
        what: &str,
        about: About,
        source: Source,
        found: &mut Vec<Sensor>,
    ) {
        let base = format!("hwmon:{}:{}:{what}", chip.name, chip.address);
        let mut text = base.clone();
        for copy in 2.. {
            // A driver name that cannot be part of an id is left out.
            let Ok(id) = SensorId::new(&text) else {
                return;
            };
            if !self.sources.contains_key(&id) {
                self.sources.insert(id.clone(), source);
                found.push(Sensor {
                    id,
                    kind: about.kind,
                    value_type: about.value_type,
                    unit: about.unit.to_owned(),
                    label: about.label,
                    source: format!("hwmon:{}", chip.name),
                    device: chip.address.clone(),
                    wraps_at: None,
                    attributes: about.attributes,
                });
                return;
            }
            text = format!("{base}#{copy}");
        }
    }
}

/// Whether an alarm flag is judged against a limit that nobody set. Some boards
/// leave limits at 0, and the chip then raises the alarm for good. A channel
/// with no limit files gives no way to tell, so its flags are kept.
fn never_set(flag: &str, limits: &BTreeMap<String, f64>) -> bool {
    let all_zero = !limits.is_empty() && limits.values().all(|value| *value == 0.0);
    // A ceiling of 0 is no ceiling, whatever the channel's other limits say.
    let no_ceiling = ["max", "crit", "emergency"]
        .iter()
        .any(|name| flag == format!("{name}_alarm") && limits.get(*name) == Some(&0.0));
    all_zero || no_ceiling
}

fn number(tree: &Tree, path: &str, per_unit: f64) -> io::Result<f64> {
    let text = tree.read(path)?;
    let raw: i64 = text
        .parse()
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "not a number"))?;
    Ok(raw as f64 / per_unit)
}

impl Collector for Hwmon {
    fn discover(&mut self) -> Vec<Sensor> {
        self.sources.clear();
        let mut chips = self.tree.list(CLASS);
        // hwmon2 before hwmon10
        chips.sort_by_key(|name| (name.len(), name.clone()));
        let mut found = Vec::new();
        for name in chips {
            if let Some(chip) = self.chip(&format!("{CLASS}/{name}")) {
                self.channels(&chip, &mut found);
            }
        }
        found
    }

    fn read(&self, id: &SensorId) -> io::Result<Sample> {
        let source = self
            .sources
            .get(id)
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "not discovered"))?;
        match source {
            Source::Number { path, per_unit } => {
                number(&self.tree, path, *per_unit).map(Sample::Number)
            }
            Source::Flag { path, raised } => match self.tree.read(path)?.as_str() {
                "0" => Ok(Sample::Text("ok".to_owned())),
                "1" => Ok(Sample::Text((*raised).to_owned())),
                _ => Err(io::Error::new(io::ErrorKind::InvalidData, "not a flag")),
            },
        }
    }
}
