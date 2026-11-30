use super::*;

struct Scripted {
    body: Vec<u8>,
    sent: Vec<u8>,
    offset: usize,
}

impl Scripted {
    fn with(entries: &[(&str, Value)]) -> Self {
        let response: Dictionary = entries.iter().map(|(key, value)| ((*key).to_owned(), value.clone())).collect();
        let mut xml = Vec::new();
        Value::Dictionary(response).to_writer_xml(&mut xml).unwrap();
        let mut body = (xml.len() as u32).to_be_bytes().to_vec();
        body.extend(xml);
        Self { body, sent: Vec::new(), offset: 0 }
    }
}

impl Read for Scripted {
    fn read(&mut self, bytes: &mut [u8]) -> std::io::Result<usize> {
        if self.offset >= self.body.len() {
            return Ok(0);
        }
        let length = bytes.len().min(self.body.len() - self.offset);
        bytes[..length].copy_from_slice(&self.body[self.offset..self.offset + length]);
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

#[test]
fn reveal_sends_action_zero() {
    let mut stream = Scripted::with(&[("success", Value::Boolean(true))]);
    Amfi::new(&mut stream).reveal().unwrap();
    let request = String::from_utf8(stream.sent[4..].to_vec()).unwrap();
    assert!(request.contains("action"));
    assert!(request.contains("0"));
}

#[test]
fn status_reads_the_reported_boolean() {
    let mut stream = Scripted::with(&[
        ("success", Value::Boolean(true)),
        ("status", Value::Boolean(true)),
    ]);
    assert!(Amfi::new(&mut stream).status().unwrap());
}

#[test]
fn error_responses_fail() {
    let mut stream = Scripted::with(&[("Error", Value::String("denied".into()))]);
    assert!(Amfi::new(&mut stream).reveal().is_err());
}
