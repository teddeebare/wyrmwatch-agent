//! As much HTTP as is needed: one request on its own connection, and one short
//! reply.

use rustls::pki_types::ServerName;
use rustls::{ClientConfig, ClientConnection, StreamOwned};
use std::io::{self, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::Arc;
use std::time::Duration;

const PATIENCE: Duration = Duration::from_secs(15);
const LARGEST_REPLY: usize = 64 * 1024;

pub(crate) struct Reply {
    pub status: u16,
    pub body: Vec<u8>,
}

pub(crate) fn request(
    address: &str,
    tls: &Arc<ClientConfig>,
    method: &str,
    path: &str,
    headers: &str,
    body: &[u8],
) -> io::Result<Reply> {
    let name = ServerName::try_from("wyrmwatch-dashboard").map_err(io::Error::other)?;
    let session = ClientConnection::new(tls.clone(), name).map_err(io::Error::other)?;
    let mut stream = StreamOwned::new(session, connect(address)?);
    let head = format!(
        "{method} {path} HTTP/1.1\r\nHost: wyrmwatch-dashboard\r\nContent-Type: application/json\r\n\
         Content-Length: {}\r\nConnection: close\r\n{headers}\r\n",
        body.len()
    );
    stream.write_all(head.as_bytes())?;
    stream.write_all(body)?;
    stream.flush()?;

    let mut received = Vec::new();
    let mut chunk = [0; 4096];
    loop {
        if let Some(reply) = complete(&received)? {
            return Ok(reply);
        }
        let read = stream.read(&mut chunk)?;
        if read == 0 || received.len() + read > LARGEST_REPLY {
            return Err(broken("the reply was cut short or far too long"));
        }
        received.extend_from_slice(&chunk[..read]);
    }
}

fn connect(address: &str) -> io::Result<TcpStream> {
    let mut failed = io::Error::new(io::ErrorKind::NotFound, "no such address");
    for found in address.to_socket_addrs()? {
        match TcpStream::connect_timeout(&found, PATIENCE) {
            Ok(stream) => {
                stream.set_read_timeout(Some(PATIENCE))?;
                stream.set_write_timeout(Some(PATIENCE))?;
                return Ok(stream);
            }
            Err(error) => failed = error,
        }
    }
    Err(failed)
}

/// The reply, once all of it has arrived.
fn complete(received: &[u8]) -> io::Result<Option<Reply>> {
    let Some(end) = received.windows(4).position(|w| w == b"\r\n\r\n") else {
        return Ok(None);
    };
    let head =
        std::str::from_utf8(&received[..end]).map_err(|_| broken("the reply is not HTTP"))?;
    let mut lines = head.split("\r\n");
    let status = lines
        .next()
        .and_then(|line| line.strip_prefix("HTTP/1.1 "))
        .and_then(|line| line.get(..3))
        .and_then(|code| code.parse().ok())
        .ok_or_else(|| broken("the reply is not HTTP"))?;
    let length: usize = lines
        .filter_map(|line| line.split_once(':'))
        .find(|(name, _)| name.eq_ignore_ascii_case("content-length"))
        .and_then(|(_, value)| value.trim().parse().ok())
        .ok_or_else(|| broken("the reply does not say how long it is"))?;
    let body = &received[end + 4..];
    Ok((body.len() >= length).then(|| Reply {
        status,
        body: body[..length].to_vec(),
    }))
}

fn broken(why: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, why.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reply_is_taken_once_it_is_whole() {
        let whole = b"HTTP/1.1 403 Forbidden\r\ncontent-length: 4\r\n\r\nbody";
        for cut in 0..whole.len() {
            assert!(complete(&whole[..cut]).unwrap().is_none(), "{cut}");
        }
        let reply = complete(whole).unwrap().unwrap();
        assert_eq!((reply.status, reply.body.as_slice()), (403, &b"body"[..]));
    }

    #[test]
    fn what_is_not_a_reply_is_refused() {
        assert!(complete(b"SSH-2.0-OpenSSH\r\n\r\n").is_err());
        assert!(complete(b"HTTP/1.1 200 OK\r\n\r\n").is_err());
    }
}
