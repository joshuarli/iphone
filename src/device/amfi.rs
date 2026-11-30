//! AMFI developer-mode requests over the paired Lockdown service.

use std::io::{Cursor, Read, Write};

use anyhow::{Context, Result, bail, ensure};
use plist::{Dictionary, Value};

#[cfg(test)]
mod tests;

pub struct Amfi<S: Read + Write> {
    stream: S,
}

impl<S: Read + Write> Amfi<S> {
    pub fn new(stream: S) -> Self {
        Self { stream }
    }

    fn request(&mut self, action: u64) -> Result<Dictionary> {
        let message: Dictionary = [("action".to_owned(), Value::Integer(action.into()))]
            .into_iter()
            .collect();
        let mut xml = Vec::new();
        Value::Dictionary(message).to_writer_xml(&mut xml).context("encoding AMFI request")?;
        ensure!(xml.len() < 16 * 1024 * 1024, "AMFI request too large");
        self.stream.write_all(&(xml.len() as u32).to_be_bytes())?;
        self.stream.write_all(&xml)?;
        self.stream.flush()?;

        let mut header = [0u8; 4];
        self.stream.read_exact(&mut header).context("reading AMFI length")?;
        let length = u32::from_be_bytes(header) as usize;
        ensure!(length <= 16 * 1024 * 1024, "AMFI response exceeds bound");
        let mut body = vec![0u8; length];
        self.stream.read_exact(&mut body).context("reading AMFI response")?;
        let value: Value = Value::from_reader(Cursor::new(&body)).context("decoding AMFI response")?;
        let response = value.into_dictionary().context("AMFI response is not a dictionary")?;
        if let Some(error) = response.get("Error") {
            bail!("AMFI action {action} failed: {error:?}");
        }
        ensure!(response.contains_key("success"), "AMFI action {action} reported no success key");
        Ok(response)
    }

    pub fn reveal(&mut self) -> Result<()> {
        self.request(0)?;
        Ok(())
    }

    #[cfg(test)]
    pub fn status(&mut self) -> Result<bool> {
        let response = self.request(3)?;
        response
            .get("status")
            .and_then(Value::as_boolean)
            .context("AMFI status response has no status boolean")
    }
}
