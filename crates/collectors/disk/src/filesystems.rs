//! Mounted filesystems: whether each can be written to, and how full it is.

use std::collections::{BTreeMap, BTreeSet};
use std::io;
use wyrmwatch_core::{Measure, Scan, Tree};

/// What a filesystem holds and has left.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Usage {
    pub size: f64,
    /// Free to root, which includes what is reserved for it.
    pub free: f64,
    /// Free to everyone else.
    pub available: f64,
    pub files: f64,
    pub files_free: f64,
}

/// How to ask a mounted filesystem for its figures.
pub type Space = fn(&str) -> io::Result<Usage>;

/// Filesystems on this machine's own drives. These are asked how full they are.
const LOCAL: [&str; 11] = [
    "ext2", "ext3", "ext4", "xfs", "btrfs", "zfs", "vfat", "exfat", "f2fs", "ntfs3", "jfs",
];

/// Filesystems held elsewhere. Asking one whose server has gone can hang for
/// good, so only the mount itself is reported.
const NETWORK: [&str; 7] = [
    "nfs",
    "nfs4",
    "cifs",
    "smb3",
    "ceph",
    "fuse.sshfs",
    "fuse.rclone",
];

/// `/proc/mounts` writes a space in a name as `\040`, and so on.
fn unescape(text: &str) -> String {
    text.replace("\\040", " ")
        .replace("\\011", "\t")
        .replace("\\012", "\n")
        .replace("\\134", "\\")
}

pub(crate) fn scan(tree: &Tree, space: Option<Space>, out: &mut Scan) {
    // The machine's table first: a sandboxed service has its own, in which
    // whatever it may not write shows as mounted read-only.
    let table = tree
        .read("proc/1/mounts")
        .or_else(|_| tree.read("proc/mounts"));
    let Ok(table) = table else {
        return;
    };
    // A later line for the same place is what is there now.
    let mut mounts = BTreeMap::new();
    for line in table.lines() {
        let mut words = line.split(' ');
        if let (Some(source), Some(place), Some(kind), Some(options)) =
            (words.next(), words.next(), words.next(), words.next())
        {
            mounts.insert(unescape(place), (unescape(source), kind, options));
        }
    }
    let mut seen = BTreeSet::new();
    for (place, (source, kind, options)) in mounts {
        let local = LOCAL.contains(&kind);
        // A ZFS snapshot (`pool/set@name`) comes and goes with backups.
        if !(local || NETWORK.contains(&kind)) || source.contains('@') && kind == "zfs" {
            continue;
        }
        // The same device again is a bind mount: count its space once.
        if local && !seen.insert(source.clone()) {
            continue;
        }
        let read_only = options.split(',').any(|option| option == "ro");
        let access = if read_only { "read-only" } else { "read-write" };
        let access = Some(access.to_owned());
        out.text("filesystem", &place, "access", Measure::STATE, access);
        let kind = Some(kind.to_owned());
        out.text("filesystem", &place, "type", Measure::TEXT, kind);
        out.text("filesystem", &place, "from", Measure::TEXT, Some(source));
        let Some(Ok(usage)) = space.filter(|_| local).map(|ask| ask(&place)) else {
            continue;
        };
        for (what, measure, value) in [
            ("size", Measure::BYTES, usage.size),
            ("free", Measure::BYTES, usage.free),
            ("available", Measure::BYTES, usage.available),
            ("files", Measure::COUNT, usage.files),
            ("files_free", Measure::COUNT, usage.files_free),
        ] {
            out.number("filesystem", &place, what, measure, Some(value));
        }
    }
}

/// How to ask this machine's kernel, on the systems where we know how.
pub fn live_space() -> Option<Space> {
    #[cfg(all(target_os = "linux", target_pointer_width = "64"))]
    return Some(kernel::usage);
    #[cfg(not(all(target_os = "linux", target_pointer_width = "64")))]
    return None;
}

#[cfg(all(target_os = "linux", target_pointer_width = "64"))]
mod kernel {
    use super::Usage;
    use std::ffi::{c_char, c_int, CString};
    use std::io;
    use std::mem::MaybeUninit;

    /// `struct statvfs` on 64-bit Linux, the same for glibc and musl in the
    /// fields used. `rest` leaves more room than either needs.
    #[repr(C)]
    #[allow(dead_code)]
    struct StatVfs {
        bsize: u64,
        frsize: u64,
        blocks: u64,
        bfree: u64,
        bavail: u64,
        files: u64,
        ffree: u64,
        favail: u64,
        rest: [u64; 24],
    }

    extern "C" {
        fn statvfs(path: *const c_char, out: *mut StatVfs) -> c_int;
    }

    pub(super) fn usage(place: &str) -> io::Result<Usage> {
        let path = CString::new(place)?;
        let mut out = MaybeUninit::<StatVfs>::zeroed();
        // SAFETY: `path` ends in a zero byte, and `out` is zeroed and larger
        // than the structure the call fills in.
        if unsafe { statvfs(path.as_ptr(), out.as_mut_ptr()) } != 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: every field is an integer, so any bytes are a value.
        let found = unsafe { out.assume_init() };
        let block = found.frsize as f64;
        Ok(Usage {
            size: found.blocks as f64 * block,
            free: found.bfree as f64 * block,
            available: found.bavail as f64 * block,
            files: found.files as f64,
            files_free: found.ffree as f64,
        })
    }
}
