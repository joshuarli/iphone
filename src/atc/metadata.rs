// Adapted from fbiba/rustunes, crates/music-protocol/src/protocol/{alac,mpeg,
// batch,operations}.rs and catalogue/mutation.rs (MIT). Only the operations
// this tool issues are retained: insert_track, delete_track, update_track.
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, ensure};
use plist::{Dictionary, Value};

pub const MAX_OPERATIONS: usize = 500;
pub const MAX_OPERATION_BYTES: usize = 4 * 1024 * 1024;

#[derive(Clone, Copy, Debug)]
pub struct CatalogIdentity {
    pub database_pid: u64,
    pub primary_container_pid: u64,
    pub media_anchor: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WireFormat {
    pub audio_format: u64,
    pub kind: &'static str,
    pub extension: &'static str,
    pub lossless: bool,
}

impl WireFormat {
    pub const MP3: Self = Self { audio_format: 301, kind: "MPEG audio file", extension: "mp3", lossless: false };
    pub const AAC: Self = Self { audio_format: 502, kind: "AAC audio file", extension: "m4a", lossless: false };
    pub const ALAC: Self = Self { audio_format: 601, kind: "Apple Lossless audio file", extension: "m4a", lossless: true };
    pub const FLAC: Self = Self { audio_format: 602, kind: "FLAC audio file", extension: "flac", lossless: true };
    pub const WAV: Self = Self { audio_format: 701, kind: "WAV audio file", extension: "wav", lossless: true };
    pub const AIFF: Self = Self { audio_format: 701, kind: "AIFF audio file", extension: "aif", lossless: true };
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Gapless {
    pub delay: u64,
    pub drain: u64,
    pub heuristic: u32,
    pub resynch: u64,
}

#[derive(Clone, Debug)]
pub struct TrackWire<'a> {
    pub track_pid: u64,
    pub album_pid: u64,
    pub artist_pid: u64,
    pub title: &'a str,
    pub sort_title: &'a str,
    pub artist: &'a str,
    pub sort_artist: &'a str,
    pub album: &'a str,
    pub sort_album: &'a str,
    pub album_artist: Option<&'a str>,
    pub sort_album_artist: Option<&'a str>,
    pub genre: Option<&'a str>,
    pub composer: Option<&'a str>,
    pub copyright: Option<&'a str>,
    pub comment: Option<&'a str>,
    pub compilation: bool,
    pub year: Option<u32>,
    pub track: Option<u32>,
    pub track_total: Option<u32>,
    pub disc: Option<u32>,
    pub disc_total: Option<u32>,
    pub sample_rate: u32,
    pub channels: u8,
    pub bit_depth: u8,
    pub bit_rate_kbps: u32,
    pub duration_ms: u64,
    pub samples: u64,
    pub format: WireFormat,
    pub gapless: Option<Gapless>,
    pub artwork_checksum: u32,
    pub artwork_cache_id: Option<u32>,
    pub file_size: u64,
}

fn dict<const N: usize>(entries: [(&str, Value); N]) -> Value {
    Value::Dictionary(
        entries
            .into_iter()
            .map(|(key, value)| (key.to_owned(), value))
            .collect(),
    )
}

fn text(value: &str, field: &str) -> Result<Value> {
    ensure!(
        !value.is_empty() && value.len() <= 4096 && !value.chars().any(char::is_control),
        "invalid {field} in source metadata"
    );
    Ok(value.into())
}

fn optional_text(value: Option<&str>, field: &str) -> Result<Option<Value>> {
    value.map(|v| text(v, field)).transpose()
}

fn db_update(identity: CatalogIdentity) -> Value {
    dict([
        ("operation", "update_db_info".into()),
        ("pid", (identity.database_pid as i64).into()),
        (
            "db_info",
            dict([("primary_container_pid", (identity.primary_container_pid as i64).into())]),
        ),
    ])
}

fn envelope(identity: CatalogIdentity, timestamp: SystemTime, operations: Vec<Value>) -> Result<Vec<u8>> {
    ensure!(
        identity.database_pid != 0 && identity.primary_container_pid != 0,
        "missing current catalog identity"
    );
    ensure!(!operations.is_empty() && operations.len() <= MAX_OPERATIONS, "operation count out of range");
    let envelope = dict([
        ("revision", (identity.media_anchor.checked_add(1).context("Media anchor exhausted")?).into()),
        ("operations", Value::Array(operations)),
        ("timestamp", Value::Date(timestamp.into())),
    ]);
    let mut bytes = Vec::new();
    envelope.to_writer_binary(&mut bytes).context("serializing ATC operation")?;
    ensure!(bytes.len() <= MAX_OPERATION_BYTES, "operation exceeds the 4 MiB bound");
    Ok(bytes)
}

fn insert_operation(track: &TrackWire<'_>) -> Result<Value> {
    ensure!(
        track.track_pid != 0
            && track.album_pid != 0
            && track.artist_pid != 0
            && track.track_pid != track.album_pid
            && track.track_pid != track.artist_pid
            && track.album_pid != track.artist_pid,
        "proposed track identity is invalid"
    );
    ensure!(
        track.sample_rate > 0 && (1..=2).contains(&track.channels) && track.duration_ms > 0 && track.samples > 0,
        "invalid audio facts"
    );
    ensure!(track.format.audio_format != 0 && track.file_size > 0, "invalid audio format or size");

    let mut item = Dictionary::new();
    for (key, value) in [
        ("album_pid", (track.album_pid as i64).into()),
        ("artist_pid", (track.artist_pid as i64).into()),
        ("title", text(track.title, "title")?),
        ("sort_name", text(track.sort_title, "sort title")?),
        ("artist", text(track.artist, "artist")?),
        ("sort_artist", text(track.sort_artist, "sort artist")?),
        ("album", text(track.album, "album")?),
        ("sort_album", text(track.sort_album, "sort album")?),
        ("is_song", true.into()),
        ("remember_bookmark", false.into()),
        ("total_time_ms", track.duration_ms.into()),
        ("artwork_checksum", (track.artwork_checksum as u64).into()),
    ] {
        item.insert(key.into(), value);
    }
    if let Some(value) = optional_text(track.album_artist, "album artist")? {
        item.insert("album_artist".into(), value);
        item.insert("sort_album_artist".into(), optional_text(track.sort_album_artist, "sort album artist")?.unwrap_or_else(|| track.album_artist.unwrap().into()));
    }
    if let Some(value) = optional_text(track.genre, "genre")? {
        item.insert("genre".into(), value);
    }
    if let Some(composer) = track.composer {
        item.insert("composer".into(), text(composer, "composer")?);
        item.insert("sort_composer".into(), text(composer, "sort composer")?);
    }
    if let Some(value) = optional_text(track.copyright, "copyright")? {
        item.insert("copyright".into(), value);
    }
    if let Some(value) = optional_text(track.comment, "comment")? {
        item.insert("comment".into(), value);
    }
    if track.compilation {
        ensure!(track.album_artist.is_some(), "compilation requires an explicit album artist");
        item.insert("is_compilation".into(), true.into());
    }
    if let Some(cache_id) = track.artwork_cache_id {
        ensure!(cache_id >= 100, "artwork cache ID is reserved");
        item.insert("artwork_cache_id".into(), (cache_id as u64).into());
    }
    for (name, number) in [
        ("year", track.year),
        ("track_number", track.track),
        ("track_count", track.track_total),
        ("disc_number", track.disc),
        ("disc_count", track.disc_total),
    ] {
        if let Some(number) = number {
            ensure!(number > 0, "zero metadata numbering");
            item.insert(name.into(), (number as u64).into());
        }
    }
    if let (Some(number), Some(total)) = (track.track, track.track_total) {
        ensure!(number <= total, "track number exceeds total");
    }
    if let (Some(number), Some(total)) = (track.disc, track.disc_total) {
        ensure!(number <= total, "disc number exceeds total");
    }

    let mut av = Dictionary::new();
    for (key, value) in [
        ("audio_format", track.format.audio_format.into()),
        ("bit_rate", (track.bit_rate_kbps as u64).into()),
        ("duration", track.samples.into()),
        ("sample_rate", Value::Real(f64::from(track.sample_rate))),
        ("channels", (u64::from(track.channels)).into()),
    ] {
        av.insert(key.into(), value);
    }
    if track.format.lossless {
        let pcm_rate = u64::from(track.sample_rate)
            * u64::from(track.bit_depth)
            * u64::from(track.channels);
        av.insert("bit_rate".into(), ((pcm_rate + 500) / 1000).into());
    }
    let gapless = track.gapless.unwrap_or(Gapless { heuristic: 0, ..Gapless::default() });
    for (key, value) in [
        ("gapless_encoding_delay", gapless.delay.into()),
        ("gapless_encoding_drain", gapless.drain.into()),
        ("gapless_heuristic_info", (gapless.heuristic as u64).into()),
        ("gapless_last_frame_resynch", gapless.resynch.into()),
    ] {
        av.insert(key.into(), value);
    }

    let stats = dict([
        ("play_count_recent", 0u64.into()),
        ("play_count_user", 0u64.into()),
        ("skip_count_recent", 0u64.into()),
        ("skip_count_user", 0u64.into()),
        ("has_been_played", false.into()),
    ]);
    Ok(dict([
        ("operation", "insert_track".into()),
        ("pid", (track.track_pid as i64).into()),
        ("item", Value::Dictionary(item)),
        ("avformat_info", Value::Dictionary(av)),
        ("location", dict([("kind", track.format.kind.into())])),
        ("item_stats", stats),
    ]))
}

pub fn insert(identity: CatalogIdentity, track: &TrackWire<'_>, timestamp: SystemTime) -> Result<Vec<u8>> {
    envelope(identity, timestamp, vec![db_update(identity), insert_operation(track)?])
}

/// One session's whole metadata delta: update_db_info, then deletions,
/// projection repairs and insertions, in the order Apple's host writes them.
pub fn session(
    identity: CatalogIdentity,
    timestamp: SystemTime,
    deletes: &[u64],
    repairs: &[(u64, TrackWire<'_>)],
    inserts: &[TrackWire<'_>],
) -> Result<Vec<u8>> {
    let mut operations = vec![db_update(identity)];
    let mut seen = std::collections::BTreeSet::new();
    for id in deletes {
        ensure!(*id != 0 && seen.insert(*id), "invalid or duplicate delete target {id}");
        operations.push(dict([("operation", "delete_track".into()), ("pid", (*id as i64).into())]));
    }
    for (id, track) in repairs {
        ensure!(*id != 0 && seen.insert(*id), "invalid or duplicate update target {id}");
        operations.push(update_projection_operation(*id, track)?);
    }
    for track in inserts {
        ensure!(seen.insert(track.track_pid), "duplicate insert target {}", track.track_pid);
        operations.push(insert_operation(track)?);
    }
    envelope(identity, timestamp, operations)
}

pub fn delete_many(identity: CatalogIdentity, sync_ids: &[u64], timestamp: SystemTime) -> Result<Vec<u8>> {
    let mut seen = std::collections::BTreeSet::new();
    let mut operations = vec![db_update(identity)];
    for id in sync_ids {
        ensure!(*id != 0 && seen.insert(*id), "invalid or duplicate delete target {id}");
        operations.push(dict([("operation", "delete_track".into()), ("pid", (*id as i64).into())]));
    }
    envelope(identity, timestamp, operations)
}

/// The one no-track session that establishes a genuinely new library.
/// Adapted from rustunes catalogue/mutation.rs (MIT).
pub fn first_session(database_pid: u64, playlist_pid: u64, device_name: &str, timestamp: SystemTime) -> Result<Vec<u8>> {
    ensure!(
        database_pid != 0 && playlist_pid != 0 && database_pid != playlist_pid,
        "first-session PIDs must be nonzero and distinct"
    );
    ensure!(
        !device_name.trim().is_empty() && device_name.len() <= 255 && !device_name.chars().any(char::is_control),
        "device name must be 1..=255 bytes of non-control text"
    );
    let seconds = timestamp.duration_since(UNIX_EPOCH)?.as_secs();
    let created = Value::Date((UNIX_EPOCH + std::time::Duration::from_secs(seconds)).into());
    let mut container = Dictionary::new();
    container.insert("date_created".into(), created.clone());
    container.insert("date_modified".into(), created);
    container.insert("is_hidden".into(), true.into());
    container.insert("name".into(), device_name.into());
    let container_ui = dict([
        ("album_field_order", 0u64.into()),
        ("has_been_shuffled", false.into()),
        ("is_reversed", false.into()),
        ("play_order", 1u64.into()),
        ("repeat_mode", 0u64.into()),
        ("shuffle_items", false.into()),
    ]);
    let playlist = dict([
        ("container", Value::Dictionary(container)),
        ("container_ui", container_ui),
        ("item_to_container", Value::Array(Vec::new())),
        ("operation", "insert_playlist".into()),
        ("pid", (playlist_pid as i64).into()),
    ]);
    let identity = CatalogIdentity { database_pid, primary_container_pid: playlist_pid, media_anchor: 0 };
    envelope(identity, timestamp, vec![db_update(identity), playlist])
}

fn update_projection_operation(sync_id: u64, track: &TrackWire<'_>) -> Result<Value> {
    ensure!(sync_id != 0, "invalid update target");
    let insert = insert_operation(track)?;
    let fields = insert.into_dictionary().context("insert operation is not a dictionary")?;
    let item = fields.get("item").cloned().context("insert operation has no item")?;
    Ok(dict([
        ("operation", "update_track".into()),
        ("pid", (sync_id as i64).into()),
        ("item", item),
    ]))
}

pub fn update_projection(
    identity: CatalogIdentity,
    sync_id: u64,
    track: &TrackWire<'_>,
    timestamp: SystemTime,
) -> Result<Vec<u8>> {
    envelope(
        identity,
        timestamp,
        vec![db_update(identity), update_projection_operation(sync_id, track)?],
    )
}

/// Apple writes one session per sync and splits only at 500 operations.
/// This joins already-serialized single shells without rewriting their bytes.
pub fn join(singles: &[Vec<u8>]) -> Result<Vec<u8>> {
    ensure!(!singles.is_empty(), "no operations to join");
    let mut header: Option<(Value, Value)> = None;
    let mut operations = Vec::new();
    for bytes in singles {
        let value: Value = plist::from_bytes(bytes).context("decoding operation envelope")?;
        let root = value.into_dictionary().context("operation envelope is not a dictionary")?;
        let revision = root.get("revision").context("operation has no revision")?;
        let timestamp = root.get("timestamp").context("operation has no timestamp")?;
        let ops = root.get("operations").and_then(Value::as_array).context("operation has no operations")?;
        ensure!(ops.len() == 2, "expected one database update and one track operation");
        ensure!(
            ops[0].as_dictionary().and_then(|d| d.get("operation")).and_then(Value::as_string) == Some("update_db_info"),
            "operation does not start with update_db_info"
        );
        match &header {
            None => {
                header = Some((revision.clone(), timestamp.clone()));
                operations.push(ops[0].clone());
            }
            Some((r, t)) => ensure!(r == revision && t == timestamp, "operations disagree on revision or timestamp"),
        }
        operations.push(ops[1].clone());
    }
    let (revision, timestamp) = header.unwrap();
    ensure!(operations.len() <= MAX_OPERATIONS, "one operation file may hold at most 500 operations");
    let envelope = dict([
        ("revision", revision),
        ("operations", Value::Array(operations)),
        ("timestamp", timestamp),
    ]);
    let mut out = Vec::new();
    envelope.to_writer_binary(&mut out)?;
    ensure!(out.len() <= MAX_OPERATION_BYTES, "operation exceeds the 4 MiB bound");
    Ok(out)
}

/// Used by tests and by the state layer to compare envelopes.
pub fn timestamp_from_secs(secs: u64) -> SystemTime {
    UNIX_EPOCH + std::time::Duration::from_secs(secs)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn identity() -> CatalogIdentity {
        CatalogIdentity { database_pid: 42, primary_container_pid: 7, media_anchor: 4 }
    }

    fn track() -> TrackWire<'static> {
        TrackWire {
            track_pid: 100, album_pid: 200, artist_pid: 300,
            title: "Title", sort_title: "Title", artist: "Artist", sort_artist: "Artist",
            album: "Album", sort_album: "Album", album_artist: None, sort_album_artist: None,
            genre: Some("Rock"), composer: None, copyright: None, comment: None,
            compilation: false, year: Some(2020), track: Some(1), track_total: Some(10),
            disc: None, disc_total: None, sample_rate: 44100, channels: 2, bit_depth: 16,
            bit_rate_kbps: 128, duration_ms: 120000, samples: 5_292_000,
            format: WireFormat::MP3, gapless: None, artwork_checksum: 0, artwork_cache_id: None,
            file_size: 1_920_000,
        }
    }

    #[test]
    fn projection_repair_updates_the_whole_item_without_resetting_stats() {
        let bytes = update_projection(identity(), 77, &track(), timestamp_from_secs(1)).unwrap();
        let root = plist::Value::from_reader(std::io::Cursor::new(&bytes)).unwrap();
        let operations = root.as_dictionary().unwrap()["operations"].as_array().unwrap();
        assert_eq!(operations.len(), 2);
        let update = operations[1].as_dictionary().unwrap();
        assert_eq!(update["operation"].as_string(), Some("update_track"));
        assert_eq!(update["pid"].as_signed_integer(), Some(77));
        let item = update["item"].as_dictionary().unwrap();
        for key in ["title", "artist", "album", "sort_name", "sort_artist", "sort_album", "genre", "artwork_checksum"] {
            assert!(item.contains_key(key), "repair dropped {key}");
        }
        assert!(!update.contains_key("item_stats"));
        assert!(!update.contains_key("avformat_info"));
    }

    #[test]
    fn insert_shape_matches_native_envelope() {
        let bytes = insert(identity(), &track(), timestamp_from_secs(1_600_000_000)).unwrap();
        assert!(bytes.starts_with(b"bplist00"));
        let value: Value = plist::from_bytes(&bytes).unwrap();
        let root = value.as_dictionary().unwrap();
        assert_eq!(root["revision"].as_unsigned_integer(), Some(5));
        let operations = root["operations"].as_array().unwrap();
        assert_eq!(operations.len(), 2);
        assert_eq!(operations[0].as_dictionary().unwrap()["operation"].as_string(), Some("update_db_info"));
        assert_eq!(operations[0].as_dictionary().unwrap()["pid"].as_signed_integer(), Some(42));
        assert_eq!(
            operations[0].as_dictionary().unwrap()["db_info"].as_dictionary().unwrap()["primary_container_pid"].as_signed_integer(),
            Some(7)
        );
        let own = operations[1].as_dictionary().unwrap();
        assert_eq!(own["operation"].as_string(), Some("insert_track"));
        assert_eq!(own["pid"].as_signed_integer(), Some(100));
        let item = own["item"].as_dictionary().unwrap();
        assert_eq!(item["title"].as_string(), Some("Title"));
        assert_eq!(item["album_pid"].as_signed_integer(), Some(200));
        assert_eq!(item["artwork_checksum"].as_unsigned_integer(), Some(0));
        assert_eq!(own["location"].as_dictionary().unwrap()["kind"].as_string(), Some("MPEG audio file"));
        assert_eq!(own["avformat_info"].as_dictionary().unwrap()["audio_format"].as_unsigned_integer(), Some(301));
    }

    #[test]
    fn delete_uses_signed_native_operation() {
        let bytes = delete_many(identity(), &[9, 10], timestamp_from_secs(1)).unwrap();
        let value: Value = plist::from_bytes(&bytes).unwrap();
        let operations = value.as_dictionary().unwrap()["operations"].as_array().unwrap();
        assert_eq!(operations.len(), 3);
        assert_eq!(operations[1].as_dictionary().unwrap()["operation"].as_string(), Some("delete_track"));
        assert_eq!(operations[1].as_dictionary().unwrap()["pid"].as_signed_integer(), Some(9));
        assert!(delete_many(identity(), &[0], timestamp_from_secs(1)).is_err());
        assert!(delete_many(identity(), &[3, 3], timestamp_from_secs(1)).is_err());
    }

    #[test]
    fn join_rejects_mixed_revisions() {
        let first = insert(identity(), &track(), timestamp_from_secs(1)).unwrap();
        let second = insert(
            CatalogIdentity { media_anchor: 99, ..identity() },
            &track(),
            timestamp_from_secs(1),
        ).unwrap();
        assert!(join(&[first.clone(), second]).is_err());
        assert_eq!(join(&[first.clone(), first.clone()]).unwrap().len() > first.len(), true);
    }
}
