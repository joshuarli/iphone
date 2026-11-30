use super::*;
use std::collections::VecDeque;

#[derive(Default)]
struct FakeTransport {
    responses: VecDeque<X>,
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

fn client(responses: Vec<X>) -> CoreService<FakeTransport> {
    CoreService {
        transport: FakeTransport { responses: responses.into(), sent: Vec::new() },
        device_id: "TEST-UDID".to_owned(),
    }
}

fn output(value: X) -> X {
    xpc::xdict(vec![("CoreDevice.output", value)])
}

#[test]
fn screenshot_returns_the_image_data_and_checks_the_format() {
    let mut client = client(vec![output(xpc::xdict(vec![("image", X::Data(vec![1, 2, 3]))]))]);
    assert_eq!(client.screenshot("png").unwrap(), vec![1, 2, 3]);
    let request = &client.transport.sent[0];
    assert_eq!(
        request.get("CoreDevice.actionIdentifier").and_then(X::as_str),
        Some("com.apple.coredevice.action.capturescreenshot")
    );
    assert_eq!(
        request.get("CoreDevice.input").and_then(|v| v.get("requestedFormat")).and_then(X::as_str),
        Some("png")
    );
    assert!(client.screenshot("gif").is_err());
    assert!(image_header_is_valid(b"\x89PNG\r\n\x1a\n", "png"));
    assert!(!image_header_is_valid(b"nope", "png"));
}

#[test]
fn clipboard_get_reads_text_from_the_snapshot() {
    let item = xpc::xdict(vec![(
        "data",
        xpc::xdict(vec![(
            "public.utf8-plain-text",
            xpc::xdict(vec![("data", X::Data(b"hello".to_vec()))]),
        )]),
    )]);
    let reply = xpc::xdict(vec![(
        "pasteboard",
        xpc::xdict(vec![("items", X::Array(vec![item]))]),
    )]);
    let mut client = client(vec![reply]);
    assert_eq!(client.clipboard_get().unwrap().as_deref(), Some("hello"));
    let request = &client.transport.sent[0];
    assert_eq!(request.get("command").and_then(X::as_str), Some("PULL"));
}

#[test]
fn clipboard_set_includes_every_text_uti() {
    let mut client = client(vec![xpc::xdict(vec![("command", "SET_REPLY".into())])]);
    client.clipboard_set("copied").unwrap();
    let request = &client.transport.sent[0];
    assert_eq!(request.get("command").and_then(X::as_str), Some("SET"));
    let item = request
        .get("items")
        .and_then(|value| match value {
            X::Array(items) => items.first(),
            _ => None,
        })
        .expect("one item");
    let data = item.get("data").and_then(|value| match value {
        X::Dict(dictionary) => Some(dictionary),
        _ => None,
    });
    assert!(TEXT_UTIS.iter().all(|uti| data.is_some_and(|data| data.get(*uti).is_some())));
}

#[test]
fn app_launch_returns_the_process_token() {
    let mut client = client(vec![output(xpc::xdict(vec![(
        "processToken",
        xpc::xdict(vec![("pid", X::U64(42))]),
    )]))]);
    let token = client.app_launch("com.apple.Maps").unwrap();
    assert_eq!(token.get("pid").and_then(X::as_i64), Some(42));
}

#[test]
fn shortcuts_url_encodes_name_and_input() {
    let url = shortcuts_url("Set Charge Limit", "80");
    assert_eq!(
        url,
        "shortcuts://run-shortcut?name=Set%20Charge%20Limit&input=text&text=80"
    );
}

#[test]
fn url_launch_sends_the_payload_url() {
    let mut client = client(vec![output(xpc::xdict(vec![(
        "processToken",
        xpc::xdict(vec![("processIdentifier", X::U64(7))]),
    )]))]);
    let token = client
        .launch_url("com.apple.Shortcuts", "shortcuts://run-shortcut?name=x")
        .unwrap();
    assert_eq!(token.get("processIdentifier").and_then(X::as_i64), Some(7));
    let request = &client.transport.sent[0];
    assert_eq!(
        request
            .get("CoreDevice.input")
            .and_then(|value| value.get("options"))
            .and_then(|value| value.get("payloadURL"))
            .and_then(|value| value.get("relative"))
            .and_then(X::as_str),
        Some("shortcuts://run-shortcut?name=x")
    );
}

#[test]
fn rotation_requires_a_complete_reply() {
    let incomplete = client(vec![xpc::xdict(vec![("currentDeviceOrientation", "portrait".into())])]);
    let mut incomplete = incomplete;
    assert!(incomplete.orientation_rotate("left").is_err());

    let reply = xpc::xdict(vec![
        ("currentDeviceOrientation", "landscapeLeft".into()),
        ("currentDeviceNonFlatOrientation", "landscapeLeft".into()),
        ("currentDeviceOrientationLocked", X::Bool(false)),
    ]);
    let mut client = client(vec![reply]);
    let state = client.orientation_rotate("left").unwrap();
    assert_eq!(state.get("currentDeviceOrientation").and_then(X::as_str), Some("landscapeLeft"));
}
