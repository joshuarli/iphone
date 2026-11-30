pub mod metadata;
pub mod pull;
pub mod plan;
pub mod source;
pub mod state;
pub mod transfer;

use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};

pub(crate) static INTERRUPTED: AtomicBool = AtomicBool::new(false);
pub(crate) static SIGNAL: AtomicI32 = AtomicI32::new(0);

pub(crate) fn cancelled() -> bool {
    INTERRUPTED.load(Ordering::SeqCst)
}

#[cfg(test)]
mod tests;

pub fn hex_hash(bytes: impl AsRef<[u8]>) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let bytes = bytes.as_ref();
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push(HEX[(byte >> 4) as usize] as char);
        out.push(HEX[(byte & 15) as usize] as char);
    }
    out
}
