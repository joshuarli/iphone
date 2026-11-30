//! Marco/Polo client for `com.apple.mobile.heartbeat`.
//!
//! iOS closes network service connections when no heartbeat answers for the
//! paired host. The wire shape and the `Interval` and `SleepyTime` messages
//! follow idevice (MIT), adapted to the repository's blocking `Stream`.

use std::{
    io::{Cursor, ErrorKind, Read},
    sync::{Arc, Mutex, atomic::{AtomicBool, Ordering}},
    thread::{self, JoinHandle},
    time::Duration,
};

use anyhow::{Context, Result, bail, ensure};
use plist::{Dictionary, Value};

use super::stream::{Stream, read_exact_bounded, write_all};

const MAX_FRAME: usize = 16 * 1024 * 1024;
const POLL_INTERVAL: Duration = Duration::from_secs(1);
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(30);

struct Reply {
    interval: Option<u64>,
    sleepy: bool,
}

fn frame(dictionary: Dictionary) -> Result<Vec<u8>> {
    let mut xml = Vec::new();
    Value::Dictionary(dictionary).to_writer_xml(&mut xml)?;
    ensure!(xml.len() <= u32::MAX as usize, "heartbeat message too large");
    let mut bytes = Vec::with_capacity(xml.len() + 4);
    bytes.extend_from_slice(&(xml.len() as u32).to_be_bytes());
    bytes.extend_from_slice(&xml);
    Ok(bytes)
}

fn polo() -> Result<Vec<u8>> {
    let message: Dictionary = [("Command".to_owned(), Value::String("Polo".to_owned()))]
        .into_iter()
        .collect();
    frame(message)
}

fn parse(body: &[u8]) -> Result<Reply> {
    let value: Value = plist::Value::from_reader(Cursor::new(body))
        .context("decoding heartbeat response")?;
    let dictionary = value.into_dictionary().context("heartbeat response is not a dictionary")?;
    match dictionary.get("Command").and_then(Value::as_string) {
        Some("Marco") => {
            let interval = dictionary
                .get("Interval")
                .map(|value| value.as_unsigned_integer().context("heartbeat Interval is not unsigned"))
                .transpose()?;
            Ok(Reply { interval, sleepy: false })
        }
        Some("SleepyTime") => Ok(Reply { interval: None, sleepy: true }),
        Some(command) => bail!("unexpected heartbeat Command {command}"),
        None => {
            let interval = dictionary
                .get("Interval")
                .and_then(Value::as_unsigned_integer)
                .context("heartbeat response has neither Command nor Interval")?;
            Ok(Reply { interval: Some(interval), sleepy: false })
        }
    }
}

fn receive(stream: &mut Stream) -> Result<Option<Reply>> {
    let mut header = [0u8; 4];
    match stream.read_exact(&mut header) {
        Ok(()) => {}
        Err(error)
            if matches!(error.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) =>
        {
            return Ok(None);
        }
        Err(error) => return Err(error).context("reading heartbeat length"),
    }
    let length = u32::from_be_bytes(header) as usize;
    let body = read_exact_bounded(stream, length, MAX_FRAME)?;
    Ok(Some(parse(&body)?))
}

fn send(stream: &mut Stream) -> Result<()> {
    let bytes = polo()?;
    write_all(stream, &bytes).context("sending heartbeat Polo")
}

fn record(slot: &Mutex<Option<String>>, reason: impl Into<String>) {
    let reason = reason.into();
    eprintln!("iphone: heartbeat stopped: {reason}");
    if let Ok(mut guard) = slot.lock()
        && guard.is_none() {
            *guard = Some(reason);
    }
}

/// Owns the worker that answers Marco until the command ends. Dropping it
/// stops the worker, joins it and records any panic before the service stream
/// can be reused.
#[derive(Debug)]
pub struct Heartbeat {
    stop: Arc<AtomicBool>,
    lost: Arc<Mutex<Option<String>>>,
    valid: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
}

impl Heartbeat {
    pub fn lost(&self) -> Option<String> {
        match self.lost.lock() {
            Ok(guard) => guard.clone(),
            Err(_) => Some("heartbeat state was poisoned".to_owned()),
        }
    }

    pub fn validity(&self) -> Arc<AtomicBool> {
        Arc::clone(&self.valid)
    }
}

impl Drop for Heartbeat {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(worker) = self.worker.take() {
            if worker.join().is_err() {
                record(&self.lost, "heartbeat worker panicked");
            }
        }
    }
}

/// Performs the first Marco/Polo exchange on the calling thread, then hands
/// the stream to a worker. A rejected or silent heartbeat fails before any
/// dependent service is started.
pub fn start(mut stream: Stream) -> Result<Heartbeat> {
    stream.set_timeout(Some(HANDSHAKE_TIMEOUT))?;
    let first = match receive(&mut stream)? {
        Some(reply) => reply,
        None => bail!("timed out waiting for the first heartbeat Marco"),
    };
    ensure!(!first.sleepy, "device asked for sleep during the heartbeat handshake");
    send(&mut stream)?;
    stream.set_timeout(Some(POLL_INTERVAL))?;

    let stop = Arc::new(AtomicBool::new(false));
    let lost = Arc::new(Mutex::new(None));
    let valid = Arc::new(AtomicBool::new(true));
    let worker_stop = Arc::clone(&stop);
    let worker_lost = Arc::clone(&lost);
    let worker_valid = Arc::clone(&valid);
    struct InvalidateOnExit(Arc<AtomicBool>);
    impl Drop for InvalidateOnExit {
        fn drop(&mut self) {
            self.0.store(false, Ordering::SeqCst);
        }
    }
    let worker = thread::Builder::new()
        .name("iphone-heartbeat".to_owned())
        .spawn(move || {
            let _invalidate = InvalidateOnExit(Arc::clone(&worker_valid));
            loop {
                if worker_stop.load(Ordering::Relaxed) {
                    break;
                }
                match receive(&mut stream) {
                    Ok(Some(reply)) => {
                        if reply.sleepy {
                            record(&worker_lost, "device sent SleepyTime");
                            break;
                        }
                        if let Err(error) = send(&mut stream) {
                            record(&worker_lost, format!("sending Polo: {error:#}"));
                            break;
                        }
                    }
                    Ok(None) => continue,
                    Err(error) => {
                        record(&worker_lost, format!("reading heartbeat: {error:#}"));
                        break;
                    }
                }
            }
        })
        .context("spawning the heartbeat worker")?;
    Ok(Heartbeat { stop, lost, valid, worker: Some(worker) })
}

#[cfg(test)]
mod tests {
    use std::{
        io::{Read, Write},
        net::{TcpListener, TcpStream},
    };

    use super::*;

    fn marco(interval: u64) -> Vec<u8> {
        let message: Dictionary = [
            ("Command".to_owned(), Value::String("Marco".to_owned())),
            ("Interval".to_owned(), Value::Integer(interval.into())),
        ]
        .into_iter()
        .collect();
        frame(message).unwrap()
    }

    fn sleepy() -> Vec<u8> {
        let message: Dictionary = [("Command".to_owned(), Value::String("SleepyTime".to_owned()))]
            .into_iter()
            .collect();
        frame(message).unwrap()
    }

    fn read_reply(socket: &mut TcpStream) -> String {
        let mut header = [0u8; 4];
        socket.read_exact(&mut header).unwrap();
        let length = u32::from_be_bytes(header) as usize;
        let mut body = vec![0u8; length];
        socket.read_exact(&mut body).unwrap();
        let value: Value = plist::Value::from_reader(Cursor::new(&body)).unwrap();
        value
            .into_dictionary()
            .unwrap()
            .get("Command")
            .and_then(Value::as_string)
            .unwrap()
            .to_owned()
    }

    #[test]
    fn polo_is_framed_as_a_four_byte_length_and_xml_plist() {
        let bytes = polo().unwrap();
        let length = u32::from_be_bytes(bytes[..4].try_into().unwrap()) as usize;
        assert_eq!(length, bytes.len() - 4);
        assert!(bytes[4..].starts_with(b"<?xml"));
        assert!(bytes[4..].windows(4).any(|window| window == b"Polo"));
    }

    #[test]
    fn parses_marco_interval_and_sleepy_time() {
        let reply = parse(&marco(30)[4..]).unwrap();
        assert_eq!(reply.interval, Some(30));
        assert!(!reply.sleepy);
        assert!(parse(&sleepy()[4..]).unwrap().sleepy);
    }

    #[test]
    fn rejects_a_malformed_heartbeat_message() {
        let message: Dictionary = [("Command".to_owned(), Value::String("Nope".to_owned()))]
            .into_iter()
            .collect();
        assert!(parse(&frame(message).unwrap()[4..]).is_err());
        let message: Dictionary = [("Command".to_owned(), Value::String("Marco".to_owned()))]
            .into_iter()
            .collect();
        assert!(parse(&frame(message).unwrap()[4..]).is_ok());
        let message: Dictionary = [("Interval".to_owned(), Value::String("soon".to_owned()))]
            .into_iter()
            .collect();
        assert!(parse(&frame(message).unwrap()[4..]).is_err());
    }

    struct OwnedPeer {
        stop: Arc<AtomicBool>,
        worker: Option<JoinHandle<()>>,
    }

    impl OwnedPeer {
        fn spawn(body: impl FnOnce(TcpStream, Arc<AtomicBool>) + Send + 'static) -> (Self, std::net::SocketAddr) {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let address = listener.local_addr().unwrap();
            let stop = Arc::new(AtomicBool::new(false));
            let peer_stop = Arc::clone(&stop);
            let worker = thread::Builder::new()
                .name("iphone-heartbeat-peer".to_owned())
                .spawn(move || {
                    let (socket, _) = listener.accept().unwrap();
                    body(socket, peer_stop);
                })
                .unwrap();
            (Self { stop, worker: Some(worker) }, address)
        }
    }

    impl Drop for OwnedPeer {
        fn drop(&mut self) {
            self.stop.store(true, Ordering::Relaxed);
            if let Some(worker) = self.worker.take() {
                let _ = worker.join();
            }
        }
    }

    #[test]
    fn answers_repeated_marco_and_stops_cleanly() {
        let (done, received) = std::sync::mpsc::channel();
        let (release, released) = std::sync::mpsc::channel::<()>();
        let (_peer, address) = OwnedPeer::spawn(move |mut socket, stop| {
            socket.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
            for _ in 0..2 {
                socket.write_all(&marco(2)).unwrap();
                assert_eq!(read_reply(&mut socket), "Polo");
            }
            done.send(()).unwrap();
            while !stop.load(Ordering::Relaxed) && released.recv_timeout(Duration::from_millis(20)).is_err() {}
        });
        let client = TcpStream::connect(address).unwrap();
        let heartbeat = start(Stream::tcp(client)).unwrap();
        assert!(heartbeat.lost().is_none());
        received.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(heartbeat.lost().is_none());
        drop(heartbeat);
        release.send(()).unwrap();
    }

    #[test]
    fn reports_a_sleepy_device() {
        let (release, released) = std::sync::mpsc::channel::<()>();
        let (_peer, address) = OwnedPeer::spawn(move |mut socket, stop| {
            socket.write_all(&marco(2)).unwrap();
            assert_eq!(read_reply(&mut socket), "Polo");
            socket.write_all(&sleepy()).unwrap();
            while !stop.load(Ordering::Relaxed) && released.recv_timeout(Duration::from_millis(20)).is_err() {}
        });
        let client = TcpStream::connect(address).unwrap();
        let heartbeat = start(Stream::tcp(client)).unwrap();
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while heartbeat.lost().is_none() && std::time::Instant::now() < deadline {
            thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(heartbeat.lost().as_deref(), Some("device sent SleepyTime"));
        assert!(!heartbeat.validity().load(Ordering::SeqCst));
        release.send(()).unwrap();
    }
}
