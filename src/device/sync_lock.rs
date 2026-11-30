// Narrow AFC sync lock adapted from the sequence documented in
// fbiba/rustunes docs/03-transport-usb-and-wifi.md §7.9 (MIT reference docs).
// Only the root lock file, its nonblocking exclusive lock and the companion
// flag file are used. No notification service is opened: host exclusion is
// deliberately not claimed, and this is not proof that Finder is absent.
use std::time::Duration;

use anyhow::{Result, bail};

use super::afc::{Afc, LOCK_EX, RDWR, UNLOCK};

pub const LOCK_FILE: &str = "com.apple.itunes.lock_sync";
pub const FLAG_FILE: &str = "com.apple.itunes.syncing";
const MAX_ATTEMPTS: usize = 12;
const RETRY: Duration = Duration::from_millis(200);

pub struct SyncLock {
    fd: Option<u64>,
    owns_flag: bool,
}

impl SyncLock {
    /// Acquire with bounded retries. Apple's host uses the same lock file and
    /// a nonblocking exclusive AFC lock; contention is reported, never waited
    /// on indefinitely.
    pub fn acquire(afc: &mut Afc) -> Result<Self> {
        let mut last_error = String::new();
        for attempt in 0..MAX_ATTEMPTS {
            if !afc.exists(LOCK_FILE)? {
                afc.write_new(LOCK_FILE, b"", 1)?;
            }
            let fd = afc.open(LOCK_FILE, RDWR)?;
            match afc.lock(fd, LOCK_EX) {
                Ok(()) => {
                    let owns_flag = if afc.exists(FLAG_FILE)? {
                        false
                    } else {
                        afc.write_new(FLAG_FILE, b"", 1)?;
                        true
                    };
                    return Ok(Self { fd: Some(fd), owns_flag });
                }
                Err(error) => {
                    last_error = error.to_string();
                    let _ = afc.close(fd);
                    if attempt + 1 < MAX_ATTEMPTS {
                        std::thread::sleep(RETRY);
                    }
                }
            }
        }
        bail!(
            "could not take the AFC sync lock after {MAX_ATTEMPTS} attempts ({last_error}); another host may be syncing this phone. Stop it and retry."
        );
    }

    /// Remove only the flag we created, unlock and close. The caller must
    /// invoke this; `with_sync_lock` guarantees it for the sync path.
    pub fn release(&mut self, afc: &mut Afc) -> Result<()> {
        let mut problems = Vec::new();
        if self.owns_flag {
            if let Err(error) = afc.remove(FLAG_FILE) {
                problems.push(format!("removing {FLAG_FILE}: {error}"));
            } else {
                self.owns_flag = false;
            }
        }
        if let Some(fd) = self.fd.take() {
            if let Err(error) = afc.lock(fd, UNLOCK) {
                problems.push(format!("unlocking: {error}"));
            }
            if let Err(error) = afc.close(fd) {
                problems.push(format!("closing lock descriptor: {error}"));
            }
        }
        if problems.is_empty() {
            Ok(())
        } else {
            bail!("sync lock cleanup failed: {}", problems.join("; "))
        }
    }
}

/// Run an operation while holding the sync lock, releasing it on both the
/// success and failure paths.
pub fn with_sync_lock<T>(afc: &mut Afc, operation: impl FnOnce(&mut Afc) -> Result<T>) -> Result<T> {
    let mut lock = SyncLock::acquire(afc)?;
    let result = operation(afc);
    let cleanup = lock.release(afc);
    result.and_then(|value| cleanup.map(|_| value))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};

    fn words(header: &[u8]) -> [u64; 5] {
        std::array::from_fn(|i| u64::from_le_bytes(header[i * 8..(i + 1) * 8].try_into().unwrap()))
    }

    fn frame(sequence: u64, opcode: u64, header_payload: &[u8], payload: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        for word in [
            crate::device::afc::MAGIC,
            (40 + header_payload.len() + payload.len()) as u64,
            (40 + header_payload.len()) as u64,
            sequence,
            opcode,
        ] {
            out.extend_from_slice(&word.to_le_bytes());
        }
        out.extend_from_slice(header_payload);
        out.extend_from_slice(payload);
        out
    }

    #[derive(Default)]
    struct Fake {
        files: std::collections::BTreeSet<String>,
        lock_failures: usize,
        events: Vec<String>,
    }

    fn serve(mut phone: std::os::unix::net::UnixStream, mut fake: Fake) -> Fake {
        loop {
            let mut header = [0u8; 40];
            if phone.read_exact(&mut header).is_err() {
                break;
            }
            let [magic, entire_len, header_len, sequence, opcode] = words(&header);
            assert_eq!(magic, crate::device::afc::MAGIC);
            let mut hp = vec![0u8; (header_len - 40) as usize];
            if phone.read_exact(&mut hp).is_err() {
                break;
            }
            let mut payload = vec![0u8; (entire_len - header_len) as usize];
            if phone.read_exact(&mut payload).is_err() {
                break;
            }
            let path_bytes = if opcode == 0x0d { &hp[8..] } else { &hp[..] };
            let path = String::from_utf8_lossy(
                &path_bytes.iter().copied().take_while(|byte| *byte != 0).collect::<Vec<_>>(),
            )
            .into_owned();
            match opcode {
                0x0a => {
                    if fake.files.contains(&path) {
                        phone.write_all(&frame(sequence, 0x0a, &[], b"st_size\x000\0")).unwrap();
                    } else {
                        phone.write_all(&frame(sequence, 1, &8u64.to_le_bytes(), &[])).unwrap();
                    }
                }
                0x0d => {
                    fake.events.push(format!("open:{path}"));
                    fake.files.insert(path.clone());
                    phone.write_all(&frame(sequence, 0x0d, &9u64.to_le_bytes(), &[])).unwrap();
                }
                0x10 | 0x15 => {
                    fake.events.push(format!("write:{path}"));
                    phone.write_all(&frame(sequence, 1, &0u64.to_le_bytes(), &[])).unwrap();
                }
                0x1b => {
                    let op = u64::from_le_bytes(hp[8..16].try_into().unwrap());
                    if op == LOCK_EX && fake.lock_failures > 0 {
                        fake.lock_failures -= 1;
                        fake.events.push("lock:contended".into());
                        phone.write_all(&frame(sequence, 1, &10u64.to_le_bytes(), &[])).unwrap();
                    } else {
                        fake.events.push(format!("lock:{op}"));
                        phone.write_all(&frame(sequence, 1, &0u64.to_le_bytes(), &[])).unwrap();
                    }
                }
                8 => {
                    fake.events.push(format!("remove:{path}"));
                    fake.files.remove(&path);
                    phone.write_all(&frame(sequence, 1, &0u64.to_le_bytes(), &[])).unwrap();
                }
                0x14 => {
                    fake.events.push("close".into());
                    phone.write_all(&frame(sequence, 1, &0u64.to_le_bytes(), &[])).unwrap();
                }
                other => panic!("unexpected opcode {other}"),
            }
        }
        fake
    }

    #[test]
    fn acquires_and_releases_with_flag_cleanup() {
        let (local, phone) = std::os::unix::net::UnixStream::pair().unwrap();
        let mut afc = Afc::new(super::super::stream::Stream::plain(local));
        let server = std::thread::spawn(move || serve(phone, Fake::default()));
        let lock = std::thread::spawn(move || with_sync_lock(&mut afc, |_| Ok(())));
        let fake = server.join().unwrap();
        lock.join().unwrap().unwrap();
        assert!(fake.events.iter().any(|event| event == "lock:6"));
        assert!(fake.events.iter().any(|event| event == "lock:12"));
        assert!(fake.events.iter().any(|event| event == "close"));
        assert!(fake.events.iter().any(|event| event == &format!("remove:{FLAG_FILE}")));
        assert!(fake.events.iter().any(|event| event == &format!("open:{LOCK_FILE}")));
    }

    #[test]
    fn retries_contention_and_fails_bounded() {
        let (local, phone) = std::os::unix::net::UnixStream::pair().unwrap();
        let mut afc = Afc::new(super::super::stream::Stream::plain(local));
        let fake = Fake { lock_failures: 1, ..Fake::default() };
        let server = std::thread::spawn(move || serve(phone, fake));
        let lock = std::thread::spawn(move || with_sync_lock(&mut afc, |_| Ok(())));
        let fake = server.join().unwrap();
        lock.join().unwrap().unwrap();
        assert_eq!(fake.events.iter().filter(|event| *event == "lock:contended").count(), 1);
    }
}
