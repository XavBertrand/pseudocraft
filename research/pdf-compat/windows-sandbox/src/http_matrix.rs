//! Parent-only controls for the synthetic HTTP network canary.
//! Listeners are ephemeral, on exact loopback literals, and serve no host data.
use std::{
    io::{self, Read, Write},
    net::TcpListener,
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use crate::launch::Failure;

pub(crate) fn observer(
    listener: TcpListener,
) -> Result<JoinHandle<Result<bool, Failure>>, Failure> {
    listener
        .set_nonblocking(true)
        .map_err(|_| Failure::Io("http_listener_nonblocking"))?;
    Ok(thread::spawn(move || {
        let deadline = Instant::now() + Duration::from_secs(3);
        loop {
            match listener.accept() {
                Ok((mut peer, _)) => {
                    let limit = Some(Duration::from_millis(450));
                    peer.set_read_timeout(limit)
                        .map_err(|_| Failure::Io("http_read_deadline"))?;
                    peer.set_write_timeout(limit)
                        .map_err(|_| Failure::Io("http_write_deadline"))?;
                    let mut request = Vec::new();
                    let read_end = Instant::now() + Duration::from_millis(500);
                    while request.len() <= 4096 && Instant::now() < read_end {
                        let mut buf = [0; 512];
                        match peer.read(&mut buf) {
                            Ok(0) | Err(_) => break,
                            Ok(n) => request.extend_from_slice(&buf[..n]),
                        }
                        if request.windows(4).any(|s| s == b"\r\n\r\n") {
                            if request
                                .starts_with(b"GET /pseudocraft-synthetic-canary HTTP/1.1\r\n")
                                || request
                                    .starts_with(b"GET /pseudocraft-synthetic-canary HTTP/1.0\r\n")
                            {
                                peer.write_all(
                                    b"HTTP/1.1 204 No Content\r\nConnection: close\r\n\r\n",
                                )
                                .map_err(|_| Failure::Io("http_write_synthetic_response"))?;
                            }
                            break;
                        }
                    }
                    // Report every accepted socket, even if it wasn't the expected
                    // request. This prevents a false denial when a request got through.
                    return Ok(true);
                }
                Err(e) if e.kind() == io::ErrorKind::WouldBlock && Instant::now() < deadline => {
                    thread::sleep(Duration::from_millis(5));
                }
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => return Ok(false),
                Err(_) => return Err(Failure::Io("http_listener_accept")),
            }
        }
    }))
}
