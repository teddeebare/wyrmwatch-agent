//! The agent: shows what it finds on a machine, and reports it to a dashboard
//! (see `docs/PROTOCOL.md`).

mod hold;
mod link;
mod modules;

use std::io::{self, Write};
use std::path::Path;
use std::process::ExitCode;
use wyrmwatch_core::{Collector, Sample, Sensor, Snapshot, Tree};
use wyrmwatch_disk::Disks;
use wyrmwatch_hwmon::Hwmon;
use wyrmwatch_ipmi::{Ipmi, Recorded};
use wyrmwatch_net::Network;
use wyrmwatch_powercap::Powercap;
use wyrmwatch_system::{Part, System};

const USAGE: &str = "usage: wyrmwatch-agent <command> [options]

  discover                   list every sensor found, as JSON
  read                       read each of them once
  join HOST:PORT FINGERPRINT ask a dashboard to take this machine on
  run                        report to it every ten seconds
  version

  --recorded DIR  use a recording made with the tools/capture scripts, not this machine
  --state DIR     where the key and settings are kept (join, run)
  --name NAME     what the dashboard calls this machine (join)
  --once          report once and stop (run)";

/// The modules: every source there is on this machine, or in the recording.
fn collectors(recording: Option<&str>) -> Vec<(&'static str, Box<dyn Collector>)> {
    let tree = recording.map_or_else(Tree::live, Tree::recorded);
    let controller = match recording {
        Some(_) => Recorded::new(&tree).map(|bmc| Ipmi::new(Box::new(bmc))),
        None => controller(),
    };
    // Only a running machine can be asked how full its filesystems are.
    let space = match recording {
        Some(_) => None,
        None => wyrmwatch_disk::live_space(),
    };
    let part = |part| Box::new(Snapshot::new(System::part(tree.clone(), part)));
    let mut all: Vec<(&'static str, Box<dyn Collector>)> = vec![
        ("sensors", Box::new(Hwmon::new(tree.clone()))),
        ("power", Box::new(Powercap::new(tree.clone()))),
        ("processor", part(Part::Processor)),
        ("memory", part(Part::Memory)),
        ("expansion", part(Part::Expansion)),
        (
            "storage",
            Box::new(Snapshot::new(Disks::new(tree.clone(), space))),
        ),
        (
            "network",
            Box::new(Snapshot::new(Network::new(tree.clone()))),
        ),
    ];
    if let Some(controller) = controller {
        all.push(("controller", Box::new(controller)));
    }
    all
}

/// This machine's management controller, when it has one we may use.
#[cfg(target_os = "linux")]
fn controller() -> Option<Ipmi> {
    match wyrmwatch_ipmi::Device::open() {
        Ok(device) => Some(Ipmi::new(Box::new(device))),
        Err(error) => {
            if error.kind() != io::ErrorKind::NotFound {
                eprintln!("wyrmwatch-agent: ipmi: {error}");
            }
            None
        }
    }
}

#[cfg(not(target_os = "linux"))]
fn controller() -> Option<Ipmi> {
    None
}

fn discovered(collector: &mut dyn Collector) -> Vec<Sensor> {
    let found = collector.discover();
    if let Some(problem) = collector.problem() {
        eprintln!("wyrmwatch-agent: {problem}");
    }
    found
}

fn discover(recording: Option<&str>, out: &mut impl Write) -> io::Result<()> {
    let catalogue: Vec<Sensor> = collectors(recording)
        .iter_mut()
        .flat_map(|(_, collector)| discovered(collector.as_mut()))
        .collect();
    none_found(catalogue.len());
    serde_json::to_writer_pretty(&mut *out, &catalogue)?;
    writeln!(out)
}

/// Without this, finding nothing looks the same as failing quietly.
fn none_found(found: usize) {
    if found == 0 {
        eprintln!("wyrmwatch-agent: no sensors found");
    }
}

fn read(recording: Option<&str>, out: &mut impl Write) -> io::Result<()> {
    let mut found = 0;
    for (_, mut collector) in collectors(recording) {
        for sensor in discovered(collector.as_mut()) {
            found += 1;
            let value = match collector.read(&sensor.id) {
                Ok(Sample::Number(number)) => format!("{number} {}", sensor.unit),
                Ok(Sample::Text(text)) => text,
                Err(error) => format!("no reading ({error})"),
            };
            writeln!(
                out,
                "{:<14} {:<26} {:<24} {value}",
                sensor.device, sensor.label, sensor.source
            )?;
        }
    }
    none_found(found);
    Ok(())
}

#[derive(Default)]
struct Options<'a> {
    words: Vec<&'a str>,
    recorded: Option<&'a str>,
    state: Option<&'a str>,
    name: Option<&'a str>,
    once: bool,
}

fn options<'a>(args: &[&'a str]) -> Option<Options<'a>> {
    let mut found = Options::default();
    let mut args = args.iter().copied();
    while let Some(arg) = args.next() {
        match arg {
            "--recorded" => found.recorded = Some(args.next()?),
            "--state" => found.state = Some(args.next()?),
            "--name" => found.name = Some(args.next()?),
            "--once" => found.once = true,
            _ if arg.starts_with('-') => return None,
            _ => found.words.push(arg),
        }
    }
    Some(found)
}

/// Where the key and settings live when nowhere else is named.
fn state_directory(given: Option<&str>) -> io::Result<&Path> {
    match given {
        Some(directory) => Ok(Path::new(directory)),
        None if cfg!(unix) => Ok(Path::new("/var/lib/wyrmwatch-agent")),
        None => Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "give --state DIR",
        )),
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let options = options(&args).unwrap_or_default();
    let recording = options.recorded;
    let done = match options.words[..] {
        ["discover"] => discover(recording, &mut io::stdout().lock()),
        ["read"] => read(recording, &mut io::stdout().lock()),
        ["version"] => writeln!(
            io::stdout(),
            "wyrmwatch-agent {}",
            env!("CARGO_PKG_VERSION")
        ),
        ["join", address, fingerprint] => state_directory(options.state).and_then(|state| {
            let name = options.name.map_or_else(link::host_name, link::plain_name);
            link::join(state, address, fingerprint, &name)
        }),
        ["run"] => state_directory(options.state)
            .and_then(|state| link::run(state, collectors(recording), options.once)),
        _ => {
            eprintln!("{USAGE}");
            return ExitCode::from(2);
        }
    };
    match done {
        Ok(()) => ExitCode::SUCCESS,
        // The reader went away, as with `| head`: not a fault.
        Err(error) if error.kind() == io::ErrorKind::BrokenPipe => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("wyrmwatch-agent: {error}");
            ExitCode::FAILURE
        }
    }
}
