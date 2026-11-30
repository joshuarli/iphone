use std::collections::BTreeMap;

use anyhow::{Context, Result, bail, ensure};

use crate::device::afc::{Afc, ReadHandle};

pub const DCIM_ROOT: &str = "DCIM";

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Version {
    pub size: u64,
    pub mtime_ns: u64,
    pub birthtime_ns: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Resource {
    pub relative: String,
    pub source_path: String,
    pub version: Version,
}

#[derive(Debug, Default)]
pub struct Enumeration {
    pub resources: Vec<Resource>,
    pub errors: Vec<String>,
}

impl Enumeration {
    pub fn completed(&self) -> bool {
        self.errors.is_empty()
    }
}

pub trait SourceReader {
    fn read_chunk(&mut self, max: usize) -> Result<Vec<u8>>;
    fn close(&mut self) -> Result<()>;
}

pub trait ReadOnlySource {
    fn enumerate(&mut self) -> Result<Enumeration>;
    fn open(&mut self, path: &str) -> Result<Box<dyn SourceReader + '_>>;
    fn stat_version(&mut self, path: &str) -> Result<Version>;
}

pub struct AfcSource<'a> {
    afc: &'a mut Afc,
}

impl<'a> AfcSource<'a> {
    pub fn new(afc: &'a mut Afc) -> Self {
        Self { afc }
    }
}

struct AfcReader<'a> {
    handle: Option<ReadHandle<'a>>,
}

impl SourceReader for AfcReader<'_> {
    fn read_chunk(&mut self, max: usize) -> Result<Vec<u8>> {
        self.handle.as_mut().context("photo reader is closed")?.read_chunk(max)
    }

    fn close(&mut self) -> Result<()> {
        let handle = self.handle.take().context("photo reader is already closed")?;
        handle.close()
    }
}

impl ReadOnlySource for AfcSource<'_> {
    fn enumerate(&mut self) -> Result<Enumeration> {
        enumerate(self.afc)
    }

    fn open(&mut self, path: &str) -> Result<Box<dyn SourceReader + '_>> {
        let handle = self.afc.open_read(path)?;
        Ok(Box::new(AfcReader { handle: Some(handle) }))
    }

    fn stat_version(&mut self, path: &str) -> Result<Version> {
        version_from_stat(&self.afc.stat(path)?)
    }
}

fn number(info: &BTreeMap<String, String>, key: &str) -> Result<u64> {
    info.get(key)
        .with_context(|| format!("AFC stat has no {key}"))?
        .parse::<u64>()
        .with_context(|| format!("AFC {key} is not a number"))
}

pub fn version_from_stat(info: &BTreeMap<String, String>) -> Result<Version> {
    let size = number(info, "st_size")?;
    let mtime_ns = number(info, "st_mtime")?;
    let birthtime_ns = match info.get("st_birthtime") {
        Some(value) => value.parse::<u64>().context("AFC st_birthtime is not a number")?,
        None => 0,
    };
    Ok(Version { size, mtime_ns, birthtime_ns })
}

fn valid_component(name: &str) -> bool {
    !name.is_empty()
        && name != "."
        && name != ".."
        && !name.contains('/')
        && !name.contains('\\')
        && name.chars().all(|character| !character.is_control())
}

fn enumerate(afc: &mut Afc) -> Result<Enumeration> {
    let mut result = Enumeration::default();
    let mut pending = vec![DCIM_ROOT.to_owned()];
    while let Some(directory) = pending.pop() {
        let entries = match afc.list_dir(&directory) {
            Ok(entries) => entries,
            Err(error) => {
                result.errors.push(format!("cannot list {directory}: {error}"));
                continue;
            }
        };
        for name in &entries {
            if !valid_component(name) {
                result.errors.push(format!("invalid name in {directory}: {name:?}"));
            }
        }
        let mut entries: Vec<_> = entries.into_iter().filter(|name| valid_component(name)).collect();
        entries.sort();
        for name in entries {
            let source_path = format!("{directory}/{name}");
            let info = match afc.stat(&source_path) {
                Ok(info) => info,
                Err(error) => {
                    result.errors.push(format!("cannot stat {source_path}: {error}"));
                    continue;
                }
            };
            let kind = info.get("st_ifmt").map(String::as_str).unwrap_or("unknown");
            match kind {
                "S_IFDIR" => pending.push(source_path),
                "S_IFREG" => match version_from_stat(&info) {
                    Ok(version) => {
                        let relative = source_path.strip_prefix(&format!("{DCIM_ROOT}/")).unwrap_or(&source_path);
                        result.resources.push(Resource {
                            relative: relative.to_owned(),
                            source_path,
                            version,
                        });
                    }
                    Err(error) => result.errors.push(format!("malformed metadata for {source_path}: {error}")),
                },
                other => result.errors.push(format!("unsupported entry {source_path} of type {other}")),
            }
        }
    }
    result.resources.sort_by(|left, right| left.relative.cmp(&right.relative));
    ensure!(
        !result.resources.is_empty() || !result.completed(),
        "DCIM does not exist or contains no accessible resources"
    );
    Ok(result)
}

pub fn source_hash<S: ReadOnlySource>(source: &mut S, path: &str) -> Result<String> {
    use sha2::{Digest, Sha256};
    let mut reader = source.open(path)?;
    let mut hasher = Sha256::new();
    let mut total = 0u64;
    loop {
        if crate::photos::cancelled() {
            bail!("export cancelled");
        }
        let chunk = reader.read_chunk(crate::device::afc::CHUNK)?;
        if chunk.is_empty() {
            break;
        }
        total = total.checked_add(chunk.len() as u64).context("source length overflow")?;
        hasher.update(&chunk);
    }
    reader.close()?;
    Ok(crate::photos::hex_hash(hasher.finalize()))
}

pub fn assert_source_unchanged<S: ReadOnlySource>(source: &mut S, path: &str, expected: &Version) -> Result<()> {
    let actual = source.stat_version(path)?;
    if &actual != expected {
        bail!("source {path} changed during transfer");
    }
    Ok(())
}
