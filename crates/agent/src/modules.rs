//! The agent's modules. Each is one source of readings that can be switched on
//! or off, has its own rhythm, and is timed.
//!
//! While someone is looking at this machine in the dashboard, every module that
//! is on is read on every pass. Otherwise only the saved readings are, each at
//! its module's rhythm, so a machine nobody is watching costs next to nothing.

use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use wyrmwatch_core::{Collector, Sample, Sensor, SensorId, Series};

/// The dashboard's choices: seconds between readings by module, 0 for off.
/// A module it does not name is on, at every pass.
pub type Choices = BTreeMap<String, u32>;

const SLOWEST_SECONDS: u32 = 3600;

/// What the dashboard is told about one module.
#[derive(Serialize)]
pub struct Told<'a> {
    name: &'static str,
    /// The first part of the `source` of each of its readings.
    sources: BTreeSet<&'a str>,
    sensors: usize,
    /// What the last full reading of it took.
    cost_ms: f64,
    /// Why it could not look, when there was something there to look at.
    why_not: &'a str,
}

struct Module {
    name: &'static str,
    collector: Box<dyn Collector>,
    found: Vec<Sensor>,
    why_not: String,
    /// Seconds between readings; 0 is off.
    every: u32,
    read_at: Option<Instant>,
    cost_ms: f64,
}

pub struct Modules {
    all: Vec<Module>,
    pass: Duration,
}

impl Modules {
    /// `pass` is how often `read` is to be called.
    pub fn new(sources: Vec<(&'static str, Box<dyn Collector>)>, pass: Duration) -> Modules {
        let every = pass.as_secs() as u32;
        let all = sources.into_iter().map(|(name, collector)| Module {
            name,
            collector,
            found: Vec::new(),
            why_not: String::new(),
            every,
            read_at: None,
            cost_ms: 0.0,
        });
        Modules {
            all: all.collect(),
            pass,
        }
    }

    /// Takes the dashboard's choices and says whether anything changed. Search
    /// again after a change.
    pub fn follow(&mut self, choices: &Choices) -> bool {
        let pass = self.pass.as_secs() as u32;
        let mut changed = false;
        for module in &mut self.all {
            let every = match choices.get(module.name) {
                None => pass,
                Some(0) => 0,
                Some(&every) => every.clamp(pass, SLOWEST_SECONDS),
            };
            if every != module.every {
                module.every = every;
                module.read_at = None;
                changed = true;
            }
        }
        changed
    }

    /// Looks again for what there is to read, and says whether it differs. A
    /// module that is off is not touched at all.
    pub fn search(&mut self) -> bool {
        let mut changed = false;
        for module in &mut self.all {
            let (found, why_not) = if module.every == 0 {
                (Vec::new(), None)
            } else {
                let found = module.collector.discover();
                (found, module.collector.problem())
            };
            let why_not = why_not.unwrap_or_default();
            if !why_not.is_empty() && why_not != module.why_not {
                eprintln!("wyrmwatch-agent: {why_not}");
            }
            changed |= found != module.found;
            module.found = found;
            module.why_not = why_not;
        }
        changed
    }

    /// Every reading there is to be had from the modules that are on.
    pub fn catalogue(&self) -> Vec<&Sensor> {
        self.all.iter().flat_map(|module| &module.found).collect()
    }

    pub fn told(&self) -> Vec<Told<'_>> {
        let told = self.all.iter().map(|module| Told {
            name: module.name,
            sources: module
                .found
                .iter()
                .map(|sensor| sensor.source.split(':').next().unwrap_or_default())
                .collect(),
            sensors: module.found.len(),
            cost_ms: module.cost_ms,
            why_not: &module.why_not,
        });
        told.collect()
    }

    /// One reading of what is due: everything that is on when `saved` is none,
    /// and otherwise only those, from the modules whose turn it is.
    pub fn read(&mut self, saved: Option<&[SensorId]>) -> Vec<Series> {
        let saved: Option<BTreeSet<&SensorId>> = saved.map(|ids| ids.iter().collect());
        let mut series = Vec::new();
        for module in &mut self.all {
            // Half a pass of grace, so that a turn is never put off by a hair.
            let turn = Duration::from_secs(module.every.into()).saturating_sub(self.pass / 2);
            let waiting = saved.is_some()
                && module
                    .read_at
                    .is_some_and(|read_at| read_at.elapsed() < turn);
            if module.every == 0 || waiting {
                continue;
            }
            let wanted: Vec<&Sensor> = module
                .found
                .iter()
                .filter(|sensor| saved.as_ref().map_or(true, |ids| ids.contains(&sensor.id)))
                .collect();
            if wanted.is_empty() {
                continue;
            }
            let started = Instant::now();
            module.collector.refresh();
            series.extend(
                wanted
                    .iter()
                    .filter_map(|sensor| reading(module.collector.as_ref(), &sensor.id)),
            );
            module.read_at = Some(started);
            if saved.is_none() {
                module.cost_ms = (started.elapsed().as_secs_f64() * 10_000.0).round() / 10.0;
            }
        }
        series
    }
}

/// One reading, when there is one.
fn reading(collector: &dyn Collector, id: &SensorId) -> Option<Series> {
    let value = collector.read(id).ok()?;
    if matches!(value, Sample::Number(number) if !number.is_finite()) {
        return None;
    }
    let taken = SystemTime::now().duration_since(UNIX_EPOCH).ok()?;
    Some(Series {
        id: id.clone(),
        points: vec![(taken.as_millis() as u64, value)],
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    use std::io;
    use std::rc::Rc;
    use wyrmwatch_core::{Kind, ValueType};

    const PASS: Duration = Duration::from_secs(10);

    /// Two readings, and a count of how often it was searched and refreshed.
    struct Fake {
        name: &'static str,
        searches: Rc<Cell<u32>>,
        refreshes: Rc<Cell<u32>>,
    }

    impl Collector for Fake {
        fn discover(&mut self) -> Vec<Sensor> {
            self.searches.set(self.searches.get() + 1);
            ["a", "b"]
                .iter()
                .map(|which| Sensor {
                    id: id(&format!("{}:{which}", self.name)),
                    kind: Kind::Count,
                    value_type: ValueType::Gauge,
                    unit: String::new(),
                    label: (*which).to_owned(),
                    source: format!("{}:x", self.name),
                    device: self.name.to_owned(),
                    wraps_at: None,
                    attributes: BTreeMap::new(),
                })
                .collect()
        }

        fn refresh(&mut self) {
            self.refreshes.set(self.refreshes.get() + 1);
        }

        fn read(&self, _: &SensorId) -> io::Result<Sample> {
            Ok(Sample::Number(1.0))
        }
    }

    fn id(text: &str) -> SensorId {
        SensorId::new(text).unwrap()
    }

    type Counts = (Rc<Cell<u32>>, Rc<Cell<u32>>);

    fn two() -> (Modules, Counts, Counts) {
        let make = |name| {
            let counts: Counts = Default::default();
            let fake = Fake {
                name,
                searches: counts.0.clone(),
                refreshes: counts.1.clone(),
            };
            ((name, Box::new(fake) as Box<dyn Collector>), counts)
        };
        let (one, first) = make("one");
        let (two, second) = make("two");
        let mut modules = Modules::new(vec![one, two], PASS);
        assert!(modules.search());
        (modules, first, second)
    }

    fn ids(series: &[Series]) -> Vec<&str> {
        series.iter().map(|series| series.id.as_str()).collect()
    }

    #[test]
    fn everything_is_read_while_watched_and_only_the_saved_otherwise() {
        let (mut modules, _, second) = two();
        assert_eq!(
            ids(&modules.read(None)),
            ["one:a", "one:b", "two:a", "two:b"]
        );
        assert_eq!(second.1.get(), 1);

        let (mut modules, _, second) = two();
        let saved = [id("one:b")];
        assert_eq!(ids(&modules.read(Some(&saved))), ["one:b"]);
        assert_eq!(
            second.1.get(),
            0,
            "a module with nothing saved is left alone"
        );
    }

    #[test]
    fn a_slower_module_waits_its_turn_unless_watched() {
        let (mut modules, _, _) = two();
        assert!(modules.follow(&Choices::from([("one".to_owned(), 60)])));
        let saved = [id("one:a"), id("two:a")];
        assert_eq!(ids(&modules.read(Some(&saved))), ["one:a", "two:a"]);
        // Its turn has not come round again; the other has no rhythm but the pass.
        modules.all[1].read_at = None;
        assert_eq!(ids(&modules.read(Some(&saved))), ["two:a"]);
        assert_eq!(modules.read(None).len(), 4);
    }

    #[test]
    fn a_module_that_is_off_is_neither_searched_nor_read() {
        let (mut modules, first, second) = two();
        let off = Choices::from([("two".to_owned(), 0)]);
        assert!(modules.follow(&off));
        assert!(!modules.follow(&off));
        assert!(modules.search());
        assert_eq!((first.0.get(), second.0.get()), (2, 1));
        assert_eq!(modules.catalogue().len(), 2);
        assert_eq!(ids(&modules.read(None)), ["one:a", "one:b"]);
        assert_eq!(second.1.get(), 0);
        assert!(modules.follow(&Choices::new()), "not named again: back on");
    }

    #[test]
    fn a_rhythm_is_kept_within_bounds_and_the_sources_are_told() {
        let (mut modules, _, _) = two();
        modules.follow(&Choices::from([
            ("one".to_owned(), 1),
            ("two".to_owned(), 90_000),
        ]));
        assert_eq!((modules.all[0].every, modules.all[1].every), (10, 3600));
        let told = modules.told();
        assert_eq!(told[0].sources, BTreeSet::from(["one"]));
        assert_eq!((told[0].name, told[0].sensors), ("one", 2));
    }
}
