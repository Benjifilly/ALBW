//! recompiling a game with 3dsrecomp, on a thread of its own while the rest
//! carries on, with the code and the modules its mods change. one game
//! recompiles at a time, the others wait for their turn, as one already has
//! the computer's cores and the memory it can spare.

use std::panic::AssertUnwindSafe;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use recomp3ds::build::{self, Event};
use recomp3ds::compile::Compiler;

/// the compiler a recompile uses: one there is, or Zig, downloaded first
/// into this folder of tools.
#[derive(Debug, Clone, PartialEq)]
pub enum Toolchain {
    Ready(Compiler),
    Download(PathBuf),
}

/// a game to recompile: the file to read, the same game being in a folder
/// twice sometimes, and its id, which goes for either, as there is one
/// library for both.
#[derive(Debug, Clone, PartialEq)]
pub struct Wanted {
    pub program_id: u64,
    pub path: PathBuf,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Stage {
    /// fetching the compiler, how much of it has arrived, 0 to 1.
    Downloading(f32),
    /// finding the code and writing it as C.
    Generating,
    Compiling { done: usize, total: usize },
    /// linking the library and putting it where Zakuro finds it.
    Installing,
    Done,
    Failed(String),
}

impl Stage {
    pub fn finished(&self) -> bool {
        matches!(self, Stage::Done | Stage::Failed(_))
    }

    /// how far along it is, 0 to 1, going by the part that takes longest.
    pub fn fraction(&self) -> f32 {
        match self {
            Stage::Downloading(arrived) => *arrived,
            Stage::Generating => 0.05,
            Stage::Compiling { done, total } => 0.05 + 0.9 * *done as f32 / (*total).max(1) as f32,
            Stage::Installing => 0.95,
            Stage::Done | Stage::Failed(_) => 1.0,
        }
    }
}

struct State {
    stage: Stage,
    cached: usize,
    compiling_since: Option<Instant>,
    finished_at: Option<Instant>,
}

impl State {
    fn new(stage: Stage) -> Self {
        Self { stage, cached: 0, compiling_since: None, finished_at: None }
    }

    fn on_event(&mut self, event: Event) {
        match event {
            Event::Planned { cached, total } => {
                self.cached = cached;
                self.compiling_since = Some(Instant::now());
                self.stage = Stage::Compiling { done: 0, total: total - cached };
            }
            Event::Compiled { done, total } => {
                // Workers may report out of order. Count only real work.
                if let Stage::Compiling { done: seen, .. } = self.stage {
                    if done == total {
                        self.stage = Stage::Installing;
                    } else if done > self.cached + seen {
                        self.stage = Stage::Compiling { done: done - self.cached, total: total - self.cached };
                    }
                }
            }
            Event::Built { .. } | Event::Installed(_) => self.stage = Stage::Installing,
            Event::Generated { .. } | Event::Note(_) => {}
        }
    }
}

pub struct Job {
    pub program_id: u64,
    pub name: String,
    /// the user was told how it ended.
    pub announced: bool,
    started: Instant,
    state: Arc<Mutex<State>>,
    cancel: Arc<AtomicBool>,
}

impl Job {
    /// starts recompiling the game at rom with toolchain's compiler, with
    /// what its mods in data_dir change. the compilers run below normal
    /// priority, so that a game can be played meanwhile.
    pub fn start(rom: &Path, update: Option<&Path>, program_id: u64, name: &str, data_dir: Option<&Path>, toolchain: Toolchain) -> Job {
        let first = if matches!(toolchain, Toolchain::Download(_)) { Stage::Downloading(0.0) } else { Stage::Generating };
        let state = Arc::new(Mutex::new(State::new(first)));
        let cancel = Arc::new(AtomicBool::new(false));
        let (progress, stop, rom, update) = (state.clone(), cancel.clone(), rom.to_owned(), update.map(Path::to_owned));
        let (game, data_dir) = (name.to_owned(), data_dir.map(Path::to_owned));
        std::thread::spawn(move || {
            let events = |event: Event| {
                if let Event::Planned { cached, total } = event {
                    log::info!("Reusing {cached}/{total} native objects for {program_id:016X}");
                }
                if let Ok(mut state) = progress.lock() {
                    state.on_event(event);
                }
            };
            let compiler = match toolchain {
                Toolchain::Ready(compiler) => Ok(compiler),
                Toolchain::Download(tools) => {
                    let arrived = |fraction: f32| {
                        if let Ok(mut state) = progress.lock() {
                            state.stage = Stage::Downloading(fraction);
                        }
                    };
                    let downloaded = crate::zig::download(&tools, &arrived, &stop);
                    if let Ok(mut state) = progress.lock() {
                        state.stage = Stage::Generating;
                    }
                    downloaded
                }
            };
            // a bug on the way fails this game, and the ones waiting get
            // their turn, rather than this one never ending
            let result = compiler.and_then(|compiler| {
                let build = AssertUnwindSafe(|| recompile(&rom, update.as_deref(), program_id, &game, data_dir.as_deref(), compiler, &stop, &events));
                std::panic::catch_unwind(build).unwrap_or_else(|_| Err("ALBW hit a bug recompiling it, please report it".to_owned()))
            });
            if let Ok(mut state) = progress.lock() {
                state.stage = match result {
                    Ok(_) => Stage::Done,
                    Err(_) if stop.load(Ordering::Relaxed) => Stage::Failed("cancelled".to_owned()),
                    Err(error) => Stage::Failed(error),
                };
                state.finished_at = Some(Instant::now());
            }
        });
        Job { program_id, name: name.to_owned(), announced: false, started: Instant::now(), state, cancel }
    }

    /// a job at a stage, with no build behind it.
    #[cfg(test)]
    pub fn at_stage(program_id: u64, stage: Stage) -> Job {
        let state = Arc::new(Mutex::new(State::new(stage)));
        Job { program_id, name: String::new(), announced: false, started: Instant::now(), state, cancel: Arc::new(AtomicBool::new(false)) }
    }

    pub fn stage(&self) -> Stage {
        self.state.lock().map(|state| state.stage.clone()).unwrap_or(Stage::Failed("lost track".to_owned()))
    }

    pub fn progress_detail(&self) -> (usize, Option<u64>) {
        let Ok(state) = self.state.lock() else { return (0, None) };
        let eta = match (state.compiling_since, &state.stage) {
            (Some(start), Stage::Compiling { done, total }) if *done >= 5 && *done < *total => {
                let elapsed = start.elapsed().as_secs();
                (elapsed >= 5).then(|| elapsed * (total - done) as u64 / *done as u64)
            }
            _ => None,
        };
        (state.cached, eta)
    }

    /// how long it has run, or ran.
    pub fn elapsed(&self) -> Duration {
        let finished = self.state.lock().ok().and_then(|state| state.finished_at);
        finished.unwrap_or_else(Instant::now) - self.started
    }

    /// stops it after the files being compiled, the C being written first
    /// if it is at that.
    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

#[path = "../hook_stamp.rs"]
mod hook_stamp;

fn receipt(dll: &Path, stamp: &str) -> Option<String> {
    let info = dll.metadata().ok()?;
    let time = info.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?;
    Some(format!("{stamp} {} {}", info.len(), time.as_nanos()))
}

// The cache may already contain new sources after a cancelled build. Record
// successful installs separately, alongside the DLL that actually runs.
fn hooks_changed(dll: &Path, cache: &Path, stamp: &str) -> bool {
    let Ok(installed) = std::fs::read_to_string(dll.with_extension("albw-hooks")) else {
        // Migrate pre-0.2.2 installations without forcing an identical rebuild.
        return hook_stamp::fingerprint(&cache.join("hand")).as_deref() != Some(stamp);
    };
    receipt(dll, stamp).as_deref() != Some(&installed)
}

pub fn needs_hook_update(root: &Path) -> bool {
    let id = crate::albw_native::TITLE_ID;
    let Some(dll) = zakuro_core::recompiled::installed(id) else { return false };
    let expected = env!("ALBW_HOOK_STAMP");
    // Only the matching release sources can trigger an unattended build.
    !expected.is_empty()
        && hook_stamp::fingerprint(&root.join("overrides")).as_deref() == Some(expected)
        && hooks_changed(&dll, &build::cache_dir(id), expected)
}

/// the C hooks of A Link Between Worlds EUR, next to the program or in the
/// folder it runs from.
fn albw_eur_overrides_dir() -> Option<PathBuf> {
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent().map(|p| p.join("overrides")).filter(|p| p.is_dir()) {
            return Some(dir);
        }
    }
    if let Ok(cwd) = std::env::current_dir() {
        let dir = cwd.join("overrides");
        if dir.is_dir() {
            return Some(dir);
        }
    }
    None
}

/// recompiles the game at rom, its code and its modules the way its update
/// and its mods in data_dir leave them when they change any.
#[allow(clippy::too_many_arguments)]
fn recompile(
    rom: &Path,
    update: Option<&Path>,
    program_id: u64,
    name: &str,
    data_dir: Option<&Path>,
    compiler: Compiler,
    cancel: &AtomicBool,
    events: &(dyn Fn(Event) + Sync),
) -> Result<PathBuf, String> {
    // Multiple portable windows share the same native cache and library.
    let cache = build::cache_dir(program_id);
    std::fs::create_dir_all(&cache).map_err(|e| e.to_string())?;
    let lock = std::fs::File::options().create(true).write(true).truncate(false)
        .open(cache.join("build.lock")).map_err(|e| e.to_string())?;
    lock.try_lock().map_err(|_| "another window is already recompiling this game".to_owned())?;
    let changes = Changes::read(rom, update, program_id, data_dir);
    let files = |path: &str| changes.as_ref()?.module(path);
    log::info!("recompiling {name} with {}", compiler.describe());
    let overrides_dir = (program_id == 0x0004_0000_000E_C400).then(albw_eur_overrides_dir).flatten();
    let mut options = build::Options {
        cancel: Some(cancel),
        compiler: Some(compiler),
        background: true,
        overrides: overrides_dir.as_deref(),
        ..build::Options::default()
    };
    if let Some(changes) = &changes {
        log::info!(
            "recompiling {name} with its update or mods, which change {}. the library replaces one made without them, and should they go, the functions they changed run in the interpreter",
            changes.describe()
        );
        options.mods = recomp3ds::Mods { code: changes.code.as_deref(), exheader: changes.exheader.as_deref(), romfs: Some(&files) };
    }
    let stamp = overrides_dir.as_deref().and_then(hook_stamp::fingerprint);
    if stamp.is_some() {
        if let Some(old) = zakuro_core::recompiled::installed(program_id) {
            let path = old.with_extension("albw-hooks");
            if !path.exists() {
                std::fs::write(path, "pending").map_err(|e| e.to_string())?;
            }
        }
    }
    let installed = build::build(rom, &options, events)?;
    if let Some(value) = stamp.and_then(|s| receipt(&installed, &s)) {
        if let Err(e) = std::fs::write(installed.with_extension("albw-hooks"), value) {
            log::warn!("Could not record the installed hook version: {e}");
        }
    }
    Ok(installed)
}

/// what a game's mods change in what gets recompiled.
struct Changes {
    /// the code, decompressed, when they change it.
    code: Option<Vec<u8>>,
    /// the game's modules and static.crs they replace or patch, by their
    /// paths in the RomFS, with their bytes.
    modules: Vec<(String, Vec<u8>)>,
    /// the exheader they give, which says where the code's segments lie.
    exheader: Option<Vec<u8>>,
}

impl Changes {
    /// what the update at update and the mods in data_dir change for the
    /// game at rom, none when they leave its code and its modules alone.
    fn read(rom: &Path, update: Option<&Path>, program_id: u64, data_dir: Option<&Path>) -> Option<Changes> {
        let modded = data_dir.is_some_and(|data_dir| zakuro_core::mods::present(data_dir, program_id));
        if !modded && update.is_none() {
            return None;
        }
        let mut title = zakuro_fs::Title::load(rom).inspect_err(|error| log::warn!("mods: {}: {error}", rom.display())).ok()?;
        let updated = update.is_some_and(|update| zakuro_core::loader::attach_update(&mut title, update));
        // the mods' exheader, or the update's, which says where its code's
        // segments are
        let exheader = data_dir
            .and_then(|data_dir| zakuro_core::mods::exheader(&title, data_dir))
            .map(|(bytes, _)| bytes)
            .or_else(|| updated.then(|| title.exheader_bytes().to_vec()));
        zakuro_core::mods::lay(&mut title, data_dir);
        let code = match zakuro_core::mods::code(&title, data_dir) {
            Ok((code, modded)) => (modded || updated).then_some(code),
            Err(error) => {
                log::warn!("mods: the game's code can't be read: {error}");
                None
            }
        };
        // 3dsrecomp reads the modules the game has, the update's version of
        // one, and the mods' over either. one either adds is left to the
        // interpreter
        let mut modules = match (title.update(), &title.romfs) {
            (Some(update), Some(game)) => update_modules(&update.title, game),
            _ => Vec::new(),
        };
        if let (Some(layered), Some(game)) = (&title.layered, &title.romfs) {
            for (path, bytes) in layered.modded_files(|path| is_module(path) && game.lookup(path).is_ok()) {
                modules.retain(|(at, _)| !at.eq_ignore_ascii_case(&path));
                modules.push((path, bytes));
            }
        }
        (code.is_some() || !modules.is_empty()).then_some(Changes { code, modules, exheader })
    }

    /// the bytes the mods put in place of the module at path.
    fn module(&self, path: &str) -> Option<Vec<u8>> {
        self.modules.iter().find(|(at, _)| at.eq_ignore_ascii_case(path)).map(|(_, bytes)| bytes.clone())
    }

    /// what they change, the code and the modules by path.
    fn describe(&self) -> String {
        let code = self.code.as_ref().map(|_| "the code");
        code.into_iter().chain(self.modules.iter().map(|(path, _)| path.as_str())).collect::<Vec<_>>().join(", ")
    }
}

/// the modules of the game an update has a version of, by their paths, with
/// that version's bytes, with the mods over the update when there are any.
fn update_modules(update: &zakuro_fs::Title, game: &zakuro_fs::RomFs) -> Vec<(String, Vec<u8>)> {
    let Some(romfs) = &update.romfs else { return Vec::new() };
    let modded: Vec<(String, Vec<u8>)> = update.layered.as_ref().map(|layered| layered.modded_files(is_module)).unwrap_or_default();
    let mut modules = Vec::new();
    let Ok(root) = romfs.root() else { return modules };
    let mut pending = vec![(String::new(), root)];
    while let Some((path, dir)) = pending.pop() {
        for (_, file) in romfs.files(&dir) {
            let path = if path.is_empty() { file.name.clone() } else { format!("{path}/{}", file.name) };
            if !is_module(&path) || game.lookup(&path).is_err() {
                continue;
            }
            let bytes = match modded.iter().find(|(at, _)| at.eq_ignore_ascii_case(&path)) {
                Some((_, bytes)) => Some(bytes.clone()),
                None => update.read_romfs(&file, 0, file.data_size as usize).map(<[u8]>::to_vec),
            };
            modules.extend(bytes.map(|bytes| (path, bytes)));
        }
        for (_, child) in romfs.subdirs(&dir) {
            pending.push((if path.is_empty() { child.name.clone() } else { format!("{path}/{}", child.name) }, child));
        }
    }
    modules
}

/// whether the RomFS file at path is code 3dsrecomp reads, a CRO module or
/// the static module that describes the executable.
fn is_module(path: &str) -> bool {
    let path = path.to_ascii_lowercase();
    path.ends_with(".cro") || path == "static.crs"
}

#[cfg(test)]
mod tests {
    use super::*;
    use zakuro_fs::romfs_build::{self, BuildFile};

    #[test]
    fn progress_counts_only_uncached_work_and_never_moves_backwards() {
        let mut state = State::new(Stage::Generating);
        state.on_event(Event::Planned { cached: 626, total: 634 });
        state.on_event(Event::Compiled { done: 626, total: 634 });
        assert_eq!(state.stage, Stage::Compiling { done: 0, total: 8 });
        for done in [631, 630] {
            state.on_event(Event::Compiled { done, total: 634 });
            assert_eq!(state.stage, Stage::Compiling { done: 5, total: 8 });
            assert!(state.stage.fraction() > 0.5);
        }
        for done in [634, 633] {
            state.on_event(Event::Compiled { done, total: 634 });
            assert_eq!(state.stage, Stage::Installing);
        }
    }

    #[test]
    fn only_a_successful_install_acknowledges_changed_hooks() {
        let cache = std::env::temp_dir().join(format!("albw-hooks-{}", std::process::id()));
        let hand = cache.join("hand");
        std::fs::create_dir_all(&hand).unwrap();
        let dll = cache.join("installed.dll");
        let marker = dll.with_extension("albw-hooks");
        std::fs::write(&dll, "original").unwrap();
        std::fs::write(hand.join("item.c"), "v1").unwrap();
        std::fs::write(hand.join("item.o"), "compiled").unwrap();
        let old = hook_stamp::fingerprint(&hand).unwrap();
        assert!(!hooks_changed(&dll, &cache, &old));
        std::fs::write(&marker, "pending").unwrap();
        std::fs::write(hand.join("common.h"), "v2").unwrap();
        let new = hook_stamp::fingerprint(&hand).unwrap();
        assert_ne!(old, new);
        assert!(hooks_changed(&dll, &cache, &new));
        std::fs::write(&marker, receipt(&dll, &new).unwrap()).unwrap();
        assert!(!hooks_changed(&dll, &cache, &new));
        assert!(hooks_changed(&dll, &cache, &old));
        std::fs::write(&dll, "replacement").unwrap();
        assert!(hooks_changed(&dll, &cache, &new));
        std::fs::remove_dir_all(cache).unwrap();
    }

    /// the id of the game the tests make, which no real game has.
    const PROGRAM_ID: u64 = 0x0004_0000_0FF3_DE00;

    fn put(out: &mut [u8], at: usize, bytes: &[u8]) {
        out[at..at + bytes.len()].copy_from_slice(bytes);
    }

    /// writes a decrypted .cxi to a file named after test, its code all
    /// text and its RomFS holding files.
    fn rom(test: &str, code: &[u8], files: &[(&str, &[u8])]) -> PathBuf {
        // the NCCH header, never encrypted, the exheader after it, and the
        // ExeFS at 0x600 with .code its only file
        let mut out = vec![0; 0x800];
        put(&mut out, 0x100, b"NCCH");
        put(&mut out, 0x118, &PROGRAM_ID.to_le_bytes());
        out[0x18F] = 0x04;
        put(&mut out, 0x1A0, &3u32.to_le_bytes());
        put(&mut out, 0x210, &[0x0010_0000, 1, code.len() as u32].map(u32::to_le_bytes).concat());
        put(&mut out, 0x600, b".code");
        put(&mut out, 0x60C, &(code.len() as u32).to_le_bytes());
        out.extend_from_slice(code);
        // the RomFS, an IVFC header without hashes and level 3 right after
        let files: Vec<_> = files.iter().map(|(path, data)| BuildFile { path: path.to_string(), data: data.to_vec() }).collect();
        let at = out.len().next_multiple_of(0x200);
        out.resize(at + 0x60, 0);
        put(&mut out, at, b"IVFC");
        put(&mut out, at + 0x04, &0x0001_0000u32.to_le_bytes());
        out[at + 0x4C] = 4;
        out.extend(romfs_build::build(&files));
        let size = (out.len() - at).div_ceil(0x200) as u32;
        put(&mut out, 0x1B0, &((at / 0x200) as u32).to_le_bytes());
        put(&mut out, 0x1B4, &size.to_le_bytes());
        let path = std::env::temp_dir().join(format!("zakuro-recompile-{}-{test}.cxi", std::process::id()));
        std::fs::write(&path, out).unwrap();
        path
    }

    fn write(path: &Path, data: &[u8]) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, data).unwrap();
    }

    /// what a mod does to the code and to the game's modules is what gets
    /// recompiled, and a mod of other files changes nothing recompiled.
    #[test]
    fn the_code_and_the_modules_a_mod_changes_are_found() {
        let files: [(&str, &[u8]); 4] = [("static.crs", b"crs"), ("cro/Battle.cro", b"battle"), ("cro/Field.cro", b"field"), ("a.bin", b"a")];
        let rom = rom("found", &[0; 8], &files);
        let data_dir = std::env::temp_dir().join(format!("zakuro-recompile-{}-found", std::process::id()));
        let mods = zakuro_core::mods::dir(&data_dir, PROGRAM_ID);
        assert!(Changes::read(&rom, None, PROGRAM_ID, Some(&data_dir)).is_none());
        write(&mods.join("romfs/a.bin"), b"b");
        write(&mods.join("romfs/cro/Extra.cro"), b"extra");
        assert!(Changes::read(&rom, None, PROGRAM_ID, Some(&data_dir)).is_none(), "neither the code nor the game's modules changed");

        let ips = |data: &[u8]| [&b"PATCH"[..], &[0, 0, 0, 0, data.len() as u8], data, b"EOF"].concat();
        write(&mods.join("exefs/code.ips"), &ips(&[0xAA]));
        write(&mods.join("romfs/cro/battle.cro"), b"modded battle");
        write(&mods.join("romfs_ext/static.crs.ips"), &ips(b"C"));
        let changes = Changes::read(&rom, None, PROGRAM_ID, Some(&data_dir)).unwrap();
        assert_eq!(changes.code.as_deref(), Some(&[0xAA, 0, 0, 0, 0, 0, 0, 0][..]));
        assert_eq!(changes.module("cro/Battle.cro").as_deref(), Some(&b"modded battle"[..]));
        assert_eq!(changes.module("static.crs").as_deref(), Some(&b"Crs"[..]));
        assert_eq!(changes.module("cro/Field.cro"), None);
        assert_eq!(changes.module("cro/Extra.cro"), None);
        let mut described: Vec<String> = changes.describe().split(", ").map(str::to_owned).collect();
        described.sort();
        assert_eq!(described, ["cro/Battle.cro", "static.crs", "the code"]);

        std::fs::remove_dir_all(data_dir).unwrap();
        std::fs::remove_file(rom).unwrap();
    }

    /// a mod's exheader.bin takes the place of the game's when it is the
    /// game's own with its code made longer, and goes to 3dsrecomp, and one
    /// that looks like another game's, or still encrypted, is left out.
    #[test]
    fn a_mods_exheader_is_taken_when_it_is_the_games() {
        let rom = rom("exheader", &[0; 8], &[]);
        let data_dir = std::env::temp_dir().join(format!("zakuro-recompile-{}-exheader", std::process::id()));
        let mods = zakuro_core::mods::dir(&data_dir, PROGRAM_ID);
        let mut exheader = vec![0; 0x800];
        put(&mut exheader, 0x10, &[0x0010_0000, 1, 12].map(u32::to_le_bytes).concat());
        write(&mods.join("exheader.bin"), &exheader);
        write(&mods.join("code.bin"), &[0xAA; 12]);
        let laid = || {
            let mut title = zakuro_fs::Title::load(&rom).unwrap();
            zakuro_core::mods::lay(&mut title, Some(&data_dir));
            title.exheader.text.size
        };
        assert_eq!(laid(), 12);
        let changes = Changes::read(&rom, None, PROGRAM_ID, Some(&data_dir)).unwrap();
        assert_eq!(changes.exheader.as_deref().map(<[u8]>::len), Some(0x400));
        assert_eq!(changes.code.as_deref(), Some(&[0xAA; 12][..]));

        put(&mut exheader, 0x10, &0x0020_0000u32.to_le_bytes());
        write(&mods.join("exheader.bin"), &exheader);
        assert_eq!(laid(), 8, "another game's exheader is left out");
        assert!(Changes::read(&rom, None, PROGRAM_ID, Some(&data_dir)).unwrap().exheader.is_none());

        std::fs::remove_dir_all(data_dir).unwrap();
        std::fs::remove_file(rom).unwrap();
    }

    #[test]
    fn modules_are_cro_files_and_static_crs() {
        assert!(is_module("cro/Battle.cro") && is_module("Battle.CRO") && is_module("static.crs"));
        assert!(!is_module("cro/static.crs") && !is_module("cro/Battle.crr") && !is_module("a.bin"));
    }
}
