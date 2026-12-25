//! What every source of sensors does: list what is there, then read it.

use crate::{Sample, Sensor, SensorId};
use std::io;

/// A source of sensors on the machine the agent runs on.
pub trait Collector {
    /// Looks at the machine and lists what this source can read.
    fn discover(&mut self) -> Vec<Sensor>;

    /// Called before each pass of reads, for a source that reads whole files at
    /// once.
    fn refresh(&mut self) {}

    /// Reads one sensor that the last `discover` listed. An error means there
    /// is no reading. It is never reported as zero.
    fn read(&self, id: &SensorId) -> io::Result<Sample>;

    /// Why the last `discover` could not look, when there was something there
    /// to look at.
    fn problem(&self) -> Option<String> {
        None
    }
}
