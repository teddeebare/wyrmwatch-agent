//! For sources where many figures come out of one file, such as
//! `/proc/meminfo`: the files are read once a pass, not once a sensor.

use crate::{Collector, Kind, Sample, Sensor, SensorId, ValueType};
use std::collections::BTreeMap;
use std::io;

/// What a sensor measures, how its values behave, and its unit.
#[derive(Debug, Clone, Copy)]
pub struct Measure(pub Kind, pub ValueType, pub &'static str);

impl Measure {
    pub const BYTES: Measure = Measure(Kind::Bytes, ValueType::Gauge, "B");
    pub const BYTES_TOTAL: Measure = Measure(Kind::Bytes, ValueType::Counter, "B");
    pub const COUNT: Measure = Measure(Kind::Count, ValueType::Gauge, "");
    pub const COUNT_TOTAL: Measure = Measure(Kind::Count, ValueType::Counter, "");
    pub const SECONDS: Measure = Measure(Kind::Time, ValueType::Gauge, "s");
    pub const SECONDS_TOTAL: Measure = Measure(Kind::Time, ValueType::Counter, "s");
    pub const PERCENT: Measure = Measure(Kind::Percent, ValueType::Gauge, "%");
    pub const HERTZ: Measure = Measure(Kind::Frequency, ValueType::Gauge, "Hz");
    pub const BYTES_PER_SECOND: Measure = Measure(Kind::Rate, ValueType::Gauge, "B/s");
    pub const STATE: Measure = Measure(Kind::State, ValueType::State, "");
    pub const TEXT: Measure = Measure(Kind::Text, ValueType::Text, "");
}

/// One look at a source: every sensor it saw, with its value. What could not
/// be read is left out, so it has no reading and is never a zero.
#[derive(Debug, Default)]
pub struct Scan {
    found: Vec<(Sensor, Sample)>,
}

impl Scan {
    /// Notes the sensor `source:key:what`, belonging to `device`. The key is
    /// whatever names the device for good, which may differ from what the
    /// kernel calls it today.
    pub fn add(
        &mut self,
        source: &str,
        key: &str,
        device: &str,
        what: &str,
        Measure(kind, value_type, unit): Measure,
        value: Sample,
    ) {
        let Ok(id) = SensorId::new(&format!("{source}:{key}:{what}")) else {
            return;
        };
        let sensor = Sensor {
            id,
            kind,
            value_type,
            unit: unit.to_owned(),
            label: what.replace('_', " "),
            source: source.to_owned(),
            device: device.to_owned(),
            wraps_at: None,
            attributes: BTreeMap::new(),
        };
        self.found.push((sensor, value));
    }

    /// A figure for a device whose name is its key. Nothing is noted when
    /// there is no figure.
    pub fn number(
        &mut self,
        source: &str,
        device: &str,
        what: &str,
        measure: Measure,
        value: Option<f64>,
    ) {
        if let Some(value) = value {
            let value = Sample::Number(value);
            self.add(source, device, device, what, measure, value);
        }
    }

    /// A state or a piece of text, likewise. Empty text is no reading.
    pub fn text(
        &mut self,
        source: &str,
        device: &str,
        what: &str,
        measure: Measure,
        value: Option<String>,
    ) {
        if let Some(value) = value.filter(|value| !value.is_empty()) {
            let value = Sample::Text(value);
            self.add(source, device, device, what, measure, value);
        }
    }
}

/// A source that is looked at all in one go.
pub trait Scanner {
    fn scan(&self) -> Scan;
}

/// Makes a `Collector` of a `Scanner`: it keeps what the last look saw.
pub struct Snapshot<S> {
    scanner: S,
    values: BTreeMap<SensorId, Sample>,
}

impl<S: Scanner> Snapshot<S> {
    pub fn new(scanner: S) -> Snapshot<S> {
        Snapshot {
            scanner,
            values: BTreeMap::new(),
        }
    }
}

impl<S: Scanner> Collector for Snapshot<S> {
    fn discover(&mut self) -> Vec<Sensor> {
        self.values.clear();
        let mut sensors = Vec::new();
        for (sensor, value) in self.scanner.scan().found {
            if self.values.insert(sensor.id.clone(), value).is_none() {
                sensors.push(sensor);
            }
        }
        sensors
    }

    fn refresh(&mut self) {
        let found = self.scanner.scan().found.into_iter();
        self.values = found.map(|(sensor, value)| (sensor.id, value)).collect();
    }

    fn read(&self, id: &SensorId) -> io::Result<Sample> {
        self.values
            .get(id)
            .cloned()
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "not there to read"))
    }
}
