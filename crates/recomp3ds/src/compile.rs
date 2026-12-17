//! compiling the generated C, a compiler per core as long as the memory
//! holds them, into a shared library a host loads or a static one a program
//! links in.

use std::collections::{BTreeSet, HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Condvar, Mutex};

const OBJ_CACHE_VERSION: u32 = 1;

/// floating point has to round exactly the way the interpreter does, so
/// nothing may be fused into a multiply-add.
const FLAGS: &[&str] = &["-O2", "-ffp-contract=off", "-fno-math-errno", "-w"];
/// what only matters for ELF and Mach-O, and that compilers for Windows
/// refuse or ignore.
const UNIX_FLAGS: &[&str] = &["-fPIC", "-fvisibility=hidden"];

/// gcc collects its garbage far less often on a machine with a lot of
/// memory, and with that a file of generated code took 7.8 GB at its peak
/// instead of 4.8.
const GCC_FLAGS: &[&str] = &["--param", "ggc-min-expand=20", "--param", "ggc-min-heapsize=65536"];

const GCC_MEMORY_PER_BYTE: u64 = 600;
const CLANG_MEMORY_PER_BYTE: u64 = 250;

/// what to leave of the memory there is for everything else.
const RESERVE: u64 = 1 << 30;

/// what progress hears after each file, how many are done and of how
/// many, answering whether to go on.
pub type Progress<'a> = &'a (dyn Fn(usize, usize) -> bool + Sync);

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct CompileStats {
    pub total: usize,
    pub cached: usize,
    pub compiled: usize,
    pub link_cached: bool,
}

/// a C compiler: a program, and the arguments that go before the rest,
/// none for gcc, cc for zig, whose compiler is zig cc.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Compiler {
    pub program: PathBuf,
    pub leading: Vec<String>,
}

impl Compiler {
    pub fn new(program: impl Into<PathBuf>, leading: &[&str]) -> Compiler {
        Compiler { program: program.into(), leading: leading.iter().map(|arg| arg.to_string()).collect() }
    }

    /// the compiler CC names, or else the first of the usual ones that runs.
    /// on Windows MinGW's gcc comes first, it links a DLL with nothing else
    /// installed.
    pub fn find() -> Option<Compiler> {
        if let Some(named) = std::env::var("CC").ok().filter(|named| !named.trim().is_empty()) {
            return Some(Compiler::named(&named));
        }
        let compilers: &[&str] = if cfg!(windows) { &["gcc", "clang", "cc"] } else { &["cc", "gcc", "clang"] };
        compilers.iter().map(|name| Compiler::new(name, &[])).find(Compiler::runs)
    }

    /// what CC holds: a program, or a program and the arguments that go
    /// first, separated by spaces, like zig cc.
    fn named(value: &str) -> Compiler {
        if Path::new(value).exists() {
            return Compiler::new(value, &[]);
        }
        let mut words = value.split_whitespace();
        let program = words.next().unwrap_or(value);
        Compiler { program: program.into(), leading: words.map(str::to_owned).collect() }
    }

    /// whether it runs, asked for its version.
    pub fn runs(&self) -> bool {
        self.command().arg("--version").stdout(Stdio::null()).stderr(Stdio::null()).status().is_ok_and(|s| s.success())
    }

    /// a command that runs it, its leading arguments given.
    fn command(&self) -> Command {
        let mut command = Command::new(&self.program);
        command.args(&self.leading);
        command
    }

    fn version_output(&self) -> String {
        self.command()
            .arg("--version")
            .output()
            .ok()
            .map(|output| String::from_utf8_lossy(&output.stdout).into_owned())
            .unwrap_or_default()
    }

    fn version_signature(&self) -> String {
        let out = self.version_output();
        let first = out.lines().next().unwrap_or("").trim();
        format!("{}|{}", self.describe(), first)
    }

    /// whether it is gcc, whose options for its garbage the others refuse.
    fn is_gcc(&self) -> bool {
        self.version_output().contains("Free Software Foundation")
    }

    fn is_zig(&self) -> bool {
        self.program
            .file_stem()
            .and_then(|s| s.to_str())
            .is_some_and(|stem| stem.eq_ignore_ascii_case("zig"))
            && self.leading.first().is_some_and(|arg| arg == "cc")
    }

    fn supports_lld(&self) -> bool {
        if self.is_zig() || self.is_gcc() {
            return false;
        }
        Compiler::new("ld.lld", &[]).runs() || Compiler::new("lld", &[]).runs()
    }

    /// how it is called, for messages.
    pub fn describe(&self) -> String {
        std::iter::once(self.program.display().to_string()).chain(self.leading.iter().cloned()).collect::<Vec<_>>().join(" ")
    }
}

pub(crate) fn cache_disabled() -> bool {
    std::env::var_os("RECOMP3DS_NO_CACHE").is_some_and(|v| v == "1")
}

#[derive(Clone, Copy)]
struct Hash128 {
    a: u64,
    b: u64,
}

impl Hash128 {
    fn new() -> Self {
        Self { a: 0xCBF2_9CE4_8422_2325, b: 0x8422_2325_CBF2_9CE4 }
    }

    fn update(&mut self, bytes: &[u8]) {
        for &byte in bytes {
            self.a ^= byte as u64;
            self.a = self.a.wrapping_mul(0x0100_0000_01B3);
            self.b = self.b.rotate_left(7) ^ (byte as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15);
            self.b = self.b.wrapping_mul(0xBF58_476D_1CE4_E5B9);
        }
        self.a ^= bytes.len() as u64;
        self.b ^= (bytes.len() as u64).rotate_left(32);
    }

    fn update_str(&mut self, s: &str) {
        self.update(s.as_bytes());
        self.update(&[0xFF]);
    }

    fn finish_hex(self) -> String {
        format!("{:016x}{:016x}", self.a, self.b)
    }
}

struct HeaderInfo {
    digest: String,
    includes: Vec<String>,
}

fn extract_local_includes(bytes: &[u8]) -> Vec<String> {
    let text = String::from_utf8_lossy(bytes);
    let mut out = Vec::new();
    for line in text.lines() {
        let trimmed = line.trim_start();
        let Some(rest) = trimmed.strip_prefix('#') else { continue };
        let rest = rest.trim_start();
        let Some(rest) = rest.strip_prefix("include") else { continue };
        let rest = rest.trim_start();
        let Some(rest) = rest.strip_prefix('"') else { continue };
        if let Some(end) = rest.find('"') {
            let inc = &rest[..end];
            if !inc.is_empty() {
                out.push(inc.to_owned());
            }
        }
    }
    out
}

fn resolve_header(from_file: &Path, root_dir: &Path, include_name: &str) -> Option<PathBuf> {
    if let Some(parent) = from_file.parent() {
        let local = parent.join(include_name);
        if local.is_file() {
            return Some(local);
        }
    }
    let root = root_dir.join(include_name);
    if root.is_file() {
        return Some(root);
    }
    None
}

fn source_fingerprint(
    dir: &Path,
    source: &str,
    compiler_sig: &str,
    gcc: bool,
    header_cache: &Mutex<HashMap<PathBuf, HeaderInfo>>,
) -> Option<String> {
    let src_path = dir.join(source);
    let src_bytes = std::fs::read(&src_path).ok()?;
    let mut h = Hash128::new();
    h.update(&OBJ_CACHE_VERSION.to_le_bytes());
    h.update_str(compiler_sig);
    for flag in FLAGS {
        h.update_str(flag);
    }
    if gcc {
        for flag in GCC_FLAGS {
            h.update_str(flag);
        }
    }
    if !cfg!(windows) {
        for flag in UNIX_FLAGS {
            h.update_str(flag);
        }
    }
    h.update(&src_bytes);

    let mut visited = BTreeSet::new();
    let mut queue = VecDeque::new();
    for inc in extract_local_includes(&src_bytes) {
        if let Some(resolved) = resolve_header(&src_path, dir, &inc) {
            if visited.insert(resolved.clone()) {
                queue.push_back(resolved);
            }
        }
    }
    let mut resolved_digests: Vec<(String, String)> = Vec::new();
    while let Some(hdr_path) = queue.pop_front() {
        let (digest, next_incs) = {
            let mut guard = header_cache.lock().unwrap();
            if let Some(info) = guard.get(&hdr_path) {
                (info.digest.clone(), info.includes.clone())
            } else {
                let bytes = std::fs::read(&hdr_path).ok()?;
                let mut hh = Hash128::new();
                hh.update(&bytes);
                let digest = hh.finish_hex();
                let includes = extract_local_includes(&bytes);
                guard.insert(hdr_path.clone(), HeaderInfo { digest: digest.clone(), includes: includes.clone() });
                (digest, includes)
            }
        };
        let rel = hdr_path.strip_prefix(dir).unwrap_or(&hdr_path).to_string_lossy().replace('\\', "/");
        resolved_digests.push((rel, digest));
        for inc in next_incs {
            if let Some(next_path) = resolve_header(&hdr_path, dir, &inc) {
                if visited.insert(next_path.clone()) {
                    queue.push_back(next_path);
                }
            }
        }
    }
    resolved_digests.sort();
    for (rel, digest) in resolved_digests {
        h.update_str(&rel);
        h.update_str(&digest);
    }
    Some(h.finish_hex())
}

fn obj_hash_path(obj: &Path) -> PathBuf {
    let mut os = obj.as_os_str().to_os_string();
    os.push(".hash");
    PathBuf::from(os)
}

/// makes command run below normal priority, so that a game being played
/// keeps the processor while it compiles.
#[cfg(unix)]
fn lower(command: &mut Command) {
    use std::os::unix::process::CommandExt;
    // SAFETY: setpriority is safe to call between fork and exec
    unsafe {
        command.pre_exec(|| {
            libc::setpriority(libc::PRIO_PROCESS, 0, 10);
            Ok(())
        });
    }
}

#[cfg(windows)]
fn lower(command: &mut Command) {
    use std::os::windows::process::CommandExt;
    const BELOW_NORMAL_PRIORITY_CLASS: u32 = 0x0000_4000;
    command.creation_flags(BELOW_NORMAL_PRIORITY_CLASS);
}

#[cfg(not(any(unix, windows)))]
fn lower(_: &mut Command) {}

/// the memory the system has to spare, MemAvailable on Linux and the free
/// physical memory on Windows, or none when it can't tell.
fn spare_memory() -> Option<u64> {
    #[cfg(target_os = "linux")]
    {
        let info = std::fs::read_to_string("/proc/meminfo").ok()?;
        let line = info.lines().find(|line| line.starts_with("MemAvailable:"))?;
        let kib: u64 = line.split_whitespace().nth(1)?.parse().ok()?;
        Some(kib * 1024)
    }
    #[cfg(windows)]
    {
        #[repr(C)]
        struct MemoryStatus {
            length: u32,
            load: u32,
            total_physical: u64,
            available_physical: u64,
            total_page_file: u64,
            available_page_file: u64,
            total_virtual: u64,
            available_virtual: u64,
            available_extended_virtual: u64,
        }
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn GlobalMemoryStatusEx(status: *mut MemoryStatus) -> i32;
        }
        // SAFETY: the struct is MEMORYSTATUSEX, with its length filled in
        unsafe {
            let mut status: MemoryStatus = std::mem::zeroed();
            status.length = std::mem::size_of::<MemoryStatus>() as u32;
            (GlobalMemoryStatusEx(&mut status) != 0).then_some(status.available_physical)
        }
    }
    #[cfg(not(any(target_os = "linux", windows)))]
    None
}

/// the compiler to build with, the one given or else the one find() picks,
/// when it runs.
pub fn check(given: Option<&Compiler>) -> Result<Compiler, String> {
    let compiler = given.cloned().or_else(Compiler::find);
    if let Some(compiler) = compiler.as_ref().filter(|compiler| compiler.runs()) {
        return Ok(compiler.clone());
    }
    let name = compiler.map(|compiler| compiler.describe()).unwrap_or_else(|| if cfg!(windows) { "gcc" } else { "cc" }.to_owned());
    let suggestion = if cfg!(windows) {
        "install MinGW-w64's gcc, from MSYS2 or WinLibs, or LLVM's clang"
    } else {
        "install one such as gcc or clang"
    };
    Err(format!("there is no C compiler ({name}), {suggestion}, or name it in CC"))
}

/// compiles sources, file names inside dir, and links them into library,
/// telling progress how many of them are done after each one. in the
/// background the compilers run below normal priority and leave a core.
pub fn compile(
    compiler: &Compiler,
    dir: &Path,
    sources: &[String],
    library: &Path,
    progress: Progress,
    background: bool,
) -> Result<(), String> {
    compile_with_stats(compiler, dir, sources, library, progress, background).map(|_| ())
}

pub fn compile_with_stats(
    compiler: &Compiler,
    dir: &Path,
    sources: &[String],
    library: &Path,
    progress: Progress,
    background: bool,
) -> Result<CompileStats, String> {
    compile_planned(compiler, dir, sources, library, progress, background, &|_, _| {})
}

pub(crate) fn compile_planned(
    compiler: &Compiler,
    dir: &Path,
    sources: &[String],
    library: &Path,
    progress: Progress,
    background: bool,
    plan: &dyn Fn(usize, usize),
) -> Result<CompileStats, String> {
    let (objs, mut stats) = objects_planned(compiler, dir, sources, progress, background, plan)?;
    let link_cached = shared_cached(compiler, &objs, library)?;
    stats.link_cached = link_cached;
    Ok(stats)
}

/// compiles sources, file names inside dir, each into an object beside it,
/// stopping when progress says so. a compiler starts once the memory there
/// is to spare holds what it is likely to take, and there is always one
/// running, so a machine with little memory builds slower instead of
/// running out of it.
pub fn objects(
    compiler: &Compiler,
    dir: &Path,
    sources: &[String],
    progress: Progress,
    background: bool,
) -> Result<Vec<PathBuf>, String> {
    objects_with_stats(compiler, dir, sources, progress, background).map(|(objs, _)| objs)
}

pub fn objects_with_stats(
    compiler: &Compiler,
    dir: &Path,
    sources: &[String],
    progress: Progress,
    background: bool,
) -> Result<(Vec<PathBuf>, CompileStats), String> {
    objects_planned(compiler, dir, sources, progress, background, &|_, _| {})
}

pub(crate) fn objects_planned(
    compiler: &Compiler,
    dir: &Path,
    sources: &[String],
    progress: Progress,
    background: bool,
    plan: &dyn Fn(usize, usize),
) -> Result<(Vec<PathBuf>, CompileStats), String> {
    let gcc = compiler.is_gcc();
    let compiler_sig = compiler.version_signature();
    let use_cache = !cache_disabled();
    let header_cache: Mutex<HashMap<PathBuf, HeaderInfo>> = Mutex::new(HashMap::new());

    // GCC spends most of a cold ALBW build optimizing the generated C.
    // Keep existing -O2 objects and the full optimization of hand-written hooks.
    let fast = gcc && sources.iter().any(|name| name == "hand/albw_hooks.c")
        && !std::env::var_os("ALBW_FULL_OPT").is_some_and(|v| v == "1");
    let mut fingerprints: Vec<Option<String>> = sources
        .iter()
        .map(|source| source_fingerprint(dir, source, &compiler_sig, gcc, &header_cache))
        .collect();

    let mut to_compile: Vec<usize> = Vec::new();
    let done = AtomicUsize::new(0);
    let stopped = AtomicBool::new(false);
    let mut cached_count = 0usize;

    for (index, source) in sources.iter().enumerate() {
        let obj = dir.join(source).with_extension("o");
        let hpath = obj_hash_path(&obj);
        let stored = (use_cache && obj.is_file()).then(|| std::fs::read_to_string(&hpath).ok()).flatten();
        let cached = stored.as_deref().map(str::trim);
        let fingerprint = &mut fingerprints[index];
        if fast && source.starts_with("code") && fingerprint.as_deref() != cached {
            // Keep the original flags in the hash and distinguish the final
            // optimization switch so older clients will rebuild these objects.
            if let Some(key) = fingerprint {
                key.insert_str(0, "O1:");
            }
        }
        let hit = cached.is_some() && cached == fingerprint.as_deref();
        if hit {
            cached_count += 1;
        } else {
            to_compile.push(index);
        }
    }

    plan(cached_count, sources.len());
    for count in 1..=cached_count {
        if !progress(count, sources.len()) {
            return Err("stopped".to_owned());
        }
    }
    done.store(cached_count, Ordering::Relaxed);
    let cores = std::thread::available_parallelism().map_or(4, |n| n.get());
    let jobs = if background { cores.saturating_sub(1).max(1) } else { cores };
    let budget = spare_memory().map(|spare| spare.saturating_sub(RESERVE));
    let mem_per_byte = if gcc { GCC_MEMORY_PER_BYTE } else { CLANG_MEMORY_PER_BYTE };
    let needs: Vec<u64> =
        sources.iter().map(|source| std::fs::metadata(dir.join(source)).map_or(0, |m| m.len()) * mem_per_byte).collect();
    to_compile.sort_by_key(|&i| std::cmp::Reverse(needs[i]));

    let compiled_count = AtomicUsize::new(0);
    let state = Mutex::new((0usize, 0u64, 0usize));
    let freed = Condvar::new();
    let failures = Mutex::new(Vec::new());
    if !to_compile.is_empty() {
        std::thread::scope(|scope| {
            for _ in 0..jobs.min(to_compile.len()) {
                scope.spawn(|| loop {
                    let index = {
                        let mut state = state.lock().unwrap();
                        loop {
                            let (next, using, running) = *state;
                            if stopped.load(Ordering::Relaxed) || next == to_compile.len() {
                                break None;
                            }
                            let index = to_compile[next];
                            if running == 0 || budget.is_none_or(|budget| using + needs[index] <= budget) {
                                *state = (next + 1, using + needs[index], running + 1);
                                break Some(index);
                            }
                            state = freed.wait(state).unwrap();
                        }
                    };
                    let Some(index) = index else { break };
                    let source = &sources[index];
                    let path = dir.join(source);
                    let obj = path.with_extension("o");
                    let hpath = obj_hash_path(&obj);
                    let _ = std::fs::remove_file(&hpath);
                    let mut command = compiler.command();
                    if background {
                        lower(&mut command);
                    }
                    let status = command
                        .args(FLAGS)
                        .args(if fast && source.starts_with("code") { &["-O1"][..] } else { &[] })
                        .args(if gcc { GCC_FLAGS } else { &[] })
                        .args(if cfg!(windows) { &[][..] } else { UNIX_FLAGS })
                        .arg("-I")
                        .arg(dir)
                        .arg("-c")
                        .arg(&path)
                        .arg("-o")
                        .arg(&obj)
                        .status();
                    if status.is_ok_and(|s| s.success()) {
                        compiled_count.fetch_add(1, Ordering::Relaxed);
                        if let Some(fp) = &fingerprints[index] {
                            let _ = std::fs::write(&hpath, fp);
                        }
                    } else {
                        failures.lock().unwrap().push(source.clone());
                    }
                    if !progress(done.fetch_add(1, Ordering::Relaxed) + 1, sources.len()) {
                        stopped.store(true, Ordering::Relaxed);
                    }
                    let mut state = state.lock().unwrap();
                    state.1 -= needs[index];
                    state.2 -= 1;
                    freed.notify_all();
                });
            }
        });
    }
    if stopped.into_inner() {
        return Err("stopped".to_owned());
    }
    let failures = failures.into_inner().unwrap();
    if !failures.is_empty() {
        return Err(format!("{} failed to compile, {}", failures.len(), failures.join(" ")));
    }
    let objs = sources.iter().map(|source| dir.join(source).with_extension("o")).collect();
    let stats = CompileStats {
        total: sources.len(),
        cached: cached_count,
        compiled: compiled_count.into_inner(),
        link_cached: false,
    };
    Ok((objs, stats))
}

fn link_fingerprint(compiler: &Compiler, objects: &[PathBuf], use_lld: bool) -> String {
    let mut h = Hash128::new();
    h.update(&OBJ_CACHE_VERSION.to_le_bytes());
    h.update_str(&compiler.version_signature());
    h.update(&[u8::from(use_lld)]);
    for obj in objects {
        let name = obj.file_name().and_then(|n| n.to_str()).unwrap_or("");
        h.update_str(name);
        if let Ok(stored) = std::fs::read_to_string(obj_hash_path(obj)) {
            h.update_str(stored.trim());
        } else if let Ok(meta) = std::fs::metadata(obj) {
            h.update(&meta.len().to_le_bytes());
            if let Ok(modified) = meta.modified() {
                if let Ok(dur) = modified.duration_since(std::time::UNIX_EPOCH) {
                    h.update(&dur.as_nanos().to_le_bytes());
                }
            }
        }
    }
    h.finish_hex()
}

fn shared_cached(compiler: &Compiler, objects: &[PathBuf], library: &Path) -> Result<bool, String> {
    let use_lld = compiler.supports_lld();
    let lhash_path = obj_hash_path(library);
    let expected = link_fingerprint(compiler, objects, use_lld);
    if !cache_disabled()
        && library.is_file()
        && std::fs::read_to_string(&lhash_path).ok().is_some_and(|s| s.trim() == expected)
    {
        return Ok(true);
    }
    let _ = std::fs::remove_file(&lhash_path);
    shared_inner(compiler, objects, library, use_lld)?;
    let _ = std::fs::write(&lhash_path, &expected);
    Ok(false)
}

/// links objects into a shared library. on Windows gcc's runtime goes in
/// with it, so the DLL needs no other DLL beside it.
pub fn shared(compiler: &Compiler, objects: &[PathBuf], library: &Path) -> Result<(), String> {
    shared_inner(compiler, objects, library, compiler.supports_lld())
}

fn shared_inner(compiler: &Compiler, objects: &[PathBuf], library: &Path, use_lld: bool) -> Result<(), String> {
    let mut command = compiler.command();
    if cfg!(windows) && compiler.is_gcc() {
        command.arg("-static-libgcc");
    }
    if use_lld {
        command.arg("-fuse-ld=lld");
    }
    let library = std::path::absolute(library).map_err(|e| format!("linking failed, {e}"))?;
    let rsp = library.with_extension("objects.rsp");
    let mut rsp_body = String::new();
    for obj in objects {
        let abs = std::path::absolute(obj).unwrap_or_else(|_| obj.clone());
        let escaped = abs.to_string_lossy().replace('\\', "/").replace('"', "\\\"");
        rsp_body.push('"');
        rsp_body.push_str(&escaped);
        rsp_body.push_str("\"\n");
    }
    std::fs::write(&rsp, rsp_body).map_err(|e| format!("writing linker response file: {e}"))?;
    let status = command.arg("-shared").arg("-o").arg(&library).arg(format!("@{}", rsp.display())).status();
    let _ = std::fs::remove_file(&rsp);
    finished(status, "linking")
}

/// has command run in the folder objects are all in and gives their names
/// from there, their whole paths when they are not in one. a command line
/// on Windows holds 32767 characters, which the whole paths of the 600
/// objects of Monster Hunter 3 Ultimate or Pokémon Sun pass.
fn from_folder(command: &mut Command, objects: &[PathBuf]) -> Vec<PathBuf> {
    let folder = objects.first().and_then(|object| object.parent()).filter(|folder| !folder.as_os_str().is_empty());
    match folder.filter(|folder| objects.iter().all(|object| object.parent() == Some(*folder))) {
        Some(folder) => {
            command.current_dir(folder);
            objects.iter().map(|object| object.file_name().map_or_else(|| object.clone(), PathBuf::from)).collect()
        }
        None => objects.to_vec(),
    }
}

/// what a tool's run came to, an error saying why when it failed.
fn finished(status: std::io::Result<ExitStatus>, what: &str) -> Result<(), String> {
    match status {
        Ok(status) if status.success() => Ok(()),
        Ok(status) => Err(format!("{what} failed, {status}")),
        Err(error) => Err(format!("{what} failed, {error}")),
    }
}

/// puts objects into a static library.
pub fn archive(objects: &[PathBuf], library: &Path) -> Result<(), String> {
    // ar adds to what is there, which could hold objects no longer built
    if library.exists() {
        std::fs::remove_file(library).map_err(|e| format!("could not replace {}, {e}", library.display()))?;
    }
    let ar = std::env::var("AR")
        .ok()
        .filter(|name| !name.is_empty())
        .or_else(|| ["ar", "llvm-ar"].into_iter().find(|tool| Compiler::new(tool, &[]).runs()).map(str::to_owned))
        .unwrap_or_else(|| "ar".to_owned());
    let library = std::path::absolute(library).map_err(|e| format!("archiving failed, {e}"))?;
    let mut command = Command::new(&ar);
    let objects = from_folder(&mut command, objects);
    finished(command.arg("rcs").arg(library).args(objects).status(), "archiving")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cc_names_a_program_and_what_goes_before_the_rest() {
        assert_eq!(Compiler::named("zig cc"), Compiler::new("zig", &["cc"]));
        assert_eq!(Compiler::named("gcc"), Compiler::new("gcc", &[]));
        // a program that is there stays whole, spaces and all
        let dir = std::env::temp_dir().join(format!("3dsrecomp cc {}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let program = dir.join("my cc");
        std::fs::write(&program, b"").unwrap();
        assert_eq!(Compiler::named(program.to_str().unwrap()), Compiler::new(&program, &[]));
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// a big game's objects link however long their paths are, on Windows
    /// too, where a command line holds 32767 characters.
    #[test]
    fn objects_link_however_long_their_paths_are() {
        let Some(compiler) = Compiler::find() else { return };
        let folder = format!("3dsrecomp {}{}", "a folder with a long name ".repeat(3), std::process::id());
        let dir = std::env::temp_dir().join(folder);
        std::fs::create_dir_all(&dir).unwrap();
        let sources: Vec<String> = (0..400).map(|i| format!("code{i:03}.c")).collect();
        for (i, source) in sources.iter().enumerate() {
            std::fs::write(dir.join(source), format!("int f{i}(void) {{ return {i}; }}\n")).unwrap();
        }
        let length: usize = sources.iter().map(|source| dir.join(source).with_extension("o").as_os_str().len() + 1).sum();
        assert!(length > 32_767, "the whole paths would not fit on a command line on Windows");
        let library = dir.join(if cfg!(windows) { "many.dll" } else { "libmany.so" });
        compile(&compiler, &dir, &sources, &library, &|_, _| true, false).unwrap();
        assert!(library.exists());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn incremental_cache_skips_unchanged_and_tracks_headers() {
        let Some(compiler) = Compiler::find() else { return };
        let dir = std::env::temp_dir().join(format!("3dsrecomp-inc-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("hand")).unwrap();
        std::fs::write(dir.join("shared.h"), "#define SHARED_VAL 1\n").unwrap();
        std::fs::write(dir.join("hand/override.h"), "#include \"shared.h\"\n#define OV_VAL 10\n").unwrap();
        std::fs::write(dir.join("code000.c"), "#include \"shared.h\"\nint a(void) { return SHARED_VAL; }\n").unwrap();
        std::fs::write(dir.join("code001.c"), "int b(void) { return 2; }\n").unwrap();
        std::fs::write(dir.join("hand/hook.c"), "#include \"override.h\"\nint c(void) { return OV_VAL + SHARED_VAL; }\n").unwrap();
        let sources = vec!["code000.c".into(), "code001.c".into(), "hand/hook.c".into()];
        let library = dir.join(if cfg!(windows) { "inc.dll" } else { "libinc.so" });

        let s1 = compile_with_stats(&compiler, &dir, &sources, &library, &|_, _| true, false).unwrap();
        assert_eq!((s1.compiled, s1.cached, s1.link_cached), (3, 0, false));

        let s2 = compile_with_stats(&compiler, &dir, &sources, &library, &|_, _| true, false).unwrap();
        assert_eq!((s2.compiled, s2.cached, s2.link_cached), (0, 3, true));

        std::fs::write(dir.join("hand/override.h"), "#include \"shared.h\"\n#define OV_VAL 20\n").unwrap();
        let s3 = compile_with_stats(&compiler, &dir, &sources, &library, &|_, _| true, false).unwrap();
        assert_eq!((s3.compiled, s3.cached, s3.link_cached), (1, 2, false));

        std::fs::write(dir.join("shared.h"), "#define SHARED_VAL 3\n").unwrap();
        let s4 = compile_with_stats(&compiler, &dir, &sources, &library, &|_, _| true, false).unwrap();
        assert_eq!((s4.compiled, s4.cached, s4.link_cached), (2, 1, false));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn albw_upgrades_keep_optimized_objects_and_rebuild_only_changed_sources() {
        let Some(compiler) = Compiler::find().filter(Compiler::is_gcc) else { return };
        let dir = std::env::temp_dir().join(format!("albw-profile-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("hand")).unwrap();
        std::fs::write(dir.join("code000.c"), "int f(void) { return 1; }\n").unwrap();
        std::fs::write(dir.join("hand/albw_hooks.c"), "int hook(void) { return 1; }\n").unwrap();
        let sources = ["code000.c".to_owned(), "hand/albw_hooks.c".to_owned()];
        let run = |sources: &[String]| objects_with_stats(&compiler, &dir, sources, &|_, _| true, false).unwrap().1;
        // A pre-upgrade -O2 object and a fresh hook.
        run(&sources[..1]);
        let old = run(&sources);
        assert_eq!((old.cached, old.compiled), (1, 1));
        std::fs::write(dir.join("code000.c"), "int f(void) { return 2; }\n").unwrap();
        assert_eq!(run(&sources).compiled, 1);
        assert_eq!(run(&sources).cached, 2);
        std::fs::write(dir.join("hand/albw_hooks.c"), "int hook(void) { return 3; }\n").unwrap();
        assert_eq!(run(&sources).compiled, 1);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_compiler_that_does_not_run_is_turned_down() {
        let error = check(Some(&Compiler::new("/nowhere/cc", &[]))).unwrap_err();
        assert!(error.starts_with("there is no C compiler (/nowhere/cc)"), "{error}");
    }
}
