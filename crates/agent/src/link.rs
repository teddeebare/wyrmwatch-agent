//! Joining a dashboard, and reporting to it every ten seconds.
//!
//! Readings of the sensors the dashboard saves are held until it says it has
//! them (see `hold.rs`); the rest are sent as they are read.

use std::io;
use std::path::Path;
use std::thread::sleep;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use wyrmwatch_core::{Collector, Sample, Sensor, Series};
use wyrmwatch_link::{
    parse_fingerprint, private_directory, private_file, Dashboard, Error, Hold, Identity,
};

use crate::hold::Held;

const PASS: Duration = Duration::from_secs(10);
/// How often to look again for sensors that came or went.
const RESCAN: Duration = Duration::from_secs(600);
/// How often to ask whether an admin has answered.
const ASK_AGAIN: Duration = Duration::from_secs(30);

const VERSION: &str = env!("CARGO_PKG_VERSION");

fn platform() -> String {
    format!("{} {}", std::env::consts::OS, std::env::consts::ARCH)
}

/// The machine's name, kept to what the dashboard accepts.
pub fn plain_name(text: &str) -> String {
    let name: String = text
        .trim()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || " ._-".contains(*c))
        .skip_while(|c| !c.is_ascii_alphanumeric())
        .take(63)
        .collect();
    if name.is_empty() {
        "machine".to_owned()
    } else {
        name
    }
}

pub fn host_name() -> String {
    let name = std::fs::read_to_string("/proc/sys/kernel/hostname")
        .ok()
        .or_else(|| std::env::var("COMPUTERNAME").ok());
    plain_name(&name.unwrap_or_default())
}

fn open(state: &Path, address: &str, fingerprint: &str) -> io::Result<Dashboard> {
    let fingerprint = parse_fingerprint(fingerprint).ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "a certificate fingerprint is 64 hex digits, as the dashboard shows it",
        )
    })?;
    Dashboard::new(address, fingerprint, Identity::open(state)?)
}

/// Remembers which dashboard to report to, and asks it to let this machine in.
pub fn join(state: &Path, address: &str, fingerprint: &str, name: &str) -> io::Result<()> {
    private_directory(state)?;
    let dashboard = open(state, address, fingerprint)?;
    let answer = dashboard
        .enrol(name, VERSION, &platform())
        .map_err(|error| io::Error::other(error.to_string()))?;
    let settings = format!("{address}\n{fingerprint}\n{name}\n");
    private_file(&state.join("dashboard"), settings.as_bytes())?;
    println!("asked to join as \"{name}\": {}", answer.state);
    println!(
        "this machine's fingerprint: {}",
        dashboard.identity().short_id()
    );
    println!("approve it in the dashboard once you see the same there, then start `run`");
    Ok(())
}

/// Says something once, not every ten seconds for as long as it lasts.
#[derive(Default)]
struct Log(String);

impl Log {
    fn say(&mut self, what: String) {
        if self.0 != what {
            eprintln!("wyrmwatch-agent: {what}");
            self.0 = what;
        }
    }
}

fn wait_for_approval(dashboard: &Dashboard, name: &str, once: bool, log: &mut Log) -> bool {
    loop {
        match dashboard.enrol(name, VERSION, &platform()) {
            Ok(answer) if answer.state == "approved" => return true,
            Ok(answer) => log.say(format!("not approved yet: {}", answer.state)),
            Err(error) => log.say(error.to_string()),
        }
        if once {
            return false;
        }
        sleep(ASK_AGAIN);
    }
}

/// Every sensor, with the collector that reads it.
fn scan(collectors: &mut [Box<dyn Collector>]) -> Vec<(usize, Sensor)> {
    let mut found = Vec::new();
    for (index, collector) in collectors.iter_mut().enumerate() {
        let sensors = crate::discovered(collector.as_mut());
        found.extend(sensors.into_iter().map(|sensor| (index, sensor)));
    }
    found
}

/// One reading of each sensor that has one.
fn read(collectors: &mut [Box<dyn Collector>], catalogue: &[(usize, Sensor)]) -> Vec<Series> {
    collectors.iter_mut().for_each(|c| c.refresh());
    catalogue
        .iter()
        .filter_map(|(index, sensor)| {
            let value = collectors[*index].read(&sensor.id).ok()?;
            if matches!(value, Sample::Number(number) if !number.is_finite()) {
                return None;
            }
            let taken = SystemTime::now().duration_since(UNIX_EPOCH).ok()?;
            Some(Series {
                id: sensor.id.clone(),
                points: vec![(taken.as_millis() as u64, value)],
            })
        })
        .collect()
}

/// The list of what to hold, as last heard. Kept so that a machine restarted
/// while the dashboard is away still knows what to hold.
fn remembered(state: &Path) -> Hold {
    let text = std::fs::read(state.join("hold")).unwrap_or_default();
    serde_json::from_slice(&text).unwrap_or_default()
}

fn remember(state: &Path, hold: &Hold) -> io::Result<()> {
    let text = serde_json::to_vec(hold).map_err(io::Error::other)?;
    private_file(&state.join("hold"), &text)
}

fn now_ms() -> u64 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    since.map_or(0, |time| time.as_millis() as u64)
}

pub fn run(state: &Path, mut collectors: Vec<Box<dyn Collector>>, once: bool) -> io::Result<()> {
    let settings = std::fs::read_to_string(state.join("dashboard")).map_err(|error| {
        io::Error::new(error.kind(), format!("not joined to a dashboard: {error}"))
    })?;
    let mut lines = settings.lines();
    let (Some(address), Some(fingerprint), Some(name)) = (lines.next(), lines.next(), lines.next())
    else {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "the settings file is damaged: join again",
        ));
    };
    let dashboard = open(state, address, fingerprint)?;
    let mut log = Log::default();
    let mut held = Held::new(remembered(state));
    // A machine told what to hold has been approved before: it reads at once,
    // so nothing is missed while the dashboard is away.
    if (once || held.hold().sensors.is_empty())
        && !wait_for_approval(&dashboard, name, once, &mut log)
    {
        return Err(io::Error::other("not approved"));
    }

    let mut catalogue = scan(&mut collectors);
    let mut scanned = Instant::now();
    let mut listed = false;
    let mut reporting = false;
    let mut shut_out = false;
    let mut asked: Option<Instant> = None;
    loop {
        let started = Instant::now();
        let current = read(&mut collectors, &catalogue);
        held.add(&current, now_ms());
        // Refused: ask again now and then, and go on reading meanwhile.
        if shut_out && !asked.is_some_and(|at| at.elapsed() < ASK_AGAIN) {
            asked = Some(Instant::now());
            match dashboard.enrol(name, VERSION, &platform()) {
                Ok(answer) if answer.state == "approved" => {
                    shut_out = false;
                    listed = false;
                }
                Ok(answer) => log.say(format!("not approved: {}", answer.state)),
                Err(error) => log.say(error.to_string()),
            }
        }
        if !shut_out {
            let series = held.report(&current);
            let sent = (|| {
                if !listed {
                    let sensors: Vec<&Sensor> =
                        catalogue.iter().map(|(_, sensor)| sensor).collect();
                    let answer = dashboard.catalogue(&sensors)?;
                    if answer.left_out > 0 {
                        eprintln!(
                            "wyrmwatch-agent: the dashboard left out {} sensors",
                            answer.left_out
                        );
                    }
                    listed = true;
                }
                dashboard.samples(&series)
            })();
            match sent {
                Ok(answer) => {
                    listed = !answer.want_catalogue;
                    if answer.saved {
                        held.saved(&series);
                    }
                    if let Some(hold) = answer.hold {
                        if held.follow(hold) {
                            if let Err(error) = remember(state, held.hold()) {
                                log.say(format!("cannot remember what to hold: {error}"));
                            }
                        }
                    }
                    if !reporting {
                        let (read, known) = (current.len(), catalogue.len());
                        eprintln!("wyrmwatch-agent: reporting {read} of {known} sensors");
                        reporting = true;
                        log = Log::default();
                    }
                    if once {
                        return Ok(());
                    }
                }
                Err(error) => {
                    if once {
                        return Err(io::Error::other(error.to_string()));
                    }
                    shut_out = matches!(error, Error::Refused(401 | 403, _));
                    log.say(error.to_string());
                    reporting = false;
                }
            }
        }
        // Looking for sensors takes seconds where there is a management
        // controller, so it is done after the report: before the reading it
        // would make that late.
        if scanned.elapsed() >= RESCAN {
            let found = scan(&mut collectors);
            listed = listed && found == catalogue;
            catalogue = found;
            scanned = Instant::now();
        }
        sleep(PASS.saturating_sub(started.elapsed()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_is_made_into_one_the_dashboard_takes() {
        assert_eq!(plain_name("web-01.example.com\n"), "web-01.example.com");
        assert_eq!(plain_name("--<my> box"), "my box");
        assert_eq!(plain_name(""), "machine");
        assert_eq!(plain_name(&"a".repeat(80)).len(), 63);
    }
}
