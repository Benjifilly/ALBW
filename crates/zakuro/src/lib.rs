//! Zakuro's frontend, a window showing the library of games or a game with
//! a menu over it, and the loop that drives the emulated console one frame
//! at a time.

mod albw_adventure;
mod albw_bump;
mod albw_cam;
mod albw_coop;
mod albw_dye;
mod albw_enemy;
mod albw_item;
mod albw_life;
mod albw_map;
mod albw_native;
mod albw_overlay;
mod albw_prog;
// The standalone reservation/client API is exercised by tests/albw_ravio.rs.
// The live shop shares the wallet and retransmission queue with other resources.
#[allow(dead_code)]
mod albw_ravio;
mod albw_wall;
mod albw_world;
mod audio;
mod camera;
mod cli;
mod dualsense;
mod gamepad;
mod gui;
mod i18n;
mod input;
mod library;
mod menus;
mod packs;
mod packs_ui;
mod playtest;
mod microphone;
mod present;
mod preview;
mod pro_controller;
mod recompile;
mod report;
mod settings;
mod theme;
mod zig;
mod update;

use crate::i18n::{tf, tr};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use winit::application::ApplicationHandler;
use winit::event::{ElementState, KeyEvent, MouseButton, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{KeyCode, PhysicalKey};
use winit::window::{Fullscreen, Window, WindowId};

use zakuro_common::Screen;
use zakuro_core::{loader, Config, FrameOutcome, System};
use zakuro_gpu::{layout, GpuScreen, Overlay, PresentError, RendererKind, ScreenImage};

use gui::Gui;
use input::Keyboard;
use library::Library;
use menus::{Action, BossBanner, Menus};
use albw_life::Life;
use zakuro_core::room::{Mac, online};
use present::Backend;
use recompile::{Job, Stage, Toolchain, Wanted};
use settings::{CameraSource, FpsTarget, MicrophoneSource, Renderer, Screens, Settings};

pub use zakuro_core::memory::Memory;
pub use zakuro_core::recompiled::Linked;

use crate::settings::Orientation;

const ALBW_EUR_PROGRAM_ID: u64 = 0x0004_0000_000E_C400;
const AZAHAR_MIGRATED_MARKER: &str = ".azahar_migrated";

/// what a program built on Zakuro shows over its game, worked out from the
/// game's memory: a line kept in a corner, and a notice shown for a moment.
/// a recompiled game can show what the game keeps hidden this way, its
/// alignment, a timer, without drawing into the game's own screens.
pub trait GameOverlay {
    /// called after each frame the game runs, with its memory.
    fn frame(&mut self, memory: &mut Memory) -> OverlayText;

    /// optional rich egui overlay drawn while the game is loaded.
    fn ui(&mut self, _ctx: &egui::Context, _memory: &mut Memory, _panel_open: &mut bool) {}
}

enum OverlayChoice {
    DefaultAlbw,
    Custom(Option<Box<dyn GameOverlay>>),
}

enum ActiveOverlay {
    Albw(albw_overlay::AlbwNativeOverlay),
    Custom(Box<dyn GameOverlay>),
}

impl ActiveOverlay {
    fn applies_to(&self, linked: &Option<Linked>, program_id: Option<u64>) -> bool {
        let linked_match = linked.as_ref().is_none_or(|linked| program_id == Some(linked.program_id()));
        match self {
            ActiveOverlay::Albw(_) => linked_match && program_id == Some(ALBW_EUR_PROGRAM_ID),
            ActiveOverlay::Custom(_) => linked_match,
        }
    }

    fn frame(&mut self, memory: &mut Memory) -> OverlayText {
        match self {
            ActiveOverlay::Albw(albw) => albw.frame(memory),
            ActiveOverlay::Custom(custom) => custom.frame(memory),
        }
    }

    fn ui(&mut self, ctx: &egui::Context, memory: &mut Memory, panel_open: &mut bool) {
        match self {
            ActiveOverlay::Albw(albw) => albw.ui(ctx, memory, panel_open),
            ActiveOverlay::Custom(custom) => custom.ui(ctx, memory, panel_open),
        }
    }

    fn essentials_ui_in_modal(&mut self, ui: &mut egui::Ui, memory: Option<&mut Memory>) {
        match self {
            ActiveOverlay::Albw(albw) => albw.essentials_ui_in_modal(ui, memory),
            ActiveOverlay::Custom(_) => {
                ui.label(tr("ALBW Essentials is unavailable with a custom overlay.").as_ref());
            }
        }
    }
}

/// what a GameOverlay shows after a frame.
#[derive(Default, Clone, Debug, PartialEq, Eq)]
pub struct OverlayText {
    /// a line in the bottom right corner while it is some.
    pub corner: Option<String>,
    /// a notice at the top for a moment, as a saved state's.
    pub notice: Option<String>,
}

/// runs the emulator as the command line says, on recompiled code linked
/// into the program when there is some.
pub fn run(linked: Option<Linked>) {
    run_inner(linked, OverlayChoice::DefaultAlbw);
}

/// runs the emulator as run does, with an overlay over the game.
pub fn run_with(linked: Option<Linked>, overlay: Option<Box<dyn GameOverlay>>) {
    run_inner(linked, OverlayChoice::Custom(overlay));
}

fn run_inner(linked: Option<Linked>, overlay_choice: OverlayChoice) {
    report::init();

    let options = match cli::parse() {
        Ok(options) => options,
        Err(message) => {
            eprintln!("zakuro: {message}");
            std::process::exit(2);
        }
    };
    // a second copy of ALBW opened while another runs plays with a folder of its own
    let player = settings::claim_player();
    if player > 1 {
        seed_player(player);
    }
    let mut settings = Settings::load();
    i18n::set(settings.ui_language.resolve());
    if settings.games.is_none() {
        if let Some(default_roms) = default_rom_folder() {
            settings.games = Some(default_roms);
            settings.save();
        }
    }
    // the console's own number, made the first time and kept, which tells
    // it apart from others over local wireless
    if settings.console_id == 0 {
        use std::hash::{BuildHasher, Hasher};
        let mut hasher = std::collections::hash_map::RandomState::new().build_hasher();
        hasher.write_u128(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |time| time.as_nanos()));
        settings.console_id = hasher.finish() | 1;
        settings.save();
    }

    let data_dir = options.data.clone().map(PathBuf::from).or_else(default_data_dir);
    let mods_dir = shared_mods_data_dir(options.data.as_deref(), data_dir.as_deref());
    if let Some(dir) = &data_dir {
        report::to_file(dir);
        bring_saves(dir);
        bring_azahar_albw_save(dir);
    }

    let user_dir = data_dir
        .as_ref()
        .map(|d| d.join("user"))
        .unwrap_or_else(|| std::env::temp_dir().join("albw-user"));
    let adventures = albw_adventure::AdventureStore::new(&user_dir);
    let _ = adventures.ensure_dirs();
    adventures.cleanup_orphaned_temps();
    adventures.cleanup_stale_sessions(None, Duration::from_secs(7 * 24 * 3600));
    let selected_adventure_id = settings
        .last_adventure_id
        .clone()
        .filter(|id| adventures.load_meta(id).is_ok());
    let pending_guest_copy = adventures.last_valid_guest_copy();

    let overlay = match overlay_choice {
        OverlayChoice::DefaultAlbw => Some(ActiveOverlay::Albw(albw_overlay::AlbwNativeOverlay::with_data_dir(data_dir.as_deref()))),
        OverlayChoice::Custom(custom) => custom.map(ActiveOverlay::Custom),
    };

    let mut gamepads = gamepad::Gamepads::new(settings.pad.clone());
    gamepads.set_touchpad_mode(settings.touchpad_mode);

    let playtest_port = options
        .playtest
        .or_else(|| std::env::var("FRESC_PLAYTEST_PORT").ok().and_then(|v| v.trim().parse::<u16>().ok()));
    let playtest = playtest_port.and_then(|port| {
        playtest::PlaytestBridge::start(port, data_dir.as_deref())
            .inspect_err(|err| log::error!("playtest: {err}"))
            .ok()
    });

    let mut app = App {
        keyboard: Keyboard::new(settings.keys.clone()),
        gamepads,
        scale: options.scale.unwrap_or(settings.scale).max(1),
        layout: settings.layout,
        orientation: settings.orientation,
        top_shape: settings.top_shape,
        vsync: settings.vsync,
        doubled: false,
        options,
        active: settings.clone(),
        settings,
        linked,
        overlay,
        updates: update::Updater::default(),
        preview: preview::Preview::default(),
        pack_loading: None,
        pack_copy: None,
        redraw_again: 2,
        overlay_corner: None,
        library: Library::new(mods_dir.clone()),
        data_dir,
        mods_dir,
        game: None,
        menus: {
            let mut menus = Menus::default();
            menus.slot = 1;
            menus.internet_tab = std::env::current_exe().ok().is_some_and(|p| p.with_file_name("online").join("ALBW-Online.exe").is_file());
            menus
        },
        jobs: Vec::new(),
        waiting: Vec::new(),
        checked_hooks: false,
        download_compiler: false,
        gui: None,
        backend: None,
        window: None,
        audio: None,
        mouse_down: false,
        tilting_from: None,
        cursor: (0.0, 0.0),
        last_title_update: Instant::now(),
        next_frame: Instant::now(),
        skipped: 0,
        shown: 0,
        shown_rate: 0.0,
        spent: Spent::default(),
        paused: false,
        speed_up_held: false,
        speed_up_latched: false,
        fast_forwarding: false,
        audio_gated: false,
        focused: true,
        pad_pointer: None,
        next_shown: Instant::now(),
        stop: false,
        camera: None,
        microphone: None,
        blowing: std::sync::Arc::default(),
        internet: None,
        room_server: None,
        room_addresses: Vec::new(),
        room_search: None,
        last_room_search: None,
        room: None,
        coop: albw_coop::Coop::from_env(),
        map: albw_map::Map::from_env(),
        map_icons: Default::default(),
        companion_hud: Vec::new(),
        prev_hook_counters: None,
        spectator_buttons: Default::default(),
        dlp_guest: None,
        dlp_own: None,
        wireless_reboot: None,
        maximized_before_full_screen: false,
        resize_after_full_screen: false,
        playtest,
        adventures,
        selected_adventure_id,
        hosting_adventure: None,
        adv_host_lock: None,
        adv_host: None,
        adv_guest: None,
        adv_commit_worker: None,
        adv_known_peers: BTreeSet::new(),
        adv_guest_last_hello: None,
        adv_guest_failed_toast_shown: false,
        active_adventure: None,
        active_solo_export: None,
        pending_guest_copy,
        pending_guest_rom: None,
        pending_coop_packets: Vec::new(),
    };

    app.refresh_adventure_view();

    if let Some(dir) = &app.data_dir {
        app.menus.azahar_save_status = Some(albw_save_status(dir));
    }

    if let Some(frames) = app.options.headless {
        app.start();
        if let Some(game) = &mut app.game {
            run_headless(&mut game.system, frames);
        }
        return;
    }

    if let Some(folder) = app.settings.games.clone() {
        app.library.scan(&folder);
    }
    app.refresh_mod_count();
    app.audio = if app.options.mute {
        None
    } else {
        audio::Audio::open(zakuro_core::AUDIO_SAMPLE_RATE).inspect_err(|error| log::warn!("no sound, {error}")).ok()
    };
    app.apply_volume();
    if player == 1 && app.options.data.is_none() && playtest_port.is_none() {
        app.updates.init(app.settings.auto_updates);
    }

    let event_loop = EventLoop::new().expect("create an event loop");
    event_loop.set_control_flow(ControlFlow::Poll);
    if let Err(error) = event_loop.run_app(&mut app) {
        eprintln!("zakuro: {error}");
    } else if app.settings.auto_updates {
        app.updates.install_on_exit();
    }
}

/// opens a folder in the system's file manager.
fn show_folder(folder: &Path) {
    let program = if cfg!(windows) {
        "explorer"
    } else if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    match std::process::Command::new(program).arg(folder).spawn() {
        // waited for so it leaves nothing behind when it closes
        Ok(mut child) => drop(std::thread::spawn(move || child.wait())),
        Err(error) => log::warn!("showing {}: {error}", folder.display()),
    }
}

fn default_rom_folder() -> Option<PathBuf> {
    let var = |name: &str| std::env::var_os(name).filter(|value| !value.is_empty()).map(PathBuf::from);
    if let Some(home) = var("USERPROFILE") {
        let candidate = home.join("Downloads/azahar-windows-msys2-2126.1.2/Jeux");
        if candidate.is_dir() {
            return Some(candidate);
        }
    }
    None
}

fn albw_save_target_dir(data: &Path) -> PathBuf {
    data.join("user").join("savedata").join("00040000000EC400")
}

fn albw_azahar_marker_exists(data: &Path) -> bool {
    albw_save_target_dir(data).join(AZAHAR_MIGRATED_MARKER).is_file()
}

fn albw_save_status(data: &Path) -> String {
    let target = albw_save_target_dir(data);
    let marker = target.join(AZAHAR_MIGRATED_MARKER);
    let slots = (0..=2).filter(|i| target.join(format!("Save_{i}.bin")).is_file()).count();
    let has_common = target.join("SaveCommon.bin").is_file();
    if marker.is_file() {
        if has_common || slots > 0 {
            tf("Migrated from Azahar · Slots: {}{}", &[&slots, &if has_common { " + SaveCommon.bin" } else { "" }])
        } else {
            tr("Azahar migration marker present").into_owned()
        }
    } else if has_common || slots > 0 {
        tf("Local slots: {} · Azahar import available", &[&slots])
    } else if find_azahar_albw_save().is_some() {
        tr("Azahar ALBW EUR save detected (ready to import)").into_owned()
    } else {
        tr("No ALBW EUR save yet (user/savedata/00040000000EC400)").into_owned()
    }
}

fn valid_albw_save_mtime(dir: &Path) -> Option<SystemTime> {
    if !dir.is_dir() {
        return None;
    }
    let common = dir.join("SaveCommon.bin");
    let slot0 = dir.join("Save_0.bin");
    let has_primary = [common.as_path(), slot0.as_path()]
        .into_iter()
        .any(|p| p.is_file() && std::fs::metadata(p).is_ok_and(|m| m.len() > 0));
    if !has_primary {
        return None;
    }
    let mut newest: Option<SystemTime> = None;
    for name in ["SaveCommon.bin", "Save_0.bin", "Save_1.bin", "Save_2.bin"] {
        if let Ok(meta) = std::fs::metadata(dir.join(name)) {
            if let Ok(mtime) = meta.modified() {
                newest = Some(newest.map_or(mtime, |prev| prev.max(mtime)));
            }
        }
    }
    newest.or_else(|| std::fs::metadata(dir).and_then(|m| m.modified()).ok())
}

fn azahar_sdmc_roots() -> Vec<PathBuf> {
    let var = |name: &str| std::env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from);
    let mut roots = Vec::new();
    for env_key in ["APPDATA", "LOCALAPPDATA"] {
        if let Some(base) = var(env_key) {
            roots.push(base.join("Azahar/sdmc/Nintendo 3DS"));
            roots.push(base.join("Citra/sdmc/Nintendo 3DS"));
        }
    }
    if let Some(home) = var("USERPROFILE").or_else(|| var("HOME")) {
        roots.push(home.join("Documents/Azahar/sdmc/Nintendo 3DS"));
        roots.push(home.join(".local/share/azahar-emu/sdmc/Nintendo 3DS"));
        roots.push(home.join(".local/share/citra-emu/sdmc/Nintendo 3DS"));
        roots.push(home.join("Library/Application Support/Azahar/sdmc/Nintendo 3DS"));
        roots.push(home.join("Library/Application Support/Citra/sdmc/Nintendo 3DS"));
        let downloads = home.join("Downloads");
        if let Ok(entries) = std::fs::read_dir(&downloads) {
            for entry in entries.flatten() {
                if entry.file_type().is_ok_and(|ft| ft.is_dir()) {
                    let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
                    if name.starts_with("azahar") || name.starts_with("citra") {
                        roots.push(entry.path().join("user/sdmc/Nintendo 3DS"));
                        roots.push(entry.path().join("sdmc/Nintendo 3DS"));
                    }
                }
            }
        }
    }
    if let Some(xdg) = var("XDG_DATA_HOME") {
        roots.push(xdg.join("azahar-emu/sdmc/Nintendo 3DS"));
        roots.push(xdg.join("citra-emu/sdmc/Nintendo 3DS"));
    }
    roots
}

fn find_newest_azahar_albw_save_in(nintendo_3ds_roots: &[PathBuf]) -> Option<PathBuf> {
    let mut best: Option<(SystemTime, PathBuf)> = None;
    for root in nintendo_3ds_roots {
        let Ok(id0_entries) = std::fs::read_dir(root) else { continue };
        for id0 in id0_entries.flatten() {
            if !id0.file_type().is_ok_and(|ft| ft.is_dir()) {
                continue;
            }
            let Ok(id1_entries) = std::fs::read_dir(id0.path()) else { continue };
            for id1 in id1_entries.flatten() {
                if !id1.file_type().is_ok_and(|ft| ft.is_dir()) {
                    continue;
                }
                for low_id in ["000ec400", "000EC400"] {
                    let candidate = id1.path().join("title/00040000").join(low_id).join("data/00000001");
                    if let Some(mtime) = valid_albw_save_mtime(&candidate) {
                        if best.as_ref().is_none_or(|(best_time, _)| mtime > *best_time) {
                            best = Some((mtime, candidate));
                        }
                    }
                }
            }
        }
    }
    best.map(|(_, path)| path)
}

fn find_azahar_albw_save() -> Option<PathBuf> {
    find_newest_azahar_albw_save_in(&azahar_sdmc_roots())
}

fn import_azahar_albw_save_from(data: &Path, explicit_source: Option<&Path>, force: bool) -> Result<PathBuf, String> {
    let savedata = data.join("user").join("savedata");
    let target = savedata.join("00040000000EC400");
    let marker = target.join(AZAHAR_MIGRATED_MARKER);
    if !force && marker.is_file() {
        return Ok(target);
    }
    let source = match explicit_source {
        Some(path) => {
            if valid_albw_save_mtime(path).is_none() {
                return Err(tf("No ALBW EUR save in {}", &[&path.display()]));
            }
            path.to_path_buf()
        }
        None => find_azahar_albw_save().ok_or_else(|| tr("No Azahar or Citra ALBW EUR save folder found.").into_owned())?,
    };
    if let (Ok(src_can), Ok(dst_can)) = (std::fs::canonicalize(&source), std::fs::canonicalize(&target)) {
        if src_can == dst_can {
            return Ok(target);
        }
    }

    let backup = savedata.join("00040000000EC400.pre_azahar_bak");
    if target.is_dir() && !backup.exists() {
        copy_dir(&target, &backup)
            .map_err(|error| tf("Backup failed · {} ({})", &[&backup.display(), &error]))?;
    }

    if target.is_dir() {
        if let Ok(entries) = std::fs::read_dir(&target) {
            for entry in entries.flatten() {
                let name = entry.file_name();
                let name = name.to_string_lossy();
                if name == "SaveCommon.bin" || (name.starts_with("Save_") && name.ends_with(".bin")) {
                    let _ = std::fs::remove_file(entry.path());
                }
            }
        }
    }

    copy_dir(&source, &target)
        .map_err(|error| tf("Cannot copy {} ({})", &[&target.display(), &error]))?;
    std::fs::write(&marker, format!("source={}\n", source.display()))
        .map_err(|error| tf("Cannot write {} ({})", &[&marker.display(), &error]))?;
    Ok(target)
}

/// Imports the newest Azahar / Citra ALBW EUR save into `<data>/user/savedata/00040000000EC400`.
pub fn import_azahar_albw_save(data: &Path, force: bool) -> Result<PathBuf, String> {
    import_azahar_albw_save_from(data, None, force)
}

/// One-time migration of an existing Azahar ALBW EUR save into ALBW's native savedata directory.
fn bring_azahar_albw_save(data: &Path) {
    if albw_azahar_marker_exists(data) || find_azahar_albw_save().is_none() {
        return;
    }
    match import_azahar_albw_save(data, false) {
        Ok(target) => log::info!("migrated Azahar ALBW EUR save to {}", target.display()),
        Err(error) => log::warn!("could not migrate Azahar ALBW save: {error}"),
    }
}

/// a point of the bottom screen as the window shows it, 0 to 1 across and
/// down, on the console's own screen, turned back as the screens are.
fn window_to_console(orientation: Orientation, (u, v): (f32, f32)) -> (f32, f32) {
    match orientation {
        Orientation::North => (u, v),
        Orientation::East => (v, 1.0 - u),
        Orientation::South => (1.0 - u, 1.0 - v),
        Orientation::West => (1.0 - v, u),
    }
}

/// the other way: a point of the console's screen where the window shows it.
fn console_to_window(orientation: Orientation, (u, v): (f32, f32)) -> (f32, f32) {
    match orientation {
        Orientation::North => (u, v),
        Orientation::East => (1.0 - v, u),
        Orientation::South => (1.0 - u, 1.0 - v),
        Orientation::West => (v, 1.0 - u),
    }
}

fn console_dir_to_window(orientation: Orientation, (dx, dy): (f32, f32)) -> (f32, f32) {
    match orientation {
        Orientation::North => (dx, dy),
        Orientation::East => (-dy, dx),
        Orientation::South => (-dx, -dy),
        Orientation::West => (dy, -dx),
    }
}

/// the system's place for a program's data.
/// A Link Between Worlds' own icon, from the player's copy in the library.
fn albw_icon(library: &Library) -> Option<&Vec<u8>> {
    library.games.iter().find(|game| game.program_id == ALBW_EUR_PROGRAM_ID)?.icon.as_ref()
}

/// the window's name, with the player's number for any but the first
/// ALBW open at once.
fn window_name() -> String {
    match settings::player() {
        1 => theme::APP_NAME.to_owned(),
        player => tf("{} · Player {}", &[&theme::APP_NAME, &player]),
    }
}

fn default_data_dir() -> Option<PathBuf> {
    data_dir_of(settings::player())
}

/// where a player's data is, the first player's the folder itself.
fn data_dir_of(player: u32) -> Option<PathBuf> {
    if let Some(user_dir) = settings::portable_user_dir_of(player) {
        return user_dir.parent().map(Path::to_path_buf);
    }
    let var = |name: &str| std::env::var_os(name).filter(|value| !value.is_empty()).map(PathBuf::from);
    let dir = if cfg!(windows) {
        var("APPDATA")
    } else if cfg!(target_os = "macos") {
        var("HOME").map(|home| home.join("Library/Application Support"))
    } else {
        var("XDG_DATA_HOME").or_else(|| var("HOME").map(|home| home.join(".local/share")))
    };
    dir.map(|dir| settings::player_folder(dir.join("fresc"), player))
}

/// a second copy of ALBW opened while another runs gets a folder of its own, made the
/// first time from the first player's: the same settings under the nickname
/// with the player's number, a console of its own and this computer's room
/// to join, and copies of the saves. the first player's are never touched.
fn seed_player(player: u32) {
    let (Some(own), Some(first)) = (settings::path_of(player), settings::path_of(1)) else { return };
    if own.exists() {
        return;
    }
    let mut settings = std::fs::read_to_string(&first).ok().and_then(|text| Settings::from_toml(&text).ok()).unwrap_or_default();
    let base: String = settings.nickname.trim().chars().take(7).collect();
    settings.nickname = format!("{} {player}", if base.is_empty() { "Player" } else { base.as_str() });
    settings.console_id = 0;
    settings.room_address = format!("127.0.0.1:{}", settings.room_port);
    settings.save();
    let (Some(from), Some(to)) = (data_dir_of(1).map(|dir| dir.join("user")), data_dir_of(player).map(|dir| dir.join("user"))) else { return };
    for part in ["savedata", "extdata"] {
        if from.join(part).is_dir() {
            if let Err(error) = copy_dir(&from.join(part), &to.join(part)) {
                log::warn!("could not copy {part} for player {player}, {error}");
            }
        }
    }
    let _ = std::fs::copy(from.join("fresc.ico"), to.join("fresc.ico"));
    log::info!("player {player} has a folder of its own in {}", to.display());
}

/// how long ago a state was saved, as a person would say it.
fn ago(time: std::time::SystemTime) -> String {
    let seconds = time.elapsed().map_or(0, |elapsed| elapsed.as_secs());
    match seconds {
        0..60 => tr("saved just now").into_owned(),
        60..120 => tr("saved a minute ago").into_owned(),
        120..3600 => tf("{} min ago", &[&(seconds / 60)]),
        3600..7200 => tr("saved an hour ago").into_owned(),
        7200..86400 => tf("{} h ago", &[&(seconds / 3600)]),
        86400..172800 => tr("saved yesterday").into_owned(),
        _ => tf("{} d ago", &[&(seconds / 86400)]),
    }
}

/// saves Zakuro kept in the working directory before it had a place for
/// them, copied there the first time. the old ones stay as they were.
fn bring_saves(data: &Path) {
    if settings::portable_user_dir().is_some() {
        return;
    }
    let (old, new) = (Path::new("user"), data.join("user"));
    if new.exists() || !old.is_dir() {
        return;
    }
    // a copy cut short is left under another name, and tried again
    let partial = data.join("user.copying");
    let copied = std::fs::remove_dir_all(&partial)
        .or_else(|error| if error.kind() == std::io::ErrorKind::NotFound { Ok(()) } else { Err(error) })
        .and_then(|()| copy_dir(old, &partial))
        .and_then(|()| std::fs::rename(&partial, &new));
    match copied {
        Ok(()) => log::info!("copied the saves in ./user to {}, the old ones stay as they were", new.display()),
        Err(error) => log::warn!("could not copy the saves in ./user to {}, {error}", new.display()),
    }
}

fn copy_dir(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let target = to.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_dir(&entry.path(), &target)?;
        } else {
            let src = entry.path();
            std::fs::copy(&src, &target)?;
            if let Ok(mtime) = std::fs::metadata(&src).and_then(|m| m.modified()) {
                if let Ok(dst_file) = std::fs::OpenOptions::new().write(true).open(&target) {
                    let _ = dst_file.set_modified(mtime);
                }
            }
        }
    }
    Ok(())
}

/// builds a System with no title loaded and both screens filled with a
/// solid color, to check the presentation path (framebuffer config -> guest
/// memory -> window) in isolation from any title's boot logic, and that the
/// GPU starts, which a packed release is tried with.
fn paint_test_pattern(config: Config) -> System {
    use zakuro_core::memory::{MemoryRegion, MemoryState, Permission};

    let mut system = System::new(config);
    if system.config.hardware_renderer {
        match system.gpu.enable_hardware_renderer(system.config.resolution, system.config.device.clone(), None) {
            Ok(name) => log::info!("the 3D draws on {name}"),
            Err(error) => log::warn!("the 3D can't draw on the GPU, {error}"),
        }
    }

    // ABGR in memory for format 0 (Rgba8), red = 00 00 00 FF?
    let paint = |system: &mut System, screen: Screen, rgba: [u8; 4]| {
        let width = screen.width();
        let height = screen.height();
        let stride = height * 4;
        let size = stride * width;

        let block = system
            .memory
            .phys
            .allocate(MemoryRegion::Base, size)
            .expect("allocate test pattern framebuffer");

        let vaddr = zakuro_core::services::gsp::physical_to_virtual(system, block.addr);
        system.memory.map(
            vaddr,
            block.addr,
            size,
            Permission::READ | Permission::WRITE,
            MemoryState::Shared,
        );

        let mut pixel = [0u8; 4];
        pixel[3] = rgba[0]; // r
        pixel[2] = rgba[1]; // g
        pixel[1] = rgba[2]; // b
        pixel[0] = rgba[3]; // a
        let mut data = Vec::with_capacity(size as usize);
        for _ in 0..(size / 4) {
            data.extend_from_slice(&pixel);
        }
        system.memory.write_physical(block.addr, &data);

        let index = match screen {
            Screen::Top => 0,
            Screen::Bottom => 1,
        };
        system.set_framebuffer(index, 0, block.addr, block.addr, stride, 0);
    };

    paint(&mut system, Screen::Top, [220, 40, 40, 255]); // red
    paint(&mut system, Screen::Bottom, [40, 90, 220, 255]); // blue
    system
}

fn run_headless(system: &mut System, frames: u64) {
    let start = Instant::now();
    let mut outcome = FrameOutcome::Completed;
    let mut ran = 0;
    for _ in 0..frames {
        outcome = system.run_frame();
        ran += 1;
        if outcome != FrameOutcome::Completed {
            break;
        }
    }
    let elapsed = start.elapsed();
    println!("{outcome:?} after {ran} frames in {elapsed:.2?}");
    println!(
        "{:.1} MIPS, {}",
        system.cpu.cycles as f64 / elapsed.as_secs_f64() / 1e6,
        system.status_line()
    );
    if !system.fatal_errors.is_empty() {
        println!("fatal errors: {}", system.fatal_errors.join("; "));
    }
    for (thread, pc, hits) in system.hot_spots(10) {
        println!("  hot {thread:<8} 0x{pc:08X} {hits}");
    }
}

/// a game being played.
struct Running {
    system: System,
    path: PathBuf,
    name: String,
    /// the inputs written down, ZAKURO_RECORD=file, for playing the run
    /// back.
    recorder: Option<zakuro_core::replay::Recorder>,
    /// the inputs a recording wrote down, ZAKURO_REPLAY=file, played back in
    /// place of the keyboard's and the controllers', and the frames run.
    replay: Option<zakuro_core::replay::Replay>,
    frame: u64,
    /// frames run since counting_since, for the frame rate.
    frames: u32,
    counting_since: Instant,
    fps: f32,
}

impl Running {
    fn new(system: System, path: PathBuf, name: String) -> Running {
        Running {
            system,
            path,
            name,
            recorder: None,
            replay: None,
            frame: 0,
            frames: 0,
            counting_since: Instant::now(),
            fps: 0.0,
        }
    }

    fn count_frame(&mut self) {
        self.frames += 1;
        let elapsed = self.counting_since.elapsed();
        if elapsed >= Duration::from_millis(500) {
            self.fps = self.frames as f32 / elapsed.as_secs_f32();
            self.frames = 0;
            self.counting_since = Instant::now();
        }
    }
}

struct App {
    options: cli::Options,
    /// the settings as the user left them, which get saved.
    settings: Settings,
    /// the settings in force, what the running game has of its own over
    /// the general ones, which is all there is without a game.
    active: Settings,
    linked: Option<Linked>,
    overlay: Option<ActiveOverlay>,
    /// the running game's texture packs being read, and a pack being copied in.
    updates: update::Updater,
    preview: preview::Preview,
    pack_loading: Option<std::sync::mpsc::Receiver<Option<zakuro_gpu::pack::Pack>>>,
    pack_copy: Option<std::sync::mpsc::Receiver<packs::Copying>>,
    /// frames still to draw while the menus otherwise wait, the window having
    /// changed or a frame not having shown.
    redraw_again: u8,
    overlay_corner: Option<String>,
    data_dir: Option<PathBuf>,
    mods_dir: Option<PathBuf>,
    game: Option<Running>,
    library: Library,
    menus: Menus,
    jobs: Vec<Job>,
    /// the games waiting for their turn to recompile, the next one first.
    waiting: Vec<Wanted>,
    checked_hooks: bool,
    /// the player said yes to downloading a compiler for the next recompile.
    download_compiler: bool,
    gui: Option<Gui>,
    // backend must be declared (and therefore dropped) before window, Rust
    // drops struct fields in declaration order, and the GL surface's Drop
    // calls eglDestroySurface, which on Wayland does a protocol round-trip
    // against the window's wl_surface.
    backend: Option<Backend>,
    window: Option<Window>,
    keyboard: Keyboard,
    gamepads: gamepad::Gamepads,
    audio: Option<audio::Audio>,
    /// the window's size, times the console's.
    scale: u32,
    /// how the screens are arranged.
    layout: Screens,
    orientation: Orientation,
    /// how wide the top screen shows.
    top_shape: settings::TopShape,
    vsync: bool,
    /// a picture in between each two of the game's goes up too, the game's
    /// own half a frame after it.
    doubled: bool,
    /// the left button is down, and where the pointer is, in window pixels.
    mouse_down: bool,
    /// where the pointer was when the right button went down, which tilts
    /// the console while held.
    tilting_from: Option<(f32, f32)>,
    cursor: (f32, f32),
    last_title_update: Instant,
    /// when the next frame is due. frames run to a schedule rather than one
    /// after another, so that a slow one is made up by those after it and
    /// the sound, made as the console runs, keeps up.
    next_frame: Instant,
    /// frames in a row not shown while catching up.
    skipped: u32,
    /// frames shown since the title was last updated.
    shown: u32,
    /// pictures shown a second, as last counted.
    shown_rate: f32,
    /// how long emulating and showing frames took since the title was last
    /// updated, for the frame rate's log.
    spent: Spent,
    /// stopped with Pause, without the menu.
    paused: bool,
    /// the speed-up key is held down.
    speed_up_held: bool,
    /// the speed-up button turned the speed up on, when it toggles.
    speed_up_latched: bool,
    /// the game runs sped up, its sound left out.
    fast_forwarding: bool,
    /// the sound is held while the game runs sped up.
    audio_gated: bool,
    focused: bool,
    /// where the pointer was hidden for a controller moving around the
    /// menus, until the mouse moves again.
    pad_pointer: Option<(f32, f32)>,
    /// when fast forward shows its next frame, on a grid at the console's
    /// frame rate.
    next_shown: Instant,
    stop: bool,
    /// what the running game's cameras were given to see, to give them
    /// another only when the settings change it.
    camera: Option<(CameraSource, Option<PathBuf>)>,
    /// what the running game's microphone was given to hear, the same way.
    microphone: Option<MicrophoneSource>,
    /// set while the blowing key is held, which the microphone hears.
    blowing: std::sync::Arc<std::sync::atomic::AtomicBool>,
    /// the room this program holds open, and the one it is in.
    room_server: Option<zakuro_core::room::Server>,
    internet: Option<online::Session>,
    /// where the others reach the room this program holds open.
    room_addresses: Vec<(String, String)>,
    /// a look for rooms on this computer and its network under way, and when
    /// the last one started.
    room_search: Option<std::sync::mpsc::Receiver<Vec<zakuro_core::room::Found>>>,
    last_room_search: Option<Instant>,
    room: Option<zakuro_core::room::Connection>,
    /// A Link Between Worlds' co-op, the others' Links in this game.
    coop: albw_coop::Coop,
    /// the others on the bottom screen's map, and the player's icon there.
    map: albw_map::Map,
    map_icons: [Option<egui::TextureHandle>; settings::LinkColour::ALL.len()],
    companion_hud: Vec<albw_cam::CompanionHudMarker>,
    prev_hook_counters: Option<albw_coop::HookCounters>,
    /// the buttons held last frame, for a co-op spectator's L and R.
    spectator_buttons: zakuro_core::services::hid::PadState,
    /// Download Play as a guest, while in a room with no game running.
    dlp_guest: Option<zakuro_core::download_play::Guest>,
    /// the player's own copy of the child joined for, played in place of
    /// one sent.
    dlp_own: Option<PathBuf>,
    /// the network the next game joins as it starts, the host's of a
    /// Download Play child.
    wireless_reboot: Option<[u8; 16]>,
    /// the window was maximized when it went full screen, which leaving
    /// full screen brings back.
    maximized_before_full_screen: bool,
    /// the layout or the scale changed while the window was full screen,
    /// which kept its size, so leaving full screen fits the window to them.
    resize_after_full_screen: bool,
    playtest: Option<playtest::PlaytestBridge>,
    adventures: albw_adventure::AdventureStore,
    selected_adventure_id: Option<String>,
    hosting_adventure: Option<(albw_adventure::AdventureMeta, albw_adventure::SaveBundle, albw_adventure::AdventureLock)>,
    adv_host_lock: Option<albw_adventure::AdventureLock>,
    adv_host: Option<albw_adventure::AdventureHostSender>,
    adv_guest: Option<albw_adventure::AdventureGuestReceiver>,
    adv_commit_worker: Option<albw_adventure::SaveCommitWorker>,
    adv_known_peers: BTreeSet<Mac>,
    adv_guest_last_hello: Option<Instant>,
    adv_guest_failed_toast_shown: bool,
    active_adventure: Option<ActiveAdventure>,
    active_solo_export: Option<albw_adventure::AdventureMeta>,
    pending_guest_copy: Option<albw_adventure::GuestCopyInfo>,
    pending_guest_rom: Option<PathBuf>,
    pending_coop_packets: Vec<(Mac, Vec<u8>)>,
}

#[derive(Debug, Clone)]
struct ActiveAdventure {
    id: String,
    name: String,
    savedata_dir: PathBuf,
    is_host: bool,
    revision: u64,
    session_id: String,
}

static SESSION_COUNTER: AtomicU64 = AtomicU64::new(1);

fn next_session_id() -> String {
    let nanos = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0u128, |d| d.as_nanos());
    let seq = SESSION_COUNTER.fetch_add(1, Ordering::Relaxed);
    let pid = std::process::id();
    let id = format!("sess-{:x}-{pid:x}-{seq:x}", (nanos & 0xFFFF_FFFF_FFFF) as u64);
    if id.len() <= 48 { id } else { id[..48].to_owned() }
}

fn format_unix_ago(ts: u64) -> String {
    if ts == 0 {
        return tr("Not saved yet").into_owned();
    }
    ago(UNIX_EPOCH + Duration::from_secs(ts))
}

/// how long each step of the loop took, its mean and its longest.
#[derive(Default)]
struct Spent {
    emulating: Times,
    showing: Times,
}

#[derive(Default)]
struct Times {
    total: Duration,
    longest: Duration,
    count: u32,
}

impl Times {
    fn add(&mut self, time: Duration) {
        self.total += time;
        self.longest = self.longest.max(time);
        self.count += 1;
    }
}

impl std::fmt::Display for Times {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mean = self.total.as_secs_f64() * 1e3 / self.count.max(1) as f64;
        write!(f, "{mean:.1} ms, at most {:.1}", self.longest.as_secs_f64() * 1e3)
    }
}

/// one 3DS frame, about 16.71 ms.
const FRAME_TIME: Duration =
    Duration::from_nanos(zakuro_core::CYCLES_PER_FRAME * 1_000_000_000 / zakuro_core::kernel::thread::CPU_CLOCK_HZ);
/// how far behind the schedule may fall before it starts over instead of
/// running fast to catch up, after a pause say.
const CATCH_UP_LIMIT: Duration = Duration::from_millis(200);
/// frames that may go unshown in a row while catching up.
const MAX_SKIPPED: u32 = 4;

/// whether a frame goes unshown, the game running behind the schedule with
/// a presenter that waits for the display, and fewer than MAX_SKIPPED
/// unshown before it.
fn skips_showing(playing: bool, behind: bool, waits: bool, skipped: u32) -> bool {
    playing && behind && waits && skipped < MAX_SKIPPED
}

/// what the player is told when the 3D can't be drawn on the GPU.
const GPU_FALLBACK: &str = "Vulkan unavailable. Software rendering is slower and disables texture packs. Update your graphics driver or turn off Hardware rasterizer in Video.";

impl ApplicationHandler for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }

        let size = if self.options.rom.is_none() && !self.options.test_pattern && self.options.scale.is_none() {
            winit::dpi::LogicalSize::new(1180u32, 760u32).into()
        } else {
            self.window_size()
        };
        let attributes = Window::default_attributes()
            .with_title(window_name())
            .with_window_icon(albw_icon(&self.library).and_then(|icon| theme::window_icon(icon, library::ICON_SIZE)))
            .with_inner_size(size);
        let renderer = self.options.renderer.unwrap_or(match self.settings.renderer {
            Renderer::Vulkan => RendererKind::Vulkan,
            Renderer::OpenGl => RendererKind::OpenGl,
        });

        let backend = Backend::create(event_loop, attributes.clone(), renderer).or_else(|error| {
            if renderer != RendererKind::Vulkan {
                return Err(error);
            }
            // a machine without a working Vulkan driver still gets a window
            log::warn!("could not start the Vulkan backend, {error}, presenting with OpenGL instead");
            Backend::create(event_loop, attributes, RendererKind::OpenGl)
        });
        match backend {
            Ok((window, mut backend)) => {
                log::info!("presenting with the {} backend", backend.name());
                backend.set_layout(self.active.screen_layout());
                backend.set_orientation(self.orientation.screen_orientation());
                backend.set_top_width(self.active.top_shape.width());
                backend.set_scaling(self.active.filter.screens(), self.active.integer_scale);
                backend.set_stereo(self.active.stereo());
                set_backend_vsync(&mut backend, self.active.vsync);
                self.vsync = self.active.vsync;
                self.gui = Some(Gui::new(&window));
                self.window = Some(window);
                self.backend = Some(backend);
                // the game the command line names starts on the device the
                // presenter may lend the renderer, once there is one
                self.start();
            }
            Err(error) => {
                eprintln!("zakuro: could not start the {renderer:?} backend: {error}");
                self.shutdown();
                event_loop.exit();
            }
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        // the speed-up key, Tab unless changed, speeds the game up while it
        // runs, it does not move the interface's focus around
        let (speed_key, repeat) = match &event {
            WindowEvent::KeyboardInput { event, .. } => (event.physical_key == PhysicalKey::Code(self.settings.speed_up_key), event.repeat),
            _ => (false, false),
        };
        let in_game = self.game.as_ref().is_some_and(|game| game.system.keyboard_request().is_none())
            && !self.menus.over_game();
        // a key held down keeps repeating over a message too
        let withheld = speed_key && (in_game || (repeat && self.game.is_some()));
        // the pointer hidden for a controller comes back once the mouse
        // moves, not for the moves Windows sends where it stands
        let still_pointer = match (&event, self.pad_pointer) {
            (WindowEvent::CursorMoved { position, .. }, Some((x, y))) => (position.x as f32 - x).abs() + (position.y as f32 - y).abs() < 4.0,
            _ => false,
        };
        if let (WindowEvent::CursorMoved { .. }, false, Some(_)) = (&event, still_pointer, self.pad_pointer) {
            self.pad_pointer = None;
            if let Some(window) = &self.window {
                window.set_cursor_visible(true);
            }
        }
        let withheld = withheld || still_pointer;
        let consumed = match (&mut self.gui, &self.window) {
            (Some(gui), Some(window)) if !withheld => gui.event(window, &event),
            _ => false,
        };
        match event {
            WindowEvent::CloseRequested => {
                self.shutdown();
                event_loop.exit();
            }
            // keys let go while another window has the keyboard never come
            WindowEvent::Focused(focused) => {
                self.focused = focused;
                if !focused {
                    self.speed_up_held = false;
                    self.blow(false);
                    self.keyboard.release();
                }
            }
            WindowEvent::Resized(size) => {
                if let Some(backend) = &mut self.backend {
                    backend.resize(size.width, size.height);
                }
                self.redraw_again = 2;
            }
            WindowEvent::KeyboardInput { event, .. } => self.key(event, consumed),
            WindowEvent::MouseInput { state, button, .. } => {
                if button == MouseButton::Left {
                    self.mouse_down = state == ElementState::Pressed && !self.pointer_taken(consumed);
                    self.touch();
                }
                if button == MouseButton::Right {
                    let pressed = state == ElementState::Pressed && !self.pointer_taken(consumed);
                    self.tilting_from = pressed.then_some(self.cursor);
                    self.tilt();
                }
            }
            WindowEvent::CursorMoved { position, .. } => {
                self.cursor = (position.x as f32, position.y as f32);
                self.touch();
                self.tilt();
            }
            WindowEvent::RedrawRequested => self.step(event_loop),
            _ => {}
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        self.poll_playtest(event_loop);
        if let Some(message) = self.updates.poll(self.settings.auto_updates) {
            self.menus.toast = Some((message, Instant::now()));
        }
        if self.menus.update_status != self.updates.status {
            self.menus.update_status.clone_from(&self.updates.status);
            self.redraw_again = 2;
        }
        if self.stop {
            self.shutdown();
            event_loop.exit();
            return;
        }
        if self.busy() {
            event_loop.set_control_flow(ControlFlow::Poll);
            if let Some(window) = &self.window {
                window.request_redraw();
            }
            return;
        }
        // with no game running, the menus draw only when something changes,
        // waking now and then for the controllers
        let before = (self.menus.menu_open, self.menus.over_game());
        self.poll_gamepads();
        self.look_for_rooms();
        let toggled = before != (self.menus.menu_open, self.menus.over_game());
        let plugged = self.gamepads.touch_status().connected != self.menus.touch_status.connected;
        let again = self.redraw_again > 0;
        self.redraw_again = self.redraw_again.saturating_sub(1);
        let due = self.preview.next_poll.is_some_and(|at| Instant::now() >= at) || again || toggled || plugged || self.gui.as_ref().is_some_and(Gui::repaint_due);
        if let (true, Some(window)) = (due, &self.window) {
            window.request_redraw();
        }
        let wake = Instant::now() + Duration::from_millis(16);
        let at = self.gui.as_ref().and_then(Gui::repaint_at).map_or(wake, |at| at.min(wake));
        event_loop.set_control_flow(ControlFlow::WaitUntil(at));
    }
}

impl App {
    /// whether frames have to keep coming: a game runs, not held by the menu,
    /// or something goes on in the background that the menus show.
    fn busy(&self) -> bool {
        let running = self.game.as_ref().is_some_and(|game| !self.paused && !self.menus.over_game() && game.system.keyboard_request().is_none());
        running
            || self.stop
            || self.library.is_scanning()
            || !self.waiting.is_empty()
            || self.jobs.iter().any(|job| !job.stage().finished())
            || self.pack_copy.is_some()
            || self.pack_loading.is_some()
            // Keep polling EOS while connecting from the idle library, before a room exists.
            || self.internet.is_some()
            || self.room.is_some()
            || self.adv_guest.is_some()
            || self.adv_commit_worker.is_some()
            || self.dlp_guest.is_some()
            || self.playtest.as_ref().is_some_and(playtest::PlaytestBridge::is_active)
    }
}

/// mods and texture packs come from player 1's folder so extra instances share
/// them without duplicating gigabytes of packs while keeping separate saves.
fn shared_mods_data_dir(options_data: Option<&str>, data_dir: Option<&Path>) -> Option<PathBuf> {
    if options_data.is_some() {
        if let Some(dir) = data_dir {
            if dir.parent().is_some_and(|p| p.file_name().is_some_and(|n| n == "players")) {
                if let Some(root) = dir.parent().and_then(Path::parent) {
                    if root.join("mods").is_dir() {
                        return Some(root.to_path_buf());
                    }
                }
            }
        }
        return data_dir.map(Path::to_path_buf);
    }
    data_dir_of(1).or_else(|| data_dir.map(Path::to_path_buf))
}

impl App {
    fn mods_data_dir(&self) -> Option<&Path> {
        self.mods_dir.as_deref().or(self.data_dir.as_deref())
    }

    /// the id of the running game, none without one, or with the test
    /// pattern.
    fn program_id(&self) -> Option<u64> {
        Some(self.game.as_ref()?.system.title.as_ref()?.program_id())
    }

    /// the console's settings for a game, from the command line and the
    /// settings it plays with.
    fn config(&self, settings: &Settings) -> Config {
        let interpret = self.options.interpreter || !settings.recompiled;
        Config {
            new3ds: self.options.new3ds,
            data_dir: self.data_dir.clone(),
            mods_dir: self.mods_data_dir().map(Path::to_path_buf),
            language: settings.language.code(),
            recompiled: self.options.recompiled.clone().filter(|_| !interpret).map(Into::into),
            linked: self.linked.filter(|_| !interpret),
            find_recompiled: !interpret,
            hardware_renderer: self.options.hardware_rasterizer.unwrap_or(settings.hardware_rasterizer),
            texture_packs: settings.texture_packs,
            interpolate: settings.frame_interpolation,
            enhancements: settings
                .enhancements
                .iter()
                .filter_map(|(id, names)| Some((u64::from_str_radix(id, 16).ok()?, names.clone())))
                .collect(),
            resolution: settings.resolution,
            device: self.backend.as_ref().and_then(Backend::shared_device),
            username: self.nickname(),
            console_id: settings.console_id,
            slider_3d: settings.slider_3d(),
            ..Config::default()
        }
    }

    /// starts what the command line asks for, the test pattern or a game.
    fn start(&mut self) {
        if self.options.test_pattern {
            // the test pattern has no CPU program to run, paused keeps just
            // presenting what is there
            let system = paint_test_pattern(self.config(&self.settings));
            self.game = Some(Running::new(system, PathBuf::new(), "test pattern".to_owned()));
            self.paused = true;
        } else if let Some(rom) = self.options.rom.clone() {
            if let Err(error) = self.play(Path::new(&rom)) {
                eprintln!("zakuro: {error}");
                std::process::exit(1);
            }
        }
        if self.options.profile {
            if let Some(game) = &mut self.game {
                game.system.enable_profiler();
            }
        }
    }

    fn effective_settings(&self, program_id: Option<u64>) -> Settings {
        let env_flag = |name: &str| std::env::var_os(name).is_some_and(|v| v != "0" && !v.is_empty());
        let mut active = self.settings.for_game(program_id);
        if env_flag("FRESC_FORCE_120FPS") {
            active.target_fps = FpsTarget::Hz120;
            active.frame_interpolation = true;
        }
        if env_flag("FRESC_FORCE_NO_PACKS") {
            active.texture_packs = false;
        }
        active
    }

    /// starts the game at path, in place of any other, with what it has of
    /// its own in the settings.
    fn play(&mut self, path: &Path) -> Result<(), String> {
        // the old game and what it holds on the GPU go first, its sound too,
        // and the overlay's line about it
        self.preview = preview::Preview::default();
        self.pack_loading = None;
        self.game = None;
        self.overlay_corner = None;
        self.prev_hook_counters = None;
        self.menus.life_hud = Default::default();
        self.menus.boss_banner = None;
        if let Some(audio) = &self.audio {
            audio.clear();
        }
        // a Download Play guest goes with the game
        self.dlp_guest = None;
        // one from the command line isn't in the library, or not yet, and
        // a Download Play child listed apart from its game is there with no id
        let known = self.library.games.iter().find(|game| game.path == path && game.problem.is_none()).map(|game| game.program_id);
        let program_id = known.or_else(|| Some(zakuro_fs::Title::load(path).ok()?.program_id()));
        self.active = self.effective_settings(program_id);
        let started = self.start_game(path);
        if started.is_err() {
            self.active = self.settings.clone();
        } else {
            self.menus.show_menu_hint();
        }
        self.apply_vsync();
        self.apply_layout();
        started
    }

    /// loads the game at path, which the settings in force are for.
    fn start_game(&mut self, path: &Path) -> Result<(), String> {
        let mut config = self.config(&self.active);
        config.wireless_reboot = self.wireless_reboot.take();
        // the update, DLC and Download Play child found with the game in
        // the library
        if let Some(game) = self.library.games.iter().find(|game| game.path == path) {
            config.texture_pack_folders = self.texture_pack_folders(game.program_id);
            config.update = game.update.as_ref().map(|update| update.path.clone());
            config.dlc = game.dlc.iter().map(|dlc| dlc.path.clone()).collect();
            config.dlp_child = game.dlp_child.as_ref().map(|child| child.path.clone());
        } else if let Some((update, dlc, dlp_child)) = library::addons_beside(path) {
            // one from the command line starts before the library's scan is
            // in, or isn't in its folder: what's next to it goes with it
            config.update = update.map(|update| update.path);
            config.dlc = dlc.into_iter().map(|dlc| dlc.path).collect();
            config.dlp_child = dlp_child.map(|child| child.path);
        }
        // a recording starts the clock at a known time, for playing it back
        let record = std::env::var_os("ZAKURO_RECORD").map(PathBuf::from);
        let clock = zakuro_core::memory::config::host_clock();
        if record.is_some() {
            config.clock = Some(clock);
        }
        // and plays back from the clock it was made at
        let replay = match std::env::var_os("ZAKURO_REPLAY").map(PathBuf::from) {
            Some(file) => {
                let replay = zakuro_core::replay::Replay::open(&file).map_err(|error| format!("could not read {}, {error}", file.display()))?;
                log::info!("playing back the inputs in {}", file.display());
                config.clock = Some(replay.clock());
                Some(replay)
            }
            None => None,
        };
        let mut system = loader::load(path, config).map_err(|error| format!("could not open {}, {error}", path.display()))?;
        if system.title.as_ref().is_some_and(|t| t.program_id() == ALBW_EUR_PROGRAM_ID) {
            if let Err(err) = system.services.fs.set_savedata_override(self.desired_savedata_override()) {
                log::warn!("savedata override rejected: {err}");
                return Err(tr("Cannot switch save while the game has save files open.").into_owned());
            }
        }
        let outdated = system.recompiled.as_ref().is_some_and(|code| code.outdated());
        // the settings ask for the 3D on the GPU, but Vulkan didn't start:
        // only the log said so, while the game ran slowly
        let in_software = system.config.hardware_renderer && !system.gpu.draws_on_gpu();
        let name = self
            .library
            .games
            .iter()
            .find(|game| game.path == path)
            .map(|game| game.name.clone())
            .or_else(|| Some(library::Smdh::parse(system.title.as_ref()?.exefs_file("icon")?)?.name).filter(|name| !name.is_empty()))
            .or_else(|| path.file_stem().map(|stem| stem.to_string_lossy().into_owned()))
            .unwrap_or_default();
        let mut game = Running::new(system, path.to_owned(), name);
        game.replay = replay;
        if let Some(record) = record {
            match zakuro_core::replay::Recorder::create(&record, clock) {
                Ok(recorder) => {
                    log::info!("recording the inputs to {}", record.display());
                    game.recorder = Some(recorder);
                }
                Err(error) => log::warn!("could not record to {}, {error}", record.display()),
            }
        }
        // both can be so, and the GPU's is what explains a slow game
        let notes: Vec<String> = [
            in_software.then(|| tr(GPU_FALLBACK).into_owned()),
            outdated.then(|| {
                tf("{} was built with an older ALBW. Recompile from the library to update.", &[&game.name])
            }),
        ]
        .into_iter()
        .flatten()
        .collect();
        if !notes.is_empty() {
            self.menus.message = Some(notes.join("\n\n"));
        }
        self.game = Some(game);
        self.coop.forget();
        self.apply_pacing();
        // the new game's cameras see what the settings say, and it plays
        // in the room the player is in
        self.camera = None;
        self.apply_camera();
        self.microphone = None;
        self.apply_microphone();
        self.link_room();
        // nothing left open holds the game back
        self.menus.menu_open = false;
        self.close_sub_modals();
        self.menus.enhancements_open = self.settings.quick_enhancements_open;
        self.keyboard.release();
        self.paused = false;
        self.next_frame = Instant::now();
        self.next_shown = Instant::now();
        Ok(())
    }

    fn any_sub_modal(&self) -> bool {
        self.menus.settings_open
            || self.menus.mods_open
            || self.menus.albw_essentials_open
            || self.menus.multiplayer_open
            || self.menus.adventure_modal_open
            || self.menus.cheats_open
            || self.menus.game_settings.is_some()
    }

    fn close_sub_modals(&mut self) {
        self.menus.close_ingame_submodals();
    }

    fn back_to_library(&mut self) {
        self.preview = preview::Preview::default();
        self.pack_loading = None;
        self.game = None;
        self.coop.forget();
        self.prev_hook_counters = None;
        self.menus.life_hud = Default::default();
        self.menus.boss_banner = None;
        self.overlay_corner = None;
        if let Some(room) = &self.room {
            room.playing("");
        }
        if let Some(audio) = &self.audio {
            audio.clear();
        }
        self.audio_gated = false;
        self.menus.menu_open = false;
        self.close_sub_modals();
        self.menus.enhancements_open = false;
        self.menus.menu_hint_until = None;
        self.keyboard.release();
        // what the game had of its own goes with it
        self.active = self.settings.clone();
        self.apply_vsync();
        self.apply_layout();
        if self.room.is_none() {
            self.active_solo_export = None;
            self.refresh_adventure_view();
        }
    }

    fn toggle_ingame_menu(&mut self) {
        let opening = !self.menus.menu_open;
        self.menus.menu_open = opening;
        if opening {
            self.menus.enhancements_open = false;
        } else {
            self.close_sub_modals();
        }
        self.keyboard.release();
    }

    /// arranges the screens another way, for the running game alone when it
    /// has an arrangement of its own.
    fn set_layout(&mut self, layout: Screens) {
        let own = self.program_id().and_then(|id| self.settings.per_game.get_mut(&settings::game_key(id)));
        match own.filter(|own| own.layout.is_some()) {
            Some(own) => own.layout = Some(layout),
            None => self.settings.layout = layout,
        }
        self.settings.save();
        self.active = self.settings.for_game(self.program_id());
        self.apply_layout();
    }

    fn key(&mut self, event: KeyEvent, consumed: bool) {
        let pressed = event.state == ElementState::Pressed;
        // the first arrow pressed in a menu lands on its first row
        let in_menus = (self.game.is_some() && self.menus.over_game()) || (self.game.is_none() && self.menus.title_modal_open());
        let vertical = matches!(event.logical_key, winit::keyboard::Key::Named(winit::keyboard::NamedKey::ArrowUp | winit::keyboard::NamedKey::ArrowDown));
        if pressed && in_menus && vertical {
            if let Some(gui) = self.gui.as_ref().filter(|gui| !gui.has_focus()) {
                theme::request_focus_first(&gui.ctx);
            }
        }
        let PhysicalKey::Code(code) = event.physical_key else { return };
        // Escape leaves a controller binding waiting for a button as it was
        if pressed && code == KeyCode::Escape && self.menus.rebinding_pad.take().is_some() {
            return;
        }
        // a binding waiting for a key takes it, Escape leaves it as it was
        if let (true, Some(index)) = (pressed, self.menus.rebinding) {
            self.menus.rebinding = None;
            if code != KeyCode::Escape {
                if index == menus::SPEED_UP_BINDING {
                    self.settings.speed_up_key = code;
                } else if let Some((_, key)) = self.settings.keys.all_mut().into_iter().nth(index) {
                    *key = code;
                }
                self.apply_settings();
            }
            return;
        }
        let speed_key = self.settings.speed_up_key;
        if code == speed_key && !event.repeat && !self.settings.keys.binds(speed_key) {
            if self.in_multiplayer() {
                self.speed_up_held = false;
                self.speed_up_latched = false;
                if pressed && self.game.is_some() && !self.menus.over_game() {
                    self.menus.toast = Some(("Speed-up is solo only".into(), Instant::now()));
                }
            } else if !self.settings.speed_up_toggles {
                self.speed_up_held = pressed && self.game.is_some();
            } else if pressed && self.game.is_some() && !self.menus.over_game() {
                self.speed_up_latched = !self.speed_up_latched;
            }
        }
        if pressed && !event.repeat {
            match code {
                KeyCode::Escape if self.game.is_some() && self.menus.menu_open && self.any_sub_modal() => {
                    self.menus.back_in_menu();
                    return;
                }
                KeyCode::Escape | KeyCode::F1 if self.game.is_some() => {
                    self.toggle_ingame_menu();
                    return;
                }
                KeyCode::Pause if self.game.is_some() => {
                    self.paused = !self.paused;
                    log::info!("{}", if self.paused { "paused" } else { "resumed" });
                }
                KeyCode::F3 => {
                    self.menus.coop_debug_open = !self.menus.coop_debug_open;
                }
                KeyCode::F4 if self.game.is_some() => {
                    self.menus.enhancements_open = !self.menus.enhancements_open;
                    if self.menus.enhancements_open {
                        self.menus.menu_open = false;
                        self.menus.albw_essentials_open = false;
                    }
                }
                KeyCode::F9 => self.set_layout(self.active.layout.next()),
                KeyCode::F10 if self.active.layout.other_screen() != self.active.layout => self.set_layout(self.active.layout.other_screen()),
                KeyCode::F11 => self.toggle_fullscreen(),
                KeyCode::F5 if self.game.is_some() => self.save_state(),
                KeyCode::F7 if self.game.is_some() => {
                    if let Some(banner) = self.menus.boss_banner.clone() {
                        self.join_boss_arena(banner.arena, &banner.boss_name);
                    }
                }
                KeyCode::F8 if self.game.is_some() => self.load_state(),
                _ => {}
            }
        }
        let to_game = self.game.is_some()
            && !self.menus.over_game()
            && !consumed
            && !self.gui.as_ref().is_some_and(Gui::wants_keyboard);
        // blowing into the microphone while M is held
        if code == KeyCode::KeyM && !event.repeat && !self.settings.keys.binds(KeyCode::KeyM) && (to_game || !pressed) {
            self.blow(pressed);
        }
        // letting go always gets through, so that no button stays held
        if to_game || !pressed {
            self.keyboard.key(event.physical_key, pressed);
        }
    }

    /// takes in the controllers' buttons, a binding waiting for one takes
    /// it, and Home opens and closes the menu over the game.
    fn poll_gamepads(&mut self) {
        let buttons = self.gamepads.poll();
        if !self.focused && !self.active.allow_background_input {
            return;
        }
        let navigating = self.game.is_none() || self.menus.over_game();
        for button in buttons {
            if let Some(index) = self.menus.rebinding_pad.take() {
                if index == menus::SPEED_UP_BINDING {
                    self.settings.speed_up_button = button;
                } else if let Some((_, bound)) = self.settings.pad.all_mut().into_iter().nth(index) {
                    *bound = button;
                }
                self.apply_settings();
            } else if button == self.settings.speed_up_button
                && self.settings.speed_up_toggles
                && self.game.is_some()
                && !navigating
                && self.settings.pad.map().iter().all(|&(_, bound)| bound != button)
            {
                if self.in_multiplayer() {
                    self.speed_up_latched = false;
                    self.menus.toast = Some(("Speed-up is solo only".into(), Instant::now()));
                } else {
                    self.speed_up_latched = !self.speed_up_latched;
                }
            } else if button == gilrs::Button::Mode
                && self.game.is_some()
                && self.settings.pad.map().iter().all(|&(_, bound)| bound != button)
            {
                self.toggle_ingame_menu();
            } else if navigating {
                self.navigate(button);
            }
        }
        if navigating {
            for direction in self.gamepads.stick_directions() {
                self.navigate(direction);
            }
        }
    }

    /// moves around the menus with a controller: the d-pad and stick move,
    /// the bottom face button picks, the right one goes back, the shoulder
    /// buttons go through the tabs.
    fn navigate(&mut self, button: gilrs::Button) {
        use egui::Key;
        let in_game_menu = self.game.is_some() && self.menus.menu_open;
        let key = match button {
            gilrs::Button::DPadUp => Key::ArrowUp,
            gilrs::Button::DPadDown => Key::ArrowDown,
            gilrs::Button::DPadLeft => Key::ArrowLeft,
            gilrs::Button::DPadRight => Key::ArrowRight,
            gilrs::Button::South => Key::Enter,
            gilrs::Button::LeftTrigger => Key::PageUp,
            gilrs::Button::RightTrigger => Key::PageDown,
            gilrs::Button::East if in_game_menu => {
                if self.any_sub_modal() {
                    self.menus.back_in_menu();
                } else {
                    self.toggle_ingame_menu();
                }
                return;
            }
            gilrs::Button::East => Key::Escape,
            _ => return,
        };
        self.hide_pointer_for_pad();
        let Some(gui) = self.gui.as_mut() else { return };
        let needs_focus = self.game.is_some() || self.menus.title_modal_open();
        let moving = matches!(key, Key::ArrowUp | Key::ArrowDown | Key::ArrowLeft | Key::ArrowRight);
        if moving && needs_focus && !gui.has_focus() {
            // the first row of a list, or the first thing that takes the
            // focus in a window without rows
            theme::request_focus_first(&gui.ctx);
            gui.press(Key::Tab);
            return;
        }
        if gui.typing() && matches!(key, Key::ArrowUp | Key::ArrowDown) {
            // a text field keeps the arrows for its cursor: up and down
            // leave it, as Tab and Shift Tab do
            let modifiers = if key == Key::ArrowUp { egui::Modifiers::SHIFT } else { egui::Modifiers::NONE };
            gui.press_with(Key::Tab, modifiers);
            return;
        }
        gui.press(key);
    }

    /// a controller moving around the menus hides the pointer, and nothing
    /// stays lit under it, until the mouse moves.
    fn hide_pointer_for_pad(&mut self) {
        if self.pad_pointer.is_some() {
            return;
        }
        self.pad_pointer = Some(self.cursor);
        if let Some(window) = &self.window {
            window.set_cursor_visible(false);
        }
        if let Some(gui) = self.gui.as_mut() {
            gui.pointer_gone();
        }
    }

    /// whether the pointer is busy with something other than the game.
    fn pointer_taken(&self, consumed: bool) -> bool {
        consumed || self.game.is_none() || self.menus.menu_open || self.gui.as_ref().is_some_and(Gui::wants_pointer)
    }

    /// touches the bottom screen while the button is down over it.
    fn touch(&mut self) {
        let Some(window) = &self.window else { return };
        let size = window.inner_size();
        let (_, bottom) = layout(size.width, size.height, self.active.screen_layout(), self.orientation.screen_orientation(), self.top_shape.width(), self.active.integer_scale);
        // with the top screen alone there is nothing to touch
        let Some(bottom) = bottom else {
            self.keyboard.touch(None);
            return;
        };
        let x = self.cursor.0 - bottom.x;
        let y = self.cursor.1 - bottom.y;
        let inside = x >= 0.0 && y >= 0.0 && x < bottom.width && y < bottom.height;
        self.keyboard.touch((self.mouse_down && inside).then(|| {
            let (u, v) = window_to_console(self.orientation, (x / bottom.width, y / bottom.height));
            (((u * 320.0) as u16).min(319), ((v * 240.0) as u16).min(239))
        }));
    }

    /// where the touchpad's finger aims on the bottom screen as the window
    /// shows it, in physical pixels, and whether pressing the pad touches
    /// there, while a game runs in press to touch with the mark wanted.
    fn touch_mark(&self) -> Option<(zakuro_gpu::Viewport, (f32, f32), bool)> {
        if self.game.is_none() || self.menus.over_game() || self.settings.touchpad_mode != settings::TouchpadMode::ClickToTouch || !self.settings.touchpad_marker {
            return None;
        }
        let status = self.gamepads.touch_status();
        let aim = status.report.aim().filter(|_| status.connected)?;
        let size = self.window.as_ref()?.inner_size();
        let (_, bottom) = layout(size.width, size.height, self.active.screen_layout(), self.orientation.screen_orientation(), self.top_shape.width(), self.active.integer_scale);
        // the touchpad's corners are the console screen's, turned as the window shows it
        Some((bottom?, console_to_window(self.orientation, aim), status.report.clicked))
    }

    /// the others' icons on the bottom screen's map as the window shows it:
    /// the screen in physical pixels, each icon 0 to 1 across and down it,
    /// and the pixels the console screen's width takes.
    fn map_marks(&self) -> Option<(zakuro_gpu::Viewport, Vec<([f32; 2], settings::LinkColour, bool)>, f32, bool)> {
        if self.game.is_none() || self.menus.over_game() || self.map.marks().is_empty() {
            return None;
        }
        let size = self.window.as_ref()?.inner_size();
        let (_, bottom) = layout(size.width, size.height, self.active.screen_layout(), self.orientation.screen_orientation(), self.top_shape.width(), self.active.integer_scale);
        let bottom = bottom?;
        let across = match self.orientation {
            Orientation::North | Orientation::South => bottom.width,
            Orientation::East | Orientation::West => bottom.height,
        };
        let marks = self.map.marks().iter().map(|mark| {
            let (u, v) = console_to_window(self.orientation, (mark.at[0], mark.at[1]));
            ([u, v], mark.colour, mark.edge)
        });
        Some((bottom, marks.collect(), across, self.map.dim()))
    }

    fn companion_hud_view(&self) -> Option<(zakuro_gpu::Viewport, Vec<albw_cam::CompanionHudMarker>)> {
        if self.game.is_none() || self.menus.over_game() || (self.companion_hud.is_empty() && !self.menus.life_hud.active()) {
            return None;
        }
        let size = self.window.as_ref()?.inner_size();
        let (top, _) = layout(size.width, size.height, self.active.screen_layout(), self.orientation.screen_orientation(), self.top_shape.width(), self.active.integer_scale);
        let top = top?;
        let mapped = self
            .companion_hud
            .iter()
            .map(|marker| match marker {
                albw_cam::CompanionHudMarker::Nametag { name, colour, at } => {
                    let (u, v) = console_to_window(self.orientation, (at[0], at[1]));
                    albw_cam::CompanionHudMarker::Nametag { name: name.clone(), colour: *colour, at: [u, v] }
                }
                albw_cam::CompanionHudMarker::Offscreen { name, colour, at, dir } => {
                    let (u, v) = console_to_window(self.orientation, (at[0], at[1]));
                    let (dx, dy) = console_dir_to_window(self.orientation, (dir[0], dir[1]));
                    albw_cam::CompanionHudMarker::Offscreen { name: name.clone(), colour: *colour, at: [u, v], dir: [dx, dy] }
                }
            })
            .collect();
        Some((top, mapped))
    }

    /// tilts the console while the right button is held, toward where the
    /// pointer went and by how far, as Citra's motion emulation does,
    /// which titles were tried with. letting go stands it upright again.
    fn tilt(&mut self) {
        // radians a pixel, and the furthest it goes, a quarter turn
        const PER_PIXEL: f32 = 0.01;
        let tilt = match (self.tilting_from, &self.window) {
            (Some((x, y)), Some(window)) => {
                let scale = window.scale_factor() as f32;
                let (dx, dy) = ((self.cursor.0 - x) / scale, (self.cursor.1 - y) / scale);
                let distance = dx.hypot(dy);
                let angle = (distance * PER_PIXEL).min(std::f32::consts::FRAC_PI_2);
                if distance > 0.0 { [dx / distance * angle, dy / distance * angle] } else { [0.0; 2] }
            }
            _ => [0.0; 2],
        };
        self.keyboard.tilt(tilt);
    }

    fn toggle_fullscreen(&mut self) {
        if let Some(window) = &self.window {
            let full = window.fullscreen().is_some();
            if !full {
                self.maximized_before_full_screen = window.is_maximized();
                self.resize_after_full_screen = false;
            }
            window.set_fullscreen((!full).then_some(Fullscreen::Borderless(None)));
            // the layout may have changed meanwhile, which full screen kept
            // the window's size through. a window maximized before comes
            // back maximized, resizing it would take it out of that
            if full && self.resize_after_full_screen && !self.maximized_before_full_screen {
                let _ = window.request_inner_size(self.window_size());
            }
        }
    }

    fn apply_volume(&self) {
        if let Some(audio) = &self.audio {
            audio.set_volume(if self.settings.mute { 0.0 } else { self.settings.volume });
        }
    }

    /// saves the settings and puts to use what can change right away.
    fn apply_settings(&mut self) {
        self.settings.save();
        if self.settings.auto_updates != self.active.auto_updates {
            self.updates.set_enabled(self.settings.auto_updates);
        }
        let packs_before = self.active.texture_packs;
        let old_colour = self.active.link_colour;
        let old_solo = self.active.solo_tunic;
        let language_changed = self.settings.ui_language != self.active.ui_language;
        self.active = self.effective_settings(self.program_id());
        if language_changed {
            i18n::set(self.active.ui_language.resolve());
            self.menus.azahar_save_status = self.data_dir.as_deref().map(albw_save_status);
            self.updates.refresh_language();
        }
        let changed_colour = old_colour != self.active.link_colour;
        if changed_colour || old_solo != self.active.solo_tunic {
            self.preview.outfit(changed_colour);
        }
        if self.game.is_some() && packs_before != self.active.texture_packs {
            self.apply_texture_packs();
        }
        self.apply_pacing();
        if let Some(game) = &mut self.game {
            // games read the 3D slider every frame
            let slider = self.active.slider_3d();
            if game.system.config.slider_3d != slider {
                game.system.set_slider_3d(slider);
            }
        }
        self.apply_camera();
        self.apply_microphone();
        self.keyboard.set_keys(self.settings.keys.clone());
        self.gamepads.set_buttons(self.settings.pad.clone());
        self.gamepads.set_touchpad_mode(self.settings.touchpad_mode);
        self.apply_volume();
        self.apply_vsync();
        self.apply_layout();
    }

    /// what keeps the others' Links from showing in co-op, none when nothing
    /// does or no game of A Link Between Worlds runs.
    fn coop_note(&mut self) -> Option<String> {
        let game = self.game.as_mut().filter(|game| game.system.title.as_ref().is_some_and(|title| title.program_id() == ALBW_EUR_PROGRAM_ID))?;
        if game.system.recompiled.is_none() {
            return Some(tr("The others' Links show with the recompiled game. Recompile it from the library.").into_owned());
        }
        let hook = albw_native::read_u32(&mut game.system.memory, albw_native::SCRATCH_HOOK_VERSION).unwrap_or(0);
        if hook != 0 && hook < albw_coop::HOOK_COOP {
            return Some(tr("This game was recompiled before co-op. Recompile it again from the library for the others' Links to show.").into_owned());
        }
        if (0..albw_coop::SLOTS).any(|slot| albw_coop::Coop::slot_status(&mut game.system.memory, slot) == Some(3)) {
            return Some(tr("The game could not build another Link here. It tries again in the next room.").into_owned());
        }
        if (0..albw_coop::SLOTS).any(|slot| (5..=7).contains(&albw_coop::held_status(&mut game.system.memory, slot)[0])) {
            return Some(tr("The game could not build the sword for another Link here. It tries again in the next room.").into_owned());
        }
        let in_game = albw_native::AlbwSnapshot::read(&mut game.system.memory).in_game;
        if in_game && (self.room.is_some() || self.settings.solo_tunic) && !self.settings.link_colour.from_game() && !self.coop.dyes_ready() {
            return Some(tr("The dyes could not be made in this game yet, so the tunics that are not the game's show green.").into_owned());
        }
        None
    }

    /// whether a picture in between each two of the game's goes up too, at
    /// twice its rate: 120 FPS asked for, and a screen quick enough to show
    /// them, or no VSync waiting on one.
    fn doubles(&self) -> bool {
        let rate = self.window.as_ref().and_then(|window| window.current_monitor()).and_then(|monitor| monitor.refresh_rate_millihertz());
        self.active.target_fps == FpsTarget::Hz120 && (rate.is_some_and(|rate| rate >= 100_000) || !self.active.vsync)
    }

    /// frame interpolation and the second picture a refresh as the settings
    /// ask, the game keeping its own speed either way.
    fn apply_pacing(&mut self) {
        let doubled = self.doubles();
        let Some(game) = &mut self.game else { return };
        let wanted = self.active.frame_interpolation || doubled;
        if game.system.gpu.interpolates() != wanted {
            let on = game.system.set_interpolation(wanted);
            log::info!("frame interpolation {}", if on { "on" } else { "off" });
        }
        let doubled = doubled && game.system.gpu.interpolates();
        game.system.set_doubled(doubled);
        self.doubled = doubled;
    }

    fn apply_vsync(&mut self) {
        if self.active.vsync != self.vsync {
            if let Some(backend) = &mut self.backend {
                set_backend_vsync(backend, self.active.vsync);
            }
            self.vsync = self.active.vsync;
        }
    }

    fn refresh_mod_count(&mut self) {
        let mut modded_ids = std::collections::HashSet::new();
        for game in &self.library.games {
            if game.modded {
                modded_ids.insert(game.program_id);
            }
        }
        if let Some(data_dir) = self.mods_data_dir() {
            let mods_root = data_dir.join("mods");
            if let Ok(entries) = std::fs::read_dir(mods_root) {
                for entry in entries.flatten() {
                    if let Ok(name) = entry.file_name().into_string() {
                        if let Ok(id) = u64::from_str_radix(name.trim(), 16) {
                            if zakuro_core::mods::present(data_dir, id) {
                                modded_ids.insert(id);
                            }
                        }
                    }
                }
            }
        }
        self.menus.mod_count = modded_ids.len();
    }

    /// gives the running game's cameras what the settings say they see,
    /// when it is not what they have.
    fn apply_camera(&mut self) {
        let wanted = (self.settings.camera, self.settings.camera_picture.clone());
        let Some(game) = &mut self.game else { return };
        if self.camera.as_ref() == Some(&wanted) {
            return;
        }
        game.system.camera = match &wanted {
            (CameraSource::Webcam, _) => Some(Box::new(camera::Webcam::default())),
            (CameraSource::Picture, Some(path)) => match camera::picture(path) {
                Ok(picture) => {
                    log::info!("the cameras see {}", path.display());
                    Some(Box::new(picture))
                }
                Err(error) => {
                    self.menus.message = Some(error);
                    None
                }
            },
            _ => None,
        };
        self.camera = Some(wanted);
    }

    /// gives the running game's microphone what the settings say it hears,
    /// when it is not what it has.
    fn apply_microphone(&mut self) {
        let wanted = self.settings.microphone;
        let Some(game) = &mut self.game else { return };
        if self.microphone == Some(wanted) {
            return;
        }
        let device = wanted == MicrophoneSource::Computer;
        let mut microphone = microphone::HostMicrophone::new(device, self.blowing.clone());
        // a game listening already goes on listening to the new one
        if game.system.services.mic.is_sampling() {
            zakuro_core::microphone::Microphone::sampling(&mut microphone, true);
        }
        game.system.microphone = Some(Box::new(microphone));
        self.microphone = Some(wanted);
    }

    /// starts or stops blowing into the microphone.
    fn blow(&mut self, on: bool) {
        if self.blowing.swap(on, std::sync::atomic::Ordering::Relaxed) != on {
            log::debug!("{} into the microphone", if on { "blowing" } else { "no longer blowing" });
        }
    }

    /// puts the screens' arrangement and the window scale to use, sizing
    /// the window to them.
    fn apply_layout(&mut self) {
        if let Some(backend) = &mut self.backend {
            backend.set_layout(self.active.screen_layout());
            backend.set_orientation(self.active.orientation.screen_orientation());
            backend.set_top_width(self.active.top_shape.width());
            backend.set_scaling(self.active.filter.screens(), self.active.integer_scale);
            backend.set_stereo(self.active.stereo());
        }
        let scale = if self.options.scale.is_none() { self.active.scale.max(1) } else { self.scale };
        if scale != self.scale || self.active.layout != self.layout || self.active.orientation != self.orientation || self.active.top_shape != self.top_shape {
            self.scale = scale;
            self.layout = self.active.layout;
            self.orientation = self.active.orientation;
            self.top_shape = self.active.top_shape;
            if self.game.is_some() {
                let target_size = if self.active.layout == Screens::Custom {
                    self.window.as_ref().and_then(|window| {
                        let logical = window.inner_size().to_logical::<f64>(window.scale_factor());
                        (logical.width < 960.0 || logical.height < 600.0)
                            .then(|| winit::dpi::LogicalSize::new(1180u32, 760u32).into())
                    })
                } else {
                    Some(self.window_size())
                };
                if let Some(target_size) = target_size {
                    // a full screen or maximized window keeps its size, resizing
                    // it would take it out of that, full screen fits it on leaving
                    match &self.window {
                        Some(window) if window.fullscreen().is_some() => self.resize_after_full_screen = true,
                        Some(window) if !window.is_maximized() => {
                            let _ = window.request_inner_size(target_size);
                        }
                        _ => {}
                    }
                }
            }
        }
    }

    /// the window size that fits the screens at the chosen scale.
    fn window_size(&self) -> winit::dpi::Size {
        let (width, height) = self.active.screen_layout().size(self.top_shape.width());
        let (width, height) = match self.orientation.screen_orientation().is_portrait() {
            true => (height, width),
            false => (width, height)
        };
        // scaled by whole numbers, a desktop scaled by 125% say would leave a
        // border, so the window gets whole multiples of the screens' pixels
        if let (true, Some(window)) = (self.active.integer_scale, &self.window) {
            let times = (self.scale as f64 * window.scale_factor()).round().max(1.0) as u32;
            return winit::dpi::PhysicalSize::new(width * times, height * times).into();
        }
        winit::dpi::LogicalSize::new(width * self.scale, height * self.scale).into()
    }

    /// what to recompile with: the computer's C compiler, or the Zig Zakuro
    /// downloaded, or else, when the player said yes to it, Zig downloaded
    /// first. with none of those there is none, it asks whether to download
    /// Zig for games, or says what is missing.
    fn toolchain(&mut self, games: &[Wanted]) -> Option<Toolchain> {
        let tools = zig::tools_dir(self.data_dir.as_deref());
        let error = match recomp3ds::compile::check(None) {
            Ok(compiler) => return Some(Toolchain::Ready(compiler)),
            Err(error) => error,
        };
        if let Some(compiler) = tools.as_deref().and_then(zig::installed) {
            return Some(Toolchain::Ready(compiler));
        }
        match tools {
            Some(tools) if self.download_compiler && zig::download_size().is_some() && zig::can_download() => return Some(Toolchain::Download(tools)),
            Some(_) if zig::download_size().is_some() && zig::can_download() => self.menus.compiler_offer = Some(games.to_vec()),
            Some(_) if zig::download_size().is_some() => {
                self.menus.message = Some(tf("Install GCC or Clang, or use curl or wget to download Zig. {}", &[&error]));
            }
            _ => self.menus.message = Some(tf("C compiler required ({})", &[&error])),
        }
        None
    }

    /// puts games in line to recompile, after those there are, each with
    /// its turn once the one before it is done. download says the player
    /// agreed to download a compiler should there be none.
    fn recompile(&mut self, games: Vec<Wanted>, download: bool) {
        self.download_compiler = download;
        if self.toolchain(&games).is_none() {
            return;
        }
        for game in games {
            let running = self.jobs.iter().any(|job| job.program_id == game.program_id && !job.stage().finished());
            if !running && !self.waiting.iter().any(|waiting| waiting.program_id == game.program_id) {
                self.waiting.push(game);
            }
        }
        self.next_recompile();
    }

    // Updater initialization already limits this to portable player one.
    // Wait for a unique, playable EUR title and never opt into a download.
    fn refresh_hooks(&mut self) {
        if self.checked_hooks || !self.settings.auto_updates || self.game.is_some() {
            return;
        }
        let Some(root) = self.updates.portable_root() else { return };
        let mut titles = self.library.games.iter().filter(|g| g.program_id == albw_native::TITLE_ID && g.problem.is_none());
        let Some(game) = titles.next() else { return };
        if titles.next().is_some() || !game.recompiled || !self.effective_settings(Some(game.program_id)).recompiled {
            return;
        }
        self.checked_hooks = true;
        if recompile::needs_hook_update(root) {
            self.recompile(vec![game.wanted()], false);
        }
    }

    /// starts the game next in line, when none is recompiling.
    fn next_recompile(&mut self) {
        if self.waiting.is_empty() || self.jobs.iter().any(|job| !job.stage().finished()) {
            return;
        }
        // a compiler can have stopped being there, its download failing or
        // being cancelled, and it asks again for those left
        let Some(toolchain) = self.toolchain(&self.waiting.clone()) else {
            self.waiting.clear();
            return;
        };
        self.download_compiler = false;
        let wanted = self.waiting.remove(0);
        self.jobs.retain(|job| job.program_id != wanted.program_id);
        // a scan may have taken it out of the library meanwhile
        if let Some(game) = self.library.games.iter().find(|game| game.path == wanted.path) {
            let update = game.update.as_ref().map(|update| update.path.as_path());
            self.jobs.push(Job::start(&game.path, update, game.program_id, &game.name, self.mods_data_dir(), toolchain));
        }
    }

    /// tells about recompiles as they finish, and starts the next.
    fn poll_jobs(&mut self) {
        let mut finished = Vec::new();
        for job in &mut self.jobs {
            if !job.announced && job.stage().finished() {
                job.announced = true;
                finished.push((job.program_id, job.name.clone(), job.stage()));
            }
        }
        for (program_id, name, stage) in finished {
            match stage {
                Stage::Done => {
                    self.library.recompiled(program_id);
                    // a game told to run on the interpreter stays on it
                    let playing = self.game.as_ref().is_some_and(|game| {
                        game.system.config.find_recompiled && game.system.title.as_ref().is_some_and(|title| title.program_id() == program_id)
                    });
                    let installed = zakuro_core::recompiled::installed(program_id);
                    if let (true, Some(game), Some(path)) = (playing, self.game.as_mut(), installed) {
                        // from here on the game runs on the new code, no reset needed
                        match zakuro_core::loader::swap_recompiled(&mut game.system, &path) {
                            Ok(()) => self.menus.message = Some(tf("{} now runs the recompiled code.", &[&name])),
                            Err(error) => {
                                log::warn!("could not switch {name} to its new code, {error}");
                                self.menus.message = Some(tf("{} recompiled. Reset from the menu (Esc) to apply.", &[&name]));
                            }
                        }
                    }
                }
                // others can fail before anyone reads this, in a long line
                Stage::Failed(error) if error != "cancelled" => {
                    let failed = tf("Recompilation failed for {} ({})", &[&name, &tr(&error)]);
                    self.menus.message = Some(self.menus.message.take().map_or(failed.clone(), |earlier| format!("{earlier}\n\n{failed}")));
                }
                _ => {}
            }
        }
        self.next_recompile();
    }

    fn act(&mut self, action: Action, event_loop: &ActiveEventLoop) {
        match action {
            Action::Play(path) => {
                if !self.is_coop_adventure_ready() {
                    self.pending_guest_rom = Some(path);
                    self.menus.toast = Some(("Syncing adventure…".to_owned(), Instant::now()));
                    return;
                }
                if let Err(error) = self.play(&path) {
                    self.menus.message = Some(error);
                } else if let Some(window) = &self.window {
                    window.focus_window();
                }
            }
            Action::Recompile(games) => self.recompile(games, false),
            Action::DownloadCompiler(games) => self.recompile(games, true),
            Action::Mods(program_id) => {
                if let Some(data_dir) = self.mods_data_dir() {
                    let folder = zakuro_core::mods::dir(data_dir, program_id);
                    let made = std::fs::create_dir_all(folder.join("romfs")).and_then(|()| std::fs::create_dir_all(folder.join("textures")));
                    match made {
                        Ok(()) => show_folder(&folder),
                        Err(error) => self.menus.message = Some(tf("Cannot create {} ({})", &[&tr("Mods"), &error])),
                    }
                }
            }
            Action::CancelRecompile(program_id) => {
                self.waiting.retain(|waiting| waiting.program_id != program_id);
                for job in self.jobs.iter().filter(|job| job.program_id == program_id) {
                    job.cancel();
                }
            }
            Action::CancelWaiting => self.waiting.clear(),
            Action::ChooseFolder => {
                if let Some(folder) = rfd::FileDialog::new().set_title(tr("Where your games are").into_owned()).pick_folder() {
                    self.settings.games = Some(folder.clone());
                    self.settings.save();
                    self.library.scan(&folder);
                }
            }
            Action::SaveState => self.save_state(),
            Action::LoadState => self.load_state(),
            Action::HostRoom => self.host_room(),
            Action::InternetHost => self.start_internet(None),
            Action::InternetJoin => self.start_internet(Some(self.menus.internet_code.clone())),
            Action::InternetDecide(id, yes) => {
                if let Some(session) = &self.internet {
                    session.send(online::Control::Decide(id, yes));
                }
            }
            Action::JoinRoom => {
                let address = self.settings.room_address.clone();
                self.join_room(&address);
            }
            Action::LeaveRoom => self.leave_room(),
            Action::ShowOut(mac) => {
                if let Some(session) = &self.internet {
                    session.send(online::Control::Kick(mac));
                }
                if let Some(server) = &self.room_server {
                    server.remove(mac);
                }
            }
            Action::JoinPlayer(mac) => self.join_player(mac),
            Action::JoinBoss(arena) => {
                let boss = albw_enemy::boss_name(arena.boss_kind).map(str::to_owned).unwrap_or_else(|| tr("Boss").into_owned());
                self.join_boss_arena(arena, &boss);
            }
            Action::DismissBoss(arena) => {
                self.coop.dismiss_boss_invite(arena);
                self.menus.boss_banner = None;
            }
            Action::DlpJoin(index) => self.join_download_play(index),
            Action::DlpLeave => {
                if let Some(guest) = &mut self.dlp_guest {
                    guest.leave();
                }
                self.dlp_own = None;
            }
            Action::ChooseCameraPicture => {
                let picked = rfd::FileDialog::new()
                    .set_title(tr("A picture for the cameras").into_owned())
                    .add_filter(tr("Pictures").into_owned(), &["png", "jpg", "jpeg", "webp", "bmp"])
                    .pick_file();
                if let Some(file) = picked {
                    self.settings.camera = CameraSource::Picture;
                    self.settings.camera_picture = Some(file);
                    self.apply_settings();
                }
            }
            Action::ChooseBackground => {
                let picked = rfd::FileDialog::new()
                    .set_title(tr("A picture for the library").into_owned())
                    .add_filter(tr("Pictures").into_owned(), &["png", "jpg", "jpeg", "webp", "bmp"])
                    .pick_file();
                if let Some(file) = picked {
                    self.settings.background = Some(file);
                    self.settings.save();
                }
            }
            Action::Rescan => {
                if let Some(folder) = self.settings.games.clone() {
                    self.library.scan(&folder);
                }
                self.refresh_mod_count();
            }
            Action::Resume => {
                self.menus.menu_open = false;
                self.close_sub_modals();
                self.keyboard.release();
            }
            Action::Reset => {
                if let Some(path) = self.game.as_ref().map(|game| game.path.clone()) {
                    if let Err(error) = self.play(&path) {
                        self.menus.message = Some(error);
                    }
                }
            }
            Action::Library => self.back_to_library(),
            Action::Fullscreen => self.toggle_fullscreen(),
            Action::CopyReport => {
                if let (Some(game), Some(gui)) = (&self.game, &self.gui) {
                    gui.ctx.copy_text(report::text(&game.name, &game.system));
                    self.menus.message = Some(tr("The game's details and the end of the log are copied. Paste them in your report and fill in what happens.").into_owned());
                }
            }
            Action::Cheat(index, on) => {
                let Some(game) = &mut self.game else { return };
                let program_id = game.system.title.as_ref().map_or(0, |title| title.program_id());
                let Some(cheat) = game.system.cheats.get_mut(index) else { return };
                cheat.enabled = on;
                log::info!("{} {} {}", if cheat.builtin { "enhancement" } else { "cheat" }, cheat.name, if on { "on" } else { "off" });
                if cheat.builtin {
                    // an enhancement stays on for the game in the settings
                    let names = self.settings.enhancements.entry(format!("{program_id:016X}")).or_default();
                    names.retain(|name| *name != cheat.name);
                    if on {
                        names.push(cheat.name.clone());
                    }
                    self.settings.save();
                } else {
                    self.save_cheats();
                }
            }
            Action::AddCheat(name, code) => {
                let lines: Vec<String> = code.lines().map(str::trim).filter(|line| !line.is_empty()).map(str::to_owned).collect();
                if lines.iter().any(|line| !zakuro_core::cheats::is_code(line)) {
                    self.menus.message = Some(tr("Some of those lines aren't codes like 00000000 00000000, the cheat skips them.").into_owned());
                }
                if let Some(game) = &mut self.game {
                    let name = match name.trim() {
                        "" => tf("Cheat {}", &[&(game.system.cheats.len() + 1)]),
                        name => name.to_owned(),
                    };
                    let mut cheat = zakuro_core::cheats::Cheat::new(&name, lines, Vec::new());
                    cheat.enabled = true;
                    game.system.cheats.push(cheat);
                }
                self.save_cheats();
            }
            Action::ReloadCheats => {
                if let (Some(path), Some(game)) = (self.cheats_path(), &mut self.game) {
                    let enhancements: Vec<_> = game.system.cheats.drain(..).filter(|cheat| cheat.builtin).collect();
                    game.system.cheats = zakuro_core::cheats::load(&path);
                    game.system.cheats.extend(enhancements);
                }
            }
            Action::CheatsFolder => {
                if let Some(folder) = self.cheats_path().and_then(|path| path.parent().map(Path::to_owned)) {
                    match std::fs::create_dir_all(&folder) {
                        Ok(()) => show_folder(&folder),
                        Err(error) => self.menus.message = Some(tf("Cannot create {} ({})", &[&tr("Cheats folder"), &error])),
                    }
                }
            }
            Action::Quit => {
                self.shutdown();
                event_loop.exit();
            }
            Action::Settings => self.apply_settings(),
            Action::SetLayout(layout) => {
                if let Some(own) = self
                    .program_id()
                    .and_then(|id| self.settings.per_game.get_mut(&settings::game_key(id)))
                    .filter(|own| own.layout.is_some())
                {
                    own.layout = Some(layout);
                } else {
                    self.settings.layout = layout;
                }
                self.apply_settings();
            }
            Action::SetCustomPreset(custom) => {
                if let Some(own) = self
                    .program_id()
                    .and_then(|id| self.settings.per_game.get_mut(&settings::game_key(id)))
                    .filter(|own| own.layout.is_some() || own.custom_layout.is_some())
                {
                    own.layout = Some(Screens::Custom);
                    own.custom_layout = Some(custom);
                } else {
                    self.settings.layout = Screens::Custom;
                    self.settings.custom_layout = custom;
                }
                self.apply_settings();
            }
            Action::ToggleEnhancementsPanel => {
                self.menus.enhancements_open = !self.menus.enhancements_open;
                self.menus.menu_open = false;
                self.keyboard.release();
            }
            Action::ExportConfig => {
                if let Some(path) = rfd::FileDialog::new()
                    .set_title(tr("Export ALBW settings").into_owned())
                    .add_filter(tr("ALBW settings").into_owned(), &["toml"])
                    .set_file_name("fresc-settings.toml")
                    .save_file()
                {
                    match self.settings.to_toml().and_then(|text| std::fs::write(&path, text).map_err(|error| error.to_string())) {
                        Ok(()) => {
                            let name = path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_else(|| path.display().to_string());
                            self.menus.toast = Some((tf("Exported {}", &[&name]), Instant::now()));
                        }
                        Err(error) => {
                            self.menus.message = Some(tf("Export failed ({})", &[&error]));
                        }
                    }
                }
            }
            Action::ImportConfig => {
                if let Some(path) = rfd::FileDialog::new()
                    .set_title(tr("Import ALBW settings").into_owned())
                    .add_filter(tr("ALBW settings").into_owned(), &["toml"])
                    .pick_file()
                {
                    let parsed = std::fs::read_to_string(&path)
                        .map_err(|error| error.to_string())
                        .and_then(|text| Settings::from_toml(&text));
                    match parsed {
                        Ok(mut imported) => {
                            let prev_games = self.settings.games.clone();
                            if imported.games.is_none() {
                                imported.games = prev_games.clone();
                            }
                            if imported.console_id == 0 {
                                imported.console_id = self.settings.console_id;
                            }
                            self.settings = imported;
                            self.apply_settings();
                            if self.settings.games != prev_games {
                                if let Some(folder) = self.settings.games.clone() {
                                    self.library.scan(&folder);
                                }
                            }
                            let name = path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_else(|| path.display().to_string());
                            self.menus.toast = Some((tf("Imported {}", &[&name]), Instant::now()));
                        }
                        Err(error) => {
                            self.menus.message = Some(tf("Import failed ({})", &[&error]));
                        }
                    }
                }
            }
            Action::ImportAzaharSave => {
                if self.room.is_some() || self.active_adventure.is_some() || self.active_solo_export.is_some() {
                    self.menus.message = Some(tr("Leave the co-op room before importing a personal save.").into_owned());
                    return;
                }
                let data = self.data_dir.clone().or_else(default_data_dir);
                match data {
                    Some(dir) => match import_azahar_albw_save(&dir, true) {
                        Ok(target) => {
                            self.menus.azahar_save_status = Some(albw_save_status(&dir));
                            self.menus.toast = Some((tf("Azahar save imported to {}", &[&target.display()]), Instant::now()));
                        }
                        Err(error) => {
                            self.menus.message = Some(error);
                        }
                    },
                    None => {
                        self.menus.message = Some(tr("Could not determine data directory for ALBW saves.").into_owned());
                    }
                }
            }
            Action::OpenSaveFolder => {
                let data = self.data_dir.clone().or_else(default_data_dir);
                if let Some(dir) = data {
                    let albw = albw_save_target_dir(&dir);
                    let folder = if albw.is_dir() { albw } else { dir.join("user").join("savedata") };
                    match std::fs::create_dir_all(&folder) {
                        Ok(()) => show_folder(&folder),
                        Err(error) => self.menus.message = Some(tf("Cannot create {} ({})", &[&tr("Save data"), &error])),
                    }
                }
            }
            Action::SelectAdventure(id) => {
                self.selected_adventure_id = id.filter(|i| self.adventures.load_meta(i).is_ok());
                self.settings.last_adventure_id = self.selected_adventure_id.clone();
                self.settings.save();
                self.refresh_adventure_view();
            }
            Action::CreateAdventure(name) => {
                let title = if name.trim().is_empty() { tr("Shared adventure").into_owned() } else { name };
                match self.adventures.create_empty(&title) {
                    Ok(meta) => {
                        self.selected_adventure_id = Some(meta.id.clone());
                        self.settings.last_adventure_id = Some(meta.id);
                        self.settings.save();
                        self.refresh_adventure_view();
                    }
                    Err(error) => self.menus.message = Some(error),
                }
            }
            Action::ImportAdventureSlot { name, slot } => {
                if let Some(personal) = self.personal_savedata_dir() {
                    let title = if name.trim().is_empty() { tr("Shared adventure").into_owned() } else { name };
                    match self.adventures.import_from_personal(&title, &personal, slot) {
                        Ok(meta) => {
                            self.selected_adventure_id = Some(meta.id.clone());
                            self.settings.last_adventure_id = Some(meta.id);
                            self.settings.save();
                            self.refresh_adventure_view();
                        }
                        Err(error) => self.menus.message = Some(error),
                    }
                } else {
                    self.menus.message = Some(tr("Could not determine data directory for ALBW saves.").into_owned());
                }
            }
            Action::RenameAdventure { id, name } => {
                if let Err(error) = self.adventures.rename(&id, &name) {
                    self.menus.message = Some(error);
                } else {
                    self.refresh_adventure_view();
                }
            }
            Action::DuplicateAdventure { id, name } => match self.adventures.duplicate(&id, &name) {
                Ok(meta) => {
                    self.selected_adventure_id = Some(meta.id.clone());
                    self.settings.last_adventure_id = Some(meta.id);
                    self.settings.save();
                    self.refresh_adventure_view();
                }
                Err(error) => self.menus.message = Some(error),
            },
            Action::DeleteAdventure(id) => {
                if self.active_adventure.as_ref().is_some_and(|a| a.id == id) {
                    self.menus.message = Some(tr("Cannot switch save while the game has save files open.").into_owned());
                } else if let Err(error) = self.adventures.delete(&id) {
                    self.menus.message = Some(error);
                } else {
                    if self.selected_adventure_id.as_deref() == Some(id.as_str()) {
                        self.selected_adventure_id = None;
                        self.settings.last_adventure_id = None;
                        self.settings.save();
                    }
                    self.refresh_adventure_view();
                }
            }
            Action::DeleteSoloExport(id) => {
                if self.active_solo_export.as_ref().is_some_and(|s| s.id == id) {
                    self.menus.message = Some(tr("Cannot switch save while the game has save files open.").into_owned());
                } else if let Err(error) = self.adventures.delete_solo_export(&id) {
                    self.menus.message = Some(error);
                } else {
                    self.refresh_adventure_view();
                }
            }
            Action::ContinueAdventureSolo => {
                if let Err(error) = self.continue_adventure_solo() {
                    self.menus.message = Some(error);
                }
            }
            Action::PlaySoloExport(id) => {
                if let Err(error) = self.launch_solo_export(&id) {
                    self.menus.message = Some(error);
                }
            }
            Action::ReturnToPersonalSave => {
                if self.room.is_some() {
                    self.leave_room();
                } else {
                    let rom = self.game.as_ref().filter(|g| g.system.title.as_ref().is_some_and(|t| t.program_id() == ALBW_EUR_PROGRAM_ID)).map(|g| g.path.clone());
                    self.active_solo_export = None;
                    self.refresh_adventure_view();
                    if let Some(rom) = rom {
                        if let Err(error) = self.play(&rom) {
                            self.menus.message = Some(error);
                        }
                    }
                }
            }
            Action::RetryAdventureSync => {
                if let (Some(guest), Some(room)) = (&mut self.adv_guest, &self.room) {
                    let now = Instant::now();
                    self.adv_guest_failed_toast_shown = false;
                    self.adv_guest_last_hello = Some(now);
                    let msgs = guest.retry(now);
                    for msg in msgs {
                        if let Some(bytes) = msg.encode_adv1() {
                            let _ = room.send_coop(bytes);
                        }
                    }
                    self.menus.toast = Some(("Syncing adventure…".to_owned(), now));
                }
            }
            Action::CancelAdventureSync => {
                if let Some(guest) = &mut self.adv_guest {
                    guest.cancel();
                }
                self.leave_room();
            }
            Action::OpenAdventureFolder => {
                let folder = self.adventures.root().to_path_buf();
                match std::fs::create_dir_all(&folder) {
                    Ok(()) => show_folder(&folder),
                    Err(error) => self.menus.message = Some(tf("Cannot create {} ({})", &[&tr("Adventures"), &error])),
                }
            }
            Action::Keyboard(text, button) => {
                if let Some(game) = &mut self.game {
                    game.system.answer_keyboard(&text, button);
                }
            }
            Action::ApplyTexturePacks => self.apply_texture_packs(),
            Action::AddTexturePack(program_id) => {
                let Some(data_dir) = self.mods_data_dir().map(Path::to_path_buf) else { return };
                if self.pack_copy.is_some() {
                    return;
                }
                if let Some(from) = rfd::FileDialog::new().set_title(tr("Choose a texture pack folder").into_owned()).pick_folder() {
                    let textures = zakuro_core::mods::textures(&data_dir, program_id);
                    match std::fs::create_dir_all(&textures) {
                        Ok(()) => self.pack_copy = Some(packs::copy_in(from, textures)),
                        Err(error) => self.menus.message = Some(tf("Cannot create {} ({})", &[&"textures", &error])),
                    }
                }
            }
            Action::OpenTexturesFolder(program_id) => {
                if let Some(data_dir) = self.mods_data_dir() {
                    let folder = zakuro_core::mods::textures(data_dir, program_id);
                    match std::fs::create_dir_all(&folder) {
                        Ok(()) => show_folder(&folder),
                        Err(error) => self.menus.message = Some(tf("Cannot create {} ({})", &[&"textures", &error])),
                    }
                }
            }
            Action::ShowFolder(folder) => show_folder(&folder),
        }
    }

    /// the folders of a game's texture packs that draw, the first winning.
    fn texture_pack_folders(&self, program_id: u64) -> Option<Vec<PathBuf>> {
        let data_dir = self.mods_data_dir()?;
        let textures = zakuro_core::mods::textures(data_dir, program_id);
        let choices = self.settings.texture_pack_choices.get(&settings::game_key(program_id)).cloned().unwrap_or_default();
        Some(packs::active(&packs::find(&textures, &choices)))
    }

    /// keeps the game's icon as user/fresc.ico, which the next build links
    /// into the executable. it stays out of the sources: it is the
    /// player's copy's.
    fn keep_icon_file(&self) {
        let (Some(icon), Some(data)) = (albw_icon(&self.library), &self.data_dir) else { return };
        let Some(file) = theme::icon_file(icon, library::ICON_SIZE) else { return };
        let path = data.join("user").join("fresc.ico");
        if std::fs::read(&path).is_ok_and(|kept| kept == file) {
            return;
        }
        let written = path.parent().map_or(Ok(()), std::fs::create_dir_all).and_then(|()| std::fs::write(&path, &file));
        if let Err(error) = written {
            log::warn!("could not keep the game's icon in {}, {error}", path.display());
        }
    }

    /// reads the running game's texture packs again away from the
    /// interface, to draw with them once read.
    fn apply_texture_packs(&mut self) {
        let Some(program_id) = self.program_id() else { return };
        let enabled = self.effective_settings(Some(program_id)).texture_packs;
        let folders = if enabled { self.texture_pack_folders(program_id).unwrap_or_default() } else { Vec::new() };
        let (send, receive) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _ = send.send(zakuro_gpu::pack::Pack::open_many(&folders));
        });
        self.pack_loading = Some(receive);
    }

    /// takes in a texture pack read, or one copied in, once ready.
    fn poll_texture_packs(&mut self) {
        if let Some(receive) = &self.pack_loading {
            match receive.try_recv() {
                Ok(pack) => {
                    self.pack_loading = None;
                    if let Some(game) = &mut self.game {
                        let pictures = pack.as_ref().map_or(0, zakuro_gpu::pack::Pack::len);
                        let pack = pack.map(std::sync::Arc::new);
                        self.preview.loading = pack.as_ref().map(std::sync::Arc::downgrade);
                        self.preview.next_poll = None;
                        let drawn = game.system.gpu.set_texture_pack(pack);
                        self.preview.textures();
                        let notice = match (pictures, drawn) {
                            (0, _) => tr("Texture packs off").into_owned(),
                            (_, true) => tf("Textures applied: {}", &[&packs::count(pictures)]),
                            (_, false) => tr("Texture packs need Vulkan and the hardware rasterizer").into_owned(),
                        };
                        self.menus.toast = Some((notice, Instant::now()));
                    }
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => {}
                Err(std::sync::mpsc::TryRecvError::Disconnected) => self.pack_loading = None,
            }
        }
        let mut finished = None;
        if let Some(receive) = &self.pack_copy {
            while let Ok(news) = receive.try_recv() {
                match news {
                    packs::Copying::Progress { done, total } => self.menus.packs.copying = Some((done, total)),
                    packs::Copying::Done(result) => finished = Some(result),
                }
            }
        }
        if let Some(result) = finished {
            self.pack_copy = None;
            self.menus.packs.copying = None;
            self.menus.packs.rescan();
            match result {
                Ok(name) => {
                    self.menus.toast = Some((tf("Added {}", &[&name]), Instant::now()));
                    if self.game.is_some() {
                        self.apply_texture_packs();
                    }
                }
                Err(error) => self.menus.message = Some(tf("Cannot add pack ({})", &[&tr(&error)])),
            }
        }
        self.menus.packs.applying = self.pack_loading.is_some();
        self.menus.packs.live_pictures = self.game.as_ref().map_or(0, |game| game.system.gpu.texture_pack_pictures());
        let game = self.program_id().or_else(|| {
            let games = &self.library.games;
            games.iter().find(|game| game.program_id == ALBW_EUR_PROGRAM_ID).or_else(|| games.first()).map(|game| game.program_id)
        });
        let folders = game.zip(self.mods_data_dir()).map(|(id, dir)| (id, zakuro_core::mods::dir(dir, id)));
        self.menus.packs.set_game(folders, self.game.is_some());
    }

    fn step(&mut self, event_loop: &ActiveEventLoop) {
        self.poll_playtest(event_loop);
        if self.stop {
            self.shutdown();
            event_loop.exit();
            return;
        }
        let now = Instant::now();
        if now > self.next_frame + CATCH_UP_LIMIT {
            self.next_frame = now;
        }
        self.library.poll();
        if self.library.changed {
            self.refresh_hooks();
            self.refresh_mod_count();
        }
        self.poll_jobs();
        self.poll_gamepads();
        self.poll_internet();
        // a room that went away takes the game's local wireless with it
        if let Some(room) = self.room.as_ref().filter(|room| !room.open()) {
            let farewell = room.farewell();
            let was_guest = !room.is_host();
            self.leave_room();
            if was_guest && farewell.is_none() {
                self.menus.toast = Some(("The host left the game.".to_owned(), Instant::now()));
                self.menus.message = Some(tr("The host left the game.").into_owned());
            } else {
                self.menus.message = Some(match farewell {
                    Some(_) => tr("The host showed you out of the room.").into_owned(),
                    None => tr("The room closed, or the connection to it was lost.").into_owned(),
                });
            }
        }
        self.poll_adventure();
        self.download_play();
        self.look_for_rooms();

        // a game waiting on its keyboard waits for the user, not running
        let typing = self.game.as_ref().is_some_and(|game| game.system.keyboard_request().is_some());
        let playing = self.game.is_some() && !self.paused && !self.menus.over_game() && !typing;
        // the speed-up key or controller button, while held or once pressed
        // when it toggles, unless a button of the console's is on it
        let multiplayer = self.in_multiplayer();
        if multiplayer {
            self.speed_up_held = false;
            self.speed_up_latched = false;
        }
        let button = self.settings.speed_up_button;
        let pad_held = (self.focused || self.active.allow_background_input)
            && self.settings.pad.map().iter().all(|&(_, bound)| bound != button)
            && self.gamepads.holding(button);
        let asked = !multiplayer && if self.settings.speed_up_toggles { self.speed_up_latched } else { self.speed_up_held || pad_held };
        let fast = playing && asked;
        let hold_audio = fast;
        if hold_audio {
            // the output waits out the speed-up rather than run dry or drift
            if let Some(audio) = &self.audio {
                audio.hold();
            }
        }
        if fast != self.fast_forwarding {
            self.fast_forwarding = fast;
            if !fast {
                self.next_frame = Instant::now();
            }
        }
        if hold_audio != self.audio_gated {
            self.audio_gated = hold_audio;
            if !hold_audio {
                if let Some(audio) = &self.audio {
                    audio.clear();
                }
                self.next_frame = Instant::now();
            }
        }
        if playing {
            let start = Instant::now();
            self.emulate();
            self.spent.emulating.add(start.elapsed());
        } else {
            if let Some(audio) = &self.audio {
                // the sound stops with the game, which is not falling behind
                audio.hold();
            }
            let coop_packets = std::mem::take(&mut self.pending_coop_packets);
            if self.game.is_some() && self.is_coop_adventure_ready() {
                self.coop.keepalive_with_packets(self.room.as_ref(), coop_packets, ALBW_EUR_PROGRAM_ID, Instant::now());
            }
            self.poll_playtest_non_emulated();
        }

        // the game keeps to its own rate whatever the pictures shown, sped
        // up by the factor chosen, or as fast as it goes
        let step = match fast {
            true => self.settings.speed_up.factor().map(|factor| FRAME_TIME.div_f32(factor)),
            false => Some(FRAME_TIME),
        };
        match step {
            Some(step) => self.next_frame += step,
            None => self.next_frame = Instant::now(),
        }
        // behind the schedule, showing the frame would wait on the display,
        // so it goes unshown, a few at most. a presenter that does not wait,
        // in mailbox mode, shows them all, a game that could not keep up
        // showed a fifth of its frames. fast forward shows them at the
        // console's frame rate, waiting on the display for no more
        let behind = Instant::now() > self.next_frame;
        let waits = self.backend.as_ref().is_some_and(|backend| {
            backend.waits_for_display() && (!matches!(backend, Backend::OpenGl { .. }) || self.vsync)
        });
        let unshown = if fast { Instant::now() < self.next_shown } else { skips_showing(playing, behind, waits, self.skipped) };
        if unshown {
            self.skipped += 1;
        } else {
            self.skipped = 0;
            let start = Instant::now();
            self.present(event_loop);
            self.next_shown = (self.next_shown + FRAME_TIME).max(Instant::now() - FRAME_TIME);
            self.shown += 1;
            // the picture in between went up, the game's own goes up half a
            // frame after it
            if playing && !fast && self.doubled && self.game.as_ref().is_some_and(|game| game.system.shows_own_halfway()) {
                let halfway = self.next_frame - FRAME_TIME / 2;
                let now = Instant::now();
                if now < halfway {
                    std::thread::sleep(halfway - now);
                }
                if let Some(game) = &mut self.game {
                    game.system.show_own();
                }
                self.present(event_loop);
                self.shown += 1;
            }
            self.spent.showing.add(start.elapsed());
        }

        if self.last_title_update.elapsed() >= Duration::from_millis(500) {
            let shown = self.shown as f32 / self.last_title_update.elapsed().as_secs_f32();
            self.shown = 0;
            self.shown_rate = shown;
            self.last_title_update = Instant::now();
            if let Some(game) = &self.game {
                let Spent { emulating, showing } = std::mem::take(&mut self.spent);
                log::debug!(
                    target: "zakuro::fps",
                    "{:.1} frames emulated and {shown:.1} shown a second, emulating took {emulating}, showing {showing}, two a frame {}, draws matched {:?}",
                    game.fps,
                    self.doubled,
                    game.system.interpolation_matches()
                );
            }
            if let Some(window) = &self.window {
                let title = match &self.game {
                    Some(game) => format!("{} - {} - {}", window_name(), game.name, game.system.status_line()),
                    None => window_name(),
                };
                window.set_title(&title);
            }
            let underruns = self.audio.as_ref().map_or(0, |audio| audio.take_underruns());
            if underruns > 0 && playing {
                log::warn!("the sound ran dry {underruns} times, the emulation is falling behind");
            }
        }

        let now = Instant::now();
        if now < self.next_frame {
            std::thread::sleep(self.next_frame - now);
        }
    }

    /// runs one frame of the game.
    fn emulate(&mut self) {
        let Some(game) = &mut self.game else { return };
        let playtest_input = self.playtest.as_mut().and_then(|pt| {
            let snap = (game.system.title.as_ref().map(|t| t.program_id()) == Some(ALBW_EUR_PROGRAM_ID))
                .then(|| albw_native::AlbwSnapshot::read(&mut game.system.memory));
            pt.next_input(snap.as_ref())
        });
        let mut input = match (playtest_input, &mut game.replay) {
            (Some(override_input), _) => override_input,
            (None, Some(replay)) => replay.input(game.frame),
            (None, None) if self.focused || self.active.allow_background_input => self.gamepads.apply(self.keyboard.state()),
            (None, None) => zakuro_core::services::hid::InputState::default(),
        };
        // a co-op spectator's game takes no buttons: L and R choose whom he
        // watches
        if game.system.title.as_ref().map(|title| title.program_id()) == Some(ALBW_EUR_PROGRAM_ID) && self.coop.freeze_input() {
            use zakuro_core::services::hid::PadState;
            let pressed = input.buttons & !self.spectator_buttons;
            self.spectator_buttons = input.buttons;
            if pressed.intersects(PadState::R | PadState::RIGHT) {
                self.coop.switch_watched(1);
            }
            if pressed.intersects(PadState::L | PadState::LEFT) {
                self.coop.switch_watched(-1);
            }
            input = zakuro_core::services::hid::InputState::default();
        } else {
            self.spectator_buttons = input.buttons;
        }
        // his own game's events would hold him where he is: B goes through
        // their texts and onto "No", and A joins in should one go on
        if let Some(frames) = self.coop.spectator_event().filter(|_| game.system.title.as_ref().map(|title| title.program_id()) == Some(ALBW_EUR_PROGRAM_ID)) {
            use zakuro_core::services::hid::PadState;
            let (b, a) = albw_life::event_nudge(game.frame, frames);
            if b {
                input.buttons |= PadState::B;
            }
            if a {
                input.buttons |= PadState::A;
            }
        }
        game.frame += 1;
        if let Some(recorder) = &mut game.recorder {
            recorder.record(input);
        }
        game.system.set_input(input);
        let outcome = game.system.run_frame();
        // the overlay reads the game the program was built on, not another
        // one its library opened
        let mut host_commit_pending = false;
        let pid = game.system.title.as_ref().map(|title| title.program_id());
        if let Some(overlay) = self.overlay.as_mut().filter(|overlay| overlay.applies_to(&self.linked, pid)) {
            let text = overlay.frame(&mut game.system.memory);
            self.overlay_corner = text.corner;
            if let Some(notice) = text.notice {
                self.menus.toast = Some((notice, Instant::now()));
            }
        }
        // the others in the room drawn as Links of this world, this one
        // sent to them
        if pid == Some(ALBW_EUR_PROGRAM_ID) {
            let linear_base = game.system.kernel.linear_base;
            let coop_packets = std::mem::take(&mut self.pending_coop_packets);
            let room_ready = self.room.as_ref().is_none_or(|r| {
                r.is_host()
                    || (self.adv_guest.as_ref().is_some_and(|g| g.mounted_dir().is_some())
                        && self.active_adventure.is_some())
            });
            if let Some(room) = self.room.as_ref().filter(|_| room_ready) {
                self.coop.frame_with_packets(
                    &mut game.system.memory,
                    linear_base,
                    room,
                    coop_packets,
                    self.settings.link_colour,
                    self.settings.solo_tunic,
                    self.settings.bomb_friendly_fire,
                    ALBW_EUR_PROGRAM_ID,
                    Instant::now(),
                );
            } else {
                self.coop.frame(
                    &mut game.system.memory,
                    linear_base,
                    None,
                    self.settings.link_colour,
                    self.settings.solo_tunic,
                    self.settings.bomb_friendly_fire,
                    ALBW_EUR_PROGRAM_ID,
                    Instant::now(),
                );
            }
            if game.system.services.fs.take_savedata_commit().is_some() {
                host_commit_pending = true;
            }
            let snap = albw_native::AlbwSnapshot::read(&mut game.system.memory);
            let scene = (snap.in_game && !snap.scene_pending).then_some((snap.course, snap.stage));
            let here = snap.position_finite().then_some([snap.pos_x, snap.pos_y, snap.pos_z]);
            let room_open = self.room.as_ref().is_some_and(|room| room.open());
            let companions = if room_open { self.coop.companions() } else { Vec::new() };
            self.map.frame(&mut game.system.memory, scene, here, snap.event_busy, (room_open || self.settings.solo_tunic).then_some(self.settings.link_colour), &companions);
            self.companion_hud.clear();
            self.menus.life_hud.observe_scene(&snap, game.system.lcd_force_black);
            if room_open
                && !self.menus.life_hud.hidden()
                && (self.settings.show_nametags || self.settings.show_offscreen_pointers)
            {
                let same_room = self.coop.same_room_companions(snap.course, snap.stage);
                if !same_room.is_empty() {
                    if let Some(cam) = albw_cam::Camera3d::read(&mut game.system.memory) {
                        let member_names: Vec<(Mac, String)> = self
                            .room
                            .as_ref()
                            .map(|room| room.members().into_iter().map(|m| (m.mac, m.nickname)).collect())
                            .unwrap_or_default();
                        for comp in same_room {
                            let label = member_names
                                .iter()
                                .find(|(id, _)| *id == comp.mac)
                                .map(|(_, n)| n.trim())
                                .filter(|n| !n.is_empty())
                                .map(str::to_owned)
                                .unwrap_or_else(|| tr("Companion").into_owned());
                            if let Some(marker) = cam.project_companion(
                                comp.pos,
                                comp.merged,
                                comp.colour,
                                label,
                                self.settings.show_nametags,
                                self.settings.show_offscreen_pointers,
                            ) {
                                self.companion_hud.push(marker);
                            }
                        }
                    }
                }
            }
            if let (Some(moved), Some(ActiveOverlay::Albw(albw))) = (self.coop.take_bumped(), self.overlay.as_mut()) {
                albw.link_moved(moved);
            }
            if let (Some(target), Some(ActiveOverlay::Albw(albw))) = (self.coop.take_life_warp(), self.overlay.as_mut()) {
                albw.follow_player(&mut game.system.memory, target);
            }
            let names: Vec<(Mac, String)> = self.room.as_ref().map(|room| room.members().into_iter().map(|member| (member.mac, member.nickname)).collect()).unwrap_or_default();
            let name = |mac: Mac| names.iter().find(|(id, _)| *id == mac).map_or_else(|| tr("A companion").into_owned(), |(_, name)| name.clone());
            let life_view = self.coop.life_view();
            let watch = room_open && life_view.0 == Life::Fallen && !life_view.2.is_empty() && self.coop.supports_spectating(&snap);
            albw_life::sync_continue_label(&mut game.system.memory, &snap, watch);
            self.menus.life_hud.update(life_view, self.coop.take_life_notices(), &name);
            if let Some(invite) = self.coop.boss_invite(&snap) {
                let peer_name = name(invite.peer);
                let boss_name = albw_enemy::boss_name(invite.arena.boss_kind).map(str::to_owned).unwrap_or_else(|| tr("Boss").into_owned());
                let course_name = albw_native::course_name(invite.arena.course).to_owned();
                if self.settings.auto_join_boss && self.coop.should_auto_join_boss(invite.arena) {
                    if let Some(ActiveOverlay::Albw(albw)) = self.overlay.as_mut() {
                        if albw.warp_to(&mut game.system.memory, invite.arena.course, invite.arena.stage, invite.arena.entrance, None).is_ok() {
                            self.menus.toast = Some((tf("Joining {} against {}", &[&peer_name, &boss_name]), Instant::now()));
                        }
                    }
                    self.menus.boss_banner = None;
                } else {
                    self.menus.boss_banner = Some(BossBanner {
                        peer_name,
                        boss_name,
                        course_name,
                        arena: invite.arena,
                    });
                }
            } else {
                self.menus.boss_banner = None;
            }
            if self.coop.debug.log_diagnostic {
                let cur = albw_coop::read_hook_counters(&mut game.system.memory);
                let prev = self.prev_hook_counters.replace(cur).unwrap_or(cur);
                let m = game.system.interpolation_matches();
                log::info!(
                    target: "zakuro::diag",
                    "f={} hb_d={} upd_d={} frm_d={} s0_d={} s1_d={} col_d={} rnd={}/{} bet={} half={} matches={:?} smooth={}",
                    game.frame,
                    cur.heartbeat.wrapping_sub(prev.heartbeat),
                    cur.update_calls.wrapping_sub(prev.update_calls),
                    cur.frame_calls.wrapping_sub(prev.frame_calls),
                    cur.slot_calls[0].wrapping_sub(prev.slot_calls[0]),
                    cur.slot_calls[1].wrapping_sub(prev.slot_calls[1]),
                    cur.colour_calls.wrapping_sub(prev.colour_calls),
                    cur.renderer_used,
                    cur.renderer_cap,
                    game.system.shows_between(),
                    game.system.shows_own_halfway(),
                    m,
                    m.is_some_and(|x| x.smooth()),
                );
                if game.frame % 60 == 0 {
                    if let Some((lc, owner, body, sres, src)) = albw_coop::read_tunic_diagnostic(&mut game.system.memory) {
                        log::info!(target: "zakuro::diag", "tunic lc={lc} owner=0x{owner:X} body=0x{body:X} state_res=0x{sres:X} src=0x{src:X}");
                    }
                }
            }
        }
        game.count_frame();
        let sound = game.system.take_audio();
        // fast forward and >60 FPS pacing hold audio so accelerated playback cannot overflow the audio buffer
        if let (Some(audio), false) = (&self.audio, self.audio_gated) {
            audio.push(&sound);
        }
        match outcome {
            FrameOutcome::Completed => {}
            FrameOutcome::Exited => {
                log::info!("the title exited");
                self.back_to_library();
            }
            FrameOutcome::Faulted => {
                log::error!("the title stopped on a fault");
                let errors = game.system.fatal_errors.join("; ");
                if !errors.is_empty() {
                    log::error!("{errors}");
                }
                let message = tf("Game stopped unexpectedly. {}", &[&errors]);
                self.menus.report = Some((message.clone(), report::text(&game.name, &game.system)));
                self.menus.message = Some(message);
                self.back_to_library();
            }
        }
        if host_commit_pending {
            self.submit_host_adventure_commit();
        }
        self.finish_playtest_frame();
    }

    /// the name the player goes by, the console's too.
    fn nickname(&self) -> String {
        match self.settings.nickname.trim() {
            "" => "Player".into(),
            name => name.chars().take(10).collect(),
        }
    }

    fn in_multiplayer(&self) -> bool {
        self.room.as_ref().is_some_and(|room| room.open())
    }

    /// gives the running game the room the player is in, and tells the room
    /// the game.
    fn link_room(&mut self) {
        let ready = self.is_coop_adventure_ready();
        let Some(game) = &mut self.game else { return };
        if !ready {
            game.system.room = None;
            return;
        }
        game.system.room = self.room.as_ref().map(|room| room.link());
        if let Some(room) = &self.room {
            room.playing(&game.name);
            if game.system.title.as_ref().is_some_and(|t| t.program_id() == ALBW_EUR_PROGRAM_ID) {
                let snap = albw_native::AlbwSnapshot::read(&mut game.system.memory);
                self.coop.bind_wallet(room, &snap);
            }
        }
    }

    /// opens a room on the port chosen, and joins it.
    /// while the multiplayer window is open outside a room, looks for rooms
    /// on this computer and its network every two seconds, on a thread of
    /// its own, for the window to list.
    fn look_for_rooms(&mut self) {
        if let Some(search) = &self.room_search {
            match search.try_recv() {
                Ok(found) => {
                    let nearby: Vec<menus::NearbyRoom> = found
                        .into_iter()
                        .map(|room| menus::NearbyRoom { name: room.beacon.name, address: room.address, members: room.beacon.members, most: room.beacon.most, password: room.beacon.password })
                        .collect();
                    if self.menus.nearby != nearby {
                        self.menus.nearby = nearby;
                        self.redraw_again = 2;
                    }
                    self.room_search = None;
                }
                Err(std::sync::mpsc::TryRecvError::Disconnected) => self.room_search = None,
                Err(std::sync::mpsc::TryRecvError::Empty) => {}
            }
        }
        if !self.menus.multiplayer_open || self.menus.internet_tab || self.internet.is_some() || self.room.is_some() {
            return;
        }
        if self.room_search.is_none() && self.last_room_search.is_none_or(|last| last.elapsed() >= Duration::from_secs(2)) {
            self.last_room_search = Some(Instant::now());
            let mut ports = vec![zakuro_core::room::DEFAULT_PORT];
            if self.settings.room_port != zakuro_core::room::DEFAULT_PORT {
                ports.push(self.settings.room_port);
            }
            let (tell, told) = std::sync::mpsc::channel();
            let started = std::thread::Builder::new().name("room search".into()).spawn(move || {
                let _ = tell.send(zakuro_core::room::find_rooms(&ports, Duration::from_millis(600)));
            });
            if started.is_ok() {
                self.room_search = Some(told);
            }
        }
    }

    /// warps Link next to another member's, the multiplayer window closing
    /// to show it.
    fn join_player(&mut self, mac: [u8; 6]) {
        let name = self.room.as_ref().and_then(|room| room.members().into_iter().find(|member| member.mac == mac)).map(|member| member.nickname).unwrap_or_default();
        let Some(target) = self.coop.whereabouts(mac) else {
            self.menus.toast = Some((tf("{} is not in the game", &[&name]), Instant::now()));
            return;
        };
        let (Some(game), Some(ActiveOverlay::Albw(overlay))) = (self.game.as_mut(), self.overlay.as_mut()) else { return };
        match overlay.join_player(&mut game.system.memory, target, &name) {
            Ok(()) => {
                self.menus.multiplayer_open = false;
                self.menus.toast = Some((tf("Warping to {}", &[&name]), Instant::now()));
            }
            Err(why) => self.menus.toast = Some((tr(why).into_owned(), Instant::now())),
        }
    }

    fn join_boss_arena(&mut self, arena: albw_coop::BossArena, boss_name: &str) {
        let (Some(game), Some(ActiveOverlay::Albw(albw))) = (self.game.as_mut(), self.overlay.as_mut()) else { return };
        match albw.warp_to(&mut game.system.memory, arena.course, arena.stage, arena.entrance, None) {
            Ok(()) => {
                self.menus.boss_banner = None;
                self.menus.toast = Some((tf("Joining battle against {}", &[&boss_name]), Instant::now()));
            }
            Err(why) => {
                self.menus.toast = Some((tr(why).into_owned(), Instant::now()));
            }
        }
    }

    fn start_internet(&mut self, join: Option<String>) {
        if self.internet.is_some() || self.room.is_some() { return; }
        if join.is_none() {
            match self.prepare_host_adventure() {
                Ok(prepared) => self.hosting_adventure = Some(prepared),
                Err(error) => {
                    self.menus.message = Some(error);
                    return;
                }
            }
        }
        self.menus.internet_tab = true;
        match online::Session::start(&self.nickname(), join.as_deref()) {
            Ok(session) => {
                self.menus.internet = Some(online::View { hosting: join.is_none(), ..Default::default() });
                self.internet = Some(session);
            }
            Err(message) => {
                self.hosting_adventure = None;
                self.menus.message = Some(tr(message).into_owned());
            }
        }
    }

    fn poll_internet(&mut self) {
        while let Some(event) = self.internet.as_ref().and_then(online::Session::poll) {
            match event {
                online::Event::Connected(room) => {
                    self.menus.internet_code.clear();
                    self.enter_room(room);
                }
                online::Event::Status(view) => {
                    if !self.menus.multiplayer_open {
                        for (id, name) in &view.pending {
                            if !self.menus.internet.as_ref().is_some_and(|v| v.pending.iter().any(|(old, _)| old == id)) {
                                self.menus.toast = Some((tf("{} wants to join · F1", &[name]), Instant::now()));
                            }
                        }
                    }
                    self.menus.internet = Some(view);
                }
                online::Event::Error(message) => {
                    self.leave_room();
                    self.menus.message = Some(tr(message).into_owned());
                    break;
                }
            }
        }
    }

    fn host_room(&mut self) {
        if self.internet.is_some() { return; }
        match self.prepare_host_adventure() {
            Ok(prepared) => self.hosting_adventure = Some(prepared),
            Err(error) => {
                self.menus.message = Some(error);
                return;
            }
        }
        let name = match self.settings.room_name.trim() {
            "" => tf("{}'s room", &[&self.nickname()]),
            name => name.to_owned(),
        };
        let password = self.menus.room_password.clone();
        match zakuro_core::room::Server::host(self.settings.room_port, &name, &password, 16, &self.nickname()) {
            Ok((server, room)) => {
                let address = format!("127.0.0.1:{}", server.port());
                // what the others type to come in, from the network or this computer
                self.room_addresses = zakuro_core::room::local_address().map(|ip| ("This network".to_owned(), format!("{ip}:{}", server.port()))).into_iter().collect();
                self.room_addresses.push(("This computer".to_owned(), address.clone()));
                self.room_server = Some(server);
                self.enter_room(room);
            }
            Err(error) => {
                self.hosting_adventure = None;
                self.menus.message = Some(tf("Cannot host on port {} ({})", &[&self.settings.room_port, &error]));
            }
        }
    }

    /// joins the room at address.
    fn join_room(&mut self, address: &str) {
        if self.internet.is_some() { return; }
        let password = self.menus.room_password.clone();
        match zakuro_core::room::Connection::join(address.trim(), &self.nickname(), &password) {
            Ok(room) => self.enter_room(room),
            Err(error) => self.menus.message = Some(tf("Cannot join room ({})", &[&error])),
        }
    }

    fn enter_room(&mut self, room: zakuro_core::room::Connection) {
        self.speed_up_held = false;
        self.speed_up_latched = false;
        self.reset_coop_session();
        self.adv_host_lock = None;
        self.adv_host = None;
        self.adv_guest = None;
        self.adv_commit_worker = None;
        self.adv_known_peers.clear();
        self.adv_guest_last_hello = None;
        self.adv_guest_failed_toast_shown = false;
        self.active_adventure = None;
        self.active_solo_export = None;
        self.pending_coop_packets.clear();
        self.menus.adventure_sync = None;
        let is_host = room.is_host();
        let host_mac = room.host_mac();
        let self_mac = room.mac();
        self.room = Some(room);

        if is_host {
            let prepared = self.hosting_adventure.take().map(Ok).unwrap_or_else(|| self.prepare_host_adventure());
            match prepared {
                Ok((meta, bundle, host_lock)) => {
                    let is_lan = self.room_server.is_some();
                    let adv_dir = self.adventures.savedata_dir(&meta.id);
                    let session_id = next_session_id();
                    self.adv_host_lock = Some(host_lock);
                    self.active_adventure = Some(ActiveAdventure {
                        id: meta.id.clone(),
                        name: meta.name.clone(),
                        savedata_dir: adv_dir.clone(),
                        is_host: true,
                        revision: meta.revision,
                        session_id,
                    });
                    self.adv_host = Some(albw_adventure::AdventureHostSender::new(bundle, is_lan));
                    self.adv_commit_worker = Some(albw_adventure::SaveCommitWorker::spawn(self.adventures.clone()));
                    self.menus.adventure_sync = Some(menus::AdventureSyncView {
                        adventure_name: meta.name,
                        kind: menus::AdventureSyncKind::Synced,
                    });
                    let running_albw = self.game.as_ref().and_then(|g| {
                        let is_albw = g.system.title.as_ref().is_some_and(|t| t.program_id() == ALBW_EUR_PROGRAM_ID);
                        let same_dir = g.system.services.fs.savedata_override() == Some(adv_dir.as_path());
                        (is_albw && !same_dir).then(|| g.path.clone())
                    });
                    if let Some(rom) = running_albw {
                        if let Some(game) = &mut self.game {
                            if game.system.services.fs.has_dirty_savedata() {
                                let _ = game.system.services.fs.force_commit_savedata();
                            }
                        }
                        if let Err(error) = self.play(&rom) {
                            self.menus.message = Some(error);
                        }
                    } else {
                        self.link_room();
                    }
                }
                Err(error) => {
                    self.leave_room();
                    self.menus.message = Some(error);
                }
            }
        } else if let Some(expected_host) = host_mac {
            let running_albw = self.game.as_ref().and_then(|g| {
                g.system
                    .title
                    .as_ref()
                    .is_some_and(|t| t.program_id() == ALBW_EUR_PROGRAM_ID)
                    .then(|| g.path.clone())
            });
            self.pending_guest_rom = running_albw;
            if self.pending_guest_rom.is_some() {
                self.stop_game_preserving_room();
            }
            let session_id = next_session_id();
            let mut receiver = albw_adventure::AdventureGuestReceiver::new(expected_host, session_id, self.adventures.clone());
            receiver.set_self_mac(self_mac);
            let now = Instant::now();
            let initial = receiver.retry(now);
            if let Some(conn) = &self.room {
                for msg in initial {
                    if let Some(bytes) = msg.encode_adv1() {
                        let _ = conn.send_coop(bytes);
                    }
                }
            }
            self.adv_guest_last_hello = Some(now);
            self.adv_guest = Some(receiver);
            self.menus.adventure_sync = Some(menus::AdventureSyncView {
                adventure_name: String::new(),
                kind: menus::AdventureSyncKind::WaitingHost,
            });
            self.menus.toast = Some(("Syncing adventure…".to_owned(), now));
        } else {
            self.leave_room();
            self.menus.message = Some(tr("Could not retrieve the save.").into_owned());
        }
        self.refresh_adventure_view();
    }

    // A room change can happen in the F1 menu, without another emulated
    // frame to clear the old peers, pending events and sender identity.
    fn reset_coop_session(&mut self) {
        self.companion_hud.clear();
        self.menus.life_hud = Default::default();
        self.menus.boss_banner = None;
        self.prev_hook_counters = None;
        if let Some(game) = self.game.as_mut().filter(|game| {
            game.system.title.as_ref().is_some_and(|title| title.program_id() == ALBW_EUR_PROGRAM_ID)
        }) {
            self.coop.stop(&mut game.system.memory);
        } else {
            self.coop.forget();
        }
    }

    /// leaves the room, and closes it when it is this program's.
    fn leave_room(&mut self) {
        let leaving_guest_adv_id = self
            .active_adventure
            .as_ref()
            .filter(|a| !a.is_host)
            .map(|a| a.id.clone());
        self.flush_host_adventure();
        let was_coop_game = self.active_adventure.is_some() && self.game.is_some();
        self.internet = None;
        self.menus.internet = None;
        self.hosting_adventure = None;
        self.adv_host = None;
        self.adv_guest = None;
        self.adv_commit_worker = None;
        self.adv_known_peers.clear();
        self.adv_guest_last_hello = None;
        self.adv_guest_failed_toast_shown = false;
        self.active_adventure = None;
        self.pending_guest_rom = None;
        self.pending_coop_packets.clear();
        self.menus.adventure_sync = None;
        self.reset_coop_session();
        self.dlp_guest = None;
        self.room = None;
        self.room_server = None;
        if was_coop_game {
            self.back_to_library();
        } else if let Some(game) = &mut self.game {
            game.system.room = None;
        }
        self.adv_host_lock = None;
        self.pending_guest_copy = leaving_guest_adv_id
            .as_deref()
            .and_then(|id| self.adventures.last_valid_guest_copy_for(id))
            .or_else(|| self.adventures.last_valid_guest_copy());
        self.adventures.cleanup_stale_sessions(None, Duration::from_secs(7 * 24 * 3600));
        self.refresh_adventure_view();
    }

    fn shutdown(&mut self) {
        self.leave_room();
        if let Some(game) = &mut self.game {
            let _ = game.system.services.fs.force_commit_savedata();
        }
        self.game = None;
        self.adv_commit_worker = None;
    }

    fn personal_savedata_dir(&self) -> Option<PathBuf> {
        self.data_dir.as_deref().map(albw_save_target_dir)
    }

    fn desired_savedata_override(&self) -> Option<PathBuf> {
        if let Some(adv) = &self.active_adventure {
            Some(adv.savedata_dir.clone())
        } else if let Some(solo) = &self.active_solo_export {
            Some(self.adventures.solo_export_savedata_dir(&solo.id))
        } else {
            None
        }
    }

    fn is_coop_adventure_ready(&self) -> bool {
        let Some(room) = &self.room else { return true };
        if room.is_host() {
            return true;
        }
        self.adv_guest.as_ref().is_some_and(|g| g.mounted_dir().is_some()) && self.active_adventure.is_some()
    }

    fn albw_rom_path(&self) -> Option<PathBuf> {
        if let Some(game) = self.game.as_ref().filter(|g| g.system.title.as_ref().is_some_and(|t| t.program_id() == ALBW_EUR_PROGRAM_ID)) {
            return Some(game.path.clone());
        }
        if let Some(path) = &self.pending_guest_rom {
            return Some(path.clone());
        }
        if let Some(game) = self.library.games.iter().find(|g| g.program_id == ALBW_EUR_PROGRAM_ID && g.problem.is_none()) {
            return Some(game.path.clone());
        }
        self.options.rom.as_deref().map(PathBuf::from)
    }

    fn stop_game_preserving_room(&mut self) {
        if let Some(game) = &mut self.game {
            if game.system.services.fs.has_dirty_savedata() {
                let _ = game.system.services.fs.force_commit_savedata();
            }
        }
        self.preview = preview::Preview::default();
        self.pack_loading = None;
        self.game = None;
        self.coop.forget();
        self.prev_hook_counters = None;
        self.menus.life_hud = Default::default();
        self.menus.boss_banner = None;
        self.overlay_corner = None;
        if let Some(audio) = &self.audio {
            audio.clear();
        }
        self.audio_gated = false;
        self.keyboard.release();
    }

    fn prepare_host_adventure(
        &mut self,
    ) -> Result<(albw_adventure::AdventureMeta, albw_adventure::SaveBundle, albw_adventure::AdventureLock), String> {
        let id = match self.selected_adventure_id.clone() {
            Some(id) if self.adventures.load_meta(&id).is_ok() => id,
            _ => {
                let meta = self.adventures.create_empty(&tr("Shared adventure"))?;
                self.selected_adventure_id = Some(meta.id.clone());
                self.settings.last_adventure_id = Some(meta.id.clone());
                self.settings.save();
                meta.id
            }
        };
        let host_lock = self.adventures.acquire_host_lock(&id)?;
        if let Some(_restored_rev) = self.adventures.recover_adventure(&id)? {
            self.menus.toast = Some(("Adventure restored from backup.".to_owned(), Instant::now()));
        }
        let bundle = self.adventures.package_adventure(&id)?;
        let meta = bundle.meta.clone();
        self.refresh_adventure_view();
        Ok((meta, bundle, host_lock))
    }

    fn apply_host_commit_result(
        &mut self,
        res: Result<(albw_adventure::AdventureMeta, albw_adventure::SaveBundle), String>,
        show_success_toast: bool,
    ) {
        let now = Instant::now();
        match res {
            Ok((meta, bundle)) => {
                if let Some(active) = &mut self.active_adventure {
                    if active.id == meta.id {
                        active.revision = meta.revision;
                    }
                }
                let outbound = self.adv_host.as_mut().map(|h| h.set_bundle(bundle)).unwrap_or_default();
                if let Some(room) = &self.room {
                    for msg in outbound {
                        if let Some(bytes) = msg.encode_adv1() {
                            let _ = room.send_coop(bytes);
                        }
                    }
                }
                if show_success_toast {
                    self.menus.toast = Some(("Shared save updated.".to_owned(), now));
                }
                self.refresh_adventure_view();
            }
            Err(err) => {
                log::error!("shared save commit failed: {err}");
                let msg = tr("Shared save failed to update.").into_owned();
                self.menus.toast = Some((msg.clone(), now));
                self.menus.message = Some(msg);
            }
        }
    }

    fn submit_host_adventure_commit(&mut self) {
        let Some(adv) = self.active_adventure.clone().filter(|a| a.is_host) else { return };
        let submitted = self
            .adv_commit_worker
            .as_ref()
            .is_some_and(|w| w.submit(adv.id.clone(), adv.savedata_dir.clone(), adv.session_id.clone()));
        if !submitted {
            log::error!("shared save commit worker unavailable; falling back to synchronous commit");
            self.adv_commit_worker = Some(albw_adventure::SaveCommitWorker::spawn(self.adventures.clone()));
            let res = self.adventures.commit_revision(&adv.id, &adv.savedata_dir, &adv.session_id);
            self.apply_host_commit_result(res, true);
        }
    }

    fn flush_host_adventure(&mut self) {
        if let Some(worker) = self.adv_commit_worker.take() {
            for res in worker.drain_and_join() {
                self.apply_host_commit_result(res, false);
            }
        }
        let Some(adv) = self.active_adventure.clone().filter(|a| a.is_host) else { return };
        let mut needs_commit = false;
        let mut force_err = None;
        if let Some(game) = &mut self.game {
            if game.system.services.fs.has_dirty_savedata() {
                if let Err(err) = game.system.services.fs.force_commit_savedata() {
                    force_err = Some(err);
                }
            }
            if game.system.services.fs.take_savedata_commit().is_some() {
                needs_commit = true;
            }
        }
        if let Some(err) = force_err {
            log::error!("final host savedata flush failed: {err}");
            let msg = tr("Shared save failed to update.").into_owned();
            self.menus.toast = Some((msg.clone(), Instant::now()));
            self.menus.message = Some(msg);
        }
        if needs_commit {
            let res = self.adventures.commit_revision(&adv.id, &adv.savedata_dir, &adv.session_id);
            self.apply_host_commit_result(res, false);
        }
    }

    fn refresh_adventure_view(&mut self) {
        let personal_slots = match self.personal_savedata_dir() {
            Some(dir) => [0u8, 1, 2].map(|i| dir.join(format!("Save_{i}.bin")).is_file()),
            None => [false; 3],
        };
        let map_entry = |m: albw_adventure::AdventureMeta| menus::AdventureEntryView {
            empty: m.files.is_empty(),
            updated: format_unix_ago(m.updated_unix),
            id: m.id,
            name: m.name,
        };
        let adventures = self.adventures.list().into_iter().map(map_entry).collect();
        let solo_exports = self.adventures.list_solo_exports().into_iter().map(map_entry).collect();
        self.menus.adventure_view = menus::AdventureLobbyView {
            adventures,
            solo_exports,
            selected_id: self.selected_adventure_id.clone(),
            active_solo_name: self.active_solo_export.as_ref().map(|s| s.name.clone()),
            can_continue_solo: self.pending_guest_copy.as_ref().map(|g| g.name.clone()),
            personal_slots,
        };
    }

    fn continue_adventure_solo(&mut self) -> Result<albw_adventure::AdventureMeta, String> {
        let target_adv_id = self
            .active_adventure
            .as_ref()
            .filter(|a| !a.is_host)
            .map(|a| a.id.clone())
            .or_else(|| self.pending_guest_copy.as_ref().map(|g| g.adventure_id.clone()));
        let copy = target_adv_id
            .as_deref()
            .and_then(|id| self.adventures.last_valid_guest_copy_for(id))
            .or_else(|| self.pending_guest_copy.clone())
            .or_else(|| self.adventures.last_valid_guest_copy())
            .ok_or_else(|| tr("No local adventure copy available to continue in solo.").into_owned())?;
        if self.room.is_some() {
            self.leave_room();
        }
        let meta = self.adventures.export_solo_copy(&copy.savedata_dir, &copy.name, Some(&copy.adventure_id))?;
        self.active_solo_export = Some(meta.clone());
        self.refresh_adventure_view();
        self.menus.toast = Some(("Adventure copied for solo play.".to_owned(), Instant::now()));
        if let Some(rom) = self.albw_rom_path() {
            self.play(&rom)?;
        }
        Ok(meta)
    }

    fn launch_solo_export(&mut self, id: &str) -> Result<(), String> {
        let meta = self
            .adventures
            .list_solo_exports()
            .into_iter()
            .find(|m| m.id == id)
            .ok_or_else(|| "Solo copy not found.".to_owned())?;
        if self.room.is_some() {
            self.leave_room();
        }
        self.active_solo_export = Some(meta);
        self.refresh_adventure_view();
        if let Some(rom) = self.albw_rom_path() {
            self.play(&rom)?;
        }
        Ok(())
    }

    fn poll_adventure(&mut self) {
        let Some(room) = &self.room else {
            self.pending_coop_packets.clear();
            return;
        };
        let now = Instant::now();
        let raw = room.take_coop();
        let mut adv_in = Vec::new();
        for (from, bytes) in raw {
            if albw_coop::is_adventure_frame(&bytes) {
                if let Some(msg) = albw_adventure::AdventureMsg::decode_adv1(&bytes) {
                    adv_in.push((from, msg));
                }
            } else {
                self.pending_coop_packets.push((from, bytes));
            }
        }

        let mut outbound: Vec<albw_adventure::AdventureMsg> = Vec::new();
        let mut newly_mounted: Option<albw_adventure::GuestCopyInfo> = None;
        let mut newly_cached: Option<albw_adventure::GuestCopyInfo> = None;
        let mut commit_toast = false;
        let mut commit_err = false;
        let mut sync_failed_toast = false;

        if let Some(host) = &mut self.adv_host {
            let own = room.mac();
            let is_lan = self.room_server.is_some();
            let current_peers: BTreeSet<Mac> = room.members().into_iter().map(|m| m.mac).filter(|&m| m != own).collect();
            for &mac in &current_peers {
                if self.adv_known_peers.insert(mac) {
                    outbound.extend(host.on_peer_admitted(mac, is_lan));
                }
            }
            let departed: Vec<Mac> = self.adv_known_peers.iter().copied().filter(|m| !current_peers.contains(m)).collect();
            for mac in departed {
                self.adv_known_peers.remove(&mac);
                host.on_peer_disconnected(mac);
            }
            for (from, msg) in adv_in {
                outbound.extend(host.on_msg(from, msg, now));
            }
            outbound.extend(host.poll(now));
            if let Some(worker) = &self.adv_commit_worker {
                while let Some(res) = worker.poll() {
                    match res {
                        Ok((meta, bundle)) => {
                            if let Some(active) = &mut self.active_adventure {
                                active.revision = meta.revision;
                            }
                            outbound.extend(host.set_bundle(bundle));
                            commit_toast = true;
                        }
                        Err(err) => {
                            log::error!("shared save commit failed: {err}");
                            commit_err = true;
                        }
                    }
                }
            }
        } else if let Some(guest) = &mut self.adv_guest {
            if let Some(host_mac) = room.host_mac() {
                guest.set_expected_host(host_mac);
            }
            for (from, msg) in adv_in {
                outbound.extend(guest.on_msg(from, msg, now));
            }
            outbound.extend(guest.poll(now));
            let progress = guest.progress();
            if matches!(progress.state, albw_adventure::GuestSyncState::WaitingManifest)
                && self.adv_guest_last_hello.is_none_or(|t| now.saturating_duration_since(t) >= Duration::from_secs(2))
            {
                self.adv_guest_last_hello = Some(now);
                outbound.extend(guest.retry(now));
            }
            newly_mounted = guest.take_mounted();
            newly_cached = guest.take_cached_update();
            let progress = guest.progress();
            let kind = match &progress.state {
                albw_adventure::GuestSyncState::Idle => menus::AdventureSyncKind::Idle,
                albw_adventure::GuestSyncState::WaitingManifest => menus::AdventureSyncKind::WaitingHost,
                albw_adventure::GuestSyncState::Downloading => {
                    let frac = if progress.chunk_count > 0 {
                        progress.received_chunks as f32 / progress.chunk_count as f32
                    } else {
                        0.0
                    };
                    menus::AdventureSyncKind::Downloading {
                        fraction: frac,
                        received_bytes: progress.received_bytes,
                        total_bytes: progress.total_bytes,
                    }
                }
                albw_adventure::GuestSyncState::Verifying => menus::AdventureSyncKind::Verifying,
                albw_adventure::GuestSyncState::Mounted { .. } => menus::AdventureSyncKind::Synced,
                albw_adventure::GuestSyncState::Failed(err) => {
                    if !self.adv_guest_failed_toast_shown {
                        self.adv_guest_failed_toast_shown = true;
                        sync_failed_toast = true;
                    }
                    menus::AdventureSyncKind::Failed(err.clone())
                }
            };
            self.menus.adventure_sync = Some(menus::AdventureSyncView {
                adventure_name: progress.name,
                kind,
            });
        }

        for msg in outbound {
            if let Some(bytes) = msg.encode_adv1() {
                let _ = room.send_coop(bytes);
            }
        }

        if commit_toast {
            self.menus.toast = Some(("Shared save updated.".to_owned(), now));
            self.refresh_adventure_view();
        } else if commit_err {
            let msg = tr("Shared save failed to update.").into_owned();
            self.menus.toast = Some((msg.clone(), now));
            self.menus.message = Some(msg);
        }
        if sync_failed_toast {
            self.menus.toast = Some(("Could not retrieve the save.".to_owned(), now));
        }
        if let Some(copy) = newly_cached {
            self.pending_guest_copy = Some(copy.clone());
            if let Some(active) = &mut self.active_adventure {
                if active.id == copy.adventure_id {
                    active.revision = copy.revision;
                }
            }
            self.refresh_adventure_view();
        }
        if let Some(copy) = newly_mounted {
            self.pending_guest_copy = Some(copy.clone());
            self.active_adventure = Some(ActiveAdventure {
                id: copy.adventure_id.clone(),
                name: copy.name.clone(),
                savedata_dir: copy.savedata_dir.clone(),
                is_host: false,
                revision: copy.revision,
                session_id: copy.session_id.clone(),
            });
            self.menus.toast = Some(("Adventure synced.".to_owned(), now));
            self.refresh_adventure_view();
            if let Some(rom) = self.pending_guest_rom.take().or_else(|| self.albw_rom_path()) {
                if let Err(error) = self.play(&rom) {
                    self.menus.message = Some(error);
                }
            }
        }
    }

    /// Download Play as a guest: hears the offers in the room while no game
    /// runs, and starts the child once the host's game begins.
    fn download_play(&mut self) {
        if self.internet.is_some() { self.dlp_guest = None; return; }
        let Some(room) = self.room.as_ref().filter(|_| self.game.is_none()) else {
            self.dlp_guest = None;
            return;
        };
        let guest = self.dlp_guest.get_or_insert_with(|| zakuro_core::download_play::Guest::new(room.link()));
        guest.poll();
        match guest.end() {
            Some(zakuro_core::download_play::Phase::Begun { child, reboot }) => {
                let own = self.dlp_own.take();
                let path = match child {
                    Some(child) => self.keep_child(&child),
                    None => own.ok_or_else(|| tr("the game to download went missing").into_owned()),
                };
                let started = path.and_then(|path| {
                    self.wireless_reboot = Some(reboot);
                    self.play(&path)
                });
                if let Err(error) = started {
                    self.wireless_reboot = None;
                    self.menus.message = Some(tf("Download Play failed ({})", &[&error]));
                }
            }
            Some(zakuro_core::download_play::Phase::Failed(why)) => {
                self.dlp_own = None;
                self.menus.message = Some(tf("Download Play stopped ({})", &[&why]));
            }
            _ => {}
        }
    }

    /// takes part in the Download Play offer at index, with the player's own
    /// copy of the child when the folder has one.
    fn join_download_play(&mut self, index: usize) {
        let node = zakuro_core::download_play::node(self.settings.console_id, &self.nickname());
        let Some(guest) = &mut self.dlp_guest else { return };
        let Some(heard) = guest.offers().get(index) else { return };
        let (host, child) = (heard.host, heard.offer.child);
        self.dlp_own = self.library.children.iter().find(|own| own.title_id == child).map(|own| own.path.clone());
        guest.join(host, node, self.dlp_own.is_some());
    }

    /// keeps a child the host sent, for it to run from.
    fn keep_child(&self, child: &[u8]) -> Result<PathBuf, String> {
        let cia = zakuro_fs::Cia::read(child).map_err(|_| tr("the host sent something that isn't a game").into_owned())?;
        let folder = self.data_dir.clone().unwrap_or_else(std::env::temp_dir).join("dlp");
        let path = folder.join(format!("{:016X}.cia", cia.title_id));
        std::fs::create_dir_all(&folder).and_then(|()| std::fs::write(&path, child)).map_err(|error| error.to_string())?;
        Ok(path)
    }

    fn state_path(&self, slot: u8) -> Option<PathBuf> {
        let program_id = self.game.as_ref()?.system.title.as_ref()?.program_id();
        resolve_state_path(
            self.data_dir.as_deref()?,
            &self.adventures,
            program_id,
            slot,
            self.active_solo_export.as_ref().map(|s| s.id.as_str()),
            self.room.is_some() || self.active_adventure.is_some(),
        )
    }

    fn save_state(&mut self) {
        if self.room.is_some() {
            let msg = tr("Savestates are disabled during shared co-op adventures to protect progress.").into_owned();
            self.menus.toast = Some((msg.clone(), Instant::now()));
            self.menus.message = Some(msg);
            return;
        }
        let slot = self.menus.slot;
        let Some(path) = self.state_path(slot) else { return };
        let Some(game) = &mut self.game else { return };
        let started = Instant::now();
        let saved = game.system.save_state().and_then(|bytes| {
            let parent = path.parent().expect("a state's file is in a folder");
            std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
            zakuro_core::services::host_archive::write_file_atomic(&path, &bytes).map_err(|error| error.to_string())
        });
        match saved {
            Ok(()) => {
                log::info!("saved the state to {} in {:?}", path.display(), started.elapsed());
                self.menus.toast = Some((tf("Saved to slot {}", &[&slot]), Instant::now()));
            }
            Err(error) => self.menus.message = Some(tf("Save failed ({})", &[&error])),
        }
        self.next_frame = Instant::now();
    }

    fn load_state_from_path(&mut self, path: &Path) -> Result<(), String> {
        if self.room.is_some() {
            let msg = tr("Savestates are disabled during shared co-op adventures to protect progress.").into_owned();
            self.menus.toast = Some((msg.clone(), Instant::now()));
            return Err(msg);
        }
        let albw = self.program_id() == Some(ALBW_EUR_PROGRAM_ID);
        let Some(game) = &mut self.game else { return Err("no game running".to_owned()) };
        let bytes = std::fs::read(path).map_err(|error| tf("Cannot open {} ({})", &[&path.display(), &error]))?;
        let previous_player = albw.then(|| albw_native::AlbwSnapshot::read(&mut game.system.memory).player_ptr);
        game.system.load_state(&bytes).map_err(|error| tf("Load failed ({})", &[&error]))?;
        if let Some(player) = previous_player {
            albw_world::clear_external_wallet_delta(player);
        }
        self.preview = preview::Preview::default();
        log::info!("loaded the state from {}", path.display());
        self.menus.menu_open = false;
        self.overlay_corner = None;
        self.coop.after_savestate();
        self.prev_hook_counters = None;
        self.menus.life_hud = Default::default();
        self.menus.boss_banner = None;
        if let Some(audio) = &self.audio {
            audio.clear();
        }
        self.next_frame = Instant::now();
        Ok(())
    }

    /// loads the running game's state from the slot chosen.
    fn load_state(&mut self) {
        if self.room.is_some() {
            let msg = tr("Savestates are disabled during shared co-op adventures to protect progress.").into_owned();
            self.menus.toast = Some((msg.clone(), Instant::now()));
            self.menus.message = Some(msg);
            return;
        }
        let slot = self.menus.slot;
        let Some(path) = self.state_path(slot) else { return };
        match self.load_state_from_path(&path) {
            Ok(()) => self.menus.toast = Some((tf("Loaded slot {}", &[&slot]), Instant::now())),
            Err(error) => {
                if !path.exists() {
                    self.menus.message = Some(tf("Slot {} is empty", &[&slot]));
                } else {
                    self.menus.message = Some(error);
                }
            }
        }
    }

    /// the file of the running game's cheats.
    fn cheats_path(&self) -> Option<PathBuf> {
        let program_id = self.game.as_ref()?.system.title.as_ref()?.program_id();
        Some(zakuro_core::cheats::path(self.data_dir.as_ref()?, program_id))
    }

    /// writes the running game's cheats to their file.
    fn save_cheats(&mut self) {
        let (Some(path), Some(game)) = (self.cheats_path(), &self.game) else { return };
        if let Err(error) = zakuro_core::cheats::save(&path, &game.system.cheats) {
            self.menus.message = Some(tf("Save failed ({})", &[&error]));
        }
    }

    /// the menus, and the actions they asked for, done.
    fn interface(&mut self, event_loop: &ActiveEventLoop) -> Overlay {
        self.poll_texture_packs();
        self.menus.game_running = self.game.is_some();
        self.menus.in_multiplayer = self.in_multiplayer();
        if self.game.is_none() {
            self.menus.cheats_open = false;
            self.speed_up_latched = false;
        }
        self.menus.speed_up = self.settings.speed_up;
        self.menus.speed_key = menus::key_name(self.settings.speed_up_key);
        self.menus.touch_status = self.gamepads.touch_status();
        // when the slot chosen was saved to, while the menu shows it
        let saved = self
            .menus
            .menu_open
            .then(|| self.state_path(self.menus.slot))
            .flatten()
            .and_then(|path| std::fs::metadata(path).ok()?.modified().ok())
            .map(ago);
        let program_id = self.program_id();
        if self.gui.is_none() || self.window.is_none() {
            return Overlay::default();
        }
        let show_fps = self.settings.show_fps;
        // the pictures shown a second while a picture in between goes up
        // too, the game's own otherwise
        let shown_rate = self.shown_rate;
        let doubled = self.doubled && !self.fast_forwarding;
        let game_info = self.game.as_ref().map(|game| (game.name.clone(), if doubled { shown_rate } else { game.fps }, game.system.recompiled.is_some()));
        let fast = self.fast_forwarding;
        let keyboard = self.game.as_ref().and_then(|game| game.system.keyboard_request().cloned());
        let coop_note = self.coop_note();
        let room = self.room.as_ref().filter(|_| self.menus.multiplayer_open).map(|connection| {
            let members = connection.members();
            let own = connection.mac();
            let now = Instant::now();
            let playing_here = self.game.as_ref().is_some_and(|game| game.system.title.as_ref().is_some_and(|title| title.program_id() == ALBW_EUR_PROGRAM_ID));
            let here = self.game.as_mut().filter(|_| playing_here).map(|game| albw_native::AlbwSnapshot::read(&mut game.system.memory)).filter(|snap| snap.in_game).map(|snap| (snap.course, snap.stage));
            let place = |place: Option<(u8, u32)>| match place {
                Some((course, stage)) => tf("{} · Room {}", &[&albw_native::course_name(course), &stage]),
                None => tr("In the menus").into_owned(),
            };
            // in co-op, each player's tunic, where his Link is and how his
            // packets come
            let card = |member: &zakuro_core::room::Member| {
                let mut view = menus::MemberView {
                    nickname: member.nickname.clone(),
                    mac: member.mac,
                    you: member.mac == own,
                    host: Some(member.mac) == connection.host_mac(),
                    colour: None,
                    doing: if member.game.is_empty() { tr("In the menus").into_owned() } else { member.game.clone() },
                    drawn: false,
                    signal: None,
                    can_join: false,
                };
                if view.you {
                    if playing_here {
                        view.colour = Some(self.settings.link_colour);
                        view.doing = place(here);
                    }
                } else if let Some(peer) = self.coop.view(member.mac, now) {
                    view.colour = Some(peer.colour);
                    view.doing = place(peer.place);
                    view.drawn = peer.slot.is_some() && peer.place.is_some() && peer.place == here;
                    view.signal = Some(match peer.heard.as_millis() {
                        0..=400 => menus::Signal::Good,
                        401..=1500 => menus::Signal::Late,
                        _ => menus::Signal::Lost,
                    });
                    view.can_join = here.is_some() && peer.place.is_some();
                }
                view
            };
            menus::RoomView {
                internet: self.internet.is_some(),
                name: connection.room().to_owned(),
                addresses: if self.room_server.is_some() { self.room_addresses.clone() } else { Vec::new() },
                download_play: self.dlp_guest.as_ref().map(|guest| download_play_view(guest, &members, &self.library)),
                members: members.iter().map(card).collect(),
                most: if self.internet.is_some() { 3 } else { 16 },
                port: self.room_server.as_ref().map(|server| server.port()),
                coop_note,
                adventure: self.menus.adventure_sync.clone(),
            }
        });
        let cheats = self.game.as_ref().filter(|_| self.menus.cheats_open).map(|game| {
            game.system.cheats.iter().map(|cheat| (cheat.name.clone(), cheat.enabled, cheat.notes.join("\n"), cheat.builtin)).collect::<Vec<_>>()
        });
        let coop_debug_view = self.menus.coop_debug_open.then(|| {
            let mem = self.game.as_mut().map(|g| &mut g.system.memory);
            self.coop.debug_view(mem, self.room.as_ref())
        });
        let corner = self.overlay_corner.clone().filter(|_| game_info.is_some());
        let touch_mark = self.touch_mark();
        let map_marks = self.map_marks();
        let companion_hud_view = self.companion_hud_view();
        let hud_language = i18n::current();
        let App {
            gui,
            window,
            menus,
            library,
            settings,
            jobs,
            waiting,
            overlay: game_overlay,
            game,
            linked,
            coop,
            map,
            map_icons,
            ..
        } = self;
        let (Some(gui), Some(window)) = (gui.as_mut(), window.as_ref()) else { return Overlay::default() };
        let initial_panel_open = menus.enhancements_open;
        let mut panel_open = initial_panel_open;
        let mut actions = Vec::new();
        let overlay = gui.frame(window, |ui| {
            if library.changed {
                if let Some(icon) = albw_icon(library) {
                    theme::set_game_icon(ui.ctx(), icon, library::ICON_SIZE);
                    window.set_window_icon(theme::window_icon(icon, library::ICON_SIZE));
                }
            }
            match &game_info {
                Some((name, fps, recompiled)) => {
                    actions.extend(menus.game(ui, name, program_id, show_fps.then_some(*fps), *recompiled, fast, jobs, waiting.len(), saved.as_deref()));
                    if let Some(text) = &corner {
                        menus::corner(ui.ctx(), text);
                    }
                    if let Some((bottom, (u, v), pressed)) = touch_mark {
                        let ppp = ui.ctx().pixels_per_point();
                        let screen = egui::Rect::from_min_size(egui::pos2(bottom.x / ppp, bottom.y / ppp), egui::vec2(bottom.width / ppp, bottom.height / ppp));
                        menus::touch_marker(ui.ctx(), screen, egui::pos2(screen.left() + u * screen.width(), screen.top() + v * screen.height()), pressed);
                    }
                    if let Some((bottom, marks, across, dim)) = &map_marks {
                        let ppp = ui.ctx().pixels_per_point();
                        let screen = egui::Rect::from_min_size(egui::pos2(bottom.x / ppp, bottom.y / ppp), egui::vec2(bottom.width / ppp, bottom.height / ppp));
                        let icons: Vec<_> = marks
                            .iter()
                            .filter_map(|&([u, v], colour, edge)| {
                                let slot = &mut map_icons[colour.palette().id() as usize];
                                if slot.is_none() {
                                    let rgba = map.icon(colour)?;
                                    *slot = Some(ui.ctx().load_texture(format!("map icon {}", colour.name()), egui::ColorImage::from_rgba_unmultiplied([16, 16], &rgba), egui::TextureOptions::NEAREST));
                                }
                                Some((egui::pos2(screen.left() + u * screen.width(), screen.top() + v * screen.height()), slot.as_ref()?.id(), edge))
                            })
                            .collect();
                        menus::map_marks(ui.ctx(), screen, &icons, albw_map::ICON_SIZE / 320.0 * across / ppp, *dim);
                    }
                    if let Some((top, markers)) = &companion_hud_view {
                        let ppp = ui.ctx().pixels_per_point();
                        let screen = egui::Rect::from_min_size(egui::pos2(top.x / ppp, top.y / ppp), egui::vec2(top.width / ppp, top.height / ppp));
                        let draws: Vec<_> = markers
                            .iter()
                            .map(|marker| match marker {
                                albw_cam::CompanionHudMarker::Nametag { name, at, .. } => menus::CompanionHudDraw::Nametag {
                                    at: egui::pos2(screen.left() + at[0] * screen.width(), screen.top() + at[1] * screen.height()),
                                    name: name.clone(),
                                },
                                albw_cam::CompanionHudMarker::Offscreen { name, colour, at, dir } => {
                                    let slot = &mut map_icons[colour.palette().id() as usize];
                                    if slot.is_none() {
                                        if let Some(rgba) = map.icon(*colour) {
                                            *slot = Some(ui.ctx().load_texture(
                                                format!("map icon {}", colour.name()),
                                                egui::ColorImage::from_rgba_unmultiplied([16, 16], &rgba),
                                                egui::TextureOptions::NEAREST,
                                            ));
                                        }
                                    }
                                    menus::CompanionHudDraw::Offscreen {
                                        at: egui::pos2(screen.left() + at[0] * screen.width(), screen.top() + at[1] * screen.height()),
                                        dir: egui::vec2(dir[0], dir[1]),
                                        name: name.clone(),
                                        colour: *colour,
                                        icon: slot.as_ref().map(|tex| tex.id()),
                                    }
                                }
                            })
                            .collect();
                        menus::companion_hud(ui.ctx(), screen, &draws, settings.nametag_size, settings.show_nametags);
                        menus.life_hud.paint(ui.ctx(), screen, hud_language, Instant::now());
                    }
                    if let (Some(running), Some(game_overlay)) = (game.as_mut(), game_overlay.as_mut()) {
                        let pid = running.system.title.as_ref().map(|title| title.program_id());
                        if game_overlay.applies_to(linked, pid) && panel_open {
                            game_overlay.ui(ui.ctx(), &mut running.system.memory, &mut panel_open);
                        }
                    }
                }
                None => actions.extend(menus.library(ui, library, settings, jobs, waiting)),
            }
            // while a game with settings of its own runs, the window shows and
            // changes what it plays with: its own values where it has them
            match program_id.filter(|&id| settings.has_own(id)) {
                Some(id) => {
                    let before = settings.for_game(Some(id));
                    let mut playing = before.clone();
                    actions.extend(menus.settings(ui.ctx(), &mut playing, true));
                    if playing != before {
                        settings.take_game_edit(id, &before, &playing);
                    }
                }
                None => actions.extend(menus.settings(ui.ctx(), settings, false)),
            }
            actions.extend(menus.game_settings(ui.ctx(), settings));
            if let Some(id) = program_id.filter(|&id| menus.mods_open && settings.has_own(id)) {
                let before = settings.for_game(Some(id));
                let mut playing = before.clone();
                menus.mods_modal(ui.ctx(), &mut playing, &mut actions);
                if playing != before {
                    settings.take_game_edit(id, &before, &playing);
                }
            } else {
                menus.mods_modal(ui.ctx(), settings, &mut actions);
            }
            menus.essentials_modal(ui.ctx(), |ui| {
                let albw_memory = game.as_mut().and_then(|running| {
                    running
                        .system
                        .title
                        .as_ref()
                        .is_some_and(|title| title.program_id() == ALBW_EUR_PROGRAM_ID)
                        .then_some(&mut running.system.memory)
                });
                if let Some(game_overlay) = game_overlay.as_mut() {
                    game_overlay.essentials_ui_in_modal(ui, albw_memory);
                } else {
                    ui.label(tr("ALBW Essentials is unavailable in this configuration.").as_ref());
                }
            });
            if menus.multiplayer_open {
                actions.extend(menus.multiplayer(ui.ctx(), settings, room.as_ref()));
            }
            if menus.coop_debug_open {
                menus.coop_debug(ui.ctx(), &mut coop.debug, &mut coop.send_rate, coop_debug_view.as_ref());
            }
            if let Some(cheats) = &cheats {
                actions.extend(menus.cheats(ui.ctx(), cheats));
            }
            if let Some(request) = &keyboard {
                actions.extend(menus.keyboard(ui.ctx(), request));
            }
            actions.extend(menus.compiler_offer(ui.ctx()));
            menus.overlay_feedback(ui.ctx(), &mut actions);
            menus.message(ui.ctx());
        });
        if panel_open != initial_panel_open {
            self.menus.enhancements_open = panel_open;
        }
        if self.library.changed {
            self.keep_icon_file();
        }
        self.library.changed = false;
        for action in actions {
            self.act(action, event_loop);
        }
        overlay
    }

    fn present(&mut self, event_loop: &ActiveEventLoop) {
        let overlay = self.interface(event_loop);
        self.update_preview();
        let blank = |screen: Screen| ((std::sync::Arc::new(Vec::new()), screen.width(), screen.height()), None);
        // the right eye's picture only while the 3D shows
        let stereo = self.active.stereo != settings::Stereo3d::Off;
        let (top, bottom, right) = match &mut self.game {
            Some(_) if self.preview.picture.is_some() => {
                let picture = self.preview.picture.as_ref().unwrap();
                ((picture.top.clone(), None), (picture.bottom.clone(), None), picture.right.clone().map(|pixels| (pixels, None)))
            }
            Some(game) => (
                shown(&mut game.system, Screen::Top),
                shown(&mut game.system, Screen::Bottom),
                stereo.then(|| shown_right(&mut game.system)).flatten(),
            ),
            None => (blank(Screen::Top), blank(Screen::Bottom), None),
        };
        let right = right.unwrap_or_else(|| blank(Screen::Top));
        let Some(backend) = &mut self.backend else { return };
        let (((top, top_width, top_height), top_gpu), ((bottom, bottom_width, bottom_height), bottom_gpu)) = (top, bottom);
        let ((right, right_width, right_height), right_gpu) = right;
        let result = backend.present(
            ScreenImage { width: top_width, height: top_height, pixels: &top, gpu: top_gpu },
            ScreenImage { width: bottom_width, height: bottom_height, pixels: &bottom, gpu: bottom_gpu },
            ScreenImage { width: right_width, height: right_height, pixels: &right, gpu: right_gpu },
            &overlay,
        );
        match result {
            Ok(()) => {}
            // the window changed size meanwhile, the next frame shows
            Err(PresentError::OutOfDate) => self.redraw_again = 2,
            Err(error) => {
                log::error!("presentation failed: {error}");
                self.shutdown();
                event_loop.exit();
            }
        }
    }

    fn playtest_state_json(&mut self) -> serde_json::Value {
        use serde_json::{json, Map, Value};
        let pid = self.program_id();
        let (frame, fps, game_name) = match &self.game {
            Some(g) => (g.frame, g.fps, Some(g.name.clone())),
            None => (0, 0.0, None),
        };
        let mut here: Option<(u8, u32)> = None;
        let albw = if pid == Some(ALBW_EUR_PROGRAM_ID) {
            if let Some(game) = &mut self.game {
                let snap = albw_native::AlbwSnapshot::read(&mut game.system.memory);
                if snap.in_game {
                    here = Some((snap.course, snap.stage));
                }
                let merged = snap.in_game && snap.player_ptr != 0 && albw_coop::link_merged(&mut game.system.memory, snap.player_ptr);
                let (life, watching, watchable, fallen) = self.coop.life_view();
                let fmt_mac = |m: Mac| format!("{:02X}:{:02X}:{:02X}:{:02X}:{:02X}:{:02X}", m[0], m[1], m[2], m[3], m[4], m[5]);
                let life_str = match life {
                    Life::Alive => "alive",
                    Life::Fallen => "fallen",
                    Life::Spectating => "spectating",
                };
                Some(json!({
                    "in_game": snap.in_game,
                    "course": snap.course,
                    "course_name": albw_native::course_name(snap.course),
                    "stage": snap.stage,
                    "entrance": snap.entrance,
                    "pos": if snap.position_finite() { json!([snap.pos_x, snap.pos_y, snap.pos_z]) } else { Value::Null },
                    "yaw_deg": snap.yaw_deg,
                    "action": snap.action_state,
                    "health": snap.health,
                    "max_health": snap.max_health,
                    "rupees": snap.rupees,
                    "maiamai": snap.maiamai,
                    "event_busy": snap.event_busy,
                    "scene_pending": snap.scene_pending,
                    "idle": snap.idle(),
                    "hook_beats": snap.hook_beats,
                    "hook_version": snap.hook_version,
                    "merged": merged,
                    "life": life_str,
                    "watching": watching.map(fmt_mac),
                    "watchable_count": watchable.len(),
                    "fallen_count": fallen.len(),
                    "life_notice_visible": self.menus.life_hud.active() && !self.menus.over_game(),
                }))
            } else {
                None
            }
        } else {
            None
        };
        let room = self.room.as_ref().map(|conn| {
            let own = conn.mac();
            let fmt_mac = |m: Mac| format!("{:02X}:{:02X}:{:02X}:{:02X}:{:02X}:{:02X}", m[0], m[1], m[2], m[3], m[4], m[5]);
            let members: Vec<Value> = conn
                .members()
                .into_iter()
                .map(|m| {
                    json!({
                        "nickname": m.nickname,
                        "mac": fmt_mac(m.mac),
                        "host": Some(m.mac) == conn.host_mac(),
                        "you": m.mac == own,
                    })
                })
                .collect();
            json!({
                "open": conn.open(),
                "hosting": conn.is_host(),
                "port": self.room_server.as_ref().map(|s| s.port()),
                "name": conn.room(),
                "members": members,
            })
        });
        let peers = self.coop.peer_summaries(self.room.as_ref(), here);
        let mut map = Map::new();
        map.insert("pid".into(), json!(std::process::id()));
        map.insert("frame".into(), json!(frame));
        map.insert("fps".into(), json!(fps));
        map.insert("game_running".into(), json!(self.game.is_some()));
        map.insert("game_name".into(), json!(game_name));
        map.insert("program_id".into(), json!(pid.map(|id| format!("{id:016X}"))));
        map.insert("paused".into(), json!(self.paused));
        map.insert("preview".into(), json!(self.preview.picture.is_some()));
        map.insert("pack_loading".into(), json!(self.pack_loading.is_some()));
        map.insert("menu_open".into(), json!(self.menus.menu_open));
        map.insert("settings_open".into(), json!(self.menus.settings_open));
        map.insert("multiplayer_open".into(), json!(self.menus.multiplayer_open));
        map.insert("in_multiplayer".into(), json!(self.in_multiplayer()));
        map.insert("nickname".into(), json!(self.nickname()));
        map.insert("link_colour".into(), json!(self.settings.link_colour));
        map.insert("solo_tunic".into(), json!(self.settings.solo_tunic));
        map.insert("show_nametags".into(), json!(self.settings.show_nametags));
        map.insert("nametag_size".into(), json!(self.settings.nametag_size));
        map.insert("show_offscreen_pointers".into(), json!(self.settings.show_offscreen_pointers));
        map.insert("bomb_friendly_fire".into(), json!(self.settings.bomb_friendly_fire));
        map.insert("sender_tag".into(), json!(self.coop.sender_tag()));
        map.insert("toast".into(), json!(self.menus.toast.as_ref().map(|(t, _)| t)));
        map.insert("boss_invite".into(), json!(self.menus.boss_banner.as_ref().map(|b| json!({
            "peer": b.peer_name,
            "boss": b.boss_name,
            "course": b.arena.course,
            "stage": b.arena.stage,
            "entrance": b.arena.entrance,
            "boss_kind": b.arena.boss_kind,
        }))));
        map.insert("message".into(), json!(self.menus.message));
        let adventure_json = self.playtest_adventure_json();
        map.insert("room".into(), json!(room));
        map.insert("adventure".into(), adventure_json);
        map.insert("albw".into(), json!(albw));
        map.insert("peers".into(), json!(peers));
        playtest::ok_json(map)
    }

    fn playtest_adventure_json(&self) -> serde_json::Value {
        use serde_json::json;
        let savedata_override = self
            .game
            .as_ref()
            .and_then(|g| g.system.services.fs.savedata_override())
            .map(|p| p.display().to_string());
        let active = self.active_adventure.as_ref().map(|a| {
            json!({
                "id": a.id,
                "name": a.name,
                "is_host": a.is_host,
                "revision": a.revision,
                "savedata_dir": a.savedata_dir.display().to_string(),
            })
        });
        let sync = self.adv_guest.as_ref().map(|g| {
            let p = g.progress();
            let state = match &p.state {
                albw_adventure::GuestSyncState::Idle => "idle",
                albw_adventure::GuestSyncState::WaitingManifest => "waiting_manifest",
                albw_adventure::GuestSyncState::Downloading => "downloading",
                albw_adventure::GuestSyncState::Verifying => "verifying",
                albw_adventure::GuestSyncState::Mounted { .. } => "mounted",
                albw_adventure::GuestSyncState::Failed(_) => "failed",
            };
            json!({
                "state": state,
                "adventure_id": p.adventure_id,
                "name": p.name,
                "revision": p.revision,
                "received_bytes": p.received_bytes,
                "total_bytes": p.total_bytes,
                "received_chunks": p.received_chunks,
                "chunk_count": p.chunk_count,
                "spoofed_count": g.spoofed_count,
            })
        });
        json!({
            "selected_id": self.selected_adventure_id,
            "ready": self.is_coop_adventure_ready(),
            "active": active,
            "sync": sync,
            "solo_export": self.active_solo_export.as_ref().map(|s| json!({ "id": s.id, "name": s.name })),
            "has_guest_copy": self.pending_guest_copy.is_some(),
            "guest_copy_revision": self.pending_guest_copy.as_ref().map(|g| g.revision),
            "guest_copy_dir": self.pending_guest_copy.as_ref().map(|g| g.savedata_dir.display().to_string()),
            "savedata_override": savedata_override,
            "host_active_transfers": self.adv_host.as_ref().map_or(0, |h| h.active_transfers()),
        })
    }

    fn playtest_probe_json(&mut self, include: Option<&[String]>) -> serde_json::Value {
        use serde_json::{json, Map};
        let wants = |name: &str| include.is_none_or(|list| list.iter().any(|item| item.eq_ignore_ascii_case(name)));
        let pid = self.program_id();
        let mut map = Map::new();
        map.insert("frame".into(), json!(self.game.as_ref().map_or(0, |g| g.frame)));
        map.insert("sender_tag".into(), json!(self.coop.sender_tag()));
        map.insert("albw_active".into(), json!(pid == Some(ALBW_EUR_PROGRAM_ID)));
        if pid == Some(ALBW_EUR_PROGRAM_ID) {
            if let Some(game) = &mut self.game {
                let snap = albw_native::AlbwSnapshot::read(&mut game.system.memory);
                let local_pos = (snap.in_game && snap.position_finite()).then_some([snap.pos_x, snap.pos_y, snap.pos_z]);
                if wants("enemies") {
                    map.insert("enemies".into(), json!(self.coop.probe_enemies(&mut game.system.memory, local_pos)));
                }
                if wants("world") {
                    map.insert("world".into(), json!(self.coop.probe_world()));
                }
                if wants("prog") {
                    map.insert("prog".into(), json!(self.coop.probe_prog()));
                }
                if wants("coop") {
                    map.insert("coop".into(), json!(self.coop.debug_view(Some(&mut game.system.memory), self.room.as_ref())));
                }
                if wants("wall") {
                    let (enabled, painted) = self.coop.probe_wall();
                    map.insert("wall".into(), json!({ "enabled": enabled, "painted": painted }));
                }
                if wants("items") {
                    map.insert("items".into(), json!(self.coop.probe_items(&mut game.system.memory)));
                }
                if wants("hud") {
                    let (req, applied) = self.coop.probe_bomb_hits(&mut game.system.memory);
                    map.insert(
                        "hud".into(),
                        json!({
                            "show_nametags": self.settings.show_nametags,
                            "nametag_size": self.settings.nametag_size,
                            "show_offscreen_pointers": self.settings.show_offscreen_pointers,
                            "bomb_friendly_fire": self.settings.bomb_friendly_fire,
                            "markers": self.companion_hud,
                            "bomb_hits": { "requested": req, "applied": applied },
                        }),
                    );
                }
            }
        }
        playtest::ok_json(map)
    }

    fn poll_playtest(&mut self, event_loop: &ActiveEventLoop) {
        use playtest::{AdventureAction, Command, RoomAction, ScreenshotTarget};
        use serde_json::json;

        let Some(mut bridge) = self.playtest.take() else { return };
        for _ in 0..16 {
            let Some(incoming) = bridge.try_recv() else { break };
            let reply = incoming.reply;
            match incoming.command {
                Command::Ping => {
                    let _ = reply.send(json!({
                        "ok": true,
                        "pid": std::process::id(),
                        "port": bridge.port(),
                        "game_running": self.game.is_some(),
                        "frame": self.game.as_ref().map_or(0, |g| g.frame),
                        "in_room": self.in_multiplayer(),
                        "paused": self.paused,
                        "menu_open": self.menus.menu_open,
                    }));
                }
                Command::State => {
                    let _ = reply.send(self.playtest_state_json());
                }
                Command::Probe { include } => {
                    let _ = reply.send(self.playtest_probe_json(include.as_deref()));
                }
                Command::ReadMem { addr, len } => match playtest::validate_read_mem_len(len) {
                    Err(e) => {
                        let _ = reply.send(playtest::err_json(e));
                    }
                    Ok(n) => {
                        if let Some(game) = &mut self.game {
                            let mut bytes = vec![0u8; n];
                            game.system.memory.read_bytes(addr, &mut bytes);
                            let mut hex = String::with_capacity(n * 2);
                            for b in &bytes {
                                use std::fmt::Write;
                                let _ = write!(&mut hex, "{b:02x}");
                            }
                            let _ = reply.send(json!({
                                "ok": true,
                                "addr": format!("0x{addr:08X}"),
                                "len": n,
                                "hex": hex,
                            }));
                        } else {
                            let _ = reply.send(playtest::err_json("no game running"));
                        }
                    }
                },
                Command::Input { buttons, circle, c_stick, touch, frames, wait } => {
                    let step = playtest::InputStep {
                        buttons,
                        circle,
                        c_stick,
                        touch,
                        frames: frames.unwrap_or(1),
                    };
                    let wait_tx = if wait.unwrap_or(true) { Some(reply.clone()) } else { None };
                    match bridge.queue_input(vec![step], wait_tx) {
                        Ok(()) => {
                            if !wait.unwrap_or(true) {
                                let _ = reply.send(json!({ "ok": true, "queued": true }));
                            }
                        }
                        Err(e) => {
                            let _ = reply.send(playtest::err_json(e));
                        }
                    }
                }
                Command::InputSeq { steps, wait } => {
                    let do_wait = wait.unwrap_or(true);
                    let wait_tx = do_wait.then(|| reply.clone());
                    match bridge.queue_input(steps, wait_tx) {
                        Ok(()) => {
                            if !do_wait {
                                let _ = reply.send(json!({ "ok": true, "queued": true }));
                            }
                        }
                        Err(e) => {
                            let _ = reply.send(playtest::err_json(e));
                        }
                    }
                }
                Command::ClearInput => {
                    bridge.clear_input();
                    let _ = reply.send(json!({ "ok": true }));
                }
                Command::WalkTo { x, z, tolerance, max_frames, buttons } => {
                    if let Err(e) = bridge.start_walk(x, z, tolerance, max_frames, buttons, reply.clone()) {
                        let _ = reply.send(playtest::err_json(e));
                    }
                }
                Command::WaitFrames { frames } => {
                    if frames == 0 {
                        let _ = reply.send(json!({ "ok": true, "state": self.playtest_state_json() }));
                    } else if let Err(e) = bridge.push_wait_frames(frames, reply.clone()) {
                        let _ = reply.send(playtest::err_json(e));
                    }
                }
                Command::WaitUntil { condition, course, stage, min_peers, timeout_frames } => {
                    bridge.push_wait_until(
                        condition,
                        course,
                        stage,
                        min_peers.unwrap_or(1),
                        timeout_frames.unwrap_or(600),
                        reply,
                    );
                }
                Command::Play { rom } => match self.play(Path::new(&rom)) {
                    Ok(()) => {
                        self.redraw_again = 2;
                        let _ = reply.send(json!({ "ok": true, "state": self.playtest_state_json() }));
                    }
                    Err(e) => {
                        let _ = reply.send(playtest::err_json(e));
                    }
                },
                Command::Warp { course, stage, entrance, pos, wait, timeout_frames } => {
                    if self.program_id() != Some(ALBW_EUR_PROGRAM_ID) {
                        let _ = reply.send(playtest::err_json("ALBW EUR is not running"));
                        continue;
                    }
                    let warp_res = match (&mut self.game, &mut self.overlay) {
                        (Some(game), Some(ActiveOverlay::Albw(albw))) => {
                            albw.warp_to(&mut game.system.memory, course, stage, entrance, pos).map(|()| albw.warp_in_progress())
                        }
                        _ => Err("ALBW overlay unavailable"),
                    };
                    match warp_res {
                        Ok(in_progress) => {
                            if wait.unwrap_or(true) && in_progress {
                                bridge.push_warp_wait(timeout_frames.unwrap_or(600), reply);
                            } else {
                                let _ = reply.send(json!({
                                    "ok": true,
                                    "outcome": if in_progress { "started" } else { "arrived" },
                                    "frames": 0,
                                    "state": self.playtest_state_json(),
                                }));
                            }
                        }
                        Err(e) => {
                            let _ = reply.send(playtest::err_json(e));
                        }
                    }
                }
                Command::SetHealth { quarters } => {
                    if self.program_id() != Some(ALBW_EUR_PROGRAM_ID) {
                        let _ = reply.send(playtest::err_json("ALBW EUR is not running"));
                        continue;
                    }
                    if let Some(game) = &mut self.game {
                        let snap = albw_native::AlbwSnapshot::read(&mut game.system.memory);
                        if !snap.in_game || snap.player_ptr == 0 {
                            let _ = reply.send(playtest::err_json("Link is not in game"));
                        } else {
                            let clamped = quarters.min(snap.max_health);
                            albw_native::write_u8(&mut game.system.memory, snap.player_ptr + albw_native::OFF_PLAYER_HEALTH, clamped);
                            let _ = reply.send(json!({ "ok": true, "health": clamped, "max_health": snap.max_health }));
                        }
                    } else {
                        let _ = reply.send(playtest::err_json("no game running"));
                    }
                }
                Command::SetItemSlot { slot, level } => {
                    if self.program_id() != Some(ALBW_EUR_PROGRAM_ID) {
                        let _ = reply.send(playtest::err_json("ALBW EUR is not running"));
                        continue;
                    }
                    if slot >= 45 {
                        let _ = reply.send(playtest::err_json("slot must be 0..44"));
                        continue;
                    }
                    if let Some(game) = &mut self.game {
                        let snap = albw_native::AlbwSnapshot::read(&mut game.system.memory);
                        if !snap.in_game || snap.player_ptr == 0 {
                            let _ = reply.send(playtest::err_json("Link is not in game"));
                        } else {
                            albw_native::write_u32(&mut game.system.memory, snap.player_ptr + 0x434 + slot as u32 * 4, level);
                            let _ = reply.send(json!({ "ok": true, "slot": slot, "level": level }));
                        }
                    } else {
                        let _ = reply.send(playtest::err_json("no game running"));
                    }
                }
                Command::SetRupees { rupees } => {
                    if self.program_id() != Some(ALBW_EUR_PROGRAM_ID) {
                        let _ = reply.send(playtest::err_json("ALBW EUR is not running"));
                        continue;
                    }
                    if let Some(game) = &mut self.game {
                        let snap = albw_native::AlbwSnapshot::read(&mut game.system.memory);
                        if !snap.in_game || snap.player_ptr == 0 {
                            let _ = reply.send(playtest::err_json("Link is not in game"));
                        } else {
                            // Use the Essentials path so a test edit is not sent as loot.
                            let tools = albw_native::AlbwEnhancements::default();
                            if tools.set_rupees(&mut game.system.memory, &snap, rupees) {
                                let _ = reply.send(json!({ "ok": true, "rupees": rupees.min(albw_native::MAX_RUPEES) }));
                            } else {
                                let _ = reply.send(playtest::err_json("could not update rupees"));
                            }
                        }
                    } else {
                        let _ = reply.send(playtest::err_json("no game running"));
                    }
                }
                Command::Room { action, address, port, name, password } => match action {
                    RoomAction::OnlineHost | RoomAction::OnlineJoin => {
                        self.menus.message = None;
                        self.start_internet((action == RoomAction::OnlineJoin).then(|| address.unwrap_or_default()));
                        let _ = reply.send(json!({"ok":self.internet.is_some(),"error":self.menus.message}));
                    }
                    RoomAction::OnlineStatus => {
                        // Only the opt-in local playtest socket needs the invitation.
                        let v = self.menus.internet.as_ref();
                        let _ = reply.send(json!({"ok":true, "connected":self.room.is_some() && self.internet.is_some(),
                            "code":v.map(|v| &v.code), "pending":v.map(|v| &v.pending), "ping":v.map(|v| &v.ping),
                            "error":self.menus.message}));
                    }
                    RoomAction::OnlineAccept | RoomAction::OnlineRefuse => {
                        let pending = self.menus.internet.as_ref().and_then(|v| v.pending.first());
                        if let (Some(s), Some((id,_))) = (&self.internet, pending) {
                            s.send(online::Control::Decide(*id, action == RoomAction::OnlineAccept));
                        }
                        let _ = reply.send(json!({"ok":pending.is_some()}));
                    }
                    RoomAction::Host => {
                        if let Some(p) = port {
                            self.settings.room_port = p;
                        }
                        if let Some(n) = name {
                            self.settings.room_name = n;
                        }
                        self.menus.room_password = password.unwrap_or_default();
                        self.menus.message = None;
                        self.host_room();
                        if let Some(server) = &self.room_server {
                            let _ = reply.send(json!({
                                "ok": true,
                                "port": server.port(),
                                "address": format!("127.0.0.1:{}", server.port()),
                            }));
                        } else {
                            let msg = self.menus.message.take().unwrap_or_else(|| "could not host room".to_owned());
                            let _ = reply.send(playtest::err_json(msg));
                        }
                    }
                    RoomAction::Join => {
                        let addr = address.unwrap_or_else(|| format!("127.0.0.1:{}", port.unwrap_or(self.settings.room_port)));
                        self.menus.room_password = password.unwrap_or_default();
                        self.menus.message = None;
                        self.join_room(&addr);
                        if self.room.is_some() {
                            let _ = reply.send(json!({ "ok": true, "address": addr }));
                        } else {
                            let msg = self.menus.message.take().unwrap_or_else(|| format!("could not join {addr}"));
                            let _ = reply.send(playtest::err_json(msg));
                        }
                    }
                    RoomAction::Leave => {
                        self.leave_room();
                        let _ = reply.send(json!({ "ok": true }));
                    }
                },
                Command::Adventure { action, id, name, slot } => match action {
                    AdventureAction::List => {
                        let adventures: Vec<_> = self.adventures.list().into_iter().map(|m| json!({
                            "id": m.id, "name": m.name, "revision": m.revision, "updated_unix": m.updated_unix, "files": m.files.len()
                        })).collect();
                        let solo_exports: Vec<_> = self.adventures.list_solo_exports().into_iter().map(|m| json!({
                            "id": m.id, "name": m.name, "revision": m.revision, "updated_unix": m.updated_unix
                        })).collect();
                        let _ = reply.send(json!({
                            "ok": true,
                            "selected_id": self.selected_adventure_id,
                            "adventures": adventures,
                            "solo_exports": solo_exports,
                        }));
                    }
                    AdventureAction::Create => {
                        let title = name.unwrap_or_else(|| "Shared adventure".to_owned());
                        match self.adventures.create_empty(&title) {
                            Ok(meta) => {
                                self.selected_adventure_id = Some(meta.id.clone());
                                self.settings.last_adventure_id = Some(meta.id.clone());
                                self.settings.save();
                                self.refresh_adventure_view();
                                let _ = reply.send(json!({ "ok": true, "id": meta.id, "name": meta.name, "revision": meta.revision }));
                            }
                            Err(e) => {
                                let _ = reply.send(playtest::err_json(e));
                            }
                        }
                    }
                    AdventureAction::Import => {
                        let title = name.unwrap_or_else(|| "Shared adventure".to_owned());
                        match self.personal_savedata_dir() {
                            Some(personal) => match self.adventures.import_from_personal(&title, &personal, slot) {
                                Ok(meta) => {
                                    self.selected_adventure_id = Some(meta.id.clone());
                                    self.settings.last_adventure_id = Some(meta.id.clone());
                                    self.settings.save();
                                    self.refresh_adventure_view();
                                    let _ = reply.send(json!({ "ok": true, "id": meta.id, "name": meta.name, "revision": meta.revision }));
                                }
                                Err(e) => {
                                    let _ = reply.send(playtest::err_json(e));
                                }
                            },
                            None => {
                                let _ = reply.send(playtest::err_json("no personal savedata directory"));
                            }
                        }
                    }
                    AdventureAction::Select => {
                        if let Some(target_id) = id {
                            if self.adventures.load_meta(&target_id).is_ok() {
                                self.selected_adventure_id = Some(target_id.clone());
                                self.settings.last_adventure_id = Some(target_id.clone());
                                self.settings.save();
                                self.refresh_adventure_view();
                                let _ = reply.send(json!({ "ok": true, "selected_id": target_id }));
                            } else {
                                let _ = reply.send(playtest::err_json("adventure not found"));
                            }
                        } else {
                            self.selected_adventure_id = None;
                            self.settings.last_adventure_id = None;
                            self.settings.save();
                            self.refresh_adventure_view();
                            let _ = reply.send(json!({ "ok": true, "selected_id": serde_json::Value::Null }));
                        }
                    }
                    AdventureAction::Rename => match (id, name) {
                        (Some(target_id), Some(new_name)) => match self.adventures.rename(&target_id, &new_name) {
                            Ok(meta) => {
                                self.refresh_adventure_view();
                                let _ = reply.send(json!({ "ok": true, "id": meta.id, "name": meta.name }));
                            }
                            Err(e) => {
                                let _ = reply.send(playtest::err_json(e));
                            }
                        },
                        _ => {
                            let _ = reply.send(playtest::err_json("id and name required"));
                        }
                    },
                    AdventureAction::Duplicate => match id {
                        Some(target_id) => {
                            let copy_name = name.unwrap_or_else(|| "Shared adventure (2)".to_owned());
                            match self.adventures.duplicate(&target_id, &copy_name) {
                                Ok(meta) => {
                                    self.refresh_adventure_view();
                                    let _ = reply.send(json!({ "ok": true, "id": meta.id, "name": meta.name }));
                                }
                                Err(e) => {
                                    let _ = reply.send(playtest::err_json(e));
                                }
                            }
                        }
                        None => {
                            let _ = reply.send(playtest::err_json("id required"));
                        }
                    },
                    AdventureAction::Delete => match id {
                        Some(target_id) => {
                            if self.active_adventure.as_ref().is_some_and(|a| a.id == target_id) {
                                let _ = reply.send(playtest::err_json("adventure is currently active"));
                            } else {
                                match self.adventures.delete(&target_id) {
                                    Ok(()) => {
                                        if self.selected_adventure_id.as_deref() == Some(target_id.as_str()) {
                                            self.selected_adventure_id = None;
                                            self.settings.last_adventure_id = None;
                                            self.settings.save();
                                        }
                                        self.refresh_adventure_view();
                                        let _ = reply.send(json!({ "ok": true }));
                                    }
                                    Err(e) => {
                                        let _ = reply.send(playtest::err_json(e));
                                    }
                                }
                            }
                        }
                        None => {
                            let _ = reply.send(playtest::err_json("id required"));
                        }
                    },
                    AdventureAction::ContinueSolo => match self.continue_adventure_solo() {
                        Ok(meta) => {
                            let _ = reply.send(json!({ "ok": true, "id": meta.id, "name": meta.name }));
                        }
                        Err(e) => {
                            let _ = reply.send(playtest::err_json(e));
                        }
                    },
                    AdventureAction::PlaySoloExport => match id {
                        Some(target_id) => match self.launch_solo_export(&target_id) {
                            Ok(()) => {
                                let _ = reply.send(json!({ "ok": true, "id": target_id }));
                            }
                            Err(e) => {
                                let _ = reply.send(playtest::err_json(e));
                            }
                        },
                        None => {
                            let _ = reply.send(playtest::err_json("id required"));
                        }
                    },
                    AdventureAction::ReturnToPersonal => {
                        if self.room.is_some() {
                            self.leave_room();
                        }
                        let rom = self.albw_rom_path();
                        self.active_solo_export = None;
                        self.refresh_adventure_view();
                        if let Some(rom) = rom {
                            match self.play(&rom) {
                                Ok(()) => {
                                    let _ = reply.send(json!({ "ok": true }));
                                }
                                Err(e) => {
                                    let _ = reply.send(playtest::err_json(e));
                                }
                            }
                        } else {
                            let _ = reply.send(json!({ "ok": true }));
                        }
                    }
                    AdventureAction::Status => {
                        let _ = reply.send(json!({ "ok": true, "adventure": self.playtest_adventure_json() }));
                    }
                },
                Command::LoadState { slot } => {
                    if self.room.is_some() {
                        let msg = tr("Savestates are disabled during shared co-op adventures to protect progress.").into_owned();
                        self.menus.toast = Some((msg.clone(), Instant::now()));
                        let _ = reply.send(playtest::err_json(msg));
                        continue;
                    }
                    if !(1..=9).contains(&slot) {
                        let _ = reply.send(playtest::err_json("slot must be 1..=9"));
                        continue;
                    }
                    self.menus.slot = slot;
                    match self.state_path(slot) {
                        Some(path) => match self.load_state_from_path(&path) {
                            Ok(()) => {
                                let _ = reply.send(json!({ "ok": true, "slot": slot, "path": path.display().to_string() }));
                            }
                            Err(e) => {
                                let _ = reply.send(playtest::err_json(e));
                            }
                        },
                        None => {
                            let _ = reply.send(playtest::err_json("no state path available"));
                        }
                    }
                }
                Command::SaveState { slot } => {
                    if !(1..=9).contains(&slot) {
                        let _ = reply.send(playtest::err_json("slot must be 1..=9"));
                        continue;
                    }
                    self.menus.slot = slot;
                    self.menus.message = None;
                    let saved_path = self.state_path(slot);
                    self.save_state();
                    if let Some(err) = self.menus.message.take() {
                        let _ = reply.send(playtest::err_json(err));
                    } else {
                        let _ = reply.send(json!({
                            "ok": true,
                            "slot": slot,
                            "path": saved_path.map(|p| p.display().to_string()),
                        }));
                    }
                }
                Command::LoadStateFile { path } => match self.load_state_from_path(Path::new(&path)) {
                    Ok(()) => {
                        let _ = reply.send(json!({ "ok": true, "path": path }));
                    }
                    Err(e) => {
                        let _ = reply.send(playtest::err_json(e));
                    }
                },
                Command::SetTextures { enabled } => {
                    self.settings.texture_packs = enabled;
                    self.active.texture_packs = enabled;
                    self.apply_texture_packs();
                    let _ = reply.send(json!({ "ok": true }));
                }
                Command::SetColour { colour, solo_tunic } => match playtest::parse_link_colour(&colour) {
                    Some(parsed) => {
                        self.preview.outfit(parsed != self.settings.link_colour);
                        self.settings.link_colour = parsed;
                        self.active.link_colour = parsed;
                        if let Some(solo) = solo_tunic {
                            self.settings.solo_tunic = solo;
                            self.active.solo_tunic = solo;
                        }
                        self.redraw_again = 2;
                        let _ = reply.send(json!({
                            "ok": true,
                            "colour": parsed,
                            "solo_tunic": self.settings.solo_tunic,
                        }));
                    }
                    None => {
                        let _ = reply.send(playtest::err_json(format!("unknown link colour '{colour}'")));
                    }
                },
                Command::SetCoopOptions {
                    show_nametags,
                    nametag_size,
                    show_offscreen_pointers,
                    bomb_friendly_fire,
                } => {
                    if let Some(raw) = nametag_size {
                        match playtest::parse_nametag_size(&raw) {
                            Some(parsed) => {
                                self.settings.nametag_size = parsed;
                                self.active.nametag_size = parsed;
                            }
                            None => {
                                let _ = reply.send(playtest::err_json(format!("unknown nametag_size '{raw}'")));
                                continue;
                            }
                        }
                    }
                    if let Some(v) = show_nametags {
                        self.settings.show_nametags = v;
                        self.active.show_nametags = v;
                    }
                    if let Some(v) = show_offscreen_pointers {
                        self.settings.show_offscreen_pointers = v;
                        self.active.show_offscreen_pointers = v;
                    }
                    if let Some(v) = bomb_friendly_fire {
                        self.settings.bomb_friendly_fire = v;
                        self.active.bomb_friendly_fire = v;
                    }
                    self.redraw_again = 2;
                    let _ = reply.send(json!({
                        "ok": true,
                        "show_nametags": self.settings.show_nametags,
                        "nametag_size": self.settings.nametag_size,
                        "show_offscreen_pointers": self.settings.show_offscreen_pointers,
                        "bomb_friendly_fire": self.settings.bomb_friendly_fire,
                    }));
                }
                Command::SetMenu { pause, settings, settings_tab, multiplayer, coop_debug, close_all } => {
                    if close_all == Some(true) {
                        self.menus.close_ingame_submodals();
                        self.menus.menu_open = false;
                        self.menus.settings_open = false;
                        self.menus.multiplayer_open = false;
                        self.paused = false;
                    }
                    if let Some(p) = pause {
                        self.menus.menu_open = p;
                    }
                    if let Some(s) = settings {
                        self.menus.settings_open = s;
                    }
                    if let Some(tab) = settings_tab {
                        use menus::SettingsTab;
                        if let Some(parsed) = match tab.trim().to_ascii_lowercase().as_str() {
                            "general" => Some(SettingsTab::General),
                            "video" => Some(SettingsTab::Video),
                            "layout" => Some(SettingsTab::Layout),
                            "input" | "controls" => Some(SettingsTab::Input),
                            "audio" => Some(SettingsTab::Audio),
                            "gameplay" => Some(SettingsTab::Gameplay),
                            "link" => Some(SettingsTab::Link),
                            "cheats" => Some(SettingsTab::Cheats),
                            "tools" => Some(SettingsTab::Tools),
                            _ => None,
                        } {
                            self.menus.settings_tab = parsed;
                        }
                    }
                    if let Some(mp) = multiplayer {
                        self.menus.multiplayer_open = mp;
                    }
                    if let Some(cd) = coop_debug {
                        self.menus.coop_debug_open = cd;
                    }
                    self.redraw_again = 2;
                    let _ = reply.send(json!({
                        "ok": true,
                        "menu_open": self.menus.menu_open,
                        "settings_open": self.menus.settings_open,
                        "multiplayer_open": self.menus.multiplayer_open,
                        "coop_debug_open": self.menus.coop_debug_open,
                    }));
                }
                Command::SetDebug { trace_enemy, trace_world, trace_prog, trace_anim, trace_efx, no_held } => {
                    self.coop.set_trace_flags(trace_enemy, trace_world, trace_prog, trace_anim, trace_efx, no_held);
                    let _ = reply.send(json!({
                        "ok": true,
                        "trace_enemy": self.coop.debug.trace_enemy,
                        "trace_world": self.coop.debug.trace_world,
                        "trace_prog": self.coop.debug.trace_prog,
                        "trace_anim": self.coop.debug.trace_anim,
                        "trace_efx": self.coop.debug.trace_efx,
                        "no_held": self.coop.debug.no_held,
                    }));
                }
                Command::Screenshot { path, screen } => {
                    if let Some(game) = &mut self.game {
                        let target = screen.unwrap_or(ScreenshotTarget::Both);
                        let capture = match self.preview.picture.as_ref() {
                            Some(p) => playtest::save_screens(&p.top, &p.bottom, target, Path::new(&path)),
                            None => playtest::capture_screenshot_png(&mut game.system, target, Path::new(&path)),
                        };
                        match capture {
                            Ok((w, h)) => {
                                let _ = reply.send(json!({ "ok": true, "path": path, "width": w, "height": h }));
                            }
                            Err(e) => {
                                let _ = reply.send(playtest::err_json(e));
                            }
                        }
                    } else {
                        let _ = reply.send(playtest::err_json("no game running"));
                    }
                }
                Command::Quit => {
                    self.stop = true;
                    let _ = reply.send(json!({ "ok": true }));
                    self.shutdown();
                    event_loop.exit();
                    break;
                }
            }
        }
        self.playtest = Some(bridge);
    }

    fn finish_playtest_frame(&mut self) {
        let Some(mut bridge) = self.playtest.take() else { return };
        let snap = if self.program_id() == Some(ALBW_EUR_PROGRAM_ID) {
            self.game.as_mut().map(|g| albw_native::AlbwSnapshot::read(&mut g.system.memory))
        } else {
            None
        };
        let peer_count = self.room.as_ref().map_or(0, |r| r.members().len().saturating_sub(1));
        let warp_in_progress = match &self.overlay {
            Some(ActiveOverlay::Albw(albw)) => albw.warp_in_progress(),
            _ => false,
        };
        bridge.after_frame(snap.as_ref(), peer_count, warp_in_progress, || self.playtest_state_json());
        self.playtest = Some(bridge);
    }

    fn poll_playtest_non_emulated(&mut self) {
        let Some(mut bridge) = self.playtest.take() else { return };
        let peer_count = self.room.as_ref().map_or(0, |r| r.members().len().saturating_sub(1));
        bridge.poll_non_emulated(peer_count, || self.playtest_state_json());
        self.playtest = Some(bridge);
    }
}

/// what the multiplayer window shows of Download Play: the offers in the
/// room, and where the guest is.
fn download_play_view(guest: &zakuro_core::download_play::Guest, members: &[zakuro_core::room::Member], library: &Library) -> menus::DlpView {
    use zakuro_core::download_play::Phase;
    let offers = guest
        .offers()
        .iter()
        .map(|heard| {
            let offer = &heard.offer;
            let smdh = library::Smdh::parse(&offer.smdh);
            let own = library.children.iter().any(|own| own.title_id == offer.child);
            let blocked = if offer.guests >= offer.most {
                Some(tr("The host's game takes no more guests.").into_owned())
            } else if !offer.sends_child && !own {
                Some(
                    "The game to download is encrypted on the card, so either player needs a decrypted copy of it: \
                     decrypt the .cia in the card's Download Play partition with GodMode9 and put it in the games folder."
                        .to_owned(),
                )
            } else {
                None
            };
            menus::OfferView {
                child: offer.child,
                title: smdh.as_ref().map(|smdh| smdh.name.clone()).filter(|name| !name.is_empty()).unwrap_or_else(|| format!("{:016X}", offer.child)),
                host: members.iter().find(|member| member.mac == heard.host).map(|member| member.nickname.clone()).unwrap_or_default(),
                icon: smdh.map(|smdh| smdh.icon),
                guests: offer.guests,
                most: offer.most,
                blocked,
            }
        })
        .collect();
    let doing = guest.phase().map(|phase| match phase {
        Phase::Asking => (tr("Asking the host to join.").into_owned(), None),
        Phase::Waiting => (tr("Joined. The game downloads once the host starts it.").into_owned(), None),
        Phase::Receiving { got, total } => (tr("Downloading the game.").into_owned(), Some(*got as f32 / (*total).max(1) as f32)),
        Phase::Ready => (tr("Ready. Waiting for the host to start the game.").into_owned(), None),
        Phase::Begun { .. } => (tr("Starting the game.").into_owned(), None),
        Phase::Failed(why) => (why.clone(), None),
    });
    menus::DlpView { offers, doing }
}

/// a screen as the presenter takes it, straight from the GPU when it shares
/// the renderer's device and the GPU drew what the screen shows, else its
/// pixels.
fn shown(system: &mut System, screen: Screen) -> (zakuro_core::Screen, Option<GpuScreen>) {
    if let Some(gpu) = system.gpu_screen(screen) {
        let scale = system.gpu.scale();
        return ((std::sync::Arc::new(Vec::new()), screen.width() * scale, screen.height() * scale), Some(gpu));
    }
    (system.read_screen_scaled(screen), None)
}

/// the top screen's picture for the right eye, as shown gives the screens,
/// when the game draws in 3D.
fn shown_right(system: &mut System) -> Option<(zakuro_core::Screen, Option<GpuScreen>)> {
    if let Some(gpu) = system.gpu_right_eye() {
        let scale = system.gpu.scale();
        return Some(((std::sync::Arc::new(Vec::new()), Screen::Top.width() * scale, Screen::Top.height() * scale), Some(gpu)));
    }
    system.read_right_eye_scaled().map(|screen| (screen, None))
}

fn set_backend_vsync(backend: &mut Backend, vsync: bool) {
    use glutin::prelude::GlSurface;
    use glutin::surface::SwapInterval;

    match backend {
        Backend::Vulkan(presenter) => presenter.set_vsync(vsync),
        Backend::OpenGl { context, surface, .. } => {
            let interval = if vsync {
                SwapInterval::Wait(std::num::NonZeroU32::new(1).unwrap())
            } else {
                SwapInterval::DontWait
            };
            if let Err(error) = surface.set_swap_interval(context, interval) {
                log::warn!("could not update OpenGL swap interval: {error}");
            }
        }
        Backend::None => {}
    }
}

/// keeps the renderer kind referenced even when a backend feature is off.
const _: RendererKind = RendererKind::Software;

fn resolve_state_path(
    data_dir: &Path,
    adventures: &albw_adventure::AdventureStore,
    program_id: u64,
    slot: u8,
    active_solo_id: Option<&str>,
    in_coop: bool,
) -> Option<PathBuf> {
    if in_coop {
        return None;
    }
    let pid = format!("{program_id:016X}");
    let file = format!("{slot}.state");
    if let Some(solo_id) = active_solo_id {
        Some(adventures.solo_export_states_dir(solo_id).join(pid).join(file))
    } else {
        Some(data_dir.join("states").join(pid).join(file))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// the touchpad's mark goes where a touch there would land, however the
    /// screens are turned.
    #[test]
    fn the_touchpad_mark_lands_where_its_touch_would() {
        for orientation in [Orientation::North, Orientation::East, Orientation::South, Orientation::West] {
            for point in [(0.1, 0.2), (0.75, 0.4), (0.0, 1.0)] {
                let (u, v) = window_to_console(orientation, console_to_window(orientation, point));
                assert!((u - point.0).abs() < 1e-6 && (v - point.1).abs() < 1e-6, "{orientation:?} {point:?}");
            }
        }
        assert_eq!(console_to_window(Orientation::North, (0.1, 0.2)), (0.1, 0.2));
        assert_eq!(console_to_window(Orientation::South, (0.25, 0.5)), (0.75, 0.5));
    }

    /// a frame goes unshown only while the game runs behind with a
    /// presenter that waits for the display, a few in a row at most.
    #[test]
    fn frames_go_unshown_only_when_showing_would_wait() {
        assert!(skips_showing(true, true, true, 0));
        assert!(skips_showing(true, true, true, MAX_SKIPPED - 1));
        assert!(!skips_showing(true, true, true, MAX_SKIPPED), "a few in a row at most");
        assert!(!skips_showing(true, true, false, 0), "mailbox shows every frame");
        assert!(!skips_showing(true, false, true, 0), "on time");
        assert!(!skips_showing(false, true, true, 0), "paused");
    }

    #[test]
    fn azahar_save_migration_backs_up_copies_and_marks_idempotently() {
        let root = std::env::temp_dir().join(format!("zakuro_azahar_mig_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let data = root.join("app_data");
        let old_target = data.join("user").join("savedata").join("00040000000EC400");
        let old_src = root.join("azahar_old/sdmc/Nintendo 3DS/000/000/title/00040000/000ec400/data/00000001");
        let new_src = root.join("azahar_new/sdmc/Nintendo 3DS/000/000/title/00040000/000ec400/data/00000001");
        std::fs::create_dir_all(&old_target).unwrap();
        std::fs::create_dir_all(&old_src).unwrap();
        std::fs::create_dir_all(&new_src).unwrap();

        std::fs::write(old_target.join("SaveCommon.bin"), b"empty-fresh").unwrap();
        std::fs::write(old_src.join("SaveCommon.bin"), b"older-save").unwrap();
        std::fs::write(new_src.join("SaveCommon.bin"), b"real-azahar-common").unwrap();
        std::fs::write(new_src.join("Save_0.bin"), b"real-azahar-slot0").unwrap();

        let older = SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000);
        let newer = SystemTime::UNIX_EPOCH + Duration::from_secs(1_760_000_000);
        for name in ["SaveCommon.bin"] {
            let f = std::fs::OpenOptions::new().write(true).open(old_src.join(name)).unwrap();
            f.set_modified(older).unwrap();
        }
        for name in ["SaveCommon.bin", "Save_0.bin"] {
            let f = std::fs::OpenOptions::new().write(true).open(new_src.join(name)).unwrap();
            f.set_modified(newer).unwrap();
        }

        let picked = find_newest_azahar_albw_save_in(&[
            root.join("azahar_old/sdmc/Nintendo 3DS"),
            root.join("azahar_new/sdmc/Nintendo 3DS"),
        ])
        .unwrap();
        assert_eq!(picked, new_src);

        let target = import_azahar_albw_save_from(&data, Some(&picked), false).unwrap();
        assert_eq!(target, old_target);
        assert!(albw_azahar_marker_exists(&data));
        assert_eq!(std::fs::read(target.join("SaveCommon.bin")).unwrap(), b"real-azahar-common");
        assert_eq!(std::fs::read(target.join("Save_0.bin")).unwrap(), b"real-azahar-slot0");
        assert_eq!(
            std::fs::read(data.join("user/savedata/00040000000EC400.pre_azahar_bak/SaveCommon.bin")).unwrap(),
            b"empty-fresh"
        );

        std::fs::write(target.join("SaveCommon.bin"), b"native-progress").unwrap();
        import_azahar_albw_save_from(&data, Some(&old_src), false).unwrap();
        assert_eq!(std::fs::read(target.join("SaveCommon.bin")).unwrap(), b"native-progress");

        import_azahar_albw_save_from(&data, Some(&old_src), true).unwrap();
        assert_eq!(std::fs::read(target.join("SaveCommon.bin")).unwrap(), b"older-save");
        assert_eq!(
            std::fs::read(data.join("user/savedata/00040000000EC400.pre_azahar_bak/SaveCommon.bin")).unwrap(),
            b"empty-fresh"
        );
        assert!(albw_save_status(&data).contains("Migrated from Azahar"));

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn players_share_player_ones_mods_while_keeping_own_saves() {
        let root = std::env::temp_dir().join(format!("zakuro_shared_mods_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let p2 = root.join("players").join("2");
        let p1_mods = root.join("mods");
        std::fs::create_dir_all(&p2).unwrap();
        std::fs::create_dir_all(&p1_mods).unwrap();

        assert_eq!(shared_mods_data_dir(Some(p2.to_str().unwrap()), Some(&p2)).as_deref(), Some(root.as_path()));
        let isolated = root.join("custom");
        std::fs::create_dir_all(&isolated).unwrap();
        assert_eq!(shared_mods_data_dir(Some(isolated.to_str().unwrap()), Some(&isolated)).as_deref(), Some(isolated.as_path()));

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn solo_export_quicksave_paths_are_isolated_from_personal_and_siblings() {
        let data = std::env::temp_dir().join(format!("zakuro_state_paths_{}", std::process::id()));
        let adventures = albw_adventure::AdventureStore::new(&data.join("user"));
        let pid = ALBW_EUR_PROGRAM_ID;

        let personal = resolve_state_path(&data, &adventures, pid, 8, None, false).unwrap();
        assert_eq!(personal, data.join("states").join(format!("{pid:016X}")).join("8.state"));

        let copy_a = resolve_state_path(&data, &adventures, pid, 8, Some("solo-copy-a"), false).unwrap();
        let copy_b = resolve_state_path(&data, &adventures, pid, 8, Some("solo-copy-b"), false).unwrap();
        assert_ne!(copy_a, personal);
        assert_ne!(copy_b, personal);
        assert_ne!(copy_a, copy_b);
        assert!(copy_a.starts_with(adventures.solo_export_states_dir("solo-copy-a")));
        assert!(copy_b.starts_with(adventures.solo_export_states_dir("solo-copy-b")));

        assert!(resolve_state_path(&data, &adventures, pid, 8, None, true).is_none());
        assert!(resolve_state_path(&data, &adventures, pid, 8, Some("solo-copy-a"), true).is_none());
    }
}
