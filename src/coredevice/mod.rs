//! Synchronous CoreDevice transport: CoreDeviceProxy, CDTunnel, RSD and XPC.

pub mod configuration;
pub mod hid;
pub mod services;
pub mod tunnel;
pub mod xpc;

use std::net::TcpStream;
use std::time::Duration;

use anyhow::{Context, Result};

use crate::device::{ConnectedDevice, stream::Stream};

use self::tunnel::{OwnTunnel, Udp};
use self::xpc::{Rsd, XpcConn};

pub trait ProxySource {
    fn udid(&self) -> &str;
    fn connect_proxy(&mut self, service: &str, timeout: Duration) -> Result<Stream>;
}

impl ProxySource for ConnectedDevice {
    fn udid(&self) -> &str {
        self.udid()
    }

    fn connect_proxy(&mut self, _service: &str, _timeout: Duration) -> Result<Stream> {
        self.core_device_proxy_stream()
    }
}

pub struct CoreDevice {
    tunnel: OwnTunnel,
    host_uuid: uuid::Uuid,
}

impl CoreDevice {
    pub fn open<S: ProxySource>(source: &mut S) -> Result<Self> {
        let tunnel = tunnel::open(source).context("opening CoreDevice tunnel")?;
        Ok(Self { tunnel, host_uuid: xpc::stable_host_uuid() })
    }

    pub fn rsd(&self) -> &Rsd {
        &self.tunnel.rsd
    }

    pub fn host_uuid(&self) -> uuid::Uuid {
        self.host_uuid
    }

    pub fn services(&self) -> &std::collections::BTreeMap<String, u16> {
        &self.tunnel.tunnel.services
    }

    pub fn connect_service(&self, service: &str) -> Result<TcpStream> {
        self.tunnel.connect_service(service)
    }

    pub fn tunnel_address(&self) -> std::net::Ipv6Addr {
        self.tunnel.tunnel.address
    }

    pub fn bind_udp(&self) -> Result<Udp> {
        self.tunnel.bind_udp()
    }

    pub fn xpc(&self, service: &str) -> Result<XpcConn<TcpStream>> {
        let mut stream = self.connect_service(service)?;
        stream.set_read_timeout(Some(std::time::Duration::from_secs(60)))?;
        XpcConn::open(stream)
    }

    pub fn invoke(&self, service: &str, request: xpc::X) -> Result<xpc::X> {
        let mut conn = self.xpc(service)?;
        conn.send(request, 0)?;
        conn.recv_body(xpc::CLIENT_SERVER)
    }
}
