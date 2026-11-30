use super::*;

struct Scripted {
    body: Vec<u8>,
    sent: Vec<u8>,
    offset: usize,
}

impl Scripted {
    fn with(value: Value) -> Self {
        let mut xml = Vec::new();
        value.to_writer_xml(&mut xml).unwrap();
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
fn icon_state_reads_the_reported_value() {
    let mut stream = Scripted::with(Value::Array(vec![Value::String("icon".into())]));
    let value = SpringBoard::new(&mut stream).icon_state().unwrap();
    assert_eq!(value.as_array().map(Vec::len), Some(1));
    let request = String::from_utf8(stream.sent[4..].to_vec()).unwrap();
    assert!(request.contains("getIconState"));
}

#[test]
fn error_dictionaries_are_not_icon_states() {
    let mut dictionary = Dictionary::new();
    dictionary.insert("error".to_owned(), Value::String("denied".into()));
    let mut stream = Scripted::with(Value::Dictionary(dictionary));
    assert!(SpringBoard::new(&mut stream).icon_state().is_err());
}
