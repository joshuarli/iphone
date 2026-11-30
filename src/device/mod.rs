pub mod afc;
pub mod amfi;
pub mod diagnostics;
pub mod heartbeat;
pub mod lockdown;
pub mod pairing;
pub mod springboard;
pub mod stream;
pub mod sync_lock;
pub mod usbmuxd;

use std::{
    net::{IpAddr, SocketAddr, ToSocketAddrs},
    sync::Arc,
    sync::atomic::AtomicBool,
    time::Duration,
};

use anyhow::{Context, Result, bail, ensure};

use self::{
    afc::Afc,
    lockdown::Lockdown,
    pairing::PairRecord,
    stream::Stream,
    usbmuxd::{Device, Transport, Usbmuxd},
};

#[derive(Debug, Clone)]
pub struct DeviceInfo {
    pub name: String,
    pub ios: String,
    pub udid: String,
    pub model: Option<String>,
}

pub struct ConnectedDevice {
    pub info: DeviceInfo,
    record: PairRecord,
    device: Device,
    lockdown: Lockdown,
    heartbeat: Option<heartbeat::Heartbeat>,
    heartbeat_valid: Option<Arc<AtomicBool>>,
}

fn resolve_endpoint(host: &str) -> Result<SocketAddr> {
    if let Ok(address) = host.parse::<SocketAddr>() {
        return Ok(address);
    }
    if let Ok(ip) = host.parse::<IpAddr>() {
        return Ok(SocketAddr::new(ip, 0));
    }
    let addresses: Vec<SocketAddr> = format!("{host}:0").to_socket_addrs()?.collect();
    addresses
        .iter()
        .find(|address| address.is_ipv4())
        .copied()
        .or_else(|| addresses.first().copied())
        .with_context(|| format!("{host} did not resolve to an address"))
}

fn select_device(devices: Vec<Device>, device_udid: Option<&str>) -> Result<Device> {
    match device_udid {
        Some(udid) => devices
            .into_iter()
            .find(|device| device.udid == udid)
            .with_context(|| format!("no attached device with UDID {udid}")),
        None => match devices.len() {
            0 => bail!("no iPhone is attached; connect it over USB or enable Wi-Fi sync, unlock it, and trust this Mac"),
            1 => Ok(devices.into_iter().next().unwrap()),
            n => bail!("{n} devices are attached; select one with -d/--device <UDID>"),
        },
    }
}

impl ConnectedDevice {
    /// Read-only discovery through paired lockdown. This is the first step of
    /// every command, including --dry-run.
    pub fn discover(device_udid: Option<&str>) -> Result<Self> {
        let mut mux = Usbmuxd::connect()?;
        let (selected, record_bytes) = match std::env::var("IPHONE_DEVICE_HOST") {
            Ok(host) => {
                let udid = device_udid.context(
                    "IPHONE_DEVICE_HOST selects one phone; pass -d/--device <UDID>",
                )?;
                let endpoint = resolve_endpoint(&host)?;
                let record = mux.pair_record(udid)?;
                let device = Device {
                    device_id: 0,
                    udid: udid.to_owned(),
                    transport: Transport::Network(endpoint),
                };
                (device, record)
            }
            Err(_) => {
                let devices = mux.list_devices()?;
                let selected = select_device(devices, device_udid)?;
                let record = mux.pair_record(&selected.udid)?;
                (selected, record)
            }
        };
        let record = PairRecord::parse(&record_bytes)?;
        if let Some(paired) = &record.udid {
            ensure!(paired == &selected.udid, "pair record UDID disagrees with the attached device");
        }
        let stream = selected.connect(lockdown::LOCKDOWN_PORT)?;
        let network = matches!(selected.transport, Transport::Network(_));
        let mut lockdown = Lockdown::connect(stream, "iphone");
        // Wi-Fi lockdown withholds UDID until the paired session is active.
        if network {
            lockdown.start_session(&record)?;
        }
        let info = lockdown.read_info()?;
        ensure!(info.udid == selected.udid, "lockdown UDID changed during discovery");
        if !network {
            lockdown.start_session(&record)?;
        }
        Ok(Self { info, record, device: selected, lockdown, heartbeat: None, heartbeat_valid: None })
    }

    pub fn udid(&self) -> &str {
        &self.info.udid
    }

    pub fn device_info(&self) -> &DeviceInfo {
        &self.info
    }

    pub fn transport(&self) -> &Transport {
        &self.device.transport
    }

    pub fn lockdown(&mut self) -> &mut Lockdown {
        &mut self.lockdown
    }

    fn raw_service(&mut self, service: &str, timeout: Duration) -> Result<Stream> {
        let (port, requires_tls) = self
            .lockdown
            .start_service(service)
            .with_context(|| format!("{service}: StartService failed"))?;
        let plain = self
            .device
            .connect(port)
            .with_context(|| format!("{service}: TCP connect to port {port} failed"))?;
        let mut stream = if requires_tls {
            let config = self
                .record
                .client_config()
                .with_context(|| format!("{service}: client certificate unavailable"))?;
            plain
                .upgrade_to_tls(config)
                .with_context(|| format!("{service}: TLS handshake failed"))?
        } else {
            plain
        };
        stream
            .set_timeout(Some(timeout))
            .with_context(|| format!("{service}: setting socket timeout failed"))?;
        if let Some(valid) = &self.heartbeat_valid {
            stream = stream.with_validity(Arc::clone(valid));
        }
        Ok(stream)
    }

    fn ensure_heartbeat(&mut self) -> Result<()> {
        if !matches!(self.device.transport, Transport::Network(_)) {
            return Ok(());
        }
        let lost = self.heartbeat.as_ref().and_then(|heartbeat| heartbeat.lost());
        if let Some(reason) = lost {
            self.heartbeat = None;
            self.heartbeat_valid = None;
            eprintln!("iphone: network heartbeat lost ({reason}); reopening network services");
        }
        if self.heartbeat.is_some() {
            return Ok(());
        }
        let stream = self
            .raw_service("com.apple.mobile.heartbeat", Duration::from_secs(30))
            .context("heartbeat: service startup failed")?;
        let heartbeat = heartbeat::start(stream)
            .context("heartbeat: first Marco/Polo exchange failed")?;
        self.heartbeat_valid = Some(heartbeat.validity());
        self.heartbeat = Some(heartbeat);
        Ok(())
    }

    fn open_service(&mut self, service: &str, timeout: Duration) -> Result<Stream> {
        self.ensure_heartbeat()?;
        self.raw_service(service, timeout)
    }

    /// AFC service for file staging and read-only catalogue access.
    pub fn afc(&mut self, timeout: Duration) -> Result<Afc> {
        let stream = self.open_service("com.apple.afc", timeout)?;
        let mut afc = Afc::new(stream);
        afc.connected()?;
        Ok(afc)
    }

    /// The native Music transaction service.
    pub fn atc(&mut self, timeout: Duration) -> Result<Stream> {
        self.open_service("com.apple.atc", timeout)
    }

    pub fn amfi_stream(&mut self) -> Result<Stream> {
        self.open_service("com.apple.amfi.lockdown", Duration::from_secs(30))
    }

    pub fn springboard_stream(&mut self) -> Result<Stream> {
        self.open_service("com.apple.springboardservices", Duration::from_secs(30))
    }

    pub fn diagnostics_stream(&mut self) -> Result<Stream> {
        self.open_service("com.apple.mobile.diagnostics_relay", Duration::from_secs(30))
    }

    pub fn core_device_proxy_stream(&mut self) -> Result<Stream> {
        self.open_service("com.apple.internal.devicecompute.CoreDeviceProxy", Duration::from_secs(30))
    }
}

#[cfg(test)]
mod tests {
    use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4};

    use super::*;

    fn device(udid: &str, transport: Transport) -> Device {
        Device { device_id: 1, udid: udid.into(), transport }
    }

    fn network(udid: &str) -> Device {
        device(
            udid,
            Transport::Network(SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::new(10, 0, 1, 4), 0))),
        )
    }

    fn usb(udid: &str) -> Device {
        device(udid, Transport::Usb)
    }

    #[test]
    fn selects_a_lone_network_device_without_a_udid() {
        assert_eq!(select_device(vec![network("net")], None).unwrap().udid, "net");
    }

    #[test]
    fn selects_a_lone_usb_device_without_a_udid() {
        assert_eq!(select_device(vec![usb("usb")], None).unwrap().udid, "usb");
    }

    #[test]
    fn requires_a_udid_when_usb_and_network_are_both_attached() {
        let error = select_device(vec![usb("usb"), network("net")], None).unwrap_err();
        assert!(error.to_string().contains("-d/--device"), "{error:#}");
    }

    #[test]
    fn selects_a_network_device_by_udid() {
        let devices = vec![usb("usb"), network("net")];
        assert_eq!(select_device(devices, Some("net")).unwrap().udid, "net");
    }

    #[test]
    fn rejects_an_unknown_udid() {
        let error = select_device(vec![network("net")], Some("missing")).unwrap_err();
        assert!(error.to_string().contains("missing"), "{error:#}");
    }

    #[test]
    fn resolves_a_numeric_direct_endpoint() {
        assert_eq!(
            resolve_endpoint("10.0.1.4").unwrap(),
            SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::new(10, 0, 1, 4), 0))
        );
        assert_eq!(
            resolve_endpoint("10.0.1.4:62078").unwrap(),
            SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::new(10, 0, 1, 4), 62078))
        );
    }

    #[test]
    fn prefers_ipv4_for_a_direct_host() {
        let address = resolve_endpoint("localhost").unwrap();
        assert!(address.is_ipv4(), "{address}");
    }

    #[test]
    fn rejects_an_endpoint_that_does_not_resolve() {
        assert!(resolve_endpoint("").is_err());
    }
}
