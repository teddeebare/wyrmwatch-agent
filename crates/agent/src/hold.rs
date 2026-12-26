//! Readings of the sensors the dashboard saves, held in memory until it says it
//! has them. Everything else is sent as it is read and never kept.
//!
//! The dashboard says which sensors and for how long; the agent has limits of
//! its own on both, and on how much it will hold.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use wyrmwatch_core::{Sample, SensorId, Series};
use wyrmwatch_link::Hold;

const MOST_SENSORS: usize = 50;
const LONGEST_SECONDS: u64 = 72 * 3600;
/// Across all sensors: about 10 MB.
const MOST_POINTS: usize = 200_000;
/// Points of one sensor in one report. The dashboard takes no more.
const BATCH: usize = 100;

#[derive(Default)]
pub struct Held {
    hold: Hold,
    /// Oldest first.
    waiting: BTreeMap<SensorId, VecDeque<(u64, Sample)>>,
}

fn within_limits(mut hold: Hold) -> Hold {
    hold.sensors.truncate(MOST_SENSORS);
    hold.seconds = hold.seconds.min(LONGEST_SECONDS);
    hold
}

impl Held {
    pub fn new(hold: Hold) -> Held {
        Held {
            hold: within_limits(hold),
            waiting: BTreeMap::new(),
        }
    }

    /// The sensors being held, and for how long.
    pub fn hold(&self) -> &Hold {
        &self.hold
    }

    /// Takes the dashboard's list, and says whether it changed. What was held
    /// of a sensor no longer on it is dropped.
    pub fn follow(&mut self, hold: Hold) -> bool {
        let hold = within_limits(hold);
        if hold == self.hold {
            return false;
        }
        self.waiting.retain(|id, _| hold.sensors.contains(id));
        self.hold = hold;
        true
    }

    /// Adds this pass's readings of the listed sensors, then lets go of the
    /// oldest where there is too much, or it is too old.
    pub fn add(&mut self, current: &[Series], now_ms: u64) {
        for series in current {
            if self.hold.sensors.contains(&series.id) {
                let queue = self.waiting.entry(series.id.clone()).or_default();
                queue.extend(series.points.iter().cloned());
            }
        }
        let oldest = now_ms.saturating_sub(self.hold.seconds * 1000);
        let each = MOST_POINTS / self.hold.sensors.len().max(1);
        for queue in self.waiting.values_mut() {
            while queue.len() > each || queue.front().is_some_and(|point| point.0 < oldest) {
                queue.pop_front();
            }
        }
    }

    /// What to send: every current reading, and for the listed sensors the
    /// oldest still waiting before it.
    pub fn report(&self, current: &[Series]) -> Vec<Series> {
        let mut waiting: BTreeMap<&SensorId, &VecDeque<(u64, Sample)>> = self
            .waiting
            .iter()
            .filter(|(_, queue)| !queue.is_empty())
            .collect();
        let mut report: Vec<Series> = current
            .iter()
            .map(|series| match waiting.remove(&series.id) {
                None => series.clone(),
                Some(queue) => {
                    let mut points: Vec<_> = queue.iter().take(BATCH - 1).cloned().collect();
                    for point in &series.points {
                        if !points.iter().any(|held| held.0 == point.0) {
                            points.push(point.clone());
                        }
                    }
                    Series {
                        id: series.id.clone(),
                        points,
                    }
                }
            })
            .collect();
        // A sensor that has stopped reading may still have readings to deliver.
        report.extend(waiting.into_iter().map(|(id, queue)| Series {
            id: id.clone(),
            points: queue.iter().take(BATCH).cloned().collect(),
        }));
        report
    }

    /// The dashboard has saved what was in this report.
    pub fn saved(&mut self, report: &[Series]) {
        for series in report {
            if let Some(queue) = self.waiting.get_mut(&series.id) {
                let sent: BTreeSet<u64> = series.points.iter().map(|point| point.0).collect();
                queue.retain(|point| !sent.contains(&point.0));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOUR: u64 = 3600;

    fn id(text: &str) -> SensorId {
        SensorId::new(text).unwrap()
    }

    fn pass(time: u64) -> Vec<Series> {
        ["a", "b"]
            .iter()
            .map(|name| Series {
                id: id(name),
                points: vec![(time, Sample::Number(time as f64))],
            })
            .collect()
    }

    fn chosen(names: &[&str], seconds: u64) -> Held {
        Held::new(Hold {
            sensors: names.iter().map(|name| id(name)).collect(),
            seconds,
        })
    }

    fn times(report: &[Series], name: &str) -> Vec<u64> {
        let series = report.iter().find(|series| series.id == id(name));
        series.map_or_else(Vec::new, |s| s.points.iter().map(|point| point.0).collect())
    }

    /// One pass as the agent makes it; `delivered` is whether it was saved.
    fn turn(held: &mut Held, time: u64, delivered: bool) -> Vec<Series> {
        let current = pass(time);
        held.add(&current, time);
        let report = held.report(&current);
        if delivered {
            held.saved(&report);
        }
        report
    }

    #[test]
    fn only_the_listed_sensors_are_held_until_saved() {
        let mut held = chosen(&["a"], HOUR);
        turn(&mut held, 1, false);
        turn(&mut held, 2, false);
        let report = turn(&mut held, 3, true);
        assert_eq!(times(&report, "a"), [1, 2, 3]);
        assert_eq!(times(&report, "b"), [3]);
        assert_eq!(times(&turn(&mut held, 4, true), "a"), [4]);
    }

    #[test]
    fn a_long_gap_goes_in_batches_oldest_first_with_the_current_reading() {
        let mut held = chosen(&["a"], HOUR);
        for time in 1..=250 {
            turn(&mut held, time, false);
        }
        let first = times(&turn(&mut held, 251, true), "a");
        assert_eq!(
            (first.len(), first[0], first[98], first[99]),
            (100, 1, 99, 251)
        );
        let second = times(&turn(&mut held, 252, true), "a");
        assert_eq!((second[0], second[99]), (100, 252));
        let third = times(&turn(&mut held, 253, true), "a");
        assert_eq!((third[0], third.len()), (199, 53)); // 199 to 250, and 253
        assert_eq!(times(&turn(&mut held, 254, true), "a"), [254]);
    }

    #[test]
    fn what_is_too_old_or_too_much_is_let_go() {
        let mut held = chosen(&["a"], 60);
        turn(&mut held, 1_000, false);
        turn(&mut held, 70_000, false);
        assert_eq!(
            times(&turn(&mut held, 80_000, false), "a"),
            [70_000, 80_000]
        );

        let mut held = chosen(&["a"], u64::MAX);
        assert_eq!(held.hold().seconds, LONGEST_SECONDS);
        for time in 0..MOST_POINTS as u64 + 5 {
            held.add(&pass(time)[..1], time);
        }
        assert_eq!(times(&held.report(&[]), "a")[0], 5);
    }

    #[test]
    fn a_sensor_that_stops_reading_still_delivers_what_it_had() {
        let mut held = chosen(&["a"], HOUR);
        turn(&mut held, 1, false);
        assert_eq!(times(&held.report(&[]), "a"), [1]);
    }

    #[test]
    fn a_new_list_drops_what_is_no_longer_on_it() {
        let mut held = chosen(&["a", "b"], HOUR);
        turn(&mut held, 1, false);
        let list = Hold {
            sensors: vec![id("b")],
            seconds: HOUR,
        };
        assert!(held.follow(list.clone()));
        assert!(!held.follow(list));
        let report = turn(&mut held, 2, true);
        assert_eq!(times(&report, "a"), [2]);
        assert_eq!(times(&report, "b"), [1, 2]);
    }
}
