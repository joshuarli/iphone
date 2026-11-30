use std::path::{Path, PathBuf};
use std::process::Command;

const SHA_OVERRIDE: &str = "IPHONE_GIT_SHA";

fn main() {
    println!("cargo:rerun-if-env-changed={SHA_OVERRIDE}");
    println!("cargo:rerun-if-changed=build.rs");
    if let Some(dir) = git_dir() {
        for path in git_paths(&dir) {
            println!("cargo:rerun-if-changed={}", path.display());
        }
    }

    let sha = std::env::var(SHA_OVERRIDE)
        .ok()
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty())
        .or_else(git_sha)
        .unwrap_or_else(|| {
            panic!("no {SHA_OVERRIDE} override and no git checkout: set {SHA_OVERRIDE} to a known release SHA")
        });

    assert!(
        !matches!(sha.to_ascii_lowercase().as_str(), "unknown" | "dirty"),
        "{SHA_OVERRIDE} must name a known source revision, got {sha:?}"
    );
    assert!(
        sha.len() >= 7 && sha.bytes().all(|byte| byte.is_ascii_hexdigit()),
        "{SHA_OVERRIDE} must be a hexadecimal git SHA, got {sha:?}"
    );
    println!("cargo:rustc-env=IPHONE_GIT_SHA={sha}");
}

fn git_dir() -> Option<PathBuf> {
    let output = Command::new("git")
        .args(["rev-parse", "--git-dir"])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8(output.stdout).ok()?;
    let dir = text.trim();
    if dir.is_empty() {
        return None;
    }
    let path = std::env::current_dir().ok()?.join(dir);
    if path.is_file() {
        let contents = std::fs::read_to_string(&path).ok()?;
        let target = contents.trim().strip_prefix("gitdir: ")?;
        let target = Path::new(target);
        return Some(if target.is_absolute() {
            target.to_path_buf()
        } else {
            path.parent()?.join(target)
        });
    }
    Some(path)
}

fn git_paths(dir: &Path) -> Vec<PathBuf> {
    ["HEAD", "refs", "packed-refs"]
        .iter()
        .map(|name| dir.join(name))
        .collect()
}

fn git_sha() -> Option<String> {
    let output = Command::new("git")
        .args(["rev-parse", "--short=12", "HEAD"])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    String::from_utf8(output.stdout)
        .ok()
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty())
}
