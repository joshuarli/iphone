use std::{io::{Cursor, Read}, time::Duration};

use anyhow::{Context, Result, bail, ensure};
use plist::{Dictionary, Value};

use super::{DeviceInfo, stream::{Stream, read_exact_bounded, write_all}};

pub const LOCKDOWN_PORT: u16 = 62078;

pub struct Lockdown {
    stream: Option<Stream>,
    label: String,
    session_id: Option<String>,
}

impl Lockdown {
    pub fn connect(stream: Stream, label: &str) -> Self {
        Self { stream: Some(stream), label: label.to_owned(), session_id: None }
    }

    #[allow(dead_code)]
    pub fn into_stream(self) -> Stream {
        self.stream.expect("lockdown stream")
    }

    fn stream(&mut self) -> Result<&mut Stream> {
        self.stream.as_mut().context("lockdown stream already consumed")
    }

    fn send(&mut self, mut entries: Vec<(&str, Value)>) -> Result<()> {
        entries.push(("Label", self.label.clone().into()));
        let message: Dictionary = entries.into_iter().map(|(k, v)| (k.to_owned(), v)).collect();
        let mut xml = Vec::new();
        Value::Dictionary(message).to_writer_xml(&mut xml)?;
        ensure!(xml.len() < 16 * 1024 * 1024, "lockdown request too large");
        let mut frame = Vec::with_capacity(xml.len() + 4);
        frame.extend_from_slice(&(xml.len() as u32).to_be_bytes());
        frame.extend_from_slice(&xml);
        write_all(self.stream()?, &frame)
    }

    fn receive_raw(&mut self) -> Result<Dictionary> {
        let mut header = [0u8; 4];
        self.stream()?.read_exact(&mut header).context("reading lockdown length")?;
        let length = u32::from_be_bytes(header) as usize;
        let body = read_exact_bounded(self.stream()?, length, 16 * 1024 * 1024)?;
        let value: Value = plist::Value::from_reader(Cursor::new(&body))
            .context("decoding lockdown response")?;
        value.into_dictionary().context("lockdown response is not a dictionary")
    }

    fn error_checked(response: Dictionary) -> Result<Dictionary> {
        if let Some(error) = response.get("Error") {
            let description = response
                .get("ErrorDescription")
                .and_then(Value::as_string)
                .unwrap_or("no description");
            bail!("lockdown error {error:?}: {description}");
        }
        Ok(response)
    }

    fn receive(&mut self) -> Result<Dictionary> {
        Self::error_checked(self.receive_raw()?)
    }

    fn request(&mut self, entries: Vec<(&str, Value)>) -> Result<Dictionary> {
        self.send(entries)?;
        self.receive_raw()
    }

    pub fn get_value_request(&mut self, key: &str, domain: Option<&str>) -> Result<Dictionary> {
        let mut entries = vec![("Request", "GetValue".into()), ("Key", key.into())];
        if let Some(domain) = domain {
            entries.push(("Domain", domain.into()));
        }
        self.request(entries)
    }

    pub fn get_value_domain(&mut self, key: &str, domain: Option<&str>) -> Result<Option<Value>> {
        let response = Self::error_checked(self.get_value_request(key, domain)?)?;
        Ok(response.get("Value").cloned())
    }

    pub fn get_value(&mut self, key: &str) -> Result<Option<Value>> {
        self.get_value_domain(key, None)
    }

    pub fn set_value_domain(&mut self, key: &str, value: Value, domain: Option<&str>) -> Result<()> {
        let mut entries = vec![
            ("Request", "SetValue".into()),
            ("Key", key.into()),
            ("Value", value),
        ];
        if let Some(domain) = domain {
            entries.push(("Domain", domain.into()));
        }
        Self::error_checked(self.request(entries)?)?;
        Ok(())
    }

    #[allow(dead_code)]
    pub fn remove_value_domain(&mut self, key: &str, domain: Option<&str>) -> Result<()> {
        let mut entries = vec![("Request", "RemoveValue".into()), ("Key", key.into())];
        if let Some(domain) = domain {
            entries.push(("Domain", domain.into()));
        }
        Self::error_checked(self.request(entries)?)?;
        Ok(())
    }

    pub fn read_info(&mut self) -> Result<DeviceInfo> {
        let string = |key: &str, out: &mut Self| -> Result<String> {
            out.get_value(key)?
                .and_then(|v| v.as_string().map(str::to_owned))
                .with_context(|| format!("device did not report {key}"))
        };
        let name = string("DeviceName", self)?;
        let ios = string("ProductVersion", self)?;
        let udid = string("UniqueDeviceID", self)?;
        let model = self.get_value("ProductType")?.and_then(|v| v.as_string().map(str::to_owned));
        Ok(DeviceInfo { name, ios, udid, model })
    }

    pub fn start_session(&mut self, record: &super::pairing::PairRecord) -> Result<()> {
        self.send(vec![
            ("Request", "StartSession".into()),
            ("HostID", record.host_id.clone().into()),
            ("SystemBUID", record.system_buid.clone().into()),
        ])?;
        let response = self.receive()?;
        ensure!(
            response.get("EnableSessionSSL").and_then(Value::as_boolean) == Some(true),
            "device did not enable the paired session"
        );
        self.session_id = response.get("SessionID").and_then(Value::as_string).map(str::to_owned);
        let config = record.client_config()?;
        let stream = self.stream.take().context("no stream to upgrade")?;
        self.stream = Some(stream.upgrade_to_tls(config)?);
        Ok(())
    }

    #[allow(dead_code)]
    pub fn stop_session(&mut self) -> Result<()> {
        let session = self.session_id.clone().unwrap_or_default();
        self.send(vec![("Request", "StopSession".into()), ("SessionID", session.into())])?;
        self.receive()?;
        self.session_id = None;
        Ok(())
    }

    /// Returns (port, requires_tls). The caller opens a fresh usbmuxd
    /// connection to the returned port and upgrades it when required.
    pub fn start_service(&mut self, service: &str) -> Result<(u16, bool)> {
        self.send(vec![("Request", "StartService".into()), ("Service", service.into())])?;
        let response = self.receive()?;
        let port = response
            .get("Port")
            .and_then(Value::as_unsigned_integer)
            .context("StartService response has no Port")? as u16;
        let tls = response
            .get("EnableServiceSSL")
            .and_then(Value::as_boolean)
            .unwrap_or(false);
        Ok((port, tls))
    }

    #[allow(dead_code)]
    pub fn set_timeout(&mut self, timeout: Duration) -> Result<()> {
        self.stream()?.set_timeout(Some(timeout))?;
        Ok(())
    }
}
