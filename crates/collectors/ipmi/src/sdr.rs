//! The controller's sensor data records (IPMI 2.0, chapters 33 and 43): the
//! list of what it has, and how to turn each reading's byte into a number.

use crate::bmc::{data, refused, Bmc, Request};
use std::io;

/// A repository larger than this is not believed.
const MAX_RECORDS: usize = 4096;

/// Fetches every record, a piece at a time: a controller will not send a whole
/// one over every kind of interface.
pub fn read_repository(bmc: &dyn Bmc) -> io::Result<Vec<Vec<u8>>> {
    let mut reservation = reserve(bmc)?;
    let mut records = Vec::new();
    let mut id = 0;
    let mut most = 16;
    let mut lost = 0;
    while id != 0xffff && records.len() < MAX_RECORDS {
        match record(bmc, reservation, id, &mut most) {
            Ok((next, record)) => {
                records.push(record);
                id = next;
                lost = 0;
            }
            // Someone else reading the list takes the reservation from us.
            Err(Piece::Cancelled) if lost < 3 => {
                reservation = reserve(bmc)?;
                lost += 1;
            }
            Err(Piece::Cancelled) => return Err(refused(0xc5)),
            Err(Piece::Failed(error)) => return Err(error),
        }
    }
    Ok(records)
}

fn reserve(bmc: &dyn Bmc) -> io::Result<u16> {
    match data(bmc, Request::Reserve)?[..] {
        [low, high, ..] => Ok(u16::from_le_bytes([low, high])),
        _ => Err(short()),
    }
}

fn short() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "an answer too short to use")
}

/// Why a piece of a record did not arrive.
enum Piece {
    Cancelled,
    Failed(io::Error),
}

impl From<io::Error> for Piece {
    fn from(error: io::Error) -> Piece {
        Piece::Failed(error)
    }
}

/// One record and the id of the one after it.
fn record(
    bmc: &dyn Bmc,
    reservation: u16,
    id: u16,
    most: &mut u8,
) -> Result<(u16, Vec<u8>), Piece> {
    let mut record = Vec::new();
    // The header first: its fifth byte says how long the rest is.
    let mut wanted = 5;
    loop {
        let offset = u8::try_from(record.len()).map_err(|_| short())?;
        let count = u8::try_from(wanted - record.len())
            .unwrap_or(u8::MAX)
            .min(*most);
        let answer = bmc.ask(Request::Record {
            reservation,
            id,
            offset,
            count,
        })?;
        match answer.first() {
            Some(0) if answer.len() > 3 => record.extend(&answer[3..]),
            Some(0xc5) => return Err(Piece::Cancelled),
            // Too much to send at once: ask for less from now on.
            Some(0xca) if *most > 4 => {
                *most /= 2;
                continue;
            }
            Some(0) | None => return Err(short().into()),
            Some(code) => return Err(refused(*code).into()),
        }
        if record.len() >= 5 {
            wanted = 5 + usize::from(record[4]);
        }
        if record.len() >= wanted {
            let next = u16::from_le_bytes([answer[1], answer[2]]);
            return Ok((next, record));
        }
    }
}

/// How one sensor's reading becomes a number, and its fixed limits.
pub struct Analog {
    /// The unit, by the specification's numbering: 1 is degrees C.
    pub unit: u8,
    pub percent: bool,
    format: u8,
    linearization: u8,
    m: i32,
    b: i32,
    b_exponent: i32,
    r_exponent: i32,
    /// Thresholds the sensor declares, named as `hwmon` names them.
    pub limits: Vec<(&'static str, f64)>,
}

impl Analog {
    /// `L[(M x + B 10^Bexp) 10^Rexp]`, chapter 36.3.
    pub fn convert(&self, raw: u8) -> f64 {
        let x = match self.format {
            1 if raw & 0x80 != 0 => -i32::from(!raw),
            2 => i32::from(raw as i8),
            _ => i32::from(raw),
        };
        let b = scale(f64::from(self.b), self.b_exponent);
        let y = scale(f64::from(self.m) * f64::from(x) + b, self.r_exponent);
        match self.linearization {
            1 => y.ln(),
            2 => y.log10(),
            3 => y.log2(),
            4 => y.exp(),
            5 => 10f64.powf(y),
            6 => y.exp2(),
            7 => y.recip(),
            8 => y * y,
            9 => y * y * y,
            10 => y.sqrt(),
            11 => y.cbrt(),
            _ => y,
        }
    }
}

/// `value * 10^exponent`, dividing for a negative one so that 12544 thousandths
/// come out as 12.544 exactly.
fn scale(value: f64, exponent: i32) -> f64 {
    if exponent < 0 {
        value / 10f64.powi(-exponent)
    } else {
        value * 10f64.powi(exponent)
    }
}

/// One sensor the records describe.
pub struct Record {
    pub number: u8,
    pub lun: u8,
    pub entity: u8,
    pub sensor_type: u8,
    /// 1 for a sensor with thresholds; others report a set of states.
    pub event_type: u8,
    pub name: String,
    /// `None` when the sensor gives no number.
    pub analog: Option<Analog>,
}

/// The sensors one record describes: none, one, or several that share it.
pub fn decode(record: &[u8]) -> Vec<Record> {
    let (full, name_at) = match record.get(3) {
        Some(0x01) => (true, 47),
        Some(0x02) => (false, 31),
        _ => return Vec::new(),
    };
    // A sensor owned by another controller behind this one is reached over the
    // bus between them, which the agent does not do yet.
    if record.len() <= name_at || record[5] != 0x20 {
        return Vec::new();
    }
    let number = record[7];
    let name = name(record[name_at], &record[name_at + 1..], number);
    let one = |number, name, analog| Record {
        number,
        lun: record[6] & 3,
        entity: record[8],
        sensor_type: record[12],
        event_type: record[13],
        name,
        analog,
    };
    if full {
        return vec![one(number, name, analog(record))];
    }
    // A compact record can stand for a run of sensors: "Fan 1", "Fan 2", ...
    let count = record[23] & 0x0f;
    if count < 2 {
        return vec![one(number, name, None)];
    }
    let letters = record[23] & 0x30 != 0;
    (0..count)
        .map(|n| {
            let at = (record[24] & 0x7f) + n;
            let which = if letters { letter(at) } else { at.to_string() };
            one(number.wrapping_add(n), format!("{name} {which}"), None)
        })
        .collect()
}

/// A, B, ..., Z, AA, AB, ...
fn letter(at: u8) -> String {
    let last = char::from(b'A' + at % 26);
    match at / 26 {
        0 => last.to_string(),
        more => letter(more - 1) + &last.to_string(),
    }
}

fn analog(record: &[u8]) -> Option<Analog> {
    let units = record[20];
    let format = units >> 6;
    let unit = record[21];
    let percent = units & 1 != 0;
    let linearization = record[23] & 0x7f;
    // Format 3 means no number. Above 11 the factors change with the reading,
    // which needs a further request the agent does not make yet.
    if format == 3 || linearization > 11 || (unit == 0 && !percent) {
        return None;
    }
    let mut analog = Analog {
        unit,
        percent,
        format,
        linearization,
        m: signed(
            u16::from(record[24]) | u16::from(record[25] & 0xc0) << 2,
            10,
        ),
        b: signed(
            u16::from(record[26]) | u16::from(record[27] & 0xc0) << 2,
            10,
        ),
        b_exponent: signed(u16::from(record[29] & 0x0f), 4),
        r_exponent: signed(u16::from(record[29] >> 4), 4),
        limits: Vec::new(),
    };
    // Only a threshold sensor has limits, and it says which it has set.
    if record[13] == 0x01 {
        let limits = [
            (0, "min", 41),
            (1, "lcrit", 40),
            (2, "lemergency", 39),
            (3, "max", 38),
            (4, "crit", 37),
            (5, "emergency", 36),
        ];
        analog.limits = limits
            .into_iter()
            .filter(|(bit, ..)| record[18] & (1 << bit) != 0)
            .map(|(_, name, at)| (name, analog.convert(record[at])))
            .collect();
    }
    Some(analog)
}

/// A two's complement number `bits` wide.
fn signed(value: u16, bits: u32) -> i32 {
    let value = i32::from(value);
    if value & (1 << (bits - 1)) != 0 {
        value - (1 << bits)
    } else {
        value
    }
}

/// An id string: its type is in the top two bits of the first byte, its length
/// in the low five. 8-bit text and 6-bit packed text are read.
fn name(kind: u8, bytes: &[u8], number: u8) -> String {
    let bytes = &bytes[..usize::from(kind & 0x1f).min(bytes.len())];
    let text: String = match kind >> 6 {
        3 => bytes.iter().map(|&byte| char::from(byte)).collect(),
        2 => (0..bytes.len() * 8 / 6)
            .map(|n| {
                let bit = n * 6;
                let pair = u16::from(bytes[bit / 8])
                    | u16::from(bytes.get(bit / 8 + 1).copied().unwrap_or(0)) << 8;
                char::from(0x20 + (pair >> (bit % 8)) as u8 % 64)
            })
            .collect(),
        _ => String::new(),
    };
    let text: String = text.chars().filter(|c| !c.is_control()).collect();
    match text.trim() {
        "" => format!("sensor {number}"),
        text => text.to_owned(),
    }
}
