//! What the agent and the poller have in common: the sensor model and the
//! lifecycle an agent moves through. No hardware code lives here.
//!
//! The wire format is described in `docs/PROTOCOL.md`.

pub mod sensor;
pub mod state;

pub use sensor::{IdError, Kind, Sample, Sensor, SensorId, Series, ValueType};
pub use state::State;
