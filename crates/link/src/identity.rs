//! The machine's own key. The private half is made here, stays here, and is
//! readable by its owner only.

use ring::digest::{digest, SHA256};
use ring::rand::SystemRandom;
use ring::signature::{Ed25519KeyPair, KeyPair};
use std::fs;
use std::io::{self, Write};
use std::path::Path;

pub struct Identity {
    pair: Ed25519KeyPair,
}

impl Identity {
    /// Reads the key in `directory`, making one the first time.
    pub fn open(directory: &Path) -> io::Result<Identity> {
        let path = directory.join("key");
        let stored = match fs::read(&path) {
            Ok(stored) => stored,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                let made = Ed25519KeyPair::generate_pkcs8(&SystemRandom::new())
                    .map_err(|_| io::Error::other("no random numbers to make a key from"))?;
                private_file(&path, made.as_ref())?;
                made.as_ref().to_vec()
            }
            Err(error) => return Err(error),
        };
        let pair = Ed25519KeyPair::from_pkcs8(&stored)
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "the key file is damaged"))?;
        Ok(Identity { pair })
    }

    pub fn public_key(&self) -> String {
        hex(self.pair.public_key().as_ref())
    }

    /// What the dashboard knows this machine by.
    pub fn id(&self) -> String {
        hex(digest(&SHA256, self.pair.public_key().as_ref()).as_ref())
    }

    /// The start of the id, for a person to compare with the dashboard's.
    pub fn short_id(&self) -> String {
        let id = self.id();
        let groups: Vec<&str> = (0..4).map(|n| &id[n * 4..n * 4 + 4]).collect();
        groups.join(" ")
    }

    pub(crate) fn sign(&self, message: &[u8]) -> String {
        hex(self.pair.sign(message).as_ref())
    }
}

/// A directory only its owner can enter.
pub fn private_directory(path: &Path) -> io::Result<()> {
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(path)
}

/// A file only its owner can read, there whole or not at all.
pub fn private_file(path: &Path, contents: &[u8]) -> io::Result<()> {
    let unfinished = path.with_extension("new");
    let _ = fs::remove_file(&unfinished);
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut file = options.open(&unfinished)?;
    file.write_all(contents)?;
    file.sync_all()?;
    fs::rename(&unfinished, path)
}

pub(crate) fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}
