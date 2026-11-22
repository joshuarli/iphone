use std::{
    collections::BTreeMap,
    fmt,
    path::{Path, PathBuf},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use anyhow::{Context, Result, ensure};
use clap::{Parser, Subcommand};

use crate::{
    atc::{
        self,
        metadata::{self, CatalogIdentity},
    },
    catalogue::Catalogue,
    device::{ConnectedDevice, lockdown::Lockdown, usbmuxd::Usbmuxd},
    plan::{self, Action, Plan},
    source::{self, CachedFile, SourceFile, SourceSnapshot},
    state::{DeviceState, PendingSession, ProcessLock, Store, lock_path},
};

const AFC_TIMEOUT: Duration = Duration::from_secs(60);
const ATC_TIMEOUT: Duration = Duration::from_secs(45);
const MAX_AUDIO: usize = 64 * 1024 * 1024;
const MAX_ARTWORK: usize = 8 * 1024 * 1024;

#[derive(Debug)]
pub struct AppError {
    pub code: i32,
    pub error: anyhow::Error,
}

impl AppError {
    fn new(code: i32, error: impl Into<anyhow::Error>) -> Self {
        Self { code, error: error.into() }
    }
}

impl fmt::Display for AppError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{:#}", self.error)
    }
}

impl std::error::Error for AppError {}
impl From<anyhow::Error> for AppError {
    fn from(error: anyhow::Error) -> Self {
        Self::new(1, error)
    }
}

#[derive(Parser)]
#[command(name = "imusic-sync", version, about = "Mirror one music folder into an iPhone's Music app")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// List attached USB devices and their trust state.
    Devices,
    /// Make the source folder authoritative for the selected phone.
    Sync {
        source: PathBuf,
        #[arg(long, help = "target UDID (required when more than one phone is attached)")]
        device: Option<String>,
        #[arg(long, help = "plan and verify without any catalogue, media or staging mutation")]
        dry_run: bool,
        #[arg(long, help = "rehash all source and phone audio before planning")]
        verify: bool,
        #[arg(long, help = "allow an intentionally empty source to clear the phone")]
        allow_empty: bool,
    },
}

pub fn run() -> Result<(), AppError> {
    let cli = Cli::parse();
    match cli.command {
        Command::Devices => devices().map_err(AppError::from),
        Command::Sync { source, device, dry_run, verify, allow_empty } => {
            sync(&source, device.as_deref(), dry_run, verify, allow_empty)
        }
    }
}

fn devices() -> Result<()> {
    let mut mux = Usbmuxd::connect()?;
    let devices = mux.list_devices()?;
    if devices.is_empty() {
        println!("No attached USB devices.");
        return Ok(());
    }
    for device in devices {
        print!("{}", device.udid);
        if let Ok(fresh) = Usbmuxd::connect()
            && let Ok(stream) = fresh.connect_to_service(device.device_id, 62078)
        {
            let mut lockdown = Lockdown::connect(stream, "imusic-sync");
            if let Ok(info) = lockdown.read_info() {
                print!("\t{}\tiOS {}\t{}", info.name, info.ios, info.udid);
            }
        }
        let trusted = mux.pair_record(&device.udid).is_ok();
        println!("\t{}", if trusted { "paired" } else { "not trusted — unlock and choose Trust" });
    }
    Ok(())
}

fn sync(source: &Path, device_udid: Option<&str>, dry_run: bool, verify: bool, allow_empty: bool) -> Result<(), AppError> {
    let support = crate::state::application_support().map_err(|e| AppError::new(1, e))?;
    let scratch = support.join("scratch");
    std::fs::create_dir_all(&scratch).context("creating application support directory")?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&support, std::fs::Permissions::from_mode(0o700)).context("securing application support directory")?;
    }

    let mut device = ConnectedDevice::discover(device_udid)
        .map_err(|e| AppError::new(3, e))?;
    let udid = device.udid().to_owned();
    let _lock = ProcessLock::acquire(&lock_path(&support.join(format!("{udid}.lock"))))
        .map_err(|e| AppError::new(3, e))?;

    let mut afc = device.afc(AFC_TIMEOUT).map_err(|e| AppError::new(3, e))?;
    let (_initial_capture, mut snapshot) = Catalogue::capture(&mut afc, &scratch)
        .map_err(|e| AppError::new(4, e))?;
    println!("Device {} (iOS {})", device.device_info().name, device.device_info().ios);

    let mut store = Store::open(support.join("state.json")).map_err(|e| AppError::new(1, e))?;
    let source_root = source.canonicalize().map_err(|e| AppError::new(4, anyhow::Error::new(e).context("source root is missing or unreadable")))?;
    let state_dir = support.join(&udid);
    let cache_path = state_dir.join("source-cache.json");
    let mut cached = load_cache(&cache_path)?;

    let mut device_state = store.state.devices.get(&udid).cloned().unwrap_or_default();
    if snapshot.state.is_uninitialized() {
        println!("Genuinely new Music library: establishing a stable identity and hidden playlist.");
        initialize(&mut device, &mut afc, &state_dir)
            .map_err(|e| AppError::new(5, e))?;
        let (_refresh_capture, refreshed) = Catalogue::capture(&mut afc, &scratch)
            .map_err(|e| AppError::new(4, e))?;
        snapshot = refreshed;
        if snapshot.state.is_uninitialized() {
            return Err(AppError::new(5, anyhow::anyhow!("initialization did not establish a library identity")));
        }
        println!("Library {} initialized; continuing with the source sync.", snapshot.identity.library_id);
    }
    store.bind(&udid, &source_root.to_string_lossy(), &snapshot.identity.library_id)
        .map_err(|e| AppError::new(4, e))?;

    let scan = source::scan(&source_root, &cached.files, verify)
        .map_err(|e| AppError::new(4, e))?;
    println!("Scanned {} source files ({} ignored, {} cache hits, {} hashed).",
        scan.files.len(), scan.ignored_nonaudio, scan.cache_hits, scan.files_hashed);

    let device_digests = if verify || needs_cold_comparison(&scan, &device_state) {
        hash_unbound_phone_audio(&mut afc, &snapshot, &device_state)
            .map_err(|e| AppError::new(4, e))?
    } else {
        BTreeMap::new()
    };
    let plan = plan::build(&scan, &snapshot, &device_state, &device_digests, allow_empty)
        .map_err(|e| AppError::new(4, e))?;
    println!("Plan: {}", plan.format());
    if dry_run {
        println!("Dry run: no catalogue, media, staging or ownership mutations were made.");
        return Ok(());
    }
    if !plan.has_mutations() {
        if device_state.pending.is_some() {
            device_state.pending = None;
            store.state.devices.insert(udid.clone(), device_state.clone());
            store.commit().map_err(|e| AppError::new(5, e))?;
            println!("Recovered the pending session: the phone already matches the source.");
        } else {
            println!("Nothing to do: the phone already mirrors the source.");
        }
        return Ok(());
    }

    let identity = CatalogIdentity {
        database_pid: snapshot.database_pid,
        primary_container_pid: snapshot.primary_container_pid,
        media_anchor: snapshot.media_anchor,
    };
    let timestamp = SystemTime::now();
    let operation = build_operation(identity, timestamp, &plan, &scan)
        .map_err(|e| AppError::new(5, e))?;
    let digest = hex(sha256(&operation));

    let pending = PendingSession {
        id: format!("{:016x}", timestamp.duration_since(UNIX_EPOCH).context("clock before epoch")?.as_nanos() as u64),
        anchor: snapshot.media_anchor,
        operation_sha256: digest,
        started: true,
        targets: pending_targets(&plan),
    };
    device_state.pending = Some(pending);
    store.state.devices.insert(udid.clone(), device_state.clone());
    store.commit().map_err(|e| AppError::new(5, e))?;

    cleanup_own_staging(&mut afc, &device_state)?;
    let result = apply(&mut device, &mut afc, &operation, identity, &snapshot.identity.library_id, &plan, &scan, &mut device_state);
    match result {
        Ok(()) => {
            update_bindings(&mut device_state, &scan, &plan);
            device_state.pending = None;
            store.state.devices.insert(udid.clone(), device_state.clone());
            store.commit().map_err(|e| AppError::new(5, e))?;
            cached.files = device_state.files.clone();
            write_cache(&cache_path, &cached)?;
            println!("Sync complete. Next unchanged run should transfer zero bytes.");
        }
        Err(error) => {
            store.state.devices.insert(udid.clone(), device_state.clone());
            let _ = store.commit();
            return Err(AppError::new(5, error));
        }
    }
    Ok(())
}

fn needs_cold_comparison(scan: &SourceSnapshot, state: &DeviceState) -> bool {
    scan.files.iter().any(|file| {
        state.files.get(&file.relative_path)
            .and_then(|cached| cached.sync_id)
            .is_none()
    })
}

fn hash_unbound_phone_audio(
    afc: &mut crate::device::afc::Afc,
    snapshot: &crate::catalogue::Snapshot,
    state: &DeviceState,
) -> Result<BTreeMap<u64, String>> {
    let bound: std::collections::BTreeSet<u64> = state.files.values().filter_map(|c| c.sync_id).collect();
    let mut digests = BTreeMap::new();
    for track in &snapshot.tracks {
        if bound.contains(&track.sync_id) || track.path.is_empty() || track.file_size > MAX_AUDIO as u64 {
            continue;
        }
        digests.insert(track.sync_id, afc.hash_file(&track.path, MAX_AUDIO)?);
    }
    Ok(digests)
}

fn build_operation(identity: CatalogIdentity, timestamp: SystemTime, plan: &Plan, scan: &SourceSnapshot) -> Result<Vec<u8>> {
    let files: BTreeMap<&str, &SourceFile> = scan.files.iter().map(|f| (f.relative_path.as_str(), f)).collect();
    let mut deletes = Vec::new();
    let mut repairs = Vec::new();
    let mut inserts = Vec::new();
    for action in &plan.actions {
        match action {
            Action::Remove { sync_id, .. } => deletes.push(*sync_id),
            Action::Replace { old_sync_id, relative, sync_id, album_pid, artist_pid, .. } => {
                deletes.push(*old_sync_id);
                let file = files[relative.as_str()];
                inserts.push(plan::wire_for(file, *sync_id, *album_pid, *artist_pid,
                    Some(file.artwork_checksum), Some(artwork_cache_id(file))));
            }
            Action::MetadataRepair { relative, sync_id } => {
                let file = files[relative.as_str()];
                repairs.push((*sync_id, file.title.as_str(), file.sort_title.as_str()));
            }
            Action::Insert { relative, sync_id, album_pid, artist_pid, .. } => {
                let file = files[relative.as_str()];
                inserts.push(plan::wire_for(file, *sync_id, *album_pid, *artist_pid,
                    Some(file.artwork_checksum), Some(artwork_cache_id(file))));
            }
            Action::Keep { .. } => {}
        }
    }
    metadata::session(identity, timestamp, &deletes, &repairs, &inserts)
}

fn artwork_cache_id(file: &SourceFile) -> u32 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    use std::hash::{Hash, Hasher};
    file.digest.hash(&mut hasher);
    100 + (hasher.finish() % 900_000) as u32
}

fn pending_targets(plan: &Plan) -> Vec<crate::state::PendingTarget> {
    plan.actions.iter().filter_map(|action| match action {
        Action::Insert { relative, sync_id, path, .. }
        | Action::Replace { relative, sync_id, path, .. } => Some(crate::state::PendingTarget {
            relative_path: relative.clone(),
            digest: String::new(),
            sync_id: *sync_id,
            permanent_path: path.clone(),
            asset_id: String::new(),
            parts: 0,
            settled: false,
        }),
        _ => None,
    }).collect()
}

/// Only this tool's known staging files are removed. Unknown staging files
/// are left alone; the phone removes some of its own leftovers at next prepare.
fn cleanup_own_staging(afc: &mut crate::device::afc::Afc, state: &DeviceState) -> Result<()> {
    for path in [atc::METADATA_PATH, atc::SIGNATURE_PATH] {
        if afc.exists(path)? {
            afc.remove(path)?;
        }
    }
    if let Some(pending) = &state.pending {
        for target in &pending.targets {
            if !target.asset_id.is_empty() {
                let staged = format!("Airlock/Media/{}", target.asset_id);
                if afc.exists(&staged)? {
                    afc.remove(&staged)?;
                }
                let artwork = format!("Airlock/Media/Artwork/{}", target.asset_id);
                if afc.exists(&artwork)? {
                    afc.remove(&artwork)?;
                }
            }
        }
    }
    Ok(())
}

fn apply(
    device: &mut ConnectedDevice,
    afc: &mut crate::device::afc::Afc,
    operation: &[u8],
    identity: CatalogIdentity,
    library_id: &str,
    plan: &Plan,
    scan: &SourceSnapshot,
    device_state: &mut DeviceState,
) -> Result<()> {
    let atc_client = atc::Client::new(device.atc(ATC_TIMEOUT)?);
    let mut session = atc_client.connect(library_id, &device.device_info().name, identity.media_anchor)?;
    session.stage_metadata(afc, operation)?;
    session.finish_metadata()?;

    let manifest = session.wait_manifest()?;
    if let Some(requests) = &manifest {
        afc.ensure_dir("Airlock")?;
        afc.ensure_dir("Airlock/Media")?;
        afc.ensure_dir("Airlock/Media/Artwork")?;
        let by_id: BTreeMap<u64, &SourceFile> = plan.actions.iter().filter_map(|action| match action {
            Action::Insert { relative, sync_id, .. } | Action::Replace { relative, sync_id, .. } => {
                scan.files.iter().find(|f| &f.relative_path == relative).map(|f| (*sync_id, f))
            }
            _ => None,
        }).collect();
        for request in requests {
            let sync_id = request.asset_id.parse::<u64>().context("phone returned a non-numeric AssetID")?;
            let file = by_id.get(&sync_id).copied();
            if request.parts & atc::PART_AUDIO != 0 {
                if let Some(file) = file {
                    let before = std::fs::symlink_metadata(&file.absolute_path)?;
                    let bytes = std::fs::read(&file.absolute_path)?;
                    let after = std::fs::symlink_metadata(&file.absolute_path)?;
                    ensure!(
                        crate::source::StatKey::of(&before) == file.stat
                            && crate::source::StatKey::of(&after) == file.stat,
                        "source file {} changed while it was being read; retry the sync",
                        file.relative_path
                    );
                    let staged = format!("Airlock/Media/{}.{}", request.asset_id, file.format.extension);
                    afc.write_new(&staged, &bytes, MAX_AUDIO)?;
                    let written = afc.hash_file(&staged, MAX_AUDIO)?;
                    ensure!(written == file.digest, "staged audio for {} failed host-side verification", file.relative_path);
                    let permanent = plan.actions.iter().find_map(|action| match action {
                        Action::Insert { sync_id: id, path, .. } | Action::Replace { sync_id: id, path, .. }
                            if *id == sync_id => Some(path.clone()),
                        _ => None,
                    }).context("no permanent path for an inserted asset")?;
                    afc.rename(&staged, &format!("Airlock/Media/{}", request.asset_id))?;
                    session.complete_asset(&request.asset_id, &permanent)?;
                } else {
                    session.decline_asset(&request.asset_id)?;
                }
            }
            if request.parts & atc::PART_ARTWORK != 0 {
                if let Some(file) = file {
                    let cached_art = device_state.files.get(&file.relative_path)
                        .and_then(|entry| source::cover_bytes(entry).ok())
                        .filter(|bytes| !bytes.is_empty());
                    let bytes = file.cover.as_ref().map(|cover| cover.bytes.as_slice())
                        .or(cached_art.as_deref());
                    if let Some(bytes) = bytes {
                        let path = format!("Airlock/Media/Artwork/{}", request.asset_id);
                        afc.write_new(&path, bytes, MAX_ARTWORK)?;
                    }
                    session.complete_asset(&request.asset_id, "")?;
                } else {
                    session.decline_asset(&request.asset_id)?;
                }
            }
            if request.parts & atc::PART_GENIUS != 0 && request.parts & (atc::PART_AUDIO | atc::PART_ARTWORK) == 0 {
                session.decline_asset(&request.asset_id)?;
            }
            if let Some(target) = device_state.pending.as_mut().and_then(|p| p.targets.iter_mut().find(|t| t.sync_id == sync_id)) {
                target.asset_id = request.asset_id.clone();
                target.parts = request.parts;
                target.settled = true;
            }
        }
    }
    if manifest.is_some() {
        session.wait_finished()?;
    }
    Ok(())
}

fn update_bindings(state: &mut DeviceState, scan: &SourceSnapshot, plan: &Plan) {
    for action in &plan.actions {
        match action {
            Action::Insert { relative, sync_id, path, .. }
            | Action::Replace { relative, sync_id, path, .. } => {
                if let Some(file) = scan.files.iter().find(|f| &f.relative_path == relative) {
                    let mut cached = file.to_cached();
                    cached.sync_id = Some(*sync_id);
                    cached.permanent_path = Some(path.clone());
                    cached.installed_digest = Some(file.digest.clone());
                    state.files.insert(relative.clone(), cached);
                }
            }
            Action::MetadataRepair { relative, sync_id } => {
                if let Some(cached) = state.files.get_mut(relative) {
                    cached.sync_id = Some(*sync_id);
                }
            }
            Action::Remove { sync_id, .. } => {
                state.files.retain(|_, cached| cached.sync_id != Some(*sync_id));
            }
            Action::Keep { .. } => {}
        }
    }
}

fn initialize(device: &mut ConnectedDevice, afc: &mut crate::device::afc::Afc, state_dir: &Path) -> Result<()> {
    let (catalog_id, user_id) = (random_id()?, random_id()?);
    let (prefs, identity) = crate::catalogue::new_identity(catalog_id, user_id)?;
    for folder in ["iTunes_Control", "iTunes_Control/iTunes", "iTunes_Control/Sync", "iTunes_Control/Sync/Media"] {
        afc.ensure_dir(folder)?;
    }
    afc.write_new("iTunes_Control/iTunes/iTunesPrefs", &prefs, 4096)?;
    let database_pid = random_id()?;
    let playlist_pid = random_id()?;
    let operation = metadata::first_session(database_pid, playlist_pid, &device.device_info().name, SystemTime::now())?;
    let atc = atc::Client::new(device.atc(ATC_TIMEOUT)?);
    let mut session = atc.connect(&identity.library_id, &device.device_info().name, 0)?;
    session.stage_metadata(afc, &operation)?;
    session.finish_metadata()?;
    session.wait_finished()?;
    let init = LibraryIdentityInit {
        library_id: identity.library_id.clone(),
        catalog_id,
        user_id,
        database_pid,
        playlist_pid,
    };
    let bytes = serde_json::to_vec_pretty(&init)?;
    std::fs::write(state_dir.join("library-init.json"), bytes)?;
    Ok(())
}

fn random_id() -> Result<u64> {
    let mut bytes = [0u8; 8];
    use std::io::Read;
    std::fs::File::open("/dev/random")?.read_exact(&mut bytes)?;
    let id = u64::from_le_bytes(bytes);
    Ok(if id == 0 { 1 } else { id })
}

fn load_cache(path: &Path) -> Result<SourceCache> {
    if !path.exists() {
        return Ok(SourceCache::default());
    }
    let bytes = std::fs::read(path)?;
    Ok(serde_json::from_slice(&bytes).context("decoding source cache")?)
}

fn write_cache(path: &Path, cache: &SourceCache) -> Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(path, serde_json::to_vec_pretty(cache)?)?;
    Ok(())
}

#[derive(serde::Serialize, serde::Deserialize)]
struct LibraryIdentityInit {
    library_id: String,
    catalog_id: u64,
    user_id: u64,
    database_pid: u64,
    playlist_pid: u64,
}

#[derive(Default, serde::Serialize, serde::Deserialize)]
struct SourceCache {
    files: BTreeMap<String, CachedFile>,
}

fn sha256(bytes: &[u8]) -> [u8; 32] {
    use sha2::{Digest, Sha256};
    Sha256::digest(bytes).into()
}

fn hex(bytes: [u8; 32]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(64);
    for byte in bytes {
        out.push(HEX[(byte >> 4) as usize] as char);
        out.push(HEX[(byte & 15) as usize] as char);
    }
    out
}
