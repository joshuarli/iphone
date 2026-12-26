// One compact transactional state store. A pending session is reserved before
// the first mutation, marked started, and settled only after observation.
use std::{
    collections::BTreeMap,
    fs,
    io::Write,
    os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt},
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, bail};

use crate::source::CachedFile;

const VERSION: u32 = 1;

#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct State {
    pub version: u32,
    pub devices: BTreeMap<String, DeviceState>,
}

#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct DeviceState {
    pub source_root: String,
    pub library_id: String,
    pub files: BTreeMap<String, CachedFile>,
    pub pending: Option<PendingSession>,
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct PendingSession {
    pub id: String,
    pub anchor: u32,
    pub operation_sha256: String,
    pub started: bool,
    pub targets: Vec<PendingTarget>,
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct PendingTarget {
    pub relative_path: String,
    pub digest: String,
    pub sync_id: u64,
    pub permanent_path: String,
    pub asset_id: String,
    pub parts: u64,
    pub settled: bool,
}

pub struct Store {
    path: PathBuf,
    pub state: State,
}

impl Store {
    pub fn open(path: PathBuf) -> Result<Self> {
        let state = if path.exists() {
            let bytes = fs::read(&path).with_context(|| format!("reading state from {}", path.display()))?;
            let state: State = serde_json::from_slice(&bytes).context("decoding state file")?;
            if state.version != VERSION {
                bail!("state file version {} is unsupported; move it aside and retry", state.version);
            }
            state
        } else {
            State { version: VERSION, devices: BTreeMap::new() }
        };
        Ok(Self { path, state })
    }

    pub fn device(&mut self, udid: &str) -> &mut DeviceState {
        self.state.devices.entry(udid.to_owned()).or_default()
    }

    pub fn bind(&mut self, udid: &str, source_root: &str, library_id: &str) -> Result<()> {
        let device = self.device(udid);
        if !device.source_root.is_empty() && device.source_root != source_root {
            bail!(
                "state for {udid} is bound to source {} rather than {source_root}; use a separate state directory or move the old state aside",
                device.source_root
            );
        }
        if !device.library_id.is_empty() && device.library_id != library_id {
            bail!("library identity for {udid} changed from {} to {library_id}; refusing to mirror into a different library", device.library_id);
        }
        device.source_root = source_root.to_owned();
        device.library_id = library_id.to_owned();
        Ok(())
    }

    /// Atomically replace the state file with private permissions.
    pub fn commit(&self) -> Result<()> {
        let mut bytes = serde_json::to_vec(&self.state).context("encoding state")?;
        bytes.push(b'\n');
        write_atomic(&self.path, &bytes)
    }
}

/// Atomically replace a durable file with private permissions. A crash before
/// the rename leaves only the temporary name, never a torn final file.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    let parent = path.parent().context("path has no parent")?;
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    builder.mode(0o700);
    builder.create(parent)?;
    fs::set_permissions(parent, fs::Permissions::from_mode(0o700))?;
    let temporary = path.with_extension("tmp");
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(&temporary)?;
    file.write_all(bytes)?;
    file.flush()?;
    file.sync_all()?;
    drop(file);
    fs::rename(&temporary, path).context("atomically replacing file")?;
    Ok(())
}

/// Clear a pending session when a fresh plan proves the phone already
/// matches the source. Never called when the plan still has mutations.
pub fn settle_noop(state: &mut DeviceState, plan_has_mutations: bool) -> bool {
    if plan_has_mutations {
        return false;
    }
    state.pending.take().is_some()
}

pub fn application_support() -> Result<PathBuf> {
    let home = std::env::var("HOME").context("HOME is not set")?;
    Ok(Path::new(&home).join("Library/Application Support/iphone"))
}

pub fn lock_path(root: &Path) -> PathBuf {
    root.join("iphone.lock")
}

/// A per-UDID process lock represented by a dedicated lock file. It prevents
/// two of these tools racing; it is not proof that Finder is excluded.
pub struct ProcessLock {
    file: fs::File,
}

impl ProcessLock {
    pub fn acquire(path: &Path) -> Result<Self> {
        let mut builder = fs::DirBuilder::new();
        builder.recursive(true);
        builder.mode(0o700);
        builder.create(path.parent().context("lock path has no parent")?)?;
        let file = fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .mode(0o600)
            .open(path)?;
        let result = unsafe { libc::flock(std::os::fd::AsRawFd::as_raw_fd(&file), libc::LOCK_EX | libc::LOCK_NB) };
        if result != 0 {
            bail!("another iphone process holds the lock for this device");
        }
        Ok(Self { file })
    }
}

impl Drop for ProcessLock {
    fn drop(&mut self) {
        unsafe { libc::flock(std::os::fd::AsRawFd::as_raw_fd(&self.file), libc::LOCK_UN) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn device_state_json_is_sorted_and_round_trips() {
        let mut state = State { version: VERSION, ..Default::default() };
        state.devices.insert("z".into(), DeviceState::default());
        state.devices.insert("a".into(), DeviceState::default());
        let expected = br#"{"version":1,"devices":{"a":{"source_root":"","library_id":"","files":{},"pending":null},"z":{"source_root":"","library_id":"","files":{},"pending":null}}}"#;
        let encoded = serde_json::to_vec(&state).unwrap();
        assert_eq!(encoded, expected);
        let decoded: State = serde_json::from_slice(&encoded).unwrap();
        assert_eq!(serde_json::to_vec(&decoded).unwrap(), expected);
    }

    #[test]
    fn pending_only_settles_on_a_noop_plan() {
        let mut state = DeviceState {
            pending: Some(PendingSession {
                id: "x".into(), anchor: 1, operation_sha256: "d".into(), started: true,
                targets: Vec::new(),
            }),
            ..Default::default()
        };
        assert!(!settle_noop(&mut state, true));
        assert!(state.pending.is_some());
        assert!(settle_noop(&mut state, false));
        assert!(state.pending.is_none());
        assert!(!settle_noop(&mut state, false));
    }

    #[test]
    fn commit_is_atomic_and_private() {
        let root = std::env::temp_dir().join(format!("iphone-state-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let path = root.join("state.json");
        let mut store = Store::open(path.clone()).unwrap();
        store.bind("UDID", "/tmp/music", "0123456789ABCDEF").unwrap();
        store.commit().unwrap();
        let reopened = Store::open(path.clone()).unwrap();
        assert_eq!(reopened.state.devices["UDID"].source_root, "/tmp/music");
        assert!(!path.with_extension("tmp").exists());
        let mode = fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
        fs::remove_dir_all(root).unwrap();
    }
}
