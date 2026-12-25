//! writable archives, kept as directories on the host.

use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use zakuro_common::result::{errors, Level, Module, ResultCode, Summary};

const FS_OUT_OF_SPACE: ResultCode =
    ResultCode::new(Level::Permanent, Summary::OutOfResource, Module::Fs, 210);
const FS_ACCESS_DENIED: ResultCode =
    ResultCode::new(Level::Permanent, Summary::NotSupported, Module::Fs, 220);

static TEMP_SEQ: AtomicU64 = AtomicU64::new(0);

/// how an archive was formatted, which is what GetFormatInfo reports.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FormatInfo {
    pub total_size: u32,
    pub directories: u32,
    pub files: u32,
    pub duplicate_data: bool,
}

impl FormatInfo {
    pub fn encode(self) -> [u8; 16] {
        let mut out = [0u8; 16];
        out[0..4].copy_from_slice(&self.total_size.to_le_bytes());
        out[4..8].copy_from_slice(&self.directories.to_le_bytes());
        out[8..12].copy_from_slice(&self.files.to_le_bytes());
        out[12] = self.duplicate_data as u8;
        out
    }

    pub fn decode(data: &[u8]) -> Option<FormatInfo> {
        let word = |i: usize| Some(u32::from_le_bytes(data.get(i..i + 4)?.try_into().ok()?));
        Some(FormatInfo {
            total_size: word(0)?,
            directories: word(4)?,
            files: word(8)?,
            duplicate_data: *data.get(12)? != 0,
        })
    }
}

/// one entry of a directory listing.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct DirectoryEntry {
    pub name: String,
    pub is_directory: bool,
    pub size: u64,
}

/// a writable archive, a host directory standing in for one of the
/// console's save filesystems.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct HostArchive {
    root: PathBuf,
}

impl HostArchive {
    pub fn at(root: impl Into<PathBuf>) -> HostArchive {
        HostArchive { root: root.into() }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// the running title's own save data.
    pub fn save_data(base: &Path, program_id: u64) -> HostArchive {
        HostArchive::at(base.join("savedata").join(format!("{program_id:016X}")))
    }

    /// extra data, which titles keep outside their save, caches, downloaded
    /// content, data shared between versions of a game.
    pub fn ext_data(base: &Path, id: u64, shared: bool) -> HostArchive {
        let dir = if shared { "extdata/shared" } else { "extdata" };
        HostArchive::at(base.join(dir).join(format!("{id:016X}")))
    }

    pub fn system_save_data(base: &Path, id: u64) -> HostArchive {
        HostArchive::at(base.join("nand/system-save").join(format!("{id:016X}")))
    }

    pub fn sdmc(base: &Path) -> HostArchive {
        HostArchive::at(base.join("sdmc"))
    }

    pub fn exists(&self) -> bool {
        self.root.is_dir()
    }

    /// creates the archive empty, discarding anything already in it, both
    /// how a title makes its save the first time and how it wipes one.
    pub fn format(&self, info: FormatInfo) -> Result<(), ResultCode> {
        if self.root.exists() {
            std::fs::remove_dir_all(&self.root).map_err(io_error)?;
        }
        std::fs::create_dir_all(&self.root).map_err(io_error)?;
        std::fs::write(self.format_path(), info.encode()).map_err(io_error)?;
        log::info!("fs: formatted {:?}", self.root);
        Ok(())
    }

    /// removes the archive entirely, so it reads as never created.
    pub fn delete(&self) -> Result<(), ResultCode> {
        if !self.exists() {
            return Err(errors::FS_NOT_FOUND_INVALID_STATE);
        }
        std::fs::remove_dir_all(&self.root).map_err(io_error)?;
        let _ = std::fs::remove_file(self.format_path());
        Ok(())
    }

    /// what the archive was formatted with, or None if it never was.
    pub fn format_info(&self) -> Option<FormatInfo> {
        if !self.exists() {
            return None;
        }
        let data = std::fs::read(self.format_path()).unwrap_or_default();
        Some(FormatInfo::decode(&data).unwrap_or_default())
    }

    pub fn format_path(&self) -> PathBuf {
        let mut name = self.root.clone().into_os_string();
        name.push(".format");
        PathBuf::from(name)
    }

    /// maps a path inside the archive to a host path, refusing anything
    /// that would step outside it.
    pub fn resolve(&self, path: &str) -> Result<PathBuf, ResultCode> {
        let mut host = self.root.clone();
        for part in path.split(['/', '\\']) {
            match part {
                "" | "." => {}
                ".." => return Err(errors::FS_INVALID_PATH),
                name => {
                    if name.contains('\0')
                        || name.contains(':')
                        || name.ends_with('.')
                        || name.ends_with(' ')
                        || is_windows_reserved_name(name)
                    {
                        return Err(errors::FS_INVALID_PATH);
                    }
                    host.push(name);
                    if let Ok(meta) = std::fs::symlink_metadata(&host) {
                        if is_reparse_or_symlink(&meta) {
                            return Err(errors::FS_INVALID_PATH);
                        }
                    }
                }
            }
        }
        Ok(host)
    }

    fn parent_exists(host: &Path) -> bool {
        host.parent().is_some_and(Path::is_dir)
    }

    /// the host file behind path, created empty first if create is set
    /// and it does not exist yet.
    pub fn open_file(&self, path: &str, create: bool) -> Result<PathBuf, ResultCode> {
        let host = self.resolve(path)?;
        if host.is_file() {
            return Ok(host);
        }
        if host.is_dir() {
            return Err(errors::FS_UNEXPECTED_FILE_OR_DIRECTORY);
        }
        if !Self::parent_exists(&host) {
            return Err(errors::FS_PATH_NOT_FOUND);
        }
        if !create {
            return Err(errors::FS_FILE_NOT_FOUND);
        }
        std::fs::File::create(&host).map_err(io_error)?;
        Ok(host)
    }

    pub fn create_file(&self, path: &str, size: u64) -> Result<(), ResultCode> {
        let host = self.resolve(path)?;
        if host.exists() {
            return Err(errors::FS_FILE_ALREADY_EXISTS);
        }
        if !Self::parent_exists(&host) {
            return Err(errors::FS_PATH_NOT_FOUND);
        }
        let file = std::fs::File::create(&host).map_err(io_error)?;
        file.set_len(size).map_err(io_error)
    }

    pub fn delete_file(&self, path: &str) -> Result<(), ResultCode> {
        let host = self.resolve(path)?;
        if !host.is_file() {
            return Err(errors::FS_FILE_NOT_FOUND);
        }
        std::fs::remove_file(host).map_err(io_error)
    }

    pub fn rename_file(&self, from: &str, to: &str) -> Result<(), ResultCode> {
        let (from, to) = (self.resolve(from)?, self.resolve(to)?);
        if !from.is_file() {
            return Err(errors::FS_FILE_NOT_FOUND);
        }
        if to.exists() {
            return Err(errors::FS_FILE_ALREADY_EXISTS);
        }
        std::fs::rename(from, to).map_err(io_error)
    }

    pub fn create_directory(&self, path: &str) -> Result<(), ResultCode> {
        let host = self.resolve(path)?;
        if host.exists() {
            return Err(errors::FS_DIRECTORY_ALREADY_EXISTS);
        }
        if !Self::parent_exists(&host) {
            return Err(errors::FS_PATH_NOT_FOUND);
        }
        std::fs::create_dir(host).map_err(io_error)
    }

    pub fn delete_directory(&self, path: &str, recursive: bool) -> Result<(), ResultCode> {
        let host = self.resolve(path)?;
        if !host.is_dir() || host == self.root {
            return Err(errors::FS_PATH_NOT_FOUND);
        }
        if recursive {
            return std::fs::remove_dir_all(host).map_err(io_error);
        }
        if std::fs::read_dir(&host).map_err(io_error)?.next().is_some() {
            return Err(errors::FS_DIRECTORY_NOT_EMPTY);
        }
        std::fs::remove_dir(host).map_err(io_error)
    }

    pub fn rename_directory(&self, from: &str, to: &str) -> Result<(), ResultCode> {
        let (from, to) = (self.resolve(from)?, self.resolve(to)?);
        if !from.is_dir() {
            return Err(errors::FS_PATH_NOT_FOUND);
        }
        if to.exists() {
            return Err(errors::FS_DIRECTORY_ALREADY_EXISTS);
        }
        std::fs::rename(from, to).map_err(io_error)
    }

    /// lists a directory, sorted by name so the order is stable.
    pub fn list(&self, path: &str) -> Result<Vec<DirectoryEntry>, ResultCode> {
        let host = self.resolve(path)?;
        if !host.is_dir() {
            return Err(errors::FS_PATH_NOT_FOUND);
        }
        let mut entries: Vec<DirectoryEntry> = std::fs::read_dir(host)
            .map_err(io_error)?
            .flatten()
            .filter_map(|entry| {
                let metadata = entry.metadata().ok()?;
                Some(DirectoryEntry {
                    name: entry.file_name().to_string_lossy().into_owned(),
                    is_directory: metadata.is_dir(),
                    size: if metadata.is_dir() { 0 } else { metadata.len() },
                })
            })
            .collect();
        entries.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(entries)
    }
}

/// reads up to buffer.len() bytes at offset, returning how many were
/// there to read.
pub fn read_at(path: &Path, offset: u64, buffer: &mut [u8]) -> usize {
    let Ok(mut file) = std::fs::File::open(path) else {
        return 0;
    };
    if file.seek(SeekFrom::Start(offset)).is_err() {
        return 0;
    }
    let mut total = 0;
    while total < buffer.len() {
        match file.read(&mut buffer[total..]) {
            Ok(0) | Err(_) => break,
            Ok(n) => total += n,
        }
    }
    total
}

/// writes data at offset, growing the file if needed.
pub fn write_at_checked(path: &Path, offset: u64, data: &[u8]) -> Result<usize, ResultCode> {
    let result = std::fs::OpenOptions::new()
        .write(true)
        .open(path)
        .and_then(|mut file| {
            file.seek(SeekFrom::Start(offset))?;
            file.write_all(data)
        });
    match result {
        Ok(()) => Ok(data.len()),
        Err(error) => {
            log::error!("fs: writing {path:?} failed: {error}");
            Err(io_error_code(&error))
        }
    }
}

/// writes data at offset, growing the file if needed.
pub fn write_at(path: &Path, offset: u64, data: &[u8]) -> usize {
    write_at_checked(path, offset, data).unwrap_or(0)
}

pub fn write_file_atomic(path: &Path, data: &[u8]) -> Result<(), std::io::Error> {
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp = parent.join(format!(".tmp.{}.{seq}", std::process::id()));
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&tmp)?;
    let write_res = (|| -> std::io::Result<()> {
        file.write_all(data)?;
        file.sync_all()
    })();
    drop(file);
    if let Err(error) = write_res {
        let _ = std::fs::remove_file(&tmp);
        return Err(error);
    }
    let mut last_err = None;
    for attempt in 0..=5u64 {
        match std::fs::rename(&tmp, path) {
            Ok(()) => {
                #[cfg(unix)]
                if let Ok(dir) = std::fs::File::open(parent) {
                    let _ = dir.sync_all();
                }
                return Ok(());
            }
            Err(error) if is_retryable_rename_error(&error) && attempt < 5 => {
                last_err = Some(error);
                std::thread::sleep(Duration::from_millis(5 * (attempt + 1)));
            }
            Err(error) => {
                let _ = std::fs::remove_file(&tmp);
                return Err(error);
            }
        }
    }
    let _ = std::fs::remove_file(&tmp);
    Err(last_err.unwrap_or_else(|| std::io::Error::other("atomic rename failed")))
}

pub fn fsync_file(path: &Path) -> Result<(), std::io::Error> {
    let file = match std::fs::OpenOptions::new().read(true).write(true).open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::PermissionDenied => {
            std::fs::File::open(path)?
        }
        Err(error) => return Err(error),
    };
    file.sync_all()
}

pub fn lz4_compress(data: &[u8]) -> Vec<u8> {
    lz4_flex::compress_prepend_size(data)
}

pub fn lz4_decompress_bounded(data: &[u8], max_out: usize) -> Result<Vec<u8>, &'static str> {
    if data.len() < 4 {
        return Err("truncated lz4 header");
    }
    let declared = u32::from_le_bytes([data[0], data[1], data[2], data[3]]) as usize;
    if declared > max_out {
        return Err("lz4 payload exceeds limit");
    }
    let out = lz4_flex::decompress_size_prepended(data).map_err(|_| "corrupt lz4 payload")?;
    if out.len() > max_out {
        return Err("lz4 output exceeds limit");
    }
    Ok(out)
}

pub fn size_of(path: &Path) -> u64 {
    std::fs::metadata(path).map_or(0, |m| m.len())
}

pub fn set_size(path: &Path, size: u64) -> Result<(), ResultCode> {
    std::fs::OpenOptions::new()
        .write(true)
        .open(path)
        .and_then(|file| file.set_len(size))
        .map_err(io_error)
}

pub(crate) fn io_error_code(error: &std::io::Error) -> ResultCode {
    if matches!(error.kind(), std::io::ErrorKind::StorageFull) {
        return FS_OUT_OF_SPACE;
    }
    #[cfg(windows)]
    if matches!(error.raw_os_error(), Some(112) | Some(39)) {
        return FS_OUT_OF_SPACE;
    }
    #[cfg(unix)]
    if matches!(error.raw_os_error(), Some(28)) {
        return FS_OUT_OF_SPACE;
    }
    #[cfg(any(target_os = "linux", target_os = "android"))]
    if matches!(error.raw_os_error(), Some(122)) {
        return FS_OUT_OF_SPACE;
    }
    #[cfg(any(target_os = "macos", target_os = "freebsd"))]
    if matches!(error.raw_os_error(), Some(69)) {
        return FS_OUT_OF_SPACE;
    }
    #[cfg(unix)]
    if matches!(error.raw_os_error(), Some(30)) {
        return FS_ACCESS_DENIED;
    }
    match error.kind() {
        std::io::ErrorKind::PermissionDenied | std::io::ErrorKind::ReadOnlyFilesystem => {
            FS_ACCESS_DENIED
        }
        std::io::ErrorKind::NotFound => errors::FS_FILE_NOT_FOUND,
        _ => errors::FS_NOT_IMPLEMENTED,
    }
}

fn is_retryable_rename_error(error: &std::io::Error) -> bool {
    #[cfg(windows)]
    {
        matches!(error.raw_os_error(), Some(5) | Some(32) | Some(33))
    }
    #[cfg(not(windows))]
    {
        let _ = error;
        false
    }
}

fn is_windows_reserved_name(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or(name).trim_end_matches(' ');
    stem.eq_ignore_ascii_case("CON")
        || stem.eq_ignore_ascii_case("PRN")
        || stem.eq_ignore_ascii_case("AUX")
        || stem.eq_ignore_ascii_case("NUL")
        || is_numbered_device(stem, "COM")
        || is_numbered_device(stem, "LPT")
}

fn is_numbered_device(stem: &str, prefix: &str) -> bool {
    stem.len() == prefix.len() + 1
        && stem[..prefix.len()].eq_ignore_ascii_case(prefix)
        && matches!(stem.as_bytes()[prefix.len()], b'1'..=b'9')
}

fn is_reparse_or_symlink(meta: &std::fs::Metadata) -> bool {
    if meta.file_type().is_symlink() {
        return true;
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if meta.file_attributes() & 0x0400 != 0 {
            return true;
        }
    }
    false
}

fn io_error(error: std::io::Error) -> ResultCode {
    log::error!("fs: host filesystem error: {error}");
    io_error_code(&error)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("zakuro-archive-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn an_archive_that_was_never_formatted_does_not_exist() {
        let base = scratch("fresh");
        let archive = HostArchive::save_data(&base, 0x0004_0000_0011_C500);
        assert!(!archive.exists());
        assert_eq!(archive.format_info(), None);
    }

    #[test]
    fn format_records_its_parameters_and_empties_the_archive() {
        let base = scratch("format");
        let archive = HostArchive::save_data(&base, 1);
        let info = FormatInfo { total_size: 0x10_0000, directories: 4, files: 8, duplicate_data: true };
        archive.format(info).unwrap();
        archive.create_file("/main", 0x100).unwrap();
        assert_eq!(archive.format_info(), Some(info));

        archive.format(info).unwrap();
        assert_eq!(archive.open_file("/main", false), Err(errors::FS_FILE_NOT_FOUND));
        let _ = std::fs::remove_dir_all(base);
    }

    #[test]
    fn files_round_trip_through_the_host() {
        let base = scratch("files");
        let archive = HostArchive::ext_data(&base, 0x11C5, false);
        archive.format(FormatInfo::default()).unwrap();
        archive.create_directory("/dir").unwrap();
        archive.create_file("/dir/data.bin", 4).unwrap();
        assert_eq!(archive.create_file("/dir/data.bin", 4), Err(errors::FS_FILE_ALREADY_EXISTS));
        assert_eq!(archive.create_file("/missing/x", 4), Err(errors::FS_PATH_NOT_FOUND));

        let host = archive.open_file("/dir/data.bin", false).unwrap();
        assert_eq!(write_at(&host, 2, b"abcd"), 4);
        assert_eq!(size_of(&host), 6);
        let mut buffer = [0u8; 8];
        assert_eq!(read_at(&host, 0, &mut buffer), 6);
        assert_eq!(&buffer[..6], b"\0\0abcd");

        let listing = archive.list("/dir").unwrap();
        assert_eq!(listing, vec![DirectoryEntry { name: "data.bin".into(), is_directory: false, size: 6 }]);
        assert_eq!(archive.delete_directory("/dir", false), Err(errors::FS_DIRECTORY_NOT_EMPTY));
        archive.delete_directory("/dir", true).unwrap();
        let _ = std::fs::remove_dir_all(base);
    }

    #[test]
    fn paths_cannot_escape_the_archive() {
        let archive = HostArchive::at("/tmp/zakuro-never-created");
        assert_eq!(archive.resolve("/../etc/passwd"), Err(errors::FS_INVALID_PATH));
        assert_eq!(archive.resolve("Save_0.bin:ads"), Err(errors::FS_INVALID_PATH));
        assert_eq!(archive.resolve("C:/Windows/win.ini"), Err(errors::FS_INVALID_PATH));
        assert_eq!(archive.resolve("bad\0name"), Err(errors::FS_INVALID_PATH));
        assert_eq!(archive.resolve("trailing."), Err(errors::FS_INVALID_PATH));
        assert_eq!(archive.resolve("trailing "), Err(errors::FS_INVALID_PATH));
        assert_eq!(archive.resolve("dir/trailing./file"), Err(errors::FS_INVALID_PATH));
        assert_eq!(archive.resolve("NUL"), Err(errors::FS_INVALID_PATH));
        assert_eq!(archive.resolve("con.txt"), Err(errors::FS_INVALID_PATH));
        assert_eq!(archive.resolve("COM1"), Err(errors::FS_INVALID_PATH));
        assert_eq!(archive.resolve("lpt9.bin"), Err(errors::FS_INVALID_PATH));
        assert!(archive.resolve("/Save_0.bin").is_ok());
    }

    #[test]
    fn resolve_rejects_symlinks_below_root() {
        let base = scratch("symlink");
        let root = base.join("root");
        let outside = base.join("outside.bin");
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(&outside, b"secret").unwrap();
        let link = root.join("escape.bin");
        #[cfg(windows)]
        let linked = std::os::windows::fs::symlink_file(&outside, &link).is_ok();
        #[cfg(unix)]
        let linked = std::os::unix::fs::symlink(&outside, &link).is_ok();
        #[cfg(not(any(windows, unix)))]
        let linked = false;
        if linked {
            let archive = HostArchive::at(&root);
            assert_eq!(archive.resolve("/escape.bin"), Err(errors::FS_INVALID_PATH));
        }
        let _ = std::fs::remove_dir_all(base);
    }

    #[test]
    fn atomic_write_round_trips_and_cleans_up_missing_parent() {
        let base = scratch("atomic");
        std::fs::create_dir_all(&base).unwrap();
        let target = base.join("save.bin");
        write_file_atomic(&target, b"first").unwrap();
        assert_eq!(std::fs::read(&target).unwrap(), b"first");
        write_file_atomic(&target, b"second-version").unwrap();
        assert_eq!(std::fs::read(&target).unwrap(), b"second-version");
        fsync_file(&target).unwrap();

        let missing = base.join("no-such-dir").join("save.bin");
        assert!(write_file_atomic(&missing, b"nope").is_err());
        let temps: Vec<_> = std::fs::read_dir(&base)
            .unwrap()
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().starts_with(".tmp."))
            .collect();
        assert!(temps.is_empty());
        let _ = std::fs::remove_dir_all(base);
    }

    #[test]
    fn write_at_checked_reports_missing_and_read_only_errors() {
        let base = scratch("write-checked");
        std::fs::create_dir_all(&base).unwrap();
        let missing = base.join("missing.bin");
        assert_eq!(write_at_checked(&missing, 0, b"x"), Err(errors::FS_FILE_NOT_FOUND));

        let file = base.join("ro.bin");
        std::fs::write(&file, b"abcd").unwrap();
        let mut perms = std::fs::metadata(&file).unwrap().permissions();
        perms.set_readonly(true);
        std::fs::set_permissions(&file, perms).unwrap();
        #[cfg(windows)]
        assert_eq!(write_at_checked(&file, 0, b"z"), Err(FS_ACCESS_DENIED));
        let mut perms = std::fs::metadata(&file).unwrap().permissions();
        #[allow(clippy::permissions_set_readonly_false)]
        perms.set_readonly(false);
        std::fs::set_permissions(&file, perms).unwrap();
        let _ = std::fs::remove_dir_all(base);
    }

    #[test]
    fn lz4_round_trips_and_rejects_oversized_header() {
        let payload = b"ALBW shared save payload ".repeat(64);
        let compressed = lz4_compress(&payload);
        assert_eq!(lz4_decompress_bounded(&compressed, payload.len()).unwrap(), payload);
        assert!(lz4_decompress_bounded(&compressed, payload.len() - 1).is_err());
        assert!(lz4_decompress_bounded(&[1, 2], 1024).is_err());

        let mut bomb = (u32::MAX).to_le_bytes().to_vec();
        bomb.extend_from_slice(&[0; 16]);
        assert!(lz4_decompress_bounded(&bomb, 1024 * 1024).is_err());
    }
}
