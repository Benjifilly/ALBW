#![allow(dead_code)]

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};
use std::fs::{self, OpenOptions};
use std::io::{Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use zakuro_core::room::Mac;
use zakuro_core::services::host_archive;

pub const PROGRAM_ID: u64 = 0x0004_0000_000E_C400;
pub const FORMAT_VERSION: u32 = 1;
pub const ADV_MAGIC: &[u8; 4] = b"ADV1";
pub const SAVE_DIR_NAME: &str = "00040000000EC400";
pub const ALLOWED_FILES: [&str; 4] = ["Save_0.bin", "Save_1.bin", "Save_2.bin", "SaveCommon.bin"];
pub const MAX_SINGLE_FILE: usize = 256 * 1024;
pub const MAX_BUNDLE_UNCOMPRESSED: usize = 1024 * 1024;
pub const MAX_BUNDLE_COMPRESSED: usize = 1024 * 1024;
pub const MAX_BACKUPS: usize = 5;
pub const CHUNK_SIZE_LAN: usize = 8192;
pub const CHUNK_SIZE_EOS: usize = 4096;
pub const TRANSFER_WINDOW: usize = 2;
pub const MAX_BYTES_PER_SEC: u64 = 256 * 1024;
pub const CHUNK_RETRY_AFTER: Duration = Duration::from_millis(600);
pub const TRANSFER_TIMEOUT: Duration = Duration::from_secs(20);
pub const MAX_CHUNKS: u16 = 256;
pub const MAX_ADV_FRAME_BYTES: usize = 16 * 1024;
const MAX_MISSING_LIST: usize = 32;
const MAX_TX_RETRIES: u8 = 8;
const FORMAT_FILE_LEN: usize = 16;
const COMMIT_LOCK_NAME: &str = ".lock";
const HOST_LOCK_NAME: &str = ".host.lock";

static ID_COUNTER: AtomicU64 = AtomicU64::new(1);
static ACTIVE_LOCKS: OnceLock<Mutex<HashSet<PathBuf>>> = OnceLock::new();

fn active_locks() -> &'static Mutex<HashSet<PathBuf>> {
    ACTIVE_LOCKS.get_or_init(|| Mutex::new(HashSet::new()))
}

fn now_unix() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

const EMPTY_ALBW_SLOT_LEN: usize = 5636;
const EMPTY_ALBW_COMMON_LEN: usize = 512;

const EMPTY_ALBW_SLOT_SPARSE: &[(usize, u8)] = &[
    (0, 8), (192, 12), (193, 12), (231, 2), (392, 255), (393, 255), (394, 255),
    (608, 243), (609, 69),
    (1105, 1), (1106, 2), (1107, 3), (1108, 4), (1109, 5), (1110, 6), (1111, 7),
    (1112, 8), (1113, 9), (1114, 10), (1115, 11), (1116, 12), (1117, 13), (1118, 14),
    (1119, 15), (1120, 16), (1121, 17), (1122, 18), (1123, 19),
    (3580, 98), (3581, 242), (3582, 63), (3583, 211),
    (3636, 255), (3692, 255), (3748, 255), (3804, 255), (3860, 255), (3916, 255),
    (3972, 255), (4028, 255), (4084, 255), (4140, 255), (4196, 255), (4252, 255),
    (4308, 255), (4364, 255), (4420, 255), (4476, 255), (4532, 255), (4588, 255),
    (4644, 255), (4700, 255),
    (5116, 173), (5117, 117), (5118, 241), (5119, 40),
    (5628, 84), (5629, 109), (5630, 187), (5631, 15), (5632, 1),
];

const EMPTY_ALBW_COMMON_SPARSE: &[(usize, u8)] = &[
    (0, 4), (508, 82), (509, 115), (510, 104), (511, 167),
];

fn empty_albw_slot_bytes() -> Vec<u8> {
    let mut out = vec![0u8; EMPTY_ALBW_SLOT_LEN];
    for &(offset, value) in EMPTY_ALBW_SLOT_SPARSE {
        out[offset] = value;
    }
    out
}

fn empty_albw_common_bytes() -> Vec<u8> {
    let mut out = vec![0u8; EMPTY_ALBW_COMMON_LEN];
    for &(offset, value) in EMPTY_ALBW_COMMON_SPARSE {
        out[offset] = value;
    }
    out
}

fn default_format_bytes() -> [u8; FORMAT_FILE_LEN] {
    let mut out = [0u8; FORMAT_FILE_LEN];
    out[0..4].copy_from_slice(&0x0004_0000u32.to_le_bytes());
    out[4..8].copy_from_slice(&1u32.to_le_bytes());
    out[8..12].copy_from_slice(&4u32.to_le_bytes());
    out[12] = 1;
    out
}

fn sha256_bytes(data: &[u8]) -> [u8; 32] {
    let digest = Sha256::digest(data);
    let mut out = [0u8; 32];
    out.copy_from_slice(&digest);
    out
}

fn hex_prefix(hash: &[u8; 32], bytes: usize) -> String {
    hash.iter().take(bytes).map(|b| format!("{b:02x}")).collect()
}

pub fn validate_adventure_id(id: &str) -> bool {
    (1..=48).contains(&id.len())
        && id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_')
}

pub fn validate_save_filename(name: &str) -> bool {
    ALLOWED_FILES.contains(&name)
}

pub fn sanitize_adventure_name(raw: &str) -> String {
    let cleaned: String = raw
        .trim()
        .chars()
        .filter(|c| !c.is_control() && !matches!(*c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}'))
        .take(36)
        .collect();
    let trimmed = cleaned.trim();
    if trimmed.is_empty() { "Adventure".to_owned() } else { trimmed.to_owned() }
}

fn generate_id(prefix: &str) -> String {
    let nanos = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0u128, |d| d.as_nanos());
    let seq = ID_COUNTER.fetch_add(1, Ordering::Relaxed);
    let pid = std::process::id();
    let id = format!("{prefix}-{:x}-{pid:x}-{seq:x}", (nanos & 0xFFFF_FFFF_FFFF) as u64);
    if id.len() <= 48 { id } else { id[..48].to_owned() }
}

fn is_symlink(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|meta| meta.file_type().is_symlink())
}

fn reject_symlink_in_tree(dir: &Path) -> Result<(), String> {
    if !dir.exists() {
        return Ok(());
    }
    if is_symlink(dir) {
        return Err("Refusing to use symlinked save directory.".to_owned());
    }
    for entry in fs::read_dir(dir).map_err(|e| e.to_string())? {
        let entry = entry.map_err(|e| e.to_string())?;
        let path = entry.path();
        if is_symlink(&path) {
            return Err("Refusing to use symlink inside save directory.".to_owned());
        }
        if path.is_dir() {
            reject_symlink_in_tree(&path)?;
        }
    }
    Ok(())
}

fn format_path_for(savedata_dir: &Path) -> PathBuf {
    let mut name = savedata_dir.as_os_str().to_os_string();
    name.push(".format");
    PathBuf::from(name)
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileMeta {
    pub name: String,
    pub len: u32,
    pub sha256: [u8; 32],
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AdventureMeta {
    pub format_version: u32,
    pub program_id: u64,
    pub id: String,
    pub name: String,
    pub revision: u64,
    pub created_unix: u64,
    pub updated_unix: u64,
    pub sha256: [u8; 32],
    pub uncompressed_len: u32,
    pub files: Vec<FileMeta>,
    pub solo_only: bool,
    pub origin_id: Option<String>,
    pub last_session_id: Option<String>,
}

impl AdventureMeta {
    pub fn summary(&self) -> AdventureSummary {
        AdventureSummary {
            id: self.id.clone(),
            name: self.name.clone(),
            revision: self.revision,
            updated_unix: self.updated_unix,
            total_bytes: self.files.iter().map(|f| u64::from(f.len)).sum(),
            solo_only: self.solo_only,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AdventureSummary {
    pub id: String,
    pub name: String,
    pub revision: u64,
    pub updated_unix: u64,
    pub total_bytes: u64,
    pub solo_only: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GuestCopyInfo {
    pub session_id: String,
    pub adventure_id: String,
    pub name: String,
    pub revision: u64,
    pub sha256: [u8; 32],
    pub savedata_dir: PathBuf,
    pub updated_unix: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SaveBundle {
    pub meta: AdventureMeta,
    pub compressed: Vec<u8>,
    pub sha256: [u8; 32],
    pub uncompressed_len: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GuestSyncState {
    Idle,
    WaitingManifest,
    Downloading,
    Verifying,
    Mounted { revision: u64, savedata_dir: PathBuf },
    Failed(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdventureTransferProgress {
    pub adventure_id: String,
    pub name: String,
    pub revision: u64,
    pub received_bytes: u64,
    pub total_bytes: u64,
    pub received_chunks: u16,
    pub chunk_count: u16,
    pub state: GuestSyncState,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct BundlePayload {
    format_version: u32,
    program_id: u64,
    adventure_id: String,
    name: String,
    revision: u64,
    format_bytes: Option<Vec<u8>>,
    files: Vec<(String, Vec<u8>)>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct BackupManifest {
    revision: u64,
    sha256: [u8; 32],
    uncompressed_len: u32,
    files: Vec<FileMeta>,
    has_format: bool,
    format_sha256: Option<[u8; 32]>,
    created_unix: u64,
}

pub struct AdventureLock {
    file: Option<fs::File>,
    key: PathBuf,
}

impl Drop for AdventureLock {
    fn drop(&mut self) {
        if let Some(file) = self.file.take() {
            let _ = file.unlock();
            drop(file);
        }
        if let Ok(mut locks) = active_locks().lock() {
            locks.remove(&self.key);
        }
    }
}

fn read_allowlisted_files(dir: &Path) -> Result<(Vec<(String, Vec<u8>)>, Option<Vec<u8>>), String> {
    if is_symlink(dir) {
        return Err("Refusing to read symlinked save directory.".to_owned());
    }
    let mut files = Vec::new();
    if dir.exists() {
        for name in ALLOWED_FILES {
            let path = dir.join(name);
            if !path.exists() {
                continue;
            }
            if is_symlink(&path) {
                return Err(format!("Refusing symlinked save file: {name}"));
            }
            let data = fs::read(&path).map_err(|e| format!("Failed reading {name}: {e}"))?;
            if data.len() > MAX_SINGLE_FILE {
                return Err(format!("Save file too large: {name}"));
            }
            files.push((name.to_owned(), data));
        }
    }
    let format_path = format_path_for(dir);
    let format_bytes = if format_path.exists() {
        if is_symlink(&format_path) {
            return Err("Refusing symlinked .format file.".to_owned());
        }
        let bytes = fs::read(&format_path).map_err(|e| format!("Failed reading .format: {e}"))?;
        if bytes.len() != FORMAT_FILE_LEN {
            return Err("Invalid .format file length.".to_owned());
        }
        Some(bytes)
    } else {
        None
    };
    Ok((files, format_bytes))
}

fn build_file_metas(files: &[(String, Vec<u8>)]) -> Vec<FileMeta> {
    files
        .iter()
        .map(|(name, data)| FileMeta {
            name: name.clone(),
            len: data.len() as u32,
            sha256: sha256_bytes(data),
        })
        .collect()
}

fn pack_payload(
    id: &str,
    name: &str,
    revision: u64,
    files: Vec<(String, Vec<u8>)>,
    format_bytes: Option<Vec<u8>>,
) -> Result<(Vec<u8>, [u8; 32], u32, Vec<FileMeta>), String> {
    let mut sorted = files;
    sorted.sort_by(|a, b| a.0.cmp(&b.0));
    let mut seen = BTreeSet::new();
    let mut total_files = 0usize;
    for (fname, data) in &sorted {
        if !validate_save_filename(fname) {
            return Err(format!("Disallowed save file: {fname}"));
        }
        if !seen.insert(fname.as_str()) {
            return Err(format!("Duplicate save file: {fname}"));
        }
        if data.len() > MAX_SINGLE_FILE {
            return Err(format!("Save file exceeds limit: {fname}"));
        }
        total_files = total_files.checked_add(data.len()).ok_or("Save size overflow")?;
        if total_files > MAX_BUNDLE_UNCOMPRESSED {
            return Err("Save bundle exceeds uncompressed limit.".to_owned());
        }
    }
    if let Some(ref fmt) = format_bytes {
        if fmt.len() != FORMAT_FILE_LEN {
            return Err("Invalid .format size.".to_owned());
        }
    }
    let metas = build_file_metas(&sorted);
    let payload = BundlePayload {
        format_version: FORMAT_VERSION,
        program_id: PROGRAM_ID,
        adventure_id: id.to_owned(),
        name: name.to_owned(),
        revision,
        format_bytes,
        files: sorted,
    };
    let raw = postcard::to_allocvec(&payload).map_err(|e| format!("Failed encoding bundle: {e}"))?;
    if raw.len() > MAX_BUNDLE_UNCOMPRESSED {
        return Err("Encoded save bundle exceeds limit.".to_owned());
    }
    let sha = sha256_bytes(&raw);
    let compressed = host_archive::lz4_compress(&raw);
    if compressed.len() > MAX_BUNDLE_COMPRESSED {
        return Err("Compressed save bundle exceeds limit.".to_owned());
    }
    Ok((compressed, sha, raw.len() as u32, metas))
}

fn swap_directory_atomic(staging_dir: &Path, final_dir: &Path) -> Result<(), String> {
    let parent = final_dir.parent().ok_or("Missing destination parent directory.")?;
    fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    let staging_fmt = format_path_for(staging_dir);
    let final_fmt = format_path_for(final_dir);
    let backup_dir = parent.join(format!(".swap-old-{}-{}", std::process::id(), ID_COUNTER.fetch_add(1, Ordering::Relaxed)));
    if backup_dir.exists() {
        let _ = fs::remove_dir_all(&backup_dir);
    }
    let had_old = final_dir.exists();
    if had_old {
        reject_symlink_in_tree(final_dir)?;
        fs::rename(final_dir, &backup_dir).map_err(|e| format!("Failed moving old save dir: {e}"))?;
    }
    if let Err(err) = fs::rename(staging_dir, final_dir) {
        if had_old {
            let _ = fs::rename(&backup_dir, final_dir);
        }
        return Err(format!("Failed swapping save dir: {err}"));
    }
    if staging_fmt.exists() {
        let data = fs::read(&staging_fmt).map_err(|e| e.to_string())?;
        host_archive::write_file_atomic(&final_fmt, &data).map_err(|e| e.to_string())?;
        let _ = fs::remove_file(&staging_fmt);
    }
    if had_old {
        let _ = fs::remove_dir_all(&backup_dir);
    }
    Ok(())
}

fn verify_dir_files(dir: &Path, expected: &[FileMeta]) -> bool {
    if !dir.is_dir() || is_symlink(dir) {
        return false;
    }
    let Ok(entries) = fs::read_dir(dir) else { return false };
    let mut found = BTreeSet::new();
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if !validate_save_filename(&name) {
            continue;
        }
        if is_symlink(&entry.path()) {
            return false;
        }
        found.insert(name);
    }
    if found.len() != expected.len() {
        return false;
    }
    for meta in expected {
        if !validate_save_filename(&meta.name) {
            return false;
        }
        let path = dir.join(&meta.name);
        if !path.is_file() || is_symlink(&path) {
            return false;
        }
        let Ok(bytes) = fs::read(&path) else { return false };
        if bytes.len() != meta.len as usize || sha256_bytes(&bytes) != meta.sha256 {
            return false;
        }
    }
    true
}

#[derive(Clone, Debug)]
pub struct AdventureStore {
    root: PathBuf,
}

impl AdventureStore {
    pub fn new(user_dir: &Path) -> Self {
        Self { root: user_dir.join("coop") }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    fn adventures_dir(&self) -> PathBuf {
        self.root.join("adventures")
    }

    fn adventure_dir(&self, id: &str) -> PathBuf {
        self.adventures_dir().join(id)
    }

    fn meta_path(&self, id: &str) -> PathBuf {
        self.adventure_dir(id).join("metadata.json")
    }

    fn backups_dir(&self, id: &str) -> PathBuf {
        self.adventure_dir(id).join("backups")
    }

    fn sessions_dir(&self) -> PathBuf {
        self.root.join("sessions")
    }

    fn solo_exports_dir(&self) -> PathBuf {
        self.root.join("solo_exports")
    }

    fn last_valid_path(&self) -> PathBuf {
        self.sessions_dir().join("last_valid.json")
    }

    pub fn ensure_dirs(&self) -> Result<(), String> {
        fs::create_dir_all(self.adventures_dir()).map_err(|e| e.to_string())?;
        fs::create_dir_all(self.sessions_dir()).map_err(|e| e.to_string())?;
        fs::create_dir_all(self.solo_exports_dir()).map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn savedata_dir(&self, id: &str) -> PathBuf {
        self.adventure_dir(id).join("savedata").join(SAVE_DIR_NAME)
    }

    pub fn solo_export_savedata_dir(&self, id: &str) -> PathBuf {
        self.solo_exports_dir().join(id).join("savedata").join(SAVE_DIR_NAME)
    }

    pub fn solo_export_states_dir(&self, id: &str) -> PathBuf {
        self.solo_exports_dir().join(id).join("states")
    }

    pub fn session_savedata_dir(&self, session_id: &str) -> PathBuf {
        self.sessions_dir().join(session_id).join("savedata").join(SAVE_DIR_NAME)
    }

    pub fn session_staging_dir(&self, session_id: &str) -> PathBuf {
        self.sessions_dir().join(session_id).join("staging").join(SAVE_DIR_NAME)
    }

    pub fn session_cache_staging_dir(&self, session_id: &str) -> PathBuf {
        self.sessions_dir().join(session_id).join("cache_staging").join(SAVE_DIR_NAME)
    }

    pub fn session_revisions_dir(&self, session_id: &str) -> PathBuf {
        self.sessions_dir().join(session_id).join("revisions")
    }

    pub fn session_cached_revision_dir(&self, session_id: &str, revision: u64) -> PathBuf {
        self.session_revisions_dir(session_id)
            .join(format!("rev-{revision:06}"))
            .join(SAVE_DIR_NAME)
    }

    fn latest_by_adventure_dir(&self) -> PathBuf {
        self.sessions_dir().join("by_adventure")
    }

    fn latest_for_adventure_path(&self, adventure_id: &str) -> PathBuf {
        self.latest_by_adventure_dir().join(format!("{adventure_id}.json"))
    }

    fn acquire_lock_file(dir: &Path, filename: &str, busy_message: &str) -> Result<AdventureLock, String> {
        fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        if is_symlink(dir) {
            return Err("Refusing symlinked adventure directory.".to_owned());
        }
        let path = dir.join(filename);
        if is_symlink(&path) {
            return Err("Refusing symlinked lock file.".to_owned());
        }
        let key = fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf()).join(filename);
        let mut file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .open(&path)
            .map_err(|err| format!("Failed opening adventure lock: {err}"))?;
        match file.try_lock() {
            Ok(()) => {}
            Err(fs::TryLockError::WouldBlock) => return Err(busy_message.to_owned()),
            Err(fs::TryLockError::Error(err)) => {
                return Err(format!("Failed locking adventure directory: {err}"));
            }
        }
        {
            let mut locks = active_locks().lock().map_err(|_| "Adventure lock registry poisoned.".to_owned())?;
            if !locks.insert(key.clone()) {
                let _ = file.unlock();
                return Err(busy_message.to_owned());
            }
        }
        let pid = std::process::id();
        let _ = file.set_len(0);
        let _ = file.seek(SeekFrom::Start(0));
        let _ = write!(file, "{pid}");
        let _ = file.flush();
        Ok(AdventureLock { file: Some(file), key })
    }

    pub fn acquire_lock(dir: &Path) -> Result<AdventureLock, String> {
        Self::acquire_lock_file(dir, COMMIT_LOCK_NAME, "Adventure is locked by another process.")
    }

    pub fn acquire_host_lock(&self, id: &str) -> Result<AdventureLock, String> {
        if !validate_adventure_id(id) {
            return Err("Invalid adventure ID.".to_owned());
        }
        Self::acquire_lock_file(
            &self.adventure_dir(id),
            HOST_LOCK_NAME,
            "Adventure is currently hosted by another instance.",
        )
    }

    fn write_meta(&self, path: &Path, meta: &AdventureMeta) -> Result<(), String> {
        let json = serde_json::to_vec_pretty(meta).map_err(|e| e.to_string())?;
        host_archive::write_file_atomic(path, &json).map_err(|e| e.to_string())
    }

    fn read_meta_at(path: &Path) -> Result<AdventureMeta, String> {
        if is_symlink(path) {
            return Err("Refusing symlinked metadata file.".to_owned());
        }
        let bytes = fs::read(path).map_err(|e| e.to_string())?;
        let meta: AdventureMeta = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
        if meta.format_version != FORMAT_VERSION
            || meta.program_id != PROGRAM_ID
            || !validate_adventure_id(&meta.id)
            || meta.revision < 1
            || (meta.uncompressed_len as usize) > MAX_BUNDLE_UNCOMPRESSED
            || meta.files.len() > ALLOWED_FILES.len()
            || meta.origin_id.as_deref().is_some_and(|oid| !validate_adventure_id(oid))
        {
            return Err("Invalid adventure metadata.".to_owned());
        }
        let mut seen = BTreeSet::new();
        for f in &meta.files {
            if !validate_save_filename(&f.name) || !seen.insert(f.name.as_str()) || f.len as usize > MAX_SINGLE_FILE {
                return Err("Invalid adventure metadata file list.".to_owned());
            }
        }
        Ok(meta)
    }

    fn locked_meta(&self, id: &str) -> Result<(AdventureLock, AdventureMeta), String> {
        if !validate_adventure_id(id) || !self.meta_path(id).is_file() {
            return Err("Invalid or missing adventure.".to_owned());
        }
        let lock = Self::acquire_lock(&self.adventure_dir(id))?;
        Ok((lock, self.load_meta(id)?))
    }

    pub fn load_meta(&self, id: &str) -> Result<AdventureMeta, String> {
        if !validate_adventure_id(id) {
            return Err("Invalid adventure ID.".to_owned());
        }
        Self::read_meta_at(&self.meta_path(id))
    }

    pub fn list(&self) -> Vec<AdventureMeta> {
        let Ok(entries) = fs::read_dir(self.adventures_dir()) else { return Vec::new() };
        let mut out = Vec::new();
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if !validate_adventure_id(&name) || is_symlink(&entry.path()) {
                continue;
            }
            if let Ok(meta) = Self::read_meta_at(&entry.path().join("metadata.json")) {
                if !meta.solo_only {
                    out.push(meta);
                }
            }
        }
        out.sort_by(|a, b| b.updated_unix.cmp(&a.updated_unix).then_with(|| a.id.cmp(&b.id)));
        out
    }

    pub fn list_solo_exports(&self) -> Vec<AdventureMeta> {
        let Ok(entries) = fs::read_dir(self.solo_exports_dir()) else { return Vec::new() };
        let mut out = Vec::new();
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if !validate_adventure_id(&name) || is_symlink(&entry.path()) {
                continue;
            }
            if let Ok(meta) = Self::read_meta_at(&entry.path().join("metadata.json")) {
                out.push(meta);
            }
        }
        out.sort_by(|a, b| b.updated_unix.cmp(&a.updated_unix).then_with(|| a.id.cmp(&b.id)));
        out
    }

    fn is_under_sessions_dir(&self, path: &Path) -> bool {
        let Ok(sessions_canon) = fs::canonicalize(self.sessions_dir()) else {
            return false;
        };
        let Ok(target_canon) = fs::canonicalize(path) else {
            return false;
        };
        target_canon != sessions_canon && target_canon.starts_with(&sessions_canon)
    }

    fn read_guest_copy(&self, path: &Path) -> Option<GuestCopyInfo> {
        if !path.is_file() || is_symlink(path) {
            return None;
        }
        let bytes = fs::read(path).ok()?;
        let info: GuestCopyInfo = serde_json::from_slice(&bytes).ok()?;
        (validate_adventure_id(&info.session_id)
            && validate_adventure_id(&info.adventure_id)
            && info.revision >= 1
            && info.savedata_dir.is_dir()
            && !is_symlink(&info.savedata_dir)
            && self.is_under_sessions_dir(&info.savedata_dir))
            .then_some(info)
    }

    pub fn last_valid_guest_copy(&self) -> Option<GuestCopyInfo> {
        self.read_guest_copy(&self.last_valid_path())
    }

    pub fn last_valid_guest_copy_for(&self, adventure_id: &str) -> Option<GuestCopyInfo> {
        if !validate_adventure_id(adventure_id) {
            return None;
        }
        let by_adv = self
            .read_guest_copy(&self.latest_for_adventure_path(adventure_id))
            .filter(|i| i.adventure_id == adventure_id);
        let global = self
            .last_valid_guest_copy()
            .filter(|i| i.adventure_id == adventure_id);
        match (by_adv, global) {
            (Some(a), Some(b)) => Some(if b.revision >= a.revision { b } else { a }),
            (Some(a), None) => Some(a),
            (None, Some(b)) => Some(b),
            (None, None) => None,
        }
    }

    pub fn save_last_valid_guest_copy(&self, info: &GuestCopyInfo) -> Result<(), String> {
        self.ensure_dirs()?;
        let json = serde_json::to_vec_pretty(info).map_err(|e| e.to_string())?;
        host_archive::write_file_atomic(&self.last_valid_path(), &json).map_err(|e| e.to_string())?;
        let session_dir = self.sessions_dir().join(&info.session_id);
        if session_dir.is_dir() {
            let _ = host_archive::write_file_atomic(&session_dir.join("last_valid.json"), &json);
        }
        if validate_adventure_id(&info.adventure_id) {
            let by_adv_dir = self.latest_by_adventure_dir();
            fs::create_dir_all(&by_adv_dir).map_err(|e| e.to_string())?;
            let by_adv_path = self.latest_for_adventure_path(&info.adventure_id);
            let should_update = self
                .read_guest_copy(&by_adv_path)
                .is_none_or(|existing| info.revision >= existing.revision);
            if should_update {
                host_archive::write_file_atomic(&by_adv_path, &json).map_err(|e| e.to_string())?;
            }
        }
        Ok(())
    }

    pub fn prune_old_cached_revisions(&self, session_id: &str, keep_revision: u64) {
        let rev_dir = self.session_revisions_dir(session_id);
        let Ok(entries) = fs::read_dir(&rev_dir) else { return };
        let keep_name = format!("rev-{keep_revision:06}");
        for entry in entries.flatten() {
            let path = entry.path();
            if is_symlink(&path) || !path.is_dir() {
                continue;
            }
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with("rev-") && name != keep_name {
                let _ = fs::remove_dir_all(&path);
            }
        }
    }

    pub fn create_empty(&self, name: &str) -> Result<AdventureMeta, String> {
        self.ensure_dirs()?;
        let id = generate_id("adv");
        let name = sanitize_adventure_name(name);
        let save_dir = self.savedata_dir(&id);
        fs::create_dir_all(&save_dir).map_err(|e| e.to_string())?;
        fs::create_dir_all(self.backups_dir(&id)).map_err(|e| e.to_string())?;
        let fmt = default_format_bytes().to_vec();
        host_archive::write_file_atomic(&format_path_for(&save_dir), &fmt).map_err(|e| e.to_string())?;
        let (_compressed, sha, uncompressed_len, files) = pack_payload(&id, &name, 1, Vec::new(), Some(fmt))?;
        let now = now_unix();
        let meta = AdventureMeta {
            format_version: FORMAT_VERSION,
            program_id: PROGRAM_ID,
            id: id.clone(),
            name,
            revision: 1,
            created_unix: now,
            updated_unix: now,
            sha256: sha,
            uncompressed_len,
            files,
            solo_only: false,
            origin_id: None,
            last_session_id: None,
        };
        self.write_meta(&self.meta_path(&id), &meta)?;
        Ok(meta)
    }

    pub fn import_from_personal(
        &self,
        name: &str,
        personal_root: &Path,
        slot: Option<u8>,
    ) -> Result<AdventureMeta, String> {
        self.ensure_dirs()?;
        if is_symlink(personal_root) {
            return Err("Refusing symlinked personal save directory.".to_owned());
        }
        if let Some(s) = slot {
            if s > 2 {
                return Err("Invalid save slot.".to_owned());
            }
        }
        let read_optional = |fname: &str| -> Result<Option<Vec<u8>>, String> {
            let src = personal_root.join(fname);
            if !src.exists() {
                return Ok(None);
            }
            if is_symlink(&src) {
                return Err(format!("Refusing symlinked save file: {fname}"));
            }
            let data = fs::read(&src).map_err(|e| format!("Failed reading {fname}: {e}"))?;
            if data.len() > MAX_SINGLE_FILE {
                return Err(format!("Save file too large: {fname}"));
            }
            Ok(Some(data))
        };
        let mut files = Vec::with_capacity(ALLOWED_FILES.len());
        let mut has_main = false;
        for j in 0..3u8 {
            let fname = format!("Save_{j}.bin");
            let data = match slot {
                Some(k) if j != k => empty_albw_slot_bytes(),
                _ => match read_optional(&fname)? {
                    Some(bytes) => {
                        has_main = true;
                        bytes
                    }
                    None => empty_albw_slot_bytes(),
                },
            };
            files.push((fname, data));
        }
        if !has_main {
            return Err("No save file found in selected personal slot.".to_owned());
        }
        let common = read_optional("SaveCommon.bin")?.unwrap_or_else(empty_albw_common_bytes);
        files.push(("SaveCommon.bin".to_owned(), common));
        let fmt_src = format_path_for(personal_root);
        let fmt = if fmt_src.is_file() && !is_symlink(&fmt_src) {
            let bytes = fs::read(&fmt_src).map_err(|e| e.to_string())?;
            if bytes.len() == FORMAT_FILE_LEN { bytes } else { default_format_bytes().to_vec() }
        } else {
            default_format_bytes().to_vec()
        };

        let id = generate_id("adv");
        let name = sanitize_adventure_name(name);
        let save_dir = self.savedata_dir(&id);
        fs::create_dir_all(&save_dir).map_err(|e| e.to_string())?;
        for (fname, data) in &files {
            host_archive::write_file_atomic(&save_dir.join(fname), data).map_err(|e| e.to_string())?;
        }
        host_archive::write_file_atomic(&format_path_for(&save_dir), &fmt).map_err(|e| e.to_string())?;
        let (_compressed, sha, uncompressed_len, metas) = pack_payload(&id, &name, 1, files.clone(), Some(fmt.clone()))?;
        let now = now_unix();
        let meta = AdventureMeta {
            format_version: FORMAT_VERSION,
            program_id: PROGRAM_ID,
            id: id.clone(),
            name,
            revision: 1,
            created_unix: now,
            updated_unix: now,
            sha256: sha,
            uncompressed_len,
            files: metas.clone(),
            solo_only: false,
            origin_id: None,
            last_session_id: None,
        };
        self.write_backup(&id, 1, sha, uncompressed_len, &files, Some(&fmt), &metas)?;
        self.write_meta(&self.meta_path(&id), &meta)?;
        Ok(meta)
    }

    pub fn rename(&self, id: &str, new_name: &str) -> Result<AdventureMeta, String> {
        let (_lock, mut meta) = self.locked_meta(id)?;
        meta.name = sanitize_adventure_name(new_name);
        meta.updated_unix = now_unix();
        self.write_meta(&self.meta_path(id), &meta)?;
        Ok(meta)
    }

    pub fn duplicate(&self, id: &str, new_name: &str) -> Result<AdventureMeta, String> {
        let src_meta = self.load_meta(id)?;
        let src_dir = self.savedata_dir(id);
        let (files, fmt) = read_allowlisted_files(&src_dir)?;
        let new_id = generate_id("adv");
        let name = sanitize_adventure_name(new_name);
        let dst_dir = self.savedata_dir(&new_id);
        fs::create_dir_all(&dst_dir).map_err(|e| e.to_string())?;
        for (fname, data) in &files {
            host_archive::write_file_atomic(&dst_dir.join(fname), data).map_err(|e| e.to_string())?;
        }
        if let Some(ref fmt_bytes) = fmt {
            host_archive::write_file_atomic(&format_path_for(&dst_dir), fmt_bytes).map_err(|e| e.to_string())?;
        }
        let (_compressed, sha, uncompressed_len, metas) = pack_payload(&new_id, &name, 1, files.clone(), fmt.clone())?;
        let now = now_unix();
        let meta = AdventureMeta {
            format_version: FORMAT_VERSION,
            program_id: PROGRAM_ID,
            id: new_id.clone(),
            name,
            revision: 1,
            created_unix: now,
            updated_unix: now,
            sha256: sha,
            uncompressed_len,
            files: metas.clone(),
            solo_only: false,
            origin_id: Some(src_meta.id),
            last_session_id: None,
        };
        if !files.is_empty() {
            self.write_backup(&new_id, 1, sha, uncompressed_len, &files, fmt.as_deref(), &metas)?;
        }
        self.write_meta(&self.meta_path(&new_id), &meta)?;
        Ok(meta)
    }

    pub fn delete(&self, id: &str) -> Result<(), String> {
        if !validate_adventure_id(id) {
            return Err("Invalid adventure ID.".to_owned());
        }
        let dir = self.adventure_dir(id);
        if !dir.exists() {
            return Ok(());
        }
        reject_symlink_in_tree(&dir)?;
        let host_lock = Self::acquire_lock_file(
            &dir,
            HOST_LOCK_NAME,
            "Adventure is currently hosted by another instance.",
        )?;
        let commit_lock = Self::acquire_lock(&dir)?;
        drop(commit_lock);
        drop(host_lock);
        fs::remove_dir_all(&dir).map_err(|e| e.to_string())
    }

    pub fn delete_solo_export(&self, id: &str) -> Result<(), String> {
        if !validate_adventure_id(id) {
            return Err("Invalid export ID.".to_owned());
        }
        let dir = self.solo_exports_dir().join(id);
        if !dir.exists() {
            return Ok(());
        }
        reject_symlink_in_tree(&dir)?;
        fs::remove_dir_all(&dir).map_err(|e| e.to_string())
    }

    fn write_backup(
        &self,
        id: &str,
        revision: u64,
        sha256: [u8; 32],
        uncompressed_len: u32,
        files: &[(String, Vec<u8>)],
        fmt: Option<&[u8]>,
        metas: &[FileMeta],
    ) -> Result<(), String> {
        let backups = self.backups_dir(id);
        fs::create_dir_all(&backups).map_err(|e| e.to_string())?;
        let slot_name = format!("rev-{revision:06}-{}", hex_prefix(&sha256, 4));
        let slot_dir = backups.join(slot_name);
        let save_dir = slot_dir.join(SAVE_DIR_NAME);
        fs::create_dir_all(&save_dir).map_err(|e| e.to_string())?;
        for (fname, data) in files {
            host_archive::write_file_atomic(&save_dir.join(fname), data).map_err(|e| e.to_string())?;
        }
        let format_sha256 = if let Some(fmt_bytes) = fmt {
            host_archive::write_file_atomic(&format_path_for(&save_dir), fmt_bytes).map_err(|e| e.to_string())?;
            Some(sha256_bytes(fmt_bytes))
        } else {
            None
        };
        let manifest = BackupManifest {
            revision,
            sha256,
            uncompressed_len,
            files: metas.to_vec(),
            has_format: fmt.is_some(),
            format_sha256,
            created_unix: now_unix(),
        };
        let json = serde_json::to_vec_pretty(&manifest).map_err(|e| e.to_string())?;
        host_archive::write_file_atomic(&slot_dir.join("manifest.json"), &json).map_err(|e| e.to_string())?;
        self.rotate_backups(id);
        Ok(())
    }

    fn rotate_backups(&self, id: &str) {
        let Ok(entries) = fs::read_dir(self.backups_dir(id)) else { return };
        let mut dirs: Vec<(String, PathBuf)> = entries
            .flatten()
            .filter_map(|e| {
                let name = e.file_name().to_string_lossy().into_owned();
                (name.starts_with("rev-") && e.path().is_dir() && !is_symlink(&e.path())).then_some((name, e.path()))
            })
            .collect();
        dirs.sort_by(|a, b| b.0.cmp(&a.0));
        for (_, old) in dirs.into_iter().skip(MAX_BACKUPS) {
            let _ = fs::remove_dir_all(old);
        }
    }

    pub fn package_adventure(&self, id: &str) -> Result<SaveBundle, String> {
        let meta = self.load_meta(id)?;
        let (files, fmt) = read_allowlisted_files(&self.savedata_dir(id))?;
        let (compressed, sha, uncompressed_len, metas) = pack_payload(&meta.id, &meta.name, meta.revision, files, fmt)?;
        let mut packaged_meta = meta;
        packaged_meta.sha256 = sha;
        packaged_meta.uncompressed_len = uncompressed_len;
        packaged_meta.files = metas;
        Ok(SaveBundle {
            meta: packaged_meta,
            compressed,
            sha256: sha,
            uncompressed_len,
        })
    }

    pub fn commit_revision(
        &self,
        id: &str,
        source_savedata_dir: &Path,
        session_id: &str,
    ) -> Result<(AdventureMeta, SaveBundle), String> {
        let (_lock, mut meta) = self.locked_meta(id)?;
        let (files, fmt) = read_allowlisted_files(source_savedata_dir)?;
        let next_rev = meta.revision.saturating_add(1);
        let (compressed, sha, uncompressed_len, metas) = pack_payload(&meta.id, &meta.name, next_rev, files.clone(), fmt.clone())?;
        self.write_backup(id, next_rev, sha, uncompressed_len, &files, fmt.as_deref(), &metas)?;

        let active_dir = self.savedata_dir(id);
        if source_savedata_dir != active_dir {
            let staging_dir = self.adventure_dir(id).join("staging").join(SAVE_DIR_NAME);
            if staging_dir.exists() {
                let _ = fs::remove_dir_all(&staging_dir);
            }
            let staging_fmt = format_path_for(&staging_dir);
            if staging_fmt.exists() && !is_symlink(&staging_fmt) {
                let _ = fs::remove_file(&staging_fmt);
            }
            fs::create_dir_all(&staging_dir).map_err(|e| e.to_string())?;
            for (fname, data) in &files {
                host_archive::write_file_atomic(&staging_dir.join(fname), data).map_err(|e| e.to_string())?;
            }
            if let Some(ref fmt_bytes) = fmt {
                host_archive::write_file_atomic(&format_path_for(&staging_dir), fmt_bytes).map_err(|e| e.to_string())?;
            }
            swap_directory_atomic(&staging_dir, &active_dir)?;
            let _ = fs::remove_dir_all(self.adventure_dir(id).join("staging"));
        }

        meta.revision = next_rev;
        meta.updated_unix = now_unix();
        meta.sha256 = sha;
        meta.uncompressed_len = uncompressed_len;
        meta.files = metas;
        meta.last_session_id = Some(session_id.to_owned());
        self.write_meta(&self.meta_path(id), &meta)?;

        let bundle = SaveBundle {
            meta: meta.clone(),
            compressed,
            sha256: sha,
            uncompressed_len,
        };
        Ok((meta, bundle))
    }

    pub fn cleanup_orphaned_temps(&self) {
        // Another instance may still be saving when this one starts. Hold both
        // locks through the entire traversal, in the same order as hosting.
        if let Ok(entries) = fs::read_dir(self.adventures_dir()) {
            for entry in entries.flatten() {
                let dir = entry.path();
                if !dir.is_dir() || is_symlink(&dir) {
                    continue;
                }
                let Ok(_host) = self.acquire_host_lock(&entry.file_name().to_string_lossy()) else { continue };
                let Ok(_commit) = Self::acquire_lock(&dir) else { continue };
                Self::cleanup_tree(dir);
            }
        }
        Self::cleanup_tree(self.sessions_dir());
        Self::cleanup_tree(self.solo_exports_dir());
    }

    fn cleanup_tree(root: PathBuf) {
        let mut scan_roots = vec![root];
        while let Some(dir) = scan_roots.pop() {
            let Ok(entries) = fs::read_dir(&dir) else { continue };
            for entry in entries.flatten() {
                let path = entry.path();
                if is_symlink(&path) {
                    continue;
                }
                let name = entry.file_name().to_string_lossy().into_owned();
                if path.is_file() && name.contains(".tmp.") {
                    let _ = fs::remove_file(&path);
                } else if path.is_dir()
                    && (name == "staging" || name == "cache_staging" || name.starts_with(".swap-old-"))
                {
                    let _ = fs::remove_dir_all(&path);
                } else if path.is_dir() {
                    scan_roots.push(path);
                }
            }
        }
    }

    pub fn restore_latest_backup(&self, id: &str) -> Result<AdventureMeta, String> {
        let (_lock, mut meta) = self.locked_meta(id)?;
        let Ok(entries) = fs::read_dir(self.backups_dir(id)) else {
            return Err("No backup directory found.".to_owned());
        };
        let mut candidates: Vec<(String, PathBuf)> = entries
            .flatten()
            .filter_map(|e| {
                let name = e.file_name().to_string_lossy().into_owned();
                (name.starts_with("rev-") && e.path().is_dir() && !is_symlink(&e.path())).then_some((name, e.path()))
            })
            .collect();
        candidates.sort_by(|a, b| b.0.cmp(&a.0));
        for (_, slot_dir) in candidates {
            let manifest_path = slot_dir.join("manifest.json");
            if !manifest_path.is_file() || is_symlink(&manifest_path) {
                continue;
            }
            let Ok(manifest_bytes) = fs::read(&manifest_path) else { continue };
            let Ok(manifest) = serde_json::from_slice::<BackupManifest>(&manifest_bytes) else { continue };
            let src_save = slot_dir.join(SAVE_DIR_NAME);
            if !verify_dir_files(&src_save, &manifest.files) {
                continue;
            }
            let src_fmt = format_path_for(&src_save);
            let fmt_bytes = if manifest.has_format {
                let Ok(bytes) = fs::read(&src_fmt) else { continue };
                if manifest.format_sha256.is_some_and(|exp| sha256_bytes(&bytes) != exp) {
                    continue;
                }
                Some(bytes)
            } else {
                None
            };
            let staging = self.adventure_dir(id).join("staging").join(SAVE_DIR_NAME);
            if staging.exists() {
                let _ = fs::remove_dir_all(&staging);
            }
            let staging_fmt = format_path_for(&staging);
            if staging_fmt.exists() && !is_symlink(&staging_fmt) {
                let _ = fs::remove_file(&staging_fmt);
            }
            fs::create_dir_all(&staging).map_err(|e| e.to_string())?;
            for fm in &manifest.files {
                let data = fs::read(src_save.join(&fm.name)).map_err(|e| e.to_string())?;
                host_archive::write_file_atomic(&staging.join(&fm.name), &data).map_err(|e| e.to_string())?;
            }
            if let Some(ref fmt) = fmt_bytes {
                host_archive::write_file_atomic(&format_path_for(&staging), fmt).map_err(|e| e.to_string())?;
            }
            if !verify_dir_files(&staging, &manifest.files) {
                let _ = fs::remove_dir_all(&staging);
                continue;
            }
            swap_directory_atomic(&staging, &self.savedata_dir(id))?;
            let _ = fs::remove_dir_all(self.adventure_dir(id).join("staging"));
            meta.revision = manifest.revision;
            meta.sha256 = manifest.sha256;
            meta.uncompressed_len = manifest.uncompressed_len;
            meta.files = manifest.files;
            meta.updated_unix = now_unix();
            self.write_meta(&self.meta_path(id), &meta)?;
            return Ok(meta);
        }
        Err("No valid backup available to restore.".to_owned())
    }

    pub fn recover_adventure(&self, id: &str) -> Result<Option<u64>, String> {
        let meta = self.load_meta(id)?;
        let adv_dir = self.adventure_dir(id);
        let staging = adv_dir.join("staging");
        if staging.exists() {
            let _ = fs::remove_dir_all(&staging);
        }
        let save_dir = self.savedata_dir(id);
        if verify_dir_files(&save_dir, &meta.files) {
            return Ok(None);
        }
        let restored = self.restore_latest_backup(id)?;
        Ok(Some(restored.revision))
    }

    pub fn export_solo_copy(
        &self,
        source_savedata_dir: &Path,
        name: &str,
        origin_id: Option<&str>,
    ) -> Result<AdventureMeta, String> {
        self.ensure_dirs()?;
        let (files, fmt) = read_allowlisted_files(source_savedata_dir)?;
        let id = generate_id("solo");
        let name = sanitize_adventure_name(name);
        let dst = self.solo_export_savedata_dir(&id);
        fs::create_dir_all(&dst).map_err(|e| e.to_string())?;
        for (fname, data) in &files {
            host_archive::write_file_atomic(&dst.join(fname), data).map_err(|e| e.to_string())?;
        }
        let fmt_bytes = fmt.unwrap_or_else(|| default_format_bytes().to_vec());
        host_archive::write_file_atomic(&format_path_for(&dst), &fmt_bytes).map_err(|e| e.to_string())?;
        let (_compressed, sha, uncompressed_len, metas) = pack_payload(&id, &name, 1, files, Some(fmt_bytes))?;
        let now = now_unix();
        let meta = AdventureMeta {
            format_version: FORMAT_VERSION,
            program_id: PROGRAM_ID,
            id: id.clone(),
            name,
            revision: 1,
            created_unix: now,
            updated_unix: now,
            sha256: sha,
            uncompressed_len,
            files: metas,
            solo_only: true,
            origin_id: origin_id.map(str::to_owned),
            last_session_id: None,
        };
        self.write_meta(&self.solo_exports_dir().join(&id).join("metadata.json"), &meta)?;
        Ok(meta)
    }

    pub fn copy_slot_to_personal(
        &self,
        source_savedata_dir: &Path,
        personal_root: &Path,
        slot: u8,
        allow_overwrite: bool,
    ) -> Result<(), String> {
        if slot > 2 {
            return Err("Invalid save slot.".to_owned());
        }
        if is_symlink(source_savedata_dir) || is_symlink(personal_root) {
            return Err("Refusing symlinked save directory.".to_owned());
        }
        let slot_name = format!("Save_{slot}.bin");
        let src = source_savedata_dir.join(&slot_name);
        if !src.is_file() || is_symlink(&src) {
            return Err(format!("Source slot {slot} not found."));
        }
        let dst = personal_root.join(&slot_name);
        if dst.exists() && !allow_overwrite {
            return Err(format!("Personal slot {slot} already exists."));
        }
        let data = fs::read(&src).map_err(|e| e.to_string())?;
        if data.len() > MAX_SINGLE_FILE {
            return Err("Source save slot exceeds size limit.".to_owned());
        }
        fs::create_dir_all(personal_root).map_err(|e| e.to_string())?;
        host_archive::write_file_atomic(&dst, &data).map_err(|e| e.to_string())?;
        for j in 0..3u8 {
            if j == slot {
                continue;
            }
            let sibling = personal_root.join(format!("Save_{j}.bin"));
            if !sibling.exists() {
                host_archive::write_file_atomic(&sibling, &empty_albw_slot_bytes()).map_err(|e| e.to_string())?;
            }
        }
        let common_src = source_savedata_dir.join("SaveCommon.bin");
        let common_dst = personal_root.join("SaveCommon.bin");
        if !common_dst.exists() {
            let common = if common_src.is_file() && !is_symlink(&common_src) {
                let bytes = fs::read(&common_src).map_err(|e| e.to_string())?;
                if bytes.len() <= MAX_SINGLE_FILE { bytes } else { empty_albw_common_bytes() }
            } else {
                empty_albw_common_bytes()
            };
            host_archive::write_file_atomic(&common_dst, &common).map_err(|e| e.to_string())?;
        }
        let fmt_dst = format_path_for(personal_root);
        if !fmt_dst.exists() {
            host_archive::write_file_atomic(&fmt_dst, &default_format_bytes()).map_err(|e| e.to_string())?;
        }
        Ok(())
    }

    pub fn cleanup_stale_sessions(&self, active_session_id: Option<&str>, max_age: Duration) {
        let mut protected = BTreeSet::new();
        if let Some(active) = active_session_id {
            protected.insert(active.to_owned());
        }
        if let Some(last) = self.last_valid_guest_copy() {
            protected.insert(last.session_id);
        }
        if let Ok(by_adv) = fs::read_dir(self.latest_by_adventure_dir()) {
            for entry in by_adv.flatten() {
                if let Some(info) = self.read_guest_copy(&entry.path()) {
                    protected.insert(info.session_id);
                }
            }
        }
        let now = SystemTime::now();
        let Ok(entries) = fs::read_dir(self.sessions_dir()) else { return };
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_dir() || is_symlink(&path) {
                continue;
            }
            let name = entry.file_name().to_string_lossy().into_owned();
            if name == "by_adventure" || protected.contains(&name) {
                continue;
            }
            let expired = entry
                .metadata()
                .and_then(|m| m.modified())
                .ok()
                .and_then(|mtime| now.duration_since(mtime).ok())
                .is_some_and(|age| age >= max_age);
            if expired {
                let _ = fs::remove_dir_all(path);
            }
        }
    }

    pub fn verify_and_extract_bundle(
        bundle_bytes: &[u8],
        expected_sha256: [u8; 32],
        expected_uncompressed_len: u32,
        expected_files: &[FileMeta],
        staging_dir: &Path,
        final_dir: &Path,
        fallback_meta: Option<&AdventureMeta>,
    ) -> Result<AdventureMeta, String> {
        if bundle_bytes.is_empty() || bundle_bytes.len() > MAX_BUNDLE_COMPRESSED {
            return Err("Invalid compressed bundle size.".to_owned());
        }
        if expected_uncompressed_len as usize > MAX_BUNDLE_UNCOMPRESSED {
            return Err("Bundle uncompressed length exceeds limit.".to_owned());
        }
        let raw = host_archive::lz4_decompress_bounded(bundle_bytes, MAX_BUNDLE_UNCOMPRESSED)
            .map_err(|e| format!("Bundle decompression failed: {e}"))?;
        if raw.len() != expected_uncompressed_len as usize {
            return Err("Bundle uncompressed length mismatch.".to_owned());
        }
        if sha256_bytes(&raw) != expected_sha256 {
            return Err("Bundle SHA-256 verification failed.".to_owned());
        }
        let payload: BundlePayload =
            postcard::from_bytes(&raw).map_err(|e| format!("Invalid bundle payload: {e}"))?;
        if payload.format_version != FORMAT_VERSION || payload.program_id != PROGRAM_ID {
            return Err("Incompatible adventure bundle version or program ID.".to_owned());
        }
        if !validate_adventure_id(&payload.adventure_id) {
            return Err("Invalid adventure ID in bundle.".to_owned());
        }
        if payload.format_bytes.as_ref().is_some_and(|b| b.len() != FORMAT_FILE_LEN) {
            return Err("Invalid .format payload in bundle.".to_owned());
        }
        let mut seen = BTreeSet::new();
        for (fname, data) in &payload.files {
            if !validate_save_filename(fname) {
                return Err(format!("Disallowed save file in bundle: {fname}"));
            }
            if !seen.insert(fname.as_str()) {
                return Err(format!("Duplicate save file in bundle: {fname}"));
            }
            if data.len() > MAX_SINGLE_FILE {
                return Err(format!("Save file too large in bundle: {fname}"));
            }
        }
        let actual_metas = build_file_metas(&payload.files);
        if actual_metas != expected_files {
            return Err("Bundle file manifest mismatch.".to_owned());
        }

        if staging_dir.exists() {
            reject_symlink_in_tree(staging_dir)?;
            fs::remove_dir_all(staging_dir).map_err(|e| e.to_string())?;
        }
        let staging_fmt = format_path_for(staging_dir);
        if staging_fmt.exists() && !is_symlink(&staging_fmt) {
            let _ = fs::remove_file(&staging_fmt);
        }
        fs::create_dir_all(staging_dir).map_err(|e| e.to_string())?;
        for (fname, data) in &payload.files {
            host_archive::write_file_atomic(&staging_dir.join(fname), data).map_err(|e| e.to_string())?;
        }
        if let Some(ref fmt) = payload.format_bytes {
            host_archive::write_file_atomic(&format_path_for(staging_dir), fmt).map_err(|e| e.to_string())?;
        }
        if !verify_dir_files(staging_dir, &actual_metas) {
            let _ = fs::remove_dir_all(staging_dir);
            return Err("Staged save verification failed on disk.".to_owned());
        }
        swap_directory_atomic(staging_dir, final_dir)?;

        let now = now_unix();
        let created_unix = fallback_meta.map_or(now, |m| m.created_unix);
        Ok(AdventureMeta {
            format_version: FORMAT_VERSION,
            program_id: PROGRAM_ID,
            id: payload.adventure_id,
            name: sanitize_adventure_name(&payload.name),
            revision: payload.revision,
            created_unix,
            updated_unix: now,
            sha256: expected_sha256,
            uncompressed_len: expected_uncompressed_len,
            files: actual_metas,
            solo_only: false,
            origin_id: fallback_meta.and_then(|m| m.origin_id.clone()),
            last_session_id: fallback_meta.and_then(|m| m.last_session_id.clone()),
        })
    }
}

struct CommitJob {
    adventure_id: String,
    source_savedata_dir: PathBuf,
    session_id: String,
}

pub struct SaveCommitWorker {
    tx: Option<Sender<CommitJob>>,
    rx: Receiver<Result<(AdventureMeta, SaveBundle), String>>,
    handle: Option<std::thread::JoinHandle<()>>,
}

impl SaveCommitWorker {
    pub fn spawn(store: AdventureStore) -> Self {
        let (job_tx, job_rx) = mpsc::channel::<CommitJob>();
        let (res_tx, res_rx) = mpsc::channel::<Result<(AdventureMeta, SaveBundle), String>>();
        let handle = std::thread::Builder::new()
            .name("ALBW save commit".into())
            .spawn(move || {
                while let Ok(job) = job_rx.recv() {
                    let res = store.commit_revision(&job.adventure_id, &job.source_savedata_dir, &job.session_id);
                    if res_tx.send(res).is_err() {
                        break;
                    }
                }
            })
            .ok();
        Self { tx: Some(job_tx), rx: res_rx, handle }
    }

    pub fn submit(&self, adventure_id: String, source_savedata_dir: PathBuf, session_id: String) -> bool {
        self.tx
            .as_ref()
            .is_some_and(|tx| tx.send(CommitJob { adventure_id, source_savedata_dir, session_id }).is_ok())
    }

    pub fn poll(&self) -> Option<Result<(AdventureMeta, SaveBundle), String>> {
        self.rx.try_recv().ok()
    }

    pub fn drain_and_join(mut self) -> Vec<Result<(AdventureMeta, SaveBundle), String>> {
        drop(self.tx.take());
        let panicked = self.handle.take().is_some_and(|handle| handle.join().is_err());
        let mut out = Vec::new();
        while let Ok(res) = self.rx.try_recv() {
            out.push(res);
        }
        if panicked {
            out.push(Err("Save commit worker panicked.".to_owned()));
        }
        out
    }
}

impl Drop for SaveCommitWorker {
    fn drop(&mut self) {
        drop(self.tx.take());
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum AdventureMsg {
    Hello {
        target_mac: Option<Mac>,
        sender_mac: Mac,
        protocol: u16,
        client_has_adventure: Option<(String, u64)>,
    },
    Manifest {
        target_mac: Option<Mac>,
        adventure_id: String,
        name: String,
        revision: u64,
        epoch: u64,
        uncompressed_len: u32,
        compressed_len: u32,
        sha256: [u8; 32],
        chunk_size: u16,
        chunk_count: u16,
        files: Vec<FileMeta>,
    },
    Request {
        target_mac: Mac,
        adventure_id: String,
        revision: u64,
        epoch: u64,
        resume_from_idx: u16,
    },
    Chunk {
        target_mac: Mac,
        adventure_id: String,
        revision: u64,
        epoch: u64,
        chunk_idx: u16,
        chunk_count: u16,
        data: Vec<u8>,
    },
    Ack {
        target_mac: Mac,
        adventure_id: String,
        revision: u64,
        epoch: u64,
        received_up_to: u16,
        missing: Vec<u16>,
        done: bool,
    },
    CommitRevision {
        adventure_id: String,
        revision: u64,
        epoch: u64,
        sha256: [u8; 32],
    },
    Abort {
        target_mac: Option<Mac>,
        adventure_id: String,
        revision: u64,
        reason: String,
    },
    Rejected {
        target_mac: Mac,
        reason: String,
    },
}

impl AdventureMsg {
    pub fn sane(&self) -> bool {
        match self {
            Self::Hello { client_has_adventure, .. } => {
                client_has_adventure.as_ref().is_none_or(|(id, rev)| validate_adventure_id(id) && *rev >= 1)
            }
            Self::Manifest { adventure_id, name, revision, epoch, uncompressed_len, compressed_len, chunk_size, chunk_count, files, .. } => {
                let mut seen = BTreeSet::new();
                let mut total_files = 0usize;
                let files_ok = files.len() <= ALLOWED_FILES.len()
                    && files.iter().all(|f| {
                        let ok = validate_save_filename(&f.name)
                            && seen.insert(f.name.as_str())
                            && f.len as usize <= MAX_SINGLE_FILE;
                        if ok {
                            total_files = total_files.saturating_add(f.len as usize);
                        }
                        ok
                    })
                    && total_files <= MAX_BUNDLE_UNCOMPRESSED;
                validate_adventure_id(adventure_id)
                    && !name.is_empty()
                    && name.len() <= 144
                    && *revision >= 1
                    && *epoch >= 1
                    && (*uncompressed_len as usize) <= MAX_BUNDLE_UNCOMPRESSED
                    && *compressed_len >= 1
                    && (*compressed_len as usize) <= MAX_BUNDLE_COMPRESSED
                    && (*chunk_size as usize) >= 256
                    && (*chunk_size as usize) <= CHUNK_SIZE_LAN
                    && *chunk_count >= 1
                    && *chunk_count <= MAX_CHUNKS
                    && (*compressed_len as usize).div_ceil(*chunk_size as usize) == *chunk_count as usize
                    && files_ok
            }
            Self::Request { adventure_id, revision, epoch, resume_from_idx, .. } => {
                validate_adventure_id(adventure_id) && *revision >= 1 && *epoch >= 1 && *resume_from_idx <= MAX_CHUNKS
            }
            Self::Chunk { adventure_id, revision, epoch, chunk_idx, chunk_count, data, .. } => {
                validate_adventure_id(adventure_id)
                    && *revision >= 1
                    && *epoch >= 1
                    && *chunk_count >= 1
                    && *chunk_count <= MAX_CHUNKS
                    && *chunk_idx < *chunk_count
                    && !data.is_empty()
                    && data.len() <= CHUNK_SIZE_LAN
            }
            Self::Ack { adventure_id, revision, epoch, received_up_to, missing, done, .. } => {
                validate_adventure_id(adventure_id)
                    && *revision >= 1
                    && *epoch >= 1
                    && *received_up_to <= MAX_CHUNKS
                    && missing.len() <= MAX_MISSING_LIST
                    && missing.iter().all(|&i| i < MAX_CHUNKS)
                    && (!*done || missing.is_empty())
            }
            Self::CommitRevision { adventure_id, revision, epoch, .. } => {
                validate_adventure_id(adventure_id) && *revision >= 1 && *epoch >= 1
            }
            Self::Abort { adventure_id, revision, reason, .. } => {
                validate_adventure_id(adventure_id) && *revision >= 1 && reason.len() <= 256
            }
            Self::Rejected { reason, .. } => reason.len() <= 256,
        }
    }

    pub fn encode_adv1(&self) -> Option<Vec<u8>> {
        if !self.sane() {
            return None;
        }
        let payload = postcard::to_allocvec(self).ok()?;
        let mut out = Vec::with_capacity(ADV_MAGIC.len() + payload.len());
        out.extend_from_slice(ADV_MAGIC);
        out.extend_from_slice(&payload);
        (out.len() <= MAX_ADV_FRAME_BYTES).then_some(out)
    }

    pub fn decode_adv1(bytes: &[u8]) -> Option<Self> {
        if bytes.len() > MAX_ADV_FRAME_BYTES {
            return None;
        }
        let rest = bytes.strip_prefix(ADV_MAGIC)?;
        let (msg, tail) = postcard::take_from_bytes::<Self>(rest).ok()?;
        (tail.is_empty() && msg.sane()).then_some(msg)
    }
}

struct PeerTransfer {
    revision: u64,
    epoch: u64,
    chunk_size: usize,
    chunk_count: u16,
    next_idx: u16,
    acked_up_to: u16,
    in_flight: BTreeMap<u16, (Instant, u8)>,
    resend_queue: VecDeque<u16>,
    last_activity: Instant,
    done: bool,
}

pub struct AdventureHostSender {
    bundle: SaveBundle,
    epoch: u64,
    admitted: HashMap<Mac, bool>,
    transfers: HashMap<Mac, PeerTransfer>,
    rate_window_start: Option<Instant>,
    rate_bytes_sent: u64,
    pub rejected_guest_pushes: u64,
}

impl AdventureHostSender {
    pub fn new(bundle: SaveBundle, _is_lan: bool) -> Self {
        Self {
            bundle,
            epoch: 1,
            admitted: HashMap::new(),
            transfers: HashMap::new(),
            rate_window_start: None,
            rate_bytes_sent: 0,
            rejected_guest_pushes: 0,
        }
    }

    pub fn bundle(&self) -> &SaveBundle {
        &self.bundle
    }

    pub fn epoch(&self) -> u64 {
        self.epoch
    }

    pub fn active_transfers(&self) -> usize {
        self.transfers.values().filter(|t| !t.done).count()
    }

    fn make_manifest(&self, target_mac: Option<Mac>, chunk_size: usize) -> AdventureMsg {
        let chunk_count = self.bundle.compressed.len().div_ceil(chunk_size).max(1) as u16;
        AdventureMsg::Manifest {
            target_mac,
            adventure_id: self.bundle.meta.id.clone(),
            name: self.bundle.meta.name.clone(),
            revision: self.bundle.meta.revision,
            epoch: self.epoch,
            uncompressed_len: self.bundle.uncompressed_len,
            compressed_len: self.bundle.compressed.len() as u32,
            sha256: self.bundle.sha256,
            chunk_size: chunk_size as u16,
            chunk_count,
            files: self.bundle.meta.files.clone(),
        }
    }

    pub fn broadcast_commit(&mut self) -> Option<AdventureMsg> {
        Some(AdventureMsg::CommitRevision {
            adventure_id: self.bundle.meta.id.clone(),
            revision: self.bundle.meta.revision,
            epoch: self.epoch,
            sha256: self.bundle.sha256,
        })
    }

    pub fn set_bundle(&mut self, bundle: SaveBundle) -> Vec<AdventureMsg> {
        self.bundle = bundle;
        self.epoch = self.epoch.saturating_add(1);
        self.transfers.clear();
        let mut out = Vec::new();
        if let Some(commit) = self.broadcast_commit() {
            out.push(commit);
        }
        out
    }

    pub fn on_peer_admitted(&mut self, mac: Mac, is_lan: bool) -> Vec<AdventureMsg> {
        let chunk_size = if is_lan { CHUNK_SIZE_LAN } else { CHUNK_SIZE_EOS };
        self.admitted.insert(mac, is_lan);
        self.transfers.remove(&mac);
        vec![self.make_manifest(Some(mac), chunk_size)]
    }

    pub fn on_peer_disconnected(&mut self, mac: Mac) {
        self.admitted.remove(&mac);
        self.transfers.remove(&mac);
    }

    fn take_rate_budget(&mut self, bytes: usize, now: Instant) -> bool {
        let reset = self
            .rate_window_start
            .is_none_or(|start| now.saturating_duration_since(start) >= Duration::from_secs(1));
        if reset {
            self.rate_window_start = Some(now);
            self.rate_bytes_sent = 0;
        }
        if self.rate_bytes_sent.saturating_add(bytes as u64) > MAX_BYTES_PER_SEC {
            return false;
        }
        self.rate_bytes_sent = self.rate_bytes_sent.saturating_add(bytes as u64);
        true
    }

    fn make_chunk(&self, target_mac: Mac, chunk_size: usize, chunk_count: u16, idx: u16) -> Option<AdventureMsg> {
        let start = idx as usize * chunk_size;
        let end = (start + chunk_size).min(self.bundle.compressed.len());
        if start >= end {
            return None;
        }
        Some(AdventureMsg::Chunk {
            target_mac,
            adventure_id: self.bundle.meta.id.clone(),
            revision: self.bundle.meta.revision,
            epoch: self.epoch,
            chunk_idx: idx,
            chunk_count,
            data: self.bundle.compressed[start..end].to_vec(),
        })
    }

    pub fn on_msg(&mut self, from_mac: Mac, msg: AdventureMsg, now: Instant) -> Vec<AdventureMsg> {
        let Some(&is_lan) = self.admitted.get(&from_mac) else {
            return vec![AdventureMsg::Rejected {
                target_mac: from_mac,
                reason: "Peer is not admitted.".to_owned(),
            }];
        };
        let chunk_size = if is_lan { CHUNK_SIZE_LAN } else { CHUNK_SIZE_EOS };
        match msg {
            AdventureMsg::Manifest { .. }
            | AdventureMsg::Chunk { .. }
            | AdventureMsg::CommitRevision { .. } => {
                self.rejected_guest_pushes = self.rejected_guest_pushes.saturating_add(1);
                vec![AdventureMsg::Rejected {
                    target_mac: from_mac,
                    reason: "Only the host may send adventure saves.".to_owned(),
                }]
            }
            AdventureMsg::Hello { .. } => vec![self.make_manifest(Some(from_mac), chunk_size)],
            AdventureMsg::Request { adventure_id, revision, epoch, resume_from_idx, .. } => {
                if adventure_id != self.bundle.meta.id || revision != self.bundle.meta.revision || epoch != self.epoch {
                    return vec![self.make_manifest(Some(from_mac), chunk_size)];
                }
                let chunk_count = self.bundle.compressed.len().div_ceil(chunk_size).max(1) as u16;
                let start_idx = resume_from_idx.min(chunk_count);
                if start_idx >= chunk_count {
                    return Vec::new();
                }
                self.transfers.insert(
                    from_mac,
                    PeerTransfer {
                        revision,
                        epoch,
                        chunk_size,
                        chunk_count,
                        next_idx: start_idx,
                        acked_up_to: start_idx,
                        in_flight: BTreeMap::new(),
                        resend_queue: VecDeque::new(),
                        last_activity: now,
                        done: false,
                    },
                );
                self.poll(now)
            }
            AdventureMsg::Ack { adventure_id, revision, epoch, received_up_to, missing, done, .. } => {
                if let Some(tr) = self.transfers.get_mut(&from_mac) {
                    if tr.revision == revision && tr.epoch == epoch && adventure_id == self.bundle.meta.id {
                        tr.last_activity = now;
                        if done {
                            tr.done = true;
                            tr.in_flight.clear();
                            tr.resend_queue.clear();
                        } else {
                            let clamped = received_up_to.min(tr.chunk_count);
                            if clamped > tr.acked_up_to {
                                tr.acked_up_to = clamped;
                            }
                            tr.in_flight.retain(|&idx, _| idx >= tr.acked_up_to);
                            tr.resend_queue.retain(|&idx| idx >= tr.acked_up_to);
                            for idx in missing {
                                if idx >= tr.acked_up_to && idx < tr.chunk_count && !tr.resend_queue.contains(&idx) {
                                    tr.in_flight.remove(&idx);
                                    tr.resend_queue.push_back(idx);
                                }
                            }
                        }
                    }
                }
                self.transfers.retain(|_, tr| !tr.done);
                self.poll(now)
            }
            AdventureMsg::Abort { .. } => {
                self.transfers.remove(&from_mac);
                Vec::new()
            }
            AdventureMsg::Rejected { .. } => Vec::new(),
        }
    }

    pub fn poll(&mut self, now: Instant) -> Vec<AdventureMsg> {
        let mut timed_out = Vec::new();
        let mut out = Vec::new();
        let mut macs: Vec<Mac> = self.transfers.keys().copied().collect();
        macs.sort_unstable();
        for mac in macs {
            let Some(tr) = self.transfers.get(&mac) else { continue };
            if tr.done || now.saturating_duration_since(tr.last_activity) >= TRANSFER_TIMEOUT {
                timed_out.push(mac);
                continue;
            }
            let mut due_retry = Vec::new();
            for (&idx, &(sent_at, retries)) in &tr.in_flight {
                if now.saturating_duration_since(sent_at) >= CHUNK_RETRY_AFTER {
                    if retries >= MAX_TX_RETRIES {
                        timed_out.push(mac);
                        due_retry.clear();
                        break;
                    }
                    due_retry.push((idx, retries + 1));
                }
            }
            if timed_out.contains(&mac) {
                continue;
            }
            let chunk_size = tr.chunk_size;
            let chunk_count = tr.chunk_count;
            let mut sent_candidates: Vec<(u16, u8)> = Vec::new();
            for (idx, retries) in due_retry {
                sent_candidates.push((idx, retries));
            }
            let mut in_flight_count = tr.in_flight.len();
            let mut next_idx = tr.next_idx;
            let mut queued_resends = tr.resend_queue.clone();
            while in_flight_count < TRANSFER_WINDOW {
                if let Some(idx) = queued_resends.pop_front() {
                    if !sent_candidates.iter().any(|&(i, _)| i == idx) {
                        sent_candidates.push((idx, 1));
                        in_flight_count += 1;
                    }
                } else if next_idx < chunk_count {
                    sent_candidates.push((next_idx, 0));
                    next_idx += 1;
                    in_flight_count += 1;
                } else {
                    break;
                }
            }
            let mut committed_sent = Vec::new();
            for (idx, retries) in sent_candidates {
                let Some(chunk_msg) = self.make_chunk(mac, chunk_size, chunk_count, idx) else { continue };
                let payload_len = match &chunk_msg {
                    AdventureMsg::Chunk { data, .. } => data.len(),
                    _ => 0,
                };
                if !self.take_rate_budget(payload_len, now) {
                    break;
                }
                committed_sent.push((idx, retries));
                out.push(chunk_msg);
            }
            if let Some(tr) = self.transfers.get_mut(&mac) {
                tr.resend_queue = queued_resends;
                for (idx, retries) in committed_sent {
                    tr.in_flight.insert(idx, (now, retries));
                    if idx >= tr.next_idx {
                        tr.next_idx = idx + 1;
                    }
                }
            }
        }
        for mac in timed_out {
            self.transfers.remove(&mac);
            out.push(AdventureMsg::Abort {
                target_mac: Some(mac),
                adventure_id: self.bundle.meta.id.clone(),
                revision: self.bundle.meta.revision,
                reason: "Transfer timed out.".to_owned(),
            });
        }
        out
    }
}

struct ActiveDownload {
    adventure_id: String,
    name: String,
    revision: u64,
    epoch: u64,
    uncompressed_len: u32,
    compressed_len: u32,
    sha256: [u8; 32],
    chunk_size: u16,
    chunk_count: u16,
    files: Vec<FileMeta>,
    chunks: Vec<Option<Vec<u8>>>,
    received_count: u16,
    received_bytes: u64,
    max_seen_idx: u16,
    last_activity: Instant,
}

impl ActiveDownload {
    fn received_up_to(&self) -> u16 {
        let mut idx = 0u16;
        while (idx as usize) < self.chunks.len() && self.chunks[idx as usize].is_some() {
            idx += 1;
        }
        idx
    }

    fn missing_indices(&self) -> Vec<u16> {
        let up_to = self.received_up_to();
        (up_to..=self.max_seen_idx.min(self.chunk_count.saturating_sub(1)))
            .filter(|&i| self.chunks[i as usize].is_none())
            .take(MAX_MISSING_LIST)
            .collect()
    }
}

pub struct AdventureGuestReceiver {
    expected_host_mac: Mac,
    self_mac: Option<Mac>,
    session_id: String,
    store: AdventureStore,
    download: Option<ActiveDownload>,
    mounted: Option<GuestCopyInfo>,
    mounted_meta: Option<AdventureMeta>,
    latest_valid: Option<GuestCopyInfo>,
    latest_meta: Option<AdventureMeta>,
    pending_mounted: Option<GuestCopyInfo>,
    pending_cached_update: Option<GuestCopyInfo>,
    bg_waiting_manifest: Option<Instant>,
    state: GuestSyncState,
    last_retry_at: Option<Instant>,
    pub spoofed_count: u64,
}

impl AdventureGuestReceiver {
    pub fn new(expected_host_mac: Mac, session_id: String, store: AdventureStore) -> Self {
        Self {
            expected_host_mac,
            self_mac: None,
            session_id,
            store,
            download: None,
            mounted: None,
            mounted_meta: None,
            latest_valid: None,
            latest_meta: None,
            pending_mounted: None,
            pending_cached_update: None,
            bg_waiting_manifest: None,
            state: GuestSyncState::WaitingManifest,
            last_retry_at: None,
            spoofed_count: 0,
        }
    }

    pub fn set_expected_host(&mut self, host_mac: Mac) {
        self.expected_host_mac = host_mac;
    }

    pub fn set_self_mac(&mut self, self_mac: Mac) {
        self.self_mac = Some(self_mac);
    }

    pub fn mounted_dir(&self) -> Option<&Path> {
        self.mounted.as_ref().map(|m| m.savedata_dir.as_path())
    }

    pub fn mounted_meta(&self) -> Option<&AdventureMeta> {
        self.mounted_meta.as_ref()
    }

    pub fn latest_copy(&self) -> Option<&GuestCopyInfo> {
        self.latest_valid.as_ref().or(self.mounted.as_ref())
    }

    pub fn latest_meta(&self) -> Option<&AdventureMeta> {
        self.latest_meta.as_ref().or(self.mounted_meta.as_ref())
    }

    pub fn take_mounted(&mut self) -> Option<GuestCopyInfo> {
        self.pending_mounted.take()
    }

    pub fn take_cached_update(&mut self) -> Option<GuestCopyInfo> {
        self.pending_cached_update.take()
    }

    pub fn progress(&self) -> AdventureTransferProgress {
        if let Some(cur) = self.latest_copy() {
            AdventureTransferProgress {
                adventure_id: cur.adventure_id.clone(),
                name: cur.name.clone(),
                revision: cur.revision,
                received_bytes: 0,
                total_bytes: 0,
                received_chunks: 0,
                chunk_count: 0,
                state: self.state.clone(),
            }
        } else if let Some(dl) = &self.download {
            AdventureTransferProgress {
                adventure_id: dl.adventure_id.clone(),
                name: dl.name.clone(),
                revision: dl.revision,
                received_bytes: dl.received_bytes,
                total_bytes: u64::from(dl.compressed_len),
                received_chunks: dl.received_count,
                chunk_count: dl.chunk_count,
                state: self.state.clone(),
            }
        } else {
            AdventureTransferProgress {
                adventure_id: String::new(),
                name: String::new(),
                revision: 0,
                received_bytes: 0,
                total_bytes: 0,
                received_chunks: 0,
                chunk_count: 0,
                state: self.state.clone(),
            }
        }
    }

    fn addressed_to_me(&self, target: Option<Mac>) -> bool {
        match (target, self.self_mac) {
            (None, _) | (_, None) => true,
            (Some(t), Some(me)) => t == me,
        }
    }

    fn make_hello(&self) -> AdventureMsg {
        AdventureMsg::Hello {
            target_mac: Some(self.expected_host_mac),
            sender_mac: self.self_mac.unwrap_or([0; 6]),
            protocol: zakuro_core::room::COOP_PROTOCOL,
            client_has_adventure: self.latest_copy().map(|m| (m.adventure_id.clone(), m.revision)),
        }
    }

    pub fn cancel(&mut self) {
        self.download = None;
        self.bg_waiting_manifest = None;
        if self.mounted.is_none() {
            self.state = GuestSyncState::Idle;
        }
    }

    pub fn retry(&mut self, now: Instant) -> Vec<AdventureMsg> {
        self.last_retry_at = Some(now);
        if let Some(dl) = &mut self.download {
            dl.last_activity = now;
            let resume = dl.received_up_to();
            if self.mounted.is_none() {
                self.state = GuestSyncState::Downloading;
            }
            return vec![AdventureMsg::Request {
                target_mac: self.expected_host_mac,
                adventure_id: dl.adventure_id.clone(),
                revision: dl.revision,
                epoch: dl.epoch,
                resume_from_idx: resume,
            }];
        }
        if self.mounted.is_none() {
            self.state = GuestSyncState::WaitingManifest;
        } else {
            self.bg_waiting_manifest = Some(now);
        }
        vec![self.make_hello()]
    }

    pub fn on_reconnect(&mut self, now: Instant) -> Vec<AdventureMsg> {
        self.retry(now)
    }

    pub fn poll(&mut self, now: Instant) -> Vec<AdventureMsg> {
        if let Some(dl) = &self.download {
            let active_initial = self.mounted.is_none() && matches!(self.state, GuestSyncState::Downloading);
            let active_bg = self.mounted.is_some();
            if active_initial || active_bg {
                if now.saturating_duration_since(dl.last_activity) >= TRANSFER_TIMEOUT {
                    if self.mounted.is_none() {
                        self.state = GuestSyncState::Failed("Adventure save transfer timed out.".to_owned());
                    } else {
                        self.download = None;
                    }
                    return Vec::new();
                }
                if self.last_retry_at.is_none_or(|t| now.saturating_duration_since(t) >= Duration::from_secs(2)) {
                    self.last_retry_at = Some(now);
                    return vec![AdventureMsg::Request {
                        target_mac: self.expected_host_mac,
                        adventure_id: dl.adventure_id.clone(),
                        revision: dl.revision,
                        epoch: dl.epoch,
                        resume_from_idx: dl.received_up_to(),
                    }];
                }
            }
        } else if self.mounted.is_some() {
            if let Some(started) = self.bg_waiting_manifest {
                if now.saturating_duration_since(started) >= TRANSFER_TIMEOUT {
                    self.bg_waiting_manifest = None;
                    return Vec::new();
                }
                if self.last_retry_at.is_none_or(|t| now.saturating_duration_since(t) >= Duration::from_secs(2)) {
                    self.last_retry_at = Some(now);
                    return vec![self.make_hello()];
                }
            }
        }
        Vec::new()
    }

    pub fn on_msg(&mut self, from_mac: Mac, msg: AdventureMsg, now: Instant) -> Vec<AdventureMsg> {
        if from_mac != self.expected_host_mac {
            self.spoofed_count = self.spoofed_count.saturating_add(1);
            return Vec::new();
        }
        match msg {
            AdventureMsg::Manifest {
                target_mac,
                adventure_id,
                name,
                revision,
                epoch,
                uncompressed_len,
                compressed_len,
                sha256,
                chunk_size,
                chunk_count,
                files,
            } => {
                if !self.addressed_to_me(target_mac) {
                    return Vec::new();
                }
                if chunk_size == 0
                    || chunk_count == 0
                    || chunk_count > MAX_CHUNKS
                    || (compressed_len as usize).div_ceil(chunk_size as usize) != chunk_count as usize
                {
                    return Vec::new();
                }
                if let Some(m) = &self.mounted {
                    if m.adventure_id != adventure_id {
                        return Vec::new();
                    }
                }
                let current = self
                    .latest_copy()
                    .map(|c| (c.adventure_id.clone(), c.revision, c.sha256));
                if let Some((cur_id, cur_rev, cur_sha)) = current {
                    if cur_id == adventure_id && revision <= cur_rev {
                        if revision == cur_rev && cur_sha == sha256 {
                            self.bg_waiting_manifest = None;
                            if let Some(m) = &self.mounted {
                                self.state = GuestSyncState::Mounted {
                                    revision: cur_rev,
                                    savedata_dir: m.savedata_dir.clone(),
                                };
                            }
                        }
                        return Vec::new();
                    }
                }
                let resume_idx = match &self.download {
                    Some(existing)
                        if existing.adventure_id == adventure_id
                            && existing.revision == revision
                            && existing.sha256 == sha256
                            && existing.chunk_size == chunk_size
                            && existing.chunk_count == chunk_count =>
                    {
                        existing.received_up_to()
                    }
                    _ => {
                        self.download = Some(ActiveDownload {
                            adventure_id: adventure_id.clone(),
                            name,
                            revision,
                            epoch,
                            uncompressed_len,
                            compressed_len,
                            sha256,
                            chunk_size,
                            chunk_count,
                            files,
                            chunks: vec![None; chunk_count as usize],
                            received_count: 0,
                            received_bytes: 0,
                            max_seen_idx: 0,
                            last_activity: now,
                        });
                        0
                    }
                };
                if let Some(dl) = &mut self.download {
                    dl.epoch = epoch;
                    dl.last_activity = now;
                }
                self.bg_waiting_manifest = None;
                if self.mounted.is_none() {
                    self.state = GuestSyncState::Downloading;
                }
                self.last_retry_at = Some(now);
                vec![AdventureMsg::Request {
                    target_mac: self.expected_host_mac,
                    adventure_id,
                    revision,
                    epoch,
                    resume_from_idx: resume_idx,
                }]
            }
            AdventureMsg::Chunk { target_mac, adventure_id, revision, epoch, chunk_idx, chunk_count, data } => {
                if !self.addressed_to_me(Some(target_mac)) {
                    return Vec::new();
                }
                let (completed_blob, ack) = {
                    let Some(dl) = &mut self.download else { return Vec::new() };
                    if dl.adventure_id != adventure_id
                        || dl.revision != revision
                        || dl.epoch != epoch
                        || dl.chunk_count != chunk_count
                        || chunk_idx >= dl.chunk_count
                    {
                        return Vec::new();
                    }
                    let expected_len = if chunk_idx + 1 < dl.chunk_count {
                        dl.chunk_size as usize
                    } else {
                        dl.compressed_len as usize - (chunk_idx as usize * dl.chunk_size as usize)
                    };
                    if data.len() != expected_len {
                        self.download = None;
                        if self.mounted.is_none() {
                            self.state = GuestSyncState::Failed("Corrupted save chunk size.".to_owned());
                        }
                        return vec![AdventureMsg::Abort {
                            target_mac: Some(self.expected_host_mac),
                            adventure_id,
                            revision,
                            reason: "Invalid chunk size.".to_owned(),
                        }];
                    }
                    dl.last_activity = now;
                    if dl.chunks[chunk_idx as usize].is_none() {
                        dl.received_bytes = dl.received_bytes.saturating_add(data.len() as u64);
                        dl.chunks[chunk_idx as usize] = Some(data);
                        dl.received_count += 1;
                        dl.max_seen_idx = dl.max_seen_idx.max(chunk_idx);
                    }
                    if dl.received_count == dl.chunk_count {
                        let mut full = Vec::with_capacity(dl.compressed_len as usize);
                        for part in dl.chunks.iter().flatten() {
                            full.extend_from_slice(part);
                        }
                        let ack = AdventureMsg::Ack {
                            target_mac: self.expected_host_mac,
                            adventure_id: dl.adventure_id.clone(),
                            revision: dl.revision,
                            epoch: dl.epoch,
                            received_up_to: dl.chunk_count,
                            missing: Vec::new(),
                            done: true,
                        };
                        (Some((full, dl.sha256, dl.uncompressed_len, dl.files.clone(), dl.revision)), ack)
                    } else {
                        let ack = AdventureMsg::Ack {
                            target_mac: self.expected_host_mac,
                            adventure_id: dl.adventure_id.clone(),
                            revision: dl.revision,
                            epoch: dl.epoch,
                            received_up_to: dl.received_up_to(),
                            missing: dl.missing_indices(),
                            done: false,
                        };
                        (None, ack)
                    }
                };
                let Some((blob, sha, uncompressed_len, files, dl_revision)) = completed_blob else {
                    return vec![ack];
                };
                let is_background = self.mounted.is_some();
                if !is_background {
                    self.state = GuestSyncState::Verifying;
                }
                let (staging, final_dir) = if is_background {
                    (
                        self.store.session_cache_staging_dir(&self.session_id),
                        self.store.session_cached_revision_dir(&self.session_id, dl_revision),
                    )
                } else {
                    (
                        self.store.session_staging_dir(&self.session_id),
                        self.store.session_savedata_dir(&self.session_id),
                    )
                };
                match AdventureStore::verify_and_extract_bundle(
                    &blob,
                    sha,
                    uncompressed_len,
                    &files,
                    &staging,
                    &final_dir,
                    self.latest_meta(),
                ) {
                    Ok(meta) => {
                        let info = GuestCopyInfo {
                            session_id: self.session_id.clone(),
                            adventure_id: meta.id.clone(),
                            name: meta.name.clone(),
                            revision: meta.revision,
                            sha256: meta.sha256,
                            savedata_dir: final_dir.clone(),
                            updated_unix: meta.updated_unix,
                        };
                        let saved_ok = self.store.save_last_valid_guest_copy(&info).is_ok();
                        if is_background {
                            if saved_ok {
                                self.store.prune_old_cached_revisions(&self.session_id, meta.revision);
                            }
                            if let Some(m) = &self.mounted {
                                self.state = GuestSyncState::Mounted {
                                    revision: meta.revision,
                                    savedata_dir: m.savedata_dir.clone(),
                                };
                            }
                            self.latest_valid = Some(info.clone());
                            self.latest_meta = Some(meta);
                            self.pending_cached_update = Some(info);
                            self.bg_waiting_manifest = None;
                            self.download = None;
                        } else {
                            self.state = GuestSyncState::Mounted {
                                revision: meta.revision,
                                savedata_dir: final_dir,
                            };
                            self.mounted = Some(info.clone());
                            self.mounted_meta = Some(meta.clone());
                            self.latest_valid = Some(info.clone());
                            self.latest_meta = Some(meta);
                            self.pending_mounted = Some(info);
                            self.bg_waiting_manifest = None;
                            self.download = None;
                        }
                        vec![ack]
                    }
                    Err(err) => {
                        let _ = fs::remove_dir_all(&staging);
                        let staging_fmt = format_path_for(&staging);
                        if staging_fmt.exists() && !is_symlink(&staging_fmt) {
                            let _ = fs::remove_file(&staging_fmt);
                        }
                        self.download = None;
                        if !is_background {
                            self.state = GuestSyncState::Failed(err.clone());
                        }
                        vec![AdventureMsg::Abort {
                            target_mac: Some(self.expected_host_mac),
                            adventure_id,
                            revision,
                            reason: err.chars().take(128).collect(),
                        }]
                    }
                }
            }
            AdventureMsg::CommitRevision { adventure_id, revision, epoch, sha256 } => {
                if let Some(m) = &self.mounted {
                    if m.adventure_id != adventure_id {
                        return Vec::new();
                    }
                }
                if let Some(cur) = self.latest_copy() {
                    if cur.adventure_id == adventure_id && revision <= cur.revision {
                        return Vec::new();
                    }
                }
                if let Some(dl) = &self.download {
                    if dl.adventure_id == adventure_id
                        && dl.revision == revision
                        && dl.epoch == epoch
                        && dl.sha256 == sha256
                    {
                        return Vec::new();
                    }
                    if dl.adventure_id == adventure_id && dl.revision < revision {
                        self.download = None;
                    }
                }
                if self.mounted.is_none() {
                    self.state = GuestSyncState::WaitingManifest;
                } else {
                    self.bg_waiting_manifest = Some(now);
                }
                self.last_retry_at = Some(now);
                vec![self.make_hello()]
            }
            AdventureMsg::Abort { target_mac, reason, .. } => {
                if self.addressed_to_me(target_mac) {
                    self.download = None;
                    self.bg_waiting_manifest = None;
                    if self.mounted.is_none() {
                        self.state = GuestSyncState::Failed(reason);
                    }
                }
                Vec::new()
            }
            AdventureMsg::Rejected { target_mac, reason } => {
                if self.addressed_to_me(Some(target_mac)) {
                    self.download = None;
                    self.bg_waiting_manifest = None;
                    if self.mounted.is_none() {
                        self.state = GuestSyncState::Failed(reason);
                    }
                }
                Vec::new()
            }
            AdventureMsg::Hello { .. } | AdventureMsg::Request { .. } | AdventureMsg::Ack { .. } => Vec::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOST_MAC: Mac = [2, 0x5A, 0x4B, 0, 0, 1];
    const GUEST_A: Mac = [2, 0x5A, 0x4B, 0, 0, 2];
    const GUEST_B: Mac = [2, 0x5A, 0x4B, 0, 0, 3];

    fn temp_dir(label: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("albw_adv_test_{label}_{}_{}", std::process::id(), ID_COUNTER.fetch_add(1, Ordering::Relaxed)));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn seed_personal(root: &Path) -> BTreeMap<String, Vec<u8>> {
        let save_dir = root.join("savedata").join(SAVE_DIR_NAME);
        fs::create_dir_all(&save_dir).unwrap();
        let mut map = BTreeMap::new();
        for (i, name) in ["Save_0.bin", "Save_1.bin", "Save_2.bin", "SaveCommon.bin"].iter().enumerate() {
            let len = if *name == "SaveCommon.bin" { 512 } else { 5636 };
            let data: Vec<u8> = (0..len).map(|j| ((i * 37 + j) % 251) as u8).collect();
            fs::write(save_dir.join(name), &data).unwrap();
            map.insert((*name).to_owned(), data);
        }
        fs::write(save_dir.join(".azahar_migrated"), b"personal marker").unwrap();
        fs::write(format_path_for(&save_dir), default_format_bytes()).unwrap();
        map
    }

    fn pseudo_random_bytes(mut state: u64, len: usize) -> Vec<u8> {
        let mut out = Vec::with_capacity(len);
        for _ in 0..len {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            out.push((state & 0xFF) as u8);
        }
        out
    }

    fn hash_personal(user_root: &Path) -> BTreeMap<String, [u8; 32]> {
        let save_dir = user_root.join("savedata").join(SAVE_DIR_NAME);
        let mut out = BTreeMap::new();
        if let Ok(entries) = fs::read_dir(&save_dir) {
            for entry in entries.flatten() {
                if entry.path().is_file() {
                    let name = entry.file_name().to_string_lossy().into_owned();
                    let data = fs::read(entry.path()).unwrap();
                    out.insert(name, sha256_bytes(&data));
                }
            }
        }
        let fmt = format_path_for(&save_dir);
        if fmt.is_file() {
            out.insert(".format".to_owned(), sha256_bytes(&fs::read(fmt).unwrap()));
        }
        out
    }

    fn drive_transfer(
        sender: &mut AdventureHostSender,
        receiver: &mut AdventureGuestReceiver,
        guest_mac: Mac,
        is_lan: bool,
        now: Instant,
        start_sec: u64,
    ) -> GuestCopyInfo {
        let max_chunk = if is_lan { CHUNK_SIZE_LAN } else { CHUNK_SIZE_EOS };
        let mut host_out = sender.on_peer_admitted(guest_mac, is_lan);
        let mut step = start_sec;
        let limit = start_sec + 300;
        while step < limit {
            let at = now + Duration::from_secs(step);
            if host_out.is_empty() {
                host_out.extend(sender.poll(at));
            }
            let chunk_burst = host_out.iter().filter(|m| matches!(m, AdventureMsg::Chunk { .. })).count();
            assert!(chunk_burst <= TRANSFER_WINDOW);
            let mut next_host = Vec::new();
            for msg in host_out.drain(..) {
                if let AdventureMsg::Manifest { chunk_size, .. } = &msg {
                    assert_eq!(*chunk_size as usize, max_chunk);
                }
                if let AdventureMsg::Chunk { data, .. } = &msg {
                    assert!(data.len() <= max_chunk);
                }
                let wire = msg.encode_adv1().expect("encode ADV1");
                assert!(wire.len() <= MAX_ADV_FRAME_BYTES && wire.len() <= zakuro_core::room::LARGEST);
                let decoded = AdventureMsg::decode_adv1(&wire).expect("decode ADV1");
                for reply in receiver.on_msg(HOST_MAC, decoded, at) {
                    let rwire = reply.encode_adv1().expect("encode guest reply");
                    assert!(rwire.len() <= MAX_ADV_FRAME_BYTES);
                    let rdec = AdventureMsg::decode_adv1(&rwire).expect("decode guest reply");
                    next_host.extend(sender.on_msg(guest_mac, rdec, at));
                }
            }
            if let Some(info) = receiver.take_mounted() {
                return info;
            }
            host_out = next_host;
            step += 1;
        }
        panic!("transfer did not complete within step budget");
    }

    #[test]
    fn create_import_slots_rename_duplicate_delete_and_personal_untouched() {
        let user = temp_dir("crud");
        let personal = seed_personal(&user);
        let personal_before = hash_personal(&user);
        let personal_dir = user.join("savedata").join(SAVE_DIR_NAME);
        let store = AdventureStore::new(&user);

        let empty = store.create_empty("  Hyrule\u{202e} Run  ").unwrap();
        assert_eq!(empty.name, "Hyrule Run");
        assert!(empty.files.is_empty());

        let imported = store.import_from_personal("Slot Zero", &personal_dir, Some(0)).unwrap();
        assert_eq!(imported.files.len(), 4);
        assert!(imported.files.iter().any(|f| f.name == "Save_0.bin"));
        assert!(imported.files.iter().any(|f| f.name == "Save_1.bin"));
        assert!(imported.files.iter().any(|f| f.name == "Save_2.bin"));
        assert!(imported.files.iter().any(|f| f.name == "SaveCommon.bin"));
        assert!(!imported.files.iter().any(|f| f.name == ".azahar_migrated"));
        let imported_dir = store.savedata_dir(&imported.id);
        assert_eq!(fs::read(imported_dir.join("Save_0.bin")).unwrap(), personal["Save_0.bin"]);
        assert_eq!(fs::read(imported_dir.join("Save_1.bin")).unwrap(), empty_albw_slot_bytes());
        assert_eq!(fs::read(imported_dir.join("Save_2.bin")).unwrap(), empty_albw_slot_bytes());
        assert_ne!(fs::read(imported_dir.join("Save_1.bin")).unwrap(), personal["Save_1.bin"]);
        assert_ne!(fs::read(imported_dir.join("Save_2.bin")).unwrap(), personal["Save_2.bin"]);

        let imported_all = store.import_from_personal("All Slots", &personal_dir, None).unwrap();
        assert_eq!(imported_all.files.len(), 4);
        let imported_all_dir = store.savedata_dir(&imported_all.id);
        assert_eq!(fs::read(imported_all_dir.join("Save_1.bin")).unwrap(), personal["Save_1.bin"]);
        assert_eq!(fs::read(imported_all_dir.join("Save_2.bin")).unwrap(), personal["Save_2.bin"]);

        let renamed = store.rename(&imported.id, "Renamed Run").unwrap();
        assert_eq!(renamed.name, "Renamed Run");
        let dup = store.duplicate(&imported.id, "Duplicated").unwrap();
        assert_ne!(dup.id, imported.id);
        assert_eq!(store.list().len(), 4);

        store.delete(&empty.id).unwrap();
        assert_eq!(store.list().len(), 3);

        assert_eq!(hash_personal(&user), personal_before);
        let _ = fs::remove_dir_all(&user);
    }

    #[test]
    fn validators_reject_traversal_ads_azahar_marker_and_lz4_bomb() {
        for bad in ["../Save_0.bin", "a/Save_0.bin", "a\\Save_0.bin", ".azahar_migrated", "Save_0.bin:stream", "Save_3.bin", "settings.toml", "CON", "Save_0.bin.", "save_0.bin", "Save_0.bin\0"] {
            assert!(!validate_save_filename(bad), "should reject {bad}");
        }
        assert!(validate_save_filename("Save_0.bin"));
        assert!(validate_save_filename("SaveCommon.bin"));
        assert!(!validate_adventure_id("../evil"));
        assert!(!validate_adventure_id("Upper"));
        assert!(!validate_adventure_id(""));
        assert!(validate_adventure_id("adv_1-ok"));

        let staging = temp_dir("bomb_stage");
        let final_dir = temp_dir("bomb_final").join("out");

        let mut bomb = Vec::new();
        bomb.extend_from_slice(&((MAX_BUNDLE_UNCOMPRESSED as u32) + 1).to_le_bytes());
        bomb.extend_from_slice(&[0u8; 16]);
        assert!(AdventureStore::verify_and_extract_bundle(&bomb, [0; 32], 64, &[], &staging, &final_dir, None).is_err());
        assert!(AdventureStore::verify_and_extract_bundle(&bomb, [0; 32], (MAX_BUNDLE_UNCOMPRESSED as u32) + 1, &[], &staging, &final_dir, None).is_err());
        assert!(AdventureStore::verify_and_extract_bundle(&vec![0u8; MAX_BUNDLE_COMPRESSED + 1], [0; 32], 64, &[], &staging, &final_dir, None).is_err());
        assert!(!final_dir.exists());

        for bad_name in ["../evil.bin", "sub/Save_0.bin", "Save_0.bin:ads", ".azahar_migrated", "settings.toml", "unknown.bin"] {
            let evil_files = vec![(bad_name.to_owned(), vec![1u8; 32])];
            let metas = build_file_metas(&evil_files);
            let payload = BundlePayload {
                format_version: FORMAT_VERSION,
                program_id: PROGRAM_ID,
                adventure_id: "adv-evil".into(),
                name: "Evil".into(),
                revision: 1,
                format_bytes: None,
                files: evil_files,
            };
            let raw = postcard::to_allocvec(&payload).unwrap();
            let sha = sha256_bytes(&raw);
            let comp = host_archive::lz4_compress(&raw);
            assert!(
                AdventureStore::verify_and_extract_bundle(&comp, sha, raw.len() as u32, &metas, &staging, &final_dir, None).is_err(),
                "bundle with {bad_name} must be rejected"
            );
            assert!(!final_dir.exists());
        }

        let oversized_files = vec![("Save_0.bin".to_owned(), vec![0xAA; MAX_SINGLE_FILE + 1])];
        assert!(pack_payload("adv-big", "Big", 1, oversized_files.clone(), None).is_err());
        let metas = build_file_metas(&oversized_files);
        let payload = BundlePayload {
            format_version: FORMAT_VERSION,
            program_id: PROGRAM_ID,
            adventure_id: "adv-big".into(),
            name: "Big".into(),
            revision: 1,
            format_bytes: None,
            files: oversized_files,
        };
        let raw = postcard::to_allocvec(&payload).unwrap();
        let sha = sha256_bytes(&raw);
        let comp = host_archive::lz4_compress(&raw);
        assert!(AdventureStore::verify_and_extract_bundle(&comp, sha, raw.len() as u32, &metas, &staging, &final_dir, None).is_err());

        let bad_msg = AdventureMsg::Request {
            target_mac: HOST_MAC,
            adventure_id: "../escape".into(),
            revision: 1,
            epoch: 1,
            resume_from_idx: 0,
        };
        assert!(!bad_msg.sane());
        assert!(bad_msg.encode_adv1().is_none());
        let ok_wire = AdventureMsg::Rejected { target_mac: GUEST_A, reason: "no".into() }.encode_adv1().unwrap();
        let mut with_tail = ok_wire.clone();
        with_tail.push(0x99);
        assert!(AdventureMsg::decode_adv1(&with_tail).is_none());

        let _ = fs::remove_dir_all(&staging);
        let _ = fs::remove_dir_all(final_dir.parent().unwrap());
    }

    #[test]
    fn backup_rotation_and_recovery_restore_corrupted_active_save() {
        let user = temp_dir("recovery");
        let personal_dir = user.join("savedata").join(SAVE_DIR_NAME);
        seed_personal(&user);
        let personal_before = hash_personal(&user);
        let store = AdventureStore::new(&user);
        let meta = store.import_from_personal("Backup Test", &personal_dir, Some(0)).unwrap();
        let active_dir = store.savedata_dir(&meta.id);

        for i in 1..=7u8 {
            let updated: Vec<u8> = vec![i; 5636];
            fs::write(active_dir.join("Save_0.bin"), &updated).unwrap();
            store.commit_revision(&meta.id, &active_dir, "s1").unwrap();
        }
        let backup_count = fs::read_dir(store.backups_dir(&meta.id)).unwrap().count();
        assert_eq!(backup_count, MAX_BACKUPS);

        let broken_backup = store.backups_dir(&meta.id).join("rev-000099-deadbeef");
        fs::create_dir_all(broken_backup.join(SAVE_DIR_NAME)).unwrap();
        fs::write(broken_backup.join("manifest.json"), b"{truncated").unwrap();

        let leftover_staging = store.adventure_dir(&meta.id).join("staging").join(SAVE_DIR_NAME);
        fs::create_dir_all(&leftover_staging).unwrap();
        fs::write(leftover_staging.join("Save_0.bin"), b"partial").unwrap();
        let leftover_swap = store.adventure_dir(&meta.id).join("savedata").join(".swap-old-999-1");
        fs::create_dir_all(&leftover_swap).unwrap();

        fs::write(active_dir.join("Save_0.bin"), b"corrupt!").unwrap();
        fs::write(active_dir.join("Save_0.bin.tmp.123.1"), b"orphan").unwrap();
        store.cleanup_orphaned_temps();
        assert!(!active_dir.join("Save_0.bin.tmp.123.1").exists());
        assert!(!store.adventure_dir(&meta.id).join("staging").exists());
        assert!(!leftover_swap.exists());

        let restored_rev = store.recover_adventure(&meta.id).unwrap();
        assert_eq!(restored_rev, Some(8));
        assert_eq!(fs::read(active_dir.join("Save_0.bin")).unwrap(), vec![7u8; 5636]);

        fs::write(active_dir.join("Save_0.bin"), vec![0xCC; 5636]).unwrap();
        let explicit = store.restore_latest_backup(&meta.id).unwrap();
        assert_eq!(explicit.revision, 8);
        assert_eq!(fs::read(active_dir.join("Save_0.bin")).unwrap(), vec![7u8; 5636]);
        assert_eq!(hash_personal(&user), personal_before);
        let _ = fs::remove_dir_all(&user);
    }

    #[test]
    fn solo_export_and_copy_to_personal_protect_existing_slots() {
        let host_user = temp_dir("solo_host");
        let guest_user = temp_dir("solo_guest");
        seed_personal(&host_user);
        seed_personal(&guest_user);
        let host_personal_before = hash_personal(&host_user);
        let guest_personal_before = hash_personal(&guest_user);
        let host_store = AdventureStore::new(&host_user);
        let guest_store = AdventureStore::new(&guest_user);
        let adv = host_store.import_from_personal("Co-op", &host_user.join("savedata").join(SAVE_DIR_NAME), Some(0)).unwrap();
        let host_adv_before = sha256_bytes(&fs::read(host_store.savedata_dir(&adv.id).join("Save_0.bin")).unwrap());

        let export = guest_store.export_solo_copy(&host_store.savedata_dir(&adv.id), "My Solo Continuation", Some(&adv.id)).unwrap();
        assert!(export.solo_only);
        assert!(guest_store.list().is_empty());
        assert_eq!(guest_store.list_solo_exports().len(), 1);
        let export_save = guest_store.solo_export_savedata_dir(&export.id).join("Save_0.bin");
        fs::write(&export_save, vec![0xEE; 5636]).unwrap();
        assert_eq!(sha256_bytes(&fs::read(host_store.savedata_dir(&adv.id).join("Save_0.bin")).unwrap()), host_adv_before);
        assert_eq!(hash_personal(&host_user), host_personal_before);
        assert_eq!(hash_personal(&guest_user), guest_personal_before);

        let guest_personal = guest_user.join("savedata").join(SAVE_DIR_NAME);
        assert!(guest_store.copy_slot_to_personal(&guest_store.solo_export_savedata_dir(&export.id), &guest_personal, 0, false).is_err());
        assert_eq!(hash_personal(&guest_user), guest_personal_before);
        guest_store.copy_slot_to_personal(&guest_store.solo_export_savedata_dir(&export.id), &guest_personal, 0, true).unwrap();
        assert_eq!(fs::read(guest_personal.join("Save_0.bin")).unwrap(), vec![0xEE; 5636]);

        let fresh_personal = guest_user.join("fresh_personal").join(SAVE_DIR_NAME);
        guest_store.copy_slot_to_personal(&guest_store.solo_export_savedata_dir(&export.id), &fresh_personal, 0, false).unwrap();
        assert_eq!(fs::read(fresh_personal.join("Save_0.bin")).unwrap(), vec![0xEE; 5636]);
        assert_eq!(fs::read(fresh_personal.join("Save_1.bin")).unwrap(), empty_albw_slot_bytes());
        assert_eq!(fs::read(fresh_personal.join("Save_2.bin")).unwrap(), empty_albw_slot_bytes());
        assert!(fresh_personal.join("SaveCommon.bin").is_file());
        assert_eq!(fs::read(format_path_for(&fresh_personal)).unwrap(), default_format_bytes());

        let _ = fs::remove_dir_all(&host_user);
        let _ = fs::remove_dir_all(&guest_user);
    }

    #[test]
    fn transfer_handles_late_join_duplicates_out_of_order_disconnect_and_spoof() {
        let host_user = temp_dir("xfer_host");
        let guest_user = temp_dir("xfer_guest");
        let personal_dir = host_user.join("savedata").join(SAVE_DIR_NAME);
        fs::create_dir_all(&personal_dir).unwrap();
        let big = pseudo_random_bytes(0xA1B2_C3D4_E5F6_0718, 24_000);
        fs::write(personal_dir.join("Save_0.bin"), &big).unwrap();
        fs::write(format_path_for(&personal_dir), default_format_bytes()).unwrap();
        let host_personal_before = hash_personal(&host_user);

        let host_store = AdventureStore::new(&host_user);
        let guest_store = AdventureStore::new(&guest_user);
        let meta = host_store.import_from_personal("Big Transfer", &personal_dir, Some(0)).unwrap();
        let bundle = host_store.package_adventure(&meta.id).unwrap();
        assert!(bundle.compressed.len() > CHUNK_SIZE_EOS * 2);

        let now = Instant::now();
        let mut sender = AdventureHostSender::new(bundle.clone(), false);
        let mut receiver = AdventureGuestReceiver::new(HOST_MAC, "sess-a".into(), guest_store.clone());
        receiver.set_self_mac(GUEST_A);

        let manifest_a = sender.on_peer_admitted(GUEST_A, false)[0].clone();
        assert!(matches!(manifest_a, AdventureMsg::Manifest { chunk_size, .. } if chunk_size as usize == CHUNK_SIZE_EOS));
        assert!(receiver.on_msg(GUEST_B, manifest_a.clone(), now).is_empty());
        assert!(receiver.on_msg(GUEST_B, AdventureMsg::CommitRevision { adventure_id: meta.id.clone(), revision: 9, epoch: 9, sha256: [0x55; 32] }, now).is_empty());
        assert!(receiver.on_msg(GUEST_B, AdventureMsg::Abort { target_mac: Some(GUEST_A), adventure_id: meta.id.clone(), revision: 1, reason: "spoof".into() }, now).is_empty());
        assert_eq!(receiver.spoofed_count, 3);

        let guest_push_manifest = sender.on_msg(GUEST_A, manifest_a.clone(), now);
        assert!(matches!(guest_push_manifest.first(), Some(AdventureMsg::Rejected { .. })));
        let guest_push_chunk = sender.on_msg(
            GUEST_A,
            AdventureMsg::Chunk { target_mac: HOST_MAC, adventure_id: meta.id.clone(), revision: 1, epoch: 1, chunk_idx: 0, chunk_count: 1, data: vec![1, 2, 3] },
            now,
        );
        assert!(matches!(guest_push_chunk.first(), Some(AdventureMsg::Rejected { .. })));
        let guest_push_commit = sender.on_msg(
            GUEST_A,
            AdventureMsg::CommitRevision { adventure_id: meta.id.clone(), revision: 99, epoch: 99, sha256: [0xAA; 32] },
            now,
        );
        assert!(matches!(guest_push_commit.first(), Some(AdventureMsg::Rejected { .. })));
        assert_eq!(sender.rejected_guest_pushes, 3);

        let mut reqs = receiver.on_msg(HOST_MAC, manifest_a, now);
        assert_eq!(reqs.len(), 1);
        let first_chunks = sender.on_msg(GUEST_A, reqs.remove(0), now);
        assert!(first_chunks.len() <= TRANSFER_WINDOW);

        let encoded = first_chunks[0].encode_adv1().unwrap();
        assert!(encoded.len() <= MAX_ADV_FRAME_BYTES && encoded.len() <= zakuro_core::room::LARGEST);
        assert_eq!(AdventureMsg::decode_adv1(&encoded).unwrap(), first_chunks[0]);

        assert!(receiver.on_msg(GUEST_B, first_chunks[0].clone(), now).is_empty());
        assert_eq!(receiver.spoofed_count, 4);

        if first_chunks.len() >= 2 {
            let _ = receiver.on_msg(HOST_MAC, first_chunks[1].clone(), now);
            let _ = receiver.on_msg(HOST_MAC, first_chunks[1].clone(), now);
        }
        let ack = receiver.on_msg(HOST_MAC, first_chunks[0].clone(), now);
        assert!(!ack.is_empty());

        sender.on_peer_disconnected(GUEST_A);
        let mut resumes = receiver.on_reconnect(now + Duration::from_secs(1));
        sender.on_peer_admitted(GUEST_A, false);
        let mut host_out = sender.on_msg(GUEST_A, resumes.remove(0), now + Duration::from_secs(1));
        let mut step = 2u64;
        while receiver.mounted_dir().is_none() && step < 200 {
            let at = now + Duration::from_secs(step);
            if host_out.is_empty() {
                host_out.extend(sender.poll(at));
            }
            let mut next_host = Vec::new();
            for msg in host_out.drain(..) {
                for reply in receiver.on_msg(HOST_MAC, msg, at) {
                    next_host.extend(sender.on_msg(GUEST_A, reply, at));
                }
            }
            host_out = next_host;
            step += 1;
        }
        let mounted = receiver.take_mounted().expect("guest mounted save");
        assert_eq!(mounted.revision, meta.revision);
        assert_eq!(fs::read(mounted.savedata_dir.join("Save_0.bin")).unwrap(), big);

        let conflicting_v1_a = AdventureMsg::Manifest {
            target_mac: Some(GUEST_A),
            adventure_id: meta.id.clone(),
            name: meta.name.clone(),
            revision: 1,
            epoch: 9,
            uncompressed_len: bundle.uncompressed_len,
            compressed_len: bundle.compressed.len() as u32,
            sha256: [0x22; 32],
            chunk_size: CHUNK_SIZE_EOS as u16,
            chunk_count: bundle.compressed.len().div_ceil(CHUNK_SIZE_EOS) as u16,
            files: meta.files.clone(),
        };
        assert!(receiver.on_msg(HOST_MAC, conflicting_v1_a, now + Duration::from_secs(200)).is_empty());
        assert_eq!(receiver.mounted_meta().unwrap().sha256, bundle.sha256);

        let mut updated_save = big.clone();
        updated_save[0] ^= 0x55;
        let active_host = host_store.savedata_dir(&meta.id);
        fs::write(active_host.join("Save_0.bin"), &updated_save).unwrap();
        let (meta_v2, bundle_v2) = host_store.commit_revision(&meta.id, &active_host, "s-host").unwrap();
        assert_eq!(meta_v2.revision, 2);
        let commit_msgs = sender.set_bundle(bundle_v2);
        assert!(matches!(commit_msgs.first(), Some(AdventureMsg::CommitRevision { revision: 2, .. })));

        let mut late_guest = AdventureGuestReceiver::new(HOST_MAC, "sess-b".into(), guest_store.clone());
        late_guest.set_self_mac(GUEST_B);
        let mounted_b = drive_transfer(&mut sender, &mut late_guest, GUEST_B, true, now, 210);
        assert_eq!(mounted_b.revision, 2);
        assert_eq!(fs::read(mounted_b.savedata_dir.join("Save_0.bin")).unwrap(), updated_save);

        let stale_v1_b = AdventureMsg::Manifest {
            target_mac: Some(GUEST_B),
            adventure_id: meta.id.clone(),
            name: meta.name.clone(),
            revision: 1,
            epoch: 9,
            uncompressed_len: bundle.uncompressed_len,
            compressed_len: bundle.compressed.len() as u32,
            sha256: bundle.sha256,
            chunk_size: CHUNK_SIZE_LAN as u16,
            chunk_count: bundle.compressed.len().div_ceil(CHUNK_SIZE_LAN) as u16,
            files: meta.files.clone(),
        };
        assert!(late_guest.on_msg(HOST_MAC, stale_v1_b, now + Duration::from_secs(520)).is_empty());
        assert_eq!(late_guest.mounted_meta().unwrap().revision, 2);
        assert_eq!(hash_personal(&host_user), host_personal_before);

        let _ = fs::remove_dir_all(&host_user);
        let _ = fs::remove_dir_all(&guest_user);
    }

    #[test]
    fn guest_no_save_and_advanced_personal_save_mount_host_untouched() {
        let host_user = temp_dir("mount_host");
        let guest_empty_user = temp_dir("mount_guest_empty");
        let guest_adv_user = temp_dir("mount_guest_adv");
        seed_personal(&host_user);
        let host_personal_before = hash_personal(&host_user);

        let adv_save_dir = guest_adv_user.join("savedata").join(SAVE_DIR_NAME);
        fs::create_dir_all(&adv_save_dir).unwrap();
        for name in ALLOWED_FILES {
            let len = if name == "SaveCommon.bin" { 512 } else { 5636 };
            fs::write(adv_save_dir.join(name), vec![0xF7; len]).unwrap();
        }
        fs::write(adv_save_dir.join(".azahar_migrated"), b"guest-personal").unwrap();
        fs::write(format_path_for(&adv_save_dir), default_format_bytes()).unwrap();
        let guest_adv_before = hash_personal(&guest_adv_user);

        let host_store = AdventureStore::new(&host_user);
        let meta = host_store.import_from_personal("Early Host", &host_user.join("savedata").join(SAVE_DIR_NAME), Some(0)).unwrap();
        let expected_host_save = fs::read(host_store.savedata_dir(&meta.id).join("Save_0.bin")).unwrap();
        let bundle = host_store.package_adventure(&meta.id).unwrap();

        let now = Instant::now();
        let mut sender = AdventureHostSender::new(bundle, false);

        let mut recv_empty = AdventureGuestReceiver::new(HOST_MAC, "sess-empty".into(), AdventureStore::new(&guest_empty_user));
        recv_empty.set_self_mac(GUEST_A);
        let mounted_empty = drive_transfer(&mut sender, &mut recv_empty, GUEST_A, false, now, 0);
        assert_eq!(fs::read(mounted_empty.savedata_dir.join("Save_0.bin")).unwrap(), expected_host_save);
        assert!(!guest_empty_user.join("savedata").exists());

        let mut recv_adv = AdventureGuestReceiver::new(HOST_MAC, "sess-adv".into(), AdventureStore::new(&guest_adv_user));
        recv_adv.set_self_mac(GUEST_B);
        let mounted_adv = drive_transfer(&mut sender, &mut recv_adv, GUEST_B, true, now, 50);
        assert_eq!(fs::read(mounted_adv.savedata_dir.join("Save_0.bin")).unwrap(), expected_host_save);
        assert_ne!(fs::read(adv_save_dir.join("Save_0.bin")).unwrap(), expected_host_save);
        assert_eq!(hash_personal(&guest_adv_user), guest_adv_before);
        assert_eq!(hash_personal(&host_user), host_personal_before);

        let _ = fs::remove_dir_all(&host_user);
        let _ = fs::remove_dir_all(&guest_empty_user);
        let _ = fs::remove_dir_all(&guest_adv_user);
    }

    #[test]
    fn reconnect_after_host_progression_updates_guest_cleanly() {
        let host_user = temp_dir("reconn_host");
        let guest_user = temp_dir("reconn_guest");
        seed_personal(&host_user);
        seed_personal(&guest_user);
        let host_personal_before = hash_personal(&host_user);
        let guest_personal_before = hash_personal(&guest_user);

        let host_store = AdventureStore::new(&host_user);
        let guest_store = AdventureStore::new(&guest_user);
        let meta = host_store.import_from_personal("Reconnect Run", &host_user.join("savedata").join(SAVE_DIR_NAME), Some(0)).unwrap();
        let active_dir = host_store.savedata_dir(&meta.id);
        let v1_big = pseudo_random_bytes(0x1122_3344_5566_7788, 24_000);
        fs::write(active_dir.join("Save_0.bin"), &v1_big).unwrap();
        let (_m2, b2) = host_store.commit_revision(&meta.id, &active_dir, "s1").unwrap();
        assert!(b2.compressed.len() > CHUNK_SIZE_EOS * 2);

        let now = Instant::now();
        let mut sender = AdventureHostSender::new(b2, false);
        let mut receiver = AdventureGuestReceiver::new(HOST_MAC, "sess-reconn".into(), guest_store);
        receiver.set_self_mac(GUEST_A);

        let m_out = sender.on_peer_admitted(GUEST_A, false);
        let req = receiver.on_msg(HOST_MAC, m_out[0].clone(), now);
        let chunks = sender.on_msg(GUEST_A, req[0].clone(), now);
        let _ = receiver.on_msg(HOST_MAC, chunks[0].clone(), now);
        assert!(receiver.mounted_dir().is_none());

        sender.on_peer_disconnected(GUEST_A);
        let v3_big = pseudo_random_bytes(0x99AA_BBCC_DDEE_FF01, 24_000);
        fs::write(active_dir.join("Save_0.bin"), &v3_big).unwrap();
        let (m3, b3) = host_store.commit_revision(&meta.id, &active_dir, "s1").unwrap();
        assert_eq!(m3.revision, 3);
        let _ = sender.set_bundle(b3);

        let _ = sender.on_peer_admitted(GUEST_A, false);
        let mut host_out = Vec::new();
        for msg in receiver.on_reconnect(now + Duration::from_secs(2)) {
            host_out.extend(sender.on_msg(GUEST_A, msg, now + Duration::from_secs(2)));
        }
        let mut step = 3u64;
        while receiver.mounted_dir().is_none() && step < 250 {
            let at = now + Duration::from_secs(step);
            if host_out.is_empty() {
                host_out.extend(sender.poll(at));
            }
            let mut next = Vec::new();
            for msg in host_out.drain(..) {
                for reply in receiver.on_msg(HOST_MAC, msg, at) {
                    next.extend(sender.on_msg(GUEST_A, reply, at));
                }
            }
            host_out = next;
            step += 1;
        }
        let mounted_v3 = receiver.take_mounted().expect("mounted v3 after mid-transfer disconnect");
        assert_eq!(mounted_v3.revision, 3);
        assert_eq!(fs::read(mounted_v3.savedata_dir.join("Save_0.bin")).unwrap(), v3_big);

        sender.on_peer_disconnected(GUEST_A);
        let v4_save: Vec<u8> = vec![0x44; 5636];
        fs::write(active_dir.join("Save_0.bin"), &v4_save).unwrap();
        let (m4, b4) = host_store.commit_revision(&meta.id, &active_dir, "s1").unwrap();
        assert_eq!(m4.revision, 4);
        let _ = sender.set_bundle(b4);

        let _ = sender.on_peer_admitted(GUEST_A, false);
        let mut host_out = Vec::new();
        for msg in receiver.on_reconnect(now + Duration::from_secs(260)) {
            host_out.extend(sender.on_msg(GUEST_A, msg, now + Duration::from_secs(260)));
        }
        let mut step = 261u64;
        let cached_v4 = loop {
            assert!(step < 400, "reconnect upgrade to v4 timed out");
            let at = now + Duration::from_secs(step);
            if host_out.is_empty() {
                host_out.extend(sender.poll(at));
            }
            let mut next = Vec::new();
            for msg in host_out.drain(..) {
                for reply in receiver.on_msg(HOST_MAC, msg, at) {
                    next.extend(sender.on_msg(GUEST_A, reply, at));
                }
            }
            assert!(receiver.take_mounted().is_none(), "background revision must not trigger game restart");
            if let Some(info) = receiver.take_cached_update() {
                break info;
            }
            host_out = next;
            step += 1;
        };
        assert_eq!(cached_v4.revision, 4);
        assert_ne!(cached_v4.savedata_dir, mounted_v3.savedata_dir);
        assert_eq!(receiver.mounted_dir(), Some(mounted_v3.savedata_dir.as_path()));
        assert_eq!(fs::read(mounted_v3.savedata_dir.join("Save_0.bin")).unwrap(), v3_big);
        assert_eq!(fs::read(cached_v4.savedata_dir.join("Save_0.bin")).unwrap(), v4_save);
        let gs_check = AdventureStore::new(&guest_user);
        let latest = gs_check.last_valid_guest_copy_for(&meta.id).unwrap();
        assert_eq!(latest.revision, 4);
        assert_eq!(fs::read(latest.savedata_dir.join("Save_0.bin")).unwrap(), v4_save);

        let mut rejoin_recv = AdventureGuestReceiver::new(HOST_MAC, "sess-reconn-2".into(), gs_check);
        rejoin_recv.set_self_mac(GUEST_A);
        let rejoined_v4 = drive_transfer(&mut sender, &mut rejoin_recv, GUEST_A, false, now, 410);
        assert_eq!(rejoined_v4.revision, 4);
        assert_eq!(fs::read(rejoined_v4.savedata_dir.join("Save_0.bin")).unwrap(), v4_save);
        assert_eq!(hash_personal(&host_user), host_personal_before);
        assert_eq!(hash_personal(&guest_user), guest_personal_before);

        let _ = fs::remove_dir_all(&host_user);
        let _ = fs::remove_dir_all(&guest_user);
    }

    #[test]
    fn readonly_and_blocked_targets_fail_cleanly_without_corruption() {
        let user = temp_dir("readonly");
        let personal_dir = user.join("savedata").join(SAVE_DIR_NAME);
        seed_personal(&user);
        let personal_before = hash_personal(&user);
        let store = AdventureStore::new(&user);
        let meta = store.import_from_personal("Protected", &personal_dir, Some(0)).unwrap();
        let bundle = store.package_adventure(&meta.id).unwrap();
        let adv_save_before = sha256_bytes(&fs::read(store.savedata_dir(&meta.id).join("Save_0.bin")).unwrap());

        let blocker = user.join("blocked_parent");
        fs::write(&blocker, b"not a directory").unwrap();
        let bad_stage = blocker.join("staging").join(SAVE_DIR_NAME);
        let bad_final = blocker.join("final").join(SAVE_DIR_NAME);
        assert!(
            AdventureStore::verify_and_extract_bundle(
                &bundle.compressed,
                bundle.sha256,
                bundle.uncompressed_len,
                &meta.files,
                &bad_stage,
                &bad_final,
                None,
            )
            .is_err()
        );
        let blocked_store = AdventureStore::new(&blocker);
        assert!(blocked_store.export_solo_copy(&store.savedata_dir(&meta.id), "Fail", Some(&meta.id)).is_err());

        #[cfg(windows)]
        {
            let meta_file = store.meta_path(&meta.id);
            let mut perms = fs::metadata(&meta_file).unwrap().permissions();
            perms.set_readonly(true);
            fs::set_permissions(&meta_file, perms).unwrap();
            assert!(store.rename(&meta.id, "Should Fail").is_err());
            let mut perms = fs::metadata(&meta_file).unwrap().permissions();
            #[allow(clippy::permissions_set_readonly_false)]
            perms.set_readonly(false);
            fs::set_permissions(&meta_file, perms).unwrap();
            assert_eq!(store.load_meta(&meta.id).unwrap().name, "Protected");

            let personal_slot0 = personal_dir.join("Save_0.bin");
            let mut p = fs::metadata(&personal_slot0).unwrap().permissions();
            p.set_readonly(true);
            fs::set_permissions(&personal_slot0, p).unwrap();
            assert!(store.copy_slot_to_personal(&store.savedata_dir(&meta.id), &personal_dir, 0, true).is_err());
            let mut p = fs::metadata(&personal_slot0).unwrap().permissions();
            #[allow(clippy::permissions_set_readonly_false)]
            p.set_readonly(false);
            fs::set_permissions(&personal_slot0, p).unwrap();
        }

        assert_eq!(sha256_bytes(&fs::read(store.savedata_dir(&meta.id).join("Save_0.bin")).unwrap()), adv_save_before);
        assert_eq!(hash_personal(&user), personal_before);
        let _ = fs::remove_dir_all(&user);
    }

    #[test]
    fn save_commit_pipeline_preserves_rupees_keys_and_maiamai_bytes() {
        let host_user = temp_dir("progress_host");
        let guest_user = temp_dir("progress_guest");
        seed_personal(&host_user);
        seed_personal(&guest_user);
        let host_personal_before = hash_personal(&host_user);
        let guest_personal_before = hash_personal(&guest_user);

        let host_store = AdventureStore::new(&host_user);
        let guest_store = AdventureStore::new(&guest_user);
        let meta = host_store.import_from_personal("Resources Run", &host_user.join("savedata").join(SAVE_DIR_NAME), Some(0)).unwrap();
        let active_dir = host_store.savedata_dir(&meta.id);

        let mut save_v2 = vec![0u8; 5636];
        save_v2[0x10..0x14].copy_from_slice(&1234u32.to_le_bytes());
        save_v2[0x80..0x90].copy_from_slice(&[1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16]);
        save_v2[0x200..0x20E].copy_from_slice(&[0xFF; 14]);
        let mut common_v2 = vec![0x3C; 512];
        common_v2[0..4].copy_from_slice(b"ALBW");
        fs::write(active_dir.join("Save_0.bin"), &save_v2).unwrap();
        fs::write(active_dir.join("SaveCommon.bin"), &common_v2).unwrap();

        let worker = SaveCommitWorker::spawn(host_store.clone());
        assert!(worker.submit(meta.id.clone(), active_dir.clone(), "sess-live".into()));
        let deadline = Instant::now() + Duration::from_secs(5);
        let (m2, _b2) = loop {
            if let Some(res) = worker.poll() {
                break res.unwrap();
            }
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(5));
        };
        assert_eq!(m2.revision, 2);

        let mut save_v3 = save_v2.clone();
        save_v3[0x10..0x14].copy_from_slice(&4999u32.to_le_bytes());
        save_v3[0x80] = 9;
        save_v3[0x200] = 0x7F;
        fs::write(active_dir.join("Save_0.bin"), &save_v3).unwrap();
        assert!(worker.submit(meta.id.clone(), active_dir.clone(), "sess-live".into()));
        let deadline = Instant::now() + Duration::from_secs(5);
        let (m3, b3) = loop {
            if let Some(res) = worker.poll() {
                break res.unwrap();
            }
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(5));
        };
        assert_eq!(m3.revision, 3);

        let now = Instant::now();
        let mut sender = AdventureHostSender::new(b3, true);
        let mut receiver = AdventureGuestReceiver::new(HOST_MAC, "sess-res".into(), guest_store);
        receiver.set_self_mac(GUEST_A);
        let mounted = drive_transfer(&mut sender, &mut receiver, GUEST_A, true, now, 0);
        assert_eq!(fs::read(mounted.savedata_dir.join("Save_0.bin")).unwrap(), save_v3);
        assert_eq!(fs::read(mounted.savedata_dir.join("SaveCommon.bin")).unwrap(), common_v2);

        fs::write(active_dir.join("Save_0.bin"), b"truncated").unwrap();
        assert_eq!(host_store.recover_adventure(&meta.id).unwrap(), Some(3));
        assert_eq!(fs::read(active_dir.join("Save_0.bin")).unwrap(), save_v3);
        assert_eq!(fs::read(active_dir.join("SaveCommon.bin")).unwrap(), common_v2);
        assert_eq!(hash_personal(&host_user), host_personal_before);
        assert_eq!(hash_personal(&guest_user), guest_personal_before);

        let _ = fs::remove_dir_all(&host_user);
        let _ = fs::remove_dir_all(&guest_user);
    }

    #[test]
    fn brutal_host_exit_preserves_guest_copy_without_host_promotion() {
        let host_user = temp_dir("brutal_host");
        let guest_user = temp_dir("brutal_guest");
        seed_personal(&host_user);
        seed_personal(&guest_user);
        let guest_personal_before = hash_personal(&guest_user);

        let host_store = AdventureStore::new(&host_user);
        let guest_store = AdventureStore::new(&guest_user);
        let meta = host_store.import_from_personal("Host Adventure", &host_user.join("savedata").join(SAVE_DIR_NAME), Some(0)).unwrap();
        let expected_save = fs::read(host_store.savedata_dir(&meta.id).join("Save_0.bin")).unwrap();
        let bundle = host_store.package_adventure(&meta.id).unwrap();

        let now = Instant::now();
        let mut sender = AdventureHostSender::new(bundle, false);
        let mut receiver = AdventureGuestReceiver::new(HOST_MAC, "sess-brutal".into(), guest_store.clone());
        receiver.set_self_mac(GUEST_A);
        let mounted = drive_transfer(&mut sender, &mut receiver, GUEST_A, false, now, 0);
        drop(sender);
        drop(receiver);

        guest_store.cleanup_stale_sessions(None, Duration::ZERO);
        let last_valid = guest_store.last_valid_guest_copy().expect("last_valid_guest_copy retained");
        assert_eq!(last_valid.session_id, mounted.session_id);
        assert_eq!(fs::read(last_valid.savedata_dir.join("Save_0.bin")).unwrap(), expected_save);
        assert!(guest_store.list().is_empty());

        let solo = guest_store.export_solo_copy(&last_valid.savedata_dir, "Continued Solo", Some(&last_valid.adventure_id)).unwrap();
        assert!(solo.solo_only);
        assert_eq!(fs::read(guest_store.solo_export_savedata_dir(&solo.id).join("Save_0.bin")).unwrap(), expected_save);
        assert_eq!(hash_personal(&guest_user), guest_personal_before);

        let _ = fs::remove_dir_all(&host_user);
        let _ = fs::remove_dir_all(&guest_user);
    }

    #[test]
    fn settings_and_personal_files_never_packaged_or_overwritten() {
        let host_user = temp_dir("settings_host");
        let guest_user = temp_dir("settings_guest");
        seed_personal(&host_user);
        seed_personal(&guest_user);
        let host_settings = host_user.join("settings.toml");
        let guest_settings = guest_user.join("settings.toml");
        fs::write(&host_settings, b"tunic = 'blue'\nkey_a = 'Z'\n").unwrap();
        fs::write(&guest_settings, b"tunic = 'red'\nkey_a = 'Space'\n").unwrap();
        let host_settings_sha = sha256_bytes(&fs::read(&host_settings).unwrap());
        let guest_settings_sha = sha256_bytes(&fs::read(&guest_settings).unwrap());
        let host_personal_before = hash_personal(&host_user);
        let guest_personal_before = hash_personal(&guest_user);

        let host_store = AdventureStore::new(&host_user);
        let guest_store = AdventureStore::new(&guest_user);
        let meta = host_store.import_from_personal("Settings Safe", &host_user.join("savedata").join(SAVE_DIR_NAME), None).unwrap();
        let bundle = host_store.package_adventure(&meta.id).unwrap();
        assert!(bundle.meta.files.iter().all(|f| validate_save_filename(&f.name)));
        let raw = host_archive::lz4_decompress_bounded(&bundle.compressed, MAX_BUNDLE_UNCOMPRESSED).unwrap();
        let decoded: BundlePayload = postcard::from_bytes(&raw).unwrap();
        assert!(decoded.files.iter().all(|(n, _)| n != "settings.toml" && n != ".azahar_migrated"));

        let now = Instant::now();
        let mut sender = AdventureHostSender::new(bundle, true);
        let mut receiver = AdventureGuestReceiver::new(HOST_MAC, "sess-settings".into(), guest_store.clone());
        receiver.set_self_mac(GUEST_A);
        let mounted = drive_transfer(&mut sender, &mut receiver, GUEST_A, true, now, 0);
        let _ = guest_store.export_solo_copy(&mounted.savedata_dir, "Solo Settings", Some(&mounted.adventure_id)).unwrap();
        let _ = host_store.restore_latest_backup(&meta.id).unwrap();

        assert_eq!(sha256_bytes(&fs::read(&host_settings).unwrap()), host_settings_sha);
        assert_eq!(sha256_bytes(&fs::read(&guest_settings).unwrap()), guest_settings_sha);
        assert_eq!(hash_personal(&host_user), host_personal_before);
        assert_eq!(hash_personal(&guest_user), guest_personal_before);

        let _ = fs::remove_dir_all(&host_user);
        let _ = fs::remove_dir_all(&guest_user);
    }

    #[test]
    fn two_friend_groups_and_solo_copy_have_zero_contamination() {
        let host_user = temp_dir("groups_host");
        let guest_user = temp_dir("groups_guest");
        seed_personal(&host_user);
        seed_personal(&guest_user);
        let host_personal_before = hash_personal(&host_user);
        let guest_personal_before = hash_personal(&guest_user);

        let host_store = AdventureStore::new(&host_user);
        let guest_store = AdventureStore::new(&guest_user);
        let adv_a = host_store.create_empty("Group A").unwrap();
        let adv_b = host_store.create_empty("Group B").unwrap();

        let save_a1 = vec![0x1A; 5636];
        let common_a1 = vec![0x2A; 512];
        fs::write(host_store.savedata_dir(&adv_a.id).join("Save_0.bin"), &save_a1).unwrap();
        fs::write(host_store.savedata_dir(&adv_a.id).join("SaveCommon.bin"), &common_a1).unwrap();
        let (_, bundle_a1) = host_store.commit_revision(&adv_a.id, &host_store.savedata_dir(&adv_a.id), "ga-1").unwrap();

        let save_b1 = vec![0x1B; 5636];
        let common_b1 = vec![0x2B; 512];
        fs::write(host_store.savedata_dir(&adv_b.id).join("Save_0.bin"), &save_b1).unwrap();
        fs::write(host_store.savedata_dir(&adv_b.id).join("SaveCommon.bin"), &common_b1).unwrap();
        let (_, bundle_b1) = host_store.commit_revision(&adv_b.id, &host_store.savedata_dir(&adv_b.id), "gb-1").unwrap();

        let now = Instant::now();
        let mut sender_a = AdventureHostSender::new(bundle_a1, false);
        let mut recv_a = AdventureGuestReceiver::new(HOST_MAC, "sess-ga".into(), guest_store.clone());
        recv_a.set_self_mac(GUEST_A);
        let mounted_a = drive_transfer(&mut sender_a, &mut recv_a, GUEST_A, false, now, 0);
        assert_eq!(fs::read(mounted_a.savedata_dir.join("Save_0.bin")).unwrap(), save_a1);
        assert_eq!(fs::read(mounted_a.savedata_dir.join("SaveCommon.bin")).unwrap(), common_a1);

        let solo_a = guest_store.export_solo_copy(&mounted_a.savedata_dir, "Solo From A", Some(&adv_a.id)).unwrap();
        let mutated_solo = vec![0x99; 5636];
        fs::write(guest_store.solo_export_savedata_dir(&solo_a.id).join("Save_0.bin"), &mutated_solo).unwrap();

        let mut sender_b = AdventureHostSender::new(bundle_b1, true);
        let mut recv_b = AdventureGuestReceiver::new(HOST_MAC, "sess-gb".into(), guest_store.clone());
        recv_b.set_self_mac(GUEST_A);
        let mounted_b = drive_transfer(&mut sender_b, &mut recv_b, GUEST_A, true, now, 100);
        assert_eq!(fs::read(mounted_b.savedata_dir.join("Save_0.bin")).unwrap(), save_b1);
        assert_eq!(fs::read(mounted_b.savedata_dir.join("SaveCommon.bin")).unwrap(), common_b1);

        let save_a2 = vec![0xAA; 5636];
        fs::write(host_store.savedata_dir(&adv_a.id).join("Save_0.bin"), &save_a2).unwrap();
        let (meta_a2, _) = host_store.commit_revision(&adv_a.id, &host_store.savedata_dir(&adv_a.id), "ga-2").unwrap();
        assert_eq!(meta_a2.revision, 3);

        assert_eq!(fs::read(host_store.savedata_dir(&adv_a.id).join("Save_0.bin")).unwrap(), save_a2);
        assert_eq!(fs::read(host_store.savedata_dir(&adv_b.id).join("Save_0.bin")).unwrap(), save_b1);
        assert_eq!(fs::read(host_store.savedata_dir(&adv_b.id).join("SaveCommon.bin")).unwrap(), common_b1);
        assert_eq!(fs::read(guest_store.solo_export_savedata_dir(&solo_a.id).join("Save_0.bin")).unwrap(), mutated_solo);
        assert_eq!(fs::read(mounted_b.savedata_dir.join("Save_0.bin")).unwrap(), save_b1);
        assert_eq!(hash_personal(&host_user), host_personal_before);
        assert_eq!(hash_personal(&guest_user), guest_personal_before);

        let _ = fs::remove_dir_all(&host_user);
        let _ = fs::remove_dir_all(&guest_user);
    }

    #[test]
    fn adventures_are_isolated_locked_and_commit_async() {
        let user = temp_dir("iso_lock_worker");
        let personal_dir = user.join("savedata").join(SAVE_DIR_NAME);
        seed_personal(&user);
        let personal_before = hash_personal(&user);
        let store = AdventureStore::new(&user);
        let adv_a = store.import_from_personal("Run A", &personal_dir, Some(0)).unwrap();
        let adv_b = store.import_from_personal("Run B", &personal_dir, Some(0)).unwrap();

        let dir_a = store.savedata_dir(&adv_a.id);
        let dir_b = store.savedata_dir(&adv_b.id);
        let original_b = fs::read(dir_b.join("Save_0.bin")).unwrap();

        let mutated_a = vec![0xA5; 5636];
        fs::write(dir_a.join("Save_0.bin"), &mutated_a).unwrap();
        assert_eq!(fs::read(dir_b.join("Save_0.bin")).unwrap(), original_b);
        assert_eq!(hash_personal(&user), personal_before);

        let lock_dir = store.savedata_dir(&adv_a.id).parent().unwrap().to_path_buf();
        let lock = AdventureStore::acquire_lock(&lock_dir).unwrap();
        assert!(AdventureStore::acquire_lock(&lock_dir).is_err());
        drop(lock);
        assert!(AdventureStore::acquire_lock(&lock_dir).is_ok());

        let worker = SaveCommitWorker::spawn(store.clone());
        assert!(worker.submit(adv_a.id.clone(), dir_a.clone(), "sess-async".into()));
        let deadline = Instant::now() + Duration::from_secs(5);
        let committed = loop {
            if let Some(res) = worker.poll() {
                break res.unwrap();
            }
            assert!(Instant::now() < deadline, "save commit worker timed out");
            std::thread::sleep(Duration::from_millis(5));
        };
        assert_eq!(committed.0.revision, 2);
        assert_eq!(committed.0.last_session_id.as_deref(), Some("sess-async"));

        fs::write(dir_a.join("Save_0.bin"), vec![0xB6; 5636]).unwrap();
        assert!(worker.submit(adv_a.id.clone(), dir_a.clone(), "sess-drain".into()));
        let drained = worker.drain_and_join();
        assert_eq!(drained.len(), 1);
        assert_eq!(drained[0].as_ref().unwrap().0.revision, 3);

        let (final_meta, _) = store.commit_revision(&adv_a.id, &dir_a, "sess-sync").unwrap();
        assert_eq!(final_meta.revision, 4);
        assert_eq!(store.load_meta(&adv_a.id).unwrap().revision, 4);
        assert_eq!(store.load_meta(&adv_b.id).unwrap().revision, 1);
        assert_eq!(hash_personal(&user), personal_before);

        let _ = fs::remove_dir_all(&user);
    }

    #[test]
    fn corrupt_bundle_fails_verification_without_mounting() {
        let user = temp_dir("corrupt_xfer");
        let personal_dir = user.join("savedata").join(SAVE_DIR_NAME);
        seed_personal(&user);
        let personal_before = hash_personal(&user);
        let store = AdventureStore::new(&user);
        let meta = store.import_from_personal("Corrupt", &personal_dir, Some(0)).unwrap();
        let bundle = store.package_adventure(&meta.id).unwrap();

        let mut tampered = bundle.compressed.clone();
        let flip_idx = (tampered.len() / 2).max(4);
        tampered[flip_idx] ^= 0xFF;
        let now = Instant::now();
        let mut receiver = AdventureGuestReceiver::new(HOST_MAC, "sess-bad".into(), store.clone());
        let manifest = AdventureMsg::Manifest {
            target_mac: None,
            adventure_id: meta.id.clone(),
            name: meta.name.clone(),
            revision: meta.revision,
            epoch: 1,
            uncompressed_len: bundle.uncompressed_len,
            compressed_len: tampered.len() as u32,
            sha256: bundle.sha256,
            chunk_size: CHUNK_SIZE_LAN as u16,
            chunk_count: 1,
            files: meta.files.clone(),
        };
        let _ = receiver.on_msg(HOST_MAC, manifest.clone(), now);
        let chunk = AdventureMsg::Chunk {
            target_mac: GUEST_A,
            adventure_id: meta.id.clone(),
            revision: meta.revision,
            epoch: 1,
            chunk_idx: 0,
            chunk_count: 1,
            data: tampered,
        };
        let replies = receiver.on_msg(HOST_MAC, chunk, now);
        assert!(matches!(replies.first(), Some(AdventureMsg::Abort { .. })));
        assert!(receiver.mounted_dir().is_none());
        assert!(matches!(receiver.progress().state, GuestSyncState::Failed(_)));

        let mut bad_len_recv = AdventureGuestReceiver::new(HOST_MAC, "sess-len".into(), store.clone());
        let _ = bad_len_recv.on_msg(HOST_MAC, manifest.clone(), now);
        let short_chunk = AdventureMsg::Chunk {
            target_mac: GUEST_A,
            adventure_id: meta.id.clone(),
            revision: meta.revision,
            epoch: 1,
            chunk_idx: 0,
            chunk_count: 1,
            data: vec![0u8; 1],
        };
        let bad_replies = bad_len_recv.on_msg(HOST_MAC, short_chunk, now);
        assert!(matches!(bad_replies.first(), Some(AdventureMsg::Abort { .. })));
        assert!(bad_len_recv.mounted_dir().is_none());

        let mut timeout_recv = AdventureGuestReceiver::new(HOST_MAC, "sess-timeout".into(), store.clone());
        let mut sender = AdventureHostSender::new(bundle, true);
        let init_m = sender.on_peer_admitted(GUEST_A, true);
        let reqs = timeout_recv.on_msg(HOST_MAC, init_m[0].clone(), now);
        let _ = sender.on_msg(GUEST_A, reqs[0].clone(), now);
        assert!(timeout_recv.poll(now + TRANSFER_TIMEOUT).is_empty());
        assert!(matches!(timeout_recv.progress().state, GuestSyncState::Failed(_)));
        assert!(timeout_recv.mounted_dir().is_none());

        let retry_msgs = timeout_recv.retry(now + TRANSFER_TIMEOUT + Duration::from_secs(1));
        assert!(matches!(retry_msgs.first(), Some(AdventureMsg::Request { .. })));
        assert!(matches!(timeout_recv.progress().state, GuestSyncState::Downloading));
        assert!(timeout_recv.poll(now + TRANSFER_TIMEOUT + Duration::from_secs(1)).is_empty());
        assert!(matches!(timeout_recv.progress().state, GuestSyncState::Downloading));

        let sender_aborts = sender.poll(now + TRANSFER_TIMEOUT + Duration::from_secs(1));
        assert!(matches!(sender_aborts.first(), Some(AdventureMsg::Abort { .. })));
        assert_eq!(sender.active_transfers(), 0);
        assert_eq!(hash_personal(&user), personal_before);

        let _ = fs::remove_dir_all(&user);
    }

    #[test]
    fn review_crash_during_commit() {
        let base = temp_dir("review_lock");
        let store = AdventureStore::new(&base);
        let id = store.create_empty("Review").unwrap().id;
        fs::write(store.adventure_dir(&id).join(".lock"), b"4294967294").unwrap();
        store.cleanup_orphaned_temps();
        store.recover_adventure(&id).unwrap();
        let res = store.commit_revision(&id, &store.savedata_dir(&id), "next-session");
        assert!(res.is_ok(), "After restart: {:?}", res.err());
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn review_solo_after_host_saved() {
        let h = temp_dir("review_host");
        let g = temp_dir("review_guest");
        seed_personal(&h);
        let hs = AdventureStore::new(&h);
        let meta = hs
            .import_from_personal("Test", &h.join("savedata").join(SAVE_DIR_NAME), Some(0))
            .unwrap();
        let mut sender = AdventureHostSender::new(hs.package_adventure(&meta.id).unwrap(), true);
        let mut receiver = AdventureGuestReceiver::new(HOST_MAC, "review-session".into(), AdventureStore::new(&g));
        receiver.set_self_mac(GUEST_A);
        let now = Instant::now();
        let first = drive_transfer(&mut sender, &mut receiver, GUEST_A, true, now, 0);
        let d = hs.savedata_dir(&meta.id);
        let new_bytes = vec![42u8; 5636];
        fs::write(d.join("Save_0.bin"), &new_bytes).unwrap();
        let (meta, bundle) = hs.commit_revision(&meta.id, &d, "s1").unwrap();
        assert!(meta.revision > first.revision);
        let mut msgs = sender.set_bundle(bundle);
        for n in 10..=50 {
            let at = now + Duration::from_secs(n);
            msgs.extend(sender.poll(at));
            let mut replies = receiver.poll(at);
            for msg in msgs.drain(..) {
                replies.extend(receiver.on_msg(HOST_MAC, msg, at));
            }
            for msg in replies {
                msgs.extend(sender.on_msg(GUEST_A, msg, at));
            }
            assert!(receiver.take_mounted().is_none());
        }
        let gs = AdventureStore::new(&g);
        let last = gs.last_valid_guest_copy().unwrap();
        assert_eq!(last.revision, meta.revision);
        assert_eq!(receiver.mounted_dir(), Some(first.savedata_dir.as_path()));
        assert_ne!(last.savedata_dir, first.savedata_dir);
        let solo = gs.export_solo_copy(&last.savedata_dir, "test", Some(&last.adventure_id)).unwrap();
        let equal = fs::read(gs.solo_export_savedata_dir(&solo.id).join("Save_0.bin")).unwrap() == new_bytes;
        assert!(equal, "host revision {}, guest {}, solo export missing changes", meta.revision, last.revision);
        let _ = fs::remove_dir_all(&h);
        let _ = fs::remove_dir_all(&g);
    }

    #[test]
    fn background_revision_preserves_previous_on_incomplete_or_corrupt_and_isolates_adventures() {
        let host_user = temp_dir("bg_cache_host");
        let guest_user = temp_dir("bg_cache_guest");
        seed_personal(&host_user);
        let hs = AdventureStore::new(&host_user);
        let gs = AdventureStore::new(&guest_user);

        let adv_a = hs.import_from_personal("Adv A", &host_user.join("savedata").join(SAVE_DIR_NAME), Some(0)).unwrap();
        let adv_b = hs.import_from_personal("Adv B", &host_user.join("savedata").join(SAVE_DIR_NAME), Some(1)).unwrap();
        let dir_a = hs.savedata_dir(&adv_a.id);

        let mut sender = AdventureHostSender::new(hs.package_adventure(&adv_a.id).unwrap(), false);
        let mut receiver = AdventureGuestReceiver::new(HOST_MAC, "sess-bg".into(), gs.clone());
        receiver.set_self_mac(GUEST_A);
        let now = Instant::now();
        let mounted = drive_transfer(&mut sender, &mut receiver, GUEST_A, false, now, 0);
        let mounted_save_before = fs::read(mounted.savedata_dir.join("Save_0.bin")).unwrap();

        let rev2_bytes = pseudo_random_bytes(0x2222_3333_4444_5555, 16_000);
        fs::write(dir_a.join("Save_0.bin"), &rev2_bytes).unwrap();
        let (m2, b2) = hs.commit_revision(&adv_a.id, &dir_a, "s-bg").unwrap();
        assert_eq!(m2.revision, 2);
        let mut msgs = sender.set_bundle(b2);
        for n in 10..=60 {
            let at = now + Duration::from_secs(n);
            msgs.extend(sender.poll(at));
            let mut replies = receiver.poll(at);
            for msg in msgs.drain(..) {
                replies.extend(receiver.on_msg(HOST_MAC, msg, at));
            }
            for msg in replies {
                msgs.extend(sender.on_msg(GUEST_A, msg, at));
            }
            assert!(receiver.take_mounted().is_none());
        }
        let cached2 = receiver.take_cached_update().expect("cached rev 2");
        assert_eq!(cached2.revision, 2);
        assert_eq!(fs::read(mounted.savedata_dir.join("Save_0.bin")).unwrap(), mounted_save_before);
        assert_eq!(fs::read(cached2.savedata_dir.join("Save_0.bin")).unwrap(), rev2_bytes);

        let rev3_bytes = pseudo_random_bytes(0x7777_8888_9999_AAAA, 24_000);
        fs::write(dir_a.join("Save_0.bin"), &rev3_bytes).unwrap();
        let (m3, b3) = hs.commit_revision(&adv_a.id, &dir_a, "s-bg").unwrap();
        assert_eq!(m3.revision, 3);
        let commit3 = sender.set_bundle(b3.clone());
        let hello3 = receiver.on_msg(HOST_MAC, commit3[0].clone(), now + Duration::from_secs(70));
        let manifest3 = sender.on_msg(GUEST_A, hello3[0].clone(), now + Duration::from_secs(70));
        let req3 = receiver.on_msg(HOST_MAC, manifest3[0].clone(), now + Duration::from_secs(70));
        let partial_chunks = sender.on_msg(GUEST_A, req3[0].clone(), now + Duration::from_secs(70));
        assert!(!partial_chunks.is_empty());
        let _ = receiver.on_msg(HOST_MAC, partial_chunks[0].clone(), now + Duration::from_secs(71));
        assert!(receiver.poll(now + Duration::from_secs(71) + TRANSFER_TIMEOUT).is_empty());
        assert!(receiver.take_cached_update().is_none());
        assert!(matches!(receiver.progress().state, GuestSyncState::Mounted { revision: 2, .. }));
        let still_rev2 = gs.last_valid_guest_copy_for(&adv_a.id).unwrap();
        assert_eq!(still_rev2.revision, 2);
        assert_eq!(fs::read(still_rev2.savedata_dir.join("Save_0.bin")).unwrap(), rev2_bytes);

        let mut sender_b = AdventureHostSender::new(hs.package_adventure(&adv_b.id).unwrap(), true);
        let mut recv_b = AdventureGuestReceiver::new(HOST_MAC, "sess-b".into(), gs.clone());
        recv_b.set_self_mac(GUEST_A);
        let mounted_b = drive_transfer(&mut sender_b, &mut recv_b, GUEST_A, true, now, 120);
        assert_eq!(mounted_b.adventure_id, adv_b.id);
        assert_eq!(mounted_b.revision, 1);

        gs.cleanup_stale_sessions(None, Duration::ZERO);
        let preserved_a = gs.last_valid_guest_copy_for(&adv_a.id).expect("adv A latest copy preserved");
        assert_eq!(preserved_a.revision, 2);
        assert_eq!(fs::read(preserved_a.savedata_dir.join("Save_0.bin")).unwrap(), rev2_bytes);
        let preserved_b = gs.last_valid_guest_copy_for(&adv_b.id).expect("adv B latest copy preserved");
        assert_eq!(preserved_b.revision, 1);

        let _ = fs::remove_dir_all(&host_user);
        let _ = fs::remove_dir_all(&guest_user);
    }

    #[test]
    fn host_lock_excludes_second_host_preserves_active_lock_and_worker_surfaces_errors() {
        let user = temp_dir("host_lock_errors");
        let store = AdventureStore::new(&user);
        let meta = store.create_empty("Locked Run").unwrap();
        let adv_dir = store.adventure_dir(&meta.id);

        fs::write(adv_dir.join(".host.lock"), b"4294967294").unwrap();
        fs::write(adv_dir.join(".lock"), b"4294967294").unwrap();
        store.cleanup_orphaned_temps();
        assert!(adv_dir.join(".host.lock").is_file());
        assert!(adv_dir.join(".lock").is_file());

        let host_lock = store.acquire_host_lock(&meta.id).expect("acquire host lock after stale file");
        assert!(store.acquire_host_lock(&meta.id).is_err(), "second host must be excluded");
        assert!(store.delete(&meta.id).is_err(), "hosted adventure must not be deleted");

        let active = adv_dir.join("staging").join("active.tmp.1");
        fs::create_dir_all(active.parent().unwrap()).unwrap();
        fs::write(&active, b"writing").unwrap();
        store.cleanup_orphaned_temps();
        assert_eq!(fs::read(&active).unwrap(), b"writing");
        assert!(store.acquire_host_lock(&meta.id).is_err(), "cleanup must not clear active lock");

        let (m2, _) = store.commit_revision(&meta.id, &store.savedata_dir(&meta.id), "host-1").unwrap();
        assert_eq!(m2.revision, 2);

        let worker = SaveCommitWorker::spawn(store.clone());
        assert!(worker.submit("missing-adventure-id".into(), store.savedata_dir(&meta.id), "host-1".into()));
        let drained = worker.drain_and_join();
        assert_eq!(drained.len(), 1);
        assert!(drained[0].is_err());

        let mut closed_worker = SaveCommitWorker::spawn(store.clone());
        drop(closed_worker.tx.take());
        assert!(!closed_worker.submit(meta.id.clone(), store.savedata_dir(&meta.id), "host-1".into()));

        drop(host_lock);
        let relocked = store.acquire_host_lock(&meta.id).expect("host lock released on drop");
        drop(relocked);
        store.delete(&meta.id).expect("unlocked adventure can be deleted");

        let _ = fs::remove_dir_all(&user);
    }

    #[test]
    fn tampered_guest_pointer_metadata_and_duplicate_manifest_entries_are_rejected() {
        let user = temp_dir("policy_hardening");
        seed_personal(&user);
        let personal_dir = user.join("savedata").join(SAVE_DIR_NAME);
        let store = AdventureStore::new(&user);
        store.ensure_dirs().unwrap();

        let escaped = GuestCopyInfo {
            session_id: "sess-valid".into(),
            adventure_id: "adv-valid".into(),
            name: "Escaped".into(),
            revision: 1,
            sha256: [0; 32],
            savedata_dir: personal_dir.clone(),
            updated_unix: 1,
        };
        store.save_last_valid_guest_copy(&escaped).unwrap();
        assert!(store.last_valid_guest_copy().is_none(), "pointer outside sessions/ must be rejected");
        assert!(store.last_valid_guest_copy_for("adv-valid").is_none());

        let bad_sess_dir = store.session_savedata_dir("sess-valid");
        fs::create_dir_all(&bad_sess_dir).unwrap();
        let bad_session_id = GuestCopyInfo {
            session_id: "../escape".into(),
            adventure_id: "adv-valid".into(),
            name: "BadSess".into(),
            revision: 1,
            sha256: [0; 32],
            savedata_dir: bad_sess_dir,
            updated_unix: 1,
        };
        fs::write(store.last_valid_path(), serde_json::to_vec(&bad_session_id).unwrap()).unwrap();
        assert!(store.last_valid_guest_copy().is_none(), "invalid session_id must be rejected");

        let meta = store.create_empty("Policy Check").unwrap();
        let mut bad_meta = meta.clone();
        bad_meta.files = vec![
            FileMeta { name: "Save_0.bin".into(), len: 10, sha256: [0; 32] },
            FileMeta { name: "Save_0.bin".into(), len: 10, sha256: [0; 32] },
        ];
        fs::write(store.meta_path(&meta.id), serde_json::to_vec(&bad_meta).unwrap()).unwrap();
        assert!(store.load_meta(&meta.id).is_err(), "duplicate file metadata must be rejected");

        let mut zero_rev = meta.clone();
        zero_rev.revision = 0;
        fs::write(store.meta_path(&meta.id), serde_json::to_vec(&zero_rev).unwrap()).unwrap();
        assert!(store.load_meta(&meta.id).is_err(), "revision 0 metadata must be rejected");

        let dup_manifest = AdventureMsg::Manifest {
            target_mac: Some(GUEST_A),
            adventure_id: meta.id.clone(),
            name: "Dup".into(),
            revision: 1,
            epoch: 1,
            uncompressed_len: 1024,
            compressed_len: 512,
            sha256: [1; 32],
            chunk_size: CHUNK_SIZE_LAN as u16,
            chunk_count: 1,
            files: vec![
                FileMeta { name: "Save_0.bin".into(), len: 100, sha256: [2; 32] },
                FileMeta { name: "Save_0.bin".into(), len: 100, sha256: [2; 32] },
            ],
        };
        assert!(!dup_manifest.sane());
        assert!(dup_manifest.encode_adv1().is_none());

        let _ = fs::remove_dir_all(&user);
    }
}
