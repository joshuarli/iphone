use std::{collections::BTreeMap, os::unix::fs::MetadataExt, path::{Path, PathBuf}};

use anyhow::{Context, Result, ensure};
use sha2::Digest;
use unicode_normalization::UnicodeNormalization;

use super::{
    hex_hash,
    source::{Enumeration, ReadOnlySource, Version, source_hash},
    state::ExportState,
    transfer::hash_local,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reason {
    Added,
    Changed,
    Missing,
    PhoneChanged,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    Unchanged { relative: String, local_path: String },
    Adopt { relative: String, local_path: String },
    Export { relative: String, source_path: String, version: Version, local_path: String, reason: Reason },
    Conflict { relative: String, local_path: String, reason: String },
}

#[derive(Debug, Default)]
pub struct Plan {
    pub actions: Vec<Action>,
    pub conflicts: usize,
}

impl Plan {
    #[cfg(test)]
    pub fn transfers(&self) -> usize {
        self.actions.iter().filter(|action| matches!(action, Action::Export { .. })).count()
    }

    #[cfg(test)]
    pub fn adaptations(&self) -> usize {
        self.actions.iter().filter(|action| matches!(action, Action::Adopt { .. })).count()
    }

    #[cfg(test)]
    pub fn unchanged(&self) -> usize {
        self.actions.iter().filter(|action| matches!(action, Action::Unchanged { .. })).count()
    }
}

enum LocalState {
    Missing,
    Symlink,
    Present { size: u64, mtime_ns: i64, path: PathBuf },
}

fn local_state(destination: &Path, local_relative: &str) -> Result<LocalState> {
    let path = destination.join(local_relative);
    let metadata = match std::fs::symlink_metadata(&path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(LocalState::Missing),
        Err(error) => return Err(error).with_context(|| format!("inspecting {}", path.display())),
    };
    if metadata.file_type().is_symlink() {
        return Ok(LocalState::Symlink);
    }
    ensure!(metadata.is_file(), "pull path {} is not a regular file", path.display());
    Ok(LocalState::Present { size: metadata.len(), mtime_ns: metadata.mtime_nsec(), path })
}

fn valid_component(name: &str) -> bool {
    !name.is_empty()
        && name != "."
        && name != ".."
        && !name.contains('/')
        && !name.contains('\\')
        && name.chars().all(|character| !character.is_control())
}

fn local_relative(source_relative: &str) -> Result<String> {
    let parts: Vec<_> = source_relative.split('/').collect();
    ensure!(!parts.is_empty() && parts.iter().all(|part| valid_component(part)), "unsafe source-relative path {source_relative}");
    let mut out = String::from("DCIM");
    for part in parts {
        out.push('/');
        out.push_str(part);
    }
    Ok(out)
}

fn version_suffix(version: &Version) -> String {
    let material = format!("{}:{}:{}", version.size, version.mtime_ns, version.birthtime_ns);
    hex_hash(sha2::Sha256::digest(material.as_bytes()))[..8].to_owned()
}

fn versioned_relative(base: &str, version: &Version) -> String {
    if let Some(dot) = base.rfind('.')
        && dot > base.rfind('/').unwrap_or(0) {
            return format!("{}.{}.{}", &base[..dot], version_suffix(version), &base[dot + 1..]);
        }
    format!("{}.{}", base, version_suffix(version))
}

fn collision_key(path: &str) -> String {
    path.nfc().flat_map(char::to_lowercase).collect()
}

pub fn build<S: ReadOnlySource>(
    source: &mut S,
    enumeration: &Enumeration,
    state: &ExportState,
    udid: &str,
    destination: &Path,
    verify: bool,
) -> Result<Plan> {
    let mut plan = Plan::default();
    let exported = state.device(udid).map(|device| &device.resources);
    let mut keys: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    for (index, resource) in enumeration.resources.iter().enumerate() {
        let base = match local_relative(&resource.relative) {
            Ok(base) => base,
            Err(error) => {
                plan.conflicts += 1;
                plan.actions.push(Action::Conflict {
                    relative: resource.relative.clone(),
                    local_path: String::new(),
                    reason: error.to_string(),
                });
                continue;
            }
        };
        keys.entry(collision_key(&base)).or_default().push(index);
    }
    let colliding: std::collections::BTreeSet<usize> = keys.into_values()
        .filter(|indices| indices.len() > 1)
        .flatten()
        .collect();

    for (index, resource) in enumeration.resources.iter().enumerate() {
        let base = match local_relative(&resource.relative) {
            Ok(base) => base,
            Err(_) => continue,
        };
        if colliding.contains(&index) {
            plan.conflicts += 1;
            plan.actions.push(Action::Conflict {
                relative: resource.relative.clone(),
                local_path: base.clone(),
                reason: "another source resource maps to the same destination name".to_owned(),
            });
            continue;
        }
        let record = exported.and_then(|resources| resources.get(&resource.relative));
        let candidate = record.map(|entry| entry.local_path.clone()).unwrap_or_else(|| base.clone());
        let local = local_state(destination, &candidate)?;
        let mut target = candidate.clone();

        match (&local, record) {
            (LocalState::Symlink, _) => {
                plan.conflicts += 1;
                plan.actions.push(Action::Conflict {
                    relative: resource.relative.clone(),
                    local_path: candidate.clone(),
                    reason: "pull path is a symlink".to_owned(),
                });
            }
            (LocalState::Missing, Some(record)) => {
                if record.version == resource.version {
                    plan.actions.push(Action::Export {
                        relative: resource.relative.clone(),
                        source_path: resource.source_path.clone(),
                        version: resource.version.clone(),
                        local_path: target,
                        reason: Reason::Missing,
                    });
                } else {
                    target = versioned_relative(&base, &resource.version);
                    plan.actions.push(Action::Export {
                        relative: resource.relative.clone(),
                        source_path: resource.source_path.clone(),
                        version: resource.version.clone(),
                        local_path: target,
                        reason: Reason::Changed,
                    });
                }
            }
            (LocalState::Missing, None) => {
                plan.actions.push(Action::Export {
                    relative: resource.relative.clone(),
                    source_path: resource.source_path.clone(),
                    version: resource.version.clone(),
                    local_path: target,
                    reason: Reason::Added,
                });
            }
            (LocalState::Present { size, mtime_ns, path }, Some(record)) => {
                if *size == record.size && *mtime_ns == record.local_mtime_ns {
                    if verify {
                        let local_hash = hash_local(path)?.1;
                        if local_hash != record.sha256 {
                            plan.conflicts += 1;
                            plan.actions.push(Action::Conflict {
                                relative: resource.relative.clone(),
                                local_path: candidate.clone(),
                                reason: format!("local export is corrupt (sha256 {local_hash}, expected {})", record.sha256),
                            });
                            continue;
                        }
                        let phone_hash = source_hash(source, &resource.source_path)?;
                        if phone_hash == record.sha256 {
                            plan.actions.push(Action::Unchanged {
                                relative: resource.relative.clone(),
                                local_path: candidate.clone(),
                            });
                        } else {
                            target = versioned_relative(&base, &resource.version);
                            plan.actions.push(Action::Export {
                                relative: resource.relative.clone(),
                                source_path: resource.source_path.clone(),
                                version: resource.version.clone(),
                                local_path: target,
                                reason: Reason::PhoneChanged,
                            });
                        }
                    } else if record.version != resource.version {
                        target = versioned_relative(&base, &resource.version);
                        plan.actions.push(Action::Export {
                            relative: resource.relative.clone(),
                            source_path: resource.source_path.clone(),
                            version: resource.version.clone(),
                            local_path: target,
                            reason: Reason::Changed,
                        });
                    } else {
                        plan.actions.push(Action::Unchanged {
                            relative: resource.relative.clone(),
                            local_path: candidate.clone(),
                        });
                    }
                } else {
                    let local_hash = hash_local(path)?.1;
                    if local_hash != record.sha256 {
                        plan.conflicts += 1;
                        plan.actions.push(Action::Conflict {
                            relative: resource.relative.clone(),
                            local_path: candidate.clone(),
                            reason: "local export was modified; preserved".to_owned(),
                        });
                    } else if record.version == resource.version {
                        plan.actions.push(Action::Unchanged {
                            relative: resource.relative.clone(),
                            local_path: candidate.clone(),
                        });
                    } else {
                        target = versioned_relative(&base, &resource.version);
                        plan.actions.push(Action::Export {
                            relative: resource.relative.clone(),
                            source_path: resource.source_path.clone(),
                            version: resource.version.clone(),
                            local_path: target,
                            reason: Reason::Changed,
                        });
                    }
                }
            }
            (LocalState::Present { path, .. }, None) => {
                let phone_hash = source_hash(source, &resource.source_path)?;
                let local_hash = hash_local(path)?.1;
                if phone_hash == local_hash {
                    plan.actions.push(Action::Adopt {
                        relative: resource.relative.clone(),
                        local_path: candidate.clone(),
                    });
                } else {
                    plan.conflicts += 1;
                    plan.actions.push(Action::Conflict {
                        relative: resource.relative.clone(),
                        local_path: candidate.clone(),
                        reason: "unrelated existing file occupies the pull path; preserved".to_owned(),
                    });
                }
            }
        }
    }
    Ok(plan)
}
