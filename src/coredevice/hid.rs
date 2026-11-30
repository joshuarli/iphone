//! Touch input with a display-service media session held for its lifetime.

use anyhow::{Context, Result, bail, ensure};
use std::io::Write;
use std::net::TcpStream;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crate::coredevice::tunnel::Udp;
use crate::coredevice::xpc::{self, HEARTBEAT_REQUEST, SERVER_CLIENT, X, XpcConn};
use crate::coredevice::CoreDevice;
use crate::device::ConnectedDevice;

#[cfg(test)]
mod tests;

const DISPLAY_SERVICE: &str = "com.apple.coredevice.displayservice";
const HID_SERVICE: &str = "com.apple.coredevice.hid.universalhidservice";
const START: &str = "com.apple.coredevice.feature.startmediastream";
const STOP: &str = "com.apple.coredevice.feature.stopmediastream";
const STOP_ACTION: &str = "com.apple.coredevice.action.mediastreamstop";
const HID_FEATURE: &str = "com.apple.coredevice.feature.remote.universalhidservice";
const TOUCH_CONTACT: u8 = 0xc2;
const TOUCH_RELEASE: u8 = 0x02;
const TOUCH_DELAY: Duration = Duration::from_millis(300);
const HOLD: Duration = Duration::from_millis(80);
const FEATURES: u64 = 140;
const CALL_INFO: (&str, &str, &str) = ("Mac17,7", "2205.3.1", "25F71");
const PHONE_AUDIO_PORT: u64 = 50000;
const PHONE_VIDEO_PORT: u64 = 50001;
const HEVC_FLS: &str = "FLS;MS:-1;LF:-1;LTR;CABAC;POS:0;EOD:1;HTS:2;RR:3;AR:16/9,5/8;XR:16/9,5/8;";

pub struct DisplaySession {
    _core: CoreDevice,
    display: XpcConn<TcpStream>,
    hid: XpcConn<TcpStream>,
    _audio: Udp,
    _video: Udp,
    ready_at: Instant,
    touch_down: Option<(u16, u16)>,
}

impl DisplaySession {
    pub fn open(device: &mut ConnectedDevice) -> Result<Self> {
        let core = CoreDevice::open(device).context("opening CoreDevice tunnel")?;
        let mut display = core.xpc(DISPLAY_SERVICE)?;
        let audio = core.bind_udp()?;
        let video = core.bind_udp()?;
        audio.set_read_timeout(Some(Duration::from_secs(10)))?;
        video.set_read_timeout(Some(Duration::from_secs(10)))?;

        let session = uuid::Uuid::new_v4();
        let ntp = ntp_now();
        let audio_start = start_parameters("audio", &audio, &core, PHONE_AUDIO_PORT, offer(6, &audio_blob(session.as_u128() as u32, ntp))?, session);
        let video_start = start_parameters("video", &video, &core, PHONE_VIDEO_PORT, offer(5, &screen_blob(session.as_u128() as u32, ntp))?, session);
        invoke(&mut display, START, None, audio_start)?;
        invoke(&mut display, START, None, video_start)?;
        let hid = core.xpc(HID_SERVICE)?;
        Ok(Self {
            _core: core,
            display,
            hid,
            _audio: audio,
            _video: video,
            ready_at: Instant::now() + TOUCH_DELAY,
            touch_down: None,
        })
    }

    pub fn tap(&mut self, x: u16, y: u16) -> Result<()> {
        let now = Instant::now();
        if self.ready_at > now {
            sleep_cancellable(self.ready_at - now)?;
        }
        self.send_touch(TOUCH_CONTACT, x, y)?;
        sleep_cancellable(HOLD)?;
        self.send_touch(TOUCH_RELEASE, x, y)
    }

    fn send_touch(&mut self, state: u8, x: u16, y: u16) -> Result<()> {
        let report = touch_report(state, x, y, now_nanos());
        let message = xpc::xdict(vec![
            ("featureIdentifier", HID_FEATURE.into()),
            ("messageType", "Request".into()),
            (
                "payload",
                xpc::xdict(vec![(
                    "send",
                    xpc::xdict(vec![("_0", X::Data(report)), ("_1", X::U64(257))]),
                )]),
            ),
        ]);
        self.hid.send(message, 0)?;
        self.touch_down = if state == TOUCH_CONTACT { Some((x, y)) } else { None };
        Ok(())
    }

    pub fn stop(&mut self) -> Result<()> {
        invoke(
            &mut self.display,
            STOP,
            Some(STOP_ACTION),
            xpc::xdict(vec![("stopAll", X::Bool(true))]),
        )
        .map(|_| ())
    }
}

impl Drop for DisplaySession {
    fn drop(&mut self) {
        if let Some((x, y)) = self.touch_down.take() {
            let _ = self.send_touch(TOUCH_RELEASE, x, y);
        }
        let _ = self.stop();
    }
}

fn sleep_cancellable(duration: Duration) -> Result<()> {
    let deadline = Instant::now() + duration;
    while Instant::now() < deadline {
        ensure!(!crate::signal::cancelled(), "interrupted while holding a touch");
        std::thread::sleep(deadline.saturating_duration_since(Instant::now()).min(Duration::from_millis(10)));
    }
    ensure!(!crate::signal::cancelled(), "interrupted while holding a touch");
    Ok(())
}

fn invoke(conn: &mut XpcConn<TcpStream>, feature: &str, action: Option<&str>, input: X) -> Result<X> {
    let request = xpc::coredevice_invoke_request(
        &uuid::Uuid::new_v4().to_string(),
        Some(feature),
        action,
        input,
        "629.3",
    );
    conn.send(request, HEARTBEAT_REQUEST)?;
    let response = conn.recv_body(SERVER_CLIENT)?;
    if let Some(output) = response.get("CoreDevice.output") {
        return Ok(output.clone());
    }
    match response.get("CoreDevice.error") {
        Some(error) => bail!("CoreDevice call {feature} failed: {}", xpc::to_json(error)),
        None => bail!("CoreDevice call {feature} returned no output"),
    }
}

fn start_parameters(kind: &str, to: &Udp, core: &CoreDevice, phone_port: u64, offer: Vec<u8>, session: uuid::Uuid) -> X {
    let int = |value| xpc::xdict(vec![("int", X::I64(value))]);
    let mut options = vec![
        ("AVCMediaStreamNegotiatorTransportProtocolType", int(2)),
        ("AVCMediaStreamNegotiatorAccessNetworkType", int(1)),
        (
            "avcMediaStreamOptionClientSessionID",
            xpc::xdict(vec![("uuid", X::Uuid(*session.as_bytes()))]),
        ),
    ];
    if kind == "video" {
        options.push(("CoreDeviceVideoDisplayMode", xpc::xdict(vec![("string", "DisplayByID".into())])));
        options.push(("VideoStreamForDisplayID", int(1)));
    }
    xpc::xdict(vec![
        ("receiverIP", to.address.ip().to_string().into()),
        ("receiverPort", X::U64(to.address.port().into())),
        ("senderIP", core.tunnel_address().to_string().into()),
        ("senderPort", X::U64(phone_port)),
        ("timeout", X::U64(86400)),
        ("type", kind.into()),
        ("direction", "output".into()),
        ("negotiatorOffer", X::Data(offer)),
        ("clientSupportedFeatures", X::U64(FEATURES)),
        ("options", X::Dict(options.into_iter().map(|(key, value)| (key.to_owned(), value)).collect())),
    ])
}

fn offer(mode: i64, blob: &[u8]) -> Result<Vec<u8>> {
    let mut encoder = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
    encoder.write_all(blob)?;
    let mut info = Vec::new();
    pb_uint(&mut info, 1, 0);
    pb_uint(&mut info, 2, 1);
    for (field, text) in [(3, CALL_INFO.0), (4, CALL_INFO.1), (5, CALL_INFO.2)] {
        pb_bytes(&mut info, field, text.as_bytes());
    }
    let mut dictionary = plist::Dictionary::new();
    dictionary.insert("avcMediaStreamOptionCallID".to_owned(), uuid::Uuid::new_v4().to_string().to_uppercase().into());
    dictionary.insert("avcMediaStreamNegotiatorMediaBlob".to_owned(), plist::Value::Data(encoder.finish()?));
    dictionary.insert("avcMediaStreamNegotiatorMode".to_owned(), mode.into());
    dictionary.insert("avcMediaStreamOptionRemoteEndpointInfo".to_owned(), plist::Value::Data(info));
    let mut out = Vec::new();
    plist::Value::Dictionary(dictionary).to_writer_binary(&mut out)?;
    Ok(out)
}

fn screen_blob(session: u32, ntp: u64) -> Vec<u8> {
    let format = |variant| {
        let mut bytes = Vec::new();
        for (field, value) in [(1, 1), (2, variant), (3, 0xc3c3), (4, 0)] {
            pb_uint(&mut bytes, field, value);
        }
        bytes
    };
    let codec = |payload, formats: &[u64], fls: &str, last| {
        let mut bytes = Vec::new();
        pb_uint(&mut bytes, 1, payload);
        for value in formats {
            pb_bytes(&mut bytes, 2, &format(*value));
        }
        pb_bytes(&mut bytes, 3, fls.as_bytes());
        pb_uint(&mut bytes, 4, last);
        bytes
    };
    let mut video = Vec::new();
    pb_uint(&mut video, 1, session.into());
    pb_uint(&mut video, 2, 0);
    pb_bytes(&mut video, 3, &codec(123, &[1, 2, 1, 2], "FLS;SW:1;", 1));
    pb_bytes(&mut video, 3, &codec(100, &[1, 2], HEVC_FLS, 14));
    for (field, value) in [(7, 1), (8, 63), (12, 1)] {
        pb_uint(&mut video, field, value);
    }
    blob(5, &video, ntp)
}

fn audio_blob(session: u32, ntp: u64) -> Vec<u8> {
    let mut audio = Vec::new();
    for (field, value) in [(1, session.into()), (2, 0), (3, 0), (4, 24_191), (5, 0), (6, 0)] {
        pb_uint(&mut audio, field, value);
    }
    blob(3, &audio, ntp)
}

fn blob(field: u64, stream: &[u8], ntp: u64) -> Vec<u8> {
    let mut out = Vec::new();
    pb_uint(&mut out, 1, 1);
    pb_uint(&mut out, 2, 1);
    pb_bytes(&mut out, field, stream);
    pb_bytes(&mut out, 6, b"Viceroy 1.7.0");
    pb_uint(&mut out, 8, 0);
    for (id, value, flags) in [
        (0, 20_000_000, Some(0x18000)),
        (4074, 0, Some(0x4000)),
        (0, 60_000_000, Some(0x40000)),
        (0, 40_000_000, Some(0x3000)),
        (16, 4100, None),
        (0, 6_000_000, Some(0x20000)),
        (4, 6500, None),
        (0, 100_000_000, Some(0x100000)),
        (1, 299, None),
        (0, 75_000_000, Some(0x80000)),
    ] {
        let mut message = Vec::new();
        pb_uint(&mut message, 1, id);
        pb_uint(&mut message, 2, value);
        if let Some(flags) = flags {
            pb_uint(&mut message, 3, flags);
        }
        pb_bytes(&mut out, 9, &message);
    }
    for (field, value) in [(13, ntp), (14, 2), (16, 0), (18, 1)] {
        pb_uint(&mut out, field, value);
    }
    out
}

fn varint(out: &mut Vec<u8>, mut value: u64) {
    while value >= 0x80 {
        out.push(value as u8 | 0x80);
        value >>= 7;
    }
    out.push(value as u8);
}

fn pb_uint(out: &mut Vec<u8>, field: u64, value: u64) {
    varint(out, field << 3);
    varint(out, value);
}

fn pb_bytes(out: &mut Vec<u8>, field: u64, bytes: &[u8]) {
    varint(out, (field << 3) | 2);
    varint(out, bytes.len() as u64);
    out.extend_from_slice(bytes);
}

fn ntp_now() -> u64 {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
    ((now.as_secs() + 2_208_988_800) << 32) | ((u64::from(now.subsec_nanos()) << 32) / 1_000_000_000)
}

fn now_nanos() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|duration| duration.as_nanos() as u64).unwrap_or(0)
}

fn touch_report(state: u8, x: u16, y: u16, timestamp: u64) -> Vec<u8> {
    let mut report = vec![0u8; 58];
    report[..4].copy_from_slice(&[0x09, 1, 5, state]);
    report[4..6].copy_from_slice(&x.to_le_bytes());
    report[6..8].copy_from_slice(&y.to_le_bytes());
    report[40] = 2;
    report[44..50].copy_from_slice(&timestamp.to_le_bytes()[..6]);
    report
}
