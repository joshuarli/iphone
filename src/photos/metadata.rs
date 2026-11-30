use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, bail, ensure};
use rusqlite::Connection;
use serde::Serialize;

use crate::device::afc::{Afc, CHUNK};
use super::transfer::Cancellation;

const PHOTOS_DB: &str = "/PhotoData/Photos.sqlite";
const SIDE_FILES: [&str; 2] = ["/PhotoData/Photos.sqlite-wal", "/PhotoData/Photos.sqlite-shm"];
const MAX_DATABASE: u64 = 1024 * 1024 * 1024;
static SCRATCH_SEQUENCE: AtomicU64 = AtomicU64::new(0);

pub const VERSION: u32 = 1;

#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct Index {
    pub version: u32,
    pub favorites: BTreeSet<String>,
    pub albums: BTreeMap<String, Vec<String>>,
}

impl Default for Index {
    fn default() -> Self {
        Self { version: VERSION, favorites: BTreeSet::new(), albums: BTreeMap::new() }
    }
}

struct ScratchDir(PathBuf);

impl ScratchDir {
    fn create(parent: &Path) -> Result<Self> {
        fs::create_dir_all(parent).context("creating photo metadata scratch directory")?;
        let nanos = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_nanos();
        let sequence = SCRATCH_SEQUENCE.fetch_add(1, Ordering::SeqCst);
        let path = parent.join(format!("metadata-{}-{nanos}-{sequence:x}", std::process::id()));
        fs::create_dir(&path).with_context(|| format!("creating {}", path.display()))?;
        Ok(Self(path))
    }
}

impl Drop for ScratchDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

pub fn capture(afc: &mut Afc, scratch: &Path, cancel: &Cancellation) -> Result<Index> {
    let scratch = ScratchDir::create(scratch)?;
    let database = scratch.0.join("Photos.sqlite");
    copy_file(afc, PHOTOS_DB, &database, cancel)?;
    for side in SIDE_FILES {
        let name = side.rsplit('/').next().unwrap_or(side);
        if afc.exists(side)? {
            copy_file(afc, side, &scratch.0.join(name), cancel)?;
        }
    }
    parse(&database)
}

fn copy_file(afc: &mut Afc, source: &str, destination: &Path, cancel: &Cancellation) -> Result<()> {
    ensure!(!cancel.is_requested(), "cancelled before reading {source}");
    let size = afc.file_size(source)?;
    ensure!(size <= MAX_DATABASE, "{source} is {size} bytes, above the metadata bound");
    let mut file = fs::File::create(destination)
        .with_context(|| format!("creating {}", destination.display()))?;
    let mut handle = afc.open_read(source)?;
    let mut copied = 0u64;
    while copied < size {
        ensure!(!cancel.is_requested(), "cancelled while reading {source}");
        let chunk = handle.read_chunk((size - copied).min(CHUNK as u64) as usize)?;
        ensure!(!chunk.is_empty(), "{source} ended after {copied} of {size} bytes");
        copied += chunk.len() as u64;
        ensure!(copied <= size, "{source} returned more than {size} bytes");
        file.write_all(&chunk)?;
    }
    handle.close()?;
    file.flush()?;
    Ok(())
}

fn columns(connection: &Connection, table: &str) -> Result<Vec<String>> {
    let mut statement = connection
        .prepare(&format!("PRAGMA table_info({})", quoted(table)))
        .with_context(|| format!("reading columns of {table}"))?;
    let rows = statement
        .query_map([], |row| row.get::<_, String>(1))
        .context("reading table_info")?;
    rows.collect::<std::result::Result<Vec<_>, _>>()
        .with_context(|| format!("reading columns of {table}"))
}

fn column<'a>(columns: &'a [String], name: &str) -> Result<&'a str> {
    columns
        .iter()
        .find(|candidate| candidate.as_str() == name)
        .map(String::as_str)
        .with_context(|| format!("Photos.sqlite has no {name} column"))
}

fn quoted(identifier: &str) -> String {
    format!("\"{}\"", identifier.replace('"', "\"\""))
}

struct AssetAlbumJoin {
    table: String,
    asset_column: String,
    album_column: String,
}

fn asset_album_join(connection: &Connection) -> Result<AssetAlbumJoin> {
    let mut statement = connection
        .prepare("SELECT name FROM sqlite_master WHERE type = 'table' AND name LIKE 'Z%ASSETS'")?;
    let names = statement
        .query_map([], |row| row.get::<_, String>(0))
        .context("listing Photos.sqlite tables")?
        .collect::<std::result::Result<Vec<_>, _>>()?;
    for table in names {
        let fields = columns(connection, &table)?;
        let asset = fields.iter().find(|field| field.ends_with("ASSETS"));
        let album = fields.iter().find(|field| field.ends_with("ALBUMS"));
        if let (Some(asset), Some(album)) = (asset, album) {
            return Ok(AssetAlbumJoin {
                table,
                asset_column: asset.clone(),
                album_column: album.clone(),
            });
        }
    }
    bail!("Photos.sqlite has no asset-to-album join table")
}

fn key(directory: &str, filename: &str) -> String {
    let directory = directory.trim_start_matches('/');
    let directory = directory.strip_prefix("DCIM/").unwrap_or(directory);
    if directory.is_empty() {
        filename.to_owned()
    } else {
        format!("{directory}/{filename}")
    }
}

pub fn parse(database: &Path) -> Result<Index> {
    let connection = Connection::open(database).context("opening copied Photos.sqlite")?;
    parse_connection(&connection)
}

fn parse_connection(connection: &Connection) -> Result<Index> {
    let assets = columns(connection, "ZASSET")?;
    let filename = column(&assets, "ZFILENAME")?;
    let directory = column(&assets, "ZDIRECTORY")?;
    let untrashed = if assets.iter().any(|field| field == "ZTRASHEDSTATE") {
        " AND a.\"ZTRASHEDSTATE\" = 0"
    } else {
        ""
    };
    let mut index = Index::default();

    if assets.iter().any(|field| field == "ZFAVORITE") {
        let statement = format!(
            "SELECT a.{}, a.{}, a.\"ZFAVORITE\" FROM \"ZASSET\" a WHERE a.\"ZFAVORITE\" = 1{untrashed}",
            quoted(filename),
            quoted(directory)
        );
        let mut query = connection.prepare(&statement)?;
        let rows = query
            .query_map([], |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)))?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        for (name, folder) in rows {
            index.favorites.insert(key(&folder, &name));
        }
    }

    let albums = columns(&connection, "ZGENERICALBUM")?;
    let title = column(&albums, "ZTITLE")?;
    ensure!(albums.iter().any(|field| field == "ZKIND"), "Photos.sqlite has no ZKIND column");
    let join = asset_album_join(connection)?;
    let statement = format!(
        "SELECT a.{}, a.{}, b.{} FROM \"ZASSET\" a \
         JOIN {} j ON j.{} = a.\"Z_PK\" \
         JOIN \"ZGENERICALBUM\" b ON b.\"Z_PK\" = j.{} \
         WHERE b.\"ZKIND\" = 2 AND b.{} IS NOT NULL{untrashed}",
        quoted(filename),
        quoted(directory),
        quoted(title),
        quoted(&join.table),
        quoted(&join.asset_column),
        quoted(&join.album_column),
        quoted(title)
    );
    let mut query = connection.prepare(&statement)?;
    let rows = query
        .query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?, row.get::<_, String>(2)?))
        })?
        .collect::<std::result::Result<Vec<_>, _>>()?;
    for (name, folder, album) in rows {
        index
            .albums
            .entry(key(&folder, &name))
            .or_default()
            .push(album);
    }
    for members in index.albums.values_mut() {
        members.sort();
        members.dedup();
    }
    Ok(index)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn database(join: &str, asset_column: &str, album_column: &str) -> Connection {
        let connection = Connection::open_in_memory().unwrap();
        connection
            .execute_batch(&format!(
                "CREATE TABLE ZASSET (Z_PK INTEGER PRIMARY KEY, ZFILENAME TEXT, ZDIRECTORY TEXT, \
                 ZFAVORITE INTEGER, ZTRASHEDSTATE INTEGER, ZHIDDEN INTEGER); \
                 CREATE TABLE ZGENERICALBUM (Z_PK INTEGER PRIMARY KEY, ZTITLE TEXT, ZKIND INTEGER); \
                 CREATE TABLE {join} ({asset_column} INTEGER, {album_column} INTEGER); \
                 INSERT INTO ZASSET VALUES (1,'IMG_1.HEIC','DCIM/107APPLE',1,0,0); \
                 INSERT INTO ZASSET VALUES (2,'IMG_2.HEIC','DCIM/107APPLE',1,1,0); \
                 INSERT INTO ZASSET VALUES (3,'IMG_3.MOV','DCIM/108APPLE',0,0,1); \
                 INSERT INTO ZGENERICALBUM VALUES (10,'Trip',2); \
                 INSERT INTO ZGENERICALBUM VALUES (11,'Smart',0); \
                 INSERT INTO ZGENERICALBUM VALUES (12,NULL,2); \
                 INSERT INTO {join} VALUES (1,10); \
                 INSERT INTO {join} VALUES (1,11); \
                 INSERT INTO {join} VALUES (2,10); \
                 INSERT INTO {join} VALUES (3,10);"
            ))
            .unwrap();
        connection
    }

    #[test]
    fn sidecar_carries_a_format_version() {
        let index = Index::default();
        assert_eq!(index.version, VERSION);
        let json = serde_json::to_string(&index).unwrap();
        assert!(json.contains("\"version\":1"), "{json}");
    }

    #[test]
    fn extracts_favorites_and_user_albums() {
        let connection = database("Z_30ASSETS", "Z_3ASSETS", "Z_30ALBUMS");
        let index = parse_connection(&connection).unwrap();
        assert_eq!(
            index.favorites,
            BTreeSet::from(["107APPLE/IMG_1.HEIC".to_owned()])
        );
        assert_eq!(
            index.albums.get("107APPLE/IMG_1.HEIC"),
            Some(&vec!["Trip".to_owned()])
        );
        assert_eq!(index.albums.get("107APPLE/IMG_2.HEIC"), None);
        assert_eq!(
            index.albums.get("108APPLE/IMG_3.MOV"),
            Some(&vec!["Trip".to_owned()])
        );
    }

    #[test]
    fn resolves_join_columns_by_suffix() {
        let connection = database("Z_12ASSETS", "Z_99ASSETS", "Z_12ALBUMS");
        let index = parse_connection(&connection).unwrap();
        assert_eq!(
            index.albums.get("107APPLE/IMG_1.HEIC"),
            Some(&vec!["Trip".to_owned()])
        );
    }

    #[test]
    fn strips_dcim_prefix_from_asset_directory() {
        assert_eq!(key("DCIM/107APPLE", "IMG_1.HEIC"), "107APPLE/IMG_1.HEIC");
        assert_eq!(key("/PhotoData/Sync", "IMG_1.HEIC"), "PhotoData/Sync/IMG_1.HEIC");
        assert_eq!(key("", "IMG_1.HEIC"), "IMG_1.HEIC");
    }
}
