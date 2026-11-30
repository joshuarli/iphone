//! Diagnostics Relay reads over the paired Lockdown service.

use std::io::{Cursor, Read, Write};

use anyhow::{Context, Result, ensure};
use plist::{Dictionary, Value};

#[cfg(test)]
mod tests;

pub struct Diagnostics<S: Read + Write> {
    stream: S,
}

impl<S: Read + Write> Diagnostics<S> {
    pub fn new(stream: S) -> Self {
        Self { stream }
    }

    fn request(&mut self, entries: Vec<(&str, Value)>) -> Result<Dictionary> {
        let message: Dictionary = entries.into_iter().map(|(key, value)| (key.to_owned(), value)).collect();
        let mut xml = Vec::new();
        Value::Dictionary(message).to_writer_xml(&mut xml).context("encoding diagnostics request")?;
        ensure!(xml.len() < 16 * 1024 * 1024, "diagnostics request too large");
        self.stream.write_all(&(xml.len() as u32).to_be_bytes())?;
        self.stream.write_all(&xml)?;
        self.stream.flush()?;

        let mut header = [0u8; 4];
        self.stream.read_exact(&mut header).context("reading diagnostics length")?;
        let length = u32::from_be_bytes(header) as usize;
        ensure!(length <= 16 * 1024 * 1024, "diagnostics response exceeds bound");
        let mut body = vec![0u8; length];
        self.stream.read_exact(&mut body).context("reading diagnostics response")?;
        let value: Value = Value::from_reader(Cursor::new(&body)).context("decoding diagnostics response")?;
        value.into_dictionary().context("diagnostics response is not a dictionary")
    }

    fn diagnostics(&mut self, request: &'static str) -> Result<Option<Value>> {
        let response = self.request(vec![("Request", request.into())])?;
        ensure!(
            response.get("Status").and_then(Value::as_string) == Some("Success"),
            "diagnostics {request} was not successful"
        );
        Ok(response.get("Diagnostics").cloned())
    }

    pub fn gas_gauge(&mut self) -> Result<Option<Value>> {
        self.diagnostics("GasGauge")
    }

    #[allow(dead_code)]
    pub fn mobilegestalt(&mut self, keys: Option<Vec<String>>) -> Result<Option<Value>> {
        let mut entries = vec![("Request", "MobileGestalt".into())];
        if let Some(keys) = keys {
            entries.push(("MobileGestaltKeys", Value::Array(keys.into_iter().map(Value::String).collect())));
        }
        let response = self.request(entries)?;
        ensure!(
            response.get("Status").and_then(Value::as_string) == Some("Success"),
            "diagnostics MobileGestalt was not successful"
        );
        Ok(response.get("Diagnostics").cloned())
    }

    #[allow(dead_code)]
    pub fn ioregistry(&mut self, plane: Option<&str>, entry: Option<&str>, class: Option<&str>) -> Result<Option<Value>> {
        let mut entries = vec![("Request", "IORegistry".into())];
        if let Some(plane) = plane {
            entries.push(("CurrentPlane", plane.into()));
        }
        if let Some(entry) = entry {
            entries.push(("EntryName", entry.into()));
        }
        if let Some(class) = class {
            entries.push(("EntryClass", class.into()));
        }
        let response = self.request(entries)?;
        ensure!(
            response.get("Status").and_then(Value::as_string) == Some("Success"),
            "diagnostics IORegistry was not successful"
        );
        Ok(response
            .get("Diagnostics")
            .and_then(|value| value.as_dictionary())
            .and_then(|dictionary| dictionary.get("IORegistry"))
            .cloned())
    }

    #[allow(dead_code)]
    pub fn wifi(&mut self) -> Result<Option<Value>> {
        self.diagnostics("WiFi")
    }

    #[allow(dead_code)]
    pub fn nand(&mut self) -> Result<Option<Value>> {
        self.diagnostics("NAND")
    }

    #[allow(dead_code)]
    pub fn all(&mut self) -> Result<Option<Value>> {
        self.diagnostics("All")
    }

    fn power(&mut self, request: &'static str) -> Result<()> {
        let response = self.request(vec![("Request", request.into())])?;
        ensure!(
            response.get("Status").and_then(Value::as_string) == Some("Success"),
            "diagnostics {request} was not successful"
        );
        Ok(())
    }

    #[cfg(test)]
    pub fn restart(&mut self) -> Result<()> {
        self.power("Restart")
    }

    #[allow(dead_code)]
    pub fn shutdown(&mut self) -> Result<()> {
        self.power("Shutdown")
    }

    #[allow(dead_code)]
    pub fn sleep(&mut self) -> Result<()> {
        self.power("Sleep")
    }
}
