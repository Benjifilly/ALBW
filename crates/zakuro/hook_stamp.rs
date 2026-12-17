//! Same deterministic fingerprint at packaging time and at runtime.
use sha2::{Digest, Sha256};
use std::path::Path;

pub fn fingerprint(dir: &Path) -> Option<String> {
    let mut files = Vec::new();
    for entry in std::fs::read_dir(dir).ok()? {
        let path = entry.ok()?.path();
        if path.extension().is_some_and(|ext| ext == "c" || ext == "h") {
            files.push(path);
        }
    }
    files.sort();
    let mut hash = Sha256::new();
    for path in files {
        hash.update(path.file_name()?.to_str()?.as_bytes());
        hash.update([0]);
        hash.update(Sha256::digest(std::fs::read(path).ok()?));
    }
    Some(format!("{:x}", hash.finalize()))
}
