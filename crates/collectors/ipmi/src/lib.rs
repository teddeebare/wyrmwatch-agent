//! Sensors and power from a management controller: an HPE iLO, a Dell iDRAC or
//! any other BMC, asked over the kernel's IPMI device. Needs root.

mod bmc;
#[cfg(target_os = "linux")]
mod device;
mod sdr;
mod states;

pub use bmc::{Bmc, Recorded, Request};
#[cfg(target_os = "linux")]
pub use device::Device;

use bmc::data;
use sdr::{Analog, Record};
use std::collections::btree_map::Entry;
use std::collections::BTreeMap;
use std::io;
use wyrmwatch_core::{Collector, Kind, Sample, Sensor, SensorId, ValueType};

/// The four figures DCMI gives, and where each starts in its answer.
const POWER: [(&str, &str, usize); 4] = [
    ("power", "Server power", 1),
    ("power_minimum", "Server power minimum", 3),
    ("power_maximum", "Server power maximum", 5),
    ("power_average", "Server power average", 7),
];

/// How to read one sensor.
enum Source {
    Number {
        number: u8,
        lun: u8,
        analog: std::rc::Rc<Analog>,
    },
    States {
        number: u8,
        lun: u8,
        event_type: u8,
        sensor_type: u8,
    },
    /// Where a figure starts in the answer to the power request.
    Power(usize),
}

pub struct Ipmi {
    bmc: Box<dyn Bmc>,
    sources: BTreeMap<SensorId, Source>,
    problem: Option<String>,
}

impl Ipmi {
    pub fn new(bmc: Box<dyn Bmc>) -> Ipmi {
        Ipmi {
            bmc,
            sources: BTreeMap::new(),
            problem: None,
        }
    }

    /// Lists one sensor under its name. A second with the same name is
    /// numbered, so that neither is lost.
    fn add(&mut self, key: &str, mut sensor: Sensor, source: Source, found: &mut Vec<Sensor>) {
        let base = format!("ipmi:{key}");
        let mut text = base.clone();
        for copy in 2.. {
            let Ok(id) = SensorId::new(&text) else {
                return;
            };
            if let Entry::Vacant(free) = self.sources.entry(id) {
                sensor.id = free.key().clone();
                free.insert(source);
                found.push(sensor);
                return;
            }
            text = format!("{base}#{copy}");
        }
    }

    fn record(&mut self, record: Record, found: &mut Vec<Sensor>) {
        let sensor = Sensor {
            id: SensorId::new("ipmi").expect("a fixed id"),
            kind: Kind::State,
            value_type: ValueType::State,
            unit: String::new(),
            label: record.name.clone(),
            source: "ipmi".to_owned(),
            device: device(record.entity),
            wraps_at: None,
            attributes: BTreeMap::new(),
        };
        let (number, lun) = (record.number, record.lun);
        let states = Source::States {
            number,
            lun,
            event_type: record.event_type,
            sensor_type: record.sensor_type,
        };
        let Some(analog) = record.analog else {
            self.add(&record.name, sensor, states, found);
            return;
        };

        let (kind, unit) = measure(&analog, record.sensor_type);
        let value = Sensor {
            kind,
            value_type: if kind == Kind::Energy {
                ValueType::Counter
            } else {
                ValueType::Gauge
            },
            unit: unit.to_owned(),
            attributes: analog
                .limits
                .iter()
                .map(|(name, value)| ((*name).to_owned(), *value))
                .collect(),
            ..sensor.clone()
        };
        let source = Source::Number {
            number,
            lun,
            analog: analog.into(),
        };
        self.add(&record.name, value, source, found);
        // Some give a number and states at once: a power supply's watts, and
        // whether it has failed.
        if record.event_type != 0x01 {
            let state = Sensor {
                label: format!("{} state", record.name),
                ..sensor
            };
            self.add(&format!("{}:state", record.name), state, states, found);
        }
    }

    /// The DCMI power figures, where the controller offers them.
    fn power(&mut self, found: &mut Vec<Sensor>) {
        let Ok(answer) = power(&*self.bmc) else {
            return;
        };
        // The period the minimum, maximum and average are taken over, in ms.
        let period = u32::from_le_bytes([answer[13], answer[14], answer[15], answer[16]]);
        for (key, label, at) in POWER {
            let mut attributes = BTreeMap::new();
            if key != "power" {
                attributes.insert("window_s".to_owned(), f64::from(period) / 1000.0);
            }
            let sensor = Sensor {
                id: SensorId::new("ipmi").expect("a fixed id"),
                kind: Kind::Power,
                value_type: ValueType::Gauge,
                unit: "W".to_owned(),
                label: label.to_owned(),
                source: "ipmi:dcmi".to_owned(),
                device: "system".to_owned(),
                wraps_at: None,
                attributes,
            };
            self.add(&format!("dcmi:{key}"), sensor, Source::Power(at), found);
        }
    }

    /// The reading bytes of one sensor, when the controller has a reading.
    fn reading(&self, number: u8, lun: u8) -> io::Result<Vec<u8>> {
        let reading = data(&*self.bmc, Request::Reading { number, lun })?;
        match reading.get(1) {
            // Scanning on (bit 6) and the reading not unavailable (bit 5).
            Some(flags) if flags & 0x60 == 0x40 => Ok(reading),
            _ => Err(io::Error::new(
                io::ErrorKind::NotFound,
                "the controller has no reading for it",
            )),
        }
    }
}

/// The answer to the power request, once checked.
fn power(bmc: &dyn Bmc) -> io::Result<Vec<u8>> {
    let answer = data(bmc, Request::Power)?;
    match answer[..] {
        // DCMI's mark first, and bit 6 of the last byte: measuring is on.
        [0xdc, .., state] if answer.len() >= 18 && state & 0x40 != 0 => Ok(answer),
        _ => Err(io::Error::new(
            io::ErrorKind::NotFound,
            "no power measurement",
        )),
    }
}

/// What a number is, from its unit's number in the specification.
fn measure(analog: &Analog, sensor_type: u8) -> (Kind, &'static str) {
    match analog.unit {
        _ if analog.percent && sensor_type == 0x04 => (Kind::Fan, "%"),
        _ if analog.percent => (Kind::Percent, "%"),
        1 => (Kind::Temperature, "C"),
        4 => (Kind::Voltage, "V"),
        5 => (Kind::Current, "A"),
        6 => (Kind::Power, "W"),
        7 => (Kind::Energy, "J"),
        18 => (Kind::Fan, "rpm"),
        _ => (Kind::Count, ""),
    }
}

/// The part of the machine a sensor belongs to, from its entity id.
fn device(entity: u8) -> String {
    match entity {
        0x03 | 0x41 => "processor",
        0x04 | 0x1a => "drive bay",
        0x08 | 0x20 => "memory",
        0x0a => "power supply",
        0x1d | 0x1e => "fan",
        0x28 => "battery",
        0x37 | 0x40 => "air inlet",
        _ => "system",
    }
    .to_owned()
}

impl Collector for Ipmi {
    fn discover(&mut self) -> Vec<Sensor> {
        self.sources.clear();
        self.problem = None;
        let mut found = Vec::new();
        match sdr::read_repository(&*self.bmc) {
            Ok(records) => {
                for record in records.iter().flat_map(|record| sdr::decode(record)) {
                    self.record(record, &mut found);
                }
            }
            Err(error) => self.problem = Some(format!("ipmi: {error}")),
        }
        self.power(&mut found);
        found
    }

    fn read(&self, id: &SensorId) -> io::Result<Sample> {
        let source = self
            .sources
            .get(id)
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "not discovered"))?;
        match source {
            Source::Number {
                number,
                lun,
                analog,
            } => {
                let reading = self.reading(*number, *lun)?;
                Ok(Sample::Number(analog.convert(reading[0])))
            }
            Source::States {
                number,
                lun,
                event_type,
                sensor_type,
            } => {
                let reading = self.reading(*number, *lun)?;
                // Bytes three and four; the top bit of the fourth is not a state.
                let low = *reading.get(2).ok_or(io::ErrorKind::InvalidData)?;
                let high = reading.get(3).copied().unwrap_or(0) & 0x7f;
                let bits = u16::from_le_bytes([low, high]);
                Ok(Sample::Text(states::describe(
                    *event_type,
                    *sensor_type,
                    bits,
                )))
            }
            Source::Power(at) => {
                let answer = power(&*self.bmc)?;
                let watts = u16::from_le_bytes([answer[*at], answer[at + 1]]);
                Ok(Sample::Number(f64::from(watts)))
            }
        }
    }

    fn problem(&self) -> Option<String> {
        self.problem.clone()
    }
}
