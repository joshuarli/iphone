use std::{
    io::{self, Read, Write},
    net::TcpStream,
    os::unix::net::UnixStream,
    time::Duration,
};

use anyhow::{Context, Result, bail, ensure};
use rustls::pki_types::ServerName;

#[derive(Debug)]
pub enum Socket {
    Unix(UnixStream),
    Tcp(TcpStream),
}

impl Socket {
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

impl Read for Socket {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        match self {
            Self::Unix(socket) => socket.read(buffer),
            Self::Tcp(socket) => socket.read(buffer),
        }
    }
}

impl Write for Socket {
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

pub enum Stream {
    Plain(Socket),
    Tls(rustls::StreamOwned<rustls::ClientConnection, Socket>),
}

impl Stream {
    pub fn plain(socket: UnixStream) -> Self {
        Self::Plain(Socket::Unix(socket))
    }

    pub fn tcp(socket: TcpStream) -> Self {
        Self::Plain(Socket::Tcp(socket))
    }

    pub fn is_tls(&self) -> bool {
        matches!(self, Self::Tls(_))
    }

    pub fn into_tls_parts(self) -> Result<(rustls::ClientConnection, UnixStream)> {
        let Self::Tls(stream) = self else {
            bail!("CoreDeviceProxy requires a TLS stream");
        };
        let rustls::StreamOwned { conn, sock } = stream;
        Ok((conn, sock))
    }

    pub fn set_timeout(&mut self, timeout: Option<Duration>) -> io::Result<()> {
        let socket = match self {
            Self::Plain(s) => s,
            Self::Tls(s) => &mut s.sock,
        };
        socket.set_timeout(timeout)
    }

    pub fn set_read_timeout(&mut self, timeout: Option<Duration>) -> io::Result<()> {
        let socket = match self {
            Self::Plain(s) => s,
            Self::Tls(s) => &mut s.sock,
        };
        socket.set_read_timeout(timeout)
    }

    pub fn upgrade_to_tls(
        self,
        config: std::sync::Arc<rustls::ClientConfig>,
    ) -> Result<Self> {
        let Self::Plain(socket) = self else {
            bail!("TLS upgrade requires a plain stream");
        };
        socket.set_timeout(Some(Duration::from_secs(30)))?;
        let name = ServerName::try_from("Device").context("invalid TLS server name")?;
        let connection = rustls::ClientConnection::new(config, name.to_owned())
            .context("creating TLS client connection")?;
        Ok(Self::Tls(rustls::StreamOwned::new(connection, socket)))
    }
}

impl Read for Stream {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        match self {
            Self::Plain(s) => s.read(buffer),
            Self::Tls(s) => s.read(buffer),
        }
    }
}

impl Write for Stream {
    fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
        match self {
            Self::Plain(s) => s.write(buffer),
            Self::Tls(s) => s.write(buffer),
        }
    }
    fn flush(&mut self) -> io::Result<()> {
        match self {
            Self::Plain(s) => s.flush(),
            Self::Tls(s) => s.flush(),
        }
    }
}

/// A bounded, exact read. A short read is a framing error, never a partial
/// success, so a connection whose framing became uncertain is discarded.
pub fn read_exact_bounded(stream: &mut Stream, length: usize, limit: usize) -> Result<Vec<u8>> {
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
    stream.write_all(bytes).context("writing framed data")?;
    stream.flush().context("flushing stream")?;
    Ok(())
}
