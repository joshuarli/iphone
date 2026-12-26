use std::{
    collections::BTreeMap,
    fs,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
    sync::atomic::{AtomicUsize, Ordering},
};

use anyhow::Result;
use sha2::Digest;

use super::{
    hex_hash,
    pull::{dry_run_pass, live_pass},
    plan::{self, Action, Reason},
    source::{Enumeration, ReadOnlySource, Resource, SourceReader, Version, source_hash},
    state::{ExportState, ExportedResource},
    transfer::{Cancellation, transfer},
};

static TEMP_SEQUENCE: AtomicUsize = AtomicUsize::new(0);

fn tempdir(label: &str) -> PathBuf {
    let sequence = TEMP_SEQUENCE.fetch_add(1, Ordering::SeqCst);
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join(".work/tmp/photos-tests")
        .join(format!("{label}-{}-{sequence}", std::process::id()));
    fs::create_dir_all(&path).unwrap();
    path
}

#[derive(Clone)]
struct FakeFile {
    data: Vec<u8>,
    version: Version,
    declared_size: u64,
}

struct FakeReader {
    data: Vec<u8>,
    offset: usize,
    max_chunk: usize,
    empty_first: bool,
}

impl SourceReader for FakeReader {
    fn read_chunk(&mut self, max: usize) -> Result<Vec<u8>> {
        if self.empty_first {
            self.empty_first = false;
            return Ok(Vec::new());
        }
        if self.offset >= self.data.len() {
            return Ok(Vec::new());
        }
        let end = (self.offset + max.min(self.max_chunk)).min(self.data.len());
        let chunk = self.data[self.offset..end].to_vec();
        self.offset = end;
        Ok(chunk)
    }

    fn close(&mut self) -> Result<()> {
        Ok(())
    }
}

#[derive(Default)]
struct FakeSource {
    files: BTreeMap<String, FakeFile>,
    enumeration_errors: Vec<String>,
    open_count: usize,
    stat_count: usize,
    change_on_open: bool,
    oversized: bool,
    truncate: bool,
}

impl FakeSource {
    fn with_file(path: &str, data: &[u8]) -> Self {
        let mut files = BTreeMap::new();
        files.insert(path.to_owned(), FakeFile {
            data: data.to_vec(),
            version: Version { size: data.len() as u64, mtime_ns: 10, birthtime_ns: 5 },
            declared_size: data.len() as u64,
        });
        Self { files, ..Self::default() }
    }

    fn resource(&self, path: &str) -> Resource {
        let file = &self.files[path];
        Resource {
            relative: path.trim_start_matches("DCIM/").to_owned(),
            source_path: path.to_owned(),
            version: Version { size: file.declared_size, ..file.version.clone() },
        }
    }
}

impl ReadOnlySource for FakeSource {
    fn enumerate(&mut self) -> Result<Enumeration> {
        let mut resources = Vec::new();
        for path in self.files.keys() {
            resources.push(self.resource(path));
        }
        Ok(Enumeration { resources, errors: self.enumeration_errors.clone() })
    }

    fn open(&mut self, path: &str) -> Result<Box<dyn SourceReader + '_>> {
        self.open_count += 1;
        if self.change_on_open
            && let Some(file) = self.files.get_mut(path) {
                file.version.mtime_ns += 1;
        }
        let file = self.files.get(path).ok_or_else(|| anyhow::anyhow!("missing fake file {path}"))?;
        let data = if self.truncate { file.data[..file.data.len() / 2].to_vec() } else { file.data.clone() };
        Ok(Box::new(FakeReader {
            data,
            offset: 0,
            max_chunk: if self.oversized { usize::MAX } else { 3 },
            empty_first: false,
        }))
    }

    fn stat_version(&mut self, path: &str) -> Result<Version> {
        self.stat_count += 1;
        let file = self.files.get(path).ok_or_else(|| anyhow::anyhow!("missing fake file {path}"))?;
        Ok(file.version.clone())
    }
}

fn write_local(path: &Path, data: &[u8]) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, data).unwrap();
}

fn state_for(resource: &Resource, local_path: &str, local: &Path) -> ExportState {
    let mut state = ExportState::default();
    let record = ExportedResource {
        source_path: resource.source_path.clone(),
        version: resource.version.clone(),
        local_path: local_path.to_owned(),
        sha256: hex_hash(sha2::Sha256::digest(&b"payload"[..])),
        size: 7,
        local_mtime_ns: fs::symlink_metadata(local).unwrap().mtime_nsec(),
    };
    state.device_mut("UDID").resources.insert(resource.relative.clone(), record);
    state.device_mut("UDID").destination = local.parent().unwrap().parent().unwrap().to_string_lossy().into_owned();
    state.device_mut("UDID").archive_id = "archive".to_owned();
    state
}

#[test]
fn unchanged_rerun_uses_no_media_reads() {
    let root = tempdir("unchanged");
    let destination = root.join("destination");
    let local = destination.join("DCIM/100APPLE/IMG_0001.JPG");
    write_local(&local, b"payload");
    let mut source = FakeSource::with_file("DCIM/100APPLE/IMG_0001.JPG", b"payload");
    let resource = source.resource("DCIM/100APPLE/IMG_0001.JPG");
    let state = state_for(&resource, "DCIM/100APPLE/IMG_0001.JPG", &local);
    let enumeration = source.enumerate().unwrap();
    let plan = plan::build(&mut source, &enumeration, &state, "UDID", &destination, false).unwrap();
    assert_eq!(plan.transfers(), 0);
    assert_eq!(plan.unchanged(), 1);
    assert_eq!(source.open_count, 0);
}

#[test]
fn changed_source_keeps_the_previous_file() {
    let root = tempdir("changed");
    let destination = root.join("destination");
    let local = destination.join("DCIM/100APPLE/IMG_0001.JPG");
    write_local(&local, b"payload");
    let mut source = FakeSource::with_file("DCIM/100APPLE/IMG_0001.JPG", b"different");
    source.files.get_mut("DCIM/100APPLE/IMG_0001.JPG").unwrap().version.mtime_ns = 99;
    let resource = source.resource("DCIM/100APPLE/IMG_0001.JPG");
    let mut state = state_for(&resource, "DCIM/100APPLE/IMG_0001.JPG", &local);
    state.device_mut("UDID").resources.get_mut(&resource.relative).unwrap().version.mtime_ns = 10;
    let enumeration = source.enumerate().unwrap();
    let plan = plan::build(&mut source, &enumeration, &state, "UDID", &destination, false).unwrap();
    assert_eq!(plan.transfers(), 1);
    match &plan.actions[0] {
        Action::Export { local_path, reason, .. } => {
            assert_eq!(*reason, Reason::Changed);
            assert_ne!(local_path, "DCIM/100APPLE/IMG_0001.JPG");
        }
        other => panic!("unexpected action {other:?}"),
    }
    assert_eq!(fs::read(&local).unwrap(), b"payload");
}

#[test]
fn case_and_unicode_collisions_are_conflicts() {
    for names in [
        ["DCIM/100APPLE/IMG.JPG", "DCIM/100APPLE/img.jpg"],
        ["DCIM/100APPLE/é.JPG", "DCIM/100APPLE/e\u{301}.JPG"],
    ] {
        let root = tempdir("collision");
        let destination = root.join("destination");
        let mut source = FakeSource::default();
        for name in names {
            source.files.insert(name.to_owned(), FakeFile {
                data: b"payload".to_vec(),
                version: Version { size: 7, mtime_ns: 1, birthtime_ns: 0 },
                declared_size: 7,
            });
        }
        let enumeration = source.enumerate().unwrap();
        let plan = plan::build(&mut source, &enumeration, &ExportState::default(), "UDID", &destination, false).unwrap();
        assert_eq!(plan.conflicts, 2);
    }
}

#[test]
fn collision_diagnostics_follow_source_order() {
    let version = Version { size: 1, mtime_ns: 2, birthtime_ns: 3 };
    let resources = ["100APPLE/IMG.JPG", "../bad", "100APPLE/img.jpg", "100APPLE/é.JPG", "100APPLE/e\u{301}.jpg"]
        .into_iter().map(|relative| Resource {
            relative: relative.to_owned(), source_path: relative.to_owned(), version: version.clone(),
        }).collect();
    let enumeration = Enumeration { resources, errors: Vec::new() };
    let mut source = FakeSource::default();
    for _ in 0..8 {
        let plan = plan::build(&mut source, &enumeration, &ExportState::default(), "synthetic", Path::new("/unused"), false).unwrap();
        let relatives: Vec<_> = plan.actions.iter().map(|action| match action {
            Action::Conflict { relative, .. } => relative.as_str(),
            _ => panic!("expected a conflict"),
        }).collect();
        assert_eq!(relatives, ["../bad", "100APPLE/IMG.JPG", "100APPLE/img.jpg", "100APPLE/é.JPG", "100APPLE/e\u{301}.jpg"]);
        assert_eq!(plan.conflicts, 5);
    }
}

#[test]
fn locally_modified_export_is_preserved() {
    let root = tempdir("modified");
    let destination = root.join("destination");
    let local = destination.join("DCIM/100APPLE/IMG_0001.JPG");
    write_local(&local, b"edited locally");
    let mut source = FakeSource::with_file("DCIM/100APPLE/IMG_0001.JPG", b"payload");
    let resource = source.resource("DCIM/100APPLE/IMG_0001.JPG");
    let state = state_for(&resource, "DCIM/100APPLE/IMG_0001.JPG", &local);
    let enumeration = source.enumerate().unwrap();
    let plan = plan::build(&mut source, &enumeration, &state, "UDID", &destination, false).unwrap();
    assert_eq!(plan.conflicts, 1);
    assert_eq!(fs::read(&local).unwrap(), b"edited locally");
}

#[test]
fn verify_detects_corruption_and_adopts_a_matching_orphan() {
    let root = tempdir("verify");
    let destination = root.join("destination");
    let local = destination.join("DCIM/100APPLE/IMG_0001.JPG");
    write_local(&local, b"corrupt");
    let mut source = FakeSource::with_file("DCIM/100APPLE/IMG_0001.JPG", b"payload");
    let resource = source.resource("DCIM/100APPLE/IMG_0001.JPG");
    let state = state_for(&resource, "DCIM/100APPLE/IMG_0001.JPG", &local);
    let enumeration = source.enumerate().unwrap();
    let plan = plan::build(&mut source, &enumeration, &state, "UDID", &destination, true).unwrap();
    assert_eq!(plan.conflicts, 1);

    write_local(&local, b"payload");
    let state = ExportState::default();
    let plan = plan::build(&mut source, &enumeration, &state, "UDID", &destination, false).unwrap();
    assert_eq!(plan.adaptations(), 1);
    assert!(matches!(plan.actions[0], Action::Adopt { .. }));
}

#[test]
fn verify_phone_change_keeps_prior_file_and_next_run_is_stable() {
    let root = tempdir("verify-change");
    let destination = root.join("destination");
    let base_relative = "DCIM/100APPLE/IMG_0001.JPG";
    let local = destination.join(base_relative);
    write_local(&local, b"old bytes");
    let mut source = FakeSource::with_file("DCIM/100APPLE/IMG_0001.JPG", b"new bytes");
    let resource = source.resource("DCIM/100APPLE/IMG_0001.JPG");
    let mut state = state_for(&resource, base_relative, &local);
    state.device_mut("UDID").resources.get_mut(&resource.relative).unwrap().sha256 = hex_hash(sha2::Sha256::digest(&b"old bytes"[..]));
    state.device_mut("UDID").resources.get_mut(&resource.relative).unwrap().size = 9;

    let enumeration = source.enumerate().unwrap();
    let first = plan::build(&mut source, &enumeration, &state, "UDID", &destination, true).unwrap();
    assert_eq!(first.transfers(), 1);
    let versioned = match &first.actions[0] {
        Action::Export { local_path, reason, .. } => {
            assert_eq!(*reason, Reason::PhoneChanged);
            local_path.clone()
        }
        other => panic!("unexpected action {other:?}"),
    };
    write_local(&destination.join(&versioned), b"new bytes");
    let record = state.device_mut("UDID").resources.get_mut(&resource.relative).unwrap();
    record.local_path = versioned;
    record.sha256 = hex_hash(sha2::Sha256::digest(&b"new bytes"[..]));
    record.size = 9;
    record.local_mtime_ns = fs::symlink_metadata(destination.join(&record.local_path)).unwrap().mtime_nsec();

    let second = plan::build(&mut source, &enumeration, &state, "UDID", &destination, true).unwrap();
    assert_eq!(second.transfers(), 0);
    assert_eq!(second.unchanged(), 1);
}

#[test]
fn transfer_publishes_only_a_complete_file() {
    let root = tempdir("transfer");
    let destination = root.join("destination/DCIM/100APPLE/IMG_0001.JPG");
    let mut source = FakeSource::with_file("DCIM/100APPLE/IMG_0001.JPG", b"payload");
    let resource = source.resource("DCIM/100APPLE/IMG_0001.JPG");
    let result = transfer(&mut source, &resource, &destination, &Cancellation::new()).unwrap();
    assert_eq!(result.bytes, 7);
    assert_eq!(result.sha256, hex_hash(sha2::Sha256::digest(&b"payload"[..])));
    assert_eq!(fs::read(&destination).unwrap(), b"payload");
    assert_eq!(fs::read_dir(destination.parent().unwrap()).unwrap().count(), 1);
}

#[test]
fn transfer_rejects_premature_eof_and_source_change() {
    let root = tempdir("eof");
    let destination = root.join("destination/DCIM/100APPLE/IMG_0001.JPG");
    let mut source = FakeSource::with_file("DCIM/100APPLE/IMG_0001.JPG", b"payload");
    source.truncate = true;
    let resource = source.resource("DCIM/100APPLE/IMG_0001.JPG");
    assert!(transfer(&mut source, &resource, &destination, &Cancellation::new()).is_err());
    assert!(!destination.exists());

    let mut source = FakeSource::with_file("DCIM/100APPLE/IMG_0001.JPG", b"payload");
    source.change_on_open = true;
    assert!(transfer(&mut source, &resource, &destination, &Cancellation::new()).is_err());
    assert!(!destination.exists());
}

#[test]
fn cancellation_removes_the_temporary_file() {
    let root = tempdir("cancel");
    let destination = root.join("destination/DCIM/100APPLE/IMG_0001.JPG");
    let mut source = FakeSource::with_file("DCIM/100APPLE/IMG_0001.JPG", b"payload");
    let resource = source.resource("DCIM/100APPLE/IMG_0001.JPG");
    let cancel = Cancellation::new();
    cancel.request();
    assert!(transfer(&mut source, &resource, &destination, &cancel).is_err());
    assert_eq!(fs::read_dir(destination.parent().unwrap()).unwrap().count(), 0);
}

#[test]
fn large_length_counters_do_not_truncate() {
    let root = tempdir("large");
    let destination = root.join("destination/DCIM/100APPLE/BIG.MOV");
    let mut source = FakeSource::with_file("DCIM/100APPLE/BIG.MOV", b"0123456789");
    let file = source.files.get_mut("DCIM/100APPLE/BIG.MOV").unwrap();
    file.declared_size = 5 * 1024 * 1024 * 1024;
    file.version.size = file.declared_size;
    let resource = source.resource("DCIM/100APPLE/BIG.MOV");
    let cancel = Cancellation::new();
    cancel.request();
    let error = transfer(&mut source, &resource, &destination, &cancel).unwrap_err().to_string();
    assert!(error.contains("cancelled"), "{error}");
    assert_eq!(fs::read_dir(destination.parent().unwrap()).unwrap().count(), 0);
}

#[test]
fn partial_enumeration_is_not_success() {
    let mut source = FakeSource::with_file("DCIM/100APPLE/IMG_0001.JPG", b"payload");
    source.enumeration_errors.push("cannot list DCIM/999APPLE: denied".to_owned());
    let enumeration = source.enumerate().unwrap();
    assert!(!enumeration.completed());
    assert_eq!(enumeration.resources.len(), 1);
}

#[test]
fn dry_run_does_not_create_the_destination() {
    let root = tempdir("dryrun");
    let destination = root.join("destination");
    let mut source = FakeSource::with_file("DCIM/100APPLE/IMG_0001.JPG", b"payload");
    let mut summary = Default::default();
    dry_run_pass(&mut source, &ExportState::default(), "UDID", &destination, false, &mut summary).unwrap();
    assert!(!destination.exists());
}

#[test]
fn live_photo_and_raw_companions_are_separate_resources() {
    let mut source = FakeSource::default();
    for name in ["DCIM/100APPLE/IMG_0001.HEIC", "DCIM/100APPLE/IMG_0001.MOV", "DCIM/100APPLE/IMG_0002.DNG", "DCIM/100APPLE/IMG_0002.JPG"] {
        source.files.insert(name.to_owned(), FakeFile {
            data: b"payload".to_vec(),
            version: Version { size: 7, mtime_ns: 1, birthtime_ns: 0 },
            declared_size: 7,
        });
    }
    let enumeration = source.enumerate().unwrap();
    let plan = plan::build(&mut source, &enumeration, &ExportState::default(), "UDID", Path::new("/destination"), false).unwrap();
    assert_eq!(plan.transfers(), 4);
    assert_eq!(plan.conflicts, 0);
}

#[test]
fn state_rejects_mixed_destination_ownership() {
    let mut state = ExportState::default();
    state.bind("A", Path::new("/tmp/archive")).unwrap();
    assert!(state.bind("A", Path::new("/tmp/other")).is_err());
    assert!(state.bind("B", Path::new("/tmp/archive")).is_err());
}

#[test]
fn pre_aborted_export_schedules_no_work() {
    let root = tempdir("preabort");
    let destination = root.join("destination");
    let mut source = FakeSource::default();
    for name in ["DCIM/100APPLE/IMG_0001.JPG", "DCIM/100APPLE/IMG_0002.JPG"] {
        source.files.insert(name.to_owned(), FakeFile {
            data: b"payload".to_vec(),
            version: Version { size: 7, mtime_ns: 1, birthtime_ns: 0 },
            declared_size: 7,
        });
    }
    let cancel = Cancellation::new();
    cancel.request();
    let mut state = ExportState::default();
    state.bind("UDID", &destination).unwrap();
    let mut summary = Default::default();
    live_pass(&mut source, &mut state, "UDID", &destination, false, &cancel, &mut summary).unwrap();
    assert_eq!(summary.pulled_files, 0);
    assert_eq!(summary.failures, 0);
    assert!(!destination.exists());
}

#[test]
fn source_hash_streams_with_bounded_reader() {
    let mut source = FakeSource::with_file("DCIM/100APPLE/IMG_0001.JPG", b"payload");
    assert_eq!(source_hash(&mut source, "DCIM/100APPLE/IMG_0001.JPG").unwrap(), hex_hash(sha2::Sha256::digest(&b"payload"[..])));
}
