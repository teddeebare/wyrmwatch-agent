//! What is asked of a management controller, and who answers.
//!
//! Only reading requests exist here. The agent runs as root, and with this as
//! its one way to the controller it cannot change anything on it.

use std::collections::BTreeMap;
use std::io;
use wyrmwatch_core::Tree;

/// Every question the agent can put to a controller.
#[derive(Debug, Clone, Copy)]
pub enum Request {
    /// A reservation, needed to read a sensor record in pieces.
    Reserve,
    /// A piece of one sensor record.
    Record {
        reservation: u16,
        id: u16,
        offset: u8,
        count: u8,
    },
    /// One sensor's reading now.
    Reading { number: u8, lun: u8 },
    /// The machine's power draw, as DCMI defines it.
    Power,
}

impl Request {
    /// The network function, command and data that go on the wire.
    pub fn encode(self) -> (u8, u8, Vec<u8>) {
        match self {
            Request::Reserve => (0x0a, 0x22, Vec::new()),
            Request::Record {
                reservation,
                id,
                offset,
                count,
            } => {
                let mut data = reservation.to_le_bytes().to_vec();
                data.extend(id.to_le_bytes());
                data.extend([offset, count]);
                (0x0a, 0x23, data)
            }
            Request::Reading { number, .. } => (0x04, 0x2d, vec![number]),
            Request::Power => (0x2c, 0x02, vec![0xdc, 0x01, 0x00, 0x00]),
        }
    }

    /// Which part of the controller it is for.
    pub fn lun(self) -> u8 {
        match self {
            Request::Reading { lun, .. } => lun,
            _ => 0,
        }
    }
}

/// Something that answers: the controller itself, or a recording of one.
pub trait Bmc {
    /// The answer to a request: the completion code, then the data.
    fn ask(&self, request: Request) -> io::Result<Vec<u8>>;
}

/// The data of an answer, when the controller says it succeeded.
pub(crate) fn data(bmc: &dyn Bmc, request: Request) -> io::Result<Vec<u8>> {
    let mut answer = bmc.ask(request)?;
    match answer.first() {
        Some(0) => Ok(answer.split_off(1)),
        Some(code) => Err(refused(*code)),
        None => Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "an empty answer",
        )),
    }
}

pub(crate) fn refused(code: u8) -> io::Error {
    io::Error::other(format!("the controller answered 0x{code:02x}"))
}

/// A controller as `tools/capture-ipmi.sh` recorded it.
pub struct Recorded {
    records: Vec<Vec<u8>>,
    readings: BTreeMap<u8, Vec<u8>>,
    power: Option<Vec<u8>>,
}

impl Recorded {
    /// `None` when the recording holds no management controller.
    pub fn new(tree: &Tree) -> Option<Recorded> {
        let mut dump = &hex(&tree.read("cmd/ipmi_sdr_raw").ok()?)?[..];
        let mut records = Vec::new();
        // Each record says in its fifth byte how much follows.
        while dump.len() >= 5 {
            let (record, rest) = dump.split_at_checked(5 + usize::from(dump[4]))?;
            records.push(record.to_vec());
            dump = rest;
        }
        // Lines such as "0a: 1c c0 c0 00". A sensor the controller would not
        // read has ipmitool's error message there instead.
        let readings = tree
            .read("cmd/ipmi_readings_raw")
            .ok()?
            .lines()
            .filter_map(|line| {
                let (number, bytes) = line.split_once(':')?;
                Some((u8::from_str_radix(number, 16).ok()?, hex(bytes)?))
            })
            .collect();
        let power = tree.read("cmd/ipmi_dcmi_raw").ok().and_then(|s| hex(&s));
        Some(Recorded {
            records,
            readings,
            power,
        })
    }
}

/// Bytes written as `od` and `ipmitool raw` write them.
fn hex(text: &str) -> Option<Vec<u8>> {
    text.split_whitespace()
        .map(|byte| u8::from_str_radix(byte, 16).ok())
        .collect()
}

impl Bmc for Recorded {
    fn ask(&self, request: Request) -> io::Result<Vec<u8>> {
        let ok = |data: &[u8]| [&[0], data].concat();
        Ok(match request {
            Request::Reserve => ok(&[1, 0]),
            Request::Record {
                id, offset, count, ..
            } => {
                let of = |record: &Vec<u8>| u16::from_le_bytes([record[0], record[1]]);
                // Id 0 asks for the first record.
                let found = self.records.iter().position(|r| id == 0 || of(r) == id);
                match found {
                    Some(at) => {
                        let next = self.records.get(at + 1).map_or(0xffff, of);
                        let record = &self.records[at];
                        let from = usize::from(offset).min(record.len());
                        let to = (from + usize::from(count)).min(record.len());
                        ok(&[&next.to_le_bytes()[..], &record[from..to]].concat())
                    }
                    None => vec![0xcb],
                }
            }
            Request::Reading { number, .. } => match self.readings.get(&number) {
                Some(reading) => ok(reading),
                None => vec![0xcb],
            },
            Request::Power => match &self.power {
                Some(power) => ok(power),
                None => vec![0xc1],
            },
        })
    }
}
