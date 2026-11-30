// Adapted from jkcoxson/idevice (MIT): AFC 40-byte framing and the narrow
// file-operation set needed for staging. No `GetFileHash*` is used: upstream
// reports device resource leaks, so verification is done host-side.
use std::{collections::BTreeMap, io::Read};

use anyhow::{Context, Result, bail, ensure};

use super::stream::{Stream, read_exact_bounded, write_all};

pub const MAGIC: u64 = 0x4141_504c_3641_4643; // "CFA6LPAA" little-endian
const HEADER_LEN: usize = 40;
const MAX_PACKET: usize = 8 * 1024 * 1024;
pub const CHUNK: usize = 1024 * 1024;

const STATUS: u64 = 1;
const REMOVE_PATH: u64 = 8;
const MAKE_DIR: u64 = 9;
const GET_FILE_INFO: u64 = 0x0a;
const FILE_OPEN: u64 = 0x0d;
const READ: u64 = 0x0f;
const WRITE: u64 = 0x10;
const FILE_CLOSE: u64 = 0x14;
const FILE_SET_SIZE: u64 = 0x15;
const RENAME_PATH: u64 = 0x18;
const FILE_LOCK: u64 = 0x1b;
const REMOVE_ALL: u64 = 0x22;

const RDONLY: u64 = 1;
pub const RDWR: u64 = 2;
const WRONLY: u64 = 3;
pub const LOCK_SH: u64 = 5;
pub const LOCK_EX: u64 = 6;
pub const UNLOCK: u64 = 12;

pub struct Afc {
    stream: Stream,
    sequence: u64,
}

struct Packet {
    opcode: u64,
    sequence: u64,
    header_payload: Vec<u8>,
    payload: Vec<u8>,
}

impl Afc {
    pub fn new(stream: Stream) -> Self {
        Self { stream, sequence: 0 }
    }

    pub fn into_stream(self) -> Stream {
        self.stream
    }

    pub fn connected(&mut self) -> Result<()> {
        let info = self.call(0x0b, &[], &[])?;
        ensure!(!info.payload.is_empty(), "AFC device info is empty");
        Ok(())
    }

    fn call(&mut self, opcode: u64, header_payload: &[u8], payload: &[u8]) -> Result<Packet> {
        let entire_len = HEADER_LEN + header_payload.len() + payload.len();
        ensure!(entire_len <= MAX_PACKET, "AFC packet of {entire_len} bytes exceeds bound");
        let sequence = self.sequence;
        self.sequence = self.sequence.wrapping_add(1);
        let mut frame = Vec::with_capacity(entire_len);
        frame.extend_from_slice(&MAGIC.to_le_bytes());
        frame.extend_from_slice(&(entire_len as u64).to_le_bytes());
        frame.extend_from_slice(&((HEADER_LEN + header_payload.len()) as u64).to_le_bytes());
        frame.extend_from_slice(&sequence.to_le_bytes());
        frame.extend_from_slice(&opcode.to_le_bytes());
        frame.extend_from_slice(header_payload);
        frame.extend_from_slice(payload);
        write_all(&mut self.stream, &frame)?;
        self.receive(Some(sequence))
    }

    fn receive(&mut self, expected: Option<u64>) -> Result<Packet> {
        let mut header = [0u8; HEADER_LEN];
        self.stream.read_exact(&mut header).context("reading AFC header")?;
        let mut words = [0u64; 5];
        for (word, chunk) in words.iter_mut().zip(header.chunks_exact(8)) {
            *word = u64::from_le_bytes(chunk.try_into().unwrap());
        }
        let [magic, entire_len, header_len, sequence, opcode] = words;
        ensure!(magic == MAGIC, "invalid AFC magic");
        ensure!(
            header_len >= HEADER_LEN as u64 && header_len <= entire_len && entire_len <= MAX_PACKET as u64,
            "inconsistent AFC header lengths"
        );
        if let Some(expected) = expected {
            ensure!(sequence == expected, "AFC sequence mismatch: got {sequence}, expected {expected}");
        }
        let packet = Packet {
            opcode,
            sequence,
            header_payload: read_exact_bounded(
                &mut self.stream,
                (header_len - HEADER_LEN as u64) as usize,
                MAX_PACKET,
            )?,
            payload: read_exact_bounded(
                &mut self.stream,
                (entire_len - header_len) as usize,
                MAX_PACKET,
            )?,
        };
        if opcode == STATUS {
            ensure!(packet.header_payload.len() >= 8, "AFC status without a code");
            let code = u64::from_le_bytes(packet.header_payload[..8].try_into().unwrap());
            if code != 0 {
                bail!("AFC error {code}");
            }
        }
        Ok(packet)
    }

    pub fn list_dir(&mut self, path: &str) -> Result<Vec<String>> {
        let response = self.call(3, path.as_bytes(), &[])?;
        Ok(split_nul(&response.payload)
            .map(str::to_owned)
            .collect())
    }

    pub fn stat(&mut self, path: &str) -> Result<BTreeMap<String, String>> {
        let response = self.call(GET_FILE_INFO, path.as_bytes(), &[])?;
        let fields = if response.header_payload.is_empty() {
            &response.payload
        } else {
            &response.header_payload
        };
        Ok(parse_kv(fields))
    }

    pub fn file_size(&mut self, path: &str) -> Result<u64> {
        let info = self.stat(path)?;
        Ok(parse_size(&info)? as u64)
    }

    pub fn exists(&mut self, path: &str) -> Result<bool> {
        match self.stat(path) {
            Ok(_) => Ok(true),
            Err(error) if error.to_string().contains("AFC error 8") => Ok(false),
            Err(error) => Err(error),
        }
    }

    pub fn make_dir(&mut self, path: &str) -> Result<()> {
        self.call(MAKE_DIR, path.as_bytes(), &[])?;
        Ok(())
    }

    pub fn ensure_dir(&mut self, path: &str) -> Result<()> {
        if !self.exists(path)? {
            self.make_dir(path)?;
        }
        Ok(())
    }

    pub fn remove(&mut self, path: &str) -> Result<()> {
        self.call(REMOVE_PATH, path.as_bytes(), &[])?;
        Ok(())
    }

    pub fn remove_all(&mut self, path: &str) -> Result<()> {
        self.call(REMOVE_ALL, path.as_bytes(), &[])?;
        Ok(())
    }

    pub fn rename(&mut self, from: &str, to: &str) -> Result<()> {
        let mut payload = from.as_bytes().to_vec();
        payload.push(0);
        payload.extend_from_slice(to.as_bytes());
        payload.push(0);
        self.call(RENAME_PATH, &payload, &[])?;
        Ok(())
    }

    pub fn open(&mut self, path: &str, mode: u64) -> Result<u64> {
        let mut payload = mode.to_le_bytes().to_vec();
        payload.extend_from_slice(path.as_bytes());
        let response = self.call(FILE_OPEN, &payload, &[])?;
        ensure!(response.header_payload.len() >= 8, "AFC FileOpen returned no descriptor");
        Ok(u64::from_le_bytes(response.header_payload[..8].try_into().unwrap()))
    }

    pub fn close(&mut self, fd: u64) -> Result<()> {
        self.call(FILE_CLOSE, &fd.to_le_bytes(), &[])?;
        Ok(())
    }

    pub fn read_at(&mut self, fd: u64, length: usize) -> Result<Vec<u8>> {
        ensure!(length <= CHUNK, "AFC read too large");
        let mut payload = fd.to_le_bytes().to_vec();
        payload.extend_from_slice(&(length as u64).to_le_bytes());
        let response = self.call(READ, &payload, &[])?;
        Ok(response.payload)
    }

    pub fn write(&mut self, fd: u64, bytes: &[u8]) -> Result<()> {
        self.call(WRITE, &fd.to_le_bytes(), bytes)?;
        Ok(())
    }

    pub fn set_size(&mut self, fd: u64, size: u64) -> Result<()> {
        let mut payload = fd.to_le_bytes().to_vec();
        payload.extend_from_slice(&size.to_le_bytes());
        self.call(FILE_SET_SIZE, &payload, &[])?;
        Ok(())
    }

    pub fn lock(&mut self, fd: u64, operation: u64) -> Result<()> {
        let mut payload = fd.to_le_bytes().to_vec();
        payload.extend_from_slice(&operation.to_le_bytes());
        self.call(FILE_LOCK, &payload, &[])?;
        Ok(())
    }

    pub fn read_file(&mut self, path: &str, limit: usize) -> Result<Vec<u8>> {
        let info = self.stat(path)?;
        let size = parse_size(&info)?;
        ensure!(size <= limit, "AFC file {path} of {size} bytes exceeds {limit}");
        let fd = self.open(path, RDONLY)?;
        let mut out = Vec::with_capacity(size);
        while out.len() < size {
            let chunk = self.read_at(fd, (size - out.len()).min(CHUNK))?;
            ensure!(!chunk.is_empty(), "AFC read returned no data before EOF");
            out.extend_from_slice(&chunk);
        }
        self.close(fd)?;
        ensure!(out.len() == size, "AFC short read");
        Ok(out)
    }

    /// Stream and hash a phone-side file host-side with a bounded buffer.
    /// AFC `GetFileHash*` is deliberately avoided (upstream resource leak).
    pub fn hash_file(&mut self, path: &str, limit: usize) -> Result<String> {
        use sha2::{Digest, Sha256};
        let info = self.stat(path)?;
        let size = parse_size(&info)?;
        ensure!(size <= limit, "AFC file {path} of {size} bytes exceeds {limit}");
        let fd = self.open(path, RDONLY)?;
        let mut hasher = Sha256::new();
        let mut remaining = size;
        while remaining > 0 {
            let chunk = self.read_at(fd, remaining.min(CHUNK))?;
            ensure!(!chunk.is_empty(), "AFC read returned no data before EOF");
            hasher.update(&chunk);
            remaining -= chunk.len();
        }
        self.close(fd)?;
        const HEX: &[u8; 16] = b"0123456789abcdef";
        let digest = hasher.finalize();
        let mut out = String::with_capacity(64);
        for byte in digest {
            out.push(HEX[(byte >> 4) as usize] as char);
            out.push(HEX[(byte & 15) as usize] as char);
        }
        Ok(out)
    }

    /// Write a new file in bounded chunks, then verify its size before close.
    /// Fails if the target already exists: staging paths are reserved by ID.
    pub fn write_new(&mut self, path: &str, bytes: &[u8], limit: usize) -> Result<()> {
        ensure!(bytes.len() <= limit, "asset of {} bytes exceeds {limit} bytes", bytes.len());
        ensure!(!self.exists(path)?, "AFC target {path} already exists");
        let fd = self.open(path, WRONLY | RDWR)?;
        for chunk in bytes.chunks(CHUNK) {
            self.write(fd, chunk)?;
        }
        self.set_size(fd, bytes.len() as u64)?;
        self.close(fd)?;
        let info = self.stat(path)?;
        ensure!(parse_size(&info)? == bytes.len(), "AFC wrote the wrong number of bytes to {path}");
        Ok(())
    }
}

fn split_nul(bytes: &[u8]) -> impl Iterator<Item = &str> {
    bytes
        .split(|byte| *byte == 0)
        .filter(|part| !part.is_empty())
        .filter_map(|part| std::str::from_utf8(part).ok())
}

fn parse_kv(bytes: &[u8]) -> BTreeMap<String, String> {
    let fields: Vec<&str> = split_nul(bytes).collect();
    let mut map = BTreeMap::new();
    for pair in fields.chunks(2) {
        if pair.len() == 2 {
            map.insert(pair[0].to_owned(), pair[1].to_owned());
        }
    }
    map
}

fn parse_size(info: &BTreeMap<String, String>) -> Result<usize> {
    info.get("st_size")
        .and_then(|size| size.parse().ok())
        .context("AFC stat has no st_size")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_key_value_payload() {
        let mut payload = b"st_size\01024\0st_ifmt\0S_IFREG\0".to_vec();
        let map = parse_kv(&payload);
        assert_eq!(map.get("st_size").map(String::as_str), Some("1024"));
        assert_eq!(parse_size(&map).unwrap(), 1024);
        payload.truncate(4);
        assert!(parse_kv(&payload).is_empty());
    }

    #[test]
    fn magic_bytes_are_cfa6() {
        assert_eq!(&MAGIC.to_le_bytes(), b"CFA6LPAA");
    }

    fn frame(sequence: u64, opcode: u64, header_payload: &[u8], payload: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        for word in [
            MAGIC,
            (HEADER_LEN + header_payload.len() + payload.len()) as u64,
            (HEADER_LEN + header_payload.len()) as u64,
            sequence,
            opcode,
        ] {
            out.extend_from_slice(&word.to_le_bytes());
        }
        out.extend_from_slice(header_payload);
        out.extend_from_slice(payload);
        out
    }

    fn read_frame(stream: &mut std::os::unix::net::UnixStream) -> (u64, u64, Vec<u8>, Vec<u8>) {
        use std::io::Read;
        let mut header = [0u8; HEADER_LEN];
        stream.read_exact(&mut header).unwrap();
        let words: Vec<u64> = header.chunks_exact(8)
            .map(|chunk| u64::from_le_bytes(chunk.try_into().unwrap())).collect();
        let mut hp = vec![0u8; (words[2] - HEADER_LEN as u64) as usize];
        stream.read_exact(&mut hp).unwrap();
        let mut payload = vec![0u8; (words[1] - words[2]) as usize];
        stream.read_exact(&mut payload).unwrap();
        (words[3], words[4], hp, payload)
    }

    #[test]
    fn write_and_hash_over_a_real_stream() {
        use std::io::Write;
        let (local, mut phone) = std::os::unix::net::UnixStream::pair().unwrap();
        let mut afc = Afc::new(Stream::plain(local));
        let data = b"audio bytes".to_vec();
        let expected = {
            use sha2::{Digest, Sha256};
            hex(&Sha256::digest(&data))
        };
        let thread = std::thread::spawn(move || {
            let mut stored = Vec::new();
            let mut first_stat = true;
            let stat = |sequence: u64, stored: &Vec<u8>| -> Vec<u8> {
                let mut info = b"st_size\0".to_vec();
                info.extend_from_slice(stored.len().to_string().as_bytes());
                info.push(0);
                frame(sequence, GET_FILE_INFO, &info, &[])
            };
            // write_new: stat(absent) -> open -> write -> set_size -> close -> stat
            loop {
                let (sequence, opcode, _, payload) = read_frame(&mut phone);
                match opcode {
                    GET_FILE_INFO => {
                        if first_stat {
                            first_stat = false;
                            phone.write_all(&frame(sequence, STATUS, &8u64.to_le_bytes(), &[])).unwrap();
                        } else {
                            phone.write_all(&stat(sequence, &stored)).unwrap();
                        }
                    }
                    FILE_OPEN => phone.write_all(&frame(sequence, FILE_OPEN, &7u64.to_le_bytes(), &[])).unwrap(),
                    WRITE => {
                        stored.extend_from_slice(&payload);
                        phone.write_all(&frame(sequence, STATUS, &0u64.to_le_bytes(), &[])).unwrap();
                    }
                    FILE_SET_SIZE | FILE_CLOSE => {
                        phone.write_all(&frame(sequence, STATUS, &0u64.to_le_bytes(), &[])).unwrap();
                        if opcode == FILE_CLOSE { break; }
                    }
                    _ => unreachable!(),
                }
            }
            // hash_file: stat -> open -> read -> close
            loop {
                let (sequence, opcode, _, _) = read_frame(&mut phone);
                match opcode {
                    GET_FILE_INFO => phone.write_all(&stat(sequence, &stored)).unwrap(),
                    FILE_OPEN => phone.write_all(&frame(sequence, FILE_OPEN, &7u64.to_le_bytes(), &[])).unwrap(),
                    READ => phone.write_all(&frame(sequence, READ, &[], &stored)).unwrap(),
                    FILE_CLOSE => {
                        phone.write_all(&frame(sequence, STATUS, &0u64.to_le_bytes(), &[])).unwrap();
                        break;
                    }
                    _ => unreachable!(),
                }
            }
        });
        afc.write_new("Airlock/Media/1.m4a", &data, 1024).unwrap();
        assert_eq!(afc.hash_file("Airlock/Media/1.m4a", 1024).unwrap(), expected);
        thread.join().unwrap();
    }

    #[test]
    fn reads_file_info_from_packet_payload() {
        use std::io::Write;
        let (local, mut phone) = std::os::unix::net::UnixStream::pair().unwrap();
        let mut afc = Afc::new(Stream::plain(local));
        let thread = std::thread::spawn(move || loop {
            let (sequence, opcode, _, _) = read_frame(&mut phone);
            match opcode {
                GET_FILE_INFO => phone.write_all(&frame(sequence, GET_FILE_INFO, &[], b"st_size\011\0")).unwrap(),
                FILE_OPEN => phone.write_all(&frame(sequence, FILE_OPEN, &7u64.to_le_bytes(), &[])).unwrap(),
                READ => phone.write_all(&frame(sequence, READ, &[], b"audio bytes")).unwrap(),
                FILE_CLOSE => {
                    phone.write_all(&frame(sequence, STATUS, &0u64.to_le_bytes(), &[])).unwrap();
                    break;
                }
                _ => unreachable!(),
            }
        });
        assert_eq!(afc.read_file("Airlock/Media/1.m4a", 1024).unwrap(), b"audio bytes");
        thread.join().unwrap();
    }

    #[test]
    fn rejects_wrong_magic_and_sequence() {
        use std::io::Write;
        let (local, mut phone) = std::os::unix::net::UnixStream::pair().unwrap();
        let mut afc = Afc::new(Stream::plain(local));
        let client = std::thread::spawn(move || afc.list_dir("x").is_err());
        let (sequence, _, _, _) = read_frame(&mut phone);
        phone.write_all(&frame(sequence + 1, STATUS, &0u64.to_le_bytes(), &[])).unwrap();
        assert!(client.join().unwrap());

        let (local, mut phone) = std::os::unix::net::UnixStream::pair().unwrap();
        let mut afc = Afc::new(Stream::plain(local));
        let client = std::thread::spawn(move || afc.list_dir("x").is_err());
        let (sequence, _, _, _) = read_frame(&mut phone);
        let mut bad = frame(sequence, STATUS, &0u64.to_le_bytes(), &[]);
        bad[0] = 0;
        phone.write_all(&bad).unwrap();
        assert!(client.join().unwrap());
    }

    fn hex(bytes: impl AsRef<[u8]>) -> String {
        const HEX: &[u8; 16] = b"0123456789abcdef";
        let mut out = String::new();
        for byte in bytes.as_ref() {
            out.push(HEX[(byte >> 4) as usize] as char);
            out.push(HEX[(byte & 15) as usize] as char);
        }
        out
    }
}
