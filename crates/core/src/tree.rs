//! Where a collector reads from: the machine it runs on, or a recording of one.
//!
//! Collectors read files only. Going through this one type lets the same code
//! run on real hardware and, in tests, against a recording of it.

use std::fs;
use std::io;
use std::path::PathBuf;

/// The characters a recording stores as `%XX`, because not every file system
/// can hold them in a name (see `tools/split-capture.py`).
const ENCODED: &str = "%<>:\"|?*";

/// A file tree laid out like a Linux root. Paths are given from that root, such
/// as `sys/class/hwmon`.
#[derive(Debug, Clone)]
pub struct Tree {
    root: PathBuf,
    recorded: bool,
}

impl Tree {
    /// The running machine.
    pub fn live() -> Tree {
        Tree {
            root: PathBuf::from("/"),
            recorded: false,
        }
    }

    /// A recording made with `tools/capture-fixture.sh`.
    pub fn recorded(dir: impl Into<PathBuf>) -> Tree {
        Tree {
            root: dir.into(),
            recorded: true,
        }
    }

    fn path(&self, path: &str) -> PathBuf {
        path.split('/').fold(self.root.clone(), |full, part| {
            if self.recorded {
                full.join(encode(part))
            } else {
                full.join(part)
            }
        })
    }

    /// A file's text, without the newline sysfs ends it with.
    pub fn read(&self, path: &str) -> io::Result<String> {
        Ok(fs::read_to_string(self.path(path))?.trim_end().to_owned())
    }

    /// The names in a directory, sorted. Empty when there is no such directory.
    pub fn list(&self, dir: &str) -> Vec<String> {
        let Ok(entries) = fs::read_dir(self.path(dir)) else {
            return Vec::new();
        };
        let mut names: Vec<String> = entries
            .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
            .filter(|name| !(self.recorded && name.ends_with(".link")))
            .map(|name| if self.recorded { decode(&name) } else { name })
            .collect();
        names.sort();
        names
    }

    /// The last part of where a symlink points: `coretemp.0` for the `device`
    /// of a processor's hwmon chip.
    pub fn link_name(&self, path: &str) -> Option<String> {
        let target = if self.recorded {
            let mut link = self.path(path).into_os_string();
            link.push(".link");
            fs::read_to_string(link).ok()?.trim_end().to_owned()
        } else {
            fs::read_link(self.path(path)).ok()?.to_str()?.to_owned()
        };
        target.rsplit('/').next().map(str::to_owned)
    }
}

fn encode(part: &str) -> String {
    part.chars()
        .map(|c| {
            if ENCODED.contains(c) {
                format!("%{:02X}", u32::from(c))
            } else {
                c.to_string()
            }
        })
        .collect()
}

fn decode(name: &str) -> String {
    let mut parts = name.split('%');
    let mut out = parts.next().unwrap_or_default().to_owned();
    for part in parts {
        let code = part
            .get(..2)
            .and_then(|hex| u8::from_str_radix(hex, 16).ok());
        match code {
            Some(code) => {
                out.push(char::from(code));
                out.push_str(&part[2..]);
            }
            None => {
                out.push('%');
                out.push_str(part);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_a_recording_cannot_store_are_encoded_and_back() {
        assert_eq!(encode("intel-rapl:0"), "intel-rapl%3A0");
        assert_eq!(decode("intel-rapl%3A0%3A1"), "intel-rapl:0:1");
        assert_eq!(decode("plain"), "plain");
        assert_eq!(decode("100%"), "100%");
    }
}
