pub mod afc;
pub mod lockdown;
pub mod pairing;
pub mod stream;
pub mod sync_lock;
pub mod usbmuxd;

use std::time::Duration;

use anyhow::{Context, Result, bail, ensure};

use self::{
    afc::Afc,
    lockdown::Lockdown,
    pairing::PairRecord,
    stream::Stream,
    usbmuxd::Usbmuxd,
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
    device_id: u32,
    lockdown: Lockdown,
}

impl ConnectedDevice {
    /// Read-only discovery through paired lockdown. This is the first step of
    /// every command, including --dry-run.
    pub fn discover(device_udid: Option<&str>) -> Result<Self> {
        let mut mux = Usbmuxd::connect()?;
        let mut devices = mux.list_devices()?;
        devices.retain(|device| device.usb);
        let selected = match device_udid {
            Some(udid) => devices
                .into_iter()
                .find(|device| device.udid == udid)
                .with_context(|| format!("no attached USB device with UDID {udid}"))?,
            None => match devices.len() {
                0 => bail!("no USB iPhone is attached; connect and unlock it, then trust this Mac"),
                1 => devices.into_iter().next().unwrap(),
                n => bail!("{n} devices are attached; select one with --device <UDID>"),
            },
        };
        let record_bytes = mux.pair_record(&selected.udid)?;
        let record = PairRecord::parse(&record_bytes)?;
        if let Some(paired) = &record.udid {
            ensure!(paired == &selected.udid, "pair record UDID disagrees with the attached device");
        }
        let stream = mux.connect_to_service(selected.device_id, lockdown::LOCKDOWN_PORT)?;
        let mut lockdown = Lockdown::connect(stream, "imusic-sync");
        let info = lockdown.read_info()?;
        ensure!(info.udid == selected.udid, "lockdown UDID changed during discovery");
        lockdown.start_session(&record)?;
        Ok(Self { info, record, device_id: selected.device_id, lockdown })
    }

    pub fn udid(&self) -> &str {
        &self.info.udid
    }

    pub fn device_info(&self) -> &DeviceInfo {
        &self.info
    }

    fn open_service(&mut self, service: &str, timeout: Duration) -> Result<Stream> {
        let (port, requires_tls) = self.lockdown.start_service(service)?;
        let mux = Usbmuxd::connect()?;
        let plain = mux.connect_to_service(self.device_id, port)?;
        let mut stream = if requires_tls {
            plain.upgrade_to_tls(self.record.client_config()?)?
        } else {
            plain
        };
        stream.set_timeout(Some(timeout))?;
        Ok(stream)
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

    pub fn host_id(&self) -> &str {
        &self.record.host_id
    }

    pub fn escrow_bag(&self) -> Option<&[u8]> {
        self.record.escrow_bag.as_deref()
    }
}
