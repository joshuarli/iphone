// Reads a bounded, stable copy of MediaLibrary.sqlitedb (plus its WAL) and
// the library identity from iTunesPrefs. Adapted from the query surface of
// fbiba/rustunes crates/music-protocol/src/catalogue/{sqlite,identity}.rs (MIT).
use std::{
    collections::BTreeSet,
    fs,
    os::unix::fs::{DirBuilderExt, PermissionsExt},
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, bail, ensure};
use rusqlite::{Connection, OpenFlags, OptionalExtension};

use crate::device::afc::Afc;

const DB: &str = "iTunes_Control/iTunes/MediaLibrary.sqlitedb";
const PREFS: &str = "iTunes_Control/iTunes/iTunesPrefs";
const PREFS_BYTES: usize = 1232;
const MAX_DB: usize = 64 * 1024 * 1024;
const MAX_WAL: usize = 256 * 1024 * 1024;
const USER_VERSION_FLOOR: u32 = 2_350_000;
const USER_VERSION_CEILING: u32 = 2_410_000;
const MAX_ROWS: usize = 500_000;

#[derive(Clone, Debug)]
pub struct LibraryIdentity {
    pub catalog_id: u64,
    pub user_id: u64,
    pub library_id: String,
}

pub fn parse_prefs(input: &[u8]) -> Result<LibraryIdentity> {
    ensure!(input.len() <= 1024 * 1024, "copied preferences exceed the 1 MiB input limit");
    let owned = if input.starts_with(b"frpd") {
        input.to_vec()
    } else {
        let value: plist::Value = plist::from_bytes(input).context("preferences are not frpd or a plist")?;
        value.as_dictionary()
            .and_then(|d| d.get("iPodPrefs"))
            .and_then(plist::Value::as_data)
            .context("preference plist has no iPodPrefs data")?
            .to_vec()
    };
    let raw = owned.as_slice();
    ensure!(raw.len() == PREFS_BYTES, "raw preferences must contain exactly 1232 bytes");
    ensure!(&raw[..4] == b"frpd", "raw preference magic is invalid");
    ensure!(
        u16::from_le_bytes([raw[4], raw[5]]) == 1 && u16::from_le_bytes([raw[6], raw[7]]) == 25,
        "raw preference version must be 1.25"
    );
    ensure!(raw[8] == 1, "raw preferences are not configured");
    let catalog_id = u64::from_le_bytes(raw[12..20].try_into()?);
    let user_id = u64::from_le_bytes(raw[20..28].try_into()?);
    ensure!(catalog_id != 0 && user_id != 0, "library identity components must be nonzero");
    let library_id = catalog_id ^ user_id;
    ensure!(library_id != 0, "derived library identity must be nonzero");
    Ok(LibraryIdentity { catalog_id, user_id, library_id: format!("{library_id:016X}") })
}

/// Build a 1232-byte frpd identity for a genuinely new library. Kept here so
/// initialization uses one representation for both writing and parsing.
pub fn new_identity(catalog_id: u64, user_id: u64) -> Result<(Vec<u8>, LibraryIdentity)> {
    ensure!(catalog_id != 0 && user_id != 0, "generated identity components must be nonzero");
    let mut raw = vec![0u8; PREFS_BYTES];
    raw[..4].copy_from_slice(b"frpd");
    raw[4..6].copy_from_slice(&1u16.to_le_bytes());
    raw[6..8].copy_from_slice(&25u16.to_le_bytes());
    raw[8] = 1;
    raw[12..20].copy_from_slice(&catalog_id.to_le_bytes());
    raw[20..28].copy_from_slice(&user_id.to_le_bytes());
    raw[0x60..0x68].copy_from_slice(&catalog_id.to_le_bytes());
    let identity = parse_prefs(&raw)?;
    Ok((raw, identity))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Track {
    pub sync_id: u64,
    pub path: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub album_artist: String,
    pub album_sync_id: u64,
    pub artist_sync_id: u64,
    pub sort_title: String,
    pub sort_artist: String,
    pub sort_album: String,
    pub sort_album_artist: String,
    pub genre: Option<String>,
    pub composer: Option<String>,
    pub comment: Option<String>,
    pub compilation: bool,
    pub year: u32,
    pub track_number: u32,
    pub track_count: u32,
    pub disc_number: u32,
    pub disc_count: u32,
    pub duration_ms: u64,
    pub file_size: u64,
}

#[derive(Clone, Debug)]
pub struct OutOfScope {
    pub sync_id: u64,
    pub reason: &'static str,
}

#[derive(Clone, Debug)]
pub struct LibraryState {
    pub db_info_rows: usize,
    pub synced_items: usize,
    pub synced_containers: usize,
}

impl LibraryState {
    pub fn is_uninitialized(&self) -> bool {
        self.db_info_rows == 0 && self.synced_items == 0 && self.synced_containers == 0
    }
}

#[derive(Clone, Debug)]
pub struct Snapshot {
    pub identity: LibraryIdentity,
    pub database_pid: u64,
    pub primary_container_pid: u64,
    pub media_anchor: u32,
    pub tracks: Vec<Track>,
    pub out_of_scope: Vec<OutOfScope>,
    pub state: LibraryState,
}

pub struct Capture {
    scratch: PathBuf,
}

impl Capture {
    pub fn scratch_path(&self) -> &Path {
        &self.scratch
    }
}

impl Drop for Capture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.scratch);
    }
}

pub struct Catalogue;

impl Catalogue {
    /// Read-only observation. Nothing is written to the device.
    pub fn capture(afc: &mut Afc, scratch_root: &Path) -> Result<(Capture, Snapshot)> {
        ensure!(afc.exists(DB)?, "the phone has no MediaLibrary.sqlitedb; an unreadable catalogue is not an empty library");
        let identity = if afc.exists(PREFS)? {
            parse_prefs(&afc.read_file(PREFS, PREFS_BYTES)?)?
        } else {
            LibraryIdentity { catalog_id: 0, user_id: 0, library_id: "0000000000000000".into() }
        };

        let mut nonce = [0u8; 16];
        use std::io::Read;
        let mut random = fs::File::open("/dev/random")?;
        random.read_exact(&mut nonce)?;
        let name = format!("library-{:016x}", u64::from_le_bytes(nonce[..8].try_into()?));
        let scratch = scratch_root.join(name);
        let mut builder = fs::DirBuilder::new();
        builder.mode(0o700);
        builder.create(&scratch)?;
        let capture = Capture { scratch: scratch.clone() };

        let source = |suffix: &str| format!("{DB}{suffix}");
        for (suffix, limit) in [("", MAX_DB), ("-wal", MAX_WAL), ("-shm", 64 * 1024 * 1024)] {
            let path = source(suffix);
            if afc.exists(&path)? {
                let bytes = afc.read_file(&path, limit)?;
                let destination = scratch.join(Path::new(&path).file_name().context("db file name")?);
                fs::write(&destination, bytes)?;
                fs::set_permissions(&destination, fs::Permissions::from_mode(0o600))?;
            }
        }
        let db_path = scratch.join("MediaLibrary.sqlitedb");
        let connection = Connection::open_with_flags(&db_path, OpenFlags::SQLITE_OPEN_READ_ONLY)
            .context("opening the copied MediaLibrary database")?;
        let user_version: u32 = connection.query_row("PRAGMA user_version", [], |row| row.get(0))?;
        ensure!(
            (USER_VERSION_FLOOR..=USER_VERSION_CEILING).contains(&user_version),
            "MediaLibrary user_version {user_version} is outside the tested range {USER_VERSION_FLOOR}..={USER_VERSION_CEILING}; refusing to guess its schema"
        );
        let snapshot = Self::read(&connection, identity)?;
        Ok((capture, snapshot))
    }

    fn read(connection: &Connection, identity: LibraryIdentity) -> Result<Snapshot> {
        let (database_pid, primary_container_pid) = connection
            .query_row("SELECT db_pid,primary_container_pid FROM db_info LIMIT 1", [], |row| {
                Ok((row.get::<_, i64>(0)?, row.get::<_, i64>(1)?))
            })
            .optional()?
            .unwrap_or((0, 0));
        ensure!(database_pid >= 0 && primary_container_pid >= 0, "negative catalog identity");
        let media_anchor: String = connection
            .query_row(
                "SELECT value FROM _MLDatabaseProperties WHERE key='MLSyncClientSyncAnchor'",
                [],
                |row| row.get(0),
            )
            .optional()?
            .unwrap_or_else(|| "0".to_owned());
        let media_anchor: u32 = media_anchor.parse().context("invalid persisted Media anchor")?;

        let mut tracks = Vec::new();
        let mut out_of_scope = Vec::new();
        let mut sql = connection.prepare(
            "SELECT s.sync_id,e.title,ia.item_artist,al.album,ar.album_artist,e.sort_title,ia.sort_item_artist,al.sort_album,ar.sort_album_artist,g.genre,c.composer,e.comment,i.is_compilation,i.track_number,e.track_count,i.disc_number,e.disc_count,e.year,e.total_time_ms,e.file_size,b.path,e.location,st.is_placeholder,st.has_non_purgeable_asset,al.sync_id,ar.sync_id FROM item i JOIN item_store s USING(item_pid) JOIN item_extra e USING(item_pid) JOIN item_state st USING(item_pid) JOIN item_artist ia USING(item_artist_pid) LEFT JOIN album al USING(album_pid) LEFT JOIN album_artist ar USING(album_artist_pid) LEFT JOIN genre g USING(genre_id) LEFT JOIN composer c USING(composer_pid) LEFT JOIN base_location b USING(base_location_id) WHERE i.media_type=8 AND i.remote_location_id=0 ORDER BY s.sync_id",
        )?;
        let rows = sql.query_map([], |row| {
            let media_type_ok: i64 = row.get(0)?;
            let sync_id = media_type_ok as u64;
            let title: String = row.get(1)?;
            let artist: String = row.get(2)?;
            let album: String = row.get(3).unwrap_or_default();
            let album_artist: String = row.get(4).unwrap_or_default();
            let sort_title: String = row.get(5).unwrap_or_else(|_| title.clone());
            let sort_artist: String = row.get(6).unwrap_or_else(|_| artist.clone());
            let sort_album: String = row.get(7).unwrap_or_else(|_| album.clone());
            let sort_album_artist: String = row.get(8).unwrap_or_else(|_| album_artist.clone());
            let genre: Option<String> = row.get(9).ok();
            let composer: Option<String> = row.get(10).ok();
            let comment: Option<String> = row.get(11).ok();
            let compilation: i64 = row.get(12).unwrap_or(0);
            let track_number: i64 = row.get(13).unwrap_or(0);
            let track_count: i64 = row.get(14).unwrap_or(0);
            let disc_number: i64 = row.get(15).unwrap_or(0);
            let disc_count: i64 = row.get(16).unwrap_or(0);
            let year: i64 = row.get(17).unwrap_or(0);
            let duration: f64 = row.get(18)?;
            let file_size: i64 = row.get(19)?;
            let base: Option<String> = row.get(20).ok();
            let leaf: String = row.get(21).unwrap_or_default();
            let placeholder: i64 = row.get(22).unwrap_or(0);
            let non_purgeable: i64 = row.get(23).unwrap_or(0);
            let album_sync_id: i64 = row.get(24).unwrap_or(0);
            let artist_sync_id: i64 = row.get(25).unwrap_or(0);
            Ok((sync_id, title, artist, album, album_artist, sort_title, sort_artist, sort_album,
                sort_album_artist, genre, composer, comment, compilation, track_number, track_count,
                disc_number, disc_count, year, duration, file_size, base, leaf, placeholder,
                non_purgeable, album_sync_id, artist_sync_id))
        })?;
        let mut seen = BTreeSet::new();
        for row in rows {
            let row = row?;
            ensure!(tracks.len() < MAX_ROWS, "catalog row bound exceeded");
            let (sync_id, title, artist, album, album_artist, sort_title, sort_artist, sort_album,
                sort_album_artist, genre, composer, comment, compilation, track_number, track_count,
                disc_number, disc_count, year, duration, file_size, base, leaf, placeholder,
                non_purgeable, album_sync_id, artist_sync_id) = row;
            if sync_id == 0 {
                continue;
            }
            ensure!(seen.insert(sync_id), "duplicate track sync identity {sync_id}");
            let path = match classify_row(sync_id, base.as_deref(), &leaf, placeholder != 0, non_purgeable != 0)? {
                RowScope::Local(path) => path,
                RowScope::OutOfScope(reason) => {
                    out_of_scope.push(OutOfScope { sync_id, reason });
                    continue;
                }
            };
            ensure!(file_size >= 0 && duration >= 0.0, "negative catalog size or duration");
            tracks.push(Track {
                sync_id,
                path,
                title,
                artist,
                album,
                album_artist,
                album_sync_id: album_sync_id.max(0) as u64,
                artist_sync_id: artist_sync_id.max(0) as u64,
                sort_title: if sort_title.is_empty() { String::new() } else { sort_title },
                sort_artist,
                sort_album,
                genre: filter_text(genre),
                composer: filter_text(composer),
                comment: filter_text(comment),
                compilation: compilation != 0,
                year: year.max(0) as u32,
                track_number: track_number.max(0) as u32,
                track_count: track_count.max(0) as u32,
                disc_number: disc_number.max(0) as u32,
                disc_count: disc_count.max(0) as u32,
                duration_ms: duration.round() as u64,
                file_size: file_size as u64,
                sort_album_artist,
            });
        }

        let count = |sql: &str| -> Result<usize> {
            Ok(connection.query_row(sql, [], |row| row.get::<_, i64>(0)).unwrap_or(0) as usize)
        };
        let state = LibraryState {
            db_info_rows: count("SELECT count(*) FROM db_info")?,
            synced_items: count("SELECT count(*) FROM item_store WHERE sync_id<>0")?,
            synced_containers: count("SELECT count(*) FROM container WHERE sync_id<>0")?,
        };
        Ok(Snapshot { identity, database_pid: database_pid as u64, primary_container_pid: primary_container_pid as u64, media_anchor, tracks, out_of_scope, state })
    }
}

enum RowScope {
    Local(String),
    OutOfScope(&'static str),
}

fn classify_row(
    sync_id: u64,
    base: Option<&str>,
    leaf: &str,
    placeholder: bool,
    non_purgeable: bool,
) -> Result<RowScope> {
    let path = match base {
        Some(base) if base.starts_with("iTunes_Control/Music/") => Some(music_path(base, leaf)?),
        Some(base) if base.is_empty() && leaf.is_empty() => Some(String::new()),
        None if leaf.is_empty() => Some(String::new()),
        Some(base) if base.is_empty() => bail!("track {sync_id} has a leaf path but no base location"),
        None => bail!("track {sync_id} has a leaf path but no base location"),
        Some(_) => None,
    };
    if placeholder || non_purgeable {
        ensure!(
            path.as_deref().is_none_or(str::is_empty),
            "track {sync_id} has a local Music asset but is flagged placeholder or non-purgeable; refusing to classify it"
        );
        return Ok(RowScope::OutOfScope(if placeholder { "placeholder" } else { "non-purgeable asset" }));
    }
    match path {
        Some(path) => Ok(RowScope::Local(path)),
        None => Ok(RowScope::OutOfScope("non-local location")),
    }
}

fn filter_text(value: Option<String>) -> Option<String> {
    value.filter(|v| !v.is_empty())
}

fn music_path(base: &str, leaf: &str) -> Result<String> {
    let parts: Vec<_> = base.split('/').collect();
    ensure!(
        parts.len() == 3 && parts[0] == "iTunes_Control" && parts[1] == "Music",
        "unsupported catalog media root {base}"
    );
    let bucket = parts[2].as_bytes();
    ensure!(
        bucket.len() == 3 && bucket[0] == b'F' && bucket[1..].iter().all(u8::is_ascii_digit),
        "unsupported Music bucket {base}"
    );
    ensure!(
        !leaf.is_empty() && leaf.len() <= 255 && leaf != "." && leaf != ".."
            && leaf.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b)),
        "unsafe Music filename {leaf}"
    );
    Ok(format!("{base}/{leaf}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn prefs(catalog_id: u64, user_id: u64) -> Vec<u8> {
        new_identity(catalog_id, user_id).unwrap().0
    }

    #[test]
    fn parses_generated_identity() {
        let identity = parse_prefs(&prefs(0x1122, 0x3344)).unwrap();
        assert_eq!(identity.library_id, format!("{:016X}", 0x1122 ^ 0x3344));
        let mut broken = prefs(1, 2);
        broken[8] = 0;
        assert!(parse_prefs(&broken).is_err());
    }

    #[test]
    fn uninitialized_state_is_distinct_from_an_empty_library() {
        let fresh = LibraryState { db_info_rows: 0, synced_items: 0, synced_containers: 0 };
        assert!(fresh.is_uninitialized());
        let empty_but_initialized = LibraryState { db_info_rows: 1, synced_items: 0, synced_containers: 1 };
        assert!(!empty_but_initialized.is_uninitialized());
    }

    #[test]
    fn rejects_unsupported_media_roots() {
        assert!(music_path("iTunes_Control/Music/F39", "ABCD.m4a").is_ok());
        assert!(music_path("iTunes_Control/Other/F39", "ABCD.m4a").is_err());
        assert!(music_path("iTunes_Control/Music/F39", "../evil").is_err());
    }

    #[test]
    fn classifies_local_rows_and_excludes_cloud_rows() {
        assert!(matches!(
            classify_row(5, Some("iTunes_Control/Music/F01"), "ABCD.mp3", false, false).unwrap(),
            RowScope::Local(path) if path == "iTunes_Control/Music/F01/ABCD.mp3"
        ));
        assert!(matches!(
            classify_row(5, None, "", false, false).unwrap(),
            RowScope::Local(path) if path.is_empty()
        ));
        assert!(matches!(
            classify_row(5, Some("https://example.com/music"), "song.mp3", false, false).unwrap(),
            RowScope::OutOfScope("non-local location")
        ));
        assert!(matches!(
            classify_row(5, None, "", true, false).unwrap(),
            RowScope::OutOfScope("placeholder")
        ));
        assert!(matches!(
            classify_row(5, None, "", false, true).unwrap(),
            RowScope::OutOfScope("non-purgeable asset")
        ));
    }

    #[test]
    fn refuses_ambiguous_placeholder_with_a_local_asset() {
        assert!(classify_row(5, Some("iTunes_Control/Music/F01"), "ABCD.mp3", true, false).is_err());
        assert!(classify_row(5, Some("iTunes_Control/Music/F01"), "ABCD.mp3", false, true).is_err());
        assert!(classify_row(5, None, "song.mp3", false, false).is_err());
    }
}
