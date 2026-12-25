//! The kernel's IPMI device (`Documentation/driver-api/ipmi.rst` and
//! `include/uapi/linux/ipmi.h`). This is the only unsafe code in the agent.

use crate::bmc::{Bmc, Request};
use std::cell::Cell;
use std::ffi::{c_int, c_long, c_ulong};
use std::fs::{File, OpenOptions};
use std::io;
use std::mem::size_of;
use std::os::fd::AsRawFd;
use std::time::{Duration, Instant};

/// How long a controller is given to answer. Some are slow; none should hang us.
const PATIENCE: Duration = Duration::from_secs(5);

#[repr(C)]
struct Message {
    netfn: u8,
    cmd: u8,
    data_len: u16,
    data: *mut u8,
}

#[repr(C)]
struct Send {
    addr: *mut u8,
    addr_len: u32,
    msgid: c_long,
    msg: Message,
}

#[repr(C)]
struct Receive {
    recv_type: c_int,
    addr: *mut u8,
    addr_len: u32,
    msgid: c_long,
    msg: Message,
}

/// The address of the controller itself, as opposed to something on its buses.
#[repr(C)]
struct Address {
    addr_type: c_int,
    channel: i16,
    lun: u8,
}

#[repr(C)]
struct PollFd {
    fd: c_int,
    events: i16,
    revents: i16,
}

const POLLIN: i16 = 1;
const ADDRESS_SYSTEM_INTERFACE: c_int = 0x0c;
const CHANNEL_BMC: i16 = 0x0f;
const RESPONSE: c_int = 1;

/// An ioctl's number: direction, size of what is passed, the IPMI letter, which.
const fn number(direction: u32, which: u32, size: usize) -> u32 {
    direction << 30 | (size as u32) << 16 | (b'i' as u32) << 8 | which
}

/// `IPMICTL_SEND_COMMAND`
const SEND: u32 = number(2, 13, size_of::<Send>());
/// `IPMICTL_RECEIVE_MSG_TRUNC`
const RECEIVE: u32 = number(3, 11, size_of::<Receive>());

#[cfg(target_env = "musl")]
type IoctlNumber = c_int;
#[cfg(not(target_env = "musl"))]
type IoctlNumber = c_ulong;

extern "C" {
    fn ioctl(fd: c_int, number: IoctlNumber, ...) -> c_int;
    fn poll(fds: *mut PollFd, count: c_ulong, milliseconds: c_int) -> c_int;
}

pub struct Device {
    file: File,
    sent: Cell<c_long>,
}

impl Device {
    /// An error of kind `NotFound` means this machine has no controller.
    pub fn open() -> io::Result<Device> {
        let mut failed = io::Error::from(io::ErrorKind::NotFound);
        for path in ["/dev/ipmi0", "/dev/ipmi/0", "/dev/ipmidev/0"] {
            match OpenOptions::new().read(true).write(true).open(path) {
                Ok(file) => {
                    return Ok(Device {
                        file,
                        sent: Cell::new(0),
                    })
                }
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(error) => failed = error,
            }
        }
        Err(failed)
    }

    /// Waits until there is something to receive.
    fn wait(&self, until: Instant) -> io::Result<()> {
        loop {
            let left = until.saturating_duration_since(Instant::now());
            let mut fds = PollFd {
                fd: self.file.as_raw_fd(),
                events: POLLIN,
                revents: 0,
            };
            // SAFETY: one valid `pollfd`, and a count of one.
            match unsafe { poll(&mut fds, 1, left.as_millis() as c_int) } {
                0 => return Err(io::ErrorKind::TimedOut.into()),
                n if n > 0 => return Ok(()),
                _ => {
                    let error = io::Error::last_os_error();
                    if error.kind() != io::ErrorKind::Interrupted {
                        return Err(error);
                    }
                }
            }
        }
    }
}

impl Bmc for Device {
    fn ask(&self, request: Request) -> io::Result<Vec<u8>> {
        let (netfn, cmd, mut data) = request.encode();
        let mut address = Address {
            addr_type: ADDRESS_SYSTEM_INTERFACE,
            channel: CHANNEL_BMC,
            lun: request.lun(),
        };
        let id = self.sent.get().wrapping_add(1);
        self.sent.set(id);
        let mut send = Send {
            addr: (&mut address as *mut Address).cast(),
            addr_len: size_of::<Address>() as u32,
            msgid: id,
            msg: Message {
                netfn,
                cmd,
                data_len: data.len() as u16,
                data: data.as_mut_ptr(),
            },
        };
        // SAFETY: `send` is laid out as the kernel's `struct ipmi_req`, and the
        // address and data it points to outlive the call with the given sizes.
        if unsafe { ioctl(self.file.as_raw_fd(), SEND as IoctlNumber, &mut send) } < 0 {
            return Err(io::Error::last_os_error());
        }

        let until = Instant::now() + PATIENCE;
        loop {
            self.wait(until)?;
            let mut answer = [0u8; 272];
            let mut from = [0u8; 40];
            let mut receive = Receive {
                recv_type: 0,
                addr: from.as_mut_ptr(),
                addr_len: from.len() as u32,
                msgid: 0,
                msg: Message {
                    netfn: 0,
                    cmd: 0,
                    data_len: answer.len() as u16,
                    data: answer.as_mut_ptr(),
                },
            };
            // SAFETY: `receive` is laid out as the kernel's `struct ipmi_recv`,
            // and each pointer has room for the length given beside it.
            let done =
                unsafe { ioctl(self.file.as_raw_fd(), RECEIVE as IoctlNumber, &mut receive) };
            if done < 0 {
                return Err(io::Error::last_os_error());
            }
            // A late answer to a request given up on is passed over.
            if receive.recv_type == RESPONSE && receive.msgid == id {
                let length = usize::from(receive.msg.data_len).min(answer.len());
                return Ok(answer[..length].to_vec());
            }
        }
    }
}

#[cfg(all(test, target_pointer_width = "64"))]
mod tests {
    use super::*;

    #[test]
    fn the_numbers_are_the_kernels() {
        assert_eq!(SEND, 0x8028_690d);
        assert_eq!(RECEIVE, 0xc030_690b);
    }
}
