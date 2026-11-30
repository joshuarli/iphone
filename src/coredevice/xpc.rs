//! RemoteXPC framing, the minimal HTTP/2 transport and RSD service discovery.

use anyhow::{Context, Result, bail};
use std::collections::BTreeMap;
use std::io::{Read, Write};

const WRAPPER_MAGIC: u32 = 0x29b00b92;
const OBJECT_MAGIC: u32 = 0x42133742;
const BODY_VERSION: u32 = 5;
const MAX_MESSAGE: u64 = 16 * 1024 * 1024;

pub const ALWAYS_SET: u32 = 0x1;
pub const DATA_FLAG: u32 = 0x100;
pub const INIT_HANDSHAKE: u32 = 0x400000;
pub const HEARTBEAT_REQUEST: u32 = 0x10000;

#[derive(Clone, Debug, PartialEq)]
pub enum X {
    Null,
    Bool(bool),
    I64(i64),
    U64(u64),
    F64(f64),
    Date(i64),
    Data(Vec<u8>),
    Str(String),
    Uuid([u8; 16]),
    Array(Vec<X>),
    Dict(BTreeMap<String, X>),
    FileTransfer { msg_id: u64, size: u64 },
}

impl X {
    pub fn get(&self, key: &str) -> Option<&X> {
        match self {
            X::Dict(dictionary) => dictionary.get(key),
            _ => None,
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            X::Str(text) => Some(text),
            _ => None,
        }
    }

    #[cfg(test)]
    pub fn as_i64(&self) -> Option<i64> {
        match self {
            X::I64(value) => Some(*value),
            X::U64(value) => i64::try_from(*value).ok(),
            _ => None,
        }
    }
}

pub fn to_json(value: &X) -> serde_json::Value {
    match value {
        X::Null => serde_json::Value::Null,
        X::Bool(enabled) => serde_json::Value::Bool(*enabled),
        X::I64(number) => serde_json::json!(number),
        X::U64(number) => serde_json::json!(number),
        X::F64(number) => serde_json::json!(number),
        X::Date(date) => serde_json::json!(date),
        X::Data(bytes) => serde_json::Value::String(format!("<{} bytes>", bytes.len())),
        X::Str(text) => serde_json::Value::String(text.clone()),
        X::Uuid(bytes) => serde_json::Value::String(
            uuid::Uuid::from_bytes(*bytes).to_string().to_lowercase(),
        ),
        X::Array(values) => serde_json::Value::Array(values.iter().map(to_json).collect()),
        X::Dict(dictionary) => serde_json::Value::Object(
            dictionary.iter().map(|(key, value)| (key.clone(), to_json(value))).collect(),
        ),
        X::FileTransfer { msg_id, size } => serde_json::json!({ "msgId": msg_id, "size": size }),
    }
}

impl From<&str> for X {
    fn from(value: &str) -> Self {
        Self::Str(value.to_owned())
    }
}

impl From<String> for X {
    fn from(value: String) -> Self {
        Self::Str(value)
    }
}

impl From<bool> for X {
    fn from(value: bool) -> Self {
        Self::Bool(value)
    }
}

pub fn xdict(pairs: Vec<(&str, X)>) -> X {
    X::Dict(pairs.into_iter().map(|(key, value)| (key.to_owned(), value)).collect())
}

#[derive(Debug, PartialEq)]
pub struct Message {
    pub flags: u32,
    pub body: Option<X>,
    pub id: u64,
}

fn pad4(length: usize) -> usize {
    (4 - length % 4) % 4
}

fn encode_object(out: &mut Vec<u8>, value: &X) {
    let ty = |out: &mut Vec<u8>, tag: u32| out.extend_from_slice(&tag.to_le_bytes());
    match value {
        X::Null => ty(out, 0x1000),
        X::Bool(enabled) => {
            ty(out, 0x2000);
            out.extend_from_slice(&[*enabled as u8, 0, 0, 0]);
        }
        X::I64(number) => {
            ty(out, 0x3000);
            out.extend_from_slice(&number.to_le_bytes());
        }
        X::U64(number) => {
            ty(out, 0x4000);
            out.extend_from_slice(&number.to_le_bytes());
        }
        X::F64(number) => {
            ty(out, 0x5000);
            out.extend_from_slice(&number.to_le_bytes());
        }
        X::Date(date) => {
            ty(out, 0x7000);
            out.extend_from_slice(&date.to_le_bytes());
        }
        X::Data(bytes) => {
            ty(out, 0x8000);
            out.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
            out.extend_from_slice(bytes);
            out.extend(std::iter::repeat_n(0, pad4(bytes.len())));
        }
        X::Str(text) => {
            ty(out, 0x9000);
            out.extend_from_slice(&(text.len() as u32 + 1).to_le_bytes());
            out.extend_from_slice(text.as_bytes());
            out.extend(std::iter::repeat_n(0, 1 + pad4(text.len() + 1)));
        }
        X::Uuid(bytes) => {
            ty(out, 0xa000);
            out.extend_from_slice(bytes);
        }
        X::Array(values) => {
            let mut body = Vec::new();
            for value in values {
                encode_object(&mut body, value);
            }
            ty(out, 0xe000);
            out.extend_from_slice(&(body.len() as u32 + 4).to_le_bytes());
            out.extend_from_slice(&(values.len() as u32).to_le_bytes());
            out.extend_from_slice(&body);
        }
        X::Dict(dictionary) => {
            let mut body = Vec::new();
            body.extend_from_slice(&(dictionary.len() as u32).to_le_bytes());
            for (key, value) in dictionary {
                body.extend_from_slice(key.as_bytes());
                body.extend(std::iter::repeat_n(0, 1 + pad4(key.len() + 1)));
                encode_object(&mut body, value);
            }
            ty(out, 0xf000);
            out.extend_from_slice(&(body.len() as u32).to_le_bytes());
            out.extend_from_slice(&body);
        }
        X::FileTransfer { msg_id, size } => {
            ty(out, 0x1a000);
            out.extend_from_slice(&msg_id.to_le_bytes());
            encode_object(out, &xdict(vec![("s", X::U64(*size))]));
        }
    }
}

pub fn encode_message(message: &Message) -> Vec<u8> {
    let mut out = Vec::with_capacity(64);
    out.extend_from_slice(&WRAPPER_MAGIC.to_le_bytes());
    out.extend_from_slice(&message.flags.to_le_bytes());
    match &message.body {
        None => {
            out.extend_from_slice(&0u64.to_le_bytes());
            out.extend_from_slice(&message.id.to_le_bytes());
        }
        Some(body) => {
            let mut encoded = Vec::new();
            encode_object(&mut encoded, body);
            out.extend_from_slice(&(encoded.len() as u64 + 8).to_le_bytes());
            out.extend_from_slice(&message.id.to_le_bytes());
            out.extend_from_slice(&OBJECT_MAGIC.to_le_bytes());
            out.extend_from_slice(&BODY_VERSION.to_le_bytes());
            out.extend_from_slice(&encoded);
        }
    }
    out
}

struct Cursor<'a>(&'a [u8]);

impl Cursor<'_> {
    fn take(&mut self, length: usize) -> Result<&[u8]> {
        if self.0.len() < length {
            bail!("xpc: need {length} bytes, have {}", self.0.len());
        }
        let (head, tail) = self.0.split_at(length);
        self.0 = tail;
        Ok(head)
    }

    fn u32(&mut self) -> Result<u32> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into().expect("four bytes")))
    }

    fn u64(&mut self) -> Result<u64> {
        Ok(u64::from_le_bytes(self.take(8)?.try_into().expect("eight bytes")))
    }
}

fn decode_object(cursor: &mut Cursor<'_>) -> Result<X> {
    let tag = cursor.u32()?;
    Ok(match tag {
        0x1000 => X::Null,
        0x2000 => X::Bool(cursor.take(4)?[0] != 0),
        0x3000 => X::I64(cursor.u64()? as i64),
        0x4000 => X::U64(cursor.u64()?),
        0x5000 => X::F64(f64::from_bits(cursor.u64()?)),
        0x7000 => X::Date(cursor.u64()? as i64),
        0x8000 => {
            let length = cursor.u32()? as usize;
            let bytes = cursor.take(length)?.to_vec();
            cursor.take(pad4(length))?;
            X::Data(bytes)
        }
        0x9000 => {
            let length = cursor.u32()? as usize;
            let text = std::str::from_utf8(cursor.take(length)?)
                .context("xpc: string is not valid UTF-8")?
                .trim_end_matches('\0')
                .to_owned();
            cursor.take(pad4(length))?;
            X::Str(text)
        }
        0xa000 => X::Uuid(cursor.take(16)?.try_into().expect("sixteen bytes")),
        0xe000 => {
            let _length = cursor.u32()?;
            let count = cursor.u32()? as usize;
            if count > cursor.0.len() {
                bail!("xpc: array count exceeds payload");
            }
            let mut values = Vec::with_capacity(count);
            for _ in 0..count {
                values.push(decode_object(cursor)?);
            }
            X::Array(values)
        }
        0xf000 => {
            let _length = cursor.u32()?;
            let count = cursor.u32()? as usize;
            if count > cursor.0.len() {
                bail!("xpc: dictionary count exceeds payload");
            }
            let mut dictionary = BTreeMap::new();
            for _ in 0..count {
                let end = cursor
                    .0
                    .iter()
                    .position(|&byte| byte == 0)
                    .ok_or_else(|| anyhow::anyhow!("xpc: unterminated key"))?;
                let key = std::str::from_utf8(cursor.take(end)?)
                    .context("xpc: dictionary key is not valid UTF-8")?
                    .to_owned();
                cursor.take(1 + pad4(end + 1))?;
                dictionary.insert(key, decode_object(cursor)?);
            }
            X::Dict(dictionary)
        }
        0x1a000 => {
            let msg_id = cursor.u64()?;
            let dictionary = decode_object(cursor)?;
            let size = match dictionary.get("s") {
                Some(X::U64(size)) => *size,
                _ => bail!("xpc: file transfer without size"),
            };
            X::FileTransfer { msg_id, size }
        }
        _ => bail!("xpc: unknown type 0x{tag:x}"),
    })
}

pub fn decode_message(reader: &mut impl Read) -> Result<Message> {
    let mut header = [0u8; 24];
    reader.read_exact(&mut header).context("xpc message header")?;
    if u32::from_le_bytes(header[0..4].try_into().expect("four bytes")) != WRAPPER_MAGIC {
        bail!("DecodeMessage: wrong magic number");
    }
    let flags = u32::from_le_bytes(header[4..8].try_into().expect("four bytes"));
    let length = u64::from_le_bytes(header[8..16].try_into().expect("eight bytes"));
    let id = u64::from_le_bytes(header[16..24].try_into().expect("eight bytes"));
    if length == 0 {
        return Ok(Message { flags, body: None, id });
    }
    if !(8..=MAX_MESSAGE).contains(&length) {
        bail!("xpc: bad body length {length}");
    }
    let mut body = vec![0u8; length as usize];
    reader.read_exact(&mut body).context("xpc message body")?;
    let mut cursor = Cursor(&body);
    if cursor.u32()? != OBJECT_MAGIC {
        bail!("xpc: wrong object magic");
    }
    if cursor.u32()? != BODY_VERSION {
        bail!("xpc: unexpected body version");
    }
    Ok(Message { flags, body: Some(decode_object(&mut cursor)?), id })
}

const H2_DATA: u8 = 0;
const H2_HEADERS: u8 = 1;
const H2_RST: u8 = 3;
const H2_SETTINGS: u8 = 4;
const H2_GOAWAY: u8 = 7;
const H2_WINDOW_UPDATE: u8 = 8;

fn h2_frame(out: &mut Vec<u8>, ty: u8, flags: u8, stream: u32, payload: &[u8]) {
    let length = payload.len() as u32;
    out.extend_from_slice(&[(length >> 16) as u8, (length >> 8) as u8, length as u8, ty, flags]);
    out.extend_from_slice(&stream.to_be_bytes());
    out.extend_from_slice(payload);
}

pub const CLIENT_SERVER: u32 = 1;
pub const SERVER_CLIENT: u32 = 3;

pub struct XpcConn<S: Read + Write> {
    pub stream: S,
    buffers: [Vec<u8>; 2],
    opened: [bool; 2],
    out: Vec<u8>,
}

impl<S: Read + Write> XpcConn<S> {
    pub fn open(stream: S) -> Result<Self> {
        let mut conn = Self {
            stream,
            buffers: [Vec::new(), Vec::new()],
            opened: [false; 2],
            out: Vec::with_capacity(512),
        };
        conn.out.extend_from_slice(b"PRI * HTTP/2.0\r\n\r\nSM\r\n\r\n");
        let mut settings = Vec::new();
        settings.extend_from_slice(&3u16.to_be_bytes());
        settings.extend_from_slice(&100u32.to_be_bytes());
        settings.extend_from_slice(&4u16.to_be_bytes());
        settings.extend_from_slice(&1048576u32.to_be_bytes());
        h2_frame(&mut conn.out, H2_SETTINGS, 0, 0, &settings);
        h2_frame(&mut conn.out, H2_WINDOW_UPDATE, 0, 0, &983041u32.to_be_bytes());
        conn.queue(
            CLIENT_SERVER,
            &Message { flags: ALWAYS_SET, body: Some(X::Dict(BTreeMap::new())), id: 0 },
        );
        conn.queue(
            SERVER_CLIENT,
            &Message { flags: INIT_HANDSHAKE | ALWAYS_SET, body: None, id: 0 },
        );
        conn.queue(CLIENT_SERVER, &Message { flags: 0x201, body: None, id: 0 });
        conn.flush()?;
        Ok(conn)
    }

    pub fn connect(stream: S) -> Result<Self> {
        let mut conn = Self::open(stream)?;
        conn.recv(CLIENT_SERVER)?;
        conn.recv(SERVER_CLIENT)?;
        conn.recv(CLIENT_SERVER)?;
        Ok(conn)
    }

    fn queue(&mut self, stream: u32, message: &Message) {
        let index = (stream == SERVER_CLIENT) as usize;
        if !self.opened[index] {
            self.opened[index] = true;
            h2_frame(&mut self.out, H2_HEADERS, 0x4, stream, &[]);
        }
        for chunk in encode_message(message).chunks(16384) {
            h2_frame(&mut self.out, H2_DATA, 0, stream, chunk);
        }
    }

    fn flush(&mut self) -> Result<()> {
        self.stream.write_all(&self.out)?;
        self.stream.flush()?;
        self.out.clear();
        Ok(())
    }

    pub fn send(&mut self, body: X, extra_flags: u32) -> Result<()> {
        self.queue(
            CLIENT_SERVER,
            &Message {
                flags: ALWAYS_SET | DATA_FLAG | extra_flags,
                body: Some(body),
                id: 1,
            },
        );
        self.flush()
    }

    fn read_frame(&mut self) -> Result<()> {
        let mut header = [0u8; 9];
        self.stream.read_exact(&mut header).context("xpc frame header")?;
        let length = (header[0] as usize) << 16 | (header[1] as usize) << 8 | header[2] as usize;
        let (ty, flags) = (header[3], header[4]);
        let stream = u32::from_be_bytes(header[5..9].try_into().expect("four bytes")) & 0x7fff_ffff;
        let mut payload = vec![0u8; length];
        self.stream.read_exact(&mut payload).context("xpc frame payload")?;
        match ty {
            H2_DATA => match stream {
                CLIENT_SERVER => self.buffers[0].extend_from_slice(&payload),
                SERVER_CLIENT => self.buffers[1].extend_from_slice(&payload),
                _ => bail!("readDataFrame: unknown stream id {stream}"),
            },
            H2_SETTINGS if flags & 1 == 0 => {
                h2_frame(&mut self.out, H2_SETTINGS, 1, 0, &[]);
                self.flush()?;
            }
            H2_GOAWAY => bail!("received GOAWAY"),
            H2_RST => bail!("got RST frame"),
            _ => {}
        }
        Ok(())
    }

    pub fn recv(&mut self, stream: u32) -> Result<Message> {
        let index = (stream == SERVER_CLIENT) as usize;
        loop {
            let buffer = &self.buffers[index];
            if buffer.len() >= 24 {
                let body_length = u64::from_le_bytes(buffer[8..16].try_into().expect("eight bytes")) as usize;
                if buffer.len() >= 24 + body_length {
                    let mut cursor = &buffer[..24 + body_length];
                    let message = decode_message(&mut cursor)?;
                    self.buffers[index].drain(..24 + body_length);
                    return Ok(message);
                }
            }
            self.read_frame()?;
        }
    }

    pub fn recv_body(&mut self, stream: u32) -> Result<X> {
        loop {
            if let Some(body) = self.recv(stream)?.body {
                return Ok(body);
            }
        }
    }

    pub fn send_device_handshake(&mut self, uuid: uuid::Uuid) -> Result<()> {
        self.send(
            xdict(vec![
                ("MessageType", "Handshake".into()),
                ("MessagingProtocolVersion", X::U64(7)),
                ("UUID", X::Uuid(*uuid.as_bytes())),
                (
                    "Properties",
                    xdict(vec![
                        ("RemoteXPCVersionFlags", X::U64(0x0100_0000_0000_0006)),
                        ("SensitivePropertiesVisible", X::Bool(true)),
                    ]),
                ),
                ("Services", X::Dict(BTreeMap::new())),
            ]),
            0,
        )
    }
}

#[derive(Debug, Clone)]
pub struct Rsd {
    pub udid: String,
    pub uuid: Option<String>,
    pub services: BTreeMap<String, u16>,
}

pub fn parse_rsd_handshake(message: &X) -> Result<Rsd> {
    if message.get("MessageType").and_then(X::as_str) != Some("Handshake") {
        bail!("Handshake: unknown response");
    }
    let udid = message
        .get("Properties")
        .and_then(|value| value.get("UniqueDeviceID"))
        .and_then(X::as_str)
        .unwrap_or("")
        .to_owned();
    if udid.is_empty() {
        bail!("Handshake: could not read UDID");
    }
    let mut services = BTreeMap::new();
    if let Some(X::Dict(entries)) = message.get("Services") {
        for (name, service) in entries {
            if let Some(port) = service.get("Port").and_then(X::as_str).and_then(|port| port.parse().ok()) {
                services.insert(name.clone(), port);
            }
        }
    }
    let uuid = match message.get("UUID") {
        Some(X::Uuid(bytes)) => Some(uuid::Uuid::from_bytes(*bytes).to_string().to_uppercase()),
        _ => None,
    };
    Ok(Rsd { udid, uuid, services })
}

pub fn rsd_handshake<S: Read + Write>(stream: S) -> Result<Rsd> {
    let mut conn = XpcConn::connect(stream)?;
    conn.send_device_handshake(stable_host_uuid())?;
    let body = conn.recv_body(CLIENT_SERVER)?;
    parse_rsd_handshake(&body)
}

pub fn service_port(services: &BTreeMap<String, u16>, name: &str) -> Option<u16> {
    services
        .get(name)
        .or_else(|| services.get(&format!("{name}.shim.remote")))
        .copied()
}

#[cfg(test)]
pub fn coredevice_request(device_id: &str, feature: &str, action: Option<&str>, input: X) -> X {
    let mut request = xdict(vec![
        ("CoreDevice.CoreDeviceDDIProtocolVersion", X::I64(if action.is_some() { 2 } else { 0 })),
        ("CoreDevice.action", xdict(vec![])),
        (
            "CoreDevice.coreDeviceVersion",
            xdict(vec![
                (
                    "components",
                    X::Array(vec![X::U64(0x15c), X::U64(1), X::U64(0), X::U64(0), X::U64(0)]),
                ),
                ("originalComponentsCount", X::I64(2)),
                ("stringValue", "348.1".into()),
            ]),
        ),
        ("CoreDevice.deviceIdentifier", device_id.into()),
        ("CoreDevice.featureIdentifier", feature.into()),
        ("CoreDevice.input", input),
        (
            "CoreDevice.invocationIdentifier",
            uuid::Uuid::new_v4().to_string().to_uppercase().into(),
        ),
    ]);
    if let (Some(action), X::Dict(dictionary)) = (action, &mut request) {
        dictionary.insert("CoreDevice.actionIdentifier".to_owned(), action.into());
    }
    request
}

pub fn coredevice_invoke_request(
    _device_id: &str,
    feature: Option<&str>,
    action: Option<&str>,
    input: X,
    version: &str,
) -> X {
    let components: Vec<X> = version
        .split('.')
        .filter_map(|part| part.parse::<u64>().ok())
        .map(X::U64)
        .collect();
    let mut request = xdict(vec![
        ("CoreDevice.CoreDeviceDDIProtocolVersion", X::I64(if action.is_some() { 2 } else { 0 })),
        ("CoreDevice.action", X::Dict(BTreeMap::new())),
        (
            "CoreDevice.coreDeviceVersion",
            xdict(vec![
                ("components", X::Array(components)),
                ("originalComponentsCount", X::I64(2)),
                ("stringValue", version.into()),
            ]),
        ),
        ("CoreDevice.deviceIdentifier", uuid::Uuid::new_v4().to_string().to_uppercase().into()),
        ("CoreDevice.input", input),
        ("CoreDevice.invocationIdentifier", uuid::Uuid::new_v4().to_string().to_uppercase().into()),
    ]);
    if let Some(feature) = feature
        && let X::Dict(dictionary) = &mut request {
            dictionary.insert("CoreDevice.featureIdentifier".to_owned(), feature.into());
        }
    if let Some(action) = action
        && let X::Dict(dictionary) = &mut request {
            dictionary.insert("CoreDevice.actionIdentifier".to_owned(), action.into());
        }
    request
}

pub fn coredevice_action_request(device_id: &str, action: &str, input: X, version: &str) -> X {
    coredevice_invoke_request(device_id, None, Some(action), input, version)
}

pub fn stable_host_uuid() -> uuid::Uuid {
    static UUID: std::sync::OnceLock<uuid::Uuid> = std::sync::OnceLock::new();
    *UUID.get_or_init(|| match host_name() {
        Some(name) => uuid::Uuid::new_v3(&uuid::Uuid::NAMESPACE_DNS, name.as_bytes()),
        None => uuid::Uuid::new_v4(),
    })
}

#[cfg(unix)]
fn host_name() -> Option<String> {
    let mut buffer = [0u8; 256];
    // SAFETY: `buffer` is valid for its full length; gethostname NUL-terminates
    // on success when the name fits, and the length below is capped at 256.
    let result = unsafe { libc::gethostname(buffer.as_mut_ptr().cast(), buffer.len()) };
    if result != 0 {
        return None;
    }
    let length = buffer.iter().position(|&byte| byte == 0).unwrap_or(buffer.len());
    let name = std::str::from_utf8(&buffer[..length]).ok()?;
    (!name.is_empty()).then(|| name.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn big_messages_go_out_in_sixteen_k_frames() {
        let mut conn = XpcConn {
            stream: std::io::Cursor::new(Vec::new()),
            buffers: [vec![], vec![]],
            opened: [true; 2],
            out: vec![],
        };
        conn.queue(
            CLIENT_SERVER,
            &Message { flags: ALWAYS_SET, body: Some(X::Data(vec![0; 40000])), id: 1 },
        );
        let mut out = &conn.out[..];
        let mut sizes = Vec::new();
        while !out.is_empty() {
            let length = u32::from_be_bytes([0, out[0], out[1], out[2]]) as usize;
            sizes.push(length);
            out = &out[9 + length..];
        }
        assert_eq!(sizes.len(), 3);
        assert!(sizes.iter().all(|&length| length <= 16384));
    }

    const UUID: [u8; 16] = [
        0x45, 0x88, 0xd2, 0xdb, 0x23, 0x40, 0x6c, 0x41, 0xbe, 0x63, 0x45, 0x96, 0xc6, 0xae, 0x7f, 0xe3,
    ];

    fn wrap(flags: u32, id: u64, body: &[u8]) -> Vec<u8> {
        let mut message = vec![0x92, 0x0b, 0xb0, 0x29];
        message.extend(flags.to_le_bytes());
        message.extend((body.len() as u64).to_le_bytes());
        message.extend(id.to_le_bytes());
        message.extend_from_slice(body);
        message
    }

    fn dict_body(count: u32, entries: &[&[u8]]) -> Vec<u8> {
        let entries = entries.concat();
        let mut body = vec![0x42, 0x37, 0x13, 0x42, 5, 0, 0, 0, 0x00, 0xf0, 0, 0];
        body.extend(((entries.len() + 4) as u32).to_le_bytes());
        body.extend(count.to_le_bytes());
        body.extend(entries);
        body
    }

    fn every_type() -> Vec<u8> {
        let (float, negative) = (1.5f64.to_le_bytes(), (-1i64).to_le_bytes());
        let entries: &[&[u8]] = &[
            b"args\0\0\0\0",
            &[0x00, 0xe0, 0, 0, 16, 0, 0, 0, 1, 0, 0, 0],
            &[0x00, 0x90, 0, 0, 2, 0, 0, 0],
            b"x\0\0\0",
            b"data\0\0\0\0",
            &[0x00, 0x80, 0, 0, 3, 0, 0, 0, 1, 2, 3, 0],
            b"env\0",
            &[0x00, 0xf0, 0, 0, 28, 0, 0, 0, 1, 0, 0, 0],
            b"TERM\0\0\0\0",
            &[0x00, 0x90, 0, 0, 5, 0, 0, 0],
            b"dumb\0\0\0\0",
            b"f\0\0\0",
            &[0x00, 0x50, 0, 0],
            &float,
            b"n\0\0\0",
            &[0x00, 0x30, 0, 0],
            &negative,
            b"null\0\0\0\0",
            &[0x00, 0x10, 0, 0],
            b"ok\0\0",
            &[0x00, 0x20, 0, 0, 1, 0, 0, 0],
            b"pid\0",
            &[0x00, 0x40, 0, 0, 7, 0, 0, 0, 0, 0, 0, 0],
            b"uuid\0\0\0\0",
            &[0x00, 0xa0, 0, 0],
            &UUID,
        ];
        wrap(ALWAYS_SET | DATA_FLAG, 1, &dict_body(9, entries))
    }

    #[test]
    fn empty_dictionary_and_header_only_roundtrip() {
        let raw = wrap(ALWAYS_SET, 0, &dict_body(0, &[]));
        let message = decode_message(&mut &raw[..]).unwrap();
        assert_eq!((message.flags, message.id), (ALWAYS_SET, 0));
        assert_eq!(message.body, Some(X::Dict(BTreeMap::new())));
        assert_eq!(encode_message(&message), raw);
        let raw = wrap(ALWAYS_SET | INIT_HANDSHAKE, 0, &[]);
        let message = decode_message(&mut &raw[..]).unwrap();
        assert!(message.body.is_none());
        assert_eq!(encode_message(&message), raw);
    }

    #[test]
    fn dictionary_of_every_type_decodes_and_reencodes() {
        let raw = every_type();
        let message = decode_message(&mut &raw[..]).unwrap();
        assert_eq!(
            message.body,
            Some(xdict(vec![
                ("args", X::Array(vec!["x".into()])),
                ("data", X::Data(vec![1, 2, 3])),
                ("env", xdict(vec![("TERM", "dumb".into())])),
                ("f", X::F64(1.5)),
                ("n", X::I64(-1)),
                ("null", X::Null),
                ("ok", X::Bool(true)),
                ("pid", X::U64(7)),
                ("uuid", X::Uuid(UUID)),
            ]))
        );
        assert_eq!(encode_message(&message), raw);
    }

    #[test]
    fn encode_decode_roundtrip() {
        let cases = vec![
            Some(xdict(vec![])),
            None,
            Some(xdict(vec![("key", "value".into()), ("key-key", "value".into())])),
            Some(xdict(vec![
                ("key1", "string-val".into()),
                (
                    "nested-dict",
                    xdict(vec![
                        ("bool", X::Bool(true)),
                        ("int64", X::I64(123)),
                        ("uint64", X::U64(321)),
                        ("data", X::Data(vec![1])),
                        ("double", X::F64(1.2)),
                    ]),
                ),
            ])),
            Some(xdict(vec![("null", X::Null)])),
            Some(xdict(vec![("array", X::Array(vec![X::U64(1), X::U64(2), X::U64(3)]))])),
            Some(xdict(vec![("uuidvalue", X::Uuid(UUID))])),
        ];
        for body in cases {
            let message = Message { flags: ALWAYS_SET | DATA_FLAG, body: body.clone(), id: 0 };
            let decoded = decode_message(&mut &encode_message(&message)[..]).unwrap();
            assert_eq!(decoded.body, body);
            assert_eq!(decoded.flags, ALWAYS_SET | DATA_FLAG);
        }
    }

    #[test]
    fn rsd_ports_and_shim_fallback() {
        let services = xdict(vec![
            ("com.apple.dt.testmanagerd.remote", xdict(vec![("Port", "50340".into())])),
            ("com.apple.syslog_relay.shim.remote", xdict(vec![("Port", "50343".into())])),
            ("com.apple.broken", xdict(vec![("Port", "not-a-number".into())])),
        ]);
        let message = xdict(vec![
            ("MessageType", "Handshake".into()),
            ("Properties", xdict(vec![("UniqueDeviceID", "00008030-001".into())])),
            ("Services", services),
            ("UUID", X::Uuid(UUID)),
        ]);
        let rsd = parse_rsd_handshake(&message).unwrap();
        assert_eq!(rsd.udid, "00008030-001");
        assert_eq!(rsd.uuid.as_deref(), Some("4588D2DB-2340-6C41-BE63-4596C6AE7FE3"));
        assert_eq!(service_port(&rsd.services, "com.apple.dt.testmanagerd.remote"), Some(50340));
        assert_eq!(service_port(&rsd.services, "com.apple.syslog_relay"), Some(50343));
        assert_eq!(service_port(&rsd.services, "com.apple.broken"), None);
        assert!(parse_rsd_handshake(&xdict(vec![("MessageType", "Other".into())])).is_err());
    }

    #[test]
    fn decode_rejects_garbage() {
        assert!(decode_message(&mut &[0u8; 24][..]).is_err());
        let mut bytes = encode_message(&Message {
            flags: 1,
            body: Some(xdict(vec![("a", X::U64(1))])),
            id: 0,
        });
        bytes.truncate(bytes.len() - 3);
        assert!(decode_message(&mut &bytes[..]).is_err());
    }

    #[test]
    fn coredevice_actions_need_protocol_two() {
        let with = coredevice_request("D", "feature", Some("action"), xdict(vec![]));
        assert_eq!(with.get("CoreDevice.actionIdentifier").and_then(X::as_str), Some("action"));
        assert_eq!(with.get("CoreDevice.CoreDeviceDDIProtocolVersion").and_then(X::as_i64), Some(2));
        let without = coredevice_request("D", "feature", None, xdict(vec![]));
        assert!(without.get("CoreDevice.actionIdentifier").is_none());
        assert_eq!(without.get("CoreDevice.CoreDeviceDDIProtocolVersion").and_then(X::as_i64), Some(0));
    }

    #[test]
    fn host_uuid_is_stable_within_a_process() {
        assert_eq!(stable_host_uuid(), stable_host_uuid());
    }
}
