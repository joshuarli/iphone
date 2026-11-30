//! Read-only SpringBoard Services queries over the paired Lockdown service.

use std::io::{Cursor, Read, Write};

use anyhow::{Context, Result, bail, ensure};
use plist::{Dictionary, Value};

#[cfg(test)]
mod tests;

pub struct SpringBoard<S: Read + Write> {
    stream: S,
}

impl<S: Read + Write> SpringBoard<S> {
    pub fn new(stream: S) -> Self {
        Self { stream }
    }

    fn request(&mut self, command: &str) -> Result<Value> {
        let mut message = Dictionary::new();
        message.insert("command".to_owned(), Value::String(command.to_owned()));
        let mut xml = Vec::new();
        Value::Dictionary(message).to_writer_xml(&mut xml).context("encoding SpringBoard request")?;
        ensure!(xml.len() < 16 * 1024 * 1024, "SpringBoard request too large");
        self.stream.write_all(&(xml.len() as u32).to_be_bytes())?;
        self.stream.write_all(&xml)?;
        self.stream.flush()?;

        let mut header = [0u8; 4];
        self.stream.read_exact(&mut header).context("reading SpringBoard length")?;
        let length = u32::from_be_bytes(header) as usize;
        ensure!(length <= 16 * 1024 * 1024, "SpringBoard response exceeds bound");
        let mut body = vec![0u8; length];
        self.stream.read_exact(&mut body).context("reading SpringBoard response")?;
        Value::from_reader(Cursor::new(&body)).context("decoding SpringBoard response")
    }

    pub fn icon_state(&mut self) -> Result<Value> {
        let value = self.request("getIconState")?;
        if let Value::Dictionary(dictionary) = &value
            && (dictionary.contains_key("error") || dictionary.contains_key("Error"))
        {
            bail!("SpringBoard returned an error for getIconState");
        }
        Ok(value)
    }
}
