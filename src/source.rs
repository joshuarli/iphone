use std::{
    collections::BTreeMap,
    fmt,
    fs,
    io::{Cursor, Read},
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, bail, ensure};
use lofty::{
    file::{AudioFile, FileType, TaggedFileExt},
    picture::PictureType,
    tag::{Accessor, ItemKey},
};
use sha2::{Digest, Sha256};

use crate::atc::metadata::{Gapless, WireFormat};

pub const MAX_AUDIO_BYTES: u64 = 64 * 1024 * 1024;
pub const MAX_ARTWORK_BYTES: usize = 8 * 1024 * 1024;
const SUPPORTED: &[&str] = &["mp3", "m4a", "flac", "wav", "aiff", "aif"];

#[derive(Debug)]
struct MissingRequiredTag(&'static str);

impl fmt::Display for MissingRequiredTag {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "source has no {}", self.0)
    }
}

impl std::error::Error for MissingRequiredTag {}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct StatKey {
    pub size: u64,
    pub ino: u64,
    pub dev: u64,
    pub mtime_nsec: i64,
    pub ctime_nsec: i64,
}

impl StatKey {
    pub fn of(metadata: &fs::Metadata) -> Self {
        Self {
            size: metadata.len(),
            ino: metadata.ino(),
            dev: metadata.dev(),
            mtime_nsec: metadata.mtime_nsec(),
            ctime_nsec: metadata.ctime_nsec(),
        }
    }
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct CachedFile {
    pub relative_path: String,
    pub stat: StatKey,
    pub digest: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub album_artist: String,
    pub sort_title: String,
    pub sort_artist: String,
    pub sort_album: String,
    pub genre: Option<String>,
    pub composer: Option<String>,
    pub compilation: bool,
    pub year: Option<u32>,
    pub track: Option<u32>,
    pub track_total: Option<u32>,
    pub disc: Option<u32>,
    pub disc_total: Option<u32>,
    pub duration_ms: u64,
    pub samples: u64,
    pub sample_rate: u32,
    pub channels: u8,
    pub bit_depth: u8,
    pub bit_rate_kbps: u32,
    pub format: String,
    pub file_size: u64,
    pub artwork_sha256: Option<String>,
    pub artwork_bytes: Option<usize>,
    pub artwork_checksum: u32,
    pub artwork_data_b64: Option<String>,
    pub sync_id: Option<u64>,
    pub permanent_path: Option<String>,
    pub installed_digest: Option<String>,
}

#[derive(Clone, Debug)]
pub struct Cover {
    pub bytes: Vec<u8>,
    pub sha256: String,
    pub checksum: u32,
}

#[derive(Clone, Debug)]
pub struct SourceFile {
    pub relative_path: String,
    pub absolute_path: PathBuf,
    pub stat: StatKey,
    pub digest: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub album_artist: String,
    pub sort_title: String,
    pub sort_artist: String,
    pub sort_album: String,
    pub genre: Option<String>,
    pub composer: Option<String>,
    pub compilation: bool,
    pub year: Option<u32>,
    pub track: Option<u32>,
    pub track_total: Option<u32>,
    pub disc: Option<u32>,
    pub disc_total: Option<u32>,
    pub duration_ms: u64,
    pub samples: u64,
    pub sample_rate: u32,
    pub channels: u8,
    pub bit_depth: u8,
    pub bit_rate_kbps: u32,
    pub format: WireFormat,
    pub file_size: u64,
    pub artwork_checksum: u32,
    pub cover: Option<Cover>,
}

impl SourceFile {
    fn format_name(&self) -> &'static str {
        if self.format.audio_format == WireFormat::MP3.audio_format { "mp3" }
        else if self.format.audio_format == WireFormat::ALAC.audio_format { "alac" }
        else if self.format.audio_format == WireFormat::AAC.audio_format { "aac" }
        else if self.format.audio_format == WireFormat::FLAC.audio_format { "flac" }
        else if self.format.audio_format == WireFormat::WAV.audio_format { "wav" }
        else { "aiff" }
    }

    pub fn to_cached(&self) -> CachedFile {
        CachedFile {
            relative_path: self.relative_path.clone(),
            stat: self.stat.clone(),
            digest: self.digest.clone(),
            title: self.title.clone(),
            artist: self.artist.clone(),
            album: self.album.clone(),
            album_artist: self.album_artist.clone(),
            sort_title: self.sort_title.clone(),
            sort_artist: self.sort_artist.clone(),
            sort_album: self.sort_album.clone(),
            genre: self.genre.clone(),
            composer: self.composer.clone(),
            compilation: self.compilation,
            year: self.year,
            track: self.track,
            track_total: self.track_total,
            disc: self.disc,
            disc_total: self.disc_total,
            duration_ms: self.duration_ms,
            samples: self.samples,
            sample_rate: self.sample_rate,
            channels: self.channels,
            bit_depth: self.bit_depth,
            bit_rate_kbps: self.bit_rate_kbps,
            format: self.format_name().to_owned(),
            file_size: self.file_size,
            artwork_sha256: self.cover.as_ref().map(|c| c.sha256.clone()),
            artwork_bytes: self.cover.as_ref().map(|c| c.bytes.len()),
            artwork_checksum: self.cover.as_ref().map_or(0, |c| c.checksum),
            artwork_data_b64: self.cover.as_ref().map(|c| base64(&c.bytes)),
            sync_id: None,
            permanent_path: None,
            installed_digest: None,
        }
    }
}

#[derive(Debug)]
pub struct SourceSnapshot {
    pub root: PathBuf,
    pub files: Vec<SourceFile>,
    pub ignored: usize,
    pub cache_hits: usize,
    pub files_hashed: usize,
}

struct ScanOptions<'a> {
    cache: &'a BTreeMap<String, CachedFile>,
    verify: bool,
}

/// Preflight the entire selection before any device mutation. An incomplete
/// traversal is a hard error: never prune a phone album because its source
/// folder could not be read.
pub fn scan(root: &Path, cache: &BTreeMap<String, CachedFile>, verify: bool) -> Result<SourceSnapshot> {
    let canonical = root.canonicalize().with_context(|| format!("source root {} is missing or unreadable", root.display()))?;
    ensure!(canonical.is_dir(), "source root {} is not a directory", root.display());
    let options = ScanOptions { cache, verify };
    let mut files = Vec::new();
    let mut ignored = 0usize;
    let mut cache_hits = 0usize;
    let mut files_hashed = 0usize;
    walk(&canonical, &canonical, &options, &mut files, &mut ignored, &mut cache_hits, &mut files_hashed)?;
    files.sort_by(|a, b| a.relative_path.cmp(&b.relative_path));
    check_duplicate_paths(&files)?;
    Ok(SourceSnapshot { root: canonical, files, ignored, cache_hits, files_hashed })
}

fn walk(
    root: &Path,
    directory: &Path,
    options: &ScanOptions<'_>,
    files: &mut Vec<SourceFile>,
    ignored: &mut usize,
    cache_hits: &mut usize,
    files_hashed: &mut usize,
) -> Result<()> {
    let mut entries: Vec<_> = fs::read_dir(directory)
        .with_context(|| format!("traversing {}", directory.display()))?
        .collect::<std::io::Result<_>>()?;
    entries.sort_by_key(|entry| entry.file_name());
    for entry in entries {
        let path = entry.path();
        let metadata = fs::symlink_metadata(&path).with_context(|| format!("stat of {}", path.display()))?;
        if metadata.file_type().is_symlink() {
            let target = fs::canonicalize(&path).with_context(|| format!("resolving symlink {}", path.display()))?;
            ensure!(target.starts_with(root), "symlink {} escapes the source root", path.display());
        }
        if metadata.is_dir() {
            walk(root, &path, options, files, ignored, cache_hits, files_hashed)?;
            continue;
        }
        ensure!(metadata.is_file(), "unsupported special file {}", path.display());
        let extension = path.extension().and_then(|ext| ext.to_str()).unwrap_or("").to_ascii_lowercase();
        if !SUPPORTED.contains(&extension.as_str()) {
            *ignored += 1;
            continue;
        }
        ensure!(metadata.len() > 0 && metadata.len() <= MAX_AUDIO_BYTES, "{} has an unsupported size", path.display());
        let stat = StatKey::of(&metadata);
        let relative = path.strip_prefix(root)?.to_string_lossy().into_owned();
        let cached = options.cache.get(&relative);
        let can_reuse = !options.verify
            && cached.is_some_and(|entry| entry.stat == stat && entry.format != "unsupported");
        let (digest, metadata_view, cover) = if can_reuse {
            *cache_hits += 1;
            let cached = cached.unwrap();
            let digest = cached.digest.clone();
            let mut view = cached.clone();
            view.stat = stat.clone();
            (digest, view, None)
        } else {
            let digest = hash_file(&path)?;
            match read_tags(&path, &extension, &digest) {
                Ok((view, cover)) => {
                    *files_hashed += 1;
                    (digest, view, Some(cover))
                }
                Err(error) if error.downcast_ref::<MissingRequiredTag>().is_some() => {
                    println!("Skipping {}: {error}", path.display());
                    *ignored += 1;
                    continue;
                }
                Err(error) => return Err(error.context(format!("reading tags of {}", path.display()))),
            }
        };
        let format = parse_format(&metadata_view.format)?;
        let source = SourceFile {
            relative_path: relative,
            absolute_path: path,
            stat,
            digest,
            title: metadata_view.title,
            artist: metadata_view.artist,
            album: metadata_view.album,
            album_artist: metadata_view.album_artist,
            sort_title: metadata_view.sort_title,
            sort_artist: metadata_view.sort_artist,
            sort_album: metadata_view.sort_album,
            genre: metadata_view.genre,
            composer: metadata_view.composer,
            compilation: metadata_view.compilation,
            year: metadata_view.year,
            track: metadata_view.track,
            track_total: metadata_view.track_total,
            disc: metadata_view.disc,
            disc_total: metadata_view.disc_total,
            duration_ms: metadata_view.duration_ms,
            samples: metadata_view.samples,
            sample_rate: metadata_view.sample_rate,
            channels: metadata_view.channels,
            bit_depth: metadata_view.bit_depth,
            bit_rate_kbps: metadata_view.bit_rate_kbps,
            format,
            file_size: metadata.len(),
            artwork_checksum: metadata_view.artwork_checksum,
            cover,
        };
        files.push(source);
    }
    Ok(())
}

fn check_duplicate_paths(files: &[SourceFile]) -> Result<()> {
    let mut seen = std::collections::BTreeSet::new();
    for file in files {
        ensure!(seen.insert(&file.relative_path), "duplicate source path {}", file.relative_path);
    }
    Ok(())
}

pub fn hash_file(path: &Path) -> Result<String> {
    let mut file = fs::File::open(path).with_context(|| format!("opening {} for hashing", path.display()))?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; 256 * 1024];
    loop {
        let count = file.read(&mut buffer)?;
        if count == 0 { break; }
        hasher.update(&buffer[..count]);
    }
    Ok(hex(&hasher.finalize()))
}

fn base64(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity((bytes.len() + 2) / 3 * 4);
    for chunk in bytes.chunks(3) {
        let n = ((chunk[0] as u32) << 16)
            | ((chunk.get(1).copied().unwrap_or(0) as u32) << 8)
            | chunk.get(2).copied().unwrap_or(0) as u32;
        out.push(TABLE[((n >> 18) & 63) as usize] as char);
        out.push(TABLE[((n >> 12) & 63) as usize] as char);
        out.push(if chunk.len() > 1 { TABLE[((n >> 6) & 63) as usize] as char } else { '=' });
        out.push(if chunk.len() > 2 { TABLE[(n & 63) as usize] as char } else { '=' });
    }
    out
}

fn decode_base64(value: &str) -> Result<Vec<u8>> {
    let bytes = value.as_bytes();
    ensure!(bytes.len() % 4 == 0, "invalid base64 length");
    let value = |b: u8| -> Result<u8> {
        match b {
            b'A'..=b'Z' => Ok(b - b'A'),
            b'a'..=b'z' => Ok(b - b'a' + 26),
            b'0'..=b'9' => Ok(b - b'0' + 52),
            b'+' => Ok(62),
            b'/' => Ok(63),
            _ => bail!("invalid base64 character"),
        }
    };
    let mut out = Vec::with_capacity(bytes.len() / 4 * 3);
    for chunk in bytes.chunks(4) {
        let n = ((value(chunk[0])? as u32) << 18)
            | ((value(chunk[1])? as u32) << 12)
            | ((if chunk[2] == b'=' { 0 } else { value(chunk[2])? }) as u32) << 6
            | (if chunk[3] == b'=' { 0 } else { value(chunk[3])? }) as u32;
        out.push((n >> 16) as u8);
        if chunk[2] != b'=' { out.push((n >> 8) as u8); }
        if chunk[3] != b'=' { out.push(n as u8); }
    }
    Ok(out)
}

pub fn cover_bytes(cached: &CachedFile) -> Result<Vec<u8>> {
    match &cached.artwork_data_b64 {
        Some(value) => decode_base64(value),
        None => Ok(Vec::new()),
    }
}

fn hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push(HEX[(byte >> 4) as usize] as char);
        out.push(HEX[(byte & 15) as usize] as char);
    }
    out
}

fn parse_format(name: &str) -> Result<WireFormat> {
    match name {
        "mp3" => Ok(WireFormat::MP3),
        "alac" => Ok(WireFormat::ALAC),
        "aac" => Ok(WireFormat::AAC),
        "flac" => Ok(WireFormat::FLAC),
        "wav" => Ok(WireFormat::WAV),
        "aiff" => Ok(WireFormat::AIFF),
        other => bail!("unsupported source format {other}"),
    }
}

fn read_tags(path: &Path, extension: &str, digest: &str) -> Result<(CachedFile, Cover)> {
    let tagged = lofty::read_from_path(path)
        .with_context(|| format!("reading tags from {} (protected or malformed audio is unsupported)", path.display()))?;
    let file_type = tagged.file_type();
    let properties = tagged.properties();
    ensure!(properties.duration().as_millis() > 0, "{} has no readable duration", path.display());
    let sample_rate = properties.sample_rate().context("source has no sample rate")?;
    let channels = properties.channels().context("source has no channel count")?;
    ensure!(sample_rate > 0 && channels > 0, "invalid source audio properties");
    let bit_depth = properties.bit_depth().filter(|depth| *depth > 0);
    let duration_ms = properties.duration().as_millis() as u64;
    let samples = duration_ms * u64::from(sample_rate) / 1000;
    ensure!(samples > 0, "source duration is too short");

    let format = match file_type {
        FileType::Mpeg => "mp3",
        FileType::Mp4 if bit_depth.is_some() => "alac",
        FileType::Mp4 => "aac",
        FileType::Flac => "flac",
        FileType::Wav => "wav",
        FileType::Aiff => "aiff",
        other => bail!("unsupported audio container {other:?}"),
    };
    ensure!(extension != "m4a" || matches!(file_type, FileType::Mp4), "m4a extension does not contain MP4 audio");
    ensure!(extension != "mp3" || file_type == FileType::Mpeg, "mp3 extension does not contain MPEG audio");

    let tag = tagged.primary_tag().or_else(|| tagged.tags().first());
    let text = |key: &ItemKey| -> Option<String> {
        tag.and_then(|t| t.get_string(key)).map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned)
    };
    let title = text(&ItemKey::TrackTitle).ok_or(MissingRequiredTag("title"))?;
    let artist = text(&ItemKey::TrackArtist).ok_or(MissingRequiredTag("artist"))?;
    let album = text(&ItemKey::AlbumTitle).ok_or(MissingRequiredTag("album"))?;
    let album_artist = text(&ItemKey::AlbumArtist).unwrap_or_else(|| artist.clone());
    let sort_title = text(&ItemKey::TrackTitleSortOrder).unwrap_or_else(|| title.clone());
    let sort_artist = text(&ItemKey::TrackArtistSortOrder).unwrap_or_else(|| artist.clone());
    let sort_album = text(&ItemKey::AlbumTitleSortOrder).unwrap_or_else(|| album.clone());
    let genre = text(&ItemKey::Genre);
    let composer = text(&ItemKey::Composer);
    let compilation = tag.and_then(|t| t.get(&ItemKey::FlagCompilation))
        .and_then(|item| match item.value() { lofty::tag::ItemValue::Text(text) => text.parse::<bool>().ok(), _ => None })
        .unwrap_or(false);
    let year = text(&ItemKey::Year).and_then(|y| y.chars().take(4).collect::<String>().parse().ok());
    let (track, track_total) = match tag {
        Some(tag) => (tag.track(), tag.track_total()),
        None => (None, None),
    };
    let (disc, disc_total) = match tag {
        Some(tag) => (tag.disk(), tag.disk_total()),
        None => (None, None),
    };
    let bit_rate_kbps = properties.audio_bitrate().or_else(|| properties.overall_bitrate()).unwrap_or(0) as u32;

    let cover = extract_cover(tag, file_type)?;
    let cached = CachedFile {
        relative_path: String::new(),
        stat: StatKey { size: 0, ino: 0, dev: 0, mtime_nsec: 0, ctime_nsec: 0 },
        digest: digest.to_owned(),
        title, artist, album, album_artist, sort_title, sort_artist, sort_album,
        genre, composer, compilation, year, track, track_total, disc, disc_total,
        duration_ms, samples, sample_rate, channels,
        bit_depth: bit_depth.unwrap_or(0), bit_rate_kbps, format: format.to_owned(),
        file_size: 0,
        artwork_sha256: cover.as_ref().map(|c| c.sha256.clone()),
        artwork_bytes: cover.as_ref().map(|c| c.bytes.len()),
        artwork_checksum: cover.as_ref().map_or(0, |c| c.checksum),
        artwork_data_b64: cover.as_ref().map(|c| base64(&c.bytes)),
        sync_id: None,
        permanent_path: None,
        installed_digest: None,
    };
    Ok((cached, cover.unwrap_or(Cover { bytes: Vec::new(), sha256: String::new(), checksum: 0 })))
}

fn extract_cover(tag: Option<&lofty::tag::Tag>, file_type: FileType) -> Result<Option<Cover>> {
    let Some(tag) = tag else { return Ok(None) };
    let pictures = tag.pictures();
    if pictures.len() > 1 {
        return Ok(None);
    }
    let Some(picture) = pictures.first().or_else(|| tag.get_picture_type(PictureType::CoverFront)) else {
        return Ok(None);
    };
    let original = picture.data();
    let bytes = if picture.mime_type() == Some(&lofty::picture::MimeType::Jpeg) || original.starts_with(&[0xff, 0xd8, 0xff]) {
        original.to_vec()
    } else if original.starts_with(b"\x89PNG\r\n\x1a\n") {
        png_to_jpeg(original)?
    } else {
        return Ok(None);
    };
    ensure!(bytes.len() <= MAX_ARTWORK_BYTES, "embedded artwork is too large");
    let header = if file_type == FileType::Mp4 { 17 } else { 1 };
    let checksum = (bytes.len() + header) as u32;
    let sha256 = hex(&Sha256::digest(&bytes));
    Ok(Some(Cover { bytes, sha256, checksum }))
}

fn png_to_jpeg(png: &[u8]) -> Result<Vec<u8>> {
    let decoder = png::Decoder::new(Cursor::new(png));
    let mut reader = decoder.read_info().context("decoding embedded PNG artwork")?;
    let (width, height, color_type, bit_depth) = {
        let info = reader.info();
        (info.width, info.height, info.color_type, info.bit_depth)
    };
    ensure!(width <= u16::MAX as u32 && height <= u16::MAX as u32, "artwork is too large");
    ensure!(bit_depth == png::BitDepth::Eight, "unsupported PNG artwork bit depth");
    ensure!(
        matches!(color_type, png::ColorType::Rgb | png::ColorType::Rgba),
        "unsupported PNG artwork color type {color_type:?}"
    );
    let output_size = reader.output_buffer_size().context("PNG artwork has no output size")?;
    ensure!(output_size <= MAX_ARTWORK_BYTES, "embedded PNG artwork is too large");
    let mut buffer = vec![0u8; output_size];
    let info = reader.next_frame(&mut buffer).context("decoding embedded PNG artwork frame")?;
    let rgb = match info.color_type {
        png::ColorType::Rgb => buffer[..info.buffer_size()].to_vec(),
        png::ColorType::Rgba => {
            let mut out = Vec::with_capacity(info.width as usize * info.height as usize * 3);
            for pixel in buffer[..info.buffer_size()].chunks_exact(4) {
                out.extend_from_slice(&pixel[..3]);
            }
            out
        }
        other => bail!("unsupported PNG artwork color type {other:?}"),
    };
    let mut encoded = Vec::new();
    {
        let mut encoder = jpeg_encoder::Encoder::new(&mut encoded, 95);
        encoder.set_sampling_factor(jpeg_encoder::SamplingFactor::R_4_4_4);
        encoder.encode(&rgb, info.width as u16, info.height as u16, jpeg_encoder::ColorType::Rgb)
            .context("encoding artwork as JPEG")?;
    }
    Ok(encoded)
}

pub fn gapless_for(format: &WireFormat) -> Option<Gapless> {
    if format.audio_format == WireFormat::ALAC.audio_format {
        Some(Gapless { delay: 0, drain: 0, heuristic: 1, resynch: 0 })
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    #[test]
    fn maps_supported_formats() {
        assert_eq!(parse_format("mp3").unwrap().audio_format, 301);
        assert_eq!(parse_format("alac").unwrap().audio_format, 601);
        assert!(parse_format("ogg").is_err());
    }

    #[test]
    fn hex_is_lowercase_sha256() {
        assert_eq!(hex(&Sha256::digest(b"abc")), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
    }

    #[test]
    fn scans_licensed_audio_fixtures_without_transcoding() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
        let mut nested = root.clone();
        nested.push(".");
        let snapshot = scan(&nested, &BTreeMap::new(), false).unwrap();
        assert!(snapshot.files.len() >= 6, "found {} files", snapshot.files.len());
        let mp3 = snapshot.files.iter().find(|f| f.relative_path.ends_with("tone-mp3-vbr.mp3")).unwrap();
        assert_eq!(mp3.format, WireFormat::MP3);
        assert_eq!(mp3.title, "Format title");
        assert_eq!(mp3.artist, "Format artist");
        assert_eq!(mp3.album, "Format album");
        assert_eq!((mp3.track, mp3.track_total), (Some(3), Some(9)));
        assert!(mp3.duration_ms > 0 && mp3.samples > 0);
        assert_eq!(mp3.digest.len(), 64);
        let alac = snapshot.files.iter().find(|f| f.relative_path.ends_with("tone-alac.m4a")).unwrap();
        assert_eq!(alac.format, WireFormat::ALAC);
        assert_eq!(alac.bit_depth, 16);
    }

    #[test]
    fn skips_files_without_required_tags() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join(".work/tmp/skip-untagged")
            .join(std::process::id().to_string());
        fs::create_dir_all(&dir).unwrap();
        let samples = 8000u32;
        let mut wav = Vec::new();
        wav.extend_from_slice(b"RIFF");
        wav.extend_from_slice(&(36u32 + samples).to_le_bytes());
        wav.extend_from_slice(b"WAVEfmt ");
        wav.extend_from_slice(&16u32.to_le_bytes());
        wav.extend_from_slice(&1u16.to_le_bytes());
        wav.extend_from_slice(&1u16.to_le_bytes());
        wav.extend_from_slice(&8000u32.to_le_bytes());
        wav.extend_from_slice(&16000u32.to_le_bytes());
        wav.extend_from_slice(&2u16.to_le_bytes());
        wav.extend_from_slice(&16u16.to_le_bytes());
        wav.extend_from_slice(b"data");
        wav.extend_from_slice(&samples.to_le_bytes());
        wav.resize(wav.len() + samples as usize, 0);
        fs::write(dir.join("untagged.wav"), &wav).unwrap();

        let snapshot = scan(&dir, &BTreeMap::new(), false).unwrap();
        assert!(snapshot.files.is_empty());
        assert_eq!(snapshot.ignored, 1);
        assert_eq!(snapshot.files_hashed, 0);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn malformed_audio_still_fails_the_scan() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join(".work/tmp/skip-malformed")
            .join(std::process::id().to_string());
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("bad.wav"), b"not a wav").unwrap();
        assert!(scan(&dir, &BTreeMap::new(), false).is_err());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn reuses_cache_on_stat_match_and_rehashes_on_change() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
        let first = scan(&root, &BTreeMap::new(), false).unwrap();
        let mut cache = BTreeMap::new();
        for file in &first.files {
            cache.insert(file.relative_path.clone(), file.to_cached());
        }
        let second = scan(&root, &cache, false).unwrap();
        assert_eq!(second.cache_hits, first.files.len());
        assert_eq!(second.files_hashed, 0);
        let third = scan(&root, &cache, true).unwrap();
        assert_eq!(third.files_hashed, first.files.len());
        assert_eq!(third.cache_hits, 0);
    }

    #[test]
    fn scan_timings_on_licensed_fixtures() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
        let started = Instant::now();
        let cold = scan(&root, &BTreeMap::new(), false).unwrap();
        let cold_ms = started.elapsed().as_secs_f64() * 1000.0;
        let mut cache = BTreeMap::new();
        for file in &cold.files {
            cache.insert(file.relative_path.clone(), file.to_cached());
        }
        let started = Instant::now();
        let warm = scan(&root, &cache, false).unwrap();
        let warm_ms = started.elapsed().as_secs_f64() * 1000.0;
        eprintln!("scan {} files: cold {cold_ms:.3} ms ({} hashed), warm {warm_ms:.3} ms ({} cache hits)",
            cold.files.len(), cold.files_hashed, warm.cache_hits);
        assert_eq!(warm.files_hashed, 0);
        assert_eq!(warm.cache_hits, cold.files.len());
    }

    #[test]
    fn refuses_embedded_png_artwork_past_the_upload_budget() {
        let mut png = Vec::new();
        {
            let mut encoder = png::Encoder::new(&mut png, 2000, 2000);
            encoder.set_color(png::ColorType::Rgba);
            encoder.set_depth(png::BitDepth::Eight);
            let mut writer = encoder.write_header().unwrap();
            writer.write_image_data(&vec![0u8; 2000 * 2000 * 4]).unwrap();
        }
        let error = png_to_jpeg(&png).unwrap_err();
        assert!(error.to_string().contains("artwork"), "{error:#}");
    }

    #[test]
    fn refuses_audio_past_the_upload_limit() {
        let root = std::env::temp_dir().join(format!("iphone-size-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        fs::File::create(root.join("big.mp3")).unwrap().set_len(64 * 1024 * 1024 + 1).unwrap();
        let error = scan(&root, &BTreeMap::new(), false).unwrap_err();
        assert!(error.to_string().contains("unsupported size"), "{error:#}");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn refuses_embedded_artwork_past_the_upload_limit() {
        let mut tag = lofty::tag::Tag::new(lofty::tag::TagType::Id3v2);
        let mut bytes = vec![0u8; 8 * 1024 * 1024 + 1];
        bytes[..3].copy_from_slice(&[0xff, 0xd8, 0xff]);
        tag.push_picture(lofty::picture::Picture::new_unchecked(
            PictureType::CoverFront,
            Some(lofty::picture::MimeType::Jpeg),
            None,
            bytes,
        ));
        let error = extract_cover(Some(&tag), FileType::Mpeg).unwrap_err();
        assert!(error.to_string().contains("artwork"), "{error:#}");
    }

    #[test]
    fn refuses_symlinks_outside_the_source_root() {
        let root = std::env::temp_dir().join(format!("iphone-symlink-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("music")).unwrap();
        fs::write(root.join("outside.mp3"), b"not audio").unwrap();
        std::os::unix::fs::symlink(root.join("outside.mp3"), root.join("music/escape.mp3")).unwrap();
        let error = scan(&root.join("music"), &BTreeMap::new(), false).unwrap_err();
        assert!(error.to_string().contains("escapes the source root"));
        fs::remove_dir_all(root).unwrap();
    }
}
