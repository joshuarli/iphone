use std::{
    collections::BTreeMap,
    fmt,
    path::Path,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use anyhow::{Context, Result, bail, ensure};

use crate::{
    cli::{Cli, Command, CoreDeviceAction, DeviceAction, SettingsAction, SyncTarget},
    atc::{
        self,
        metadata::{self, CatalogIdentity},
    },
    catalogue::{Catalogue, Snapshot, Track},
    device::ConnectedDevice,
    device::usbmuxd::{Transport, Usbmuxd},
    plan::{self, Action, Plan},
    source::{self, CachedFile, SourceFile, SourceSnapshot},
    state::{DeviceState, PendingSession, ProcessLock, Store, lock_path},
};

const AFC_TIMEOUT: Duration = Duration::from_secs(60);
const ATC_TIMEOUT: Duration = Duration::from_secs(45);
const MAX_AUDIO: usize = source::MAX_AUDIO_BYTES as usize;
const MAX_ARTWORK: usize = source::MAX_ARTWORK_BYTES;
const MAX_OPS_PER_SESSION: usize = 400;

#[derive(Debug)]
pub struct AppError {
    pub code: i32,
    pub error: anyhow::Error,
}

impl AppError {
    pub(crate) fn new(code: i32, error: impl Into<anyhow::Error>) -> Self {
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

pub fn run(cli: Cli) -> Result<(), AppError> {
    let _signal = crate::signal::SignalGuard::install().map_err(|error| AppError::new(1, error))?;
    let device = cli.device.as_deref();
    match cli.command {
        Command::Device { action } => match action {
            None => device_status(device).map_err(|e| AppError::new(3, e)),
            Some(DeviceAction::List) => devices().map_err(|e| AppError::new(3, e)),
            Some(DeviceAction::Battery { json }) => device_battery(device, json),
            Some(DeviceAction::RevealDeveloperMode) => reveal_developer_mode(device),
        },
        Command::Settings { action } => match action {
            SettingsAction::List { json } => settings_list(device, json),
            SettingsAction::Get { key, json } => settings_get(device, &key, json),
            SettingsAction::Set { key, value, json } => settings_set(device, &key, &value, json),
        },
        Command::CoreDevice { action } => match action {
            CoreDeviceAction::Probe { json } => coredevice_probe(device, json),
        },
        Command::Screenshot { path, format } => screenshot(&path, &format, device),
        Command::Clipboard { action } => match action {
            crate::cli::ClipboardAction::Get => clipboard_get(device),
            crate::cli::ClipboardAction::Set { text } => clipboard_set(device, &text),
        },
        Command::App { action } => match action {
            crate::cli::AppAction::List { json } => app_list(device, json),
            crate::cli::AppAction::Launch { bundle_id } => app_launch(device, &bundle_id),
        },
        Command::Orientation { action } => match action {
            crate::cli::OrientationAction::Rotate { direction } => orientation_rotate(device, &direction),
        },
        Command::Springboard { action } => match action {
            crate::cli::SpringboardAction::Icons { json } => springboard_icons(device, json),
        },
        Command::Shortcuts { action } => match action {
            crate::cli::ShortcutsAction::Run { name, input, bundle } => {
                shortcuts_run(device, &name, &input, &bundle)
            }
        },
        Command::Hid { action } => match action {
            crate::cli::HidAction::Tap { x, y } => hid_tap(device, &x, &y),
        },
        Command::Sync { target } => match target {
            SyncTarget::Music { source, dry_run, verify, allow_empty } => {
                sync(&source, device, dry_run, verify, allow_empty)
            }
            SyncTarget::Photos => {
                Err(AppError::new(2, anyhow::anyhow!("photos sync is not implemented yet")))
            }
            SyncTarget::PhotosPull { destination, dry_run, verify, metadata } => {
                crate::photos::pull::run(&destination, device, dry_run, verify, metadata)
            }
        },
    }
}

fn check_cancelled() -> Result<(), AppError> {
    if crate::signal::cancelled() {
        return Err(AppError::new(130, anyhow::anyhow!("interrupted")));
    }
    Ok(())
}

/// Stops before the next mutable step inside a sync session. The caller
/// unwinds, the sync lock is released and the pending record is committed.
fn check_cancelled_io() -> Result<()> {
    if crate::signal::cancelled() {
        bail!("interrupted before the next mutable step");
    }
    Ok(())
}

fn devices() -> Result<()> {
    let mut mux = Usbmuxd::connect()?;
    let devices = mux.list_devices()?;
    if devices.is_empty() {
        println!("No attached devices.");
        return Ok(());
    }
    for device in devices {
        print!("{}", device.udid);
        if let Ok(connected) = ConnectedDevice::discover(Some(&device.udid)) {
            let info = connected.device_info();
            print!("\t{}\tiOS {}\t{}", info.name, info.ios, info.udid);
        }
        print!("\t{}", match device.transport {
            Transport::Usb => "USB",
            Transport::Network(_) => "Wi-Fi",
        });
        let trusted = mux.pair_record(&device.udid).is_ok();
        println!("\t{}", if trusted { "paired" } else { "not trusted — unlock and choose Trust" });
    }
    Ok(())
}

fn device_status(device_udid: Option<&str>) -> Result<()> {
    let device = ConnectedDevice::discover(device_udid)?;
    let info = device.device_info();
    println!("{}", info.name);
    println!("\tUDID: {}", info.udid);
    println!("\tiOS: {}", info.ios);
    if let Some(model) = &info.model {
        println!("\tModel: {model}");
    }
    println!("\tStatus: connected and paired over {}", match device.transport() {
        Transport::Usb => "USB",
        Transport::Network(_) => "Wi-Fi",
    });
    Ok(())
}

fn reveal_developer_mode(device_udid: Option<&str>) -> Result<(), AppError> {
    check_cancelled()?;
    let mut device = ConnectedDevice::discover(device_udid).map_err(|e| AppError::new(3, e))?;
    let stream = device.amfi_stream().map_err(|e| AppError::new(3, e))?;
    let mut client = crate::device::amfi::Amfi::new(stream);
    client.reveal().map_err(|e| AppError::new(3, e))?;
    println!("Requested the Developer Mode toggle; check Settings > Privacy & Security.");
    Ok(())
}

fn device_battery(device_udid: Option<&str>, json: bool) -> Result<(), AppError> {
    check_cancelled()?;
    let mut device = ConnectedDevice::discover(device_udid).map_err(|e| AppError::new(3, e))?;
    let value = {
        let stream = device.diagnostics_stream().map_err(|e| AppError::new(3, e))?;
        let mut client = crate::device::diagnostics::Diagnostics::new(stream);
        client.gas_gauge().map_err(|e| AppError::new(3, e))?
    };
    match value {
        Some(value) => {
            let output = crate::settings::value_to_json(&value);
            if json {
                println!("{}", serde_json::to_string_pretty(&output).map_err(|e| AppError::new(1, e))?);
            } else {
                println!("{output}");
            }
        }
        None => {
            if json {
                println!("null");
            } else {
                println!("The phone did not report gas-gauge data.");
            }
        }
    }
    Ok(())
}

fn settings_list(device_udid: Option<&str>, json: bool) -> Result<(), AppError> {
    check_cancelled()?;
    let mut device = ConnectedDevice::discover(device_udid).map_err(|e| AppError::new(3, e))?;
    let mut capabilities = crate::settings::probe_all(device.lockdown()).map_err(|e| AppError::new(3, e))?;
    let core = crate::coredevice::CoreDevice::open(&mut device).map_err(|e| AppError::new(3, e))?;
    match crate::coredevice::configuration::Configuration::open(&core) {
        Ok(mut configuration) => capabilities.extend(
            crate::settings::probe_coredevice(&mut configuration).map_err(|e| AppError::new(3, e))?,
        ),
        Err(error) => capabilities.extend(crate::settings::coredevice_unavailable(&format!(
            "configuration service unavailable on this phone: {error:#}"
        ))),
    }
    if json {
        println!("{}", serde_json::to_string_pretty(&capabilities).map_err(|e| AppError::new(1, e))?);
    } else {
        print!("{}", crate::settings::render_text(&capabilities));
    }
    Ok(())
}

fn settings_get(device_udid: Option<&str>, key: &str, json: bool) -> Result<(), AppError> {
    check_cancelled()?;
    let Some(definition) = crate::settings::definition(key) else {
        return Err(AppError::new(
            2,
            anyhow::anyhow!("{}", crate::cli::usage_error(&["settings", "get"], format!("unknown setting '{key}'"))),
        ));
    };
    let value = if definition.transport == crate::settings::Transport::CoreDevice {
        let mut device = ConnectedDevice::discover(device_udid).map_err(|e| AppError::new(3, e))?;
        let core = crate::coredevice::CoreDevice::open(&mut device).map_err(|e| AppError::new(3, e))?;
        let mut configuration = crate::coredevice::configuration::Configuration::open(&core)
            .map_err(|e| AppError::new(3, e))?;
        configuration.read(key).map_err(|e| AppError::new(3, e))?
    } else {
        let mut device = ConnectedDevice::discover(device_udid).map_err(|e| AppError::new(3, e))?;
        crate::settings::read(key, device.lockdown()).map_err(|e| AppError::new(3, e))?
    };
    if json {
        println!("{}", serde_json::to_string(&value).map_err(|e| AppError::new(1, e))?);
    } else {
        match value {
            serde_json::Value::String(text) => println!("{text}"),
            other => println!("{other}"),
        }
    }
    Ok(())
}

fn settings_set(device_udid: Option<&str>, key: &str, value: &str, json: bool) -> Result<(), AppError> {
    check_cancelled()?;
    let Some(definition) = crate::settings::definition(key) else {
        return Err(AppError::new(
            2,
            anyhow::anyhow!("{}", crate::cli::usage_error(&["settings", "set"], format!("unknown setting '{key}'"))),
        ));
    };
    if !definition.write_evidence {
        return Err(AppError::new(
            2,
            anyhow::anyhow!("{}", crate::cli::usage_error(&["settings", "set"], format!("{key} is read-only"))),
        ));
    }
    let outcome = if definition.transport == crate::settings::Transport::CoreDevice {
        let mut device = ConnectedDevice::discover(device_udid).map_err(|e| AppError::new(3, e))?;
        let core = crate::coredevice::CoreDevice::open(&mut device).map_err(|e| AppError::new(3, e))?;
        let mut configuration = crate::coredevice::configuration::Configuration::open(&core)
            .map_err(|e| AppError::new(3, e))?;
        configuration.write(key, value).map_err(|e| AppError::new(3, e))?
    } else {
        let mut writer = ConnectedDevice::discover(device_udid).map_err(|e| AppError::new(3, e))?;
        let mut verifier = ConnectedDevice::discover(device_udid).map_err(|e| AppError::new(3, e))?;
        crate::settings::apply(key, value, writer.lockdown(), verifier.lockdown())
            .map_err(|e| AppError::new(3, e))?
    };
    check_cancelled()?;
    if json {
        println!("{}", serde_json::to_string_pretty(&outcome).map_err(|e| AppError::new(1, e))?);
    } else {
        println!("{}\toriginal: {}", outcome.id, outcome.original);
        println!("{}\trequested: {}", outcome.id, outcome.requested);
        println!("{}\tobserved: {}", outcome.id, outcome.observed);
        println!("{}\tverified: {}", outcome.id, outcome.verified);
        if let Some(note) = &outcome.note {
            println!("{}\t{note}", outcome.id);
        }
    }
    let unverified_without_getter = outcome
        .note
        .as_deref()
        .is_some_and(|note| note.contains("no getter") || note.contains("readback verification is unavailable"));
    if outcome.applied && !outcome.verified && !unverified_without_getter {
        return Err(AppError::new(5, anyhow::anyhow!("{} was written but readback differs", key)));
    }
    Ok(())
}

fn screenshot(path: &std::path::Path, format: &str, device_udid: Option<&str>) -> Result<(), AppError> {
    check_cancelled()?;
    if !matches!(format, "png" | "jpeg") {
        return Err(AppError::new(
            2,
            anyhow::anyhow!("{}", crate::cli::usage_error(&["screenshot"], format!("--format must be png or jpeg, got {format:?}"))),
        ));
    }
    if path.is_dir() || path.is_symlink() {
        return Err(AppError::new(
            2,
            anyhow::anyhow!("screenshot destination must be a regular file path, not a directory or symlink"),
        ));
    }
    let mut device = ConnectedDevice::discover(device_udid).map_err(|e| AppError::new(3, e))?;
    let core = crate::coredevice::CoreDevice::open(&mut device).map_err(|e| AppError::new(3, e))?;
    let mut service = crate::coredevice::services::CoreService::open(
        &core,
        crate::coredevice::services::SCREENSHOT_SERVICE,
    )
    .map_err(|e| AppError::new(3, e))?;
    let bytes = service.screenshot(format).map_err(|e| AppError::new(3, e))?;
    check_cancelled()?;
    if !crate::coredevice::services::image_header_is_valid(&bytes, format) {
        return Err(AppError::new(3, anyhow::anyhow!("screenshot did not have a {format} header")));
    }
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let temporary = path.with_extension(format!("tmp-{}-{nanos}", std::process::id()));
    struct TempCapture(std::path::PathBuf);
    impl Drop for TempCapture {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
        }
    }
    let guard = TempCapture(temporary.clone());
    {
        use std::io::Write;
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temporary)
            .map_err(|e| AppError::new(1, e))?;
        file.write_all(&bytes).map_err(|e| AppError::new(1, e))?;
        file.sync_all().map_err(|e| AppError::new(1, e))?;
    }
    check_cancelled()?;
    std::fs::rename(&temporary, path).map_err(|e| AppError::new(1, e))?;
    if let Some(parent) = path.parent()
        && let Ok(directory) = std::fs::File::open(parent)
    {
        let _ = directory.sync_all();
    }
    drop(guard);
    println!("{}\t{} bytes\t{format}", path.display(), bytes.len());
    Ok(())
}

fn clipboard_get(device_udid: Option<&str>) -> Result<(), AppError> {
    check_cancelled()?;
    let mut device = ConnectedDevice::discover(device_udid).map_err(|e| AppError::new(3, e))?;
    let core = crate::coredevice::CoreDevice::open(&mut device).map_err(|e| AppError::new(3, e))?;
    let mut service = crate::coredevice::services::CoreService::open(
        &core,
        crate::coredevice::services::PASTEBOARD_SERVICE,
    )
    .map_err(|e| AppError::new(3, e))?;
    match service.clipboard_get().map_err(|e| AppError::new(3, e))? {
        Some(text) => println!("{text}"),
        None => println!("The phone reported no text on its clipboard."),
    }
    Ok(())
}

fn clipboard_set(device_udid: Option<&str>, text: &str) -> Result<(), AppError> {
    check_cancelled()?;
    let mut device = ConnectedDevice::discover(device_udid).map_err(|e| AppError::new(3, e))?;
    let core = crate::coredevice::CoreDevice::open(&mut device).map_err(|e| AppError::new(3, e))?;
    let mut service = crate::coredevice::services::CoreService::open(
        &core,
        crate::coredevice::services::PASTEBOARD_SERVICE,
    )
    .map_err(|e| AppError::new(3, e))?;
    service.clipboard_set(text).map_err(|e| AppError::new(3, e))?;
    check_cancelled()?;
    let observed = {
        let mut verifier_device = ConnectedDevice::discover(device_udid).map_err(|e| AppError::new(3, e))?;
        let verifier_core = crate::coredevice::CoreDevice::open(&mut verifier_device)
            .map_err(|e| AppError::new(3, e))?;
        let mut verifier = crate::coredevice::services::CoreService::open(
            &verifier_core,
            crate::coredevice::services::PASTEBOARD_SERVICE,
        )
        .map_err(|e| AppError::new(3, e))?;
        verifier.clipboard_get().map_err(|e| AppError::new(3, e))?
    };
    if observed.as_deref() != Some(text) {
        return Err(AppError::new(5, anyhow::anyhow!("clipboard write was not confirmed by readback")));
    }
    println!("Clipboard set and read back ({} bytes).", text.len());
    Ok(())
}

fn app_list(device_udid: Option<&str>, json: bool) -> Result<(), AppError> {
    check_cancelled()?;
    let mut device = ConnectedDevice::discover(device_udid).map_err(|e| AppError::new(3, e))?;
    let core = crate::coredevice::CoreDevice::open(&mut device).map_err(|e| AppError::new(3, e))?;
    let mut service = crate::coredevice::services::CoreService::open(
        &core,
        crate::coredevice::services::APP_SERVICE,
    )
    .map_err(|e| AppError::new(3, e))?;
    let value = crate::coredevice::xpc::to_json(&service.app_list().map_err(|e| AppError::new(3, e))?);
    if json {
        println!("{}", serde_json::to_string_pretty(&value).map_err(|e| AppError::new(1, e))?);
    } else {
        match value {
            serde_json::Value::Array(items) => {
                for item in items {
                    println!("{item}");
                }
            }
            other => println!("{other}"),
        }
    }
    Ok(())
}

fn app_launch(device_udid: Option<&str>, bundle_id: &str) -> Result<(), AppError> {
    check_cancelled()?;
    let mut device = ConnectedDevice::discover(device_udid).map_err(|e| AppError::new(3, e))?;
    let core = crate::coredevice::CoreDevice::open(&mut device).map_err(|e| AppError::new(3, e))?;
    let mut service = crate::coredevice::services::CoreService::open(
        &core,
        crate::coredevice::services::APP_SERVICE,
    )
    .map_err(|e| AppError::new(3, e))?;
    let token = service.app_launch(bundle_id).map_err(|e| AppError::new(3, e))?;
    println!("{}", crate::coredevice::xpc::to_json(&token));
    println!("Launch accepted; app-visible effect was not verified.");
    Ok(())
}

fn orientation_rotate(device_udid: Option<&str>, direction: &str) -> Result<(), AppError> {
    check_cancelled()?;
    if !matches!(direction, "left" | "right") {
        return Err(AppError::new(
            2,
            anyhow::anyhow!("{}", crate::cli::usage_error(&["orientation", "rotate"], format!("rotation must be left or right, got {direction:?}"))),
        ));
    }
    let mut device = ConnectedDevice::discover(device_udid).map_err(|e| AppError::new(3, e))?;
    let core = crate::coredevice::CoreDevice::open(&mut device).map_err(|e| AppError::new(3, e))?;
    let mut service = crate::coredevice::services::CoreService::open(
        &core,
        crate::coredevice::services::ORIENTATION_SERVICE,
    )
    .map_err(|e| AppError::new(3, e))?;
    let state = service.orientation_rotate(direction).map_err(|e| AppError::new(3, e))?;
    println!("{}", crate::coredevice::xpc::to_json(&state));
    Ok(())
}

fn springboard_icons(device_udid: Option<&str>, json: bool) -> Result<(), AppError> {
    check_cancelled()?;
    let mut device = ConnectedDevice::discover(device_udid).map_err(|e| AppError::new(3, e))?;
    let stream = device.springboard_stream().map_err(|e| AppError::new(3, e))?;
    let mut client = crate::device::springboard::SpringBoard::new(stream);
    let value = client.icon_state().map_err(|e| AppError::new(3, e))?;
    let output = crate::settings::value_to_json(&value);
    if json {
        println!("{}", serde_json::to_string_pretty(&output).map_err(|e| AppError::new(1, e))?);
    } else {
        println!("{output}");
    }
    Ok(())
}

fn hid_tap(device_udid: Option<&str>, x: &str, y: &str) -> Result<(), AppError> {
    let parse = |label: &str, text: &str| -> Result<u16, AppError> {
        text.parse::<u16>().map_err(|_| {
            AppError::new(
                2,
                anyhow::anyhow!(
                    "{}",
                    crate::cli::usage_error(&["hid", "tap"], format!("{label} must be 0-65535, got {text:?}"))
                ),
            )
        })
    };
    let x = parse("X", x)?;
    let y = parse("Y", y)?;
    check_cancelled()?;
    let mut device = ConnectedDevice::discover(device_udid).map_err(|e| AppError::new(3, e))?;
    let mut session = crate::coredevice::hid::DisplaySession::open(&mut device)
        .map_err(|e| AppError::new(3, e))?;
    session.tap(x, y).map_err(|e| AppError::new(3, e))?;
    check_cancelled()?;
    session.stop().map_err(|e| AppError::new(3, e))?;
    println!("Tap sent at {x},{y} inside an active display session; no independent effect check is available.");
    Ok(())
}

fn shortcuts_run(
    device_udid: Option<&str>,
    name: &str,
    input: &str,
    bundle: &str,
) -> Result<(), AppError> {
    check_cancelled()?;
    let url = crate::coredevice::services::shortcuts_url(name, input);
    let mut device = ConnectedDevice::discover(device_udid).map_err(|e| AppError::new(3, e))?;
    let core = crate::coredevice::CoreDevice::open(&mut device).map_err(|e| AppError::new(3, e))?;
    let mut service = crate::coredevice::services::CoreService::open(
        &core,
        crate::coredevice::services::APP_SERVICE,
    )
    .map_err(|e| AppError::new(3, e))?;
    let token = service.launch_url(bundle, &url).map_err(|e| AppError::new(3, e))?;
    println!("URL: {url}");
    println!("{}", crate::coredevice::xpc::to_json(&token));
    println!("Launch accepted; shortcut completion and any setting change were not verified.");
    Ok(())
}

fn coredevice_probe(device_udid: Option<&str>, json: bool) -> Result<(), AppError> {
    check_cancelled()?;
    let mut device = ConnectedDevice::discover(device_udid).map_err(|e| AppError::new(3, e))?;
    let core = crate::coredevice::CoreDevice::open(&mut device).map_err(|e| AppError::new(3, e))?;
    #[derive(serde::Serialize)]
    struct Report<'a> {
        udid: &'a str,
        host_uuid: String,
        rsd_uuid: Option<&'a str>,
        services: &'a std::collections::BTreeMap<String, u16>,
    }
    let report = Report {
        udid: core.rsd().udid.as_str(),
        host_uuid: core.host_uuid().to_string(),
        rsd_uuid: core.rsd().uuid.as_deref(),
        services: core.services(),
    };
    if json {
        println!("{}", serde_json::to_string_pretty(&report).map_err(|e| AppError::new(1, e))?);
    } else {
        println!("Device {}", report.udid);
        println!("\tHost UUID: {}", report.host_uuid);
        println!("\tRSD UUID: {}", report.rsd_uuid.unwrap_or("unknown"));
        println!("\tServices: {}", report.services.len());
        for (name, port) in report.services {
            println!("\t{name}\t{port}");
        }
    }
    Ok(())
}

fn require_ios_27(version: &str) -> Result<()> {
    let major = version.split('.').next().and_then(|part| part.parse::<u32>().ok());
    ensure!(major == Some(27), "iOS {version} is not supported; this tool supports iOS 27 only");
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
    require_ios_27(&device.device_info().ios).map_err(|e| AppError::new(3, e))?;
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

    if !snapshot.out_of_scope.is_empty() {
        println!("Leaving {} out-of-scope library row(s) untouched (cloud, subscription or purchased items; the local sync protocol cannot manage them).", snapshot.out_of_scope.len());
    }
    if should_initialize(dry_run, snapshot.state.is_uninitialized()) {
        println!("Genuinely new Music library: establishing a stable identity and hidden playlist.");
        initialize(&mut device, &mut afc)
            .map_err(|e| AppError::new(5, e))?;
        let (_refresh_capture, refreshed) = Catalogue::capture(&mut afc, &scratch)
            .map_err(|e| AppError::new(4, e))?;
        snapshot = refreshed;
        if snapshot.state.is_uninitialized() {
            return Err(AppError::new(5, anyhow::anyhow!("initialization did not establish a library identity")));
        }
        println!("Library {} initialized; continuing with the source sync.", snapshot.identity.library_id);
    } else if dry_run && snapshot.state.is_uninitialized() {
        println!("Dry run: an uninitialized Music library would be initialized by the first real sync.");
    }
    store.bind(&udid, &source_root.to_string_lossy(), &snapshot.identity.library_id)
        .map_err(|e| AppError::new(4, e))?;
    device_state.source_root = source_root.to_string_lossy().into_owned();
    device_state.library_id = snapshot.identity.library_id.clone();

    let mut previous_mutations = usize::MAX;
    loop {
        check_cancelled()?;
        let (_capture, snapshot) = Catalogue::capture(&mut afc, &scratch)
            .map_err(|e| AppError::new(4, e))?;
        let scan = source::scan(&source_root, &cached.files, verify)
            .map_err(|e| AppError::new(4, e))?;
        println!("Scanned {} source files ({} skipped, {} cache hits, {} hashed).",
            scan.files.len(), scan.ignored, scan.cache_hits, scan.files_hashed);

        let device_digests = if verify || needs_cold_comparison(&scan, &device_state) {
            hash_installed_audio(&mut afc, &snapshot, &device_state, verify)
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
            let recovered = crate::state::settle_noop(&mut device_state, false);
            device_state.files = scan.files.iter()
                .map(|file| (file.relative_path.clone(), file.to_cached()))
                .collect();
            cached.files = device_state.files.clone();
            write_cache(&cache_path, &cached)?;
            store.state.devices.insert(udid.clone(), device_state.clone());
            store.commit().map_err(|e| AppError::new(5, e))?;
            if recovered {
                println!("Recovered the pending session: the phone already mirrors the source.");
            } else {
                println!("Nothing to do: the phone already mirrors the source.");
            }
            return Ok(());
        }

        let mutations = plan.actions.iter().filter(|action| !matches!(action, Action::Keep { .. })).count();
        if mutations >= previous_mutations {
            return Err(AppError::new(5, anyhow::anyhow!("sync made no progress; refusing to replay a stalled plan")));
        }
        previous_mutations = mutations;
        let chunk = plan.chunk(MAX_OPS_PER_SESSION).map_err(|e| AppError::new(5, e))?;

        let identity = CatalogIdentity {
            database_pid: snapshot.database_pid,
            primary_container_pid: snapshot.primary_container_pid,
            media_anchor: snapshot.media_anchor,
        };
        let timestamp = SystemTime::now();
        let operation = build_operation(identity, timestamp, &chunk, &scan)
            .map_err(|e| AppError::new(5, e))?;
        let digest = hex(sha256(&operation));

        let pending = PendingSession {
            id: format!("{:016x}", timestamp.duration_since(UNIX_EPOCH).context("clock before epoch")?.as_nanos() as u64),
            anchor: snapshot.media_anchor,
            operation_sha256: digest,
            started: true,
            targets: pending_targets(&chunk),
        };
        device_state.pending = Some(pending);
        store.state.devices.insert(udid.clone(), device_state.clone());
        store.commit().map_err(|e| AppError::new(5, e))?;

        let result = crate::device::sync_lock::with_sync_lock(&mut afc, |afc| {
            cleanup_own_staging(afc, &device_state)?;
            apply(
                &mut device,
                ApplyContext {
                    afc,
                    operation: &operation,
                    identity,
                    library_id: &snapshot.identity.library_id,
                    plan: &chunk,
                    scan: &scan,
                    device_state: &mut device_state,
                },
            )?;
            observe_convergence(afc, &scratch, &chunk, &scan)
        });
        match result {
            Ok(()) => {
                update_bindings(&mut device_state, &scan, &chunk);
                device_state.pending = None;
                store.state.devices.insert(udid.clone(), device_state.clone());
                store.commit().map_err(|e| AppError::new(5, e))?;
                cached.files = device_state.files.clone();
                write_cache(&cache_path, &cached)?;
                println!("Applied {} of {} planned changes.", chunk.actions.len(), plan.actions.len());
            }
            Err(error) => {
                store.state.devices.insert(udid.clone(), device_state.clone());
                let _ = store.commit();
                return Err(AppError::new(5, error));
            }
        }
    }
}

fn should_initialize(dry_run: bool, uninitialized: bool) -> bool {
    uninitialized && !dry_run
}

fn needs_cold_comparison(scan: &SourceSnapshot, state: &DeviceState) -> bool {
    scan.files.iter().any(|file| {
        state.files.get(&file.relative_path)
            .and_then(|cached| cached.sync_id)
            .is_none()
    })
}

/// Observed digests of installed audio. With `verify`, every in-scope track is
/// hashed, including tracks already bound in state. A bound track whose file
/// is missing gets an empty digest so the planner replaces it.
fn hash_installed_audio(
    afc: &mut crate::device::afc::Afc,
    snapshot: &crate::catalogue::Snapshot,
    state: &DeviceState,
    verify: bool,
) -> Result<BTreeMap<u64, String>> {
    let bound: std::collections::BTreeSet<u64> = state.files.values().filter_map(|c| c.sync_id).collect();
    let mut digests = BTreeMap::new();
    for track in &snapshot.tracks {
        if (!verify && bound.contains(&track.sync_id))
            || track.path.is_empty()
            || track.file_size > MAX_AUDIO as u64
        {
            continue;
        }
        if !afc.exists(&track.path)? {
            if verify && bound.contains(&track.sync_id) {
                digests.insert(track.sync_id, String::new());
            }
            continue;
        }
        digests.insert(track.sync_id, afc.hash_file(&track.path, MAX_AUDIO)?);
    }
    Ok(digests)
}

fn build_operation(identity: CatalogIdentity, timestamp: SystemTime, plan: &Plan, scan: &SourceSnapshot) -> Result<Vec<u8>> {
    let files: BTreeMap<&str, &SourceFile> = scan.files.iter().map(|f| (f.relative_path.as_str(), f)).collect();
    let mut deletes = Vec::new();
    let mut repairs: Vec<(u64, crate::atc::metadata::TrackWire<'_>)> = Vec::new();
    let mut inserts = Vec::new();
    for action in &plan.actions {
        match action {
            Action::Remove { sync_id, .. } => deletes.push(*sync_id),
            Action::Replace { old_sync_id, relative, sync_id, album_pid, artist_pid, .. } => {
                deletes.push(*old_sync_id);
                let file = *files.get(relative.as_str())
                    .with_context(|| format!("planned source file {relative} is missing"))?;
                inserts.push(plan::wire_for(file, *sync_id, *album_pid, *artist_pid,
                    Some(file.artwork_checksum), Some(artwork_cache_id(file))));
            }
            Action::MetadataRepair { relative, sync_id, album_pid, artist_pid } => {
                let file = *files.get(relative.as_str())
                    .with_context(|| format!("planned source file {relative} is missing"))?;
                repairs.push((*sync_id, plan::wire_for(file, *sync_id, *album_pid, *artist_pid,
                    Some(file.artwork_checksum), Some(artwork_cache_id(file)))));
            }
            Action::Insert { relative, sync_id, album_pid, artist_pid, .. } => {
                let file = *files.get(relative.as_str())
                    .with_context(|| format!("planned source file {relative} is missing"))?;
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
                if let Some(extension) = std::path::Path::new(&target.permanent_path)
                    .extension()
                    .and_then(|extension| extension.to_str())
                {
                    let pre_rename = format!("Airlock/Media/{}.{}", target.asset_id, extension);
                    if afc.exists(&pre_rename)? {
                        afc.remove(&pre_rename)?;
                    }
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

struct ApplyContext<'a> {
    afc: &'a mut crate::device::afc::Afc,
    operation: &'a [u8],
    identity: CatalogIdentity,
    library_id: &'a str,
    plan: &'a Plan,
    scan: &'a SourceSnapshot,
    device_state: &'a mut DeviceState,
}

fn apply(device: &mut ConnectedDevice, context: ApplyContext<'_>) -> Result<()> {
    let stream = device.atc(ATC_TIMEOUT)?;
    let host_name = device.device_info().name.clone();
    apply_with_stream(stream, &host_name, context)
}

/// The transport seam used by offline fault-injection tests: an ATC session
/// opened on a socket pair instead of a real service connection.
fn apply_with_stream(
    stream: crate::device::stream::Stream,
    host_name: &str,
    context: ApplyContext<'_>,
) -> Result<()> {
    let ApplyContext { afc, operation, identity, library_id, plan, scan, device_state } = context;
    let atc_client = atc::Client::new(stream);
    let mut session = atc_client.connect(library_id, host_name, identity.media_anchor)?;
    check_cancelled_io()?;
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
            check_cancelled_io()?;
            let sync_id = request.asset_id.parse::<u64>().context("phone returned a non-numeric AssetID")?;
            let file = by_id.get(&sync_id).copied();
            let mut completed_path = None;
            if let Some(file) = file {
                if request.parts & atc::PART_AUDIO != 0 {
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
                    check_cancelled_io()?;
                    afc.write_new(&staged, &bytes, MAX_AUDIO)?;
                    let written = afc.hash_file(&staged, MAX_AUDIO)?;
                    ensure!(written == file.digest, "staged audio for {} failed host-side verification", file.relative_path);
                    completed_path = Some(plan.actions.iter().find_map(|action| match action {
                        Action::Insert { sync_id: id, path, .. } | Action::Replace { sync_id: id, path, .. }
                            if *id == sync_id => Some(path.clone()),
                        _ => None,
                    }).context("no permanent path for an inserted asset")?);
                    afc.rename(&staged, &format!("Airlock/Media/{}", request.asset_id))?;
                }
                if request.parts & atc::PART_ARTWORK != 0 {
                    let cached_art = device_state.files.get(&file.relative_path)
                        .and_then(|entry| source::cover_bytes(entry).ok())
                        .filter(|bytes| !bytes.is_empty());
                    let bytes = file.cover.as_ref().map(|cover| cover.bytes.as_slice())
                        .or(cached_art.as_deref());
                    if let Some(bytes) = bytes {
                        let path = format!("Airlock/Media/Artwork/{}", request.asset_id);
                        afc.write_new(&path, bytes, MAX_ARTWORK)?;
                    }
                    if completed_path.is_none() {
                        completed_path = Some(String::new());
                    }
                }
            }
            check_cancelled_io()?;
            if let Some(path) = completed_path {
                session.complete_asset(&request.asset_id, &path)?;
            } else {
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
        check_cancelled_io()?;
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
            Action::MetadataRepair { relative, sync_id, .. } => {
                if let Some(file) = scan.files.iter().find(|f| &f.relative_path == relative) {
                    let mut cached = file.to_cached();
                    cached.sync_id = Some(*sync_id);
                    cached.permanent_path = state.files.get(relative).and_then(|entry| entry.permanent_path.clone());
                    cached.installed_digest = Some(file.digest.clone());
                    state.files.insert(relative.clone(), cached);
                }
            }
            Action::Remove { sync_id, .. } => {
                state.files.retain(|_, cached| cached.sync_id != Some(*sync_id));
            }
            Action::Keep { relative, sync_id } => {
                let permanent = state.files.values()
                    .find(|cached| cached.sync_id == Some(*sync_id))
                    .and_then(|cached| cached.permanent_path.clone());
                state.files.retain(|path, cached| path == relative || cached.sync_id != Some(*sync_id));
                if let Some(file) = scan.files.iter().find(|f| &f.relative_path == relative) {
                    let mut cached = file.to_cached();
                    cached.sync_id = Some(*sync_id);
                    cached.permanent_path = permanent;
                    cached.installed_digest = Some(file.digest.clone());
                    state.files.insert(relative.clone(), cached);
                }
            }
        }
    }
}

fn observe_convergence(
    afc: &mut crate::device::afc::Afc,
    scratch: &Path,
    plan: &Plan,
    scan: &SourceSnapshot,
) -> Result<()> {
    let mut last = None;
    for attempt in 0..3 {
        if attempt > 0 {
            std::thread::sleep(Duration::from_millis(200));
        }
        let (_capture, observed) = Catalogue::capture(afc, scratch)?;
        match verify_catalogue(&observed, plan, scan).and_then(|()| verify_assets(afc, plan, scan)) {
            Ok(()) => return Ok(()),
            Err(error) => last = Some(error),
        }
    }
    Err(last.context("convergence observation failed")?)
}

fn verify_catalogue(observed: &Snapshot, plan: &Plan, scan: &SourceSnapshot) -> Result<()> {
    let tracks: BTreeMap<u64, &Track> = observed.tracks.iter().map(|track| (track.sync_id, track)).collect();
    let files: BTreeMap<&str, &SourceFile> = scan.files.iter().map(|file| (file.relative_path.as_str(), file)).collect();
    for action in &plan.actions {
        match action {
            Action::Insert { relative, sync_id, path, .. }
            | Action::Replace { relative, sync_id, path, .. } => {
                let track = tracks.get(sync_id).with_context(|| format!("inserted track {sync_id} is absent from the observed catalogue"))?;
                ensure!(track.path == *path, "inserted track {sync_id} has an unexpected installed path");
                let file = *files.get(relative.as_str())
                    .with_context(|| format!("planned source file {relative} is missing"))?;
                ensure!(track.file_size == file.file_size, "inserted track {sync_id} has an unexpected size");
            }
            Action::MetadataRepair { relative, sync_id, .. } => {
                let track = tracks.get(sync_id).with_context(|| format!("repaired track {sync_id} is absent from the observed catalogue"))?;
                let file = *files.get(relative.as_str())
                    .with_context(|| format!("planned source file {relative} is missing"))?;
                ensure!(plan::metadata_matches(file, track), "track {sync_id} metadata did not converge");
            }
            Action::Remove { sync_id, .. } => {
                ensure!(!tracks.contains_key(sync_id), "deleted track {sync_id} is still present in the observed catalogue");
            }
            Action::Keep { .. } => {}
        }
    }
    Ok(())
}

fn verify_assets(afc: &mut crate::device::afc::Afc, plan: &Plan, scan: &SourceSnapshot) -> Result<()> {
    let files: BTreeMap<&str, &SourceFile> = scan.files.iter().map(|file| (file.relative_path.as_str(), file)).collect();
    for action in &plan.actions {
        if let Action::Insert { relative, path, .. } | Action::Replace { relative, path, .. } = action {
            let installed = afc.file_size(path).with_context(|| format!("installed asset {path} is unreadable"))?;
            let file = *files.get(relative.as_str())
                .with_context(|| format!("planned source file {relative} is missing"))?;
            ensure!(installed == file.file_size, "installed asset {path} has {installed} bytes, expected {}", file.file_size);
        }
    }
    Ok(())
}

fn initialize(device: &mut ConnectedDevice, afc: &mut crate::device::afc::Afc) -> Result<()> {
    for folder in ["iTunes_Control", "iTunes_Control/iTunes", "iTunes_Control/Sync", "iTunes_Control/Sync/Media"] {
        afc.ensure_dir(folder)?;
    }
    let prefs_path = "iTunes_Control/iTunes/iTunesPrefs";
    let identity = if afc.exists(prefs_path)? {
        crate::catalogue::parse_prefs(&afc.read_file(prefs_path, 4096)?)?
    } else {
        let (catalog_id, user_id) = (random_id()?, random_id()?);
        let (prefs, identity) = crate::catalogue::new_identity(catalog_id, user_id)?;
        afc.write_new(prefs_path, &prefs, 4096)?;
        identity
    };
    let database_pid = random_id()?;
    let playlist_pid = random_id()?;
    let operation = metadata::first_session(database_pid, playlist_pid, &device.device_info().name, SystemTime::now())?;
    let atc = atc::Client::new(device.atc(ATC_TIMEOUT)?);
    let mut session = atc.connect(&identity.library_id, &device.device_info().name, 0)?;
    session.stage_metadata(afc, &operation)?;
    session.finish_metadata()?;
    session.wait_finished()?;
    Ok(())
}

fn random_id() -> Result<u64> {
    let mut bytes = [0u8; 8];
    use std::io::Read;
    std::fs::File::open("/dev/random")?.read_exact(&mut bytes)?;
    let id = u64::from_le_bytes(bytes) & (i64::MAX as u64);
    Ok(if id == 0 { 1 } else { id })
}

fn load_cache(path: &Path) -> Result<SourceCache> {
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(SourceCache::default()),
        Err(error) => return Err(error).with_context(|| format!("reading source cache from {}", path.display())),
    };
    Ok(serde_json::from_slice(&bytes).unwrap_or_default())
}

fn write_cache(path: &Path, cache: &SourceCache) -> Result<()> {
    crate::state::write_atomic(path, &serde_json::to_vec_pretty(cache)?)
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{device::{afc::{self, Afc}, stream::Stream}, plan::Counts};
    use std::{
        collections::HashMap,
        io::{Read, Write},
        os::unix::net::UnixStream,
        sync::{Arc, Mutex},
    };

    #[test]
    fn random_ids_fit_signed_sqlite_columns() {
        for _ in 0..100 {
            let id = random_id().unwrap();
            assert!(id > 0 && id <= i64::MAX as u64);
        }
    }

    #[test]
    fn only_ios_27_is_supported() {
        assert!(require_ios_27("27.0").is_ok());
        assert!(require_ios_27("27.2.1").is_ok());
        assert!(require_ios_27("26.4").is_err());
        assert!(require_ios_27("28.0").is_err());
        assert!(require_ios_27("unknown").is_err());
    }

    struct TempDir(std::path::PathBuf);
    impl TempDir {
        fn new(tag: &str) -> Self {
            static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
            let nonce = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!("iphone-fault-{tag}-{}-{nonce}", std::process::id()));
            let _ = std::fs::remove_dir_all(&path);
            std::fs::create_dir_all(&path).unwrap();
            Self(path)
        }
    }
    impl Drop for TempDir {
        fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); }
    }

    fn words(header: &[u8]) -> [u64; 5] {
        std::array::from_fn(|i| u64::from_le_bytes(header[i * 8..(i + 1) * 8].try_into().unwrap()))
    }

    fn afc_frame(sequence: u64, opcode: u64, header_payload: &[u8], payload: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        for word in [
            afc::MAGIC,
            (40 + header_payload.len() + payload.len()) as u64,
            (40 + header_payload.len()) as u64,
            sequence,
            opcode,
        ] {
            out.extend_from_slice(&word.to_le_bytes());
        }
        out.extend_from_slice(header_payload);
        out.extend_from_slice(payload);
        out
    }

    fn status(sequence: u64, code: u64) -> Vec<u8> {
        afc_frame(sequence, 1, &code.to_le_bytes(), &[])
    }

    /// In-memory AFC peer. `fail_open` makes FileOpen on a matching path
    /// return an error, which injects a fault at a precise protocol step.
    fn serve_afc(mut phone: UnixStream, fail_open: Option<String>, events: Arc<Mutex<Vec<String>>>) {
        let mut files: HashMap<String, Vec<u8>> = HashMap::new();
        let mut descriptors: HashMap<u64, String> = HashMap::new();
        let mut next_fd = 9u64;
        loop {
            let mut header = [0u8; 40];
            if phone.read_exact(&mut header).is_err() { break; }
            let [magic, entire, header_len, sequence, opcode] = words(&header);
            assert_eq!(magic, afc::MAGIC);
            let mut hp = vec![0u8; (header_len - 40) as usize];
            if phone.read_exact(&mut hp).is_err() { break; }
            let mut payload = vec![0u8; (entire - header_len) as usize];
            if phone.read_exact(&mut payload).is_err() { break; }
            let path = String::from_utf8_lossy(if opcode == 0x0d { &hp[8..] } else { &hp[..] })
                .trim_end_matches('\0').to_owned();
            let response = match opcode {
                0x0b => afc_frame(sequence, 0x0b, &[], b"Model\0Test\0"),
                0x0a => match files.get(&path) {
                    Some(bytes) => {
                        let mut info = b"st_size\0".to_vec();
                        info.extend_from_slice(bytes.len().to_string().as_bytes());
                        info.push(0);
                        afc_frame(sequence, 0x0a, &[], &info)
                    }
                    None => status(sequence, 8),
                },
                3 => {
                    let mut names = Vec::new();
                    for name in files.keys().filter(|name| name.starts_with(&path) && **name != path) {
                        names.extend_from_slice(name.as_bytes());
                        names.push(0);
                    }
                    afc_frame(sequence, 3, &[], &names)
                }
                9 => status(sequence, 0),
                0x0d => {
                    if fail_open.as_deref().is_some_and(|fault| path.contains(fault)) {
                        status(sequence, 10)
                    } else {
                        let fd = next_fd;
                        next_fd += 1;
                        descriptors.insert(fd, path.clone());
                        events.lock().unwrap().push(format!("open:{path}"));
                        files.entry(path).or_default();
                        afc_frame(sequence, 0x0d, &fd.to_le_bytes(), &[])
                    }
                }
                0x10 => {
                    if let Some(fd) = hp.get(..8).and_then(|s| s.try_into().ok()).map(u64::from_le_bytes)
                        && let Some(path) = descriptors.get(&fd).cloned() {
                            files.entry(path).or_default().extend_from_slice(&payload);
                    }
                    status(sequence, 0)
                }
                0x15 => status(sequence, 0),
                0x14 => {
                    if let Some(fd) = hp.get(..8).and_then(|s| s.try_into().ok()).map(u64::from_le_bytes) {
                        descriptors.remove(&fd);
                    }
                    status(sequence, 0)
                }
                0x0f => {
                    let fd = hp.get(..8).and_then(|s| s.try_into().ok()).map(u64::from_le_bytes).unwrap_or(0);
                    let length = hp.get(8..16).and_then(|s| s.try_into().ok()).map(u64::from_le_bytes).unwrap_or(0) as usize;
                    let bytes = descriptors.get(&fd).and_then(|path| files.get(path)).cloned().unwrap_or_default();
                    afc_frame(sequence, 0x0f, &[], &bytes[..bytes.len().min(length)])
                }
                0x18 => {
                    let parts: Vec<&[u8]> = hp.split(|b| *b == 0).filter(|p| !p.is_empty()).collect();
                    if parts.len() == 2 {
                        let from = String::from_utf8_lossy(parts[0]).into_owned();
                        let to = String::from_utf8_lossy(parts[1]).into_owned();
                        events.lock().unwrap().push(format!("rename:{from}->{to}"));
                        if let Some(bytes) = files.remove(&from) { files.insert(to, bytes); }
                    }
                    status(sequence, 0)
                }
                8 => { files.remove(&path); status(sequence, 0) }
                0x1b => status(sequence, 0),
                other => panic!("unexpected AFC opcode {other}"),
            };
            if phone.write_all(&response).is_err() { break; }
        }
    }

    fn atc_frame(value: &plist::Value) -> Vec<u8> {
        let mut payload = Vec::new();
        value.to_writer_binary(&mut payload).unwrap();
        let mut out = (payload.len() as u32).to_le_bytes().to_vec();
        out.extend_from_slice(&payload);
        out
    }

    fn atc_read(stream: &mut UnixStream) -> Result<plist::Value> {
        let mut header = [0u8; 4];
        stream.read_exact(&mut header)?;
        let mut body = vec![0u8; u32::from_le_bytes(header) as usize];
        stream.read_exact(&mut body)?;
        Ok(plist::from_bytes(&body)?)
    }

    fn message(name: &str, session: u64, params: Option<plist::Value>) -> plist::Value {
        let mut root: plist::Dictionary = [
            ("Command", plist::Value::String(name.into())),
            ("Session", session.into()),
            ("Type", 0u64.into()),
            ("Id", 1u64.into()),
        ].into_iter().map(|(k, v)| (k.to_owned(), v)).collect();
        if let Some(params) = params { root.insert("Params".into(), params); }
        plist::Value::Dictionary(root)
    }

    fn dict<const N: usize>(entries: [(&str, plist::Value); N]) -> plist::Value {
        plist::Value::Dictionary(entries.into_iter().map(|(k, v)| (k.to_owned(), v)).collect())
    }

    #[derive(Clone, Copy)]
    enum AfterMetadata {
        SyncFinished,
        ManifestThenFinished,
        Disconnect,
    }

    /// Fake ATC peer: completes the handshake, then reacts to metadata as
    /// configured. `Disconnect` injects a drop after the phone committed.
    fn serve_atc(
        phone: UnixStream,
        after: AfterMetadata,
        asset_id: &str,
        parts: u64,
        completions: Arc<Mutex<Vec<String>>>,
    ) -> std::thread::JoinHandle<()> {
        let vectors: Vec<plist::Value> = plist::Value::from_reader(std::io::Cursor::new(include_bytes!(
            "../tests/fixtures/grappa-fixed-vectors.plist"
        ))).unwrap().into_array().unwrap();
        let reply = vectors[0].as_dictionary().unwrap()["reply"].as_data().unwrap().to_vec();
        let asset_id = asset_id.to_owned();
        std::thread::spawn(move || {
            let mut phone = phone;
            let _ = atc_read(&mut phone); // Ping
            let _ = phone.write_all(&atc_frame(&message("Pong", 1, None)));
            let caps = dict([("GrappaSupportInfo", dict([
                ("version", 1u64.into()), ("deviceType", 0u64.into()), ("protocolVersion", 1u64.into()),
            ]))]);
            let _ = phone.write_all(&atc_frame(&message("Capabilities", 2, Some(caps))));
            let mut allowed = plist::Dictionary::new();
            for key in ["ManualSync", "EducationModeEnabled", "AppRemovalAllowed", "AutoSync",
                "PurgeAllowed", "DataProtected", "AppInstallationAllowed", "SupportsFavorites"] {
                allowed.insert(key.into(), matches!(key, "ManualSync").into());
            }
            allowed.insert("DisabledAssetTypes".into(), plist::Value::Array(vec![]));
            let _ = phone.write_all(&atc_frame(&message("SyncAllowed", 2, Some(plist::Value::Dictionary(allowed)))));
            let _ = atc_read(&mut phone); // RequestingSync
            let anchors = dict([("Media", plist::Value::String("5".into())), ("Book", plist::Value::String("0".into()))]);
            let info = dict([("Grappa", plist::Value::Data(reply))]);
            let ready = dict([("DataclassAnchors", anchors), ("DeviceInfo", info)]);
            let _ = phone.write_all(&atc_frame(&message("ReadyForSync", 2, Some(ready))));
            let _ = atc_read(&mut phone); // FinishedSyncingMetadata
            match after {
                AfterMetadata::SyncFinished => {
                    let _ = phone.write_all(&atc_frame(&message("SyncFinished", 2, None)));
                }
                AfterMetadata::Disconnect => { let _ = phone.shutdown(std::net::Shutdown::Both); }
                AfterMetadata::ManifestThenFinished => {
                    let asset = dict([
                        ("AssetType", plist::Value::String("Music".into())),
                        ("IsDownload", true.into()),
                        ("AssetID", plist::Value::String(asset_id.clone())),
                        ("Variant", dict([("AssetParts", parts.into())])),
                    ]);
                    let manifest = dict([("AssetManifest", dict([("Media", plist::Value::Array(vec![asset]))]))]);
                    let _ = phone.write_all(&atc_frame(&message("AssetManifest", 2, Some(manifest))));
                    let mut finished = false;
                    loop {
                        let incoming = match atc_read(&mut phone) {
                            Ok(value) => value,
                            Err(_) => break,
                        };
                        if incoming.as_dictionary().and_then(|d| d.get("Command")).and_then(plist::Value::as_string) == Some("FileComplete") {
                            let path = incoming.as_dictionary()
                                .and_then(|d| d.get("Params"))
                                .and_then(plist::Value::as_dictionary)
                                .and_then(|p| p.get("AssetPath"))
                                .and_then(plist::Value::as_string)
                                .unwrap_or_default()
                                .to_owned();
                            completions.lock().unwrap().push(path);
                            if !finished {
                                let _ = phone.write_all(&atc_frame(&message("SyncFinished", 2, None)));
                                finished = true;
                            }
                        }
                    }
                }
            }
        })
    }

    fn scenario() -> (TempDir, SourceSnapshot, Plan, DeviceState) {
        let root = TempDir::new("source");
        let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/tone-mp3-vbr.mp3");
        let copied = root.0.join("track.mp3");
        std::fs::copy(source, &copied).unwrap();
        let scan = source::scan(&root.0, &BTreeMap::new(), false).unwrap();
        let file = &scan.files[0];
        let plan = Plan {
            actions: vec![Action::Insert {
                relative: file.relative_path.clone(),
                sync_id: 65540,
                album_pid: 65541,
                artist_pid: 65542,
                path: "iTunes_Control/Music/F40/AAAA.mp3".into(),
            }],
            counts: Counts { added: 1, added_bytes: file.file_size, ..Counts::default() },
        };
        let mut state = DeviceState::default();
        state.pending = Some(PendingSession {
            id: "test".into(), anchor: 5, operation_sha256: "digest".into(), started: true,
            targets: vec![crate::state::PendingTarget {
                relative_path: file.relative_path.clone(), digest: String::new(), sync_id: 65540,
                permanent_path: "iTunes_Control/Music/F40/AAAA.mp3".into(),
                asset_id: String::new(), parts: 0, settled: false,
            }],
        });
        (root, scan, plan, state)
    }

    fn committed_track(file: &SourceFile, sync_id: u64, path: String) -> Track {
        let mut track = plan::tests::sample_track(sync_id);
        track.path = path;
        track.title = file.title.clone();
        track.artist = file.artist.clone();
        track.album = file.album.clone();
        track.album_artist = file.album_artist.clone();
        track.sort_title = file.sort_title.clone();
        track.sort_artist = file.sort_artist.clone();
        track.sort_album = file.sort_album.clone();
        track.genre = file.genre.clone();
        track.composer = file.composer.clone();
        track.year = file.year.unwrap_or(0);
        track.track_number = file.track.unwrap_or(0);
        track.track_count = file.track_total.unwrap_or(0);
        track.disc_number = file.disc.unwrap_or(0);
        track.disc_count = file.disc_total.unwrap_or(0);
        track.duration_ms = file.duration_ms;
        track.file_size = file.file_size;
        track
    }

    type Attempt = (
        std::result::Result<(), anyhow::Error>,
        DeviceState,
        String,
        Arc<Mutex<Vec<String>>>,
        Arc<Mutex<Vec<String>>>,
        std::thread::JoinHandle<()>,
    );

    fn run_attempt(after: AfterMetadata, fail_open: Option<&str>) -> (std::result::Result<(), anyhow::Error>, DeviceState, String) {
        let (result, state, summary, _completions, _events, atc_thread) = run_attempt_with(after, fail_open, atc::PART_AUDIO, false);
        atc_thread.join().unwrap();
        (result, state, summary)
    }

    fn run_attempt_with(after: AfterMetadata, fail_open: Option<&str>, parts: u64, with_cover: bool) -> Attempt {
        let (_root, mut scan, plan, mut state) = scenario();
        if with_cover {
            scan.files[0].cover = Some(crate::source::Cover {
                bytes: vec![0xff, 0xd8, 0xff, 0xd9],
                sha256: "cover".into(),
                checksum: 4,
            });
        }
        let (local_afc, phone_afc) = UnixStream::pair().unwrap();
        let (local_atc, phone_atc) = UnixStream::pair().unwrap();
        let fail_open: Option<String> = fail_open.map(str::to_owned);
        let events = Arc::new(Mutex::new(Vec::new()));
        let completions = Arc::new(Mutex::new(Vec::new()));
        let afc_thread = std::thread::spawn({
            let events = Arc::clone(&events);
            move || serve_afc(phone_afc, fail_open, events)
        });
        let atc_thread = serve_atc(phone_atc, after, "65540", parts, Arc::clone(&completions));
        let mut afc = Afc::new(Stream::plain(local_afc));
        let operation = metadata::session(
            CatalogIdentity { database_pid: 10, primary_container_pid: 11, media_anchor: 5 },
            SystemTime::now(), &[], &[], &[],
        ).unwrap();
        let result = apply_with_stream(
            Stream::plain(local_atc), "test-host",
            ApplyContext {
                afc: &mut afc,
                operation: &operation,
                identity: CatalogIdentity { database_pid: 10, primary_container_pid: 11, media_anchor: 5 },
                library_id: "0123456789ABCDEF",
                plan: &plan,
                scan: &scan,
                device_state: &mut state,
            },
        );
        drop(afc);
        afc_thread.join().unwrap();
        let event_summary = format!("pending={:?} settled={:?}",
            state.pending.is_some(),
            state.pending.as_ref().and_then(|p| p.targets.first()).map(|t| t.settled));
        (result, state, event_summary, completions, events, atc_thread)
    }

    #[test]
    fn dry_run_never_initializes_the_library() {
        assert!(!should_initialize(true, true));
        assert!(!should_initialize(true, false));
        assert!(should_initialize(false, true));
        assert!(!should_initialize(false, false));
    }

    #[test]
    fn interruption_before_metadata_commit_keeps_pending_session() {
        let (result, state, summary) = run_attempt(AfterMetadata::SyncFinished, Some(atc::METADATA_PATH));
        assert!(result.is_err(), "staging a metadata file under fault must fail: {summary}");
        assert!(state.pending.is_some(), "the pending reservation must survive: {summary}");
        assert!(state.pending.as_ref().unwrap().started);
        assert!(!state.pending.as_ref().unwrap().targets[0].settled);
    }

    #[test]
    fn interruption_during_upload_keeps_target_unsettled() {
        let (result, state, summary) = run_attempt(AfterMetadata::ManifestThenFinished, Some("Airlock/Media/65540"));
        assert!(result.is_err(), "a failed staged write must abort: {summary}");
        assert!(state.pending.is_some(), "the pending reservation must survive: {summary}");
        assert!(!state.pending.as_ref().unwrap().targets[0].settled);
    }

    #[test]
    fn interruption_after_phone_commit_before_host_state_is_recoverable() {
        // The ATC session succeeded and the phone committed; simulate the host
        // state write failing. A cold comparison over the phone's bytes makes
        // the next plan a no-op, which settles the pending session without a
        // second signed request.
        let (_root, scan, plan, mut state) = scenario();
        let file = &scan.files[0];
        let path = match &plan.actions[0] {
            Action::Insert { path, .. } => path.clone(),
            _ => unreachable!(),
        };
        let snapshot = plan::tests::sample_snapshot(vec![committed_track(file, 65540, path)]);
        let mut digests = BTreeMap::new();
        digests.insert(65540u64, scan.files[0].digest.clone());
        let reconciled = plan::build(&scan, &snapshot, &state, &digests, false).unwrap();
        assert!(!reconciled.has_mutations(), "a committed phone must reconcile as a no-op");
        assert!(state.pending.is_some());
        assert!(crate::state::settle_noop(&mut state, reconciled.has_mutations()));
        assert!(state.pending.is_none());
        assert!(!crate::state::settle_noop(&mut state, false));
    }

    #[test]
    fn convergence_requires_committed_catalogue_rows() {
        let (_root, scan, plan, _state) = scenario();
        let file = &scan.files[0];
        let path = match &plan.actions[0] {
            Action::Insert { path, .. } => path.clone(),
            _ => unreachable!(),
        };
        let committed = plan::tests::sample_snapshot(vec![committed_track(file, 65540, path)]);
        assert!(verify_catalogue(&committed, &plan, &scan).is_ok());
        assert!(verify_catalogue(&plan::tests::sample_snapshot(vec![]), &plan, &scan).is_err());

        let mut stale = plan::tests::sample_snapshot(vec![plan::tests::sample_track(65540)]);
        stale.tracks[0].path.clear();
        assert!(verify_catalogue(&stale, &plan, &scan).is_err(), "a wrong installed path must fail observation");
    }

    #[test]
    fn convergence_requires_deleted_rows_to_disappear() {
        let (_root, scan, _plan, _state) = scenario();
        let mut remove = Plan {
            actions: vec![Action::Remove { sync_id: 65540, path: String::new() }],
            counts: Counts::default(),
        };
        remove.counts.removed = 1;
        let present = plan::tests::sample_snapshot(vec![plan::tests::sample_track(65540)]);
        assert!(verify_catalogue(&present, &remove, &scan).is_err());
        assert!(verify_catalogue(&plan::tests::sample_snapshot(vec![]), &remove, &scan).is_ok());
    }

    #[test]
    fn torn_source_cache_is_treated_as_cache_loss() {
        let root = TempDir::new("cache");
        let path = root.0.join("state/source-cache.json");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, b"{\"files\":{").unwrap();
        let cache = load_cache(&path).unwrap();
        assert!(cache.files.is_empty());
    }

    #[test]
    fn source_cache_is_written_atomically_with_private_permissions() {
        let root = TempDir::new("cache-write");
        let path = root.0.join("state/source-cache.json");
        write_cache(&path, &SourceCache::default()).unwrap();
        assert!(!path.with_extension("tmp").exists());
        let bytes = std::fs::read(&path).unwrap();
        assert!(serde_json::from_slice::<SourceCache>(&bytes).is_ok());
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
    }

    #[test]
    fn combined_audio_and_artwork_request_completes_once_with_the_audio_path() {
        let (result, state, _summary, completions, events, atc_thread) = run_attempt_with(
            AfterMetadata::ManifestThenFinished, None, atc::PART_AUDIO | atc::PART_ARTWORK, true,
        );
        atc_thread.join().unwrap();
        assert!(result.is_ok(), "a single completed asset must finish the session: {result:?}");
        let completions = completions.lock().unwrap();
        assert_eq!(completions.len(), 1, "one asset request must produce one FileComplete: {completions:?}");
        assert_eq!(completions[0], "iTunes_Control/Music/F40/AAAA.mp3");

        let audio = "open:Airlock/Media/65540.mp3";
        let rename = "rename:Airlock/Media/65540.mp3->Airlock/Media/65540";
        let artwork = "open:Airlock/Media/Artwork/65540";
        let events = events.lock().unwrap();
        let staged = events.iter().position(|event| event == audio).expect("audio staging missing");
        let renamed = events.iter().position(|event| event == rename).expect("audio rename missing");
        let artwork_write = events.iter().position(|event| event == artwork).expect("artwork write missing");
        assert!(staged < renamed && renamed < artwork_write, "artwork must be staged before completion: {events:?}");
        assert!(state.pending.unwrap().targets[0].settled);
    }

    #[test]
    fn interruption_during_deletion_leaves_fresh_state_to_replan() {
        let (result, state, summary) = run_attempt(AfterMetadata::Disconnect, None);
        assert!(result.is_err(), "a dropped connection after commit must surface: {summary}");
        assert!(state.pending.is_some(), "the pending reservation must survive: {summary}");
        // The next catalogue read still holds the rows the phone did not
        // delete, so ordinary planning reissues only the needed deletions.
        let (_root, scan, _plan, empty_state) = scenario();
        let mut snapshot = plan::tests::sample_snapshot(vec![plan::tests::sample_track(65540)]);
        snapshot.tracks[0].path.clear();
        let next = plan::build(&scan, &snapshot, &empty_state, &BTreeMap::new(), false).unwrap();
        assert!(next.actions.iter().any(|action| matches!(action, Action::Remove { sync_id: 65540, .. })));
    }

    #[test]
    fn a_missing_installed_asset_does_not_abort_observation() {
        let (local, phone) = UnixStream::pair().unwrap();
        let events = Arc::new(Mutex::new(Vec::new()));
        let peer = std::thread::spawn(move || serve_afc(phone, None, events));
        let mut afc = Afc::new(Stream::plain(local));
        afc.ensure_dir("iTunes_Control/Music").unwrap();
        afc.write_new("iTunes_Control/Music/present.mp3", b"audio", MAX_AUDIO).unwrap();
        let mut snapshot = plan::tests::sample_snapshot(vec![
            plan::tests::sample_track(1),
            plan::tests::sample_track(2),
        ]);
        snapshot.tracks[0].path = "iTunes_Control/Music/present.mp3".into();
        snapshot.tracks[1].path = "iTunes_Control/Music/absent.mp3".into();
        let digests = hash_installed_audio(&mut afc, &snapshot, &DeviceState::default(), false).unwrap();
        assert!(digests.contains_key(&1));
        assert!(!digests.contains_key(&2));
        drop(afc);
        peer.join().unwrap();
    }

    #[test]
    fn verify_replaces_a_bound_track_with_changed_phone_bytes() {
        let (_root, scan, _plan, mut state) = scenario();
        let file = &scan.files[0];
        state.pending = None;
        let mut cached = file.to_cached();
        cached.sync_id = Some(65540);
        cached.permanent_path = Some("iTunes_Control/Music/F40/AAAA.mp3".into());
        cached.installed_digest = Some(file.digest.clone());
        state.files.insert(file.relative_path.clone(), cached);
        let snapshot = plan::tests::sample_snapshot(vec![
            committed_track(file, 65540, "iTunes_Control/Music/F40/AAAA.mp3".into()),
        ]);

        let (local, phone) = UnixStream::pair().unwrap();
        let events = Arc::new(Mutex::new(Vec::new()));
        let peer = std::thread::spawn(move || serve_afc(phone, None, events));
        let mut afc = Afc::new(Stream::plain(local));
        afc.ensure_dir("iTunes_Control/Music/F40").unwrap();
        afc.write_new("iTunes_Control/Music/F40/AAAA.mp3", b"changed phone bytes", MAX_AUDIO).unwrap();
        let digests = hash_installed_audio(&mut afc, &snapshot, &state, true).unwrap();
        let plan = plan::build(&scan, &snapshot, &state, &digests, false).unwrap();
        assert!(
            plan.actions.iter().any(|action| matches!(action, Action::Replace { old_sync_id: 65540, .. })),
            "a bound track whose phone bytes changed must be replaced: {}",
            plan.format()
        );
        drop(afc);
        peer.join().unwrap();
    }

    #[test]
    fn cleanup_removes_the_pre_rename_staging_name() {
        let (local, phone) = UnixStream::pair().unwrap();
        let events = Arc::new(Mutex::new(Vec::new()));
        let peer = std::thread::spawn(move || serve_afc(phone, None, events));
        let mut afc = Afc::new(Stream::plain(local));
        afc.ensure_dir("Airlock/Media/Artwork").unwrap();
        let paths = ["Airlock/Media/42.mp3", "Airlock/Media/42", "Airlock/Media/Artwork/42"];
        for path in paths {
            afc.write_new(path, b"x", 4096).unwrap();
        }
        let mut state = DeviceState::default();
        state.pending = Some(PendingSession {
            id: "test".into(), anchor: 5, operation_sha256: "digest".into(), started: true,
            targets: vec![crate::state::PendingTarget {
                relative_path: "song.mp3".into(), digest: String::new(), sync_id: 42,
                permanent_path: "iTunes_Control/Music/F00/AAAA.mp3".into(),
                asset_id: "42".into(), parts: 0, settled: false,
            }],
        });
        cleanup_own_staging(&mut afc, &state).unwrap();
        for path in paths {
            assert!(!afc.exists(path).unwrap(), "{path} survived cleanup");
        }
        drop(afc);
        peer.join().unwrap();
    }
}
