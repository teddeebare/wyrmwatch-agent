//! Each network interface's traffic, errors and link, and what the TCP and UDP
//! layers have counted. Addresses are not read.

use wyrmwatch_core::{Measure, Scan, Scanner, Tree};

/// Files in an interface's `statistics`, and what they are called here.
const COUNTERS: [(&str, &str, Measure); 8] = [
    ("rx_bytes", "received_bytes", Measure::BYTES_TOTAL),
    ("tx_bytes", "sent_bytes", Measure::BYTES_TOTAL),
    ("rx_packets", "received_packets", Measure::COUNT_TOTAL),
    ("tx_packets", "sent_packets", Measure::COUNT_TOTAL),
    ("rx_errors", "receive_errors", Measure::COUNT_TOTAL),
    ("tx_errors", "send_errors", Measure::COUNT_TOTAL),
    ("rx_dropped", "receive_dropped", Measure::COUNT_TOTAL),
    ("tx_dropped", "send_dropped", Measure::COUNT_TOTAL),
];

/// Columns of the `Tcp:` and `Udp:` lines of `/proc/net/snmp`.
const PROTOCOLS: [(&str, &str, &str, Measure); 9] = [
    ("Tcp:", "CurrEstab", "tcp_established", Measure::COUNT),
    ("Tcp:", "ActiveOpens", "tcp_opened", Measure::COUNT_TOTAL),
    ("Tcp:", "PassiveOpens", "tcp_accepted", Measure::COUNT_TOTAL),
    ("Tcp:", "EstabResets", "tcp_resets", Measure::COUNT_TOTAL),
    ("Tcp:", "OutSegs", "tcp_segments_sent", Measure::COUNT_TOTAL),
    (
        "Tcp:",
        "RetransSegs",
        "tcp_retransmitted",
        Measure::COUNT_TOTAL,
    ),
    ("Tcp:", "InErrs", "tcp_receive_errors", Measure::COUNT_TOTAL),
    (
        "Udp:",
        "InErrors",
        "udp_receive_errors",
        Measure::COUNT_TOTAL,
    ),
    (
        "Udp:",
        "RcvbufErrors",
        "udp_buffer_full",
        Measure::COUNT_TOTAL,
    ),
];

pub struct Network {
    tree: Tree,
}

impl Network {
    pub fn new(tree: Tree) -> Network {
        Network { tree }
    }

    fn interfaces(&self, out: &mut Scan) {
        for name in self.tree.list("sys/class/net") {
            // Loopback, and the ends of containers' cables, which come and go.
            if name == "lo" || name.starts_with("veth") {
                continue;
            }
            let read = |file: &str| self.tree.read(&format!("sys/class/net/{name}/{file}")).ok();
            let number = |file: &str| read(file)?.parse::<f64>().ok();
            for (file, what, measure) in COUNTERS {
                let value = number(&format!("statistics/{file}"));
                out.number("net", &name, what, measure, value);
            }
            out.text("net", &name, "state", Measure::STATE, read("operstate"));
            // In Mbit/s, and -1 or unreadable without a link.
            let speed = number("speed").filter(|speed| *speed > 0.0);
            let speed = speed.map(|megabits| megabits * 125_000.0);
            out.number("net", &name, "link_speed", Measure::BYTES_PER_SECOND, speed);
            out.number("net", &name, "mtu", Measure::COUNT, number("mtu"));
            let changes = number("carrier_changes");
            out.number("net", &name, "link_changes", Measure::COUNT_TOTAL, changes);
        }
    }

    fn sockets(&self, out: &mut Scan) {
        let Ok(text) = self.tree.read("proc/net/sockstat") else {
            return;
        };
        for line in text.lines() {
            // "TCP: inuse 30 orphan 0 tw 58"
            let words: Vec<&str> = line.split_ascii_whitespace().collect();
            let Some((&protocol, pairs)) = words.split_first() else {
                continue;
            };
            for pair in pairs.chunks_exact(2) {
                let what = match (protocol, pair[0]) {
                    ("TCP:", "inuse") => "tcp_in_use",
                    ("TCP:", "orphan") => "tcp_orphaned",
                    ("TCP:", "tw") => "tcp_time_wait",
                    ("UDP:", "inuse") => "udp_in_use",
                    _ => continue,
                };
                let value = pair[1].parse().ok();
                out.number("net", "sockets", what, Measure::COUNT, value);
            }
        }
    }

    /// Each protocol has a line of names followed by a line of values.
    fn protocols(&self, out: &mut Scan) {
        let Ok(text) = self.tree.read("proc/net/snmp") else {
            return;
        };
        for (protocol, column, what, measure) in PROTOCOLS {
            let mut lines = text.lines().filter_map(|l| l.strip_prefix(protocol));
            let (Some(names), Some(values)) = (lines.next(), lines.next()) else {
                continue;
            };
            let value = names
                .split_ascii_whitespace()
                .zip(values.split_ascii_whitespace())
                .find(|(name, _)| *name == column)
                .and_then(|(_, value)| value.parse().ok());
            out.number("net", "sockets", what, measure, value);
        }
    }
}

impl Scanner for Network {
    fn scan(&self) -> Scan {
        let mut out = Scan::default();
        self.interfaces(&mut out);
        self.sockets(&mut out);
        self.protocols(&mut out);
        out
    }
}
