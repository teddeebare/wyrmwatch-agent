//! Joining a dashboard, and reporting to it every ten seconds.
//!
//! Readings of the sensors the dashboard saves are held until it says it has
//! them (see `hold.rs`); the rest are sent as they are read.

use serde::de::DeserializeOwned;
use serde::Serialize;
use std::io;
use std::path::Path;
use std::thread::sleep;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use wyrmwatch_core::Collector;
use wyrmwatch_link::{
    parse_fingerprint, private_directory, private_file, Dashboard, Error, Identity,
};

use crate::hold::Held;
use crate::modules::{Choices, Modules};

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

/// What the dashboard last said to hold, or which modules it chose. Kept so
/// that a machine restarted while it is away still does as it was told.
fn remembered<T: DeserializeOwned + Default>(state: &Path, what: &str) -> T {
    let text = std::fs::read(state.join(what)).unwrap_or_default();
    serde_json::from_slice(&text).unwrap_or_default()
}

fn remember(state: &Path, what: &str, value: &impl Serialize) -> io::Result<()> {
    let text = serde_json::to_vec(value).map_err(io::Error::other)?;
    private_file(&state.join(what), &text)
}

fn now_ms() -> u64 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    since.map_or(0, |time| time.as_millis() as u64)
}

pub fn run(
    state: &Path,
    sources: Vec<(&'static str, Box<dyn Collector>)>,
    once: bool,
) -> io::Result<()> {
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
    let mut held = Held::new(remembered(state, "hold"));
    let mut modules = Modules::new(sources, PASS);
    modules.follow(&remembered::<Choices>(state, "modules"));
    // A machine told what to hold has been approved before: it reads at once,
    // so nothing is missed while the dashboard is away.
    if (once || held.hold().sensors.is_empty())
        && !wait_for_approval(&dashboard, name, once, &mut log)
    {
        return Err(io::Error::other("not approved"));
    }

    modules.search();
    let mut scanned = Instant::now();
    // Until the dashboard says otherwise, it is sent everything.
    let mut watching = true;
    let mut listed = false;
    let mut told = false;
    let mut reporting = false;
    let mut shut_out = false;
    let mut asked: Option<Instant> = None;
    loop {
        let started = Instant::now();
        let saved = (!watching).then(|| held.hold().sensors.as_slice());
        let current = modules.read(saved);
        held.add(&current, now_ms());
        let was_watching = watching;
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
                    let answer = dashboard.catalogue(&modules.catalogue())?;
                    if answer.left_out > 0 {
                        eprintln!(
                            "wyrmwatch-agent: the dashboard left out {} sensors",
                            answer.left_out
                        );
                    }
                    listed = true;
                    told = false;
                }
                if !told {
                    match dashboard.modules(&modules.told()) {
                        // The list is not worth losing a report over: a dashboard
                        // from before modules has no address for it.
                        Ok(_) | Err(Error::Refused(400 | 404 | 413, _)) => told = true,
                        Err(error) => return Err(error),
                    }
                }
                dashboard.samples(&series, !watching)
            })();
            match sent {
                Ok(answer) => {
                    listed = !answer.want_catalogue;
                    if answer.saved {
                        held.saved(&series);
                    }
                    if let Some(hold) = answer.hold {
                        if held.follow(hold) {
                            if let Err(error) = remember(state, "hold", held.hold()) {
                                log.say(format!("cannot remember what to hold: {error}"));
                            }
                        }
                    }
                    watching = answer.watching.unwrap_or(true);
                    if let Some(choices) = answer.modules {
                        if modules.follow(&choices) {
                            // Look straight away: what is listed has changed.
                            modules.search();
                            listed = false;
                            if let Err(error) = remember(state, "modules", &choices) {
                                log.say(format!("cannot remember the modules: {error}"));
                            }
                        }
                    }
                    if !reporting {
                        let (read, known) = (current.len(), modules.catalogue().len());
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
                    // One that no longer understands a part report gets whole ones.
                    watching = watching || matches!(error, Error::Refused(400, _));
                    log.say(error.to_string());
                    reporting = false;
                }
            }
        }
        // Looking for sensors takes seconds where there is a management
        // controller, so it is done after the report: before the reading it
        // would make that late.
        if scanned.elapsed() >= RESCAN {
            listed = !modules.search() && listed;
            told = false;
            scanned = Instant::now();
        }
        // Someone has just started looking: they are not made to wait a pass.
        if !watching || was_watching {
            sleep(PASS.saturating_sub(started.elapsed()));
        }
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
