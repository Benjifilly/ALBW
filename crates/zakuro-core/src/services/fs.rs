//! fs:USER, the filesystem service, plus the file and directory sessions it
//! hands out.

use std::collections::{BTreeSet, HashMap};
use std::path::{Component, Path, PathBuf};

use zakuro_common::result::{errors, ResultCode};

use crate::kernel::ipc::{CommandBuffer, Descriptor, Header};
use crate::kernel::thread::nanos_to_ticks;
use crate::services::host_archive::{self, DirectoryEntry, FormatInfo, HostArchive};
use crate::kernel::object::{ClientSession, KObject};
use crate::services::Target;
use crate::System;

/// archive ids, as FS_ArchiveID defines them.
pub const ARCHIVE_SELF_NCCH: u32 = 0x0000_0003;
pub const ARCHIVE_SAVEDATA: u32 = 0x0000_0004;
pub const ARCHIVE_EXTDATA: u32 = 0x0000_0006;
pub const ARCHIVE_SHARED_EXTDATA: u32 = 0x0000_0007;
pub const ARCHIVE_SYSTEM_SAVEDATA: u32 = 0x0000_0008;
pub const ARCHIVE_SDMC: u32 = 0x0000_0009;
/// "Title access", reaches an NCCH by program ID rather than the implicit self
/// that ARCHIVE_SELF_NCCH gives.
pub const ARCHIVE_NCCH: u32 = 0x2345_678A;

/// media the NCCH archive's path can select.
const MEDIA_NAND: u8 = 0;
const MEDIA_SDMC: u8 = 1;
const MEDIA_GAMECARD: u8 = 2;

/// high title IDs of the two NAND archives a game reads shared data from.
const SHARED_DATA_ARCHIVE: u32 = 0x0004_009B;
const SYSTEM_DATA_ARCHIVE: u32 = 0x0004_00DB;

/// low title IDs of the individual shared data files.
const SYSTEM_FILE_MII_DATA: u32 = 0x0001_0202;
const SYSTEM_FILE_BAD_WORD_LIST: u32 = 0x0001_0302;
const SYSTEM_FILE_REGION_MANIFEST: u32 = 0x0001_0402;
const SYSTEM_FILE_TLS_ROOT_CERTIFICATES: u32 = 0x0001_0602;
const SYSTEM_FILE_SHARED_FONT: u32 = 0x0001_4002;

/// which title an NCCH-archive path points at.
#[derive(Debug, Clone, Copy, Default, serde::Serialize, serde::Deserialize)]
pub struct NcchArchivePath {
    pub low_program_id: u32,
    pub high_program_id: u32,
    pub media_type: u8,
}

impl NcchArchivePath {
    /// decodes the 16-byte binary path, the program ID as two words, then
    /// the media type as a single byte at offset 8.
    fn decode(system: &mut System, path_size: u32, path_ptr: u32) -> Option<NcchArchivePath> {
        use zakuro_cpu::Bus;
        if path_size < 12 {
            return None;
        }
        Some(NcchArchivePath {
            low_program_id: system.memory.read32(path_ptr),
            high_program_id: system.memory.read32(path_ptr + 4),
            media_type: system.memory.read8(path_ptr + 8),
        })
    }

    /// a human-readable name for the shared data file this points at, for logs.
    fn system_file_name(&self) -> Option<&'static str> {
        match (self.high_program_id, self.low_program_id) {
            (SHARED_DATA_ARCHIVE, SYSTEM_FILE_MII_DATA) => Some("Mii data"),
            (SHARED_DATA_ARCHIVE, SYSTEM_FILE_REGION_MANIFEST) => Some("region manifest"),
            (SHARED_DATA_ARCHIVE, SYSTEM_FILE_TLS_ROOT_CERTIFICATES) => {
                Some("TLS root certificates")
            }
            (SHARED_DATA_ARCHIVE, SYSTEM_FILE_SHARED_FONT) => Some("shared font"),
            (SYSTEM_DATA_ARCHIVE, SYSTEM_FILE_BAD_WORD_LIST) => Some("bad word list"),
            _ => None,
        }
    }
}

/// path encodings.
pub const PATH_INVALID: u32 = 0;
pub const PATH_EMPTY: u32 = 1;
pub const PATH_BINARY: u32 = 2;
pub const PATH_ASCII: u32 = 3;
pub const PATH_UTF16: u32 = 4;

/// which part of its own NCCH a title is asking for.
const SELF_NCCH_ROMFS: u32 = 0;
const SELF_NCCH_CODE: u32 = 1;
const SELF_NCCH_EXEFS: u32 = 2;
/// the RomFS of the title's update, which is its own RomFS while no update
/// is installed.
const SELF_NCCH_UPDATE_ROMFS: u32 = 5;

/// OpenFile flags.
const OPEN_CREATE: u32 = 1 << 2;

/// size of one entry a directory read returns.
const DIRECTORY_ENTRY_SIZE: u32 = 0x228;

/// an open file, and where its bytes come from.
#[derive(Debug, Clone)]
pub enum FileBacking {
    /// a window into a ROM image, the title's, its update's or its DLC's.
    RomImage { image: std::sync::Arc<zakuro_fs::RomImage>, offset: u64, size: u64 },
    /// a file in one of the writable archives, kept on the host.
    Host(PathBuf),
    /// read-only bytes generated in memory.
    Memory(Vec<u8>),
    /// a RomFS with mods over it, and the image it is in.
    Layered(std::sync::Arc<zakuro_fs::layered::Layered>, std::sync::Arc<zakuro_fs::RomImage>),
}

impl FileBacking {
    pub fn size(&self) -> u64 {
        match self {
            FileBacking::RomImage { size, .. } => *size,
            FileBacking::Host(path) => host_archive::size_of(path),
            FileBacking::Memory(data) => data.len() as u64,
            FileBacking::Layered(layered, _) => layered.len(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct OpenFile {
    pub path: String,
    pub backing: FileBacking,
}

/// an open file as a saved state keeps it, the ROM image it reads by its
/// place among the title's, see state::images.
#[derive(serde::Serialize, serde::Deserialize)]
pub struct SavedFile {
    path: String,
    backing: SavedBacking,
}

#[derive(serde::Serialize, serde::Deserialize)]
enum SavedBacking {
    RomImage { image: u32, offset: u64, size: u64 },
    Host(PathBuf),
    Memory(Vec<u8>),
    Layered { layered: u32, image: u32 },
}

type Images<'a> = (&'a [std::sync::Arc<zakuro_fs::RomImage>], &'a [std::sync::Arc<zakuro_fs::layered::Layered>]);

impl OpenFile {
    /// the file as a saved state keeps it, none when it reads an image the
    /// title does not have.
    pub fn save(&self, (images, layers): Images) -> Option<SavedFile> {
        let place = |image: &std::sync::Arc<zakuro_fs::RomImage>| images.iter().position(|known| std::sync::Arc::ptr_eq(known, image)).map(|i| i as u32);
        let backing = match &self.backing {
            FileBacking::RomImage { image, offset, size } => SavedBacking::RomImage { image: place(image)?, offset: *offset, size: *size },
            FileBacking::Host(path) => SavedBacking::Host(path.clone()),
            FileBacking::Memory(bytes) => SavedBacking::Memory(bytes.clone()),
            FileBacking::Layered(layered, image) => SavedBacking::Layered {
                layered: layers.iter().position(|known| std::sync::Arc::ptr_eq(known, layered))? as u32,
                image: place(image)?,
            },
        };
        Some(SavedFile { path: self.path.clone(), backing })
    }
}

impl SavedFile {
    /// the file open again, on the title's images.
    pub fn open(self, (images, layers): Images) -> Option<OpenFile> {
        let backing = match self.backing {
            SavedBacking::RomImage { image, offset, size } => FileBacking::RomImage { image: images.get(image as usize)?.clone(), offset, size },
            SavedBacking::Host(path) => FileBacking::Host(path),
            SavedBacking::Memory(bytes) => FileBacking::Memory(bytes),
            SavedBacking::Layered { layered, image } => {
                FileBacking::Layered(layers.get(layered as usize)?.clone(), images.get(image as usize)?.clone())
            }
        };
        Some(OpenFile { path: self.path, backing })
    }
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct OpenArchive {
    pub id: u32,
    /// for [ARCHIVE_NCCH], which title the archive was opened on, a file
    /// opened through it means nothing without knowing that.
    pub ncch_path: Option<NcchArchivePath>,
    /// for the writable archives, the host directory behind it.
    pub host: Option<HostArchive>,
}

/// an open directory, its listing, taken when it was opened, and how much
/// of it has been read.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct OpenDirectory {
    entries: Vec<DirectoryEntry>,
    cursor: usize,
    #[serde(skip)]
    host_path: Option<PathBuf>,
}

#[derive(serde::Serialize, serde::Deserialize)]
pub struct FsState {
    /// where the writable archives live on the host, this run's.
    #[serde(skip)]
    pub user_dir: PathBuf,
    /// A disposable paused render may read an open file, never mutate host storage.
    #[serde(skip)]
    pub preview: bool,
    #[serde(skip)]
    pub(crate) savedata_override: Option<PathBuf>,
    #[serde(skip)]
    pub(crate) savedata_dirty: bool,
    #[serde(skip)]
    pub(crate) savedata_dirty_paths: BTreeSet<PathBuf>,
    #[serde(skip)]
    pub(crate) savedata_revision: u64,
    #[serde(skip)]
    pub(crate) savedata_commit_pending: Option<u64>,
    #[serde(skip)]
    pub(crate) savedata_format_path: Option<PathBuf>,
    #[serde(skip)]
    link_counts: HashMap<u32, u32>,
    pub archives: HashMap<u64, OpenArchive>,
    pub next_archive: u64,
    /// the files, which a saved state keeps apart, see SavedFile.
    #[serde(skip)]
    pub files: HashMap<u32, OpenFile>,
    pub next_file: u32,
    pub directories: HashMap<u32, OpenDirectory>,
    pub next_directory: u32,
    pub priority: u32,
    /// the tick each medium, the game's and the SD card, is busy until. a
    /// medium reads one request after another.
    pub busy_until: [u64; 2],
}

impl Default for FsState {
    fn default() -> Self {
        FsState {
            user_dir: PathBuf::from("user"),
            preview: false,
            savedata_override: None,
            savedata_dirty: false,
            savedata_dirty_paths: BTreeSet::new(),
            savedata_revision: 0,
            savedata_commit_pending: None,
            savedata_format_path: None,
            link_counts: HashMap::new(),
            archives: HashMap::new(),
            next_archive: 0,
            files: HashMap::new(),
            next_file: 0,
            directories: HashMap::new(),
            next_directory: 0,
            busy_until: [0; 2],
            priority: 0,
        }
    }
}

impl FsState {
    pub fn set_savedata_override(&mut self, dir: Option<PathBuf>) -> Result<(), &'static str> {
        if self.open_savedata_handles() > 0 {
            return Err("cannot switch savedata while handles are open");
        }
        self.savedata_override = dir;
        self.savedata_dirty = false;
        self.savedata_dirty_paths.clear();
        self.savedata_commit_pending = None;
        self.savedata_format_path = None;
        Ok(())
    }

    pub fn savedata_override(&self) -> Option<&Path> {
        self.savedata_override.as_deref()
    }

    pub fn open_savedata_handles(&self) -> usize {
        let archives = self.archives.values().filter(|a| a.id == ARCHIVE_SAVEDATA).count();
        let files = self.open_savedata_file_handles();
        let dirs = self
            .directories
            .values()
            .filter(|d| d.host_path.as_deref().is_some_and(|p| self.is_savedata_handle_path(p)))
            .count();
        archives + files + dirs
    }

    pub fn savedata_revision(&self) -> u64 {
        self.savedata_revision
    }

    pub fn take_savedata_commit(&mut self) -> Option<u64> {
        self.savedata_commit_pending.take()
    }

    pub fn has_dirty_savedata(&self) -> bool {
        self.savedata_dirty
    }

    pub fn force_commit_savedata(&mut self) -> Result<Option<u64>, &'static str> {
        if self.preview || !self.savedata_dirty {
            return Ok(None);
        }
        self.commit_dirty_savedata()
            .map(Some)
            .map_err(|_| "failed to flush savedata")
    }

    fn savedata_archive(&self, program_id: u64) -> HostArchive {
        match &self.savedata_override {
            Some(dir) => HostArchive::at(dir.clone()),
            None => HostArchive::save_data(&self.user_dir, program_id),
        }
    }

    fn open_savedata_file_handles(&self) -> usize {
        self.files
            .values()
            .filter(|f| matches!(&f.backing, FileBacking::Host(p) if self.is_savedata_handle_path(p)))
            .count()
    }

    fn is_savedata_handle_path(&self, path: &Path) -> bool {
        let personal = self.user_dir.join("savedata");
        if path_is_under(path, &personal) {
            return true;
        }
        self.savedata_override
            .as_deref()
            .is_some_and(|root| path_is_under(path, root))
    }

    fn is_active_savedata_path(&self, path: &Path) -> bool {
        match self.savedata_override.as_deref() {
            Some(root) => path_is_under(path, root),
            None => path_is_under(path, &self.user_dir.join("savedata")),
        }
    }

    fn mark_savedata_dirty(&mut self, path: Option<PathBuf>) {
        self.savedata_dirty = true;
        if let Some(path) = path {
            self.savedata_dirty_paths.insert(path);
        }
    }

    fn commit_dirty_savedata(&mut self) -> Result<u64, ResultCode> {
        for path in &self.savedata_dirty_paths {
            if path.is_file() {
                host_archive::fsync_file(path).map_err(|error| {
                    log::error!("fs: fsync {path:?} failed: {error}");
                    host_archive::io_error_code(&error)
                })?;
            }
        }
        let format_path = self
            .savedata_format_path
            .clone()
            .or_else(|| self.savedata_override.as_ref().map(|d| HostArchive::at(d).format_path()));
        if let Some(fmt) = format_path {
            if fmt.is_file() {
                host_archive::fsync_file(&fmt).map_err(|error| {
                    log::error!("fs: fsync {fmt:?} failed: {error}");
                    host_archive::io_error_code(&error)
                })?;
            }
        }
        self.savedata_dirty = false;
        self.savedata_dirty_paths.clear();
        self.savedata_revision = self.savedata_revision.saturating_add(1);
        self.savedata_commit_pending = Some(self.savedata_revision);
        Ok(self.savedata_revision)
    }

    fn add_archive(&mut self, archive: OpenArchive) -> u64 {
        self.next_archive += 1;
        let handle = self.next_archive;
        self.archives.insert(handle, archive);
        handle
    }

    fn add_file(&mut self, file: OpenFile) -> u32 {
        self.next_file += 1;
        let id = self.next_file;
        self.files.insert(id, file);
        id
    }

    fn add_directory(&mut self, directory: OpenDirectory) -> u32 {
        self.next_directory += 1;
        let id = self.next_directory;
        self.directories.insert(id, directory);
        id
    }
}

pub(crate) fn normalize_lexical(path: &Path) -> PathBuf {
    let mut normalized = PathBuf::new();
    let mut stack: Vec<Component<'_>> = Vec::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                if matches!(stack.last(), Some(Component::Normal(_))) {
                    stack.pop();
                } else {
                    stack.push(component);
                }
            }
            _ => stack.push(component),
        }
    }
    for component in stack {
        match component {
            Component::Prefix(prefix) => {
                let raw = prefix.as_os_str().to_string_lossy();
                if let Some(stripped) = raw.strip_prefix(r"\\?\") {
                    normalized.push(stripped);
                } else {
                    normalized.push(prefix.as_os_str());
                }
            }
            _ => normalized.push(component.as_os_str()),
        }
    }
    normalized
}

fn component_eq(a: &Component<'_>, b: &Component<'_>) -> bool {
    #[cfg(windows)]
    {
        a.as_os_str()
            .to_string_lossy()
            .eq_ignore_ascii_case(&b.as_os_str().to_string_lossy())
    }
    #[cfg(not(windows))]
    {
        a == b
    }
}

pub(crate) fn path_is_under(path: &Path, root: &Path) -> bool {
    let norm_path = normalize_lexical(path);
    let norm_root = normalize_lexical(root);
    let mut p_iter = norm_path.components();
    for r in norm_root.components() {
        match p_iter.next() {
            Some(p) if component_eq(&p, &r) => {}
            _ => return false,
        }
    }
    !norm_root.as_os_str().is_empty()
}

pub(crate) fn same_lexical_path(a: &Path, b: &Path) -> bool {
    let norm_a = normalize_lexical(a);
    let norm_b = normalize_lexical(b);
    let mut iter_a = norm_a.components();
    let mut iter_b = norm_b.components();
    loop {
        match (iter_a.next(), iter_b.next()) {
            (Some(ca), Some(cb)) if component_eq(&ca, &cb) => {}
            (None, None) => return true,
            _ => return false,
        }
    }
}

pub fn handle(
    system: &mut System,
    buffer: &CommandBuffer,
    header: Header,
    target: &Target,
) -> bool {
    if system.services.fs.preview {
        let read = matches!(target, Target::Service { name, .. } if name == "FSFile") && header.command_id() == 0x0802;
        if !read {
            buffer.reply_error(&mut system.memory, header.command_id(), errors::FS_NOT_FORMATTED.0);
            return true;
        }
    }
    // file and directory sessions carry the object id in the session's
    // subhandle.
    if let Target::Service { name, subhandle } = target {
        match name.as_str() {
            "FSFile" => return file_command(system, buffer, header, *subhandle),
            "FSDirectory" => return directory_command(system, buffer, header, *subhandle),
            _ => {}
        }
    }
    user_command(system, buffer, header)
}

/// replies with nothing but result's code, success or not.
fn reply_result(system: &mut System, buffer: &CommandBuffer, command: u16, result: Result<(), ResultCode>) {
    match result {
        Ok(()) => buffer.reply(&mut system.memory, command, &[]),
        Err(code) => buffer.reply_error(&mut system.memory, command, code.0),
    }
}

/// reads an IPC path argument as raw bytes.
fn path_bytes(system: &mut System, size: u32, pointer: u32) -> Vec<u8> {
    let mut bytes = vec![0u8; size.min(0x400) as usize];
    system.memory.read_bytes(pointer, &mut bytes);
    bytes
}

/// the host directory behind a writable archive, whether or not it has
/// been created yet. None for archives that are not writable.
fn host_archive_for(system: &System, archive_id: u32, path: &[u8]) -> Option<HostArchive> {
    let base = &system.services.fs.user_dir;
    let word = |i: usize| {
        path.get(i..i + 4)
            .map_or(0, |b| u32::from_le_bytes(b.try_into().unwrap()))
    };
    match archive_id {
        ARCHIVE_SAVEDATA => Some(system.services.fs.savedata_archive(system.kernel.program_id)),
        // path, media type, then the 64-bit extra data id.
        ARCHIVE_EXTDATA | ARCHIVE_SHARED_EXTDATA => {
            let id = word(4) as u64 | ((word(8) as u64) << 32);
            Some(HostArchive::ext_data(base, id, archive_id == ARCHIVE_SHARED_EXTDATA))
        }
        ARCHIVE_SYSTEM_SAVEDATA => {
            let id = word(4) as u64 | ((word(0) as u64) << 32);
            Some(HostArchive::system_save_data(base, id))
        }
        ARCHIVE_SDMC => Some(HostArchive::sdmc(base)),
        _ => None,
    }
}

/// opens a writable archive, failing the way a console does when it was
/// never created, each kind has its own code, and titles tell "create it"
/// apart from "it is broken" by exactly which one comes back.
fn open_host_archive(system: &System, archive_id: u32, path: &[u8]) -> Result<HostArchive, ResultCode> {
    let archive = host_archive_for(system, archive_id, path).ok_or(errors::FS_NOT_FOUND)?;
    if archive_id == ARCHIVE_SDMC {
        // the SD card is simply there.
        let _ = std::fs::create_dir_all(archive.resolve("").unwrap_or_default());
        return Ok(archive);
    }
    let id = path.get(4..8).map_or(0, |b| u32::from_le_bytes(b.try_into().unwrap()));
    if archive_id == ARCHIVE_SHARED_EXTDATA && id == PLAY_COINS && !archive.exists() {
        make_play_coins(&archive)?;
    }
    if archive.exists() {
        return Ok(archive);
    }
    Err(match archive_id {
        ARCHIVE_EXTDATA => errors::FS_NOT_FOUND_INVALID_STATE,
        _ => errors::FS_NOT_FORMATTED,
    })
}

/// the shared extra data holding the play coins, which every console has
/// and titles open without ever creating it.
const PLAY_COINS: u32 = 0xF000_000B;

/// makes the play coins' extra data the way a console that never walked
/// anywhere has it, a magic, 42 coins, no steps and the date they were
/// last counted.
fn make_play_coins(archive: &HostArchive) -> Result<(), ResultCode> {
    archive.format(FormatInfo::default())?;
    let mut coins = Vec::with_capacity(20);
    coins.extend_from_slice(&0x4F00u32.to_le_bytes());
    coins.extend_from_slice(&42u16.to_le_bytes());
    coins.extend_from_slice(&[0; 10]);
    coins.extend_from_slice(&2014u16.to_le_bytes());
    coins.extend_from_slice(&[12, 29]);
    let file = archive.resolve("gamecoin.dat")?;
    std::fs::write(file, coins).map_err(|_| errors::FS_NOT_FORMATTED)
}

fn archive_entry(system: &System, handle: u64) -> Result<(u32, HostArchive), ResultCode> {
    match system.services.fs.archives.get(&handle) {
        Some(OpenArchive { id, host: Some(host), .. }) => Ok((*id, host.clone())),
        // read-only archives have nowhere to put anything.
        Some(_) => Err(errors::FS_UNEXPECTED_FILE_OR_DIRECTORY),
        None => Err(errors::FS_ARCHIVE_NOT_MOUNTED),
    }
}

/// the writable archive an archive handle refers to.
fn archive_of(system: &System, handle: u64) -> Result<HostArchive, ResultCode> {
    archive_entry(system, handle).map(|(_, host)| host)
}

fn user_command(system: &mut System, buffer: &CommandBuffer, header: Header) -> bool {
    let command = header.command_id();
    match command {
        // initialize / InitializeWithSdkVersion
        0x0801 | 0x0861 => {
            buffer.reply(&mut system.memory, command, &[]);
            true
        }

        // OpenFile(transaction, archive handle, path type, path size, flags,
        //          attributes, <path>)
        0x0802 => {
            let archive = read_u64(system, buffer, 2);
            let path_type = buffer.get(&mut system.memory, 4);
            let path_size = buffer.get(&mut system.memory, 5);
            let flags = buffer.get(&mut system.memory, 6);
            let path_ptr = buffer.get(&mut system.memory, 9);
            let open = system.services.fs.archives.get(&archive).cloned();

            let result = match open {
                Some(OpenArchive { id, host: Some(host), .. }) => {
                    if id == ARCHIVE_SAVEDATA {
                        system.services.fs.savedata_format_path = Some(host.format_path());
                    }
                    open_host_file(system, &host, path_type, path_size, path_ptr, flags)
                }
                Some(open) => {
                    open_file(system, open.id, open.ncch_path, path_type, path_size, path_ptr)
                        .ok_or(errors::FS_NOT_FOUND)
                }
                None => Err(errors::FS_ARCHIVE_NOT_MOUNTED),
            };
            reply_with_file(system, buffer, command, result);
            true
        }

        // OpenFileDirectly(transaction, archive id, archive path type,
        //   archive path size, file path type, file path size, flags,
        //   attributes, <archive path>, <file path>)
        0x0803 => {
            let archive_id = buffer.get(&mut system.memory, 2);
            let archive_path_size = buffer.get(&mut system.memory, 4);
            let file_path_type = buffer.get(&mut system.memory, 5);
            let file_path_size = buffer.get(&mut system.memory, 6);
            let flags = buffer.get(&mut system.memory, 7);
            let archive_path_ptr = buffer.get(&mut system.memory, 10);
            let file_path_ptr = buffer.get(&mut system.memory, 12);

            let archive_path = path_bytes(system, archive_path_size, archive_path_ptr);
            let result = if host_archive_for(system, archive_id, &archive_path).is_some() {
                open_host_archive(system, archive_id, &archive_path).and_then(|host| {
                    if archive_id == ARCHIVE_SAVEDATA {
                        system.services.fs.savedata_format_path = Some(host.format_path());
                    }
                    open_host_file(system, &host, file_path_type, file_path_size, file_path_ptr, flags)
                })
            } else {
                let ncch_path = if archive_id == ARCHIVE_NCCH {
                    NcchArchivePath::decode(system, archive_path_size, archive_path_ptr)
                } else {
                    None
                };
                open_file(system, archive_id, ncch_path, file_path_type, file_path_size, file_path_ptr)
                    .ok_or(errors::FS_NOT_FOUND)
            };
            reply_with_file(system, buffer, command, result);
            true
        }

        // DeleteFile / DeleteDirectory / DeleteDirectoryRecursively
        //   (transaction, archive handle, path type, path size, <path>)
        0x0804 | 0x0806 | 0x0807 => {
            let archive = read_u64(system, buffer, 2);
            let path_type = buffer.get(&mut system.memory, 4);
            let path_size = buffer.get(&mut system.memory, 5);
            let path_ptr = buffer.get(&mut system.memory, 7);
            let path = decode_path(system, path_type, path_size, path_ptr);
            let result = archive_entry(system, archive).and_then(|(id, host)| {
                let resolved = host.resolve(&path).ok();
                let res = match command {
                    0x0804 => host.delete_file(&path),
                    _ => host.delete_directory(&path, command == 0x0807),
                };
                if res.is_ok()
                    && (id == ARCHIVE_SAVEDATA
                        || resolved
                            .as_deref()
                            .is_some_and(|p| system.services.fs.is_active_savedata_path(p)))
                {
                    system
                        .services
                        .fs
                        .mark_savedata_dirty(if command == 0x0804 { resolved } else { None });
                }
                res
            });
            log::debug!("fs: delete '{path}' (command 0x{command:04X}) -> {result:?}");
            reply_result(system, buffer, command, result);
            true
        }

        // RenameFile / RenameDirectory(transaction, source archive, source
        //   path type, source path size, destination archive, destination
        //   path type, destination path size, <source>, <destination>)
        0x0805 | 0x080A => {
            let source_archive = read_u64(system, buffer, 2);
            let source_type = buffer.get(&mut system.memory, 4);
            let source_size = buffer.get(&mut system.memory, 5);
            let dest_archive = read_u64(system, buffer, 6);
            let dest_type = buffer.get(&mut system.memory, 8);
            let dest_size = buffer.get(&mut system.memory, 9);
            let source_ptr = buffer.get(&mut system.memory, 11);
            let dest_ptr = buffer.get(&mut system.memory, 13);
            let source = decode_path(system, source_type, source_size, source_ptr);
            let dest = decode_path(system, dest_type, dest_size, dest_ptr);
            let dest_is_savedata = system
                .services
                .fs
                .archives
                .get(&dest_archive)
                .is_some_and(|a| a.id == ARCHIVE_SAVEDATA);
            // renames only ever happen within one archive.
            let result = archive_entry(system, source_archive).and_then(|(id, host)| {
                let resolved_dest = host.resolve(&dest).ok();
                let res = if command == 0x0805 {
                    host.rename_file(&source, &dest)
                } else {
                    host.rename_directory(&source, &dest)
                };
                if res.is_ok()
                    && (id == ARCHIVE_SAVEDATA
                        || dest_is_savedata
                        || resolved_dest
                            .as_deref()
                            .is_some_and(|p| system.services.fs.is_active_savedata_path(p)))
                {
                    system
                        .services
                        .fs
                        .mark_savedata_dirty(if command == 0x0805 { resolved_dest } else { None });
                }
                res
            });
            log::debug!("fs: rename '{source}' -> '{dest}' -> {result:?}");
            reply_result(system, buffer, command, result);
            true
        }

        // CreateFile(transaction, archive handle, path type, path size,
        //   attributes, size u64, <path>)
        0x0808 => {
            let archive = read_u64(system, buffer, 2);
            let path_type = buffer.get(&mut system.memory, 4);
            let path_size = buffer.get(&mut system.memory, 5);
            let size = read_u64(system, buffer, 7);
            let path_ptr = buffer.get(&mut system.memory, 10);
            let path = decode_path(system, path_type, path_size, path_ptr);
            let result = archive_entry(system, archive).and_then(|(id, host)| {
                let resolved = host.resolve(&path).ok();
                let res = host.create_file(&path, size);
                if res.is_ok()
                    && (id == ARCHIVE_SAVEDATA
                        || resolved
                            .as_deref()
                            .is_some_and(|p| system.services.fs.is_active_savedata_path(p)))
                {
                    system.services.fs.mark_savedata_dirty(resolved);
                }
                res
            });
            log::debug!("fs: create file '{path}' of 0x{size:X} bytes -> {result:?}");
            reply_result(system, buffer, command, result);
            true
        }

        // CreateDirectory(transaction, archive handle, path type, path
        //   size, attributes, <path>)
        0x0809 => {
            let archive = read_u64(system, buffer, 2);
            let path_type = buffer.get(&mut system.memory, 4);
            let path_size = buffer.get(&mut system.memory, 5);
            let path_ptr = buffer.get(&mut system.memory, 8);
            let path = decode_path(system, path_type, path_size, path_ptr);
            let result = archive_entry(system, archive).and_then(|(id, host)| {
                let resolved = host.resolve(&path).ok();
                let res = host.create_directory(&path);
                if res.is_ok()
                    && (id == ARCHIVE_SAVEDATA
                        || resolved
                            .as_deref()
                            .is_some_and(|p| system.services.fs.is_active_savedata_path(p)))
                {
                    system.services.fs.mark_savedata_dirty(None);
                }
                res
            });
            log::debug!("fs: create directory '{path}' -> {result:?}");
            reply_result(system, buffer, command, result);
            true
        }

        // OpenDirectory(archive handle, path type, path size, <path>)
        0x080B => {
            let archive = read_u64(system, buffer, 1);
            let path_type = buffer.get(&mut system.memory, 3);
            let path_size = buffer.get(&mut system.memory, 4);
            let path_ptr = buffer.get(&mut system.memory, 6);
            let path = decode_path(system, path_type, path_size, path_ptr);
            match archive_of(system, archive).and_then(|host| {
                let host_path = host.resolve(&path)?;
                let entries = host.list(&path)?;
                Ok((host_path, entries))
            }) {
                Ok((host_path, entries)) => {
                    log::debug!("fs: opened directory '{path}' ({} entries)", entries.len());
                    let id = system.services.fs.add_directory(OpenDirectory {
                        entries,
                        cursor: 0,
                        host_path: Some(host_path),
                    });
                    let handle = make_session(system, "FSDirectory", id);
                    buffer.reply_with_handle(&mut system.memory, command, handle);
                }
                Err(code) => {
                    log::debug!("fs: directory '{path}' -> {code:?}");
                    buffer.reply_error(&mut system.memory, command, code.0);
                }
            }
            true
        }

        // OpenArchive(archive id, path type, path size, <path>)
        0x080C => {
            let archive_id = buffer.get(&mut system.memory, 1);
            let path_size = buffer.get(&mut system.memory, 3);
            let path_ptr = buffer.get(&mut system.memory, 5);
            let path = path_bytes(system, path_size, path_ptr);

            let host = if host_archive_for(system, archive_id, &path).is_some() {
                match open_host_archive(system, archive_id, &path) {
                    Ok(host) => Some(host),
                    Err(code) => {
                        log::debug!("fs: archive 0x{archive_id:08X} {path:02X?} -> {code:?}");
                        buffer.reply_error(&mut system.memory, command, code.0);
                        return true;
                    }
                }
            } else {
                None
            };
            let ncch_path = if archive_id == ARCHIVE_NCCH {
                NcchArchivePath::decode(system, path_size, path_ptr)
            } else {
                None
            };
            if archive_id == ARCHIVE_SAVEDATA {
                if let Some(ref host) = host {
                    system.services.fs.savedata_format_path = Some(host.format_path());
                }
            }
            let handle = system.services.fs.add_archive(OpenArchive {
                id: archive_id,
                ncch_path,
                host,
            });
            log::debug!("fs: opened archive 0x{archive_id:08X} -> {handle}");
            buffer.set(&mut system.memory, 0, Header::new(command, 3, 0).0);
            buffer.set(&mut system.memory, 1, 0);
            buffer.set(&mut system.memory, 2, handle as u32);
            buffer.set(&mut system.memory, 3, (handle >> 32) as u32);
            true
        }

        // ControlArchive(archive handle, action, input size, output size,
        //   <input>, <output>).
        0x080D => {
            let archive = read_u64(system, buffer, 1);
            let action = buffer.get(&mut system.memory, 3);
            let descriptors: Vec<u32> = (6..10).map(|i| buffer.get(&mut system.memory, i)).collect();
            let mut result_code = 0u32;
            if action == 0
                && !system.services.fs.preview
                && system
                    .services
                    .fs
                    .archives
                    .get(&archive)
                    .is_some_and(|a| a.id == ARCHIVE_SAVEDATA)
                && system.services.fs.savedata_dirty
            {
                if let Err(code) = system.services.fs.commit_dirty_savedata() {
                    result_code = code.0;
                }
            }
            buffer.set(&mut system.memory, 0, Header::new(command, 1, 4).0);
            buffer.set(&mut system.memory, 1, result_code);
            for (i, word) in descriptors.into_iter().enumerate() {
                buffer.set(&mut system.memory, 2 + i as u32, word);
            }
            true
        }

        // CloseArchive
        0x080E => {
            let archive = read_u64(system, buffer, 1);
            system.services.fs.archives.remove(&archive);
            buffer.reply(&mut system.memory, command, &[]);
            true
        }

        // FormatThisUserSaveData(block size, directories, files, directory
        //   buckets, file buckets, duplicate data)
        0x080F => {
            let info = FormatInfo {
                total_size: buffer.get(&mut system.memory, 1).wrapping_mul(512),
                directories: buffer.get(&mut system.memory, 2),
                files: buffer.get(&mut system.memory, 3),
                duplicate_data: buffer.get(&mut system.memory, 6) & 0xFF != 0,
            };
            let archive = system.services.fs.savedata_archive(system.kernel.program_id);
            let result = archive.format(info);
            if result.is_ok() {
                system.services.fs.savedata_format_path = Some(archive.format_path());
                system.services.fs.savedata_dirty_paths.clear();
                system.services.fs.savedata_dirty = true;
            }
            reply_result(system, buffer, command, result);
            true
        }

        // FormatSaveData(archive id, path type, path size, block size,
        //   directories, files, directory buckets, file buckets, duplicate
        //   data, <path>)
        0x084C => {
            let archive_id = buffer.get(&mut system.memory, 1);
            let path_size = buffer.get(&mut system.memory, 3);
            let info = FormatInfo {
                total_size: buffer.get(&mut system.memory, 4).wrapping_mul(512),
                directories: buffer.get(&mut system.memory, 5),
                files: buffer.get(&mut system.memory, 6),
                duplicate_data: buffer.get(&mut system.memory, 9) & 0xFF != 0,
            };
            let path_ptr = buffer.get(&mut system.memory, 11);
            let path = path_bytes(system, path_size, path_ptr);
            let result = match host_archive_for(system, archive_id, &path) {
                Some(archive) if archive_id == ARCHIVE_SAVEDATA => {
                    let res = archive.format(info);
                    if res.is_ok() {
                        system.services.fs.savedata_format_path = Some(archive.format_path());
                        system.services.fs.savedata_dirty_paths.clear();
                        system.services.fs.savedata_dirty = true;
                    }
                    res
                }
                _ => Err(errors::FS_INVALID_PATH),
            };
            log::debug!("fs: format archive 0x{archive_id:08X} with {info:?} -> {result:?}");
            reply_result(system, buffer, command, result);
            true
        }

        // GetFreeBytes(archive handle) -> u64. Plenty.
        0x0812 => {
            let free: u64 = 512 * 1024 * 1024;
            buffer.reply(&mut system.memory, command, &[free as u32, (free >> 32) as u32]);
            true
        }

        // GetCardType, a CTR card.
        0x0813 => {
            buffer.reply(&mut system.memory, command, &[0]);
            true
        }

        // GetSdmcArchiveResource / GetNandArchiveResource /
        // GetArchiveResource(media type), sector size, cluster size, total
        // and free clusters.
        0x0814 | 0x0815 | 0x0849 => {
            buffer.reply(&mut system.memory, command, &[0x200, 0x4000, 0x8_0000, 0x8_0000]);
            true
        }

        // IsSdmcDetected / IsSdmcWritable / CardSlotIsInserted
        0x0817 | 0x0818 | 0x0821 => {
            buffer.reply(&mut system.memory, command, &[1]);
            true
        }

        // CheckAuthorityToAccessExtSaveData, yes.
        0x083D => {
            buffer.reply(&mut system.memory, command, &[1]);
            true
        }

        // AbnegateAccessRight / SetArchivePriority / SetFsCompatibilityInfo
        0x0840 | 0x085A | 0x085D => {
            buffer.reply(&mut system.memory, command, &[]);
            true
        }

        // GetFormatInfo(archive id, path type, path size, <path>) -> total
        // size, directories, files, duplicate data
        0x0845 => {
            let archive_id = buffer.get(&mut system.memory, 1);
            let path_size = buffer.get(&mut system.memory, 3);
            let path_ptr = buffer.get(&mut system.memory, 5);
            let path = path_bytes(system, path_size, path_ptr);
            match host_archive_for(system, archive_id, &path).and_then(|a| a.format_info()) {
                Some(info) => buffer.reply(
                    &mut system.memory,
                    command,
                    &[info.total_size, info.directories, info.files, info.duplicate_data as u32],
                ),
                None => {
                    log::debug!("fs: format info of archive 0x{archive_id:08X}: not formatted");
                    buffer.reply_error(&mut system.memory, command, errors::FS_NOT_FORMATTED.0);
                }
            }
            true
        }

        // CreateExtSaveData(media type, id low, id high, unknown,
        //   directories, files, size limit u64, icon size, <icon>)
        0x0851 => {
            let path: Vec<u8> = (1..4)
                .flat_map(|i| buffer.get(&mut system.memory, i).to_le_bytes())
                .collect();
            let info = FormatInfo {
                total_size: 0,
                directories: buffer.get(&mut system.memory, 5),
                files: buffer.get(&mut system.memory, 6),
                duplicate_data: false,
            };
            let icon_descriptor = buffer.get(&mut system.memory, 10);
            let icon_ptr = buffer.get(&mut system.memory, 11);
            let result = match host_archive_for(system, ARCHIVE_EXTDATA, &path) {
                // creating extra data that is already there leaves its
                // contents alone.
                Some(archive) if archive.exists() => Ok(()),
                Some(archive) => archive.format(info),
                None => Err(errors::FS_INVALID_PATH),
            };
            log::debug!("fs: create extra data {path:02X?} -> {result:?}");
            buffer.set(&mut system.memory, 0, Header::new(command, 1, 2).0);
            buffer.set(&mut system.memory, 1, result.err().map_or(0, |code| code.0));
            buffer.set(&mut system.memory, 2, icon_descriptor);
            buffer.set(&mut system.memory, 3, icon_ptr);
            true
        }

        // DeleteExtSaveData(media type, id low, id high, unknown)
        0x0852 => {
            let path: Vec<u8> = (1..4)
                .flat_map(|i| buffer.get(&mut system.memory, i).to_le_bytes())
                .collect();
            let result = host_archive_for(system, ARCHIVE_EXTDATA, &path)
                .ok_or(errors::FS_INVALID_PATH)
                .and_then(|archive| archive.delete());
            reply_result(system, buffer, command, result);
            true
        }

        // SetPriority / GetPriority
        0x0862 => {
            system.services.fs.priority = buffer.get(&mut system.memory, 1);
            buffer.reply(&mut system.memory, command, &[]);
            true
        }
        0x0863 => {
            let priority = system.services.fs.priority;
            buffer.reply(&mut system.memory, command, &[priority]);
            true
        }

        // SetThisSaveDataSecureValue(slot, value) / GetThisSaveDataSecureValue
        // (slot) -> exists, on a game card, value. the value only keeps a
        // save from being swapped for an older one, which nothing here
        // checks, and a title finding none takes the save as it is, the
        // Pokémon games that set one when saving among them
        0x086E => {
            buffer.reply(&mut system.memory, command, &[]);
            true
        }
        0x086F => {
            buffer.reply(&mut system.memory, command, &[0, 0, 0, 0]);
            true
        }

        _ => false,
    }
}

/// opens a file inside a writable archive.
fn open_host_file(
    system: &mut System,
    host: &HostArchive,
    path_type: u32,
    path_size: u32,
    path_ptr: u32,
    flags: u32,
) -> Result<u32, ResultCode> {
    let path = decode_path(system, path_type, path_size, path_ptr);
    let result = host.open_file(&path, flags & OPEN_CREATE != 0);
    log::debug!("fs: open '{path}' (flags {flags:#X}) -> {:?}", result.as_ref().map(|_| ()));
    let host_path = result?;
    Ok(system.services.fs.add_file(OpenFile {
        path,
        backing: FileBacking::Host(host_path),
    }))
}

fn reply_with_file(
    system: &mut System,
    buffer: &CommandBuffer,
    command: u16,
    result: Result<u32, ResultCode>,
) {
    match result {
        Ok(id) => {
            let handle = make_session(system, "FSFile", id);
            buffer.reply_with_handle(&mut system.memory, command, handle);
        }
        Err(code) => buffer.reply_error(&mut system.memory, command, code.0),
    }
}

/// commands sent to a file session.
fn file_command(
    system: &mut System,
    buffer: &CommandBuffer,
    header: Header,
    file_id: u32,
) -> bool {
    let command = header.command_id();
    if log::log_enabled!(log::Level::Trace) {
        let name = system
            .services
            .fs
            .files
            .get(&file_id)
            .map(|f| f.path.clone())
            .unwrap_or_else(|| "<closed>".into());
        log::trace!("fs: file {file_id} ('{name}') command 0x{command:04X}");
    }
    let backing = system.services.fs.files.get(&file_id).map(|f| f.backing.clone());
    match command {
        // read(offset u64, size, <mapped buffer>)
        0x0802 => {
            let offset = read_u64(system, buffer, 1);
            let size = buffer.get(&mut system.memory, 3);
            let dest = buffer.get(&mut system.memory, 5);
            log::trace!("fs: file {file_id} read offset 0x{offset:X} size 0x{size:X}");

            let read = read_file(system, file_id, offset, size, dest);
            buffer.set(&mut system.memory, 0, Header::new(command, 2, 2).0);
            buffer.set(&mut system.memory, 1, 0);
            buffer.set(&mut system.memory, 2, read);
            buffer.set(&mut system.memory, 3, (size << 4) | 0xC);
            buffer.set(&mut system.memory, 4, dest);
            // the thread waits as long as the console would take, after the
            // reads the medium is still busy with
            let medium = match &backing {
                Some(FileBacking::Host(_)) => 1,
                _ => 0,
            };
            let tick = system.cpu.cycles;
            let busy = &mut system.services.fs.busy_until[medium];
            *busy = (*busy).max(tick) + nanos_to_ticks(read_delay(read));
            let wait = *busy - tick;
            system.kernel.sleep_current(wait, tick);
            true
        }
        // write(offset u64, size, flags, <mapped buffer>)
        0x0803 => {
            let offset = read_u64(system, buffer, 1);
            let size = buffer.get(&mut system.memory, 3);
            let source = buffer.get(&mut system.memory, 6);

            let (result_code, written) = match backing {
                Some(FileBacking::Host(path)) => {
                    let mut data = vec![0u8; size as usize];
                    system.memory.read_bytes(source, &mut data);
                    match host_archive::write_at_checked(&path, offset, &data) {
                        Ok(n) => {
                            if system.services.fs.is_active_savedata_path(&path) {
                                system.services.fs.mark_savedata_dirty(Some(path));
                            }
                            (0, n as u32)
                        }
                        Err(code) => (code.0, 0),
                    }
                }
                // anything else is read-only, the ROM image and the
                // generated system archives have nowhere to put writes.
                _ => (0, 0),
            };

            buffer.set(&mut system.memory, 0, Header::new(command, 2, 2).0);
            buffer.set(&mut system.memory, 1, result_code);
            buffer.set(&mut system.memory, 2, written);
            buffer.set(&mut system.memory, 3, (size << 4) | 0xA);
            buffer.set(&mut system.memory, 4, source);
            true
        }
        // GetSize -> u64
        0x0804 => {
            let size = backing.map_or(0, |b| b.size());
            buffer.reply(
                &mut system.memory,
                command,
                &[size as u32, (size >> 32) as u32],
            );
            true
        }
        // SetSize(size u64)
        0x0805 => {
            let size = read_u64(system, buffer, 1);
            let result = match backing {
                Some(FileBacking::Host(path)) => {
                    let res = host_archive::set_size(&path, size);
                    if res.is_ok() && system.services.fs.is_active_savedata_path(&path) {
                        system.services.fs.mark_savedata_dirty(Some(path));
                    }
                    res
                }
                _ => Ok(()),
            };
            reply_result(system, buffer, command, result);
            true
        }
        // GetAttributes, an ordinary file.
        0x0806 => {
            buffer.reply(&mut system.memory, command, &[0]);
            true
        }
        // close
        0x0808 => {
            let remaining = match system.services.fs.link_counts.get_mut(&file_id) {
                Some(count) if *count > 1 => {
                    *count -= 1;
                    *count
                }
                _ => {
                    system.services.fs.link_counts.remove(&file_id);
                    0
                }
            };
            let mut result = Ok(());
            if remaining == 0 {
                if let Some(removed) = system.services.fs.files.remove(&file_id) {
                    if let FileBacking::Host(path) = removed.backing {
                        if system.services.fs.is_savedata_handle_path(&path)
                            && !system.services.fs.preview
                            && system.services.fs.savedata_dirty
                            && system.services.fs.open_savedata_file_handles() == 0
                        {
                            result = system.services.fs.commit_dirty_savedata().map(|_| ());
                        }
                    }
                }
            }
            reply_result(system, buffer, command, result);
            true
        }
        // Flush
        0x0809 => {
            let result = match backing {
                Some(FileBacking::Host(path)) => host_archive::fsync_file(&path).map_err(|error| {
                    log::error!("fs: flush {path:?} failed: {error}");
                    host_archive::io_error_code(&error)
                }),
                _ => Ok(()),
            };
            reply_result(system, buffer, command, result);
            true
        }
        // SetAttributes / SetPriority
        0x0807 | 0x080A => {
            buffer.reply(&mut system.memory, command, &[]);
            true
        }
        // GetPriority
        0x080B => {
            buffer.reply(&mut system.memory, command, &[0]);
            true
        }
        // OpenLinkFile, hand back another session onto the same file.
        0x080C => {
            if !system.services.fs.files.contains_key(&file_id) {
                buffer.reply_error(&mut system.memory, command, errors::INVALID_HANDLE.0);
                return true;
            }
            *system.services.fs.link_counts.entry(file_id).or_insert(1) += 1;
            let handle = make_session(system, "FSFile", file_id);
            buffer.reply_with_handle(&mut system.memory, command, handle);
            true
        }
        _ => false,
    }
}

/// commands sent to a directory session.
fn directory_command(
    system: &mut System,
    buffer: &CommandBuffer,
    header: Header,
    directory_id: u32,
) -> bool {
    let command = header.command_id();
    match command {
        // read(count, <mapped buffer>) -> entries read
        0x0801 => {
            let count = buffer.get(&mut system.memory, 1);
            let descriptor = buffer.get(&mut system.memory, 2);
            let dest = buffer.get(&mut system.memory, 3);
            let entries: Vec<DirectoryEntry> = match system.services.fs.directories.get_mut(&directory_id) {
                Some(directory) => {
                    let end = (directory.cursor + count as usize).min(directory.entries.len());
                    let batch = directory.entries[directory.cursor..end].to_vec();
                    directory.cursor = end;
                    batch
                }
                None => Vec::new(),
            };
            for (i, entry) in entries.iter().enumerate() {
                let raw = encode_directory_entry(entry);
                system.write_from_service(dest + i as u32 * DIRECTORY_ENTRY_SIZE, &raw);
            }
            buffer.set(&mut system.memory, 0, Header::new(command, 2, 2).0);
            buffer.set(&mut system.memory, 1, 0);
            buffer.set(&mut system.memory, 2, entries.len() as u32);
            buffer.set(&mut system.memory, 3, descriptor);
            buffer.set(&mut system.memory, 4, dest);
            true
        }
        // close
        0x0802 => {
            system.services.fs.directories.remove(&directory_id);
            buffer.reply(&mut system.memory, command, &[]);
            true
        }
        _ => false,
    }
}

/// lays out one directory entry the way FSDir:Read returns them, the
/// UTF-16 name, an 8.3 short name and extension, flags, and the size.
fn encode_directory_entry(entry: &DirectoryEntry) -> [u8; DIRECTORY_ENTRY_SIZE as usize] {
    let mut raw = [0u8; DIRECTORY_ENTRY_SIZE as usize];
    for (i, unit) in entry.name.encode_utf16().take(0x105).enumerate() {
        raw[i * 2..i * 2 + 2].copy_from_slice(&unit.to_le_bytes());
    }
    let (stem, extension) = match entry.name.rsplit_once('.') {
        Some((stem, extension)) if !entry.is_directory => (stem, extension),
        _ => (entry.name.as_str(), ""),
    };
    for (i, byte) in stem.bytes().take(8).enumerate() {
        raw[0x20C + i] = byte.to_ascii_uppercase();
    }
    for (i, byte) in extension.bytes().take(3).enumerate() {
        raw[0x216 + i] = byte.to_ascii_uppercase();
    }
    raw[0x21A] = 1;
    raw[0x21C] = entry.is_directory as u8;
    raw[0x21E] = !entry.is_directory as u8;
    raw[0x220..0x228].copy_from_slice(&entry.size.to_le_bytes());
    raw
}

fn read_u64(system: &mut System, buffer: &CommandBuffer, index: u32) -> u64 {
    let low = buffer.get(&mut system.memory, index) as u64;
    let high = buffer.get(&mut system.memory, index + 1) as u64;
    low | (high << 32)
}

/// creates the session object a file or directory is reached through.
fn make_session(system: &mut System, service: &str, id: u32) -> u32 {
    let object = system
        .kernel
        .objects
        .insert(KObject::ClientSession(ClientSession {
            service: service.into(),
            subhandle: id,
        }));
    system
        .kernel
        .handles
        .create(&mut system.kernel.objects, object, service)
}

/// opens a file in one of the read-only archives, the title's own NCCH
/// and the system's shared data.
fn open_file(
    system: &mut System,
    archive_id: u32,
    archive_path: Option<NcchArchivePath>,
    path_type: u32,
    path_size: u32,
    path_ptr: u32,
) -> Option<u32> {
    match archive_id {
        ARCHIVE_SELF_NCCH => open_self_ncch(system, path_type, path_size, path_ptr),
        ARCHIVE_NCCH if path_type == PATH_BINARY && path_size >= 12 => {
            use zakuro_cpu::Bus;
            let access_type = system.memory.read32(path_ptr);
            if access_type != 0 {
                log::warn!("fs: NCCH archive access type {access_type} is not implemented");
                return None;
            }

            // the media type in the *archive* path decides what this is, a game
            // reaching into its own cartridge, or, far more often, a read of
            // one of the system's shared data archives on NAND, which has
            // nothing to do with this title's content.
            let archive_path = archive_path.unwrap_or_default();
            match archive_path.media_type {
                MEDIA_NAND => open_system_archive(system, archive_path),
                MEDIA_GAMECARD => {
                    let kind = system.memory.read32(path_ptr + 8);
                    open_ncch_kind(system, kind)
                }
                MEDIA_SDMC => {
                    let content_index = system.memory.read32(path_ptr + 4) as u16;
                    let kind = system.memory.read32(path_ptr + 8);
                    let title_id = (archive_path.high_program_id as u64) << 32 | archive_path.low_program_id as u64;
                    open_sd_title(system, title_id, content_index, kind)
                }
                other => {
                    log::warn!(
                        "fs: NCCH archive media type {other} is not implemented ({:08X}{:08X})",
                        archive_path.high_program_id,
                        archive_path.low_program_id
                    );
                    None
                }
            }
        }
        other => {
            log::warn!("fs: unknown archive 0x{other:08X}");
            None
        }
    }
}

fn open_self_ncch(
    system: &mut System,
    path_type: u32,
    path_size: u32,
    path_ptr: u32,
) -> Option<u32> {
    // a binary path selects which part of the NCCH, an empty path means RomFS.
    let kind = if path_type == PATH_BINARY && path_size >= 4 {
        use zakuro_cpu::Bus;
        system.memory.read32(path_ptr)
    } else {
        SELF_NCCH_ROMFS
    };

    open_ncch_kind(system, kind)
}

/// opens one of the system's shared data archives on NAND.
fn open_system_archive(system: &mut System, path: NcchArchivePath) -> Option<u32> {
    let Some(name) = path.system_file_name() else {
        log::warn!(
            "fs: unknown NAND shared archive {:08X}/{:08X}",
            path.high_program_id,
            path.low_program_id
        );
        return None;
    };

    let data = system_archive_data(path, system.config.data_dir.as_deref());
    log::debug!("fs: opened the system's {name} ({} bytes)", data.len());
    Some(system.services.fs.add_file(OpenFile {
        path: format!("nand:/{name}"),
        backing: FileBacking::Memory(data),
    }))
}

/// stand-in contents for a shared data archive.
fn system_archive_data(path: NcchArchivePath, data_dir: Option<&std::path::Path>) -> Vec<u8> {
    use crate::services::system_archives;
    match (path.high_program_id, path.low_program_id) {
        (SHARED_DATA_ARCHIVE, SYSTEM_FILE_REGION_MANIFEST) => system_archives::region_manifest(),
        (SYSTEM_DATA_ARCHIVE, SYSTEM_FILE_BAD_WORD_LIST) => system_archives::bad_word_list(),
        (SHARED_DATA_ARCHIVE, SYSTEM_FILE_MII_DATA) => system_archives::mii_data(data_dir),
        _ => Vec::new(),
    }
}

fn open_ncch_kind(system: &mut System, kind: u32) -> Option<u32> {
    let title = system.title.as_ref()?;
    match kind {
        // the update's RomFS, which a game opens besides its own, its own
        // when there is no update
        SELF_NCCH_ROMFS | SELF_NCCH_UPDATE_ROMFS => {
            let update = title.update().filter(|_| kind == SELF_NCCH_UPDATE_ROMFS);
            let (backing, path) = match update {
                Some(update) => (romfs_backing(&update.title)?, "patch:/"),
                None => (romfs_backing(title)?, "romfs:/"),
            };
            log::debug!("fs: opened {path}, {} MiB", backing.size() / (1024 * 1024));
            Some(system.services.fs.add_file(OpenFile { path: path.into(), backing }))
        }
        SELF_NCCH_CODE | SELF_NCCH_EXEFS => {
            let data = title.exefs_file(".code")?.to_vec();
            Some(system.services.fs.add_file(OpenFile {
                path: "exefs:/.code".into(),
                backing: FileBacking::Memory(data),
            }))
        }
        other => {
            log::warn!("fs: SelfNCCH path type {other} is not implemented");
            None
        }
    }
}

/// what a title's RomFS reads through, with its mods over it when it has
/// any.
fn romfs_backing(title: &zakuro_fs::Title) -> Option<FileBacking> {
    if let Some(layered) = title.layered.clone() {
        return Some(FileBacking::Layered(layered, title.shared_image()));
    }
    let romfs = title.romfs.as_ref()?;
    // from level 3 to the end of the RomFS
    let end = title.ncch_offset() + title.ncch.romfs_offset + title.ncch.romfs_size;
    Some(FileBacking::RomImage { image: title.shared_image(), offset: romfs.base, size: end.saturating_sub(romfs.base) })
}

/// opens a title on the SD card through the NCCH archive, the game itself
/// installed from a CIA, its update, or the content of an index of its DLC.
fn open_sd_title(system: &mut System, title_id: u64, content_index: u16, kind: u32) -> Option<u32> {
    let title = system.title.as_ref()?;
    if title_id == title.program_id() {
        return open_ncch_kind(system, kind);
    }
    if title.update().is_some_and(|update| update.title_id == title_id) {
        return open_ncch_kind(system, if kind == SELF_NCCH_ROMFS { SELF_NCCH_UPDATE_ROMFS } else { kind });
    }
    let Some(dlc) = system.dlc.iter().find(|dlc| dlc.title_id == title_id) else {
        log::warn!("fs: {title_id:016X} is not on the SD card");
        return None;
    };
    if kind != SELF_NCCH_ROMFS {
        log::warn!("fs: DLC {title_id:016X} opened as path type {kind}, which DLC does not have");
        return None;
    }
    let Some((offset, size)) = dlc.romfs(content_index) else {
        log::warn!("fs: DLC {title_id:016X} has no content {content_index}");
        return None;
    };
    let image = dlc.image();
    log::debug!("fs: opened DLC {title_id:016X} content {content_index}, {} KiB", size / 1024);
    Some(system.services.fs.add_file(OpenFile {
        path: format!("dlc:/{content_index}"),
        backing: FileBacking::RomImage { image, offset, size },
    }))
}

/// how long a read of length bytes takes on the console, in nanoseconds,
/// the numbers Citra measured reading a game card on an Old 3DS. titles
/// that load on a worker thread count on their other threads getting
/// ahead meanwhile, Animal Crossing runs out of memory when a load is
/// done before it asks.
fn read_delay(length: u32) -> u64 {
    (u64::from(length) * 94 + 582_778).max(663_124)
}

fn read_file(system: &mut System, file_id: u32, offset: u64, size: u32, dest: u32) -> u32 {
    let Some(file) = system.services.fs.files.get(&file_id).cloned() else {
        return 0;
    };

    match file.backing {
        FileBacking::RomImage {
            image,
            offset: base,
            size: total,
        } => {
            if offset >= total {
                return 0;
            }
            let count = (size as u64).min(total - offset) as usize;
            let start = (base + offset) as usize;
            let Some(slice) = image.data().get(start..start + count) else {
                log::warn!("fs: read past the end of the ROM image");
                return 0;
            };
            // copying through a temporary keeps the borrow of title from
            // overlapping the mutable borrow of memory.
            let data = slice.to_vec();
            system.write_from_service(dest, &data);
            count as u32
        }
        FileBacking::Host(path) => {
            let mut data = vec![0u8; size as usize];
            let count = host_archive::read_at(&path, offset, &mut data);
            system.write_from_service(dest, &data[..count]);
            count as u32
        }
        FileBacking::Memory(data) => {
            if offset >= data.len() as u64 {
                return 0;
            }
            let start = offset as usize;
            let count = (size as usize).min(data.len() - start);
            system.write_from_service(dest, &data[start..start + count]);
            count as u32
        }
        FileBacking::Layered(layered, image) => {
            let mut data = vec![0u8; (size as u64).min(layered.len().saturating_sub(offset)) as usize];
            let count = layered.read(image.data(), offset, &mut data);
            system.write_from_service(dest, &data[..count]);
            count as u32
        }
    }
}

fn decode_path(system: &mut System, path_type: u32, path_size: u32, path_ptr: u32) -> String {
    match path_type {
        PATH_ASCII => system.memory.read_cstring(path_ptr, path_size as usize),
        PATH_UTF16 => {
            let mut bytes = vec![0u8; path_size as usize];
            system.memory.read_bytes(path_ptr, &mut bytes);
            let units: Vec<u16> = bytes
                .as_chunks::<2>().0.iter()
                .map(|c| u16::from_le_bytes([c[0], c[1]]))
                .take_while(|&u| u != 0)
                .collect();
            String::from_utf16_lossy(&units)
        }
        PATH_EMPTY => String::new(),
        PATH_BINARY => {
            let mut bytes = vec![0u8; path_size.min(64) as usize];
            system.memory.read_bytes(path_ptr, &mut bytes);
            format!("<binary {bytes:02X?}>")
        }
        _ => "<invalid>".into(),
    }
}

/// kept so the descriptor helper stays in scope for the mapped-buffer replies
/// above, which build their descriptors by hand.
pub const _MAPPED_BUFFER_RW: u32 = Descriptor::static_buffer(0, 0);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::memory::{MemoryRegion, MemoryState, Permission};
    use crate::services::tests::system_with_thread;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("zakuro-fs-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn map_io(system: &mut System) -> u32 {
        let page = system.memory.phys.allocate(MemoryRegion::Application, 0x2000).unwrap();
        let addr = 0x0800_0000;
        system.memory.map(addr, page.addr, 0x2000, Permission::RW, MemoryState::Private);
        addr
    }

    fn dispatch(system: &mut System, buffer: &CommandBuffer, service: &str, subhandle: u32) {
        let header = buffer.header(&mut system.memory);
        assert!(handle(system, buffer, header, &Target::service(service.into(), subhandle)));
    }

    fn open_savedata_archive(system: &mut System, buffer: &CommandBuffer) -> u64 {
        buffer.set(&mut system.memory, 0, Header::new(0x080C, 3, 2).0);
        buffer.set(&mut system.memory, 1, ARCHIVE_SAVEDATA);
        buffer.set(&mut system.memory, 2, PATH_EMPTY);
        buffer.set(&mut system.memory, 3, 0);
        buffer.set(&mut system.memory, 4, 0);
        buffer.set(&mut system.memory, 5, 0);
        dispatch(system, buffer, "fs:USER", 0);
        assert_eq!(buffer.get(&mut system.memory, 1), 0);
        buffer.get(&mut system.memory, 2) as u64 | ((buffer.get(&mut system.memory, 3) as u64) << 32)
    }

    fn close_archive(system: &mut System, buffer: &CommandBuffer, archive: u64) {
        buffer.set(&mut system.memory, 0, Header::new(0x080E, 2, 0).0);
        buffer.set(&mut system.memory, 1, archive as u32);
        buffer.set(&mut system.memory, 2, (archive >> 32) as u32);
        dispatch(system, buffer, "fs:USER", 0);
        assert_eq!(buffer.get(&mut system.memory, 1), 0);
    }

    fn open_file_in(system: &mut System, buffer: &CommandBuffer, archive: u64, name: &str, name_addr: u32, flags: u32) -> u32 {
        let mut raw = name.as_bytes().to_vec();
        raw.push(0);
        system.memory.write_bytes(name_addr, &raw);
        buffer.set(&mut system.memory, 0, Header::new(0x0802, 7, 2).0);
        buffer.set(&mut system.memory, 1, 0);
        buffer.set(&mut system.memory, 2, archive as u32);
        buffer.set(&mut system.memory, 3, (archive >> 32) as u32);
        buffer.set(&mut system.memory, 4, PATH_ASCII);
        buffer.set(&mut system.memory, 5, raw.len() as u32);
        buffer.set(&mut system.memory, 6, flags);
        buffer.set(&mut system.memory, 7, 0);
        buffer.set(&mut system.memory, 9, name_addr);
        dispatch(system, buffer, "fs:USER", 0);
        assert_eq!(buffer.get(&mut system.memory, 1), 0);
        let session_handle = buffer.get(&mut system.memory, 3);
        let obj = system.kernel.resolve(session_handle).unwrap();
        match system.kernel.objects.get(obj) {
            Some(KObject::ClientSession(session)) => session.subhandle,
            _ => panic!("expected FSFile session"),
        }
    }

    fn write_file(system: &mut System, buffer: &CommandBuffer, file_id: u32, data_addr: u32, data: &[u8]) -> (u32, u32) {
        system.memory.write_bytes(data_addr, data);
        buffer.set(&mut system.memory, 0, Header::new(0x0803, 4, 2).0);
        buffer.set(&mut system.memory, 1, 0);
        buffer.set(&mut system.memory, 2, 0);
        buffer.set(&mut system.memory, 3, data.len() as u32);
        buffer.set(&mut system.memory, 4, 0);
        buffer.set(&mut system.memory, 6, data_addr);
        dispatch(system, buffer, "FSFile", file_id);
        (buffer.get(&mut system.memory, 1), buffer.get(&mut system.memory, 2))
    }

    #[test]
    fn override_refused_while_handles_open_and_formats_only_override() {
        let base = scratch("override");
        let user = base.join("user");
        let personal = HostArchive::save_data(&user, 0x0004_0000_000E_C400);
        personal.format(FormatInfo { total_size: 0x1000, directories: 1, files: 1, duplicate_data: false }).unwrap();
        let personal_save = personal.open_file("/Save_0.bin", true).unwrap();
        std::fs::write(&personal_save, b"personal").unwrap();

        let override_dir = base.join("coop/adv1/savedata/00040000000EC400");
        let (mut system, buffer) = system_with_thread();
        system.kernel.program_id = 0x0004_0000_000E_C400;
        system.services.fs.user_dir = user.clone();
        system.services.fs.set_savedata_override(Some(override_dir.clone())).unwrap();

        buffer.set(&mut system.memory, 0, Header::new(0x080F, 6, 0).0);
        buffer.set(&mut system.memory, 1, 8);
        buffer.set(&mut system.memory, 2, 1);
        buffer.set(&mut system.memory, 3, 4);
        buffer.set(&mut system.memory, 6, 1);
        dispatch(&mut system, &buffer, "fs:USER", 0);
        assert_eq!(buffer.get(&mut system.memory, 1), 0);
        assert!(override_dir.is_dir());
        assert_eq!(std::fs::read(&personal_save).unwrap(), b"personal");

        let archive = open_savedata_archive(&mut system, &buffer);
        assert_eq!(system.services.fs.open_savedata_handles(), 1);
        assert!(system.services.fs.set_savedata_override(None).is_err());

        let io = map_io(&mut system);
        let file_id = open_file_in(&mut system, &buffer, archive, "/Save_0.bin", io, OPEN_CREATE);
        assert_eq!(system.services.fs.open_savedata_handles(), 2);

        buffer.set(&mut system.memory, 0, Header::new(0x080B, 4, 2).0);
        buffer.set(&mut system.memory, 1, archive as u32);
        buffer.set(&mut system.memory, 2, (archive >> 32) as u32);
        buffer.set(&mut system.memory, 3, PATH_ASCII);
        system.memory.write_bytes(io, b"/\0");
        buffer.set(&mut system.memory, 4, 2);
        buffer.set(&mut system.memory, 6, io);
        dispatch(&mut system, &buffer, "fs:USER", 0);
        let dir_handle = buffer.get(&mut system.memory, 3);
        let dir_obj = system.kernel.resolve(dir_handle).unwrap();
        let dir_id = match system.kernel.objects.get(dir_obj) {
            Some(KObject::ClientSession(session)) => session.subhandle,
            _ => panic!("expected FSDirectory session"),
        };
        assert_eq!(system.services.fs.open_savedata_handles(), 3);

        close_archive(&mut system, &buffer, archive);
        assert!(system.services.fs.set_savedata_override(None).is_err());

        buffer.set(&mut system.memory, 0, Header::new(0x0808, 0, 0).0);
        dispatch(&mut system, &buffer, "FSFile", file_id);
        assert!(system.services.fs.set_savedata_override(None).is_err());

        buffer.set(&mut system.memory, 0, Header::new(0x0802, 0, 0).0);
        dispatch(&mut system, &buffer, "FSDirectory", dir_id);
        assert_eq!(system.services.fs.open_savedata_handles(), 0);
        system.services.fs.set_savedata_override(None).unwrap();
        let _ = std::fs::remove_dir_all(base);
    }

    #[test]
    fn control_archive_and_last_close_commit_dirty_savedata() {
        let base = scratch("commit");
        let override_dir = base.join("adv/savedata/00040000000EC400");
        HostArchive::at(&override_dir).format(FormatInfo::default()).unwrap();

        let (mut system, buffer) = system_with_thread();
        system.kernel.program_id = 0x0004_0000_000E_C400;
        system.services.fs.set_savedata_override(Some(override_dir.clone())).unwrap();
        let io = map_io(&mut system);
        let archive = open_savedata_archive(&mut system, &buffer);
        let file_id = open_file_in(&mut system, &buffer, archive, "/Save_0.bin", io, OPEN_CREATE);

        let (code, written) = write_file(&mut system, &buffer, file_id, io + 0x100, b"hello");
        assert_eq!((code, written), (0, 5));
        assert!(system.services.fs.has_dirty_savedata());
        assert_eq!(system.services.fs.savedata_revision(), 0);

        buffer.set(&mut system.memory, 0, Header::new(0x080D, 4, 4).0);
        buffer.set(&mut system.memory, 1, archive as u32);
        buffer.set(&mut system.memory, 2, (archive >> 32) as u32);
        buffer.set(&mut system.memory, 3, 0);
        dispatch(&mut system, &buffer, "fs:USER", 0);
        assert_eq!(buffer.get(&mut system.memory, 1), 0);
        assert!(!system.services.fs.has_dirty_savedata());
        assert_eq!(system.services.fs.savedata_revision(), 1);
        assert_eq!(system.services.fs.take_savedata_commit(), Some(1));
        assert_eq!(system.services.fs.take_savedata_commit(), None);

        let (code, written) = write_file(&mut system, &buffer, file_id, io + 0x100, b"world!");
        assert_eq!((code, written), (0, 6));
        assert!(system.services.fs.has_dirty_savedata());

        buffer.set(&mut system.memory, 0, Header::new(0x080C, 0, 0).0);
        dispatch(&mut system, &buffer, "FSFile", file_id);
        assert_eq!(buffer.get(&mut system.memory, 1), 0);

        buffer.set(&mut system.memory, 0, Header::new(0x0808, 0, 0).0);
        dispatch(&mut system, &buffer, "FSFile", file_id);
        assert!(system.services.fs.files.contains_key(&file_id));
        assert!(system.services.fs.has_dirty_savedata());

        buffer.set(&mut system.memory, 0, Header::new(0x0808, 0, 0).0);
        dispatch(&mut system, &buffer, "FSFile", file_id);
        assert!(!system.services.fs.files.contains_key(&file_id));
        assert!(!system.services.fs.has_dirty_savedata());
        assert_eq!(system.services.fs.savedata_revision(), 2);
        assert_eq!(system.services.fs.take_savedata_commit(), Some(2));
        let _ = std::fs::remove_dir_all(base);
    }

    #[test]
    fn write_propagates_host_errors_instead_of_zero() {
        let base = scratch("write-err");
        let override_dir = base.join("adv/savedata/00040000000EC400");
        HostArchive::at(&override_dir).format(FormatInfo::default()).unwrap();

        let (mut system, buffer) = system_with_thread();
        system.kernel.program_id = 0x0004_0000_000E_C400;
        system.services.fs.set_savedata_override(Some(override_dir.clone())).unwrap();
        let io = map_io(&mut system);
        let archive = open_savedata_archive(&mut system, &buffer);
        let file_id = open_file_in(&mut system, &buffer, archive, "/Save_0.bin", io, OPEN_CREATE);

        let host_file = override_dir.join("Save_0.bin");
        let mut perms = std::fs::metadata(&host_file).unwrap().permissions();
        perms.set_readonly(true);
        std::fs::set_permissions(&host_file, perms).unwrap();

        let (code, written) = write_file(&mut system, &buffer, file_id, io + 0x100, b"blocked");
        #[cfg(windows)]
        assert_ne!(code, 0);
        #[cfg(windows)]
        assert_eq!(written, 0);
        #[cfg(not(windows))]
        let _ = (code, written);

        let mut perms = std::fs::metadata(&host_file).unwrap().permissions();
        #[allow(clippy::permissions_set_readonly_false)]
        perms.set_readonly(false);
        std::fs::set_permissions(&host_file, perms).unwrap();
        let _ = std::fs::remove_dir_all(base);
    }
}
