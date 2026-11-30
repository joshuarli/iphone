use std::{
    fs,
    io::Write,
    path::Path,
    sync::atomic::Ordering,
    time::Instant,
};

use anyhow::{Context, Result, bail, ensure};

use crate::{
    device::{ConnectedDevice, afc::Afc},
    engine::AppError,
    state::{ProcessLock, lock_path},
};

use super::{
    INTERRUPTED, SIGNAL, cancelled,
    hex_hash,
    metadata,
    plan::{self, Action, Plan},
    source::{AfcSource, Enumeration, ReadOnlySource},
    state::{ExportState, ExportedResource},
    transfer::{Cancellation, TempFile, hash_local, transfer},
};

const AFC_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(60);

extern "C" fn on_signal(signal: libc::c_int) {
    SIGNAL.store(signal, Ordering::SeqCst);
    if INTERRUPTED.swap(true, Ordering::SeqCst) {
        // SAFETY: restoring the default disposition and re-raising the same
        // signal uses only async-signal-safe libc calls.
        unsafe { libc::signal(signal, libc::SIG_DFL) };
        unsafe { libc::raise(signal) };
    }
}

struct SignalGuard {
    interrupt: libc::sighandler_t,
    terminate: libc::sighandler_t,
}

impl SignalGuard {
    fn install() -> Result<Self> {
        INTERRUPTED.store(false, Ordering::SeqCst);
        SIGNAL.store(0, Ordering::SeqCst);
        // SAFETY: on_signal only touches atomics and async-signal-safe libc calls.
        let interrupt = unsafe { libc::signal(libc::SIGINT, on_signal as libc::sighandler_t) };
        ensure!(interrupt != libc::SIG_ERR, "could not install the SIGINT handler");
        // SAFETY: same handler and preconditions as the SIGINT installation.
        let terminate = unsafe { libc::signal(libc::SIGTERM, on_signal as libc::sighandler_t) };
        if terminate == libc::SIG_ERR {
            // SAFETY: restoring the handler this guard installed.
            unsafe { libc::signal(libc::SIGINT, interrupt) };
            bail!("could not install the SIGTERM handler");
        }
        Ok(Self { interrupt, terminate })
    }
}

impl Drop for SignalGuard {
    fn drop(&mut self) {
        if cancelled() {
            let signal = SIGNAL.load(Ordering::SeqCst);
            let signal = if signal == 0 { libc::SIGINT } else { signal };
            eprintln!(
                "Interrupted: stopping after the current file; saved files are kept. Re-run to resume."
            );
            // SAFETY: restoring the default disposition before re-raising lets
            // the process die by the signal, so the shell reports 130 or 143.
            unsafe { libc::signal(signal, libc::SIG_DFL) };
            unsafe { libc::raise(signal) };
            return;
        }
        // SAFETY: these handlers were installed by this guard and are restored.
        unsafe { libc::signal(libc::SIGINT, self.interrupt) };
        unsafe { libc::signal(libc::SIGTERM, self.terminate) };
    }
}

#[derive(Debug, Default)]
pub struct Summary {
    pub examined: usize,
    pub pulled_files: usize,
    pub pulled_bytes: u64,
    pub unchanged: usize,
    pub adopted: usize,
    pub conflicts: usize,
    pub failures: usize,
    pub enumeration_complete: bool,
}

fn require_ios_27(version: &str) -> Result<()> {
    let major = version.split('.').next().and_then(|part| part.parse::<u32>().ok());
    ensure!(major == Some(27), "iOS {version} is not supported; photos pull supports iOS 27 only");
    Ok(())
}

fn print_plan(plan: &Plan) {
    for action in &plan.actions {
        match action {
            Action::Unchanged { relative, local_path } => println!("unchanged  {relative} -> {local_path}"),
            Action::Adopt { relative, local_path } => println!("adopt      {relative} -> {local_path}"),
            Action::Export { relative, local_path, reason, version, .. } => {
                println!("pull       {relative} -> {local_path} ({reason:?}, {} bytes)", version.size);
            }
            Action::Conflict { relative, local_path, reason } => {
                println!("conflict   {relative} -> {local_path}: {reason}");
            }
        }
    }
}

fn print_summary(summary: &Summary, elapsed: std::time::Duration) {
    println!(
        "Photos pull: examined {} resources, pulled {} files ({} bytes), unchanged {}, adopted {}, conflicts {}, failures {}, enumeration {} in {:.2}s",
        summary.examined,
        summary.pulled_files,
        summary.pulled_bytes,
        summary.unchanged,
        summary.adopted,
        summary.conflicts,
        summary.failures,
        if summary.enumeration_complete { "complete" } else { "incomplete" },
        elapsed.as_secs_f64(),
    );
}

fn discover(destination: &Path, device_udid: Option<&str>, dry_run: bool) -> Result<(Connection, ExportState, String)> {
    let mut device = ConnectedDevice::discover(device_udid)?;
    require_ios_27(&device.device_info().ios)?;
    let udid = device.udid().to_owned();
    let mut state = ExportState::load()?;
    state.bind(&udid, destination)?;
    let afc = device.afc(AFC_TIMEOUT)?;
    if dry_run {
        return Ok((Connection::DryRun { afc }, state, udid));
    }
    let mut lock_key = format!("{}:{}", device.udid(), destination.to_string_lossy());
    lock_key.truncate(64);
    let lock_path = lock_path(&crate::state::application_support()?.join(format!(
        "photos-{}-{}.lock",
        device.udid(),
        hex_hash(lock_key.as_bytes()).chars().take(16).collect::<String>()
    )));
    let lock = ProcessLock::acquire(&lock_path).context("acquiring host-side photos pull lock")?;
    Ok((Connection::Live { _device: device, afc, _lock: lock }, state, udid))
}

enum Connection {
    DryRun { afc: Afc },
    Live {
        _device: ConnectedDevice,
        afc: Afc,
        _lock: ProcessLock,
    },
}

impl Connection {
    fn afc_mut(&mut self) -> &mut Afc {
        match self {
            Self::DryRun { afc } => afc,
            Self::Live { afc, .. } => afc,
        }
    }
}

pub fn run(
    destination: &Path,
    device_udid: Option<&str>,
    dry_run: bool,
    verify: bool,
    metadata_requested: bool,
) -> Result<(), AppError> {
    let started = Instant::now();
    let (mut connection, mut state, udid) = match discover(destination, device_udid, dry_run) {
        Ok(value) => value,
        Err(error) => return Err(AppError::new(if dry_run { 4 } else { 3 }, error)),
    };
    let mut summary = Summary::default();
    let cancel = Cancellation::new();
    let _guard = match SignalGuard::install() {
        Ok(guard) => guard,
        Err(error) => return Err(AppError::new(1, error)),
    };

    let result = match &mut connection {
        Connection::DryRun { afc } => {
            let mut source = AfcSource::new(afc);
            dry_run_pass(&mut source, &state, &udid, destination, verify, &mut summary)
        }
        Connection::Live { afc, .. } => {
            let mut source = AfcSource::new(afc);
            live_pass(
                &mut source,
                &mut state,
                &udid,
                destination,
                verify,
                &cancel,
                &mut summary,
            )
        }
    };

    match result {
        Ok(()) => {
            if metadata_requested {
                let scratch = crate::state::application_support()?.join("scratch");
                let index = metadata::capture(connection.afc_mut(), &scratch, &cancel)
                    .map_err(|error| AppError::new(4, error))?;
                let favorites = index.favorites.len();
                let albums = index.albums.len();
                if dry_run {
                    println!(
                        "Metadata: {favorites} favorite(s) and {albums} album member(s); no file was written."
                    );
                } else {
                    let path = destination.join("photos-metadata.json");
                    let json = serde_json::to_string_pretty(&index)
                        .context("encoding photo metadata")?;
                    let mut temporary = TempFile::create(destination)?;
                    temporary.file()?.write_all(json.as_bytes())
                        .context("writing photo metadata sidecar")?;
                    temporary.publish(&path)?;
                    println!(
                        "Metadata: wrote {} with {favorites} favorite(s) and {albums} album member(s).",
                        path.display()
                    );
                }
            }
            print_summary(&summary, started.elapsed());
            if summary.failures > 0 || summary.conflicts > 0 {
                return Err(AppError::new(5, anyhow::anyhow!(
                    "photos pull finished with {} conflict(s) and {} failure(s)",
                    summary.conflicts,
                    summary.failures
                )));
            }
            if !summary.enumeration_complete {
                return Err(AppError::new(4, anyhow::anyhow!("photos enumeration did not complete")));
            }
            Ok(())
        }
        Err(error) => {
            print_summary(&summary, started.elapsed());
            Err(AppError::new(4, error))
        }
    }
}

fn enumeration<S: ReadOnlySource>(source: &mut S, summary: &mut Summary) -> Result<Enumeration> {
    let result = source.enumerate()?;
    summary.examined = result.resources.len();
    summary.enumeration_complete = result.completed();
    for error in &result.errors {
        eprintln!("photos enumeration error: {error}");
    }
    Ok(result)
}

pub(crate) fn dry_run_pass<S: ReadOnlySource>(
    source: &mut S,
    state: &ExportState,
    udid: &str,
    destination: &Path,
    verify: bool,
    summary: &mut Summary,
) -> Result<()> {
    let enumeration = enumeration(source, summary)?;
    let plan = plan::build(source, &enumeration, state, udid, destination, verify)?;
    print_plan(&plan);
    println!("Dry run: no destination, pull state or media bytes were changed.");
    Ok(())
}

pub(crate) fn live_pass<S: ReadOnlySource>(
    source: &mut S,
    state: &mut ExportState,
    udid: &str,
    destination: &Path,
    verify: bool,
    cancel: &Cancellation,
    summary: &mut Summary,
) -> Result<()> {
    let enumeration = enumeration(source, summary)?;
    let plan = plan::build(source, &enumeration, state, udid, destination, verify)?;
    summary.conflicts = plan.conflicts;
    print_plan(&plan);

    for action in plan.actions {
        if cancel.is_requested() {
            break;
        }
        match action {
            Action::Unchanged { .. } => summary.unchanged += 1,
            Action::Conflict { .. } => {}
            Action::Adopt { relative, local_path } => {
                let path = destination.join(&local_path);
                let (size, sha256) = match hash_local(&path) {
                    Ok(value) => value,
                    Err(error) => {
                        eprintln!("adoption of {relative} failed: {error}");
                        summary.failures += 1;
                        continue;
                    }
                };
                let version = enumeration.resources.iter().find(|resource| resource.relative == relative)
                    .map(|resource| resource.version.clone())
                    .context("adopted resource disappeared from enumeration")?;
                let record = ExportedResource {
                    source_path: enumeration.resources.iter().find(|resource| resource.relative == relative)
                        .map(|resource| resource.source_path.clone())
                        .context("adopted resource disappeared from enumeration")?,
                    version,
                    local_path: local_path.clone(),
                    sha256,
                    size,
                    local_mtime_ns: fs::symlink_metadata(&path).ok().map(|metadata| {
                        use std::os::unix::fs::MetadataExt;
                        metadata.mtime_nsec()
                    }).unwrap_or(0),
                };
                state.device_mut(udid).resources.insert(relative.clone(), record);
                if let Err(error) = state.commit() {
                    eprintln!("state commit after adopting {relative} failed: {error}");
                    summary.failures += 1;
                    continue;
                }
                summary.adopted += 1;
            }
            Action::Export { relative, source_path, version, local_path, reason } => {
                let resource = super::source::Resource { relative: relative.clone(), source_path, version };
                let path = destination.join(&local_path);
                match transfer(source, &resource, &path, cancel) {
                    Ok(result) => {
                        let local_mtime_ns = fs::symlink_metadata(&path).ok().map(|metadata| {
                            use std::os::unix::fs::MetadataExt;
                            metadata.mtime_nsec()
                        }).unwrap_or(0);
                        let record = ExportedResource {
                            source_path: resource.source_path.clone(),
                            version: resource.version.clone(),
                            local_path: local_path.clone(),
                            sha256: result.sha256.clone(),
                            size: result.bytes,
                            local_mtime_ns,
                        };
                        state.device_mut(udid).resources.insert(relative.clone(), record);
                        if let Err(error) = state.commit() {
                            eprintln!("state commit after pulling {relative} failed: {error}");
                            summary.failures += 1;
                            continue;
                        }
                        println!("pulled     {relative} -> {local_path} ({reason:?}, {} bytes)", result.bytes);
                        summary.pulled_files += 1;
                        summary.pulled_bytes = summary.pulled_bytes.saturating_add(result.bytes);
                    }
                    Err(error) if cancel.is_requested() => {
                        eprintln!("interrupted while pulling {relative}; the temporary file was discarded");
                    }
                    Err(error) => {
                        eprintln!("pull of {relative} failed: {error}");
                        summary.failures += 1;
                    }
                }
            }
        }
    }
    Ok(())
}
