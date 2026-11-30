pub mod metadata;
pub mod signing;
pub mod templates;

use std::{
    collections::VecDeque,
    io::{self, Cursor, Read},
    sync::mpsc::{self, Receiver, SyncSender, sync_channel},
    thread::{self, JoinHandle},
    time::Duration,
};

use anyhow::{Context, Result, anyhow, bail, ensure};
use plist::{Dictionary, Value};

use crate::device::{afc::Afc, stream::{Stream, write_all}};

const MAX_FRAME: usize = 16 * 1024 * 1024;
const POLL_INTERVAL: Duration = Duration::from_millis(20);
const MAX_QUEUED_FRAMES: usize = 256;
pub const METADATA_PATH: &str = "iTunes_Control/Sync/Media/Sync_00000000.plist";
pub const SIGNATURE_PATH: &str = "iTunes_Control/Sync/Media/Sync_00000000.plist.cig";

enum Command {
    Write(Vec<u8>),
    Read,
    Shutdown,
}

enum Reply {
    Written(Result<()>),
    Frame(Result<Value>),
}

struct FrameReader {
    buffer: Vec<u8>,
    length: Option<usize>,
}

impl FrameReader {
    fn new() -> Self {
        Self { buffer: Vec::new(), length: None }
    }

    fn poll(&mut self, stream: &mut Stream) -> Result<Option<Value>> {
        loop {
            if self.length.is_none() && self.buffer.len() >= 4 {
                let header: [u8; 4] = self.buffer[..4]
                    .try_into()
                    .expect("four-byte ATC frame header");
                let length = u32::from_le_bytes(header) as usize;
                ensure!(length > 0 && length <= MAX_FRAME, "invalid ATC frame length {length}");
                self.length = Some(length);
            }
            let end = self.length.map_or(4, |length| 4 + length);
            if self.buffer.len() >= end {
                let body = self.buffer[4..end].to_vec();
                self.buffer.drain(..end);
                self.length = None;
                return Ok(Some(
                    plist::Value::from_reader(Cursor::new(body)).context("decoding ATC plist")?,
                ));
            }
            let mut chunk = [0u8; 8192];
            let want = (end - self.buffer.len()).min(chunk.len());
            match stream.read(&mut chunk[..want]) {
                Ok(0) => bail!("ATC connection closed mid-frame"),
                Ok(count) => self.buffer.extend_from_slice(&chunk[..count]),
                Err(error) if matches!(
                    error.kind(),
                    io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut | io::ErrorKind::Interrupted
                ) => return Ok(None),
                Err(error) => return Err(error).context("reading ATC frame"),
            }
        }
    }
}

fn encode_frame(value: &Value) -> Result<Vec<u8>> {
    let mut payload = Vec::new();
    value.to_writer_binary(&mut payload).context("encoding ATC plist")?;
    ensure!(!payload.is_empty() && payload.len() <= MAX_FRAME, "invalid ATC payload length");
    let mut frame = Vec::with_capacity(payload.len() + 4);
    frame.extend_from_slice(&(payload.len() as u32).to_le_bytes());
    frame.extend_from_slice(&payload);
    Ok(frame)
}

/// One owner reads the ATC stream even while AFC uploads occupy the caller.
/// Pings are answered there, so the phone is never left waiting for a Pong.
fn pump(mut stream: Stream, commands: Receiver<Command>, replies: SyncSender<Reply>) {
    if let Err(error) = stream.set_read_timeout(Some(POLL_INTERVAL)) {
        let _ = replies.send(Reply::Frame(Err(anyhow!(error).context("setting ATC poll timeout"))));
        return;
    }
    let mut reader = FrameReader::new();
    let mut pending_read = false;
    let mut queued: VecDeque<Value> = VecDeque::new();
    let mut fatal: Option<String> = None;
    loop {
        match commands.try_recv() {
            Ok(Command::Write(frame)) => {
                let result = write_all(&mut stream, &frame);
                if let Err(error) = &result {
                    fatal = Some(error.to_string());
                }
                if replies.send(Reply::Written(result)).is_err() {
                    return;
                }
                continue;
            }
            Ok(Command::Read) => {
                if let Some(error) = &fatal {
                    let result = Err(anyhow!(error.clone()));
                    if replies.send(Reply::Frame(result)).is_err() {
                        return;
                    }
                    continue;
                }
                if let Some(value) = queued.pop_front() {
                    let _ = replies.send(Reply::Frame(Ok(value)));
                    continue;
                }
                pending_read = true;
            }
            Ok(Command::Shutdown) | Err(mpsc::TryRecvError::Disconnected) => return,
            Err(mpsc::TryRecvError::Empty) => {}
        }

        match reader.poll(&mut stream) {
            Ok(Some(value)) => {
                if command(&value) == "Ping" {
                    if let Some(session) = value.as_dictionary().and_then(|dictionary| dictionary.get("Session")).cloned() {
                        let pong = dictionary([("Session", session), ("Command", "Pong".into())]);
                        if let Ok(frame) = encode_frame(&Value::Dictionary(pong))
                            && let Err(error) = write_all(&mut stream, &frame)
                        {
                            fatal = Some(error.to_string());
                        }
                    }
                } else if pending_read {
                    let _ = replies.send(Reply::Frame(Ok(value)));
                    pending_read = false;
                } else {
                    if queued.len() == MAX_QUEUED_FRAMES {
                        queued.pop_front();
                    }
                    queued.push_back(value);
                }
            }
            Ok(None) => {}
            Err(error) => {
                if pending_read {
                    let _ = replies.send(Reply::Frame(Err(error)));
                }
                return;
            }
        }
        if pending_read && let Some(value) = queued.pop_front() {
            let _ = replies.send(Reply::Frame(Ok(value)));
            pending_read = false;
        }
    }
}

struct Worker {
    commands: SyncSender<Command>,
    replies: Receiver<Reply>,
    handle: Option<JoinHandle<()>>,
}

impl Worker {
    fn spawn(stream: Stream) -> Self {
        let (command_tx, command_rx) = sync_channel(1);
        let (reply_tx, reply_rx) = sync_channel(1);
        let handle = thread::spawn(move || pump(stream, command_rx, reply_tx));
        Self { commands: command_tx, replies: reply_rx, handle: Some(handle) }
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        let _ = self.commands.try_send(Command::Shutdown);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

pub struct Client {
    worker: Worker,
}

impl Client {
    pub fn new(stream: Stream) -> Self {
        Self { worker: Worker::spawn(stream) }
    }

    fn send(&mut self, value: &Value) -> Result<()> {
        let frame = encode_frame(value)?;
        self.worker.commands.send(Command::Write(frame)).context("ATC worker stopped")?;
        match self.worker.replies.recv().context("ATC worker stopped")? {
            Reply::Written(result) => result,
            Reply::Frame(_) => bail!("unexpected ATC read reply"),
        }
    }

    fn receive_frame(&mut self) -> Result<Value> {
        self.worker.commands.send(Command::Read).context("ATC worker stopped")?;
        match self.worker.replies.recv().context("ATC worker stopped")? {
            Reply::Frame(result) => result,
            Reply::Written(_) => bail!("unexpected ATC write reply"),
        }
    }

    fn receive(&mut self) -> Result<Value> {
        loop {
            let value = self.receive_frame()?;
            let root = value.as_dictionary().context("ATC message is not a dictionary")?;
            if root.get("Command").and_then(Value::as_string) != Some("Ping") {
                return Ok(value);
            }
            let session = root.get("Session").cloned().context("Ping has no Session")?;
            let pong = dictionary([("Session", session), ("Command", "Pong".into())]);
            self.send(&Value::Dictionary(pong))?;
        }
    }

    pub fn connect(mut self, library_id: &str, host_name: &str, expected_anchor: u32) -> Result<Session> {
        let templates = templates::build(library_id, host_name, expected_anchor)?;
        let ping = dictionary([("Session", 1u64.into()), ("Command", "Ping".into())]);
        self.send(&Value::Dictionary(ping))?;

        let (mut pong, mut capable, mut allowed, mut requested) = (false, false, false, false);
        for _ in 0..64 {
            let value = self.receive()?;
            let root = value.as_dictionary().context("handshake message is not a dictionary")?;
            let command = root.get("Command").and_then(Value::as_string).context("handshake message has no Command")?;
            match command {
                "Pong" => {
                    ensure!(!pong && !requested, "duplicate or late Pong");
                    pong = true;
                }
                "Capabilities" => {
                    let info = value_dict(&value, &["Params", "GrappaSupportInfo"])?;
                    ensure!(
                        number(info, "version")? == 1
                            && number(info, "deviceType")? == 0
                            && number(info, "protocolVersion")? == 1,
                        "unsupported Grappa capabilities"
                    );
                    capable = true;
                }
                "SyncAllowed" => {
                    check_allowed(value_dict(&value, &["Params"])?)?;
                    allowed = true;
                }
                "InstalledAssets" | "AssetMetrics" | "SyncStatus" | "Progress" => {}
                "ReadyForSync" => {
                    ensure!(requested && number(root, "Session")? == 2, "unmatched ReadyForSync");
                    let anchors = value_dict(&value, &["Params", "DataclassAnchors"])?;
                    let media = string(anchors, "Media")?;
                    ensure!(media == expected_anchor.to_string(), "Ready anchor {media} differs from planned anchor {expected_anchor}; observe and replan");
                    let reply = value_path(&value, &["Params", "DeviceInfo", "Grappa"])?
                        .as_data()
                        .context("ReadyForSync has no Grappa reply")?;
                    let signer = signing::FixedHostSession::from_reply(&signing::HOST_REQUEST, reply)?;
                    return Ok(Session {
                        client: self,
                        signer,
                        media_anchor: expected_anchor,
                        finished: templates.finished,
                        phase: Phase::Ready,
                        assets: Vec::new(),
                    });
                }
                other => bail!("unexpected handshake command {other}"),
            }
            if !requested && pong && capable && allowed {
                self.send(&templates.request)?;
                requested = true;
            }
        }
        bail!("ATC handshake frame limit reached")
    }
}

pub struct Session {
    client: Client,
    signer: signing::FixedHostSession,
    media_anchor: u32,
    finished: Value,
    phase: Phase,
    assets: Vec<AssetRequest>,
}

#[derive(PartialEq, Eq)]
enum Phase {
    Ready,
    MetadataSent,
    Complete,
    Finished,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AssetRequest {
    pub asset_id: String,
    pub parts: u64,
}

pub const PART_AUDIO: u64 = 1;
pub const PART_ARTWORK: u64 = 2;
pub const PART_GENIUS: u64 = 4;

impl Session {
    pub fn media_anchor(&self) -> u32 {
        self.media_anchor
    }

    /// Stage operation bytes and their signature. Both are read back before
    /// the metadata phase is announced. This is the only AFC write the ATC
    /// session authorizes.
    pub fn stage_metadata(&mut self, afc: &mut Afc, operation: &[u8]) -> Result<()> {
        ensure!(self.phase == Phase::Ready, "staging outside Ready state");
        afc.ensure_dir("iTunes_Control/Sync")?;
        afc.ensure_dir("iTunes_Control/Sync/Media")?;
        let names = afc.list_dir("iTunes_Control/Sync/Media")?;
        ensure!(names.is_empty(), "iTunes_Control/Sync/Media is not empty ({names:?}); refuse to overwrite another session");
        let signature = self.signer.sign(operation)?;
        afc.write_new(METADATA_PATH, operation, 4 * 1024 * 1024)?;
        afc.write_new(SIGNATURE_PATH, &signature, 21)?;
        ensure!(afc.read_file(METADATA_PATH, 4 * 1024 * 1024)? == operation, "staged metadata readback mismatch");
        ensure!(afc.read_file(SIGNATURE_PATH, 21)? == signature, "staged signature readback mismatch");
        Ok(())
    }

    pub fn finish_metadata(&mut self) -> Result<()> {
        ensure!(self.phase == Phase::Ready, "metadata finished outside Ready state");
        let finished = self.finished.clone();
        self.client.send(&finished)?;
        self.phase = Phase::MetadataSent;
        Ok(())
    }

    /// Consume telemetry until the phone publishes its asset manifest, or
    /// until SyncFinished when no assets are needed.
    pub fn wait_manifest(&mut self) -> Result<Option<Vec<AssetRequest>>> {
        ensure!(self.phase == Phase::MetadataSent, "waiting for a manifest before metadata was sent");
        loop {
            let value = self.client.receive()?;
            let root = value.as_dictionary().context("ATC message is not a dictionary")?;
            let command = root.get("Command").and_then(Value::as_string).context("message has no Command")?;
            match command {
                "Progress" | "SyncAllowed" | "InstalledAssets" | "AssetMetrics" | "SyncStatus" => {}
                "SyncFinished" => {
                    self.phase = Phase::Finished;
                    return Ok(None);
                }
                "SyncFailed" => bail!("the phone rejected the sync: {}", describe_failure(&value)),
                "AssetManifest" => {
                    let media = value_path(&value, &["Params", "AssetManifest", "Media"])?
                        .as_array()
                        .context("AssetManifest.Media is not an array")?;
                    let mut requests = Vec::new();
                    for asset in media {
                        let asset = asset.as_dictionary().context("manifest asset is not a dictionary")?;
                        let id = string(asset, "AssetID")?.to_owned();
                        ensure!(!id.is_empty() && id.len() <= 64, "invalid AssetID");
                        let parts = value_path_from(asset, &["Variant", "AssetParts"])?
                            .as_unsigned_integer()
                            .context("missing AssetParts")?;
                        ensure!(parts & (PART_AUDIO | PART_ARTWORK | PART_GENIUS) != 0, "unsupported asset request parts {parts}");
                        requests.push(AssetRequest { asset_id: id, parts });
                    }
                    self.assets = requests.clone();
                    return Ok(Some(requests));
                }
                other => bail!("unexpected command {other} while waiting for the asset manifest"),
            }
        }
    }

    pub fn complete_asset(&mut self, asset_id: &str, asset_path: &str) -> Result<()> {
        ensure!(self.phase == Phase::MetadataSent || self.phase == Phase::Complete, "asset completion outside an open session");
        ensure!(self.assets.iter().any(|a| a.asset_id == asset_id), "completing an unrequested asset {asset_id}");
        self.send_file_message("FileComplete", asset_id, asset_path, None)
    }

    pub fn decline_asset(&mut self, asset_id: &str) -> Result<()> {
        self.send_file_message("FileError", asset_id, "", Some((16, false)))
    }

    fn send_file_message(&mut self, command: &str, asset_id: &str, asset_path: &str, error: Option<(u64, bool)>) -> Result<()> {
        let mut params = Dictionary::new();
        params.insert("AssetID".into(), asset_id.into());
        params.insert("Dataclass".into(), "Media".into());
        if let Some((code, visible)) = error {
            params.insert("ErrorCode".into(), code.into());
            params.insert("ErrorIsVisible".into(), visible.into());
        } else {
            params.insert("AssetPath".into(), asset_path.into());
        }
        self.client.send(&Value::Dictionary(dictionary([
            ("Session", 2u64.into()),
            ("Command", command.into()),
            ("Params", Value::Dictionary(params)),
        ])))
    }

    pub fn wait_finished(&mut self) -> Result<()> {
        loop {
            let value = self.client.receive()?;
            let root = value.as_dictionary().context("ATC message is not a dictionary")?;
            match root.get("Command").and_then(Value::as_string).context("message has no Command")? {
                "Progress" | "SyncAllowed" | "InstalledAssets" | "AssetMetrics" | "SyncStatus" => {}
                "SyncFinished" => {
                    self.phase = Phase::Finished;
                    return Ok(());
                }
                "SyncFailed" => bail!("the phone rejected the sync: {}", describe_failure(&value)),
                other => bail!("unexpected command {other} while waiting for completion"),
            }
        }
    }
}

fn dictionary<const N: usize>(entries: [(&str, Value); N]) -> Dictionary {
    entries.into_iter().map(|(k, v)| (k.to_owned(), v)).collect()
}

fn command(value: &Value) -> String {
    value.as_dictionary()
        .and_then(|d| d.get("Command"))
        .and_then(Value::as_string)
        .unwrap_or("<no command>")
        .to_owned()
}

fn value_path<'a>(root: &'a Value, path: &[&str]) -> Result<&'a Value> {
    value_path_from(root.as_dictionary().context("message is not a dictionary")?, path)
}

fn value_dict<'a>(root: &'a Value, path: &[&str]) -> Result<&'a Dictionary> {
    value_path(root, path)?
        .as_dictionary()
        .with_context(|| format!("ATC field {} is not a dictionary", path.join(".")))
}

fn value_path_from<'a>(root: &'a Dictionary, path: &[&str]) -> Result<&'a Value> {
    let mut current = root;
    for (index, key) in path.iter().enumerate() {
        if index + 1 == path.len() {
            return current.get(*key).with_context(|| format!("missing ATC field {key}"));
        }
        current = current.get(*key).and_then(Value::as_dictionary).with_context(|| format!("missing ATC dictionary {key}"))?;
    }
    unreachable!()
}

fn string<'a>(dict: &'a Dictionary, key: &str) -> Result<&'a str> {
    dict.get(key).and_then(Value::as_string).with_context(|| format!("missing ATC string {key}"))
}

fn number(dict: &Dictionary, key: &str) -> Result<u64> {
    dict.get(key).and_then(Value::as_unsigned_integer).with_context(|| format!("missing ATC number {key}"))
}

fn describe_failure(value: &Value) -> String {
    let params = value.as_dictionary().and_then(|d| d.get("Params")).and_then(Value::as_dictionary);
    let code = params.and_then(|p| p.get("ErrorCode")).and_then(Value::as_unsigned_integer);
    let description = params.and_then(|p| p.get("ErrorDescription")).and_then(Value::as_string);
    match (code, description) {
        (Some(code), Some(description)) => format!("code {code}: {description}"),
        (Some(code), None) => format!("code {code}"),
        (None, Some(description)) => description.to_owned(),
        (None, None) => "unknown reason".to_owned(),
    }
}

fn check_allowed(params: &Dictionary) -> Result<()> {
    for key in [
        "ManualSync", "EducationModeEnabled", "AppRemovalAllowed", "AutoSync",
        "PurgeAllowed", "DataProtected", "AppInstallationAllowed", "SupportsFavorites",
    ] {
        ensure!(params.get(key).and_then(Value::as_boolean).is_some(), "nonboolean readiness field {key}");
    }
    ensure!(
        params.get("ManualSync").and_then(Value::as_boolean) == Some(true)
            && params.get("DataProtected").and_then(Value::as_boolean) == Some(false)
            && params.get("EducationModeEnabled").and_then(Value::as_boolean) == Some(false),
        "device is not ready for an unprotected manual Music session"
    );
    let disabled = params
        .get("DisabledAssetTypes")
        .and_then(Value::as_array)
        .context("SyncAllowed has no DisabledAssetTypes array")?;
    ensure!(
        !disabled.iter().filter_map(Value::as_string).any(|kind| kind == "Music"),
        "the iPhone does not take Music from a computer (Music is in DisabledAssetTypes)"
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn framing_header_is_little_endian_length() {
        // The send path is exercised against a Unix socket pair in the
        // integration tests; here we only pin the length prefix contract.
        let length: u32 = 512;
        assert_eq!(length.to_le_bytes(), [0x00, 0x02, 0x00, 0x00]);
    }

    fn pair() -> (Client, std::os::unix::net::UnixStream) {
        let (local, remote) = std::os::unix::net::UnixStream::pair().unwrap();
        (Client::new(Stream::plain(local)), remote)
    }

    fn frame(value: &Value) -> Vec<u8> {
        let mut payload = Vec::new();
        value.to_writer_binary(&mut payload).unwrap();
        let mut out = (payload.len() as u32).to_le_bytes().to_vec();
        out.extend_from_slice(&payload);
        out
    }

    fn read_frame(stream: &mut std::os::unix::net::UnixStream) -> Value {
        use std::io::Read;
        let mut header = [0u8; 4];
        stream.read_exact(&mut header).unwrap();
        let length = u32::from_le_bytes(header) as usize;
        let mut body = vec![0u8; length];
        stream.read_exact(&mut body).unwrap();
        plist::from_bytes(&body).unwrap()
    }

    fn phone_message(name: &str, session: u64, extra: Option<Value>) -> Value {
        let mut message = dictionary([
            ("Command", name.into()),
            ("Session", session.into()),
            ("Type", 0u64.into()),
            ("Id", 1u64.into()),
        ]);
        if let Some(params) = extra {
            message.insert("Params".into(), params);
        }
        Value::Dictionary(message)
    }

    #[test]
    fn handshake_and_metadata_sequence_over_a_real_stream() {
        let (client, mut phone) = pair();
        let vectors: Vec<Value> = plist::Value::from_reader(std::io::Cursor::new(include_bytes!(
            "../../tests/fixtures/grappa-fixed-vectors.plist"
        ))).unwrap().into_array().unwrap();
        let reply = vectors[0].as_dictionary().unwrap()["reply"].as_data().unwrap().to_vec();
        let thread = std::thread::spawn(move || {
            let ping = read_frame(&mut phone);
            assert_eq!(ping.as_dictionary().unwrap()["Command"].as_string(), Some("Ping"));
            assert_eq!(ping.as_dictionary().unwrap()["Session"].as_unsigned_integer(), Some(1));
            phone.write_all(&frame(&phone_message("Pong", 1, None))).unwrap();
            let caps = dictionary([("GrappaSupportInfo", Value::Dictionary(dictionary([
                ("version", 1u64.into()), ("deviceType", 0u64.into()), ("protocolVersion", 1u64.into()),
            ])))]);
            phone.write_all(&frame(&phone_message("Capabilities", 2, Some(Value::Dictionary(caps))))).unwrap();
            let mut allowed = Dictionary::new();
            for key in ["ManualSync", "EducationModeEnabled", "AppRemovalAllowed", "AutoSync",
                "PurgeAllowed", "DataProtected", "AppInstallationAllowed", "SupportsFavorites"] {
                allowed.insert(key.into(), matches!(key, "ManualSync").into());
            }
            allowed.insert("DisabledAssetTypes".into(), Value::Array(vec![]));
            phone.write_all(&frame(&phone_message("SyncAllowed", 2, Some(Value::Dictionary(allowed))))).unwrap();
            let request = read_frame(&mut phone);
            assert_eq!(request.as_dictionary().unwrap()["Command"].as_string(), Some("RequestingSync"));
            let anchors = dictionary([("Media", "7".into()), ("Book", "0".into())]);
            let info = dictionary([("Grappa", Value::Data(reply))]);
            let ready = dictionary([("DataclassAnchors", Value::Dictionary(anchors)), ("DeviceInfo", Value::Dictionary(info))]);
            phone.write_all(&frame(&phone_message("ReadyForSync", 2, Some(Value::Dictionary(ready))))).unwrap();
            let finished = read_frame(&mut phone);
            assert_eq!(finished.as_dictionary().unwrap()["Command"].as_string(), Some("FinishedSyncingMetadata"));
            let asset = Value::Dictionary(dictionary([
                ("AssetID", "65584".into()),
                ("AssetType", "Music".into()),
                ("Variant", Value::Dictionary(dictionary([("AssetParts", 3u64.into())]))),
            ]));
            let manifest = dictionary([(
                "AssetManifest",
                Value::Dictionary(dictionary([("Media", Value::Array(vec![asset]))])),
            )]);
            phone.write_all(&frame(&phone_message("AssetManifest", 2, Some(Value::Dictionary(manifest))))).unwrap();
        });
        let mut session = client.connect("0123456789ABCDEF", "test-host", 7).unwrap();
        assert_eq!(session.media_anchor(), 7);
        session.finish_metadata().unwrap();
        let requests = session.wait_manifest().unwrap().unwrap();
        assert_eq!(requests.len(), 1);
        assert_eq!(requests[0].asset_id, "65584");
        assert_eq!(requests[0].parts, PART_AUDIO | PART_ARTWORK);
        thread.join().unwrap();
    }

    #[test]
    fn ping_from_phone_is_answered_with_pong() {
        let (client, mut phone) = pair();
        phone.write_all(&frame(&phone_message("Ping", 9, None))).unwrap();
        phone.write_all(&frame(&phone_message("SyncFinished", 2, None))).unwrap();
        let mut client = client;
        let value = client.receive().unwrap();
        assert_eq!(value.as_dictionary().unwrap()["Command"].as_string(), Some("SyncFinished"));
        let pong = read_frame(&mut phone);
        assert_eq!(pong.as_dictionary().unwrap()["Command"].as_string(), Some("Pong"));
        assert_eq!(pong.as_dictionary().unwrap()["Session"].as_unsigned_integer(), Some(9));
    }

    #[test]
    fn pings_are_answered_without_a_read_request() {
        let (_client, mut phone) = pair();
        phone.write_all(&frame(&phone_message("Ping", 42, None))).unwrap();
        std::thread::sleep(Duration::from_millis(120));
        let pong = read_frame(&mut phone);
        assert_eq!(pong.as_dictionary().unwrap()["Command"].as_string(), Some("Pong"));
        assert_eq!(pong.as_dictionary().unwrap()["Session"].as_unsigned_integer(), Some(42));
    }

    #[test]
    fn rejects_malformed_frame_lengths() {
        let (mut client, mut phone) = pair();
        phone.write_all(&0u32.to_le_bytes()).unwrap();
        assert!(client.receive_frame().is_err());
    }

    #[test]
    fn check_allowed_rejects_uncompatible_modes() {
        let keys = [
            "ManualSync", "EducationModeEnabled", "AppRemovalAllowed", "AutoSync",
            "PurgeAllowed", "DataProtected", "AppInstallationAllowed", "SupportsFavorites",
        ];
        let make = |manual: bool, data_protected: bool, education: bool, disabled: &[&str]| -> Value {
            let mut d = Dictionary::new();
            for key in keys {
                let value = match key {
                    "ManualSync" => manual,
                    "DataProtected" => data_protected,
                    "EducationModeEnabled" => education,
                    _ => false,
                };
                d.insert((*key).into(), value.into());
            }
            d.insert("DisabledAssetTypes".into(), Value::Array(disabled.iter().map(|s| (*s).into()).collect()));
            Value::Dictionary(d)
        };
        assert!(check_allowed(make(true, false, false, &[]).as_dictionary().unwrap()).is_ok());
        assert!(check_allowed(make(false, false, false, &[]).as_dictionary().unwrap()).is_err());
        assert!(check_allowed(make(true, true, false, &[]).as_dictionary().unwrap()).is_err());
        assert!(check_allowed(make(true, false, false, &["Music"]).as_dictionary().unwrap()).is_err());
    }
}
