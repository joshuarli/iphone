use std::{
    collections::BTreeMap,
    fs,
    io::Read,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

use anyhow::{Context, Result, ensure};

use super::source::Version;

const VERSION: u32 = 1;

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct ExportedResource {
    pub source_path: String,
    pub version: Version,
    pub local_path: String,
    pub sha256: String,
    pub size: u64,
    pub local_mtime_ns: i64,
}

#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct DeviceExport {
    pub destination: String,
    pub archive_id: String,
    pub resources: BTreeMap<String, ExportedResource>,
}

#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct ExportState {
    pub version: u32,
    pub devices: BTreeMap<String, DeviceExport>,
}

impl ExportState {
    pub fn load() -> Result<Self> {
        let path = path()?;
        if !path.exists() {
            return Ok(Self { version: VERSION, devices: BTreeMap::new() });
        }
        let bytes = fs::read(&path).with_context(|| format!("reading photos export state from {}", path.display()))?;
        let state: Self = serde_json::from_slice(&bytes).context("decoding photos export state")?;
        ensure!(state.version == VERSION, "photos export state version {} is unsupported", state.version);
        Ok(state)
    }

    pub fn commit(&self) -> Result<()> {
        let mut bytes = serde_json::to_vec_pretty(self).context("encoding photos export state")?;
        bytes.push(b'\n');
        crate::state::write_atomic(&path()?, &bytes)
    }

    pub fn device(&self, udid: &str) -> Option<&DeviceExport> {
        self.devices.get(udid)
    }

    pub fn device_mut(&mut self, udid: &str) -> &mut DeviceExport {
        self.devices.entry(udid.to_owned()).or_default()
    }

    pub fn bind(&mut self, udid: &str, destination: &Path) -> Result<()> {
        let destination = normalize_destination(destination)?;
        let key = destination.to_string_lossy().into_owned();
        for (other_udid, device) in &self.devices {
            if other_udid == udid {
                ensure!(
                    device.destination.is_empty() || device.destination == key,
                    "UDID {udid} is already bound to photos archive {}; use a separate destination or move that state aside",
                    device.destination
                );
            } else {
                ensure!(
                    device.destination != key,
                    "destination {key} already belongs to photos archive of device {other_udid}"
                );
            }
        }
        let device = self.device_mut(udid);
        device.destination = key;
        if device.archive_id.is_empty() {
            device.archive_id = random_id_hex()?;
        }
        Ok(())
    }
}

pub fn path() -> Result<PathBuf> {
    Ok(crate::state::application_support()?.join("photos-export.json"))
}

fn normalize_destination(destination: &Path) -> Result<PathBuf> {
    if destination.exists() {
        let metadata = fs::symlink_metadata(destination).context("inspecting photos destination")?;
        ensure!(!metadata.file_type().is_symlink(), "photos destination {} is a symlink", destination.display());
        return destination.canonicalize().context("canonicalizing photos destination");
    }
    let parent = destination.parent().context("photos destination has no parent")?;
    ensure!(parent.is_dir(), "parent of photos destination {} does not exist", parent.display());
    let canonical = parent.canonicalize().context("canonicalizing photos destination parent")?;
    let name = destination.file_name().context("photos destination has no final component")?;
    Ok(canonical.join(name))
}

fn random_id_hex() -> Result<String> {
    let mut bytes = [0u8; 16];
    let mut random = fs::File::open("/dev/random").context("opening /dev/random")?;
    random.read_exact(&mut bytes).context("reading random archive identity")?;
    let nanos = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_nanos();
    bytes[..8].copy_from_slice(&nanos.to_le_bytes()[..8]);
    Ok(super::hex_hash(bytes))
}
