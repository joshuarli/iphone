use std::{
    fs::{self, File, OpenOptions},
    io::{BufReader, Read, Write},
    os::unix::fs::OpenOptionsExt,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};

use anyhow::{Context, Result, anyhow, ensure};

use super::{
    hex_hash,
    source::{ReadOnlySource, Resource, assert_source_unchanged},
};

const CHUNK: usize = 1024 * 1024;
static TRANSFER_SEQUENCE: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Default)]
pub struct Cancellation {
    local: std::sync::atomic::AtomicBool,
}

impl Cancellation {
    pub fn new() -> Self {
        Self::default()
    }

    #[cfg(test)]
    pub fn request(&self) {
        self.local.store(true, Ordering::SeqCst);
    }

    pub fn is_requested(&self) -> bool {
        self.local.load(Ordering::SeqCst) || crate::signal::cancelled()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TransferResult {
    pub bytes: u64,
    pub sha256: String,
}

pub(crate) struct TempFile {
    path: PathBuf,
    file: Option<File>,
}

impl TempFile {
    pub(crate) fn create(parent: &Path) -> Result<Self> {
        fs::create_dir_all(parent).with_context(|| format!("creating {}", parent.display()))?;
        let nanos = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_nanos();
        let sequence = TRANSFER_SEQUENCE.fetch_add(1, Ordering::SeqCst);
        let name = format!(".iphone-photos-{}-{nanos}-{sequence:x}.part", std::process::id());
        let path = parent.join(name);
        let file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&path)
            .with_context(|| format!("creating temporary export file {}", path.display()))?;
        Ok(Self { path, file: Some(file) })
    }

    pub(crate) fn file(&mut self) -> Result<&mut File> {
        self.file.as_mut().context("temporary export file already consumed")
    }

    pub(crate) fn publish(mut self, destination: &Path) -> Result<()> {
        let mut file = self.file.take().context("temporary export file already consumed")?;
        file.flush().context("flushing exported file")?;
        file.sync_all().context("syncing exported file")?;
        drop(file);
        let parent = destination.parent().context("pull destination has no parent")?;
        fs::File::open(parent).and_then(|directory| directory.sync_all())
            .with_context(|| format!("syncing destination directory {}", parent.display()))?;
        match fs::hard_link(&self.path, destination) {
            Ok(()) => {}
            Err(error) if matches!(error.raw_os_error(), Some(libc::EXDEV | libc::ENOTSUP | libc::EPERM)) => {
                ensure!(
                    !destination.exists(),
                    "destination {} appeared during transfer",
                    destination.display()
                );
                fs::rename(&self.path, destination)
                    .with_context(|| format!("publishing {} to {}", self.path.display(), destination.display()))?;
            }
            Err(error) => {
                return Err(error).with_context(|| format!("publishing {} to {}", self.path.display(), destination.display()));
            }
        }
        if let Err(error) = fs::remove_file(&self.path) {
            eprintln!("warning: temporary file {} could not be removed: {error}", self.path.display());
        }
        if let Err(error) = fs::File::open(parent).and_then(|directory| directory.sync_all()) {
            eprintln!("warning: destination directory {} could not be synced: {error}", parent.display());
        }
        Ok(())
    }
}

impl Drop for TempFile {
    fn drop(&mut self) {
        if self.file.take().is_some() {
            let _ = fs::remove_file(&self.path);
        }
    }
}

pub fn hash_local(path: &Path) -> Result<(u64, String)> {
    use sha2::{Digest, Sha256};
    let mut reader = BufReader::new(File::open(path).with_context(|| format!("opening {}", path.display()))?);
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; CHUNK];
    let mut total = 0u64;
    loop {
        let read = reader.read(&mut buffer).with_context(|| format!("reading {}", path.display()))?;
        if read == 0 {
            break;
        }
        total = total.checked_add(read as u64).context("local file length overflow")?;
        hasher.update(&buffer[..read]);
    }
    Ok((total, hex_hash(hasher.finalize())))
}

pub fn transfer<S: ReadOnlySource>(
    source: &mut S,
    resource: &Resource,
    destination: &Path,
    cancel: &Cancellation,
) -> Result<TransferResult> {
    let expected = resource.version.size;
    assert_source_unchanged(source, &resource.source_path, &resource.version)?;
    let parent = destination.parent().context("pull path has no parent")?;
    let mut temporary = TempFile::create(parent)?;
    let mut reader = source.open(&resource.source_path)?;
    use sha2::{Digest, Sha256};
    let mut hasher = Sha256::new();
    let mut total = 0u64;
    let mut failure = None;
    loop {
        if cancel.is_requested() {
            failure = Some(anyhow!("pull cancelled"));
            break;
        }
        let chunk = match reader.read_chunk(CHUNK) {
            Ok(chunk) => chunk,
            Err(error) => {
                failure = Some(error);
                break;
            }
        };
        if chunk.is_empty() {
            break;
        }
        if chunk.len() > CHUNK {
            failure = Some(anyhow!("AFC read of {} returned {} bytes for a bounded request", resource.source_path, chunk.len()));
            break;
        }
        let next = match total.checked_add(chunk.len() as u64) {
            Some(next) => next,
            None => {
                failure = Some(anyhow!("pulled length overflow"));
                break;
            }
        };
        if next > expected {
            failure = Some(anyhow!("source {} grew beyond its observed size {expected}", resource.source_path));
            break;
        }
        let temporary_display = temporary.path.display().to_string();
        if let Err(error) = temporary.file().and_then(|file| {
            file.write_all(&chunk).with_context(|| format!("writing {temporary_display}"))
        }) {
            failure = Some(error);
            break;
        }
        hasher.update(&chunk);
        total = next;
    }
    let close_result = reader.close();
    if let Some(error) = failure {
        let _ = close_result;
        return Err(error);
    }
    close_result?;
    drop(reader);
    ensure!(total == expected, "source {} ended at {total} bytes, expected {expected}", resource.source_path);
    assert_source_unchanged(source, &resource.source_path, &resource.version)?;
    ensure!(!destination.exists(), "destination {} appeared during transfer", destination.display());
    let sha256 = hex_hash(hasher.finalize());
    temporary.publish(destination)?;
    Ok(TransferResult { bytes: total, sha256 })
}
