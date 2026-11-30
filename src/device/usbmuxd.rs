use std::{
    io::{Read, Write},
    net::{Ipv4Addr, Ipv6Addr, SocketAddr, SocketAddrV4, SocketAddrV6, TcpStream},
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
pub enum Transport {
    Usb,
    Network(SocketAddr),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Device {
    pub device_id: u32,
    pub udid: String,
    pub transport: Transport,
}

impl Device {
    pub fn connect(&self, port: u16) -> Result<Stream> {
        match self.transport {
            Transport::Usb => Usbmuxd::connect()?.connect_to_service(self.device_id, port),
            Transport::Network(address) => {
                let address = match address {
                    SocketAddr::V4(address) => {
                        SocketAddr::V4(SocketAddrV4::new(*address.ip(), port))
                    }
                    SocketAddr::V6(address) => SocketAddr::V6(SocketAddrV6::new(
                        *address.ip(),
                        port,
                        address.flowinfo(),
                        address.scope_id(),
                    )),
                };
                let socket = TcpStream::connect_timeout(&address, Duration::from_secs(15))
                    .with_context(|| format!("connecting to {address} over Wi-Fi"))?;
                socket.set_read_timeout(Some(Duration::from_secs(15)))?;
                socket.set_write_timeout(Some(Duration::from_secs(15)))?;
                Ok(Stream::tcp(socket))
            }
        }
    }
}

fn parse_network_address(data: &[u8]) -> Result<SocketAddr> {
    ensure!(data.len() >= 2, "truncated usbmuxd NetworkAddress");
    let length = data[0] as usize;
    ensure!(length <= data.len(), "usbmuxd NetworkAddress length {length} exceeds field");
    match data[1] {
        2 => {
            ensure!(length >= 8, "truncated usbmuxd IPv4 NetworkAddress");
            let octets: [u8; 4] = data[4..8].try_into().expect("four address bytes");
            Ok(SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::from(octets), 0)))
        }
        30 => {
            ensure!(length >= 28, "truncated usbmuxd IPv6 NetworkAddress");
            let octets: [u8; 16] = data[8..24].try_into().expect("sixteen address bytes");
            let scope = u32::from_le_bytes(data[24..28].try_into().expect("scope id"));
            Ok(SocketAddr::V6(SocketAddrV6::new(Ipv6Addr::from(octets), 0, 0, scope)))
        }
        family => bail!("unsupported usbmuxd NetworkAddress family {family}"),
    }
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
        request.insert("ClientVersionString".into(), "iphone".into());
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
            let transport = match properties.get("ConnectionType").and_then(Value::as_string) {
                Some("USB") => Transport::Usb,
                Some("Network") => {
                    let address = properties
                        .get("NetworkAddress")
                        .and_then(Value::as_data)
                        .context("network device has no NetworkAddress")?;
                    Transport::Network(parse_network_address(address)?)
                }
                Some(other) => bail!("unsupported device connection type {other}"),
                None => bail!("device has no ConnectionType"),
            };
            devices.push(Device { device_id, udid, transport });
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

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};

    use super::*;

    #[test]
    fn parses_ipv4_network_address() {
        let sockaddr = [0x10, 0x02, 0x00, 0x00, 10, 0, 1, 4, 0, 0, 0, 0, 0, 0, 0, 0];
        assert_eq!(
            parse_network_address(&sockaddr).unwrap(),
            SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::new(10, 0, 1, 4), 0))
        );
    }

    #[test]
    fn parses_ipv6_network_address_with_scope() {
        let mut sockaddr = [0u8; 28];
        sockaddr[0] = 28;
        sockaddr[1] = 30;
        sockaddr[8..24].copy_from_slice(&[
            0xfe, 0x80, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
            0xbc, 0xe0, 0x39, 0xff, 0xfe, 0x17, 0xe0, 0x43,
        ]);
        sockaddr[24..28].copy_from_slice(&12u32.to_le_bytes());
        assert_eq!(
            parse_network_address(&sockaddr).unwrap(),
            SocketAddr::V6(SocketAddrV6::new(
                Ipv6Addr::new(0xfe80, 0, 0, 0, 0xbce0, 0x39ff, 0xfe17, 0xe043),
                0,
                0,
                12
            ))
        );
    }

    #[test]
    fn rejects_malformed_network_address() {
        assert!(parse_network_address(&[]).is_err());
        assert!(parse_network_address(&[16, 2, 0, 0, 10]).is_err());
        assert!(parse_network_address(&[16, 9, 0, 0, 10, 0, 1, 4]).is_err());
        assert!(parse_network_address(&[28, 30, 0, 0, 0, 0, 0, 0]).is_err());
    }

    #[test]
    fn network_device_connects_over_tcp() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let device = Device {
            device_id: 1,
            udid: "test-device".into(),
            transport: Transport::Network(SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::LOCALHOST, 0))),
        };
        let mut stream = device.connect(port).unwrap();
        stream.write_all(b"ping").unwrap();
        stream.flush().unwrap();
        let (mut server, _) = listener.accept().unwrap();
        server.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        let mut buffer = [0u8; 4];
        server.read_exact(&mut buffer).unwrap();
        server.write_all(&buffer).unwrap();
        let mut reply = [0u8; 4];
        stream.read_exact(&mut reply).unwrap();
        assert_eq!(&reply, b"ping");
    }
}
