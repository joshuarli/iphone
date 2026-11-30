use std::{
    io::{self, ErrorKind, Read, Write},
    net::TcpStream,
    os::unix::net::UnixStream,
    sync::Arc,
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};

use anyhow::{Context, Result, bail, ensure};
use rustls::pki_types::ServerName;

#[derive(Debug)]
pub enum StreamKind {
    Unix(UnixStream),
    Tcp(TcpStream),
}

pub type Socket = StreamKind;

impl StreamKind {
    fn set_timeout(&self, timeout: Option<Duration>) -> io::Result<()> {
        match self {
            Self::Unix(socket) => {
                socket.set_read_timeout(timeout)?;
                socket.set_write_timeout(timeout)
            }
            Self::Tcp(socket) => {
                socket.set_read_timeout(timeout)?;
                socket.set_write_timeout(timeout)
            }
        }
    }

    fn set_read_timeout(&self, timeout: Option<Duration>) -> io::Result<()> {
        match self {
            Self::Unix(socket) => socket.set_read_timeout(timeout),
            Self::Tcp(socket) => socket.set_read_timeout(timeout),
        }
    }
}

impl Read for StreamKind {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        match self {
            Self::Unix(socket) => socket.read(buffer),
            Self::Tcp(socket) => socket.read(buffer),
        }
    }
}

impl Write for StreamKind {
    fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
        match self {
            Self::Unix(socket) => socket.write(buffer),
            Self::Tcp(socket) => socket.write(buffer),
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        match self {
            Self::Unix(socket) => socket.flush(),
            Self::Tcp(socket) => socket.flush(),
        }
    }
}

enum TlsStream {
    Plain(StreamKind),
    Tls(rustls::StreamOwned<rustls::ClientConnection, StreamKind>),
}

/// A device socket. A network service carries the validity flag of the
/// heartbeat that keeps it alive: after the heartbeat dies, every I/O on that
/// service fails instead of being mistaken for a service-protocol error.
pub struct Stream {
    kind: TlsStream,
    valid: Option<Arc<AtomicBool>>,
}

impl Stream {
    pub fn plain(socket: UnixStream) -> Self {
        Self { kind: TlsStream::Plain(StreamKind::Unix(socket)), valid: None }
    }

    pub fn tcp(socket: TcpStream) -> Self {
        Self { kind: TlsStream::Plain(StreamKind::Tcp(socket)), valid: None }
    }

    pub fn with_validity(mut self, valid: Arc<AtomicBool>) -> Self {
        self.valid = Some(valid);
        self
    }

    fn check(&self) -> io::Result<()> {
        match &self.valid {
            Some(valid) if !valid.load(Ordering::SeqCst) => Err(io::Error::new(
                ErrorKind::BrokenPipe,
                "network heartbeat was lost; reopen the service",
            )),
            _ => Ok(()),
        }
    }

    pub fn ensure_valid(&self) -> Result<()> {
        if self.valid.as_ref().is_some_and(|valid| !valid.load(Ordering::SeqCst)) {
            bail!("network heartbeat was lost; reopen the service");
        }
        Ok(())
    }

    pub fn is_tls(&self) -> bool {
        matches!(self.kind, TlsStream::Tls(_))
    }

    pub fn into_tls_parts(self) -> Result<(rustls::ClientConnection, StreamKind)> {
        let TlsStream::Tls(stream) = self.kind else {
            bail!("CoreDeviceProxy requires a TLS stream");
        };
        let rustls::StreamOwned { conn, sock } = stream;
        Ok((conn, sock))
    }

    pub fn set_timeout(&mut self, timeout: Option<Duration>) -> io::Result<()> {
        match &mut self.kind {
            TlsStream::Plain(socket) => socket.set_timeout(timeout),
            TlsStream::Tls(stream) => stream.sock.set_timeout(timeout),
        }
    }

    pub fn set_read_timeout(&mut self, timeout: Option<Duration>) -> io::Result<()> {
        match &mut self.kind {
            TlsStream::Plain(socket) => socket.set_read_timeout(timeout),
            TlsStream::Tls(stream) => stream.sock.set_read_timeout(timeout),
        }
    }

    pub fn upgrade_to_tls(
        self,
        config: std::sync::Arc<rustls::ClientConfig>,
    ) -> Result<Self> {
        let TlsStream::Plain(socket) = self.kind else {
            bail!("TLS upgrade requires a plain stream");
        };
        socket.set_timeout(Some(Duration::from_secs(30)))?;
        let name = ServerName::try_from("Device").context("invalid TLS server name")?;
        let connection = rustls::ClientConnection::new(config, name.to_owned())
            .context("creating TLS client connection")?;
        Ok(Self {
            kind: TlsStream::Tls(rustls::StreamOwned::new(connection, socket)),
            valid: self.valid,
        })
    }
}

impl Read for Stream {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        self.check()?;
        match &mut self.kind {
            TlsStream::Plain(socket) => socket.read(buffer),
            TlsStream::Tls(stream) => stream.read(buffer),
        }
    }
}

impl Write for Stream {
    fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
        self.check()?;
        match &mut self.kind {
            TlsStream::Plain(socket) => socket.write(buffer),
            TlsStream::Tls(stream) => stream.write(buffer),
        }
    }
    fn flush(&mut self) -> io::Result<()> {
        self.check()?;
        match &mut self.kind {
            TlsStream::Plain(socket) => socket.flush(),
            TlsStream::Tls(stream) => stream.flush(),
        }
    }
}

/// A bounded, exact read. A short read is a framing error, never a partial
/// success, so a connection whose framing became uncertain is discarded.
pub fn read_exact_bounded(stream: &mut Stream, length: usize, limit: usize) -> Result<Vec<u8>> {
    stream.ensure_valid()?;
    ensure!(length <= limit, "declared length {length} exceeds bound {limit}");
    let mut bytes = Vec::with_capacity(length);
    let mut chunk = [0u8; 8192];
    while bytes.len() < length {
        let want = (length - bytes.len()).min(chunk.len());
        let count = stream.read(&mut chunk[..want]).context("reading framed data")?;
        ensure!(count != 0, "stream closed after {} of {length} bytes", bytes.len());
        bytes.extend_from_slice(&chunk[..count]);
    }
    Ok(bytes)
}

/// Write all bytes, failing loudly if the peer closes mid-frame.
pub fn write_all(stream: &mut Stream, bytes: &[u8]) -> Result<()> {
    stream.ensure_valid()?;
    stream.write_all(bytes).context("writing framed data")?;
    stream.flush().context("flushing stream")?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::os::unix::net::UnixStream;

    use super::*;

    #[test]
    fn an_invalidated_stream_fails_io() {
        let (local, _peer) = UnixStream::pair().unwrap();
        let valid = Arc::new(AtomicBool::new(true));
        let mut stream = Stream::plain(local).with_validity(Arc::clone(&valid));
        assert!(stream.write(b"ok").is_ok());
        valid.store(false, Ordering::SeqCst);
        assert_eq!(stream.write(b"no").unwrap_err().kind(), ErrorKind::BrokenPipe);
        assert_eq!(stream.read(&mut [0u8; 1]).unwrap_err().kind(), ErrorKind::BrokenPipe);
    }
}
