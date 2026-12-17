//! recompiling a title from end to end, writing the C, compiling it and
//! installing the library, for the command line and for programs that run
//! it themselves and follow it through its events.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use crate::discover::{self, Analysis, Mode, Program, Source};
use crate::natives;
use crate::overrides::{self, Override};
use crate::rom::Title;
use crate::{abi, codegen, compile, Mods};

/// what happens along the way.
#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    /// the C is written.
    Generated { files: usize, bytes: usize, overrides: usize },
    /// something worth knowing that does not stop it.
    Note(String),
    /// Object fingerprints have been checked, before the first compiler starts.
    Planned { cached: usize, total: usize },
    Compiled { done: usize, total: usize },
    /// the library is linked.
    Built { library: PathBuf, took: Duration },
    Installed(PathBuf),
}

/// what a build is to do.
#[derive(Default)]
pub struct Options<'a> {
    /// where to work, the cache when none, and then the library gets
    /// installed where hosts find it.
    pub dir: Option<&'a Path>,
    /// C files of functions written by hand, see docs/overrides.md.
    pub overrides: Option<&'a Path>,
    /// set from elsewhere to stop it.
    pub cancel: Option<&'a AtomicBool>,
    /// the code and modules a mod changes, recompiled in place of the
    /// title's own.
    pub mods: Mods<'a>,
    /// the C compiler, the one CC names or the first there is when none.
    pub compiler: Option<compile::Compiler>,
    /// compile below normal priority and leave a core, for a game being
    /// played meanwhile.
    pub background: bool,
}

/// the title's code written as C.
pub struct Generated {
    pub title: Title,
    pub dir: PathBuf,
    /// the files to compile, names inside dir.
    pub sources: Vec<String>,
}

/// writes the title at rom as C in the dir pick chooses, the overrides with
/// it, and what the mods change in place of the title's own code and files.
pub fn generate(
    rom: &Path,
    pick: impl FnOnce(&Title) -> PathBuf,
    overrides: Option<&Path>,
    mods: Mods,
    events: &(dyn Fn(Event) + Sync),
) -> Result<Generated, String> {
    let title = Title::load(rom).map_err(|error| format!("could not load {}, {error}", rom.display()))?;
    let mut programs = crate::programs(&title, mods).map_err(|error| format!("could not read the code, {error}"))?;
    let dir = pick(&title);
    let files = match overrides {
        Some(path) => overrides::load(path)?,
        None => Vec::new(),
    };
    let mut replaced: Vec<Override> = files.iter().flat_map(|file| file.overrides.iter().cloned()).collect();
    let by_hand = replaced.len();
    // the C library's divisions run on the host, as overrides of their own,
    // unless one written by hand takes the address. the modules call the
    // executable's
    let natives: Vec<natives::Native> = natives::find(&programs[0].1.text)
        .into_iter()
        .filter(|native| !replaced.iter().any(|item| item.module.is_none() && item.address == native.address))
        .collect();
    let native_source = (!natives.is_empty()).then(|| natives::source(&natives));
    if let Some(source) = &native_source {
        replaced.extend(overrides::parse(source)?);
        events(Event::Note(format!("{} of the C library's divisions run on the host", natives.len())));
    }
    // whatever an override replaces has to be generated too, for it to call
    for item in &replaced {
        let name = item.module.as_deref().unwrap_or("executable");
        let Some((_, program)) = programs.iter_mut().find(|(program, _)| program == name) else {
            return Err(format!("the title has no module called {name}"));
        };
        program.seeds.insert(0, (item.address, Source::Override));
    }

    let mut analyses: Vec<Analysis> = programs.iter().map(|(_, program)| discover::analyze(program)).collect();
    // A new hint near the start renumbers almost every function and changes
    // every C unit. On ALBW hook refreshes, keep only the local hints that
    // were part of the last layout. Still regenerate from the current game,
    // mods, overrides and bundled hints and verify every object fingerprint.
    let mut local = hints(title.program_id());
    if title.program_id() == 0x0004_0000_000E_C400
        && overrides.is_some()
        && !compile::cache_disabled()
        && dir.join("code000.o.hash").is_file()
    {
        if let Ok(header) = std::fs::read_to_string(dir.join("functions.h")) {
            pin_layout(&mut local, &header);
        }
    }
    let functions = apply_local_hints(&title, &mut programs, &mut analyses, local);
    if functions > 0 {
        events(Event::Note(format!("{functions} of the places Zakuro interpreted start new functions")));
    }
    for item in &replaced {
        let index = programs.iter().position(|(name, _)| Some(name.as_str()) == item.module.as_deref()).unwrap_or(0);
        let thumb = item.address & 1 != 0;
        let found = analyses[index]
            .functions
            .values()
            .any(|f| (f.mode == Mode::Thumb) == thumb && f.labels.contains(&(item.address & !1)));
        if !found {
            events(Event::Note(format!(
                "no code at 0x{:08X} for {} to replace, so it cannot call the original",
                item.address, item.name
            )));
        }
    }
    let units: Vec<codegen::Unit> = programs
        .iter()
        .zip(&analyses)
        .enumerate()
        .map(|(i, ((name, program), analysis))| codegen::Unit { module: (i > 0).then_some(name.as_str()), program, analysis })
        .collect();
    let generated = codegen::generate(&units, &replaced);

    let write = |path: &Path, contents: &[u8]| write_if_changed(path, contents);
    let folder = if files.is_empty() { dir.clone() } else { dir.join("hand") };
    std::fs::create_dir_all(&folder).map_err(|error| format!("could not create {}, {error}", folder.display()))?;
    let expected_gen: std::collections::HashSet<&str> = generated.iter().map(|(name, _)| name.as_str()).collect();
    prune_stale_generated(&dir, &expected_gen);
    for (name, contents) in &generated {
        write(&dir.join(name), contents.as_bytes())?;
    }
    let mut sources: Vec<String> = generated.iter().map(|(name, _)| name.clone()).filter(|name| name.ends_with(".c")).collect();
    if let Some(ov_dir) = overrides.filter(|path| path.is_dir()) {
        copy_override_headers(ov_dir, &dir.join("hand"))?;
    }
    let expected_hand: std::collections::HashSet<String> = files
        .iter()
        .map(|file| file.path.file_name().unwrap_or_default().to_string_lossy().into_owned())
        .collect();
    prune_stale_hand_sources(&dir.join("hand"), &expected_hand);
    for file in &files {
        let name = format!("hand/{}", file.path.file_name().unwrap_or_default().to_string_lossy());
        write(&dir.join(&name), file.source.as_bytes())?;
        sources.push(name);
    }
    if let Some(source) = &native_source {
        write(&dir.join("natives.c"), source.as_bytes())?;
        sources.push("natives.c".to_owned());
    }
    let bytes = generated.iter().map(|(_, contents)| contents.len()).sum();
    events(Event::Generated { files: generated.len(), bytes, overrides: by_hand });
    Ok(Generated { title, dir, sources })
}

fn write_if_changed(path: &Path, contents: &[u8]) -> Result<(), String> {
    if std::fs::read(path).ok().as_deref() == Some(contents) {
        return Ok(());
    }
    std::fs::write(path, contents).map_err(|error| format!("could not write {}, {error}", path.display()))
}

fn prune_stale_generated(dir: &Path, keep: &std::collections::HashSet<&str>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name_str) = name.to_str() else { continue };
        if name_str.starts_with("code") && name_str.ends_with(".c") && !keep.contains(name_str) {
            let p = entry.path();
            let _ = std::fs::remove_file(&p);
            let _ = std::fs::remove_file(p.with_extension("o"));
            let _ = std::fs::remove_file(p.with_extension("o.hash"));
        }
    }
}

fn prune_stale_hand_sources(hand_dir: &Path, keep: &std::collections::HashSet<String>) {
    let Ok(entries) = std::fs::read_dir(hand_dir) else { return };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name_str) = name.to_str() else { continue };
        if name_str.ends_with(".c") && !keep.contains(name_str) {
            let p = entry.path();
            let _ = std::fs::remove_file(&p);
            let _ = std::fs::remove_file(p.with_extension("o"));
            let _ = std::fs::remove_file(p.with_extension("o.hash"));
        }
    }
}

fn copy_override_headers(from: &Path, hand_dir: &Path) -> Result<(), String> {
    let entries = std::fs::read_dir(from).map_err(|error| format!("could not read {}, {error}", from.display()))?;
    for entry in entries {
        let entry = entry.map_err(|error| format!("could not read {}, {error}", from.display()))?;
        let path = entry.path();
        if path.is_file() && path.extension().is_some_and(|ext| ext == "h") {
            std::fs::create_dir_all(hand_dir).map_err(|error| format!("could not create {}, {error}", hand_dir.display()))?;
            let target = hand_dir.join(entry.file_name());
            let bytes = std::fs::read(&path).map_err(|error| format!("could not read {}, {error}", path.display()))?;
            write_if_changed(&target, &bytes)?;
        }
    }
    Ok(())
}

/// recompiles the title at rom into a library and returns where it ended
/// up, installed when the options name no dir.
pub fn build(rom: &Path, options: &Options, events: &(dyn Fn(Event) + Sync)) -> Result<PathBuf, String> {
    let compiler = compile::check(options.compiler.as_ref())?;
    let stopped = || options.cancel.is_some_and(|cancel| cancel.load(Ordering::Relaxed));
    let pick = |title: &Title| options.dir.map(Path::to_owned).unwrap_or_else(|| cache_dir(title.program_id()));
    let generated = generate(rom, pick, options.overrides, options.mods, events)?;
    if stopped() {
        return Err("stopped".to_owned());
    }
    let program_id = generated.title.program_id();
    let library = generated.dir.join(abi::library_name(program_id));
    let start = Instant::now();
    let progress = |done, total| {
        events(Event::Compiled { done, total });
        !stopped()
    };
    let plan = |cached, total| events(Event::Planned { cached, total });
    let stats = compile::compile_planned(&compiler, &generated.dir, &generated.sources, &library, &progress, options.background, &plan)?;
    if stats.cached > 0 {
        events(Event::Note(format!(
            "reused {} of {} cached objects ({} compiled{})",
            stats.cached,
            stats.total,
            stats.compiled,
            if stats.link_cached { ", link cached" } else { "" }
        )));
    }
    events(Event::Built { library: library.clone(), took: start.elapsed() });
    if stopped() {
        return Err("stopped".to_owned());
    }
    if options.dir.is_some() {
        return Ok(library);
    }
    let installed = install(&library, program_id)?;
    events(Event::Installed(installed.clone()));
    Ok(installed)
}

fn pin_layout(hints: &mut Vec<u32>, header: &str) {
    let starts: std::collections::HashSet<_> = header.lines().filter_map(|line| {
        let name = line.strip_prefix("void ")?.strip_suffix("(Context *ctx);")?;
        let (mode, hex) = name.split_once('_')?;
        let bit = match mode {
            "f" => 0,
            "t" => 1,
            _ => return None,
        };
        Some(u32::from_str_radix(hex, 16).ok()? | bit)
    }).collect();
    if !starts.is_empty() {
        hints.retain(|address| starts.contains(address));
    }
}

/// takes in where the emulator had to interpret the title's last library,
/// which only ever ran code. the places outside the functions found already
/// start functions, found by analyzing the executable again, and says how
/// many. a place inside one adds nothing, discovery already makes a label of
/// every way the code goes in, branch targets and the returns from calls and
/// svcs, while Zakuro used to note where it finished a block the budget did
/// not cover, which as labels split the hot loops into single instructions.
pub fn apply_hints(title: &Title, programs: &mut [(String, Program)], analyses: &mut [Analysis]) -> usize {
    apply_local_hints(title, programs, analyses, hints(title.program_id()))
}

fn apply_local_hints(title: &Title, programs: &mut [(String, Program)], analyses: &mut [Analysis], mut hinted: Vec<u32>) -> usize {
    let Some(index) = programs.iter().position(|(name, _)| name == "executable") else { return 0 };
    let program = &mut programs[index].1;
    let text = program.text.base..program.text.end();
    // this player's and everyone's who ran the same code
    hinted.extend(bundled(title.program_id(), code_hash(program)));
    hinted.retain(|&address| text.contains(&(address & !1)));
    hinted.sort_unstable();
    hinted.dedup();
    if hinted.is_empty() {
        return 0;
    }
    let outside = new_functions(&analyses[index], &hinted);
    if !outside.is_empty() {
        program.seeds.extend(outside.iter().map(|&address| (address, Source::Hint)));
        analyses[index] = discover::analyze(program);
    }
    outside.len()
}

/// the hinted places none of the functions the analysis found holds, which
/// start functions of their own, odd for Thumb.
pub fn new_functions(analysis: &Analysis, hinted: &[u32]) -> Vec<u32> {
    let mut owned = std::collections::HashSet::new();
    for function in analysis.functions.values() {
        let thumb = (function.mode == Mode::Thumb) as u32;
        owned.extend(function.instructions.iter().map(|&address| address | thumb));
    }
    hinted.iter().copied().filter(|address| !owned.contains(address)).collect()
}

/// the addresses Zakuro wrote down next to a title's library, those it ran
/// in its interpreter for want of code, odd for Thumb.
pub fn hints(program_id: u64) -> Vec<u32> {
    let Some(dir) = abi::library_dir() else { return Vec::new() };
    let path = dir.join(abi::library_name(program_id)).with_extension("hints");
    std::fs::read_to_string(path).map(|text| read_hints(&text)).unwrap_or_default()
}

/// the addresses in a file of hints.
pub fn read_hints(text: &str) -> Vec<u32> {
    text.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .filter_map(|line| u32::from_str_radix(line.trim_start_matches("0x"), 16).ok())
        .collect()
}

/// where players' runs went into code the analysis does not find, gathered
/// from their hints, by game and by the code they are for.
const BUNDLED: &str = include_str!("../hints.txt");

/// a hash of the code of a title's executable, FNV-1a over its bytes, so
/// the hints of one revision or update of a game stay out of another's.
pub fn code_hash(program: &Program) -> u64 {
    program.text.bytes.iter().fold(0xCBF2_9CE4_8422_2325, |hash, &byte| (hash ^ byte as u64).wrapping_mul(0x0100_0000_01B3))
}

/// the hints the list has for a title's code.
pub fn bundled(program_id: u64, hash: u64) -> Vec<u32> {
    section(BUNDLED, program_id, hash)
}

/// the addresses under a list's header for a title's code.
fn section(list: &str, program_id: u64, hash: u64) -> Vec<u32> {
    let mut taking = false;
    let mut found = Vec::new();
    for line in list.lines().map(str::trim).filter(|line| !line.is_empty() && !line.starts_with('#')) {
        if let Some(header) = line.strip_prefix('=') {
            let mut fields = header.split_whitespace().map(|field| u64::from_str_radix(field, 16).ok());
            taking = fields.next().flatten() == Some(program_id) && fields.next().flatten() == Some(hash);
        } else if taking {
            found.extend(u32::from_str_radix(line.trim_start_matches("0x"), 16).ok());
        }
    }
    found
}

/// where build works on a title whose library it installs.
pub fn cache_dir(program_id: u64) -> PathBuf {
    let var = |name: &str| std::env::var_os(name).filter(|value| !value.is_empty()).map(PathBuf::from);
    let base = if cfg!(windows) {
        var("LOCALAPPDATA")
    } else if cfg!(target_os = "macos") {
        var("HOME").map(|home| home.join("Library/Caches"))
    } else {
        var("XDG_CACHE_HOME").or_else(|| var("HOME").map(|home| home.join(".cache")))
    };
    base.unwrap_or_else(std::env::temp_dir).join("3dsrecomp").join(format!("{program_id:016X}"))
}

/// copies the library to where hosts look for it, under another name first
/// so that a host running the old one keeps it.
pub fn install(library: &Path, program_id: u64) -> Result<PathBuf, String> {
    let dir = abi::library_dir().ok_or("there is no place to install the library")?;
    let target = dir.join(abi::library_name(program_id));
    let partial = target.with_extension(format!("{}.new", std::env::consts::DLL_EXTENSION));
    std::fs::create_dir_all(&dir)
        .and_then(|()| std::fs::copy(library, &partial))
        .and_then(|_| replace_library(&partial, &target))
        .map_err(|error| format!("could not install {}, {error}", target.display()))?;
    Ok(target)
}

/// moves the library at target out of the way, when there is one. Windows
/// refuses to replace a library a game being played has loaded, but lets it
/// be renamed, and the game keeps running it until it loads the new one.
/// those moved away earlier go when nothing holds them any more.
fn replace_library(partial: &Path, target: &Path) -> std::io::Result<()> {
    if !cfg!(windows) || !target.exists() {
        return std::fs::rename(partial, target);
    }
    let aside = |n: u32| target.with_extension(format!("{}.old{n}", std::env::consts::DLL_EXTENSION));
    for n in 0..16 {
        // still loaded, or not there
        let _ = std::fs::remove_file(aside(n));
    }
    let free = (0..16).map(aside).find(|path| !path.exists()).unwrap_or_else(|| aside(16));
    std::fs::rename(target, &free)?;
    if let Err(error) = std::fs::rename(partial, target) {
        std::fs::rename(&free, target)?;
        return Err(error);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn failed_install_restores_the_installed_library() {
        let dir = std::env::temp_dir().join(format!("albw-install-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("test.dll");
        std::fs::write(&path, "original").unwrap();
        assert!(replace_library(&dir.join("missing.dll"), &path).is_err());
        assert_eq!(std::fs::read_to_string(path).unwrap(), "original");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn layout_keeps_old_arm_and_thumb_hints_without_promoting_new_ones() {
        let mut hints = vec![0x100000, 0x100001, 0x1001f5, 0x100223];
        pin_layout(&mut hints, "not a generated header");
        assert_eq!(hints.len(), 4);
        pin_layout(&mut hints, "void f_00100000(Context *ctx);\nvoid t_00100222(Context *ctx);\n");
        assert_eq!(hints, [0x100000, 0x100223]);
    }

    /// a game's hints in the list go to the code they were gathered on, a
    /// revision or update of it with other code gets none of them.
    #[test]
    fn the_list_gives_hints_to_the_code_they_are_for() {
        let list = "# a note\n= 0004000000033500 00000000000000AB\n00100000\n00100011\n\n= 0004000000033500 00000000000000AC\n00200000\n";
        assert_eq!(section(list, 0x0004_0000_0003_3500, 0xAB), [0x0010_0000, 0x0010_0011]);
        assert_eq!(section(list, 0x0004_0000_0003_3500, 0xAC), [0x0020_0000]);
        assert!(section(list, 0x0004_0000_0003_3600, 0xAB).is_empty());
        assert!(section(list, 0x0004_0000_0003_3500, 0xAD).is_empty());
    }

    #[test]
    fn every_line_of_the_list_reads() {
        for line in BUNDLED.lines().map(str::trim).filter(|line| !line.is_empty() && !line.starts_with('#')) {
            match line.strip_prefix('=') {
                Some(header) => {
                    let fields: Vec<&str> = header.split_whitespace().collect();
                    assert!(fields.len() >= 2, "{line}");
                    assert!(u64::from_str_radix(fields[0], 16).is_ok() && u64::from_str_radix(fields[1], 16).is_ok(), "{line}");
                }
                None => assert!(u32::from_str_radix(line, 16).is_ok(), "{line}"),
            }
        }
    }
    use crate::cro::tests::named;
    use crate::rom::tests::rom;

    fn bytes(words: &[u32]) -> Vec<u8> {
        words.iter().flat_map(|word| word.to_le_bytes()).collect()
    }

    /// a piece of code as the tables write it, with the hash of its bytes.
    fn piece(start: u32, end: u32, bytes: &[u8]) -> String {
        let mut hash = abi::CodeHash::default();
        hash.add(bytes);
        format!("{{0x{start:08X}u, 0x{end:08X}u, 0x{:016X}ull}},", hash.value())
    }

    /// the code made with a mod's code and modules says it was made from
    /// them, so a host running the mod finds none of it stale.
    #[test]
    fn generating_with_mods_makes_code_of_what_they_change() {
        let (own, modded) = ([0xE3A0_0000, 0xE12F_FF1E], [0xE3A0_0001, 0xE12F_FF1E]);
        let path = rom("generate-mods", &bytes(&own), &[("cro/Battle.cro", &named("Battle", &own))]);
        let dir = std::env::temp_dir().join(format!("3dsrecomp-generate-mods-{}", std::process::id()));
        let (code, module) = (bytes(&modded), named("Battle", &modded));
        let romfs = |path: &str| (path == "cro/Battle.cro").then(|| module.clone());
        let tables = |mods: Mods| {
            generate(&path, |_| dir.clone(), None, mods, &|_| {}).unwrap();
            std::fs::read_to_string(dir.join("entries.c")).unwrap()
        };

        let tables_modded = tables(Mods { code: Some(&code), romfs: Some(&romfs), ..Mods::default() });
        // the executable's function and the module's, a piece each
        assert!(tables_modded.contains(&piece(0x0010_0000, 0x0010_0008, &code)), "{tables_modded}");
        assert!(tables_modded.contains(&piece(0x200, 0x208, &code)), "{tables_modded}");
        let plain = tables(Mods::default());
        assert!(plain.contains(&piece(0x0010_0000, 0x0010_0008, &bytes(&own))), "{plain}");
        assert!(plain.contains(&piece(0x200, 0x208, &bytes(&own))), "{plain}");

        std::fs::remove_dir_all(dir).unwrap();
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn override_headers_are_copied_into_hand_dir() {
        let own = [0xE3A0_0000, 0xE12F_FF1E];
        let rom_path = rom("copy-headers", &bytes(&own), &[]);
        let pid = std::process::id();
        let out_dir = std::env::temp_dir().join(format!("3dsrecomp-headers-out-{pid}"));
        let ov_dir = std::env::temp_dir().join(format!("3dsrecomp-headers-ov-{pid}"));
        std::fs::create_dir_all(&ov_dir).unwrap();
        std::fs::write(ov_dir.join("game_defs.h"), "#define GAME_MAGIC 42u\n").unwrap();
        std::fs::write(
            ov_dir.join("hooks.c"),
            "#include \"overrides.h\"\n#include \"game_defs.h\"\nRECOMP_OVERRIDE(0x00100000) {\n    ctx->r[0] = GAME_MAGIC;\n}\n",
        )
        .unwrap();

        let generated = generate(&rom_path, |_| out_dir.clone(), Some(&ov_dir), Mods::default(), &|_| {}).unwrap();
        assert!(generated.sources.iter().any(|s| s == "hand/hooks.c"));
        assert!(out_dir.join("hand/game_defs.h").is_file());

        let _ = std::fs::remove_dir_all(out_dir);
        let _ = std::fs::remove_dir_all(ov_dir);
        let _ = std::fs::remove_file(rom_path);
    }
}
