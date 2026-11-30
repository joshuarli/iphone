//! A command-scoped userspace CDTunnel: CoreDeviceProxy over paired Lockdown,
//! smoltcp carrying the device's IPv6 traffic, and a loopback TCP proxy.

use anyhow::{Context, Result, bail, ensure};
use mio::net::{TcpListener as MioListener, TcpStream as MioTcp};
use mio::{Events, Interest, Poll, Token};
use smoltcp::iface::{Config, Interface, SocketHandle, SocketSet};
use smoltcp::phy::{Device as PhyDevice, DeviceCapabilities, Medium, RxToken, TxToken};
use smoltcp::socket::{tcp, udp};
use smoltcp::time::Instant as SInstant;
use smoltcp::wire::{HardwareAddress, IpAddress, IpCidr, IpEndpoint, Ipv6Address};
use std::collections::{BTreeMap, VecDeque};
use std::io::{BufReader, ErrorKind, Read, Write};
use std::net::{Ipv6Addr, SocketAddrV6, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::Duration;

use super::xpc::{self, Rsd};
use super::ProxySource;

pub const CORE_DEVICE_PROXY: &str = "com.apple.internal.devicecompute.CoreDeviceProxy";
const REQUESTED_MTU: u32 = 8000;
const CLIENT_BUF: usize = 1 << 20;
const MAX_QUEUE_PACKETS: usize = 256;
const MAX_PLAINTEXT: usize = 1 << 20;
const MAX_CLIENTS: usize = 64;
const REPLY_TIMEOUT: Duration = Duration::from_secs(30);

#[derive(Clone, Debug)]
pub struct TunnelParams {
    pub server_address: Ipv6Addr,
    pub server_rsd_port: u16,
    pub client_address: Ipv6Addr,
    pub prefix_len: u8,
    pub mtu: usize,
}

pub fn cdtunnel_request(mtu: u32) -> Vec<u8> {
    let body = format!("{{\"type\":\"clientHandshakeRequest\",\"mtu\":{mtu}}}");
    let mut out = b"CDTunnel".to_vec();
    out.extend_from_slice(&(body.len() as u16).to_be_bytes());
    out.extend_from_slice(body.as_bytes());
    out
}

pub fn parse_cdtunnel_response(reader: &mut impl Read) -> Result<TunnelParams> {
    let mut header = [0u8; 10];
    reader.read_exact(&mut header).context("reading CDTunnel header")?;
    if &header[..8] != b"CDTunnel" {
        bail!("CDTunnel: bad magic");
    }
    let mut body = vec![0u8; u16::from_be_bytes([header[8], header[9]]) as usize];
    reader.read_exact(&mut body).context("reading CDTunnel response")?;
    let value: serde_json::Value = serde_json::from_slice(&body).context("decoding CDTunnel response")?;
    let address = |field: &str| -> Result<Ipv6Addr> {
        value
            .get(field)
            .and_then(serde_json::Value::as_str)
            .and_then(|text| text.parse().ok())
            .with_context(|| format!("CDTunnel: bad address in {field}"))
    };
    let client = value.get("clientParameters").context("CDTunnel: no clientParameters")?;
    let mask: Ipv6Addr = client
        .get("netmask")
        .and_then(serde_json::Value::as_str)
        .and_then(|text| text.parse().ok())
        .unwrap_or(Ipv6Addr::new(0xffff, 0xffff, 0xffff, 0xffff, 0, 0, 0, 0));
    Ok(TunnelParams {
        server_address: address("serverAddress")?,
        server_rsd_port: u16::try_from(
            value.get("serverRSDPort").and_then(serde_json::Value::as_u64).unwrap_or(58783),
        )
        .context("CDTunnel: serverRSDPort out of range")?,
        client_address: client
            .get("address")
            .and_then(serde_json::Value::as_str)
            .and_then(|text| text.parse().ok())
            .context("CDTunnel: bad client address")?,
        prefix_len: u128::from(mask).count_ones() as u8,
        mtu: client.get("mtu").and_then(serde_json::Value::as_u64).unwrap_or(1280) as usize,
    })
}

struct QueueDevice {
    rx: VecDeque<Vec<u8>>,
    tx: VecDeque<Vec<u8>>,
    mtu: usize,
}

struct Rx(Vec<u8>);
struct Tx<'a>(&'a mut VecDeque<Vec<u8>>);

impl RxToken for Rx {
    fn consume<R, F: FnOnce(&[u8]) -> R>(self, f: F) -> R {
        f(&self.0)
    }
}

impl TxToken for Tx<'_> {
    fn consume<R, F: FnOnce(&mut [u8]) -> R>(self, length: usize, f: F) -> R {
        let mut bytes = vec![0u8; length];
        let result = f(&mut bytes);
        if self.0.len() < MAX_QUEUE_PACKETS {
            self.0.push_back(bytes);
        }
        result
    }
}

impl PhyDevice for QueueDevice {
    type RxToken<'a> = Rx;
    type TxToken<'a> = Tx<'a>;

    fn receive(&mut self, _: SInstant) -> Option<(Rx, Tx<'_>)> {
        let packet = self.rx.pop_front()?;
        Some((Rx(packet), Tx(&mut self.tx)))
    }

    fn transmit(&mut self, _: SInstant) -> Option<Tx<'_>> {
        Some(Tx(&mut self.tx))
    }

    fn capabilities(&self) -> DeviceCapabilities {
        let mut capabilities = DeviceCapabilities::default();
        capabilities.medium = Medium::Ip;
        capabilities.max_transmission_unit = self.mtu;
        capabilities
    }
}

enum MioSock {
    Tcp(MioTcp),
    Unix(mio::net::UnixStream),
}

impl Read for MioSock {
    fn read(&mut self, bytes: &mut [u8]) -> std::io::Result<usize> {
        match self {
            Self::Tcp(socket) => socket.read(bytes),
            Self::Unix(socket) => socket.read(bytes),
        }
    }
}

impl Write for MioSock {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        match self {
            Self::Tcp(socket) => socket.write(bytes),
            Self::Unix(socket) => socket.write(bytes),
        }
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

struct Link {
    tls: rustls::ClientConnection,
    socket: MioSock,
    plaintext: Vec<u8>,
}

impl Link {
    fn read(&mut self, rx: &mut VecDeque<Vec<u8>>) -> Result<bool> {
        let mut alive = true;
        loop {
            match self.tls.read_tls(&mut self.socket) {
                Ok(0) => {
                    alive = false;
                    break;
                }
                Ok(_) => {
                    self.tls.process_new_packets()?;
                    self.drain_plaintext()?;
                }
                Err(error) if error.kind() == ErrorKind::WouldBlock => break,
                Err(error) if error.kind() == ErrorKind::Interrupted => continue,
                Err(error) => return Err(error.into()),
            }
        }
        self.drain_plaintext()?;
        while self.plaintext.len() >= 40 {
            if self.plaintext[0] >> 4 != 6 {
                bail!("not an IPv6 packet: version {}", self.plaintext[0] >> 4);
            }
            let total = 40 + u16::from_be_bytes([self.plaintext[4], self.plaintext[5]]) as usize;
            if self.plaintext.len() < total {
                break;
            }
            if rx.len() < MAX_QUEUE_PACKETS {
                rx.push_back(self.plaintext.drain(..total).collect());
            } else {
                self.plaintext.drain(..total);
            }
        }
        Ok(alive)
    }

    fn drain_plaintext(&mut self) -> Result<()> {
        let mut buffer = [0u8; 65536];
        loop {
            match self.tls.reader().read(&mut buffer) {
                Ok(0) => break,
                Ok(length) => {
                    ensure!(
                        self.plaintext.len() + length <= MAX_PLAINTEXT,
                        "tunnel plaintext buffer exceeded {} bytes",
                        MAX_PLAINTEXT
                    );
                    self.plaintext.extend_from_slice(&buffer[..length]);
                }
                Err(_) => break,
            }
        }
        Ok(())
    }

    fn write(&mut self, tx: &mut VecDeque<Vec<u8>>) -> Result<()> {
        while let Some(packet) = tx.pop_front() {
            self.tls.writer().write_all(&packet)?;
        }
        while self.tls.wants_write() {
            match self.tls.write_tls(&mut self.socket) {
                Ok(_) => {}
                Err(error) if error.kind() == ErrorKind::WouldBlock => break,
                Err(error) if error.kind() == ErrorKind::Interrupted => continue,
                Err(error) => return Err(error.into()),
            }
        }
        Ok(())
    }
}

struct Client {
    socket: MioTcp,
    handle: Option<SocketHandle>,
    udp: Option<SocketHandle>,
    to_device: Vec<u8>,
    to_client: Vec<u8>,
    eof: bool,
    fin_sent: bool,
    was_connected: bool,
    dead: bool,
}

impl Client {
    fn flush(&mut self) {
        while !self.to_client.is_empty() {
            match self.socket.write(&self.to_client) {
                Ok(length) => {
                    self.to_client.drain(..length);
                }
                Err(error) if error.kind() == ErrorKind::WouldBlock => break,
                Err(error) if error.kind() == ErrorKind::Interrupted => continue,
                Err(_) => {
                    self.dead = true;
                    break;
                }
            }
        }
    }
}

#[derive(Debug, Clone)]
pub struct Tunnel {
    pub address: Ipv6Addr,
    pub rsd_port: u16,
    pub udid: String,
    pub proxy_port: u16,
    pub services: BTreeMap<String, u16>,
}

pub struct OwnTunnel {
    pub tunnel: Tunnel,
    pub rsd: Rsd,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<Result<()>>>,
}

pub fn open<S: ProxySource>(source: &mut S) -> Result<OwnTunnel> {
    let udid = source.udid().to_owned();
    let mut stream = source.connect_proxy(CORE_DEVICE_PROXY, REPLY_TIMEOUT)?;
    stream.set_read_timeout(Some(REPLY_TIMEOUT))?;
    stream.write_all(&cdtunnel_request(REQUESTED_MTU))?;
    stream.flush()?;
    let params = parse_cdtunnel_response(&mut stream)?;
    let (tls, socket) = stream.into_tls_parts()?;
    let socket = match socket {
        crate::device::stream::Socket::Unix(socket) => {
            socket.set_nonblocking(true)?;
            MioSock::Unix(mio::net::UnixStream::from_std(socket))
        }
        crate::device::stream::Socket::Tcp(socket) => {
            socket.set_nonblocking(true)?;
            MioSock::Tcp(MioTcp::from_std(socket))
        }
    };
    let mut link = Link { tls, socket, plaintext: Vec::new() };
    link.tls.set_buffer_limit(None);

    let listener_std = std::net::TcpListener::bind(("127.0.0.1", 0)).context("binding tunnel proxy")?;
    let proxy_port = listener_std.local_addr()?.port();
    listener_std.set_nonblocking(true)?;
    let mut listener = MioListener::from_std(listener_std);
    let stop = Arc::new(AtomicBool::new(false));
    let thread = {
        let stop = stop.clone();
        let worker_params = params.clone();
        std::thread::spawn(move || event_loop(&mut link, &mut listener, &worker_params, &stop))
    };
    let mut owned = OwnTunnel {
        tunnel: Tunnel {
            address: params.server_address,
            rsd_port: params.server_rsd_port,
            udid,
            proxy_port,
            services: BTreeMap::new(),
        },
        rsd: Rsd { udid: String::new(), uuid: None, services: BTreeMap::new() },
        stop,
        thread: Some(thread),
    };
    match owned.connect(params.server_rsd_port).and_then(|stream| {
        stream.set_read_timeout(Some(REPLY_TIMEOUT))?;
        xpc::rsd_handshake(stream)
    }) {
        Ok(rsd) => {
            owned.tunnel.services = rsd.services.clone();
            owned.rsd = rsd;
            Ok(owned)
        }
        Err(error) => match owned.close() {
            Ok(()) => Err(error),
            Err(cleanup_error) => bail!("{error}; tunnel cleanup also failed: {cleanup_error}"),
        },
    }
}

pub struct Udp {
    pub address: SocketAddrV6,
    stream: BufReader<TcpStream>,
}

impl Udp {
    pub fn recv(&mut self, buffer: &mut Vec<u8>) -> Result<()> {
        let mut length = [0u8; 2];
        self.stream.read_exact(&mut length)?;
        buffer.resize(u16::from_be_bytes(length) as usize, 0);
        Ok(self.stream.read_exact(buffer)?)
    }

    pub fn set_read_timeout(&self, timeout: Option<Duration>) -> Result<()> {
        Ok(self.stream.get_ref().set_read_timeout(timeout)?)
    }
}

impl OwnTunnel {
    fn connect(&self, port: u16) -> Result<TcpStream> {
        proxy_connect(self.tunnel.proxy_port, self.tunnel.address, port)
    }

    pub fn bind_udp(&self) -> Result<Udp> {
        let mut stream = proxy_connect(self.tunnel.proxy_port, Ipv6Addr::UNSPECIFIED, 0)?;
        let mut address = [0u8; 18];
        stream.read_exact(&mut address)?;
        let ip: [u8; 16] = address[..16].try_into().expect("sixteen bytes");
        let port = u16::from_be_bytes([address[16], address[17]]);
        Ok(Udp {
            address: SocketAddrV6::new(ip.into(), port, 0, 0),
            stream: BufReader::with_capacity(1 << 16, stream),
        })
    }

    pub fn connect_service(&self, service: &str) -> Result<TcpStream> {
        let port = xpc::service_port(&self.tunnel.services, service)
            .with_context(|| format!("RSD did not advertise {service}"))?;
        self.connect(port)
    }

    fn close(&mut self) -> Result<()> {
        self.stop.store(true, Ordering::Relaxed);
        let _ = TcpStream::connect(("127.0.0.1", self.tunnel.proxy_port));
        match self.thread.take().map(|thread| thread.join()) {
            Some(Ok(result)) => result,
            Some(Err(_)) => bail!("the tunnel worker thread panicked"),
            None => Ok(()),
        }
    }
}

impl Drop for OwnTunnel {
    fn drop(&mut self) {
        let _ = self.close();
    }
}

fn event_loop(
    link: &mut Link,
    listener: &mut MioListener,
    params: &TunnelParams,
    stop: &AtomicBool,
) -> Result<()> {
    const DEV: Token = Token(0);
    const LISTENER: Token = Token(1);
    let mut poll = Poll::new()?;
    match &mut link.socket {
        MioSock::Tcp(socket) => {
            poll.registry().register(socket, DEV, Interest::READABLE | Interest::WRITABLE)?
        }
        MioSock::Unix(socket) => {
            poll.registry().register(socket, DEV, Interest::READABLE | Interest::WRITABLE)?
        }
    }
    poll.registry().register(listener, LISTENER, Interest::READABLE)?;

    let mut device = QueueDevice { rx: VecDeque::new(), tx: VecDeque::new(), mtu: params.mtu };
    let mut config = Config::new(HardwareAddress::Ip);
    config.random_seed = std::process::id() as u64
        ^ std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos() as u64;
    let start = std::time::Instant::now();
    let now = || SInstant::from_micros(start.elapsed().as_micros() as i64);
    let mut iface = Interface::new(config, &mut device, now());
    let client_address = Ipv6Address::from(params.client_address.octets());
    iface.update_ip_addrs(|addresses| {
        addresses.push(IpCidr::new(IpAddress::Ipv6(client_address), params.prefix_len)).expect("one address");
    });
    let mut sockets = SocketSet::new(vec![]);
    let mut clients: BTreeMap<usize, Client> = BTreeMap::new();
    let mut next_token = 2usize;
    let mut next_port: u16 = 49152;
    let mut events = Events::with_capacity(256);
    let mut buffer = vec![0u8; 256 * 1024];

    while !stop.load(Ordering::Relaxed) {
        let timeout = iface
            .poll_delay(now(), &sockets)
            .map(|delay| Duration::from_micros(delay.total_micros()));
        if let Err(error) = poll.poll(
            &mut events,
            timeout.map(|delay| delay.min(Duration::from_millis(500))).or(Some(Duration::from_millis(500))),
        ) && error.kind() != ErrorKind::Interrupted
        {
            return Err(error.into());
        }
        for event in events.iter() {
            if event.token() == LISTENER {
                loop {
                    match listener.accept() {
                        Ok((socket, _)) if clients.len() >= MAX_CLIENTS => drop(socket),
                        Ok((mut socket, _)) => {
                            socket.set_nodelay(true).ok();
                            let token = next_token;
                            next_token += 1;
                            poll.registry().register(
                                &mut socket,
                                Token(token),
                                Interest::READABLE | Interest::WRITABLE,
                            )?;
                            clients.insert(
                                token,
                                Client {
                                    socket,
                                    handle: None,
                                    udp: None,
                                    to_device: vec![],
                                    to_client: vec![],
                                    eof: false,
                                    fin_sent: false,
                                    was_connected: false,
                                    dead: false,
                                },
                            );
                        }
                        Err(error) if error.kind() == ErrorKind::WouldBlock => break,
                        Err(error) => return Err(error.into()),
                    }
                }
            }
        }
        if !link.read(&mut device.rx)? {
            bail!("the device closed the tunnel");
        }

        for client in clients.values_mut() {
            while !client.eof && client.to_device.len() < CLIENT_BUF {
                match client.socket.read(&mut buffer) {
                    Ok(0) => client.eof = true,
                    Ok(length) => client.to_device.extend_from_slice(&buffer[..length]),
                    Err(error) if error.kind() == ErrorKind::WouldBlock => break,
                    Err(error) if error.kind() == ErrorKind::Interrupted => continue,
                    Err(_) => {
                        client.eof = true;
                        client.dead = true;
                    }
                }
            }
            if client.handle.is_none() && client.udp.is_none() && client.to_device.len() >= 20 {
                let ip: [u8; 16] = client.to_device[..16].try_into().expect("sixteen bytes");
                let port = match u16::try_from(u32::from_le_bytes(
                    client.to_device[16..20].try_into().expect("four bytes"),
                )) {
                    Ok(port) => port,
                    Err(_) => {
                        client.dead = true;
                        continue;
                    }
                };
                client.to_device.drain(..20);
                next_port = if next_port >= 65000 { 49152 } else { next_port + 1 };
                if ip == [0; 16] {
                    let mut socket = udp::Socket::new(
                        udp::PacketBuffer::new(vec![udp::PacketMetadata::EMPTY; 2048], vec![0; 1 << 21]),
                        udp::PacketBuffer::new(vec![], vec![]),
                    );
                    if socket.bind(next_port).is_err() {
                        client.dead = true;
                        continue;
                    }
                    client.to_client.extend_from_slice(&client_address.octets());
                    client.to_client.extend_from_slice(&next_port.to_be_bytes());
                    client.udp = Some(sockets.add(socket));
                    continue;
                }
                let mut socket = tcp::Socket::new(
                    tcp::SocketBuffer::new(vec![0; 1 << 20]),
                    tcp::SocketBuffer::new(vec![0; 1 << 20]),
                );
                socket.set_nagle_enabled(false);
                socket.set_ack_delay(None);
                let remote = IpEndpoint::new(IpAddress::Ipv6(Ipv6Address::from(ip)), port);
                if socket.connect(iface.context(), remote, next_port).is_err() {
                    client.dead = true;
                    continue;
                }
                client.handle = Some(sockets.add(socket));
            } else if client.handle.is_none() && client.eof {
                client.dead = true;
            }
        }

        for _ in 0..4 {
            iface.poll(now(), &mut device, &mut sockets);
            let mut progress = false;
            for client in clients.values_mut() {
                if let Some(handle) = client.udp {
                    let socket = sockets.get_mut::<udp::Socket>(handle);
                    while client.to_client.len() < CLIENT_BUF
                        && let Ok((datagram, _)) = socket.recv()
                    {
                        client.to_client.extend_from_slice(&(datagram.len() as u16).to_be_bytes());
                        client.to_client.extend_from_slice(datagram);
                        progress = true;
                    }
                    client.flush();
                }
                let Some(handle) = client.handle else { continue };
                let socket = sockets.get_mut::<tcp::Socket>(handle);
                if socket.may_send() {
                    client.was_connected = true;
                }
                if !client.to_device.is_empty()
                    && socket.can_send()
                    && let Ok(length) = socket.send_slice(&client.to_device)
                    && length > 0
                {
                    client.to_device.drain(..length);
                    progress = true;
                }
                if client.eof && client.to_device.is_empty() && !client.fin_sent && client.was_connected {
                    socket.close();
                    client.fin_sent = true;
                    progress = true;
                }
                while socket.can_recv() && client.to_client.len() < CLIENT_BUF {
                    match socket.recv_slice(&mut buffer) {
                        Ok(length) if length > 0 => {
                            client.to_client.extend_from_slice(&buffer[..length]);
                            progress = true;
                        }
                        _ => break,
                    }
                }
                client.flush();
                let state = socket.state();
                let remote_done =
                    (client.was_connected && !socket.may_recv() && !socket.can_recv()) || state == tcp::State::Closed;
                if remote_done
                    && client.to_client.is_empty()
                    && (state == tcp::State::Closed || state == tcp::State::TimeWait || !socket.may_recv())
                {
                    client.dead = true;
                }
            }
            if !progress {
                break;
            }
        }
        iface.poll(now(), &mut device, &mut sockets);

        let dead: Vec<usize> = clients.iter().filter(|(_, client)| client.dead).map(|(token, _)| *token).collect();
        for token in dead {
            let mut client = clients.remove(&token).expect("dead client is present");
            let _ = poll.registry().deregister(&mut client.socket);
            if let Some(handle) = client.handle {
                let socket = sockets.get_mut::<tcp::Socket>(handle);
                if socket.state() != tcp::State::Closed && socket.state() != tcp::State::TimeWait {
                    socket.abort();
                }
                iface.poll(now(), &mut device, &mut sockets);
                sockets.remove(handle);
            }
            if let Some(handle) = client.udp {
                sockets.remove(handle);
            }
        }
        link.write(&mut device.tx)?;
    }
    Ok(())
}

pub fn proxy_connect(proxy_port: u16, address: Ipv6Addr, port: u16) -> Result<TcpStream> {
    let mut stream = TcpStream::connect(("127.0.0.1", proxy_port)).context("connecting to tunnel proxy")?;
    stream.set_nodelay(true)?;
    let mut header = address.octets().to_vec();
    header.extend_from_slice(&(port as u32).to_le_bytes());
    stream.write_all(&header)?;
    Ok(stream)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cdtunnel_request_carries_the_mtu() {
        let request = cdtunnel_request(8000);
        assert_eq!(&request[..8], b"CDTunnel");
        assert_eq!(u16::from_be_bytes([request[8], request[9]]) as usize, request.len() - 10);
        assert!(request[10..].windows(4).any(|window| window == b"8000"));
    }

    #[test]
    fn cdtunnel_response_uses_the_reported_addresses_and_prefix() {
        let body = r#"{"serverAddress":"fe80::1","serverRSDPort":58783,"clientParameters":{"address":"fe80::2","netmask":"ffff:ffff:ffff:ffff::","mtu":8000}}"#;
        let mut response = b"CDTunnel".to_vec();
        response.extend_from_slice(&(body.len() as u16).to_be_bytes());
        response.extend_from_slice(body.as_bytes());
        let params = parse_cdtunnel_response(&mut &response[..]).unwrap();
        assert_eq!(params.server_address.to_string(), "fe80::1");
        assert_eq!(params.client_address.to_string(), "fe80::2");
        assert_eq!(params.server_rsd_port, 58783);
        assert_eq!(params.prefix_len, 64);
        assert_eq!(params.mtu, 8000);
    }

    #[test]
    fn cdtunnel_rejects_an_out_of_range_rsd_port() {
        let body = r#"{"serverAddress":"fe80::1","serverRSDPort":70000,"clientParameters":{"address":"fe80::2","netmask":"ffff:ffff:ffff:ffff::","mtu":8000}}"#;
        let mut response = b"CDTunnel".to_vec();
        response.extend_from_slice(&(body.len() as u16).to_be_bytes());
        response.extend_from_slice(body.as_bytes());
        assert!(parse_cdtunnel_response(&mut &response[..]).is_err());
    }

    fn cdtunnel_rejects_a_bad_magic() {
        let bytes = b"NOPE!!!!\0\0{}";
        assert!(parse_cdtunnel_response(&mut &bytes[..]).is_err());
    }

    #[test]
    fn transmit_queue_drops_packets_past_its_capacity() {
        let mut queue: VecDeque<Vec<u8>> = (0..MAX_QUEUE_PACKETS).map(|_| vec![1]).collect();
        let before = queue.len();
        Tx(&mut queue).consume(1, |bytes| bytes[0] = 2);
        assert_eq!(queue.len(), before, "a full queue must drop, not grow");
        assert!(queue.iter().all(|packet| packet == &[1]));
    }
}
