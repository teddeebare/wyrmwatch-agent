//! What the agent and the poller have in common: the sensor model, the
//! lifecycle an agent moves through, and what a collector must do. No code for
//! any particular hardware lives here.
//!
//! The wire format is described in `docs/PROTOCOL.md`.

pub mod collector;
pub mod sensor;
pub mod snapshot;
pub mod state;
pub mod tree;

pub use collector::Collector;
pub use sensor::{IdError, Kind, Sample, Sensor, SensorId, Series, ValueType};
pub use snapshot::{Measure, Scan, Scanner, Snapshot};
pub use state::State;
pub use tree::Tree;
