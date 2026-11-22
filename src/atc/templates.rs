// Adapted from fbiba/rustunes, crates/music-protocol/src/protocol/templates.rs
// (MIT). These are 16-uppercase-hex library identities and the observed
// compatibility advertisements; they are not a general host emulator.
use anyhow::{Context, Result, ensure};
use plist::Value;

use super::signing as grappa;

pub const QUALIFIED_VOICE_MEMO_ANCHOR: u32 = 1;

pub struct Templates {
    pub request: Value,
    pub finished: Value,
}

fn dict<const N: usize>(entries: [(&str, Value); N]) -> Value {
    Value::Dictionary(
        entries
            .into_iter()
            .map(|(key, value)| (key.to_owned(), value))
            .collect(),
    )
}

fn strings(entries: &[&str]) -> Value {
    Value::Array(entries.iter().map(|value| (*value).into()).collect())
}

pub fn build(library_id: &str, host_name: &str, media_anchor: u32) -> Result<Templates> {
    ensure!(
        !host_name.trim().is_empty()
            && host_name.len() <= 1024
            && !host_name.chars().any(char::is_control),
        "host name must contain 1..=1024 bytes of non-control text"
    );
    ensure!(library_id.len() == 16 && library_id.bytes().all(|b| b.is_ascii_hexdigit()), "invalid library identity");
    let voice_memo_anchor = QUALIFIED_VOICE_MEMO_ANCHOR;
    let next = media_anchor.checked_add(1).context("Media anchor has no next revision")?;
    let anchors = dict([
        ("Media", media_anchor.to_string().into()),
        ("VoiceMemo", voice_memo_anchor.to_string().into()),
    ]);
    let next_anchors = dict([
        ("Media", next.to_string().into()),
        ("VoiceMemo", voice_memo_anchor.to_string().into()),
    ]);
    let host = dict([
        ("Grappa", Value::Data(grappa::HOST_REQUEST.to_vec())),
        ("Version", "13.2.4.123".into()),
        ("LibraryID", library_id.into()),
        ("SyncHostName", host_name.into()),
        ("SyncedDataclasses", strings(&["Media"])),
        ("WindowsOSVersion", "10.0".into()),
        ("Type", "iTunes".into()),
        ("Wakeable", 0u64.into()),
        ("SyncedAssetTypes", strings(&["Music"])),
    ]);
    let request = dict([
        ("Session", 2u64.into()),
        ("Command", "RequestingSync".into()),
        (
            "Params",
            dict([
                ("HostInfo", host),
                ("DataclassAnchors", anchors),
                ("Dataclasses", strings(&["Media", "Book", "Keybag"])),
            ]),
        ),
    ]);
    let finished = dict([
        ("Session", 2u64.into()),
        ("Command", "FinishedSyncingMetadata".into()),
        (
            "Params",
            dict([
                ("DataclassAnchors", next_anchors),
                (
                    "SyncTypes",
                    dict([("Media", 1u64.into()), ("Book", 0u64.into()), ("Keybag", 1u64.into())]),
                ),
            ]),
        ),
    ]);
    Ok(Templates { request, finished })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn request_and_finished_have_expected_shape() {
        let templates = build("0123456789ABCDEF", "test-host", 7).unwrap();
        let root = templates.request.as_dictionary().unwrap();
        assert_eq!(root["Command"].as_string(), Some("RequestingSync"));
        assert_eq!(root["Session"].as_unsigned_integer(), Some(2));
        let params = root["Params"].as_dictionary().unwrap();
        assert_eq!(params["DataclassAnchors"].as_dictionary().unwrap()["Media"].as_string(), Some("7"));
        let host = params["HostInfo"].as_dictionary().unwrap();
        assert_eq!(host["LibraryID"].as_string(), Some("0123456789ABCDEF"));
        assert_eq!(host["Grappa"].as_data().unwrap(), grappa::HOST_REQUEST);
        let finished = templates.finished.as_dictionary().unwrap();
        assert_eq!(finished["Command"].as_string(), Some("FinishedSyncingMetadata"));
        let params = finished["Params"].as_dictionary().unwrap();
        assert_eq!(params["DataclassAnchors"].as_dictionary().unwrap()["Media"].as_string(), Some("8"));
        assert_eq!(params["SyncTypes"].as_dictionary().unwrap()["Media"].as_unsigned_integer(), Some(1));
    }

    #[test]
    fn rejects_invalid_identity_and_control_characters() {
        assert!(build("bad", "host", 1).is_err());
        assert!(build("0123456789ABCDEF", "host\nname", 1).is_err());
        assert!(build("0123456789ABCDEF", "", 1).is_err());
    }
}
