// Adapted from jkcoxson/idevice (MIT): usbmuxd client framing and the three
// operations this tool needs (ListDevices, ReadPairRecord, Connect).
use std::{
    io::{Read, Write},
    os::unix::net::UnixStream,
    time::Duration,
};

use anyhow::{Context, Result, bail, ensure};
use plist::{Dictionary, Value};

use super::stream::Stream;

pub const SOCKET_FILE: &str = "/var/run/usbmuxd";
const XML_VERSION: u32 = 1;
const PLIST_MESSAGE: u32 = 8;
const MAX_PACKET: usize = 16 * 1024 * 1024;

pub struct Usbmuxd {
    socket: UnixStream,
    tag: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Device {
    pub device_id: u32,
    pub udid: String,
    pub usb: bool,
}

impl Usbmuxd {
    pub fn connect() -> Result<Self> {
        let address = std::env::var("USBMUXD_SOCKET_ADDRESS")
            .unwrap_or_else(|_| SOCKET_FILE.to_owned());
        let socket = Self::open_socket(address)?;
        socket.set_read_timeout(Some(Duration::from_secs(15)))?;
        socket.set_write_timeout(Some(Duration::from_secs(15)))?;
        Ok(Self { socket, tag: 0 })
    }

    fn open_socket(path: String) -> Result<UnixStream> {
        UnixStream::connect(&path)
            .with_context(|| format!("connecting to usbmuxd at {path}; is the phone unlocked and trusted?"))
    }

    fn exchange(&mut self, request: Dictionary) -> Result<Dictionary> {
        let mut xml = Vec::new();
        Value::Dictionary(request)
            .to_writer_xml(&mut xml)
            .context("encoding usbmuxd request")?;
        ensure!(xml.len() + 16 <= MAX_PACKET, "usbmuxd request too large");
        let size = (xml.len() + 16) as u32;
        let mut frame = Vec::with_capacity(xml.len() + 16);
        frame.extend_from_slice(&size.to_le_bytes());
        frame.extend_from_slice(&XML_VERSION.to_le_bytes());
        frame.extend_from_slice(&PLIST_MESSAGE.to_le_bytes());
        frame.extend_from_slice(&self.tag.to_le_bytes());
        frame.extend_from_slice(&xml);
        self.socket.write_all(&frame).context("sending usbmuxd request")?;

        let mut header = [0u8; 16];
        self.socket.read_exact(&mut header).context("reading usbmuxd header")?;
        let size = u32::from_le_bytes(header[..4].try_into().unwrap()) as usize;
        ensure!(
            (16..=MAX_PACKET).contains(&size),
            "invalid usbmuxd packet size {size}"
        );
        let mut body = vec![0u8; size - 16];
        self.socket.read_exact(&mut body).context("reading usbmuxd body")?;
        let value: Value = plist::from_bytes(&body).context("decoding usbmuxd response")?;
        value.into_dictionary().context("usbmuxd response is not a dictionary")
    }

    pub fn list_devices(&mut self) -> Result<Vec<Device>> {
        let mut request = Dictionary::new();
        request.insert("MessageType".into(), "ListDevices".into());
        request.insert("ClientVersionString".into(), "imusic-sync".into());
        request.insert("kLibUSBMuxVersion".into(), 3u64.into());
        let response = self.exchange(request)?;
        let list = response
            .get("DeviceList")
            .and_then(Value::as_array)
            .context("missing DeviceList in usbmuxd response")?;
        let mut devices = Vec::new();
        for entry in list {
            let entry = entry.as_dictionary().context("device entry is not a dictionary")?;
            let device_id = entry
                .get("DeviceID")
                .and_then(Value::as_unsigned_integer)
                .context("device has no DeviceID")? as u32;
            let properties = entry
                .get("Properties")
                .and_then(Value::as_dictionary)
                .context("device has no Properties")?;
            let udid = properties
                .get("SerialNumber")
                .and_then(Value::as_string)
                .context("device has no SerialNumber")?
                .to_owned();
            let usb = properties
                .get("ConnectionType")
                .and_then(Value::as_string)
                == Some("USB");
            devices.push(Device { device_id, udid, usb });
        }
        Ok(devices)
    }

    /// Pair record bytes for an existing trust relationship. Missing pairing is
    /// reported with the standard user action, never by generating new certs.
    pub fn pair_record(&mut self, udid: &str) -> Result<Vec<u8>> {
        let mut request = Dictionary::new();
        request.insert("MessageType".into(), "ReadPairRecord".into());
        request.insert("PairRecordID".into(), udid.into());
        let response = self.exchange(request)?;
        match response.get("PairRecordData").and_then(Value::as_data) {
            Some(data) => Ok(data.to_vec()),
            None => bail!(
                "no pairing record for {udid}. Connect the phone over USB, unlock it, and choose Trust when macOS asks."
            ),
        }
    }

    /// The same socket becomes the raw device stream after Connect.
    pub fn connect_to_service(mut self, device_id: u32, port: u16) -> Result<Stream> {
        let mut request = Dictionary::new();
        request.insert("MessageType".into(), "Connect".into());
        request.insert("DeviceID".into(), device_id.into());
        request.insert("PortNumber".into(), (port.to_be() as u64).into());
        let response = self.exchange(request)?;
        let number = response
            .get("Number")
            .and_then(Value::as_unsigned_integer)
            .context("missing Number in usbmuxd Connect response")?;
        match number {
            0 => Ok(Stream::plain(self.socket)),
            1 => bail!("usbmuxd rejected the Connect command"),
            2 => bail!("usbmuxd does not know this device"),
            3 => bail!("the device refused the service connection; unlock the phone and retry"),
            6 => bail!("unsupported usbmuxd protocol version"),
            other => bail!("unknown usbmuxd Connect error {other}"),
        }
    }
}
