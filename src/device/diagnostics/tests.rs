use super::*;

#[derive(Default)]
struct Scripted {
    response: Vec<u8>,
    sent: Vec<u8>,
    offset: usize,
}

impl Scripted {
    fn with(dict: Dictionary) -> Self {
        let mut xml = Vec::new();
        Value::Dictionary(dict).to_writer_xml(&mut xml).unwrap();
        let mut response = (xml.len() as u32).to_be_bytes().to_vec();
        response.extend(xml);
        Self { response, ..Self::default() }
    }
}

impl Read for Scripted {
    fn read(&mut self, bytes: &mut [u8]) -> std::io::Result<usize> {
        if self.offset >= self.response.len() {
            return Ok(0);
        }
        let length = bytes.len().min(self.response.len() - self.offset);
        bytes[..length].copy_from_slice(&self.response[self.offset..self.offset + length]);
        self.offset += length;
        Ok(length)
    }
}

impl Write for Scripted {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.sent.extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

fn reply(status: &str, diagnostics: Option<Value>) -> Dictionary {
    let mut dict = Dictionary::new();
    dict.insert("Status".to_owned(), Value::String(status.to_owned()));
    if let Some(value) = diagnostics {
        let mut outer = Dictionary::new();
        outer.insert("GasGauge".to_owned(), value);
        dict.insert("Diagnostics".to_owned(), Value::Dictionary(outer));
    }
    dict
}

#[test]
fn gas_gauge_preserves_the_reported_dictionary() {
    let mut diagnostics = Dictionary::new();
    diagnostics.insert("BatteryCurrentCapacity".to_owned(), Value::Integer(72.into()));
    let mut stream = Scripted::with(reply("Success", Some(Value::Dictionary(diagnostics))));
    let value = Diagnostics::new(&mut stream).gas_gauge().unwrap().unwrap();
    assert_eq!(
        value
            .as_dictionary()
            .and_then(|dict| dict.get("GasGauge"))
            .and_then(|value| value.as_dictionary())
            .and_then(|dict| dict.get("BatteryCurrentCapacity"))
            .and_then(Value::as_signed_integer),
        Some(72)
    );
    let request = String::from_utf8(stream.sent[4..].to_vec()).unwrap();
    assert!(request.contains("GasGauge"));
}

#[test]
fn absent_diagnostics_stay_absent() {
    let mut stream = Scripted::with(reply("Success", None));
    assert!(Diagnostics::new(&mut stream).gas_gauge().unwrap().is_none());
}

#[test]
fn non_success_status_is_an_error() {
    let mut stream = Scripted::with(reply("Failure", None));
    assert!(Diagnostics::new(&mut stream).gas_gauge().is_err());
}

#[test]
fn power_requests_are_encoded_but_not_dispatched_by_the_cli() {
    let mut stream = Scripted::with(reply("Success", None));
    Diagnostics::new(&mut stream).restart().unwrap();
    let request = String::from_utf8(stream.sent[4..].to_vec()).unwrap();
    assert!(request.contains("Restart"));
    assert!(!request.contains("GasGauge"));
}
