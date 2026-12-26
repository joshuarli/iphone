use std::collections::{BTreeMap, HashMap, HashSet};
    #[cfg(test)]
    use std::path::PathBuf;

use anyhow::{Result, ensure};

use crate::{
    atc::metadata::{Gapless, TrackWire},
    catalogue::{Snapshot, Track},
    source::{SourceFile, SourceSnapshot, gapless_for},
    state::DeviceState,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    Keep { relative: String, sync_id: u64 },
    Insert { relative: String, sync_id: u64, album_pid: u64, artist_pid: u64, path: String },
    Replace { relative: String, old_sync_id: u64, sync_id: u64, album_pid: u64, artist_pid: u64, path: String },
    Remove { sync_id: u64, path: String },
    MetadataRepair { relative: String, sync_id: u64, album_pid: u64, artist_pid: u64 },
}

#[derive(Clone, Debug, Default)]
pub struct Counts {
    pub added: usize,
    pub replaced: usize,
    pub removed: usize,
    pub unchanged: usize,
    pub metadata_repaired: usize,
    pub added_bytes: u64,
    pub replaced_bytes: u64,
    pub removed_bytes: u64,
}

#[derive(Clone, Debug)]
pub struct Plan {
    pub actions: Vec<Action>,
    pub counts: Counts,
}

impl Plan {
    pub fn has_mutations(&self) -> bool {
        self.actions.iter().any(|action| !matches!(action, Action::Keep { .. }))
    }

    /// Take one bounded batch. Additions and replacements go before removals so
    /// an interrupted multi-session sync never deletes content it has not
    /// reinstalled yet. One slot is reserved for `update_db_info`.
    pub fn chunk(&self, max_ops: usize) -> Result<Plan> {
        ensure!(max_ops > 1, "operation budget is too small for a metadata session");
        let mut ordered: Vec<&Action> = self.actions.iter()
            .filter(|action| !matches!(action, Action::Keep { .. }))
            .collect();
        ordered.sort_by_key(|action| match action {
            Action::Insert { .. } | Action::Replace { .. } => 0,
            Action::MetadataRepair { .. } => 1,
            Action::Remove { .. } => 2,
            Action::Keep { .. } => 3,
        });
        let mut remaining = max_ops - 1;
        let mut actions = Vec::new();
        for action in ordered {
            let cost = match action {
                Action::Replace { .. } => 2,
                Action::Insert { .. } | Action::MetadataRepair { .. } | Action::Remove { .. } => 1,
                Action::Keep { .. } => 0,
            };
            if cost > remaining {
                continue;
            }
            remaining -= cost;
            actions.push(action.clone());
        }
        ensure!(!actions.is_empty(), "no operation fits in the batch budget");
        let mut counts = Counts::default();
        for action in &actions {
            match action {
                Action::Insert { .. } => counts.added += 1,
                Action::Replace { .. } => counts.replaced += 1,
                Action::Remove { .. } => counts.removed += 1,
                Action::MetadataRepair { .. } => counts.metadata_repaired += 1,
                Action::Keep { .. } => counts.unchanged += 1,
            }
        }
        Ok(Plan { actions, counts })
    }

    pub fn format(&self) -> String {
        format!(
            "add {} ({} bytes), replace {} ({} bytes), remove {} ({} bytes), metadata repair {}, unchanged {}",
            self.counts.added, self.counts.added_bytes,
            self.counts.replaced, self.counts.replaced_bytes,
            self.counts.removed, self.counts.removed_bytes,
            self.counts.metadata_repaired, self.counts.unchanged
        )
    }
}

pub struct IdAllocator {
    next: u64,
    used: HashSet<u64>,
}

impl IdAllocator {
    pub fn new(tracks: &[Track]) -> Self {
        let used: HashSet<u64> = tracks.iter().flat_map(|t| [t.sync_id, t.album_sync_id, t.artist_sync_id])
            .filter(|id| *id != 0).collect();
        let next = used.iter().copied().max().unwrap_or(0).saturating_add(1).max(0x1_0000);
        Self { next, used }
    }

    pub fn allocate(&mut self) -> u64 {
        while self.used.contains(&self.next) {
            self.next = self.next.saturating_add(1);
        }
        let id = self.next;
        self.next = self.next.saturating_add(1);
        self.used.insert(id);
        id
    }
}

fn leaf(sync_id: u64, extension: &str) -> String {
    const ALPHABET: &[u8; 32] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";
    let mut value = sync_id;
    let mut name = String::new();
    for _ in 0..4 {
        name.push(ALPHABET[(value & 31) as usize] as char);
        value >>= 5;
    }
    format!("{name}.{extension}")
}

pub struct PathAllocator {
    existing: HashSet<String>,
}

impl PathAllocator {
    pub fn new(tracks: &[Track]) -> Self {
        Self { existing: tracks.iter().map(|t| t.path.to_ascii_lowercase()).collect() }
    }

    pub fn allocate(&mut self, sync_id: u64, extension: &str) -> String {
        let mut salt = 0u32;
        let mut candidate = format!("iTunes_Control/Music/F{:03}/{}", sync_id % 1000, leaf(sync_id, extension));
        while self.existing.contains(&candidate.to_ascii_lowercase()) {
            salt += 1;
            candidate = format!("iTunes_Control/Music/F{:03}/{}~{salt}.{}", sync_id % 1000, leaf(sync_id, extension).trim_end_matches(extension).trim_end_matches('.'), extension);
        }
        self.existing.insert(candidate.to_ascii_lowercase());
        candidate
    }
}

fn normal(value: &str) -> String {
    value.trim().to_lowercase()
}

fn audio_facts_match(source: &SourceFile, track: &Track) -> bool {
    source.file_size == track.file_size && source.duration_ms.abs_diff(track.duration_ms) <= 2
}

pub(crate) fn metadata_matches(source: &SourceFile, track: &Track) -> bool {
    let same_text = |a: &str, b: &str| normal(a) == normal(b);
    same_text(&source.title, &track.title)
        && same_text(&source.artist, &track.artist)
        && same_text(&source.album, &track.album)
        && same_text(&source.album_artist, &track.album_artist)
        && source.genre.as_deref().map(normal) == track.genre.as_deref().map(normal)
        && source.composer.as_deref().map(normal) == track.composer.as_deref().map(normal)
        && source.compilation == track.compilation
        && source.year.unwrap_or(0) == track.year
        && source.track.unwrap_or(0) == track.track_number
        && source.track_total.unwrap_or(0) == track.track_count
        && source.disc.map_or(matches!(track.disc_number, 0 | 1), |disc| disc == track.disc_number)
        && source.disc_total.unwrap_or(0) == track.disc_count
        && source.file_size == track.file_size
}

/// `device_digests` holds host-side hashes of observed phone audio. Under
/// `--verify` it covers bound tracks too, and an empty value marks a missing
/// installed asset so the planner replaces that track.
pub fn build(
    source: &SourceSnapshot,
    snapshot: &Snapshot,
    device_state: &DeviceState,
    device_digests: &BTreeMap<u64, String>,
    allow_empty: bool,
) -> Result<Plan> {
    ensure!(!source.files.is_empty() || allow_empty,
        "the source selection is empty; pass --allow-empty to clear the phone deliberately");
    let mut actions = Vec::new();
    let mut counts = Counts::default();
    let mut ids = IdAllocator::new(&snapshot.tracks);
    let mut paths = PathAllocator::new(&snapshot.tracks);
    let mut used_tracks: HashSet<u64> = HashSet::new();
    let mut album_ids: HashMap<String, u64> = HashMap::new();
    let mut artist_ids: HashMap<String, u64> = HashMap::new();
    for track in &snapshot.tracks {
        album_ids.insert(album_key(track), track.album_sync_id);
        artist_ids.insert(normal(&track.album_artist), track.artist_sync_id);
    }

    let track_by_id: HashMap<u64, &Track> = snapshot.tracks.iter().map(|t| (t.sync_id, t)).collect();
    let mut bound_tracks: HashSet<u64> = HashSet::new();
    for cached in device_state.files.values() {
        if let Some(id) = cached.sync_id {
            ensure!(bound_tracks.insert(id), "state binds device track {id} twice");
        }
    }

    // Digests are mapped to occurrences, never collapsed into one source entry.
    let mut digest_occurrences: HashMap<&str, Vec<&SourceFile>> = HashMap::new();
    for file in &source.files {
        digest_occurrences.entry(&file.digest).or_default().push(file);
    }
    let source_paths: HashSet<&str> = source.files.iter().map(|file| file.relative_path.as_str()).collect();
    let rename_by_digest: HashMap<&str, u64> = device_state.files.iter()
        .filter(|(path, _)| !source_paths.contains(path.as_str()))
        .filter_map(|(_, cached)| Some((cached.installed_digest.as_deref()?, cached.sync_id?)))
        .collect();

    for file in &source.files {
        let cached = device_state.files.get(&file.relative_path);
        let bound = cached
            .and_then(|c| c.sync_id)
            .and_then(|id| track_by_id.get(&id).copied());
        if let Some(track) = bound {
            used_tracks.insert(track.sync_id);
            let same_bytes = match device_digests.get(&track.sync_id) {
                Some(observed) => observed == &file.digest,
                None => cached.is_some_and(|c| c.installed_digest.as_deref() == Some(file.digest.as_str())),
            };
            if same_bytes && metadata_matches(file, track) && audio_facts_match(file, track) {
                actions.push(Action::Keep { relative: file.relative_path.clone(), sync_id: track.sync_id });
                counts.unchanged += 1;
                continue;
            }
            if same_bytes && audio_facts_match(file, track) {
                let (album_pid, artist_pid) = allocate_group_ids(file, &mut album_ids, &mut artist_ids, &mut ids);
                actions.push(Action::MetadataRepair {
                    relative: file.relative_path.clone(), sync_id: track.sync_id, album_pid, artist_pid,
                });
                counts.metadata_repaired += 1;
                continue;
            }
            let (album_pid, artist_pid) = allocate_group_ids(file, &mut album_ids, &mut artist_ids, &mut ids);
            let sync_id = ids.allocate();
            let path = paths.allocate(sync_id, file.format.extension);
            actions.push(Action::Replace {
                relative: file.relative_path.clone(),
                old_sync_id: track.sync_id,
                sync_id, album_pid, artist_pid, path,
            });
            counts.replaced += 1;
            counts.replaced_bytes += file.file_size;
            continue;
        }

        let mut adopted = false;
        if digest_occurrences.get(file.digest.as_str()).is_some_and(|files| files.len() == 1)
            && let Some(sync_id) = rename_by_digest.get(file.digest.as_str()).copied()
            && !used_tracks.contains(&sync_id)
            && let Some(track) = track_by_id.get(&sync_id).copied()
        {
            used_tracks.insert(sync_id);
            if metadata_matches(file, track) && audio_facts_match(file, track) {
                actions.push(Action::Keep { relative: file.relative_path.clone(), sync_id });
                counts.unchanged += 1;
            } else if audio_facts_match(file, track) {
                let (album_pid, artist_pid) = allocate_group_ids(file, &mut album_ids, &mut artist_ids, &mut ids);
                actions.push(Action::MetadataRepair {
                    relative: file.relative_path.clone(), sync_id, album_pid, artist_pid,
                });
                counts.metadata_repaired += 1;
            } else {
                let (album_pid, artist_pid) = allocate_group_ids(file, &mut album_ids, &mut artist_ids, &mut ids);
                let new_id = ids.allocate();
                let path = paths.allocate(new_id, file.format.extension);
                actions.push(Action::Replace {
                    relative: file.relative_path.clone(), old_sync_id: sync_id,
                    sync_id: new_id, album_pid, artist_pid, path,
                });
                counts.replaced += 1;
                counts.replaced_bytes += file.file_size;
            }
            adopted = true;
        }

        // Cold reconciliation: adopt a phone track of identical bytes once.
        if !adopted && let Some(hash) = device_digests.iter().find(|(id, digest)| {
            !used_tracks.contains(id) && digest.as_str() == file.digest.as_str()
        })
            && let Some(track) = track_by_id.get(hash.0).copied() {
                used_tracks.insert(track.sync_id);
                if metadata_matches(file, track) && audio_facts_match(file, track) {
                    actions.push(Action::Keep { relative: file.relative_path.clone(), sync_id: track.sync_id });
                    counts.unchanged += 1;
                } else if audio_facts_match(file, track) {
                    let (album_pid, artist_pid) = allocate_group_ids(file, &mut album_ids, &mut artist_ids, &mut ids);
                    actions.push(Action::MetadataRepair {
                        relative: file.relative_path.clone(), sync_id: track.sync_id, album_pid, artist_pid,
                    });
                    counts.metadata_repaired += 1;
                } else {
                    let (album_pid, artist_pid) = allocate_group_ids(file, &mut album_ids, &mut artist_ids, &mut ids);
                    let sync_id = ids.allocate();
                    let path = paths.allocate(sync_id, file.format.extension);
                    actions.push(Action::Replace {
                        relative: file.relative_path.clone(), old_sync_id: track.sync_id,
                        sync_id, album_pid, artist_pid, path,
                    });
                    counts.replaced += 1;
                    counts.replaced_bytes += file.file_size;
                }
                adopted = true;
            }
        if adopted {
            continue;
        }

        let (album_pid, artist_pid) = allocate_group_ids(file, &mut album_ids, &mut artist_ids, &mut ids);
        let sync_id = ids.allocate();
        let path = paths.allocate(sync_id, file.format.extension);
        actions.push(Action::Insert { relative: file.relative_path.clone(), sync_id, album_pid, artist_pid, path });
        counts.added += 1;
        counts.added_bytes += file.file_size;
    }

    for track in &snapshot.tracks {
        if !used_tracks.contains(&track.sync_id) {
            actions.push(Action::Remove { sync_id: track.sync_id, path: track.path.clone() });
            counts.removed += 1;
            counts.removed_bytes += track.file_size;
        }
    }
    Ok(Plan { actions, counts })
}

fn album_key(track: &Track) -> String {
    format!("{}\u{0}{}", normal(&track.album), normal(&track.album_artist))
}

fn allocate_group_ids(
    file: &SourceFile,
    albums: &mut HashMap<String, u64>,
    artists: &mut HashMap<String, u64>,
    ids: &mut IdAllocator,
) -> (u64, u64) {
    let album_key = format!("{}\u{0}{}", normal(&file.album), normal(&file.album_artist));
    let album = *albums.entry(album_key).or_insert_with(|| ids.allocate());
    let artist = *artists.entry(normal(&file.album_artist)).or_insert_with(|| ids.allocate());
    (album, artist)
}

pub fn wire_for<'a>(
    file: &'a SourceFile,
    sync_id: u64,
    album_pid: u64,
    artist_pid: u64,
    artwork_checksum: Option<u32>,
    artwork_cache_id: Option<u32>,
) -> TrackWire<'a> {
    let gapless: Option<Gapless> = gapless_for(&file.format);
    TrackWire {
        track_pid: sync_id,
        album_pid,
        artist_pid,
        title: &file.title,
        sort_title: &file.sort_title,
        artist: &file.artist,
        sort_artist: &file.sort_artist,
        album: &file.album,
        sort_album: &file.sort_album,
        album_artist: Some(&file.album_artist),
        sort_album_artist: None,
        genre: file.genre.as_deref(),
        composer: file.composer.as_deref(),
        copyright: None,
        comment: None,
        compilation: file.compilation,
        year: file.year,
        track: file.track,
        track_total: file.track_total,
        disc: file.disc,
        disc_total: file.disc_total,
        sample_rate: file.sample_rate,
        channels: file.channels,
        bit_depth: file.bit_depth,
        bit_rate_kbps: file.bit_rate_kbps,
        duration_ms: file.duration_ms,
        samples: file.samples,
        format: file.format,
        gapless,
        artwork_checksum: artwork_checksum.unwrap_or(0),
        artwork_cache_id,
        file_size: file.file_size,
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    #[test]
    fn missing_disc_number_matches_phone_default() {
        let source = file("song.mp3", "digest");
        for disc_number in [0, 1] {
            let mut observed = sample_track(1);
            observed.disc_number = disc_number;
            assert!(metadata_matches(&source, &observed));
        }
    }

    #[test]
    fn leaf_names_are_stable_and_safe() {
        assert_eq!(leaf(1, "m4a").len(), 8);
        assert!(leaf(1, "m4a").chars().all(|c| c.is_ascii_alphanumeric() || c == '.'));
        assert_ne!(leaf(1, "m4a"), leaf(2, "m4a"));
    }

    fn file(relative: &str, digest: &str) -> SourceFile {
        SourceFile {
            relative_path: relative.into(),
            absolute_path: PathBuf::from(relative),
            stat: crate::source::StatKey { size: 100, ino: 1, dev: 1, mtime_nsec: 0, ctime_nsec: 0 },
            digest: digest.into(),
            title: "Title".into(), artist: "Artist".into(), album: "Album".into(),
            album_artist: "Artist".into(), sort_title: "Title".into(), sort_artist: "Artist".into(),
            sort_album: "Album".into(), genre: None, composer: None, compilation: false,
            year: None, track: None, track_total: None, disc: None, disc_total: None,
            duration_ms: 1000, samples: 44100, sample_rate: 44100, channels: 2, bit_depth: 16,
            bit_rate_kbps: 128, format: crate::atc::metadata::WireFormat::MP3,
            file_size: 100, artwork_checksum: 0, cover: None,
        }
    }

    fn track(sync_id: u64, album_sync_id: u64, artist_sync_id: u64) -> Track {
        Track {
            sync_id, path: format!("iTunes_Control/Music/F00/{sync_id}.mp3"),
            title: "Title".into(), artist: "Artist".into(), album: "Album".into(),
            album_artist: "Artist".into(), album_sync_id, artist_sync_id,
            sort_title: "Title".into(), sort_artist: "Artist".into(), sort_album: "Album".into(),
            sort_album_artist: String::new(), genre: None, composer: None, comment: None,
            compilation: false, year: 0, track_number: 0, track_count: 0, disc_number: 0,
            disc_count: 0, duration_ms: 1000, file_size: 100,
        }
    }

    pub(crate) fn sample_track(sync_id: u64) -> Track {
        track(sync_id, sync_id + 1, sync_id + 2)
    }

    pub(crate) fn sample_snapshot(tracks: Vec<Track>) -> crate::catalogue::Snapshot {
        snapshot(tracks)
    }

    fn snapshot(tracks: Vec<Track>) -> crate::catalogue::Snapshot {
        let synced_items = tracks.len();
        crate::catalogue::Snapshot {
            identity: crate::catalogue::LibraryIdentity {
                catalog_id: 1, user_id: 2, library_id: "0000000000000003".into(),
            },
            database_pid: 10, primary_container_pid: 11, media_anchor: 5, tracks,
            out_of_scope: Vec::new(),
            state: crate::catalogue::LibraryState { db_info_rows: 1, synced_items, synced_containers: 1 },
        }
    }

    fn scan(files: Vec<SourceFile>) -> SourceSnapshot {
        SourceSnapshot { files, ignored: 0, cache_hits: 0, files_hashed: 0 }
    }

    fn state(files: BTreeMap<String, crate::source::CachedFile>) -> DeviceState {
        DeviceState { source_root: "/music".into(), library_id: "0000000000000003".into(), files, pending: None }
    }

    #[test]
    fn warm_unchanged_run_produces_no_mutations() {
        let source = scan(vec![file("a.mp3", "aaa")]);
        let mut cached = BTreeMap::new();
        let mut entry = source.files[0].to_cached();
        entry.sync_id = Some(20);
        entry.permanent_path = Some("iTunes_Control/Music/F00/AAAA.mp3".into());
        entry.installed_digest = Some("aaa".into());
        cached.insert("a.mp3".into(), entry);
        let plan = build(&source, &snapshot(vec![track(20, 21, 22)]), &state(cached), &BTreeMap::new(), false).unwrap();
        assert!(!plan.has_mutations());
        assert_eq!(plan.counts.unchanged, 1);
    }

    #[test]
    fn add_remove_and_replace_are_planned_whole() {
        let source = scan(vec![file("a.mp3", "aaa"), file("b.mp3", "bbb")]);
        let plan = build(&source, &snapshot(vec![track(20, 21, 22)]), &state(BTreeMap::new()), &BTreeMap::new(), false).unwrap();
        assert_eq!(plan.counts.added, 2);
        assert_eq!(plan.counts.removed, 1);
        assert!(plan.actions.iter().any(|a| matches!(a, Action::Insert { .. })));
        assert!(plan.actions.iter().any(|a| matches!(a, Action::Remove { .. })));

        let mut digests = BTreeMap::new();
        digests.insert(20u64, "bbb".to_owned());
        let plan = build(&source, &snapshot(vec![track(20, 21, 22)]), &state(BTreeMap::new()), &digests, false).unwrap();
        assert_eq!(plan.counts.added, 1);
        assert_eq!(plan.counts.unchanged, 1);
        assert_eq!(plan.counts.removed, 0);

        let mut cached = BTreeMap::new();
        let mut entry = source.files[0].to_cached();
        entry.sync_id = Some(20);
        entry.installed_digest = Some("old".into());
        cached.insert("a.mp3".into(), entry);
        let plan = build(&source, &snapshot(vec![track(20, 21, 22)]), &state(cached), &BTreeMap::new(), false).unwrap();
        assert_eq!(plan.counts.replaced, 1);
        assert_eq!(plan.counts.added, 1);
        assert_eq!(plan.counts.removed, 0);
        assert!(plan.actions.iter().any(|a| matches!(a, Action::Replace { old_sync_id: 20, .. })));
    }

    #[test]
    fn warm_cache_rename_adopts_the_same_phone_track() {
        let source = scan(vec![file("new.mp3", "aaa")]);
        let mut cached_entry = source.files[0].to_cached();
        cached_entry.relative_path = "old.mp3".into();
        cached_entry.sync_id = Some(20);
        cached_entry.installed_digest = Some("aaa".into());
        let mut cached = BTreeMap::new();
        cached.insert("old.mp3".into(), cached_entry);
        let plan = build(&source, &snapshot(vec![track(20, 21, 22)]), &state(cached), &BTreeMap::new(), false).unwrap();
        assert!(plan.actions.iter().any(|action| matches!(action, Action::Keep { relative, sync_id: 20 } if relative == "new.mp3")));
        assert!(!plan.actions.iter().any(|action| matches!(action, Action::Insert { .. } | Action::Remove { .. })));
    }

    #[test]
    fn duplicate_cached_digests_select_last_path_in_sorted_state() {
        let source = scan(vec![file("new.mp3", "aaa")]);
        let mut cached = BTreeMap::new();
        for (path, id) in [("z-old.mp3", 30), ("a-old.mp3", 20)] {
            let mut entry = source.files[0].to_cached();
            entry.relative_path = path.into();
            entry.sync_id = Some(id);
            entry.installed_digest = Some("aaa".into());
            cached.insert(path.into(), entry);
        }
        let snapshot = snapshot(vec![track(20, 21, 22), track(30, 31, 32)]);
        for _ in 0..8 {
            let plan = build(&source, &snapshot, &state(cached.clone()), &BTreeMap::new(), false).unwrap();
            assert!(matches!(&plan.actions[0], Action::Keep { relative, sync_id: 30 } if relative == "new.mp3"));
            assert!(matches!(&plan.actions[1], Action::Remove { sync_id: 20, .. }));
        }
    }

    #[test]
    fn duplicate_source_content_does_not_share_one_phone_track() {
        let source = scan(vec![file("a.mp3", "aaa"), file("b.mp3", "aaa")]);
        let mut cached_entry = source.files[0].to_cached();
        cached_entry.relative_path = "old.mp3".into();
        cached_entry.sync_id = Some(20);
        cached_entry.installed_digest = Some("aaa".into());
        let mut cached = BTreeMap::new();
        cached.insert("old.mp3".into(), cached_entry);
        let plan = build(&source, &snapshot(vec![track(20, 21, 22)]), &state(cached), &BTreeMap::new(), false).unwrap();
        assert_eq!(plan.counts.added, 2, "ambiguous duplicate content is not silently collapsed");
        assert_eq!(plan.counts.unchanged, 0);
        assert_eq!(plan.counts.removed, 1);
    }

    #[test]
    fn same_bytes_repair_the_projection_or_replace_changed_audio_facts() {
        let mut source_file = file("a.mp3", "aaa");
        source_file.artist = "Changed artist".into();
        let source = scan(vec![source_file]);
        let mut cached = BTreeMap::new();
        let mut entry = source.files[0].to_cached();
        entry.sync_id = Some(20);
        entry.installed_digest = Some("aaa".into());
        cached.insert("a.mp3".into(), entry);
        let plan = build(&source, &snapshot(vec![track(20, 21, 22)]), &state(cached), &BTreeMap::new(), false).unwrap();
        assert!(plan.actions.iter().any(|action| matches!(action, Action::MetadataRepair { sync_id: 20, .. })));

        let mut source_file = file("a.mp3", "aaa");
        source_file.duration_ms = 9000;
        let source = scan(vec![source_file]);
        let mut cached = BTreeMap::new();
        let mut entry = source.files[0].to_cached();
        entry.sync_id = Some(20);
        entry.installed_digest = Some("aaa".into());
        cached.insert("a.mp3".into(), entry);
        let plan = build(&source, &snapshot(vec![track(20, 21, 22)]), &state(cached), &BTreeMap::new(), false).unwrap();
        assert!(plan.actions.iter().any(|action| matches!(action, Action::Replace { old_sync_id: 20, .. })));
    }

    #[test]
    fn chunk_prefers_installs_over_removals_and_respects_the_budget() {
        let actions = vec![
            Action::Remove { sync_id: 90, path: String::new() },
            Action::Insert { relative: "a.mp3".into(), sync_id: 10, album_pid: 11, artist_pid: 12, path: "a".into() },
            Action::Replace { relative: "b.mp3".into(), old_sync_id: 91, sync_id: 20, album_pid: 21, artist_pid: 22, path: "b".into() },
            Action::Insert { relative: "c.mp3".into(), sync_id: 30, album_pid: 31, artist_pid: 32, path: "c".into() },
        ];
        let plan = Plan { actions, counts: Counts::default() };
        let first = plan.chunk(4).unwrap();
        assert!(matches!(first.actions[0], Action::Insert { .. }));
        assert_eq!(first.actions.len(), 2, "an insert plus a replace fill three operation slots");
        assert!(!first.actions.iter().any(|action| matches!(action, Action::Remove { .. })));
        assert_eq!(plan.chunk(2).unwrap().actions.len(), 1, "one slot fits exactly one insert");
        assert!(plan.chunk(1).is_err(), "a session needs a slot for update_db_info");
    }

    #[test]
    fn empty_source_requires_explicit_permission() {
        let plan = build(&scan(vec![]), &snapshot(vec![]), &state(BTreeMap::new()), &BTreeMap::new(), false);
        assert!(plan.is_err());
        let plan = build(&scan(vec![]), &snapshot(vec![]), &state(BTreeMap::new()), &BTreeMap::new(), true).unwrap();
        assert_eq!(plan.counts.removed, 0);
    }

    #[test]
    fn allocator_avoids_existing_ids() {
        let track = Track {
            sync_id: 5, path: String::new(), title: String::new(), artist: String::new(),
            album: String::new(), album_artist: String::new(), album_sync_id: 6, artist_sync_id: 7,
            sort_title: String::new(), sort_artist: String::new(), sort_album: String::new(),
            sort_album_artist: String::new(), genre: None, composer: None, comment: None,
            compilation: false, year: 0, track_number: 0, track_count: 0, disc_number: 0,
            disc_count: 0, duration_ms: 0, file_size: 0,
        };
        let mut ids = IdAllocator::new(&[track]);
        assert_ne!(ids.allocate(), 5);
        assert_ne!(ids.allocate(), 6);
    }
}
