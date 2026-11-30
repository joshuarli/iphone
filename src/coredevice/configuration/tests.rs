use super::*;

#[derive(Default)]
struct FakeTransport {
    responses: std::collections::VecDeque<X>,
    sent: Vec<X>,
}

impl XpcTransport for FakeTransport {
    fn send(&mut self, body: X, _flags: u32) -> Result<()> {
        self.sent.push(body);
        Ok(())
    }

    fn recv_body(&mut self, _stream: u32) -> Result<X> {
        self.responses.pop_front().context("no scripted response")
    }
}

fn output(value: X) -> X {
    xpc::xdict(vec![("CoreDevice.output", value)])
}

fn client(responses: Vec<X>) -> Configuration<FakeTransport> {
    Configuration {
        transport: FakeTransport {
            responses: responses.into(),
            sent: Vec::new(),
        },
        device_id: "TEST-UDID".to_owned(),
    }
}

#[test]
fn appearance_read_returns_the_reported_style() {
    let mut client = client(vec![output(xpc::xdict(vec![("style", X::Str("dark".into()))]))]);
    assert_eq!(client.read("appearance").unwrap(), serde_json::json!("dark"));
    let request = &client.transport.sent[0];
    assert_eq!(
        request.get("CoreDevice.actionIdentifier").and_then(X::as_str),
        Some("com.apple.coredevice.action.getuserinterfacestyle")
    );
    let version = request.get("CoreDevice.coreDeviceVersion").unwrap();
    assert_eq!(version.get("stringValue").and_then(X::as_str), Some("629.3"));
    assert_eq!(
        version.get("components"),
        Some(&X::Array(vec![X::U64(629), X::U64(3)]))
    );
    assert!(request.get("CoreDevice.featureIdentifier").is_none());
}

#[test]
fn appearance_write_verifies_against_readback() {
    let mut client = client(vec![
        output(xpc::xdict(vec![("style", X::Str("light".into()))])),
        output(xpc::xdict(vec![])),
        output(xpc::xdict(vec![("style", X::Str("dark".into()))])),
    ]);
    let outcome = client.write("appearance", "dark").unwrap();
    assert!(outcome.applied && outcome.verified);
    assert_eq!(outcome.original, serde_json::json!("light"));
    assert_eq!(outcome.observed, serde_json::json!("dark"));
    let write_request = &client.transport.sent[1];
    assert_eq!(write_request.get("CoreDevice.input").and_then(|v| v.get("style")).and_then(X::as_str), Some("dark"));
}

#[test]
fn unverified_write_reports_a_mismatch() {
    let mut client = client(vec![
        output(xpc::xdict(vec![("style", X::Str("light".into()))])),
        output(xpc::xdict(vec![])),
        output(xpc::xdict(vec![("style", X::Str("light".into()))])),
    ]);
    let outcome = client.write("appearance", "dark").unwrap();
    assert!(outcome.applied && !outcome.verified);
    assert!(outcome.note.as_deref().is_some_and(|note| note.contains("readback differs")));
}

#[test]
fn no_getter_writes_are_marked_unverified() {
    let mut client = client(vec![output(xpc::xdict(vec![]))]);
    let outcome = client.write("increase-contrast", "true").unwrap();
    assert!(outcome.applied && !outcome.verified);
    assert_eq!(outcome.original, serde_json::Value::Null);
    assert!(outcome.note.as_deref().is_some_and(|note| note.contains("no getter")));
    assert!(client.read("increase-contrast").is_err());
}

#[test]
fn device_errors_are_surfaced() {
    let mut client = client(vec![xpc::xdict(vec![("CoreDevice.error", X::Str("denied".into()))])]);
    let error = client.read("appearance").unwrap_err().to_string();
    assert!(error.contains("denied"));
}

#[test]
fn knob_writes_use_the_documented_envelope() {
    let mut client = client(vec![
        output(xpc::xdict(vec![("reduceMotion", xpc::xdict(vec![("enabled", X::Bool(false))]))])),
        output(xpc::xdict(vec![])),
        output(xpc::xdict(vec![("reduceMotion", xpc::xdict(vec![("enabled", X::Bool(true))]))])),
    ]);
    let outcome = client.write("reduce-motion", "true").unwrap();
    assert!(outcome.verified);
    let request = &client.transport.sent[1];
    assert_eq!(
        request.get("CoreDevice.input").and_then(|v| v.get("reduceMotion")).and_then(|v| v.get("enabled")),
        Some(&X::Bool(true))
    );
}
