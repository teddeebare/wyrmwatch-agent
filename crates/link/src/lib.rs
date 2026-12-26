//! The agent's connection to the dashboard. The agent always calls out; it
//! listens to nothing, and a reply holds no command, path or file.
//!
//! Every request is signed with the machine's own key, over TLS 1.3 to the one
//! certificate the agent was told to expect (see `docs/PROTOCOL.md`).

mod http;
mod identity;
mod tls;

pub use identity::{private_directory, private_file, Identity};
pub use tls::parse_fingerprint;

use ring::digest::{digest, SHA256};
use ring::rand::{SecureRandom, SystemRandom};
use rustls::ClientConfig;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt;
use std::io;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};
use wyrmwatch_core::{Sensor, SensorId, Series};

#[derive(Debug)]
pub enum Error {
    /// The dashboard could not be reached, or was not the dashboard.
    Unreachable(io::Error),
    /// It answered, and said no: the HTTP status and why.
    Refused(u16, String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Unreachable(error) => write!(f, "cannot reach the dashboard: {error}"),
            Error::Refused(status, why) => write!(f, "the dashboard refused ({status}): {why}"),
        }
    }
}

/// The sensors whose readings the dashboard saves, so the agent holds them
/// until it says they are saved, and for how long at most.
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Hold {
    pub sensors: Vec<SensorId>,
    pub seconds: u64,
}

/// What the dashboard says back. Data only: nothing here is run or opened.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct Answer {
    /// After asking to join: `pending`, `approved` or `revoked`.
    pub state: String,
    /// How many sensors or series it did not accept.
    pub left_out: usize,
    /// It does not hold this machine's list of sensors, for example after a
    /// restart.
    pub want_catalogue: bool,
    /// What this report carried for saving has been saved.
    pub saved: bool,
    /// What to hold from now on; absent leaves that as it is.
    pub hold: Option<Hold>,
    /// Whether someone is looking at this machine. A dashboard that does not
    /// say is sent everything.
    pub watching: Option<bool>,
    /// Seconds between readings by module, 0 for off; absent leaves that as it
    /// is.
    pub modules: Option<BTreeMap<String, u32>>,
    detail: String,
}

pub struct Dashboard {
    address: String,
    tls: Arc<ClientConfig>,
    identity: Identity,
}

impl Dashboard {
    /// `address` is `host:port`.
    pub fn new(address: &str, fingerprint: [u8; 32], identity: Identity) -> io::Result<Dashboard> {
        Ok(Dashboard {
            address: address.to_owned(),
            tls: tls::config(fingerprint).map_err(io::Error::other)?,
            identity,
        })
    }

    pub fn identity(&self) -> &Identity {
        &self.identity
    }

    pub fn enrol(&self, name: &str, version: &str, platform: &str) -> Result<Answer, Error> {
        #[derive(Serialize)]
        struct Enrol<'a> {
            name: &'a str,
            public_key: String,
            version: &'a str,
            platform: &'a str,
        }
        let public_key = self.identity.public_key();
        self.send(
            "POST",
            "/api/agent/v2/enrol",
            &Enrol {
                name,
                public_key,
                version,
                platform,
            },
        )
    }

    pub fn catalogue(&self, sensors: &[&Sensor]) -> Result<Answer, Error> {
        #[derive(Serialize)]
        struct Catalogue<'a> {
            sensors: &'a [&'a Sensor],
        }
        self.send("PUT", "/api/agent/v2/catalogue", &Catalogue { sensors })
    }

    /// What this machine's modules are. A dashboard from before modules has
    /// no such address, and says so.
    pub fn modules(&self, modules: &[impl Serialize]) -> Result<Answer, Error> {
        #[derive(Serialize)]
        struct Modules<'a, M> {
            modules: &'a [M],
        }
        self.send("PUT", "/api/agent/v2/modules", &Modules { modules })
    }

    /// `partial` says that not every reading is here, because nobody is looking.
    pub fn samples(&self, series: &[Series], partial: bool) -> Result<Answer, Error> {
        #[derive(Serialize)]
        struct Samples<'a> {
            series: &'a [Series],
            #[serde(skip_serializing_if = "std::ops::Not::not")]
            partial: bool,
        }
        self.send(
            "POST",
            "/api/agent/v2/samples",
            &Samples { series, partial },
        )
    }

    fn send(&self, method: &str, path: &str, data: &impl Serialize) -> Result<Answer, Error> {
        let body = serde_json::to_vec(data).map_err(|e| Error::Unreachable(io::Error::other(e)))?;
        let headers = self
            .signed(method, path, &body)
            .map_err(Error::Unreachable)?;
        let reply = http::request(&self.address, &self.tls, method, path, &headers, &body)
            .map_err(Error::Unreachable)?;
        let answer: Answer = serde_json::from_slice(&reply.body).unwrap_or_default();
        if reply.status == 200 {
            return Ok(answer);
        }
        let why = answer.detail.chars().filter(|c| !c.is_control()).take(100);
        Err(Error::Refused(reply.status, why.collect()))
    }

    fn signed(&self, method: &str, path: &str, body: &[u8]) -> io::Result<String> {
        let mut nonce = [0; 16];
        SystemRandom::new()
            .fill(&mut nonce)
            .map_err(|_| io::Error::other("no random numbers"))?;
        let nonce = identity::hex(&nonce);
        let time = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(io::Error::other)?
            .as_secs();
        let signature = self
            .identity
            .sign(message(method, path, time, &nonce, body).as_bytes());
        Ok(format!(
            "X-Agent-Id: {}\r\nX-Agent-Time: {time}\r\nX-Agent-Nonce: {nonce}\r\n\
             X-Agent-Signature: {signature}\r\n",
            self.identity.id()
        ))
    }
}

/// What gets signed: the dashboard builds the same from what it receives.
fn message(method: &str, path: &str, time: u64, nonce: &str, body: &[u8]) -> String {
    let hash = identity::hex(digest(&SHA256, body).as_ref());
    format!("wyrmwatch-agent/2\n{method}\n{path}\n{time}\n{nonce}\n{hash}")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The dashboard's tests hold the same text.
    #[test]
    fn the_signed_text_is_the_one_the_dashboard_expects() {
        let text = message(
            "POST",
            "/api/agent/v2/samples",
            1_700_000_000,
            "00ff",
            b"{}",
        );
        assert_eq!(
            text,
            "wyrmwatch-agent/2\nPOST\n/api/agent/v2/samples\n1700000000\n00ff\n\
             44136fa355b3678a1146ad16f7e8649e94fb4fc21fe77e8310c060f61caaff8a"
        );
    }

    #[test]
    fn a_machine_keeps_the_key_it_made() {
        let directory = std::env::temp_dir().join(format!("wyrmwatch-key-{}", std::process::id()));
        private_directory(&directory).unwrap();
        let first = Identity::open(&directory).unwrap();
        let again = Identity::open(&directory).unwrap();
        assert_eq!(first.id(), again.id());
        assert_eq!(first.id().len(), 64);
        assert_eq!(first.short_id().replace(' ', ""), first.id()[..16]);
        std::fs::remove_dir_all(&directory).unwrap();
    }
}
