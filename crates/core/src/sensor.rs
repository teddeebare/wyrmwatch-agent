//! Everything an agent reads is a sensor. There are no special cases for CPU
//! or memory in the protocol: a CPU temperature, a fan, a disk's SMART
//! attribute and an interface's error count are all sensors.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt;

const MAX_ID_BYTES: usize = 200;

/// What a sensor measures.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Temperature,
    Fan,
    Voltage,
    Current,
    Power,
    Energy,
    Percent,
    Bytes,
    Rate,
    /// Time spent or passed, in seconds.
    Time,
    /// How fast something is clocked, in hertz.
    Frequency,
    Count,
    State,
    Text,
}

/// How a sensor's values behave.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ValueType {
    /// A value now. Averaged when history is thinned.
    Gauge,
    /// A running total that only grows. Sent raw; the dashboard works out the
    /// rate, so a missed report loses resolution and no data.
    Counter,
    /// One of a fixed set of values, such as a RAID array's health.
    State,
    /// Free text.
    Text,
}

/// Why a sensor id was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IdError {
    Empty,
    TooLong,
    /// A control character, or whitespace at either end.
    BadCharacter,
}

impl fmt::Display for IdError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            IdError::Empty => f.write_str("a sensor id cannot be empty"),
            IdError::TooLong => write!(f, "a sensor id is at most {MAX_ID_BYTES} bytes"),
            IdError::BadCharacter => {
                f.write_str("a sensor id has no control characters or edge whitespace")
            }
        }
    }
}

impl std::error::Error for IdError {}

/// A sensor's stable identity.
///
/// Kernel numbering is not stable (`hwmon0` and `hwmon1` swap between boots),
/// so an id says what the sensor is, not where the kernel put it:
/// `hwmon:coretemp:coretemp.0:temp1_input`, `smart:<serial>:temperature`,
/// `net:eth0:rx_errors`. The parts, joined by `:`, are there to keep ids apart
/// and readable. Nothing takes an id apart again: a part may hold a `:` itself,
/// as a PCI address does.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct SensorId(String);

impl SensorId {
    pub fn new(text: &str) -> Result<Self, IdError> {
        if text.is_empty() {
            return Err(IdError::Empty);
        }
        if text.len() > MAX_ID_BYTES {
            return Err(IdError::TooLong);
        }
        if text.chars().any(char::is_control) || text.trim() != text {
            return Err(IdError::BadCharacter);
        }
        Ok(SensorId(text.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl TryFrom<String> for SensorId {
    type Error = IdError;

    fn try_from(text: String) -> Result<Self, IdError> {
        SensorId::new(&text)
    }
}

impl From<SensorId> for String {
    fn from(id: SensorId) -> String {
        id.0
    }
}

impl fmt::Display for SensorId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// One entry in the catalogue an agent reports after discovery.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Sensor {
    pub id: SensorId,
    pub kind: Kind,
    pub value_type: ValueType,
    /// `C`, `rpm`, `V`, `A`, `W`, `J`, `%`, `B`, `B/s`, `s`, `Hz`, or empty for a
    /// count or a state.
    pub unit: String,
    /// What a person sees: "Package id 0", "Fan 2", "Disk sda".
    pub label: String,
    /// Which collector read it, and where on the device.
    pub source: String,
    /// The thing it belongs to: the machine, a disk, a NIC, a power supply.
    pub device: String,
    /// For a counter that wraps round: the value after which it starts again at
    /// zero. Without it a wrap would look like a huge fall.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wraps_at: Option<f64>,
    /// What the hardware says about this sensor that does not change: limits
    /// such as `max` and `crit`, in `unit`. A name ending in `_s` is in seconds.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub attributes: BTreeMap<String, f64>,
}

/// A reading: a number, or text for a state or text sensor.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Sample {
    Number(f64),
    Text(String),
}

/// Readings of one sensor, as `[unix milliseconds, value]` pairs.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Series {
    pub id: SensorId,
    pub points: Vec<(u64, Sample)>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_say_what_a_sensor_is() {
        for good in [
            "hwmon:coretemp:Package id 0:temp1_input",
            "smart:S3Z9NB0K123456:temperature",
            "net:eth0:rx_errors",
            "a",
        ] {
            assert!(SensorId::new(good).is_ok(), "{good}");
        }
    }

    #[test]
    fn ids_that_cannot_be_trusted_are_refused() {
        assert_eq!(SensorId::new(""), Err(IdError::Empty));
        assert_eq!(SensorId::new(&"x".repeat(201)), Err(IdError::TooLong));
        assert_eq!(SensorId::new(" fan"), Err(IdError::BadCharacter));
        assert_eq!(SensorId::new("fan "), Err(IdError::BadCharacter));
        assert_eq!(SensorId::new("fan\n1"), Err(IdError::BadCharacter));
        assert!(SensorId::new(&"x".repeat(200)).is_ok());
    }

    #[test]
    fn a_bad_id_is_refused_when_read_from_json() {
        assert!(serde_json::from_str::<SensorId>("\"net:eth0:rx_errors\"").is_ok());
        assert!(serde_json::from_str::<SensorId>("\"\"").is_err());
    }

    #[test]
    fn a_series_is_pairs_of_time_and_value() {
        let series = Series {
            id: SensorId::new("hwmon:coretemp:Package id 0:temp1_input").unwrap(),
            points: vec![(1_700_000_000_000, Sample::Number(51.0))],
        };
        let json = serde_json::to_string(&series).unwrap();
        assert_eq!(
            json,
            r#"{"id":"hwmon:coretemp:Package id 0:temp1_input","points":[[1700000000000,51.0]]}"#
        );
        assert_eq!(serde_json::from_str::<Series>(&json).unwrap(), series);
    }

    #[test]
    fn a_state_reading_is_text() {
        let json = r#"{"id":"raid:md0:state","points":[[1,"clean"],[2,"degraded"]]}"#;
        let series: Series = serde_json::from_str(json).unwrap();
        assert_eq!(series.points[1].1, Sample::Text("degraded".into()));
    }

    #[test]
    fn kinds_and_types_use_plain_lowercase_names() {
        assert_eq!(
            serde_json::to_string(&Kind::Temperature).unwrap(),
            "\"temperature\""
        );
        assert_eq!(
            serde_json::to_string(&ValueType::Counter).unwrap(),
            "\"counter\""
        );
    }
}
