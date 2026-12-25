//! ALBW's title screen, the menu over a running game, and the windows both of them open.

use crate::i18n::{tf, tr};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver};
use std::time::{Duration, Instant};

use egui::{pos2, vec2, Align, Align2, Color32, CornerRadius, CursorIcon, Id, Key, Layout, Margin, Order, Pos2, Rect, RichText, Sense, Stroke, StrokeKind, Ui, UiBuilder, Vec2};
use winit::keyboard::KeyCode;
use zakuro_core::services::keyboard::Request;

use crate::albw_coop::{BossArena, CoopDebug, CoopDebugView, CoopSendRate, SLOTS};
use crate::dualsense::TouchStatus;
use crate::gamepad::button_name;
use crate::library::{Game, Library, ICON_SIZE};
use crate::recompile::{Job, Stage, Wanted};
use crate::settings::{
    game_key, CameraSource, CustomLayoutSettings, Filter, FpsTarget, GameSettings, Keys, Language, LinkColour, MicrophoneSource, NametagSize, Orientation, PadButtons, Renderer, Screens, Settings,
    SpeedUp, Stereo3d, TopShape, TouchpadMode,
};

/// the binding waiting for a key or a button that is the speed-up's, apart
/// from the console's buttons.
pub const SPEED_UP_BINDING: usize = usize::MAX;
use crate::theme::{self, inventory, royal, Tone};

const ALBW_EUR_PROGRAM_ID: u64 = 0x0004_0000_000E_C400;
const TOP_BAR_HEIGHT: f32 = 52.0;

/// What the user asked for from the interface.
#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    Play(PathBuf),
    /// Recompile these games of the library, one after the other.
    Recompile(Vec<Wanted>),
    /// Download a compiler, then recompile these games of the library with it.
    DownloadCompiler(Vec<Wanted>),
    /// Show the mods folder of the game with this program id.
    Mods(u64),
    /// Stop recompiling the game with this id, or waiting to.
    CancelRecompile(u64),
    /// Leave only the game recompiling now, none of those waiting.
    CancelWaiting,
    ChooseFolder,
    ChooseBackground,
    /// Pick the picture the cameras see.
    ChooseCameraPicture,
    /// Save the game's state to the slot chosen, or load it from there.
    SaveState,
    LoadState,
    /// Open a room and join it, join another's, or leave the one joined.
    HostRoom,
    InternetHost,
    InternetJoin,
    InternetDecide(u8, bool),
    JoinRoom,
    LeaveRoom,
    /// Send Link next to this member's, in co-op.
    JoinPlayer([u8; 6]),
    /// Warp into a companion's active boss arena.
    JoinBoss(BossArena),
    /// Dismiss the current boss arena invite banner.
    DismissBoss(BossArena),
    /// Show this member out of the room this program holds open.
    ShowOut([u8; 6]),
    /// Take part in the Download Play offer at this place in the list, or leave the one taken part in.
    DlpJoin(usize),
    DlpLeave,
    Rescan,
    Resume,
    Reset,
    Library,
    Fullscreen,
    /// Copy what a report on the game wants.
    CopyReport,
    Quit,
    /// The settings changed, to save and apply.
    Settings,
    /// Close the game's keyboard with this text and the button pressed.
    Keyboard(String, usize),
    /// Turn the running game's cheat at this index on or off.
    Cheat(usize, bool),
    /// Add a cheat, its name and its code, to the running game.
    AddCheat(String, String),
    /// Read the running game's cheats from their file again.
    ReloadCheats,
    /// Show the cheats folder.
    CheatsFolder,
    SetLayout(Screens),
    SetCustomPreset(CustomLayoutSettings),
    ToggleEnhancementsPanel,
    ExportConfig,
    ImportConfig,
    ImportAzaharSave,
    OpenSaveFolder,
    SelectAdventure(Option<String>),
    CreateAdventure(String),
    ImportAdventureSlot { name: String, slot: Option<u8> },
    RenameAdventure { id: String, name: String },
    DuplicateAdventure { id: String, name: String },
    DeleteAdventure(String),
    DeleteSoloExport(String),
    ContinueAdventureSolo,
    PlaySoloExport(String),
    ReturnToPersonalSave,
    RetryAdventureSync,
    CancelAdventureSync,
    OpenAdventureFolder,
    /// Read the running game's texture packs again, their order or which draw having changed.
    ApplyTexturePacks,
    /// Copy a texture pack the player picks into the textures folder of the game with this id.
    AddTexturePack(u64),
    OpenTexturesFolder(u64),
    ShowFolder(PathBuf),
}

/// The pages of the settings window.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SettingsTab {
    #[default]
    General,
    Video,
    Layout,
    Input,
    Audio,
    Gameplay,
    Link,
    Cheats,
    Tools,
}

impl SettingsTab {
    pub const ALL: [SettingsTab; 9] = [
        SettingsTab::General,
        SettingsTab::Video,
        SettingsTab::Layout,
        SettingsTab::Input,
        SettingsTab::Audio,
        SettingsTab::Gameplay,
        SettingsTab::Link,
        SettingsTab::Cheats,
        SettingsTab::Tools,
    ];

    pub fn label(self) -> &'static str {
        match self {
            SettingsTab::General => "General",
            SettingsTab::Video => "Video",
            SettingsTab::Layout => "Layout",
            SettingsTab::Input => "Input",
            SettingsTab::Audio => "Audio",
            SettingsTab::Gameplay => "Gameplay",
            SettingsTab::Link => "Link",
            SettingsTab::Cheats => "Cheats",
            SettingsTab::Tools => "Tools",
        }
    }

    /// What the page is about, shown while no row is pointed at.
    fn search_labels(self) -> &'static [&'static str] {
        match self {
            Self::General => &["Games folder", "Console language", "Interface language", "Emulation", "Code path", "Graphics API", "Saves", "Import Azahar save", "Open save folder", "Data location", "Updates", "Automatic updates", "GitHub", "Title screen", "Backdrop", "Backdrop opacity"],
            Self::Video => &["Rendering", "Internal resolution", "Hardware rasterizer", "HD texture packs", "Pacing", "Frame rate", "VSync", "Frame interpolation", "Image", "Upscale filter", "Integer scaling", "Top screen aspect", "Rotation", "Stereoscopic 3D", "3D mode", "3D depth"],
            Self::Layout => &["Arrangement", "Screen layout", "Presets", "Top screen", "Show top screen", "Top size", "Top across", "Top down", "Bottom screen", "Show bottom screen", "Bottom size", "Bottom across", "Bottom down", "Reset custom layout", "Window", "Window size", "Fullscreen"],
            Self::Input => &["Speed up", "Speed", "Button", "Speed-up button", "Keyboard key", "Speed-up key", "Controller button", "DualSense", "Touchpad", "Show where the finger aims", "Background input", "Controller buttons", "Reset controller buttons", "Keyboard keys", "Reset keyboard keys"],
            Self::Audio => &["Sound", "Volume", "Mute", "Sensors", "Microphone", "Camera", "Camera picture"],
            Self::Gameplay => &["A Link Between Worlds", "Open ALBW Essentials", "ALBW Essentials", "Floating Essentials panel", "Essentials at start", "Overlay", "FPS counter", "Save states", "Slot", "Save state slot"],
            Self::Link => &["Solo & Identity", "Apply tunic colour in solo", "Nickname", "Companions & HUD", "Companion nametags", "Nametag size", "Off-screen pointers", "Companion bomb damage", "Auto-join boss arenas"],
            Self::Cheats => &["Cheats", "Open cheats folder", "Cheats folder", "Manage cheats", "Reload cheats", "Add a code"],
            Self::Tools => &["Mods", "Mods & texture packs", "Settings file", "Export settings", "Import settings", "Reset all settings", "Help", "Multiplayer rooms", "Co-op debug window", "Copy report info"],
        }
    }

    fn summary(self) -> &'static str {
        match self {
            SettingsTab::General => "Where your games live, how their code runs and where their saves are kept. The code path and graphics API apply the next time a game starts.",
            SettingsTab::Video => "How sharp the 3D is drawn, how fast frames are paced, and how the screens are scaled up to the window.",
            SettingsTab::Layout => "Arrange the two screens. Drag them in the preview below, pick a preset, or fine tune each one.",
            SettingsTab::Input => "The DualSense touchpad, controller buttons and keyboard keys. Pick a binding and press the button or key to give it.",
            SettingsTab::Audio => "Sound output, and what the console's microphone and cameras receive.",
            SettingsTab::Gameplay => "A Link Between Worlds essentials, the in-game overlay and save states.",
            SettingsTab::Link => "Choose Link's tunic colour, player name, companion nametags, off-screen pointers and co-op rules.",
            SettingsTab::Cheats => "Action Replay style codes for the running game, kept in its cheats file.",
            SettingsTab::Tools => "Mods, settings files and reports.",
        }
    }

    /// Words a search finds the page by.
    fn keywords(self) -> &'static str {
        match self {
            SettingsTab::General => "general update updates automatic github games folder library rom language code native interpreter recompiled vulkan opengl graphics api save azahar import data backdrop background title",
            SettingsTab::Video => "video resolution rasterizer gpu hardware texture packs hd fps frame rate 60 120 hz smooth vsync interpolation filter sharp pixels integer aspect 16:9 21:9 rotation 3d stereo depth",
            SettingsTab::Layout => "layout screens stacked side large top bottom custom preset cinema streamer window scale fullscreen position",
            SettingsTab::Input => "input controller gamepad dualsense ps5 touchpad buttons keyboard keys bindings background speed up fast forward turbo faster",
            SettingsTab::Audio => "audio volume mute sound microphone camera picture webcam",
            SettingsTab::Gameplay => "gameplay albw essentials overlay fps counter save state slot",
            SettingsTab::Link => "link colour color tunic dye appearance wardrobe skin costume solo customize customisation nickname nametag username pointer marker offscreen bomb friendly fire coop hud",
            SettingsTab::Cheats => "cheats codes action replay add reload folder",
            SettingsTab::Tools => "tools mods texture export import reset settings multiplayer room report",
        }
    }
}

mod notices;

/// a thin line that fades out at both ends.
fn fading_line(painter: &egui::Painter, y: f32, left: f32, right: f32, fade: f32, color: Color32) {
    let clear = Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 0);
    let row = |a: f32, b: f32| Rect::from_min_max(pos2(a, y), pos2(b, y + 1.0));
    theme::horizontal_gradient(painter, row(left, left + fade), clear, color);
    painter.rect_filled(row(left + fade, right - fade), 0.0, color);
    theme::horizontal_gradient(painter, row(right - fade, right), color, clear);
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BossBanner {
    pub peer_name: String,
    pub boss_name: String,
    pub course_name: String,
    pub arena: BossArena,
}

fn paint_boss_banner(ctx: &egui::Context, banner: &BossBanner, top: f32, actions: &mut Vec<Action>) {
    let screen = ctx.content_rect();
    let width = 520.0_f32.min(screen.width() - 24.0);
    let height = 92.0;
    let rect = Rect::from_min_size(pos2(screen.center().x - width / 2.0, top), vec2(width, height));

    egui::Area::new(Id::new("boss_banner"))
        .order(Order::Foreground)
        .fixed_pos(rect.min)
        .show(ctx, |ui| {
            ui.set_min_size(rect.size());
            ui.set_max_size(rect.size());
            let painter = ui.painter();
            let fade = (width * 0.24).min(110.0);
            let shade = theme::tint(49, 20, 6, 214);
            let clear = theme::tint(49, 20, 6, 0);
            theme::horizontal_gradient(painter, Rect::from_min_max(rect.min, pos2(rect.left() + fade, rect.bottom())), clear, shade);
            painter.rect_filled(Rect::from_min_max(pos2(rect.left() + fade, rect.top()), pos2(rect.right() - fade, rect.bottom())), 0.0, shade);
            theme::horizontal_gradient(painter, Rect::from_min_max(pos2(rect.right() - fade, rect.top()), rect.max), shade, clear);
            fading_line(painter, rect.top(), rect.left(), rect.right(), fade, theme::OCHRE_LINE);
            fading_line(painter, rect.bottom() - 1.0, rect.left(), rect.right(), fade, theme::OCHRE_LINE);

            let cx = rect.center().x;
            let label_text = tf("BOSS BATTLE  ·  {}", &[&banner.course_name.to_uppercase()]);
            let label = theme::spaced(painter, &label_text, theme::semibold(10.0), theme::OCHRE, 2.0);
            let title_text = tf("{} is fighting {}", &[&banner.peer_name, &banner.boss_name]);
            let title = theme::fit(painter, title_text, theme::display(19.0), theme::TEXT, rect.width() - 24.0);

            let mut y = rect.top() + 9.0;
            painter.galley(pos2(cx - label.size().x / 2.0, y), label.clone(), theme::OCHRE);
            y += label.size().y + 3.0;
            painter.galley(pos2(cx - title.size().x / 2.0, y), title.clone(), theme::TEXT);
            y += title.size().y + 7.0;

            let btn_rect = Rect::from_min_max(pos2(rect.left() + 16.0, y), pos2(rect.right() - 16.0, rect.bottom() - 8.0));
            let total_w = ["Join Battle  F7", "Dismiss"].iter().map(|key| {
                painter.layout_no_wrap(tr(key).into_owned(), theme::semibold(12.5), theme::TEXT).size().x
            }).sum::<f32>() + 52.0;
            let mut row = ui.new_child(UiBuilder::new().max_rect(btn_rect).layout(Layout::left_to_right(Align::Center)));
            let lead = ((btn_rect.width() - total_w) * 0.5).max(0.0);
            if lead > 0.0 {
                row.add_space(lead);
            }
            row.spacing_mut().item_spacing.x = 8.0;
            if theme::button_sized(&mut row, "Join Battle  F7", Tone::Primary, 26.0)
                .on_hover_cursor(CursorIcon::PointingHand)
                .clicked()
            {
                actions.push(Action::JoinBoss(banner.arena));
            }
            if theme::button_sized(&mut row, "Dismiss", Tone::Quiet, 26.0)
                .on_hover_cursor(CursorIcon::PointingHand)
                .clicked()
            {
                actions.push(Action::DismissBoss(banner.arena));
            }
        });
}

/// Something in the menu over a game that asks before it happens.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Confirm {
    Reset,
    Title,
    Quit,
    DeleteAdventure { id: String, name: String },
    DeleteSoloExport { id: String, name: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdventureEntryView {
    pub id: String,
    pub name: String,
    pub updated: String,
    pub empty: bool,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub enum AdventureSyncKind {
    #[default]
    Idle,
    WaitingHost,
    Downloading {
        fraction: f32,
        received_bytes: u64,
        total_bytes: u64,
    },
    Verifying,
    Synced,
    Failed(String),
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct AdventureSyncView {
    pub adventure_name: String,
    pub kind: AdventureSyncKind,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct AdventureLobbyView {
    pub adventures: Vec<AdventureEntryView>,
    pub solo_exports: Vec<AdventureEntryView>,
    pub selected_id: Option<String>,
    pub active_solo_name: Option<String>,
    pub can_continue_solo: Option<String>,
    pub personal_slots: [bool; 3],
}

/// The row pointed at in the settings, explained beside them.
struct Detail {
    title: String,
    body: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StudioDragTarget {
    Top,
    Bottom,
}

pub struct Menus {
    pub update_status: String,
    /// The menu over a running game.
    pub menu_open: bool,
    /// The cheats window, and the cheat being written in it.
    pub cheats_open: bool,
    /// whether a game runs, which the cheats belong to.
    pub game_running: bool,
    pub in_multiplayer: bool,
    /// How fast the speed-up runs the game, and the key it is on, to show.
    pub speed_up: SpeedUp,
    pub speed_key: String,
    cheat_name: String,
    cheat_code: String,
    pub settings_open: bool,
    /// The game whose own settings are open, its id and its name.
    pub game_settings: Option<(u64, String)>,
    /// The binding waiting for a key, by its place in Keys::all_mut.
    pub rebinding: Option<usize>,
    /// The controller binding waiting for a button, by its place in PadButtons::all_mut.
    pub rebinding_pad: Option<usize>,
    /// Something to tell the user, until they close it.
    pub message: Option<String>,
    /// Something to tell the user for a moment, over the game, and since when.
    pub toast: Option<(String, Instant)>,
    /// In co-op, who fell and whom a fallen player watches, over the game.
    pub(crate) life_hud: notices::LifeHud,
    /// In co-op, an active boss battle another companion entered.
    pub boss_banner: Option<BossBanner>,
    /// Until when the hint saying how to open the menu shows over the game.
    pub menu_hint_until: Option<Instant>,
    /// The slot states are saved to and loaded from, 1 to 9.
    pub slot: u8,
    /// The multiplayer window, and the password typed in it.
    pub multiplayer_open: bool,
    pub adventure_modal_open: bool,
    pub adventure_view: AdventureLobbyView,
    pub adventure_sync: Option<AdventureSyncView>,
    adventure_new_name: String,
    adventure_renaming: Option<(String, String)>,
    adventure_importing: bool,
    pub coop_debug_open: bool,
    /// The rooms found on this computer and its network, for joining one.
    pub nearby: Vec<NearbyRoom>,
    pub room_password: String,
    pub internet_tab: bool,
    pub internet_code: String,
    pub internet: Option<zakuro_core::room::online::View>,
    code_pad: bool,
    /// The icons of the games offered for Download Play.
    dlp_icons: HashMap<u64, egui::TextureHandle>,
    /// A report on the game, to copy from the message it goes with, and from no other.
    pub report: Option<(String, String)>,
    /// What is being typed into the game's keyboard, and what it asked for.
    typing: Option<(Request, String)>,
    /// The library's games to recompile once the player agrees to download a compiler for them.
    pub compiler_offer: Option<Vec<Wanted>>,
    pub touch_status: TouchStatus,
    pub enhancements_open: bool,
    pub albw_essentials_open: bool,
    pub mods_open: bool,
    pub packs: crate::packs_ui::PacksView,
    pub library_drawer_open: bool,
    pub title_selected: usize,
    pub mod_count: usize,
    pub azahar_save_status: Option<String>,
    pub settings_tab: SettingsTab,
    pub settings_search: String,
    return_to_multiplayer: bool,
    quick_tunics: bool,
    library_search: String,
    confirm: Option<Confirm>,
    /// A destructive row clicked once, waiting for a second click, and since when.
    armed: Option<(&'static str, Instant)>,
    detail: Option<Detail>,
    icons: HashMap<PathBuf, egui::TextureHandle>,
    background: Background,
}

impl Default for Menus {
    fn default() -> Self {
        Self {
            update_status: String::new(),
            menu_open: false,
            cheats_open: false,
            game_running: false,
            in_multiplayer: false,
            speed_up: SpeedUp::default(),
            speed_key: "Tab".to_owned(),
            cheat_name: String::new(),
            cheat_code: String::new(),
            settings_open: false,
            game_settings: None,
            rebinding: None,
            rebinding_pad: None,
            message: None,
            toast: None,
            life_hud: Default::default(),
            boss_banner: None,
            menu_hint_until: None,
            slot: 1,
            multiplayer_open: false,
            adventure_modal_open: false,
            adventure_view: AdventureLobbyView::default(),
            adventure_sync: None,
            adventure_new_name: String::new(),
            adventure_renaming: None,
            adventure_importing: false,
            coop_debug_open: false,
            nearby: Vec::new(),
            room_password: String::new(),
            internet_tab: false,
            internet_code: String::new(),
            internet: None,
            code_pad: false,
            dlp_icons: HashMap::new(),
            report: None,
            typing: None,
            compiler_offer: None,
            touch_status: TouchStatus::default(),
            enhancements_open: false,
            albw_essentials_open: false,
            mods_open: false,
            packs: crate::packs_ui::PacksView::default(),
            library_drawer_open: false,
            title_selected: 0,
            mod_count: 0,
            azahar_save_status: None,
            settings_tab: SettingsTab::General,
            settings_search: String::new(),
            return_to_multiplayer: false,
            quick_tunics: false,
            library_search: String::new(),
            confirm: None,
            armed: None,
            detail: None,
            icons: HashMap::new(),
            background: Background::default(),
        }
    }
}

/// The room the player is in, as the multiplayer window shows it.
pub struct RoomView {
    pub internet: bool,
    pub name: String,
    /// Where the others reach the room this program holds open, with what
    /// each address is for.
    pub addresses: Vec<(String, String)>,
    pub members: Vec<MemberView>,
    /// How many the room takes.
    pub most: usize,
    /// The port of the room this program holds open, when it is its own.
    pub port: Option<u16>,
    /// Download Play, while no game runs.
    pub download_play: Option<DlpView>,
    /// What keeps the others' Links from showing, when something does.
    pub coop_note: Option<String>,
    pub adventure: Option<AdventureSyncView>,
}

impl RoomView {
    fn hosting(&self) -> bool {
        self.port.is_some() || self.members.iter().any(|m| m.you && m.host)
    }
}

/// A room found on this computer or its network.
#[derive(Debug, Clone, PartialEq)]
pub struct NearbyRoom {
    pub name: String,
    pub address: String,
    pub members: usize,
    pub most: usize,
    pub password: bool,
}

/// A member of the room, as their card shows them.
pub struct MemberView {
    pub nickname: String,
    pub mac: [u8; 6],
    pub you: bool,
    pub host: bool,
    /// Their Link's tunic, while they play A Link Between Worlds here.
    pub colour: Option<LinkColour>,
    /// Where they are or what they do.
    pub doing: String,
    /// Their Link drawn in this world right now.
    pub drawn: bool,
    /// How their packets come, none when none are expected.
    pub signal: Option<Signal>,
    /// Whether Link can be sent next to theirs.
    pub can_join: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Signal {
    Good,
    Late,
    Lost,
}

/// The Download Play offers in the room, and where the guest is.
pub struct DlpView {
    pub offers: Vec<OfferView>,
    /// What the guest is doing, and how far along, while it takes part.
    pub doing: Option<(String, Option<f32>)>,
}

pub struct OfferView {
    pub child: u64,
    pub title: String,
    pub host: String,
    /// RGBA, ICON_SIZE square.
    pub icon: Option<Vec<u8>>,
    pub guests: u8,
    pub most: u8,
    /// Why the player can't take part, when they can't.
    pub blocked: Option<String>,
}

/// The picture behind the title screen, decoded away from the interface.
#[derive(Default)]
struct Background {
    /// The file shown or being read.
    path: Option<PathBuf>,
    texture: Option<egui::TextureHandle>,
    loading: Option<Receiver<Result<egui::ColorImage, String>>>,
}

/// The longest side a background is kept at, bigger ones are scaled down.
const BACKGROUND_SIDE: u32 = 2560;

impl Background {
    /// The texture for path, starting to read it when it changed, none until it is ready or when there is no picture.
    fn get(&mut self, ctx: &egui::Context, path: Option<&Path>) -> Result<Option<&egui::TextureHandle>, String> {
        if self.path.as_deref() != path {
            self.path = path.map(Path::to_owned);
            self.texture = None;
            self.loading = path.map(|path| {
                let (send, receive) = channel();
                let path = path.to_owned();
                std::thread::spawn(move || {
                    let _ = send.send(decode(&path));
                });
                receive
            });
        }
        if let Some(receive) = &self.loading {
            match receive.try_recv() {
                Ok(image) => {
                    self.loading = None;
                    self.texture = Some(ctx.load_texture("library background", image?, egui::TextureOptions::LINEAR));
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => ctx.request_repaint(),
                Err(std::sync::mpsc::TryRecvError::Disconnected) => self.loading = None,
            }
        }
        Ok(self.texture.as_ref())
    }
}

fn decode(path: &Path) -> Result<egui::ColorImage, String> {
    let image = image::open(path).map_err(|error| tf("Cannot open {} ({})", &[&path.display(), &error]))?;
    let image = if image.width().max(image.height()) > BACKGROUND_SIDE {
        image.resize(BACKGROUND_SIDE, BACKGROUND_SIDE, image::imageops::FilterType::Triangle)
    } else {
        image
    };
    let rgba = image.to_rgba8();
    Ok(egui::ColorImage::from_rgba_unmultiplied([rgba.width() as usize, rgba.height() as usize], rgba.as_raw()))
}

/// The part of a picture that fills an area without stretching it, cutting off what sticks out on either side.
fn cover(area: Vec2, picture: [usize; 2]) -> Rect {
    let (width, height) = (picture[0].max(1) as f32, picture[1].max(1) as f32);
    let area_ratio = area.x / area.y.max(1.0);
    let picture_ratio = width / height;
    if area_ratio > picture_ratio {
        let shown = picture_ratio / area_ratio;
        Rect::from_min_max(Pos2::new(0.0, (1.0 - shown) / 2.0), Pos2::new(1.0, (1.0 + shown) / 2.0))
    } else {
        let shown = area_ratio / picture_ratio;
        Rect::from_min_max(Pos2::new((1.0 - shown) / 2.0, 0.0), Pos2::new((1.0 + shown) / 2.0, 1.0))
    }
}


const RESOLUTIONS: [(u32, &str); 8] = [
    (1, "1x  Native"),
    (2, "2x  800 x 480"),
    (3, "3x  1200 x 720"),
    (4, "4x  1600 x 960"),
    (5, "5x  2000 x 1200"),
    (6, "6x  2400 x 1440"),
    (7, "7x  2800 x 1680"),
    (8, "8x  3200 x 1920"),
];

fn fps_short(target: FpsTarget) -> &'static str {
    match target {
        FpsTarget::Native60 => "60 FPS",
        FpsTarget::Hz120 => "120 FPS",
    }
}

fn layout_short(layout: Screens) -> &'static str {
    match layout {
        Screens::Stacked => "Stacked",
        Screens::SideBySide => "Side by side",
        Screens::TopOnly => "Top only",
        Screens::BottomOnly => "Bottom only",
        Screens::LargeTop => "Large top",
        Screens::Custom => "Custom",
    }
}

fn touchpad_short(mode: TouchpadMode) -> &'static str {
    match mode {
        TouchpadMode::Off => "Off",
        TouchpadMode::ClickToTouch => "Press to touch",
        TouchpadMode::DirectTouch => "Finger touch",
    }
}

fn options<T: Copy>(all: &[T], name: impl Fn(T) -> &'static str) -> Vec<(T, &'static str)> {
    all.iter().map(|&value| (value, name(value))).collect()
}

fn debug_row(ui: &mut Ui, label: &str, value: &str, color: Color32) {
    ui.label(RichText::new(tr(label).as_ref()).font(theme::regular(12.0)).color(theme::TEXT_DIM));
    ui.label(RichText::new(value).font(theme::mono(11.5)).color(color));
    ui.end_row();
}

fn debug_toggle_tile(ui: &mut Ui, width: f32, label: &str, hint: &str, value: &mut bool) -> egui::Response {
    let (rect, mut response) = ui.allocate_exact_size(vec2(width, 28.0), Sense::click());
    if response.clicked() {
        *value = !*value;
        response.mark_changed();
    }
    if response.gained_focus() {
        response.scroll_to_me(None);
    }
    let focused = response.has_focus();
    let hot = response.hovered() || focused;
    let fill = if hot { theme::RAISED_HOVER } else { theme::RAISED };
    let stroke = if focused {
        Stroke::new(1.0, theme::OCHRE)
    } else if hot {
        Stroke::new(1.0, theme::OCHRE_LINE)
    } else {
        Stroke::new(1.0, theme::LINE)
    };
    let painter = ui.painter();
    painter.rect(rect, CornerRadius::same(theme::RADIUS), fill, stroke, StrokeKind::Inside);

    let text_color = if *value || hot { theme::TEXT } else { Color32::from_rgb(214, 205, 190) };
    let galley = painter.layout_no_wrap(tr(label).into_owned(), theme::regular(12.5), text_color);
    painter.galley(pos2(rect.left() + 10.0, rect.center().y - galley.size().y / 2.0), galley, text_color);

    let t = ui.ctx().animate_bool_with_time(response.id, *value, 0.15);
    let switch = Rect::from_min_size(pos2(rect.right() - 40.0, rect.center().y - 8.5), vec2(30.0, 17.0));
    theme::paint_switch(painter, switch, t);

    response.on_hover_cursor(CursorIcon::PointingHand).on_hover_text(tr(hint).as_ref())
}

fn magic_label(word: u32) -> String {
    let bytes = word.to_le_bytes();
    if bytes.iter().all(|b| b.is_ascii_graphic()) {
        String::from_utf8_lossy(&bytes).into_owned()
    } else {
        "—".to_owned()
    }
}

fn held_status_label(status: u16) -> &'static str {
    crate::i18n::lookup(crate::i18n::current(), match status {
        0 => "none",
        1 => "drawn",
        2 => "hidden",
        3 => "unloaded",
        5..=7 => "build fail",
        _ => "other",
    })
}

impl Menus {
    /// Whether something is open that stops the game while it is.
    pub fn over_game(&self) -> bool {
        self.menu_open || self.settings_open || self.mods_open || self.albw_essentials_open || self.game_settings.is_some() || self.adventure_modal_open
    }

    /// Shows the hint saying how to open the menu over the game for a few seconds.
    pub fn show_menu_hint(&mut self) {
        self.menu_hint_until = Some(Instant::now() + Duration::from_secs(4));
    }

    pub(crate) fn close_ingame_submodals(&mut self) {
        self.settings_open = false;
        self.quick_tunics = false;
        self.return_to_multiplayer = false;
        self.mods_open = false;
        self.albw_essentials_open = false;
        self.multiplayer_open = false;
        self.adventure_modal_open = false;
        self.adventure_renaming = None;
        self.adventure_importing = false;
        self.cheats_open = false;
        self.game_settings = None;
    }

    pub(crate) fn back_in_menu(&mut self) {
        if self.adventure_modal_open {
            self.adventure_modal_open = false;
            self.adventure_renaming = None;
            self.adventure_importing = false;
            return;
        }
        let back_to_room = self.settings_open && self.return_to_multiplayer;
        self.close_ingame_submodals();
        self.multiplayer_open = back_to_room;
    }

    fn has_foreground_dialog(&self) -> bool {
        self.confirm.is_some()
            || self.message.is_some()
            || self.compiler_offer.is_some()
            || self.cheats_open
            || self.multiplayer_open
            || self.adventure_modal_open
    }

    pub fn title_modal_open(&self) -> bool {
        self.settings_open
            || self.mods_open
            || self.library_drawer_open
            || self.multiplayer_open
            || self.adventure_modal_open
            || self.cheats_open
            || self.game_settings.is_some()
            || self.confirm.is_some()
            || self.message.is_some()
            || self.compiler_offer.is_some()
    }

    /// Closes the window on top of the title screen, for Escape.
    fn close_top_title_modal(&mut self) {
        if self.confirm.is_some() || self.message.is_some() || self.compiler_offer.is_some() || self.rebinding.is_some() || self.rebinding_pad.is_some() {
            return;
        }
        if self.game_settings.is_some() {
            self.game_settings = None;
        } else if self.coop_debug_open {
            self.coop_debug_open = false;
        } else if self.adventure_modal_open {
            self.adventure_modal_open = false;
            self.adventure_renaming = None;
            self.adventure_importing = false;
        } else if self.multiplayer_open {
            self.multiplayer_open = false;
        } else if self.cheats_open {
            self.cheats_open = false;
        } else if self.mods_open {
            self.mods_open = false;
        } else if self.settings_open {
            self.settings_open = false;
            self.quick_tunics = false;
            self.multiplayer_open = self.return_to_multiplayer;
            self.return_to_multiplayer = false;
        } else if self.library_drawer_open {
            self.library_drawer_open = false;
        }
    }

    fn game_icon(&mut self, ctx: &egui::Context, game: &Game) -> Option<egui::TextureHandle> {
        let pixels = game.icon.as_ref()?;
        let texture = self.icons.entry(game.path.clone()).or_insert_with(|| {
            let image = egui::ColorImage::from_rgba_unmultiplied([ICON_SIZE, ICON_SIZE], pixels);
            ctx.load_texture(game.path.display().to_string(), image, egui::TextureOptions::LINEAR)
        });
        Some(texture.clone())
    }

    fn open_tunics(&mut self, ctx: &egui::Context, return_to_multiplayer: bool) {
        self.multiplayer_open = false;
        self.settings_tab = SettingsTab::Link;
        self.settings_search.clear();
        self.settings_open = true;
        self.return_to_multiplayer = return_to_multiplayer;
        self.quick_tunics = true;
        theme::request_focus_first(ctx);
    }

    /// The title screen.
    pub fn library(&mut self, ui: &mut Ui, library: &Library, settings: &Settings, jobs: &[Job], waiting: &[Wanted]) -> Vec<Action> {
        let mut actions = Vec::new();
        if library.changed {
            self.icons.clear();
        }
        let custom_bg = match self.background.get(ui.ctx(), settings.background.as_deref()) {
            Ok(texture) => texture.map(|texture| (texture.id(), texture.size())),
            Err(error) => {
                self.message = Some(error);
                None
            }
        };
        let primary = library.games.iter().find(|g| g.program_id == ALBW_EUR_PROGRAM_ID).or_else(|| library.games.first());
        let modal_open = self.title_modal_open();
        if modal_open && ui.input(|input| input.key_pressed(Key::Escape)) {
            self.close_top_title_modal();
        }

        let modded = library.games.iter().filter(|g| g.modded).count();
        let mods_badge = self.mod_count.max(modded);

        egui::CentralPanel::default().frame(egui::Frame::new().fill(theme::INK)).show(ui, |ui| {
            let area = ui.max_rect();
            let painter = ui.painter_at(area);

            let backdrop = theme::backdrop(ui.ctx());
            let (bg_id, bg_size) = custom_bg.unwrap_or_else(|| (backdrop.id(), backdrop.size()));
            let alpha = if custom_bg.is_some() { (settings.background_opacity.clamp(0.15, 1.0) * 255.0).round() as u8 } else { 255 };
            painter.image(bg_id, area, cover(area.size(), bg_size), Color32::from_white_alpha(alpha));
            theme::vertical_gradient(&painter, area, theme::tint(56, 23, 8, 70), theme::tint(27, 8, 6, 201));
            let pad_x = (area.width() * 0.037).clamp(16.0, 60.0);
            let cx = area.center().x;
            let unit = (area.height() / 720.0).clamp(0.65, 1.35);
            let item_width = (376.0 * unit).min(area.width() - 36.0).max(244.0);
            let item_height = 51.0 * unit;
            let gap = 9.0 * unit;
            let compact = area.height() < 505.0;
            let has_footer = area.height() >= 465.0 && area.width() > 560.0;
            let bottom = area.bottom() - if has_footer { 76.0 } else { 6.0 };
            let header_height = if compact { 92.0 } else { 227.0 * unit };
            let stack = header_height + 5.0 * (item_height + gap) + 32.0;
            let top = area.top() + ((bottom - area.top() - stack) * 0.5).max(0.0);
            let item_top = top + header_height;
            let title_size = (68.0 * unit).min(item_width * 0.2);
            let title_y = item_top - title_size * 1.24;
            if !compact {
                royal::crest(&painter, pos2(cx, top + unit * 52.0), unit * 105.0);
            }
            let title = theme::spaced(&painter, theme::APP_NAME, theme::wordmark(title_size), theme::OCHRE_BRIGHT, title_size * 0.075);
            let at = pos2(cx - title.size().x * 0.5, title_y - title.size().y * 0.5 + title_size * 0.085);
            painter.galley_with_override_text_color(at + vec2(0.0, 3.0), title.clone(), theme::INK);
            painter.galley(at, title, theme::OCHRE_BRIGHT);
            let subtitle = if primary.is_some_and(|game| game.program_id == ALBW_EUR_PROGRAM_ID) { "A Link Between Worlds" } else { theme::APP_TAGLINE };
            let subtitle_size = (21.0 * unit).max(15.0);
            let line_y = item_top - subtitle_size * 1.52;
            let subtitle = painter.layout_no_wrap(tr(subtitle).into_owned(), theme::display_italic(subtitle_size), theme::TEXT);
            let side = subtitle.size().x * 0.5 + 13.0;
            let ink = pos2(cx - subtitle.size().x * 0.5, line_y - subtitle.size().y * 0.5 + theme::serif_nudge(subtitle_size));
            painter.galley_with_override_text_color(ink + vec2(0.0, 1.5), subtitle.clone(), theme::INK);
            painter.galley(ink, subtitle, theme::TEXT);
            for sign in [-1.0, 1.0] {
                painter.line_segment([pos2(cx + sign * side, line_y), pos2(cx + sign * item_width * 0.48, line_y)], Stroke::new(1.0, theme::OCHRE_LINE));
            }
            let items = [
                ("Play", None),
                ("Multiplayer", None),
                ("Tunics", None),
                ("Settings", None),
                ("Mods", (mods_badge > 0).then_some(mods_badge)),
                ("Library", (library.games.len() > 1).then_some(library.games.len())),
                ("Quit", None),
            ];
            let count = items.len();
            let mut trigger = None;
            if !modal_open {
                ui.input(|input| {
                    if input.key_pressed(Key::ArrowUp) || input.key_pressed(Key::W) {
                        self.title_selected = (self.title_selected + count - 1) % count;
                    }
                    if input.key_pressed(Key::ArrowDown) || input.key_pressed(Key::S) {
                        self.title_selected = (self.title_selected + 1) % count;
                    }
                    if self.title_selected >= 4 {
                        let step = usize::from(input.key_pressed(Key::ArrowRight)) + 2 * usize::from(input.key_pressed(Key::ArrowLeft));
                        self.title_selected = 4 + (self.title_selected - 4 + step) % 3;
                    }
                    if input.key_pressed(Key::Enter) || input.key_pressed(Key::Space) {
                        trigger = Some(self.title_selected);
                    }
                });
            }
            self.title_selected = self.title_selected.min(count - 1);

            // Four primary actions, with library tools and Quit on a smaller rail.
            let left = cx - item_width / 2.0;
            let tool_width = (item_width - 2.0 * gap) / 3.0;
            for (index, (label, badge)) in items.iter().enumerate() {
                let utility = index >= 4;
                let x = if utility { left + (index - 4) as f32 * (tool_width + gap) } else { left };
                let y = item_top + index.min(4) as f32 * (item_height + gap);
                let size = if utility { vec2(tool_width, item_height * 0.78) } else { vec2(item_width, item_height) };
                let rect = Rect::from_min_size(pos2(x, y), size);
                let response = ui.interact(rect, Id::new(("title item", index)), if modal_open { Sense::hover() } else { Sense::CLICK });
                if !modal_open && response.hovered() {
                    if ui.input(|input| input.pointer.delta() != Vec2::ZERO) {
                        self.title_selected = index;
                    }
                    ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                }
                if !modal_open && response.clicked() {
                    self.title_selected = index;
                    trigger = Some(index);
                }
                let active = self.title_selected == index;
                let glow = ui.ctx().animate_bool_with_time(response.id.with("glow"), active, 0.14);
                let plaque = rect.expand2(vec2(if utility { 0.0 } else { 5.0 * glow }, 0.0));
                royal::button(&painter, plaque, if active { Tone::Primary } else { Tone::Secondary }, active, response.is_pointer_button_down_on());
                let color = if active { theme::INK } else { theme::TEXT };
                let size = if utility { (15.5 * unit).max(12.0) } else { (22.0 * unit).max(16.0) };
                let label = tr(label);
            let text = badge.map_or_else(|| label.to_string(), |n| format!("{label}  {n}"));
                let galley = theme::fit(&painter, text, theme::semibold(size), color, rect.width() - 12.0 - if utility { 0.0 } else { size * 1.55 });
                let icon = if utility { 0.0 } else { size * 1.55 };
                let origin = rect.center() - (galley.size() + vec2(icon, 0.0)) / 2.0;
                let at = pos2(origin.x + size * 0.52, rect.center().y);
                match index {
                    0 => {
                        let triangle = vec![at + vec2(-0.3, -0.42) * size, at + vec2(0.38, 0.0) * size, at + vec2(-0.3, 0.42) * size];
                        painter.add(egui::Shape::convex_polygon(triangle, color, Stroke::NONE));
                    }
                    1 => royal::glyph(&painter, at, size * 1.15, royal::Glyph::Players, color),
                    2 => royal::glyph(&painter, at, size * 1.15, royal::Glyph::Shirt, color),
                    3 => royal::glyph(&painter, at, size * 1.15, royal::Glyph::Settings, color),
                    _ => {}
                }
                painter.galley(origin + vec2(icon, 0.0), galley, color);
            }

            let caption_rect = Rect::from_center_size(pos2(cx, item_top + 5.0 * (item_height + gap) + 9.0), vec2((area.width() - 30.0).min(510.0), 26.0));
            let mut caption_ui = ui.new_child(UiBuilder::new().max_rect(caption_rect).layout(Layout::left_to_right(Align::Center)));
            caption_ui.add_enabled_ui(!modal_open, |ui| self.play_caption(ui, primary, settings, jobs, waiting, &mut actions));

            if let Some(chosen) = trigger {
                match chosen {
                    0 => match primary {
                        Some(game) => match &game.problem {
                            Some(problem) => self.message = Some(crate::library::problem_text(problem)),
                            None => actions.push(Action::Play(game.path.clone())),
                        },
                        None if settings.games.is_none() => actions.push(Action::ChooseFolder),
                        None => self.library_drawer_open = true,
                    },
                    1 => self.multiplayer_open = true,
                    2 => self.open_tunics(ui.ctx(), false),
                    3 => {
                        if self.settings_tab == SettingsTab::Link {
                            self.settings_tab = SettingsTab::General;
                        }
                        self.settings_open = true;
                    }
                    4 => self.mods_open = true,
                    5 => self.library_drawer_open = true,
                    _ => actions.push(Action::Quit),
                }
            }

            if has_footer {
                let footer = Rect::from_min_max(pos2(area.left() + pad_x, area.bottom() - 62.0), pos2(area.right() - pad_x, area.bottom() - 18.0));
                let (status, status_color, detail) = if library.is_scanning() {
                    ("Scanning games…".to_owned(), theme::OCHRE, String::new())
                } else if let Some(game) = primary {
                    let region = if game.program_id == ALBW_EUR_PROGRAM_ID { "Nintendo 3DS  ·  EUR" } else { "Nintendo 3DS" };
                    match (&game.problem, game.recompiled) {
                        (Some(_), _) => ("Game can't start".to_owned(), theme::BAD, format!("{region}  ·  {}", tr("See Library"))),
                        (None, true) => ("Ready".to_owned(), theme::GOOD, format!("{region}  ·  {:016X}", game.program_id)),
                        (None, false) => ("Ready  ·  not recompiled".to_owned(), theme::OCHRE, format!("{region}  ·  {:016X}", game.program_id)),
                    }
                } else if settings.games.is_none() {
                    (tr("No games folder").into_owned(), theme::OCHRE, tr("Press Play to choose one").into_owned())
                } else {
                    (tr("No games found").into_owned(), theme::OCHRE, tr("Decrypted .3ds, .cci or .cia files are needed").into_owned())
                };
                let mut left = ui.new_child(UiBuilder::new().max_rect(footer).layout(Layout::top_down(Align::Min)));
                left.spacing_mut().item_spacing.y = 3.0;
                let lib_status = theme::status(&mut left, &status, status_color);
                if !modal_open && lib_status.interact(Sense::CLICK).clicked() {
                    self.library_drawer_open = true;
                }
                if !detail.is_empty() {
                    left.label(RichText::new(detail).font(theme::regular(12.0)).color(theme::TEXT_FAINT));
                }

                let mut right = ui.new_child(UiBuilder::new().max_rect(footer).layout(Layout::top_down(Align::Max)));
                right.spacing_mut().item_spacing.y = 3.0;
                let (pad_text, pad_color) = if self.touch_status.connected { ("DualSense connected", theme::GOOD) } else { ("Keyboard  ·  no DualSense", theme::TEXT_DIM) };
                let pad_response = theme::status(&mut right, pad_text, pad_color);
                if !modal_open && pad_response.interact(Sense::CLICK).on_hover_cursor(CursorIcon::PointingHand).clicked() {
                    self.settings_tab = SettingsTab::Input;
                    self.settings_open = true;
                }
                right.label(RichText::new(format!("{} {}", theme::APP_NAME, theme::APP_VERSION)).font(theme::regular(12.0)).color(theme::TEXT_FAINT));
            }
            if modal_open {
                ui.painter().rect_filled(area, CornerRadius::ZERO, theme::SCRIM);
            }
        });

        if self.library_drawer_open {
            self.library_modal(ui.ctx(), library, settings, jobs, waiting, &mut actions);
        }
        actions
    }

    /// The line under Play: what Play starts, or how recompiling it goes.
    fn play_caption(&mut self, ui: &mut Ui, primary: Option<&Game>, settings: &Settings, jobs: &[Job], waiting: &[Wanted], actions: &mut Vec<Action>) {
        let dim = |text: String| RichText::new(text).font(theme::regular(12.5)).color(theme::TEXT_DIM);
        if let Some(job) = jobs.iter().find(|job| !job.stage().finished()) {
            theme::progress_bar(ui, job.stage().fraction(), 120.0);
            ui.label(dim(progress_text(job)));
            if theme::button_sized(ui, "Cancel", Tone::Quiet, 22.0).clicked() {
                actions.push(Action::CancelRecompile(job.program_id));
            }
            ui.ctx().request_repaint_after(Duration::from_millis(250));
            return;
        }
        if !waiting.is_empty() {
            ui.label(dim(tf("{} waiting to recompile", &[&waiting.len()])));
            if theme::button_sized(ui, "Cancel", Tone::Quiet, 22.0).clicked() {
                actions.push(Action::CancelWaiting);
            }
            return;
        }
        match primary {
            Some(game) if game.problem.is_none() => {
                let name = if game.program_id == ALBW_EUR_PROGRAM_ID { "A Link Between Worlds".to_owned() } else { game.name.clone() };
                let mode = match (game.recompiled, settings.recompiled) {
                    (true, true) if game.outdated => "native, out of date",
                    (true, true) => "Native",
                    (_, false) => "Interpreter",
                    (false, true) => "interpreter until recompiled",
                };
                let mode = tr(mode);
                if game.recompiled && !game.outdated {
                    let caption = if game.program_id == ALBW_EUR_PROGRAM_ID {
                        if settings.recompiled { tr("Native PC Port").into_owned() } else { tr("Interpreter").into_owned() }
                    } else {
                        format!("{name}  ·  {mode}")
                    };
                    let caption = theme::fit(ui.painter(), caption, theme::semibold(13.0), theme::TEXT, ui.max_rect().width());
                    let at = ui.max_rect().center() - caption.size() * 0.5;
                    ui.painter().galley_with_override_text_color(at + vec2(0.0, 1.0), caption.clone(), theme::INK);
                    ui.painter().galley(at, caption, theme::TEXT);
                } else {
                    let button = ui.painter().layout_no_wrap(tr("Recompile").into_owned(), theme::semibold(12.5), theme::TEXT);
                    let space = (ui.available_width() - button.size().x - 32.0).max(1.0);
                    let full = format!("{name}  ·  {mode}");
                    let galley = theme::fit(ui.painter(), full.clone(), theme::regular(12.5), theme::TEXT_DIM, space);
                    let (rect, response) = ui.allocate_exact_size(galley.size(), Sense::hover());
                    ui.painter().galley(rect.min, galley, theme::TEXT_DIM);
                    response.on_hover_text(full);
                }
                if (!game.recompiled || game.outdated) && theme::button_sized(ui, "Recompile", Tone::Quiet, 22.0).clicked() {
                    actions.push(Action::Recompile(vec![game.wanted()]));
                }
            }
            Some(_) => {
                ui.label(dim(tr("Open the library to see why it can't start").into_owned()));
            }
            None if settings.games.is_none() => {
                ui.label(dim(tr("Choose the folder with your game").into_owned()));
            }
            None => {
                ui.label(dim(tr("No game in the folder yet").into_owned()));
            }
        }
    }

    fn library_modal(&mut self, ctx: &egui::Context, library: &Library, settings: &Settings, jobs: &[Job], waiting: &[Wanted], actions: &mut Vec<Action>) {
        let mut closed = false;
        let height = (154.0 + library.games.len().clamp(1, 4) as f32 * 112.0).min(600.0);
        let popup = theme::modal(ctx, "library_drawer_modal", vec2(860.0, height), 0.0, |ui| {
            let mut tab = 0u8;
            let count = tf("Games: {}", &[&library.games.len()]);
            closed = theme::tab_bar(ui, &[(0u8, "Library")], &mut tab, |ui| {
                theme::chip(ui, &count, theme::TEXT_DIM);
            });
            egui::Frame::new().inner_margin(Margin { left: 18, right: 18, top: 14, bottom: 14 }).show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    let folder = settings.games.as_ref().map(|f| f.display().to_string()).unwrap_or_else(|| tr("No folder chosen").into_owned());
                    ui.add(egui::TextEdit::singleline(&mut self.library_search).hint_text(RichText::new(tr("Search games").as_ref()).color(theme::TEXT_FAINT)).desired_width((ui.available_width() * 0.25).min(200.0)).margin(Margin::symmetric(10, 6)));
                    ui.with_layout(Layout::right_to_left(Align::Center).with_main_wrap(true), |ui| {
                        let outdated = idle(library.games.iter().filter(|game| game.outdated).map(Game::wanted), jobs, waiting);
                        if !outdated.is_empty() && theme::button(ui, &tf("Recompile outdated ({})", &[&outdated.len()]), Tone::Secondary).clicked() {
                            actions.push(Action::Recompile(outdated));
                        }
                        if ui.add_enabled_ui(settings.games.is_some(), |ui| theme::button(ui, "Rescan", Tone::Secondary)).inner.clicked() {
                            actions.push(Action::Rescan);
                        }
                        if theme::button(ui, "Choose folder", Tone::Secondary).clicked() {
                            actions.push(Action::ChooseFolder);
                        }
                        ui.add(egui::Label::new(RichText::new(folder).font(theme::mono(11.5)).color(theme::TEXT_FAINT)).truncate());
                    });
                });
                ui.add_space(10.0);
                egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                    if library.games.is_empty() {
                        ui.add_space(30.0);
                        ui.vertical_centered(|ui| {
                            ui.label(RichText::new(tr("No games here yet").as_ref()).font(theme::semibold(15.0)).color(theme::TEXT));
                            ui.label(RichText::new(tr("Put a decrypted .3ds, .cci, .cxi or .cia of your own cartridge in the folder, then rescan.").as_ref()).color(theme::TEXT_DIM));
                        });
                        return;
                    }
                    let query = self.library_search.trim().to_lowercase();
                    for game in &library.games {
                        if !query.is_empty() {
                            let id = format!("{:016x}", game.program_id);
                            if !game.name.to_lowercase().contains(&query) && !game.publisher.to_lowercase().contains(&query) && !id.contains(&query) {
                                continue;
                            }
                        }
                        self.game_card(ui, game, settings, jobs, waiting, actions);
                        ui.add_space(8.0);
                    }
                });
            });
        });
        if closed || (popup.dismissed && !self.settings_open && self.game_settings.is_none() && !self.mods_open && !self.albw_essentials_open && !self.has_foreground_dialog()) {
            self.library_drawer_open = false;
        }
    }

    fn game_card(&mut self, ui: &mut Ui, game: &Game, settings: &Settings, jobs: &[Job], waiting: &[Wanted], actions: &mut Vec<Action>) {
        let job = jobs.iter().find(|job| job.program_id == game.program_id);
        let icon = self.game_icon(ui.ctx(), game);
        theme::card_frame().show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 12.0;
                let (icon_rect, _) = ui.allocate_exact_size(Vec2::splat(52.0), Sense::hover());
                match &icon {
                    Some(texture) => {
                        egui::Image::new(texture).corner_radius(8.0).paint_at(ui, icon_rect);
                    }
                    None => {
                        royal::glyph(ui.painter(), icon_rect.center(), 36.0, royal::Glyph::Book, theme::OCHRE);
                    }
                }
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 3.0;
                    ui.label(RichText::new(&game.name).font(theme::semibold(15.0)).color(theme::TEXT));
                    let mut sub = game.publisher.clone();
                    if !sub.is_empty() {
                        sub.push_str("  ·  ");
                    }
                    sub.push_str(&format!("{:016X}", game.program_id));
                    ui.label(RichText::new(sub).font(theme::regular(12.0)).color(theme::TEXT_FAINT));
                    if let Some(problem) = &game.problem {
                        ui.add(egui::Label::new(RichText::new(crate::library::problem_text(problem)).color(theme::BAD)).wrap());
                        return;
                    }
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        if game.outdated {
                            theme::chip(ui, "Out of date", theme::OCHRE);
                        } else if game.recompiled {
                            theme::chip(ui, "Native", theme::GOOD);
                        } else {
                            theme::chip(ui, "Interpreter", theme::TEXT_DIM);
                        }
                        if game.modded {
                            theme::chip(ui, "Mods", theme::VIOLET_BRIGHT);
                        }
                        if settings.has_own(game.program_id) {
                            theme::chip(ui, "Own settings", theme::VIOLET_BRIGHT);
                        }
                        if let Some(update) = &game.update {
                            theme::chip(ui, &tf("Update {}", &[&zakuro_fs::version_name(update.version)]), theme::TEXT_DIM);
                        }
                        if !game.dlc.is_empty() {
                            theme::chip(ui, "DLC", theme::TEXT_DIM);
                        }
                    });
                });
                if game.problem.is_some() {
                    return;
                }
                ui.with_layout(Layout::right_to_left(Align::Center).with_main_wrap(true), |ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    let play = theme::button_sized(ui, "Play", Tone::Primary, 32.0);
                    if theme::take_focus_request(ui.ctx()) {
                        play.request_focus();
                    }
                    if play.clicked() {
                        self.library_drawer_open = false;
                        actions.push(Action::Play(game.path.clone()));
                    }
                    match job {
                        Some(job) if !job.stage().finished() => {
                            if theme::button(ui, "Cancel", Tone::Quiet).clicked() {
                                actions.push(Action::CancelRecompile(job.program_id));
                            }
                            ui.vertical(|ui| {
                                ui.label(RichText::new(progress_text(job)).font(theme::regular(12.0)).color(theme::TEXT_DIM));
                                theme::progress_bar(ui, job.stage().fraction(), 140.0);
                            });
                        }
                        _ if waiting.iter().any(|wanted| wanted.program_id == game.program_id) => {
                            if theme::button(ui, "Cancel", Tone::Quiet).clicked() {
                                actions.push(Action::CancelRecompile(game.program_id));
                            }
                            ui.label(RichText::new(tr("Waiting to recompile").as_ref()).color(theme::TEXT_DIM));
                        }
                        _ => {
                            let label = if game.recompiled { "Recompile again" } else { "Recompile" };
                            if theme::button(ui, label, Tone::Secondary).on_hover_text(tr("Turn the game's code into native C with 3dsrecomp.").as_ref()).clicked() {
                                actions.push(Action::Recompile(vec![game.wanted()]));
                            }
                            if let Some(Stage::Failed(error)) = job.map(Job::stage) {
                                ui.label(RichText::new(tf("Failed: {}", &[&tr(&error)])).color(theme::BAD));
                            }
                        }
                    }
                    if theme::button(ui, "Mods", Tone::Quiet).clicked() {
                        actions.push(Action::Mods(game.program_id));
                    }
                    if theme::button(ui, "Settings", Tone::Quiet).clicked() {
                        self.game_settings = Some((game.program_id, game.name.clone()));
                    }
                });
            });
        });
    }

    /// What goes over a running game: hints, notices, the FPS counter, and the menu with its bar along the top.
    #[allow(clippy::too_many_arguments)]
    pub fn game(&mut self, ui: &mut Ui, name: &str, program_id: Option<u64>, fps: Option<f32>, recompiled: bool, fast: bool, jobs: &[Job], waiting: usize, saved: Option<&str>) -> Vec<Action> {
        let mut actions = Vec::new();
        let ctx = ui.ctx().clone();
        let top = if self.menu_open { TOP_BAR_HEIGHT + 12.0 } else { 14.0 };

        let now = Instant::now();
        if !self.menu_open && !self.life_hud.hidden() {
            if let Some(banner) = &self.boss_banner {
                paint_boss_banner(&ctx, banner, top, &mut actions);
            }
        }
        // One slot for short messages. An action takes priority over the startup hint.
        if self.toast.as_ref().is_some_and(|(_, since)| now.duration_since(*since).as_secs_f32() >= 3.0) {
            self.toast = None;
        }
        if self.menu_open || !self.life_hud.hidden() {
            if let Some((text, since)) = &self.toast {
                let age = now.duration_since(*since).as_secs_f32();
                notices::toast(&ctx, &tr(text), (self.menu_open || (self.life_hud.active() && self.boss_banner.is_none())).then_some(top), age, 3.0 - age);
                self.menu_hint_until = None;
            } else if let Some(until) = self.menu_hint_until {
                if self.menu_open || self.life_hud.active() || now >= until {
                    self.menu_hint_until = None;
                } else {
                    let left = until.duration_since(now).as_secs_f32();
                    notices::toast(&ctx, &format!("{}   F1 / Home", tr("Menu")), None, 4.0 - left, left);
                }
            }
        }

        if !self.menu_open {
            notices::performance_hud(&ctx, top, fps, fast.then_some(self.speed_up));
        }

        // Keep the slide and pointer coordinates on the same transform. Reset it
        // when closed so another dialog can never inherit a partial transition.
        let progress = ctx.animate_bool_with_time(Id::new("fresc menu slide"), self.menu_open, 0.26);
        let travel = if self.menu_open { (1.0 - progress).powi(3) } else { 0.0 };
        let slide = |height: f32| egui::emath::TSTransform::from_translation(vec2(0.0, -height * travel));
        ctx.set_transform_layer(egui::LayerId::new(Order::Foreground, Id::new("fresc_top_bar")), slide(TOP_BAR_HEIGHT));
        ctx.set_transform_layer(egui::LayerId::new(Order::Middle, Id::new("pause_menu")), slide(ctx.content_rect().height()));
        if !self.menu_open {
            self.confirm = None;
            return actions;
        }

        let screen = ctx.content_rect();
        egui::Area::new(Id::new("pause_dimmer")).order(Order::Background).fixed_pos(Pos2::ZERO).interactable(false).show(&ctx, |ui| {
            let opacity = if (self.quick_tunics && self.settings_open) || (self.mods_open && self.packs.tab == 0) { 46.0 } else { 118.0 };
            ui.painter().rect_filled(screen, CornerRadius::ZERO, theme::tint(26, 11, 5, (opacity * (1.0 - travel)) as u8));
        });

        self.top_bar(&ctx, &mut actions);

        let sub_open = self.settings_open || self.mods_open || self.albw_essentials_open || self.multiplayer_open || self.cheats_open || self.game_settings.is_some();
        if !sub_open {
            self.session_modal(&ctx, name, program_id, fps, recompiled, jobs, waiting, saved, &mut actions);
        }
        if let Some(confirm) = self.confirm.clone() {
            self.confirm_dialog(&ctx, confirm, &mut actions);
        }
        actions
    }

    fn top_bar(&mut self, ctx: &egui::Context, actions: &mut Vec<Action>) {
        let screen = ctx.content_rect();
        egui::Area::new(Id::new("fresc_top_bar")).order(Order::Foreground).fixed_pos(screen.min).show(ctx, |ui| {
            let bar = Rect::from_min_size(screen.min, vec2(screen.width(), TOP_BAR_HEIGHT));
            ui.set_min_size(bar.size());
            ui.set_max_size(bar.size());
            let painter = ui.painter_at(bar);
            royal::header(&painter, bar.expand2(vec2(14.0, 0.0)));
            let brand = if bar.width() >= 860.0 {
                theme::paint_wordmark(&painter, ctx, pos2(bar.left() + 14.0, bar.center().y), 28.0, theme::OCHRE_BRIGHT)
            } else {
                Rect::from_min_size(bar.min, Vec2::ZERO)
            };

            let mut right = ui.new_child(UiBuilder::new().max_rect(bar.shrink2(vec2(12.0, 0.0))).layout(Layout::right_to_left(Align::Center)));
            right.spacing_mut().item_spacing.x = 4.0;
            if theme::close_button(&mut right).on_hover_text(tr("Resume (Esc)").as_ref()).clicked() {
                self.close_ingame_submodals();
                self.menu_open = false;
                actions.push(Action::Resume);
            }
            right.add_space(6.0);
            if bar_button(&mut right, "Quit", true).clicked() {
                self.confirm = Some(Confirm::Quit);
            }
            if bar_button(&mut right, "Title screen", false).clicked() {
                self.confirm = Some(Confirm::Title);
            }
            if bar_button(&mut right, "Reset", false).clicked() {
                self.confirm = Some(Confirm::Reset);
            }
            let right_edge = right.min_rect().left() - 12.0;

            let tabs = ["Session", "Tunics", "Multiplayer", "Settings", "Mods", "Essentials"];
            let active = if self.multiplayer_open {
                2
            } else if self.settings_open {
                if self.quick_tunics { 1 } else { 3 }
            } else if self.mods_open {
                4
            } else if self.albw_essentials_open {
                5
            } else {
                0
            };
            let separator_x = brand.right() + 18.0;
            painter.line_segment([pos2(separator_x, bar.top() + 16.0), pos2(separator_x, bar.bottom() - 16.0)], Stroke::new(1.0, theme::LINE_STRONG));
            let area = Rect::from_min_max(pos2(separator_x + 8.0, bar.top()), pos2(right_edge, bar.bottom()));
            if let Some(clicked) = theme::tabs_in(ui, area, &tabs, Some(active)) {
                if clicked != active {
                    self.close_ingame_submodals();
                    match clicked {
                        1 => self.open_tunics(ctx, false),
                        2 => self.multiplayer_open = true,
                        3 => {
                            if self.settings_tab == SettingsTab::Link {
                                self.settings_tab = SettingsTab::General;
                            }
                            self.settings_search.clear();
                            self.settings_open = true;
                        }
                        4 => self.mods_open = true,
                        5 => self.albw_essentials_open = true,
                        _ => {}
                    }
                }
            }
        });
    }

    #[allow(clippy::too_many_arguments)]
    fn session_modal(&mut self, ctx: &egui::Context, name: &str, program_id: Option<u64>, fps: Option<f32>, recompiled: bool, jobs: &[Job], waiting: usize, saved: Option<&str>, actions: &mut Vec<Action>) {
        let mut closed = false;
        let focus_resume = self.confirm.is_none() && theme::take_focus_request(ctx);
        let popup = theme::modal(ctx, "pause_menu", vec2(640.0, 520.0), TOP_BAR_HEIGHT, |ui| {
            let mut tab = 0u8;
            let title = if program_id == Some(ALBW_EUR_PROGRAM_ID) { "A Link Between Worlds" } else { name };
            closed = theme::tab_bar(ui, &[(0u8, title)], &mut tab, |ui| {
                if recompiled {
                    theme::chip(ui, "Native C", theme::GOOD);
                } else {
                    theme::chip(ui, "Interpreter", theme::OCHRE);
                }
                if let Some(fps) = fps {
                    theme::chip(ui, &format!("{fps:.0} FPS"), theme::TEXT_DIM);
                }
            });
            let footer_height = 58.0;
            let body_height = (ui.available_height() - footer_height).max(60.0);
            egui::ScrollArea::vertical().max_height(body_height).auto_shrink([false, false]).show(ui, |ui| {
                egui::Frame::new().inner_margin(Margin { left: 20, right: 20, top: 14, bottom: 10 }).show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 6.0;
                    theme::section(ui, "Save states");
                    let mut slot = self.slot.clamp(1, 9);
                    theme::custom_row(ui, "Slot", |ui| {
                        for s in (1u8..=9).rev() {
                            if theme::segment(ui, &s.to_string(), slot == s, 26.0).clicked() {
                                slot = s;
                            }
                        }
                    });
                    self.slot = slot;
                    theme::custom_row(ui, "State", |ui| {
                        let allow_states = !self.in_multiplayer;
                        if ui.add_enabled_ui(allow_states, |ui| theme::button(ui, "Save  F5", Tone::Primary)).inner.clicked() {
                            actions.push(Action::SaveState);
                        }
                        if ui.add_enabled_ui(allow_states && saved.is_some(), |ui| theme::button(ui, "Load  F8", Tone::Secondary)).inner.clicked() {
                            actions.push(Action::LoadState);
                        }
                        if self.in_multiplayer {
                            ui.label(RichText::new(tr("Disabled in shared co-op").as_ref()).font(theme::regular(12.0)).color(theme::OCHRE));
                        } else {
                            ui.label(RichText::new(tr(saved.unwrap_or("Empty slot")).as_ref()).font(theme::regular(12.0)).color(theme::TEXT_FAINT));
                        }
                    });

                    theme::section(ui, "Screens");
                    theme::custom_row(ui, "Layout", |ui| {
                        if theme::button_sized(ui, "Edit", Tone::Quiet, 26.0).clicked() {
                            self.close_ingame_submodals();
                            self.settings_tab = SettingsTab::Layout;
                            self.settings_open = true;
                        }
                        if theme::segment(ui, "Cinema", false, 70.0).clicked() {
                            actions.push(Action::SetCustomPreset(CustomLayoutSettings::cinema()));
                        }
                        if theme::segment(ui, "Side by side", false, 96.0).clicked() {
                            actions.push(Action::SetLayout(Screens::SideBySide));
                        }
                        if theme::segment(ui, "Stacked", false, 72.0).clicked() {
                            actions.push(Action::SetLayout(Screens::Stacked));
                        }
                        if theme::segment(ui, "Large top", false, 80.0).clicked() {
                            actions.push(Action::SetLayout(Screens::LargeTop));
                        }
                    });
                    theme::custom_row(ui, "Window & input", |ui| {
                        if theme::button(ui, "Controls", Tone::Secondary).clicked() {
                            self.settings_tab = SettingsTab::Input;
                            self.settings_search.clear();
                            self.settings_open = true;
                        }
                        if theme::button(ui, "Fullscreen  F11", Tone::Secondary).clicked() {
                            actions.push(Action::Fullscreen);
                        }
                    });

                    theme::section(ui, "Save data & tools");
                    theme::custom_row(ui, "Save data", |ui| {
                        let can_import_azahar = !self.in_multiplayer && self.adventure_view.active_solo_name.is_none();
                        if ui.add_enabled_ui(can_import_azahar, |ui| theme::button(ui, "Import Azahar save", Tone::Secondary)).inner.clicked() {
                            actions.push(Action::ImportAzaharSave);
                        }
                        if theme::button(ui, "Open folder", Tone::Secondary).clicked() {
                            actions.push(Action::OpenSaveFolder);
                        }
                    });
                    theme::custom_row(ui, "More", |ui| {
                        if let Some(id) = program_id {
                            if theme::button(ui, "This game's settings", Tone::Secondary).clicked() {
                                self.game_settings = Some((id, name.to_owned()));
                            }
                        }
                        if theme::button(ui, "Cheats", Tone::Secondary).clicked() {
                            self.cheats_open = true;
                        }
                        if theme::button(ui, "Multiplayer", Tone::Secondary).clicked() {
                            self.multiplayer_open = true;
                            ui.ctx().memory_mut(|m| {
                                if let Some(id) = m.focused() {
                                    m.surrender_focus(id);
                                }
                            });
                        }
                        if theme::button(ui, "Co-op debug", Tone::Secondary).clicked() {
                            self.coop_debug_open = !self.coop_debug_open;
                        }
                    });
                    for job in jobs.iter().filter(|job| !job.stage().finished()) {
                        theme::section(ui, "Recompiling");
                        ui.label(RichText::new(&job.name).color(theme::TEXT));
                        ui.horizontal(|ui| {
                            theme::progress_bar(ui, job.stage().fraction(), 200.0);
                            ui.label(RichText::new(progress_text(job)).font(theme::regular(12.0)).color(theme::TEXT_DIM));
                        });
                    }
                    if waiting > 0 {
                        ui.label(RichText::new(tf("{} more waiting to recompile", &[&waiting])).color(theme::TEXT_DIM));
                    }
                });
            });
            let footer = ui.available_rect_before_wrap();
            ui.painter().line_segment([footer.left_top(), footer.right_top()], Stroke::new(1.0, theme::LINE));
            let mut row = ui.new_child(UiBuilder::new().max_rect(footer.shrink2(vec2(20.0, 0.0))).layout(Layout::left_to_right(Align::Center)));
            row.spacing_mut().item_spacing.x = 6.0;
            let resume = theme::button_sized(&mut row, "Resume", Tone::Primary, 34.0);
            if focus_resume {
                resume.request_focus();
            }
            if resume.clicked() {
                self.menu_open = false;
                actions.push(Action::Resume);
            }
            row.add_space(12.0);
            theme::key_hint(&mut row, "F1", "Menu");
            if !self.in_multiplayer {
                let speed_key = self.speed_key.clone();
                theme::key_hint(&mut row, &speed_key, "Speed up");
            }
            theme::key_hint(&mut row, "F4", "Essentials");
        });
        if closed || (popup.dismissed && !self.settings_open && self.game_settings.is_none() && !self.mods_open && !self.albw_essentials_open && !self.has_foreground_dialog()) {
            self.menu_open = false;
            actions.push(Action::Resume);
        }
    }

    fn confirm_dialog(&mut self, ctx: &egui::Context, confirm: Confirm, actions: &mut Vec<Action>) {
        let (title, body, yes, danger) = match &confirm {
            Confirm::Reset => ("Reset the game", "The game restarts from its boot. Progress since your last save is lost.", "Reset", false),
            Confirm::Title => ("Back to the title screen", "The game stops. Progress since your last save is lost.", "Leave game", false),
            Confirm::Quit => ("Quit ALBW", "The game stops and ALBW closes. Progress since your last save is lost.", "Quit", true),
            Confirm::DeleteAdventure { .. } => ("Delete this adventure?", "The adventure save and its backups will be permanently removed.", "Delete", true),
            Confirm::DeleteSoloExport { .. } => ("Delete this solo copy?", "This independent solo copy will be permanently removed.", "Delete", true),
        };
        let extra_name = match &confirm {
            Confirm::DeleteAdventure { name, .. } | Confirm::DeleteSoloExport { name, .. } => Some(name.as_str()),
            _ => None,
        };
        egui::Area::new(Id::new("confirm_scrim")).order(Order::Foreground).fixed_pos(Pos2::ZERO).interactable(true).show(ctx, |ui| {
            let screen = ctx.content_rect();
            ui.allocate_rect(screen, Sense::click());
            ui.painter().rect_filled(screen, CornerRadius::ZERO, theme::SCRIM);
        });
        let mut answer = None;
        let focus_cancel = theme::take_focus_request(ctx);
        let shown = egui::Window::new("confirm")
            .id(Id::new("confirm"))
            .order(Order::Tooltip)
            .title_bar(false)
            .frame(theme::dialog_frame())
            .collapsible(false)
            .resizable(false)
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .show(ctx, |ui| {
                ui.set_width(380.0_f32.min((ctx.content_rect().width() - 30.0).max(100.0)));
                egui::Frame::new().inner_margin(Margin::same(22)).show(ui, |ui| {
                    ui.label(RichText::new(tr(title).as_ref()).font(theme::semibold(16.0)).color(theme::TEXT));
                    if let Some(item_name) = extra_name {
                        ui.add_space(2.0);
                        ui.label(RichText::new(item_name).font(theme::semibold(14.0)).color(theme::OCHRE_BRIGHT));
                    }
                    ui.add_space(4.0);
                    ui.add(egui::Label::new(RichText::new(tr(body).as_ref()).color(theme::TEXT_DIM)).wrap());
                    ui.add_space(16.0);
                    theme::buttons_right(ui, |ui| {
                        if theme::button(ui, yes, if danger { Tone::Danger } else { Tone::Primary }).clicked() {
                            answer = Some(true);
                        }
                        let cancel = theme::button(ui, "Cancel", Tone::Secondary);
                        if focus_cancel {
                            cancel.request_focus();
                        }
                        if cancel.clicked() || ui.input(|input| input.key_pressed(Key::Backspace) || input.key_pressed(Key::Escape)) {
                            answer = Some(false);
                        }
                    });
                });
            });
        if answer.is_none() {
            if let Some(shown) = &shown {
                if theme::clicked_outside(ctx, Id::new("confirm"), shown.response.rect, shown.response.layer_id, 0.0) {
                    answer = Some(false);
                }
            }
        }
        match answer {
            Some(true) => {
                self.confirm = None;
                match confirm {
                    Confirm::Reset => {
                        self.close_ingame_submodals();
                        self.menu_open = false;
                        actions.push(Action::Reset);
                    }
                    Confirm::Title => {
                        self.close_ingame_submodals();
                        self.menu_open = false;
                        actions.push(Action::Library);
                    }
                    Confirm::Quit => {
                        self.close_ingame_submodals();
                        actions.push(Action::Quit);
                    }
                    Confirm::DeleteAdventure { id, .. } => actions.push(Action::DeleteAdventure(id)),
                    Confirm::DeleteSoloExport { id, .. } => actions.push(Action::DeleteSoloExport(id)),
                }
            }
            Some(false) => self.confirm = None,
            None => {}
        }
    }

    /// The A Link Between Worlds essentials window, drawn by `draw_embedded`.
    pub fn essentials_modal(&mut self, ctx: &egui::Context, draw_embedded: impl FnOnce(&mut Ui)) {
        if !self.albw_essentials_open {
            return;
        }
        let top = if self.menu_open { TOP_BAR_HEIGHT } else { 0.0 };
        let mut closed = false;
        let popup = theme::modal(ctx, "albw_essentials_modal", vec2(720.0, 580.0), top, |ui| {
            let mut tab = 0u8;
            closed = theme::tab_bar(ui, &[(0u8, "ALBW Essentials")], &mut tab, |ui| {
                theme::chip(ui, "EUR 1.0", theme::TEXT_DIM);
            });
            egui::Frame::new().inner_margin(Margin { left: 20, right: 14, top: 12, bottom: 12 }).show(ui, |ui| {
                draw_embedded(ui);
            });
        });
        if closed || (popup.dismissed && !self.has_foreground_dialog()) {
            self.albw_essentials_open = false;
            self.enhancements_open = false;
        }
    }

    /// The mods window: the game's texture packs, and its game file mods.
    pub fn mods_modal(&mut self, ctx: &egui::Context, settings: &mut Settings, actions: &mut Vec<Action>) {
        if !self.mods_open {
            return;
        }
        let top = if self.menu_open { TOP_BAR_HEIGHT } else { 0.0 };
        let mut closed = false;
        let before = settings.clone();
        self.packs.refresh(ctx, settings);
        let tabs = [(0u8, "Texture packs"), (1u8, "Game files")];
        let side = self.menu_open && self.packs.tab == 0;
        let width = ctx.content_rect().width();
        let size = vec2(if side { 454.0_f32.min(width * 0.48).max(354.0) } else { 1000.0 }, 640.0);
        let offset = if side { ((width - size.x) * 0.5 - 24.0).max(0.0) } else { 0.0 };
        let popup = theme::modal_at(ctx, "mods_modal", size, top, offset, |ui| {
            let mut tab = self.packs.tab;
            let (status, color) = self.packs.status(settings);
            closed = theme::tab_bar(ui, &tabs, &mut tab, |ui| {
                theme::chip(ui, status, color);
            });
            let step = ui.input(|input| i32::from(input.key_pressed(Key::PageDown)) - i32::from(input.key_pressed(Key::PageUp)));
            if step != 0 {
                tab = (tab as i32 + step).rem_euclid(2) as u8;
            }
            self.packs.tab = tab;
            match tab {
                0 => self.packs.texture_page(ui, settings, actions),
                _ => self.packs.game_files_page(ui, actions),
            }
        });
        if closed || (popup.dismissed && !self.albw_essentials_open && !self.has_foreground_dialog()) {
            self.mods_open = false;
        }
        if *settings != before {
            actions.push(Action::Settings);
        }
    }

    /// The cheats window over a game, when open.
    pub fn cheats(&mut self, ctx: &egui::Context, cheats: &[(String, bool, String, bool)]) -> Vec<Action> {
        let mut actions = Vec::new();
        let mut close = false;
        let popup = theme::dialog(ctx, "cheats", "Cheats", 460.0, |ui| {
            egui::ScrollArea::vertical().max_height((ctx.content_rect().height() - 300.0).max(120.0)).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 6.0;
                if cheats.iter().any(|cheat| cheat.3) {
                    theme::section(ui, "Built in");
                    for (index, (name, enabled, notes, _)) in cheats.iter().enumerate().filter(|(_, cheat)| cheat.3) {
                        let mut on = *enabled;
                        let row = theme::toggle_row(ui, name, &mut on);
                        let row = if notes.is_empty() { row.response } else { row.response.on_hover_text(notes) };
                        if row.changed() {
                            actions.push(Action::Cheat(index, on));
                        }
                    }
                }
                theme::section(ui, "Yours");
                if !cheats.iter().any(|cheat| !cheat.3) {
                    ui.label(RichText::new(tr("No codes yet. Add one below, or put a cheats file in the cheats folder.").as_ref()).color(theme::TEXT_DIM));
                }
                for (index, (name, enabled, notes, _)) in cheats.iter().enumerate().filter(|(_, cheat)| !cheat.3) {
                    let mut on = *enabled;
                    let row = theme::toggle_row(ui, name, &mut on);
                    let row = if notes.is_empty() { row.response } else { row.response.on_hover_text(notes) };
                    if row.changed() {
                        actions.push(Action::Cheat(index, on));
                    }
                }
            });
            theme::section(ui, "Add a code");
            ui.add(theme::text_field(&mut self.cheat_name, "Name").desired_width(f32::INFINITY));
            ui.add_space(4.0);
            ui.add(egui::TextEdit::multiline(&mut self.cheat_code).hint_text(RichText::new("00000000 00000000").color(theme::TEXT_FAINT)).desired_rows(3).desired_width(f32::INFINITY).font(theme::mono(12.5)));
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                if theme::button(ui, "Add code", Tone::Primary).clicked() && !self.cheat_code.trim().is_empty() {
                    actions.push(Action::AddCheat(std::mem::take(&mut self.cheat_name), std::mem::take(&mut self.cheat_code)));
                }
                if theme::button(ui, "Reload", Tone::Secondary).on_hover_text(tr("Read the cheats again from their file.").as_ref()).clicked() {
                    actions.push(Action::ReloadCheats);
                }
                if theme::button(ui, "Folder", Tone::Secondary).clicked() {
                    actions.push(Action::CheatsFolder);
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if theme::button(ui, "Done", Tone::Secondary).clicked() {
                        close = true;
                    }
                });
            });
        });
        if close || (popup.dismissed && self.confirm.is_none() && self.message.is_none() && self.compiler_offer.is_none()) {
            self.cheats_open = false;
        }
        actions
    }

    /// The multiplayer window, when open: a header saying how the player
    /// stands, two columns, and the buttons along the bottom.
    pub fn multiplayer(&mut self, ctx: &egui::Context, settings: &mut Settings, room: Option<&RoomView>) -> Vec<Action> {
        if self.adventure_modal_open {
            return self.adventure_modal(ctx);
        }
        let mut actions = Vec::new();
        let before = settings.clone();
        let mut close = false;
        let was_link_redirect = self.settings_open && self.return_to_multiplayer;
        let top = if self.menu_open { TOP_BAR_HEIGHT } else { 0.0 };
        let height = if room.is_none() && ctx.content_rect().width() >= 700.0 { 566.0 } else { 640.0 };
        let popup = theme::sheet(ctx, "multiplayer", vec2(880.0, height), top, |ui| {
            let full = ui.max_rect();
            ui.allocate_rect(full, Sense::hover());
            let header = Rect::from_min_size(full.min, vec2(full.width(), MP_HEADER));
            let footer = Rect::from_min_max(pos2(full.left(), full.bottom() - MP_FOOTER), full.max);
            let mut body = Rect::from_min_max(pos2(full.left(), header.bottom()), pos2(full.right(), footer.top()));
            if let Some(room) = room {
                let banner = Rect::from_min_size(body.min, vec2(body.width(), 86.0));
                room_banner(ui, banner.shrink2(vec2(18.0, 0.0)), room);
                body.min.y = banner.bottom();
            }
            let narrow = body.width() < 660.0;
            match (room, narrow) {
                (None, true) => mp_column(ui, body, "mp single", |ui| {
                    self.mp_profile(ui, settings);
                    self.mp_rooms(ui, settings, &mut actions);
                }),
                (None, false) => {
                    let (left, right) = mp_split(ui, body, 0.42);
                    mp_column(ui, left, "mp profile", |ui| self.mp_profile(ui, settings));
                    mp_column(ui, right, "mp rooms", |ui| self.mp_rooms(ui, settings, &mut actions));
                }
                (Some(room), true) => mp_column(ui, body, "mp single", |ui| {
                    self.mp_players(ui, room, &mut actions, settings);
                    self.mp_invite(ui, settings, room);
                }),
                (Some(room), false) => {
                    let (left, right) = mp_split(ui, body, 0.56);
                    mp_column(ui, left, "mp players", |ui| self.mp_players(ui, room, &mut actions, settings));
                    mp_column(ui, right, "mp invite", |ui| self.mp_invite(ui, settings, room));
                }
            }
            let painter = ui.painter_at(footer);
            painter.rect_filled(footer, CornerRadius { nw: 0, ne: 0, sw: 12, se: 12 }, theme::PANEL_HEADER);
            painter.line_segment([footer.left_top(), footer.right_top()], Stroke::new(1.0, theme::LINE_STRONG));
            let inner = footer.shrink2(vec2(18.0, 0.0));
            let mut buttons = ui.new_child(UiBuilder::new().max_rect(inner).layout(Layout::right_to_left(Align::Center)));
            buttons.spacing_mut().item_spacing.x = 8.0;
            if theme::button_sized(&mut buttons, "Done", Tone::Secondary, 32.0).clicked() {
                close = true;
            }
            if let Some(room) = room {
                let leave = if room.hosting() { "Close room" } else { "Leave room" };
                if theme::button_sized(&mut buttons, leave, Tone::Danger, 32.0).clicked() {
                    actions.push(Action::LeaveRoom);
                }
            }
            if theme::button_sized(&mut buttons, "Co-op debug", Tone::Faint, 32.0).on_hover_text(tr("Inspect live co-op mailbox, playback clock, animations, held items and VFX (F3).").as_ref()).clicked() {
                self.coop_debug_open = !self.coop_debug_open;
            }
            let hints = Rect::from_min_max(inner.min, pos2(buttons.min_rect().left() - 12.0, inner.bottom()));
            if hints.width() > 200.0 {
                let mut row = ui.new_child(UiBuilder::new().max_rect(hints).layout(Layout::left_to_right(Align::Center)));
                row.spacing_mut().item_spacing.x = 6.0;
                theme::key_hint(&mut row, "Enter", "Select");
                theme::key_hint(&mut row, "Esc", "Close");
            }
            // last, so that the focus goes through the window before its cross
            close |= mp_header(ui, header, room);
        });
        if close || (popup.dismissed && !self.adventure_modal_open && !self.cheats_open && self.confirm.is_none() && self.message.is_none() && self.compiler_offer.is_none()) {
            self.multiplayer_open = false;
        }
        if !was_link_redirect && self.settings_open && self.return_to_multiplayer {
            theme::request_focus_first(ctx);
        }
        if *settings != before {
            actions.push(Action::Settings);
        }
        actions
    }

    /// Who the player is to the others: the name they see, and how their Link looks.
    fn mp_profile(&mut self, ui: &mut Ui, settings: &mut Settings) {
        theme::section(ui, "Your Link");
        theme::custom_row(ui, "Nickname", |ui| {
            ui.add(theme::text_field(&mut settings.nickname, "Player").char_limit(10).desired_width(ui.available_width())).on_hover_text(tr("Your name in multiplayer and on the console.").as_ref());
        });
        self.mp_link_shortcut(ui, settings);
        mp_coop_options(ui, settings);
    }

    fn mp_link_shortcut(&mut self, ui: &mut Ui, settings: &Settings) {
        let scope = if settings.solo_tunic { "Solo & co-op" } else { "Co-op only" };
        theme::card_frame().show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                let (rect, _) = ui.allocate_exact_size(Vec2::splat(40.0), Sense::hover());
                inventory::tunic(ui.painter(), rect.center(), 40.0, settings.link_colour);
                ui.add_space(6.0);
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    ui.label(RichText::new(garment_name(settings.link_colour)).font(theme::semibold(14.0)).color(theme::TEXT));
                    ui.label(RichText::new(tr(scope).as_ref()).font(theme::regular(12.0)).color(theme::TEXT_DIM));
                });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if theme::button(ui, "Customize", Tone::Secondary).clicked() {
                        self.open_tunics(ui.ctx(), true);
                    }
                });
            });
        });
    }

    /// The rooms to join, by name or by address, and hosting one.
    fn mp_internet(&mut self, ui: &mut Ui, actions: &mut Vec<Action>) {
        use zakuro_core::room::online::Code;
        if let Some(view) = &self.internet {
            theme::section(ui, "Internet");
            let label = if view.waiting { "Waiting for the host…" } else { "Connecting…" };
            ui.horizontal_wrapped(|ui| {
                ui.spinner();
                ui.label(RichText::new(tr(label).as_ref()).color(theme::OCHRE_BRIGHT));
            });
            if theme::button(ui, "Cancel", Tone::Secondary).clicked() {
                actions.push(Action::LeaveRoom);
            }
            return;
        }
        theme::section(ui, "Host a room");
        self.mp_adventure_card(ui, actions);
        ui.label(RichText::new(tr("Share a code with up to two friends.").as_ref()).font(theme::regular(13.0)).color(theme::TEXT_DIM));
        ui.add_space(3.0);
        if theme::button_sized(ui, "Open room", Tone::Primary, 36.0).clicked() {
            actions.push(Action::InternetHost);
        }
        ui.add_space(8.0);
        theme::section(ui, "Join by code");
        let edit = ui.add(theme::text_field(&mut self.internet_code, "K7PM-4QTX")
            .font(theme::mono(19.0)).char_limit(32).desired_width(ui.available_width() - 24.0));
        let enter = edit.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
        let valid = self.internet_code.parse::<Code>().is_ok();
        if !self.internet_code.is_empty() && !valid && !edit.has_focus() && !self.code_pad {
            ui.label(RichText::new(tr("Invalid room code.").as_ref()).color(theme::BAD));
        }
        ui.horizontal_wrapped(|ui| {
            let go = ui.add_enabled_ui(valid, |ui| theme::button_sized(ui, "Join", Tone::Primary, 34.0)).inner;
            if valid && (enter || go.clicked()) { actions.push(Action::InternetJoin); }
            if theme::button(ui, "Keypad", Tone::Secondary).clicked() { self.code_pad = !self.code_pad; }
        });
        if self.code_pad {
            let columns = if ui.available_width() > 336.0 { 8 } else { 6 };
            egui::Grid::new("invite symbols").spacing(vec2(3.0, 3.0)).show(ui, |ui| {
                for (i, c) in "ABCDEFGHJKLMNPQRSTUVWXYZ23456789".chars().enumerate() {
                    if theme::button_sized(ui, &c.to_string(), Tone::Secondary, 26.0).clicked() && !valid {
                        self.internet_code.push(c);
                    }
                    if (i + 1) % columns == 0 { ui.end_row(); }
                }
            });
            if theme::button(ui, "⌫", Tone::Secondary).clicked() { self.internet_code.pop(); }
        }
    }

    fn mp_rooms(&mut self, ui: &mut Ui, settings: &mut Settings, actions: &mut Vec<Action>) {
        if self.internet.is_none() {
            ui.add_space(12.0);
            ui.horizontal_wrapped(|ui| {
                for (internet, name) in [(true, "Internet"), (false, "Local network")] {
                    let tone = if self.internet_tab == internet { Tone::Primary } else { Tone::Secondary };
                    if theme::button_sized(ui, name, tone, 32.0).clicked() { self.internet_tab = internet; }
                }
            });
        }
        if self.internet_tab || self.internet.is_some() {
            return self.mp_internet(ui, actions);
        }
        theme::section(ui, "Rooms nearby");
        if self.nearby.is_empty() {
            searching_card(ui);
        }
        for room in &self.nearby {
            if let Some(address) = nearby_card(ui, room) {
                settings.room_address = address;
                actions.push(Action::JoinRoom);
            }
        }
        theme::section(ui, "Join by address");
        theme::custom_row(ui, "Address", |ui| {
            ui.add(theme::text_field(&mut settings.room_address, "192.168.1.20:24873").desired_width(ui.available_width().min(240.0))).on_hover_text(tr("The address the host's multiplayer window shows.").as_ref());
        });
        theme::custom_row(ui, "Password", |ui| {
            ui.add(theme::text_field(&mut self.room_password, "None").password(true).desired_width(ui.available_width().min(240.0)));
        });
        ui.add_space(4.0);
        theme::buttons_right(ui, |ui| {
            if ui.add_enabled_ui(!settings.room_address.trim().is_empty(), |ui| theme::button_sized(ui, "Join", Tone::Primary, 32.0)).inner.clicked() {
                actions.push(Action::JoinRoom);
            }
        });
        theme::section(ui, "Host a room");
        self.mp_adventure_card(ui, actions);
        theme::custom_row(ui, "Name", |ui| {
            ui.add(theme::text_field(&mut settings.room_name, &tf("{}'s room", &[&settings.nickname])).desired_width(ui.available_width().min(220.0)));
        });
        theme::custom_row(ui, "Port", |ui| {
            ui.add(egui::DragValue::new(&mut settings.room_port).range(1024..=65535));
        });
        ui.add_space(4.0);
        theme::buttons_right(ui, |ui| {
            if theme::button_sized(ui, "Open room", Tone::Primary, 32.0).clicked() {
                actions.push(Action::HostRoom);
            }
            ui.add(
                egui::Label::new(RichText::new(tr("Share the address once the room opens.").as_ref()).font(theme::regular(12.0)).color(theme::TEXT_FAINT)).truncate(),
            );
        });
    }

    fn mp_adventure_card(&mut self, ui: &mut Ui, actions: &mut Vec<Action>) {
        let selected = self
            .adventure_view
            .selected_id
            .as_deref()
            .and_then(|id| self.adventure_view.adventures.iter().find(|a| a.id == id));
        let title = selected.map_or_else(|| tr("New adventure").into_owned(), |a| a.name.clone());
        let subtitle = selected.map_or_else(
            || tr("Personal saves are never modified.").into_owned(),
            |a| if a.empty { tr("Not saved yet").into_owned() } else { a.updated.clone() },
        );
        theme::card_frame().inner_margin(Margin::symmetric(12, 8)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    ui.label(theme::caps_text(&tr("Adventure"), 10.5, theme::TEXT_FAINT));
                    ui.add(egui::Label::new(RichText::new(title).font(theme::semibold(14.0)).color(theme::TEXT)).truncate());
                    ui.add(egui::Label::new(RichText::new(subtitle).font(theme::regular(12.0)).color(theme::TEXT_DIM)).truncate());
                });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if theme::button_sized(ui, "Choose…", Tone::Secondary, 30.0).clicked() {
                        self.adventure_modal_open = true;
                        theme::request_focus_first(ui.ctx());
                    }
                });
            });
        });
        if let Some(name) = self.adventure_view.can_continue_solo.clone() {
            theme::card_frame().inner_margin(Margin::symmetric(12, 8)).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal_wrapped(|ui| {
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 2.0;
                        ui.label(RichText::new(name).font(theme::semibold(13.5)).color(theme::OCHRE_BRIGHT));
                        ui.label(RichText::new(tr("Continue this adventure in solo").as_ref()).font(theme::regular(12.0)).color(theme::TEXT_DIM));
                    });
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if theme::button_sized(ui, "Continue in solo", Tone::Secondary, 28.0).clicked() {
                            actions.push(Action::ContinueAdventureSolo);
                        }
                    });
                });
            });
        }
        if let Some(solo_name) = self.adventure_view.active_solo_name.clone() {
            theme::card_frame().inner_margin(Margin::symmetric(12, 8)).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new(format!("{} · {solo_name}", tr("Solo copy"))).font(theme::semibold(13.0)).color(theme::OCHRE));
                    if theme::button_sized(ui, "Return to personal save", Tone::Secondary, 28.0).clicked() {
                        actions.push(Action::ReturnToPersonalSave);
                    }
                });
            });
        }
    }

    fn mp_adventure_sync_card(&self, ui: &mut Ui, sync: &AdventureSyncView, actions: &mut Vec<Action>) {
        theme::section(ui, "Adventure");
        theme::card_frame().inner_margin(Margin::symmetric(12, 9)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            let title = if sync.adventure_name.is_empty() {
                tr("Shared adventure").into_owned()
            } else {
                sync.adventure_name.clone()
            };
            ui.label(RichText::new(title).font(theme::semibold(14.0)).color(theme::TEXT));
            ui.add_space(3.0);
            match &sync.kind {
                AdventureSyncKind::Idle => {}
                AdventureSyncKind::WaitingHost => {
                    ui.horizontal_wrapped(|ui| {
                        ui.spinner();
                        ui.label(RichText::new(tr("Waiting for the host's save…").as_ref()).color(theme::OCHRE_BRIGHT));
                    });
                    if theme::button_sized(ui, "Cancel", Tone::Secondary, 28.0).clicked() {
                        actions.push(Action::CancelAdventureSync);
                    }
                }
                AdventureSyncKind::Downloading { fraction, received_bytes, total_bytes } => {
                    let label = if *total_bytes > 0 {
                        let got_kb = (*received_bytes).div_ceil(1024);
                        let tot_kb = (*total_bytes).div_ceil(1024);
                        format!("{}  ·  {got_kb} / {tot_kb} KB", tr("Syncing adventure…"))
                    } else {
                        tr("Syncing adventure…").into_owned()
                    };
                    ui.label(RichText::new(label).color(theme::OCHRE_BRIGHT));
                    theme::progress_bar(ui, *fraction, ui.available_width());
                    if theme::button_sized(ui, "Cancel", Tone::Secondary, 28.0).clicked() {
                        actions.push(Action::CancelAdventureSync);
                    }
                }
                AdventureSyncKind::Verifying => {
                    ui.horizontal_wrapped(|ui| {
                        ui.spinner();
                        ui.label(RichText::new(tr("Verifying save…").as_ref()).color(theme::OCHRE_BRIGHT));
                    });
                }
                AdventureSyncKind::Synced => {
                    theme::status(ui, "Adventure synced.", theme::GOOD);
                }
                AdventureSyncKind::Failed(reason) => {
                    ui.label(RichText::new(tr("Could not retrieve the save.").as_ref()).font(theme::semibold(13.0)).color(theme::BAD));
                    if !reason.is_empty() {
                        ui.add(egui::Label::new(RichText::new(tr(reason).as_ref()).font(theme::regular(12.0)).color(theme::TEXT_DIM)).wrap());
                    }
                    ui.horizontal_wrapped(|ui| {
                        if theme::button_sized(ui, "Retry", Tone::Primary, 28.0).clicked() {
                            actions.push(Action::RetryAdventureSync);
                        }
                        if theme::button_sized(ui, "Cancel", Tone::Secondary, 28.0).clicked() {
                            actions.push(Action::CancelAdventureSync);
                        }
                    });
                }
            }
        });
    }

    pub fn adventure_modal(&mut self, ctx: &egui::Context) -> Vec<Action> {
        let mut actions = Vec::new();
        let mut close = false;
        let top = if self.menu_open { TOP_BAR_HEIGHT } else { 0.0 };
        let popup = theme::sheet(ctx, "adventures", vec2(680.0, 560.0), top, |ui| {
            let full = ui.max_rect();
            ui.allocate_rect(full, Sense::hover());
            let header = Rect::from_min_size(full.min, vec2(full.width(), MP_HEADER));
            let footer = Rect::from_min_max(pos2(full.left(), full.bottom() - MP_FOOTER), full.max);
            let body = Rect::from_min_max(pos2(full.left(), header.bottom()), pos2(full.right(), footer.top()));

            mp_column(ui, body, "adventure picker", |ui| {
                theme::section(ui, "New adventure");
                theme::card_frame().inner_margin(Margin::symmetric(12, 9)).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal_wrapped(|ui| {
                        let w = (ui.available_width() - 180.0).clamp(140.0, 280.0);
                        ui.add(theme::text_field(&mut self.adventure_new_name, "Adventure name").char_limit(36).desired_width(w));
                        if theme::button_sized(ui, "Create", Tone::Primary, 30.0).clicked() {
                            let name = self.adventure_new_name.trim().to_owned();
                            actions.push(Action::CreateAdventure(name));
                            self.adventure_new_name.clear();
                        }
                        let import_tone = if self.adventure_importing { Tone::Primary } else { Tone::Secondary };
                        if theme::button_sized(ui, "Import personal save", import_tone, 30.0).clicked() {
                            self.adventure_importing = !self.adventure_importing;
                        }
                    });
                    if self.adventure_importing {
                        ui.add_space(6.0);
                        let any_slot = self.adventure_view.personal_slots.iter().any(|&b| b);
                        ui.horizontal_wrapped(|ui| {
                            for (idx, label) in [(0u8, "Save 1"), (1u8, "Save 2"), (2u8, "Save 3")] {
                                let has = self.adventure_view.personal_slots[idx as usize];
                                if ui.add_enabled_ui(has, |ui| theme::button_sized(ui, label, Tone::Secondary, 28.0)).inner.clicked() {
                                    actions.push(Action::ImportAdventureSlot { name: self.adventure_new_name.trim().to_owned(), slot: Some(idx) });
                                    self.adventure_new_name.clear();
                                    self.adventure_importing = false;
                                }
                            }
                            if ui.add_enabled_ui(any_slot, |ui| theme::button_sized(ui, "All slots", Tone::Secondary, 28.0)).inner.clicked() {
                                actions.push(Action::ImportAdventureSlot { name: self.adventure_new_name.trim().to_owned(), slot: None });
                                self.adventure_new_name.clear();
                                self.adventure_importing = false;
                            }
                        });
                    }
                    ui.add_space(4.0);
                    ui.add(egui::Label::new(RichText::new(tr("Personal saves are never modified.").as_ref()).font(theme::regular(12.0)).color(theme::TEXT_FAINT)).wrap());
                });

                theme::section(ui, "Adventures");
                let selected_id = self.adventure_view.selected_id.clone();
                if self.adventure_view.adventures.is_empty() {
                    ui.label(RichText::new(tr("No shared adventures yet.").as_ref()).font(theme::regular(12.5)).color(theme::TEXT_DIM));
                }
                let entries = self.adventure_view.adventures.clone();
                for entry in entries {
                    let is_selected = selected_id.as_deref() == Some(entry.id.as_str());
                    let stroke = if is_selected { theme::OCHRE_LINE } else { theme::LINE };
                    egui::Frame::new()
                        .fill(theme::RAISED)
                        .stroke(Stroke::new(1.0, stroke))
                        .corner_radius(CornerRadius::same(theme::RADIUS))
                        .inner_margin(Margin::symmetric(12, 9))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            let renaming = self.adventure_renaming.as_ref().is_some_and(|(id, _)| id == &entry.id);
                            if renaming {
                                let mut done_rename = None;
                                if let Some((_, draft)) = &mut self.adventure_renaming {
                                    ui.horizontal_wrapped(|ui| {
                                        let edit = ui.add(theme::text_field(draft, "Adventure name").char_limit(36).desired_width((ui.available_width() - 160.0).clamp(140.0, 280.0)));
                                        let enter = edit.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                                        if theme::button_sized(ui, "Save", Tone::Primary, 28.0).clicked() || enter {
                                            done_rename = Some(Some(draft.trim().to_owned()));
                                        }
                                        if theme::button_sized(ui, "Cancel", Tone::Secondary, 28.0).clicked() {
                                            done_rename = Some(None);
                                        }
                                    });
                                }
                                if let Some(result) = done_rename {
                                    self.adventure_renaming = None;
                                    if let Some(new_name) = result.filter(|n| !n.is_empty()) {
                                        actions.push(Action::RenameAdventure { id: entry.id.clone(), name: new_name });
                                    }
                                }
                            } else {
                                ui.horizontal_wrapped(|ui| {
                                    ui.vertical(|ui| {
                                        ui.spacing_mut().item_spacing.y = 2.0;
                                        ui.label(RichText::new(&entry.name).font(theme::semibold(14.5)).color(if is_selected { theme::OCHRE_BRIGHT } else { theme::TEXT }));
                                        let detail = if entry.empty { tr("Not saved yet").into_owned() } else { entry.updated.clone() };
                                        ui.label(RichText::new(detail).font(theme::regular(12.0)).color(theme::TEXT_DIM));
                                    });
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        ui.spacing_mut().item_spacing.x = 6.0;
                                        if theme::button_sized(ui, "Delete", Tone::Danger, 28.0).clicked() {
                                            self.confirm = Some(Confirm::DeleteAdventure { id: entry.id.clone(), name: entry.name.clone() });
                                            theme::request_focus_first(ui.ctx());
                                        }
                                        if theme::button_sized(ui, "Duplicate", Tone::Secondary, 28.0).clicked() {
                                            actions.push(Action::DuplicateAdventure { id: entry.id.clone(), name: format!("{} (2)", entry.name) });
                                        }
                                        if theme::button_sized(ui, "Rename", Tone::Secondary, 28.0).clicked() {
                                            self.adventure_renaming = Some((entry.id.clone(), entry.name.clone()));
                                        }
                                        let pick_tone = if is_selected { Tone::Primary } else { Tone::Secondary };
                                        if theme::button_sized(ui, "Resume", pick_tone, 28.0).clicked() {
                                            actions.push(Action::SelectAdventure(Some(entry.id.clone())));
                                            close = true;
                                        }
                                    });
                                });
                            }
                        });
                }

                let solo_exports = self.adventure_view.solo_exports.clone();
                if self.adventure_view.can_continue_solo.is_some() || !solo_exports.is_empty() {
                    theme::section(ui, "Solo copies");
                    if let Some(name) = self.adventure_view.can_continue_solo.clone() {
                        theme::card_frame().inner_margin(Margin::symmetric(12, 9)).show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.horizontal_wrapped(|ui| {
                                ui.vertical(|ui| {
                                    ui.spacing_mut().item_spacing.y = 2.0;
                                    ui.label(RichText::new(name).font(theme::semibold(14.0)).color(theme::OCHRE_BRIGHT));
                                    ui.label(RichText::new(tr("Continue this adventure in solo").as_ref()).font(theme::regular(12.0)).color(theme::TEXT_DIM));
                                });
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if theme::button_sized(ui, "Continue in solo", Tone::Primary, 28.0).clicked() {
                                        actions.push(Action::ContinueAdventureSolo);
                                        close = true;
                                    }
                                });
                            });
                        });
                    }
                    for entry in solo_exports {
                        theme::card_frame().inner_margin(Margin::symmetric(12, 9)).show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.horizontal_wrapped(|ui| {
                                ui.vertical(|ui| {
                                    ui.spacing_mut().item_spacing.y = 2.0;
                                    ui.label(RichText::new(&entry.name).font(theme::semibold(14.0)).color(theme::TEXT));
                                    ui.label(RichText::new(&entry.updated).font(theme::regular(12.0)).color(theme::TEXT_DIM));
                                });
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    ui.spacing_mut().item_spacing.x = 6.0;
                                    if theme::button_sized(ui, "Delete", Tone::Danger, 28.0).clicked() {
                                        self.confirm = Some(Confirm::DeleteSoloExport { id: entry.id.clone(), name: entry.name.clone() });
                                        theme::request_focus_first(ui.ctx());
                                    }
                                    if theme::button_sized(ui, "Play solo", Tone::Primary, 28.0).clicked() {
                                        actions.push(Action::PlaySoloExport(entry.id.clone()));
                                        close = true;
                                    }
                                });
                            });
                        });
                    }
                }
            });

            let painter = ui.painter_at(footer);
            painter.rect_filled(footer, CornerRadius { nw: 0, ne: 0, sw: 12, se: 12 }, theme::PANEL_HEADER);
            painter.line_segment([footer.left_top(), footer.right_top()], Stroke::new(1.0, theme::LINE_STRONG));
            let inner = footer.shrink2(vec2(18.0, 0.0));
            let mut buttons = ui.new_child(UiBuilder::new().max_rect(inner).layout(Layout::right_to_left(Align::Center)));
            buttons.spacing_mut().item_spacing.x = 8.0;
            if theme::button_sized(&mut buttons, "Done", Tone::Secondary, 32.0).clicked() {
                close = true;
            }
            if theme::button_sized(&mut buttons, "Open folder", Tone::Faint, 32.0).clicked() {
                actions.push(Action::OpenAdventureFolder);
            }
            if self.adventure_view.selected_id.is_some()
                && theme::button_sized(&mut buttons, "New adventure", Tone::Secondary, 32.0).clicked()
            {
                actions.push(Action::SelectAdventure(None));
            }
            let hdr_painter = ui.painter_at(header);
            royal::header(&hdr_painter, header);
            hdr_painter.line_segment([header.left_bottom(), header.right_bottom()], Stroke::new(1.0, theme::LINE_STRONG));
            let title_galley = theme::caps(&hdr_painter, &tr("Adventures"), 12.5, theme::OCHRE_BRIGHT);
            hdr_painter.galley(
                pos2(header.left() + 20.0, header.center().y - title_galley.size().y / 2.0 + theme::serif_nudge(12.5 * 1.32)),
                title_galley,
                theme::OCHRE_BRIGHT,
            );
            let mut right = ui.new_child(
                UiBuilder::new()
                    .max_rect(Rect::from_min_max(pos2(header.left() + 12.0, header.top()), pos2(header.right() - 12.0, header.bottom())))
                    .layout(Layout::right_to_left(Align::Center)),
            );
            close |= theme::close_button(&mut right).clicked();
        });
        if close || (popup.dismissed && self.confirm.is_none() && self.message.is_none()) {
            self.adventure_modal_open = false;
            self.adventure_renaming = None;
            self.adventure_importing = false;
        }
        actions
    }

    pub fn overlay_feedback(&mut self, ctx: &egui::Context, actions: &mut Vec<Action>) {
        let now = Instant::now();
        if !self.game_running {
            if self.toast.as_ref().is_some_and(|(_, since)| now.duration_since(*since).as_secs_f32() >= 3.0) {
                self.toast = None;
            }
            if let Some((text, since)) = &self.toast {
                let age = now.duration_since(*since).as_secs_f32();
                notices::toast(ctx, &tr(text), None, age, 3.0 - age);
            }
        }
        if !self.multiplayer_open && !self.adventure_modal_open {
            if let Some(sync) = &self.adventure_sync {
                let top = self.menu_open.then_some(TOP_BAR_HEIGHT + 12.0);
                match &sync.kind {
                    AdventureSyncKind::WaitingHost => {
                        notices::sync_toast(ctx, &tr("Waiting for the host's save…"), None, top);
                    }
                    AdventureSyncKind::Downloading { fraction, .. } => {
                        notices::sync_toast(ctx, &tr("Syncing adventure…"), Some(*fraction), top);
                    }
                    AdventureSyncKind::Verifying => {
                        notices::sync_toast(ctx, &tr("Verifying save…"), Some(1.0), top);
                    }
                    AdventureSyncKind::Idle | AdventureSyncKind::Synced | AdventureSyncKind::Failed(_) => {}
                }
            }
        }
        if !self.menu_open {
            if let Some(confirm) = self.confirm.clone() {
                self.confirm_dialog(ctx, confirm, actions);
            }
        }
    }

    /// The room's players, its free spots, and its Download Play.
    fn mp_players(&mut self, ui: &mut Ui, room: &RoomView, actions: &mut Vec<Action>, settings: &Settings) {
        if let Some(sync) = &room.adventure {
            if !matches!(sync.kind, AdventureSyncKind::Idle) {
                self.mp_adventure_sync_card(ui, sync, actions);
            }
        }
        if let Some(view) = &self.internet {
            if view.reconnecting {
                theme::status(ui, "Reconnecting…", theme::OCHRE_BRIGHT);
            }
            for (id, name) in &view.pending {
                theme::card_frame().show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(RichText::new(tf("{} wants to join", &[name])).font(theme::semibold(15.0)).color(theme::OCHRE_BRIGHT));
                    ui.horizontal_wrapped(|ui| {
                        for (yes, label) in [(true, "Accept"), (false, "Decline")] {
                            if theme::button_sized(ui, label, if yes { Tone::Primary } else { Tone::Secondary }, 30.0).clicked() {
                                actions.push(Action::InternetDecide(*id, yes));
                            }
                        }
                    });
                });
            }
        }
        theme::section(ui, "Players");
        let hosting = room.hosting();
        for member in &room.members {
            member_card(ui, member, hosting, actions);
        }
        if room.members.len() < room.most {
            free_spot(ui, room.most - room.members.len());
        }
        theme::section(ui, "Your Link");
        self.mp_link_shortcut(ui, settings);
        if let Some(note) = &room.coop_note {
            ui.add_space(4.0);
            ui.add(egui::Label::new(RichText::new(tr(note).as_ref()).font(theme::regular(12.5)).color(theme::OCHRE)).wrap());
        }
        if let Some(download_play) = &room.download_play {
            theme::section(ui, "Download Play");
            match &download_play.doing {
                Some((doing, progress)) => {
                    ui.label(RichText::new(tr(doing).as_ref()).color(theme::TEXT));
                    if let Some(progress) = progress {
                        theme::progress_bar(ui, *progress, ui.available_width());
                    }
                    if theme::button(ui, "Leave", Tone::Secondary).clicked() {
                        actions.push(Action::DlpLeave);
                    }
                }
                None if download_play.offers.is_empty() => {
                    ui.label(RichText::new(tr("Nobody in the room offers Download Play right now.").as_ref()).font(theme::regular(12.5)).color(theme::TEXT_DIM));
                }
                None => {
                    for (index, offer) in download_play.offers.iter().enumerate() {
                        theme::card_frame().show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.horizontal(|ui| {
                                if let Some(pixels) = &offer.icon {
                                    let texture = self.dlp_icons.entry(offer.child).or_insert_with(|| {
                                        let image = egui::ColorImage::from_rgba_unmultiplied([ICON_SIZE, ICON_SIZE], pixels);
                                        ui.ctx().load_texture(format!("download play {:016X}", offer.child), image, egui::TextureOptions::LINEAR)
                                    });
                                    ui.add(egui::Image::new(&*texture).fit_to_exact_size(Vec2::splat(36.0)).corner_radius(6.0));
                                }
                                ui.vertical(|ui| {
                                    ui.label(RichText::new(&offer.title).font(theme::semibold(13.5)).color(theme::TEXT));
                                    ui.label(RichText::new(tf("From {}, {} of {} joined", &[&offer.host, &offer.guests, &offer.most])).font(theme::regular(12.0)).color(theme::TEXT_DIM));
                                });
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if ui.add_enabled_ui(offer.blocked.is_none(), |ui| theme::button(ui, "Join", Tone::Primary)).inner.clicked() {
                                        actions.push(Action::DlpJoin(index));
                                    }
                                });
                            });
                            if let Some(why) = &offer.blocked {
                                ui.add(egui::Label::new(RichText::new(tr(why).as_ref()).font(theme::regular(12.0)).color(theme::TEXT_DIM)).wrap());
                            }
                        });
                    }
                }
            }
        }
    }

    /// Invitations and settings for companions in this room.
    fn mp_invite(&mut self, ui: &mut Ui, settings: &mut Settings, room: &RoomView) {
        if let Some(view) = &self.internet {
            theme::section(ui, "Room code");
            theme::card_frame().inner_margin(Margin::symmetric(12, 10)).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new(&view.code).font(theme::mono(22.0)).color(theme::OCHRE_BRIGHT));
                    if theme::button(ui, "Copy", Tone::Secondary).clicked() {
                        ui.ctx().copy_text(view.code.clone());
                        self.toast = Some((tr("Code copied").into_owned(), Instant::now()));
                    }
                });
            });
            for (mac, ms) in &view.ping {
                if let Some(m) = room.members.iter().find(|m| m.mac == *mac) {
                    let colour = match ms { 0..=90 => theme::TEXT, 91..=180 => theme::OCHRE_BRIGHT, _ => theme::BAD };
                    ui.label(RichText::new(format!("{}  ·  {} ms", m.nickname, ms)).font(theme::semibold(13.0)).color(colour));
                }
            }
        } else if !room.addresses.is_empty() {
            theme::section(ui, "Invite");
            for (label, address) in &room.addresses {
                theme::card_frame().inner_margin(Margin::symmetric(12, 8)).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing.y = 2.0;
                            ui.label(theme::caps_text(&tr(label), 10.5, theme::TEXT_FAINT));
                            ui.label(RichText::new(address).font(theme::mono(13.5)).color(theme::TEXT));
                        });
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if theme::button(ui, "Copy", Tone::Secondary).on_hover_text(tr("Copy it, to paste it where the others will read it.").as_ref()).clicked() {
                                ui.ctx().copy_text(address.clone());
                                self.toast = Some((tf("{} copied", &[address]), Instant::now()));
                            }
                        });
                    });
                });
            }
            ui.add(
                egui::Label::new(
                    RichText::new(tr("Local network").as_ref())
                        .font(theme::regular(12.0))
                        .color(theme::TEXT_FAINT),
                )
                .wrap(),
            );
        }
        mp_coop_options(ui, settings);
    }

    /// Floating live Co-op Debug window with mailbox telemetry and controls.
    pub fn coop_debug(&mut self, ctx: &egui::Context, debug: &mut CoopDebug, send_rate: &mut CoopSendRate, view: Option<&CoopDebugView>) {
        if !self.coop_debug_open {
            return;
        }
        let Some(view) = view else { return };
        let screen = ctx.content_rect();
        let width = 620.0_f32.min(screen.width() - 24.0).max(300.0);
        let max_body = (screen.height() - 88.0).max(180.0);
        let mut closed = false;
        let magic_ok = view.game_running && view.mailbox_magic == view.expected_magic;
        let hook_ok = view.game_running && view.hook_version == view.expected_hook_version;

        egui::Window::new("coop_debug")
            .id(Id::new("coop_debug"))
            .order(Order::Tooltip)
            .title_bar(false)
            .frame(theme::dialog_frame())
            .collapsible(false)
            .resizable(false)
            .movable(true)
            .auto_sized()
            .constrain_to(screen.shrink(8.0))
            .max_width(width)
            .max_height((screen.height() - 16.0).max(200.0))
            .default_pos(pos2((screen.right() - width - 16.0).max(12.0), 16.0))
            .show(ctx, |ui| {
                ui.set_width(width);
                let mut tab = 0u8;
                closed = theme::tab_bar(ui, &[(0u8, "Co-op Debug")], &mut tab, |ui| {
                    if !view.game_running {
                        theme::chip(ui, "No game", theme::TEXT_DIM);
                    } else if magic_ok && hook_ok {
                        theme::chip(ui, &format!("{}  v{}", magic_label(view.mailbox_magic), view.hook_version), theme::GOOD);
                    } else {
                        theme::chip(ui, "Hook mismatch", theme::OCHRE);
                    }
                    theme::chip(ui, if view.effective_60hz { "60 Hz" } else { "30 Hz" }, theme::VIOLET_BRIGHT);
                });
                egui::Frame::new().inner_margin(Margin { left: 12, right: 10, top: 4, bottom: 8 }).show(ui, |ui| {
                    egui::ScrollArea::vertical().auto_shrink([false, true]).max_height(max_body).show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 3.0;
                        theme::section(ui, "Mailbox & Hook");
                        theme::card_frame().inner_margin(Margin::symmetric(10, 5)).show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            egui::Grid::new("coop_debug_mbox_grid").num_columns(2).spacing([14.0, 2.0]).show(ui, |ui| {
                                debug_row(
                                    ui,
                                    "Magic / version",
                                    &format!(
                                        "{} (0x{:08X}) · v{}/v{} · look=0x{:X} · f={}",
                                        magic_label(view.mailbox_magic),
                                        view.mailbox_magic,
                                        view.hook_version,
                                        view.expected_hook_version,
                                        view.local_colour,
                                        view.local_frame
                                    ),
                                    if magic_ok && hook_ok { theme::GOOD } else { theme::TEXT },
                                );
                                debug_row(
                                    ui,
                                    "Hook counters",
                                    &format!(
                                        "hb={}  upd={}  frm={}  col={}  slots=({},{})",
                                        view.counters.heartbeat,
                                        view.counters.update_calls,
                                        view.counters.frame_calls,
                                        view.counters.colour_calls,
                                        view.counters.slot_calls[0],
                                        view.counters.slot_calls[1]
                                    ),
                                    theme::TEXT,
                                );
                                let rend_color = if view.counters.renderer_cap > 0 && view.counters.renderer_used + 8 >= view.counters.renderer_cap {
                                    theme::OCHRE
                                } else {
                                    theme::TEXT
                                };
                                debug_row(ui, "Renderer queue", &format!("{} / {}", view.counters.renderer_used, view.counters.renderer_cap), rend_color);
                            });
                        });

                        theme::section(ui, &tf("Playback & Slots ({} peers)", &[&view.peer_count]));
                        for s in 0..SLOTS {
                            let slot = &view.slots[s];
                            theme::card_frame().inner_margin(Margin::symmetric(10, 5)).show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.horizontal(|ui| {
                                    ui.label(RichText::new(tf("Slot {}", &[&s])).font(theme::semibold(13.0)).color(theme::TEXT));
                                    if slot.occupied {
                                        theme::chip(ui, &format!("{} · {}", slot.label, tr(slot.colour.name())), swatch_colour(slot.colour));
                                        if slot.held {
                                            theme::chip(ui, "Held", theme::BAD);
                                        } else if slot.extrapolating {
                                            theme::chip(ui, "Extrapolating", theme::OCHRE);
                                        } else {
                                            theme::chip(ui, if slot.mbox_enabled { "Live" } else { "Idle" }, if slot.mbox_enabled { theme::GOOD } else { theme::TEXT_DIM });
                                        }
                                    } else {
                                        theme::chip(ui, "Empty", theme::TEXT_DIM);
                                        ui.label(
                                            RichText::new(format!("mbox_en={}  held=({}, {})", slot.mbox_enabled, slot.held_status[0], slot.held_status[1]))
                                                .font(theme::mono(11.0))
                                                .color(theme::TEXT_DIM),
                                        );
                                    }
                                });
                                if !slot.occupied {
                                    return;
                                }
                                ui.add_space(2.0);
                                egui::Grid::new(("coop_debug_slot_grid", s)).num_columns(2).spacing([14.0, 2.0]).show(ui, |ui| {
                                    let play = slot.play_frame.map_or("—".to_owned(), |f| format!("{f:.2}"));
                                    let latest = slot.latest_frame.map_or("—".to_owned(), |f| f.to_string());
                                    let lead = slot.lead_frames.map_or("—".to_owned(), |f| format!("{f:.2}f"));
                                    debug_row(
                                        ui,
                                        "Delay / Lead",
                                        &format!("target={:.1}f  play={play}  latest={latest}  lead={lead}  avg={:.2}f  n={}", view.target_delay_frames, slot.avg_lead, slot.sample_count),
                                        theme::TEXT,
                                    );
                                    debug_row(ui, "Jitter / State", &format!("{:.2} ms (dt {:.1} ms)  ·  mbox_en={}", slot.jitter_ms, slot.last_delta_ms, slot.mbox_enabled), theme::TEXT);
                                    debug_row(
                                        ui,
                                        "Anim seqs",
                                        &format!(
                                            "peer=({}, {})  mbox=({}, {})  app=({}, {})",
                                            slot.peer_anim_seq[0], slot.peer_anim_seq[1], slot.mbox_anim_seq[0], slot.mbox_anim_seq[1], slot.mbox_anim_applied[0], slot.mbox_anim_applied[1]
                                        ),
                                        theme::TEXT,
                                    );
                                    debug_row(
                                        ui,
                                        "Held / VFX",
                                        &format!(
                                            "sword={} ({})  shield={} ({})  ·  efx pend={} act={}",
                                            slot.held_status[0],
                                            held_status_label(slot.held_status[0]),
                                            slot.held_status[1],
                                            held_status_label(slot.held_status[1]),
                                            slot.efx_pending,
                                            slot.efx_active
                                        ),
                                        theme::TEXT,
                                    );
                                });
                            });
                        }

                        theme::section(ui, "Held Items & Attack VFX");
                        theme::card_frame().inner_margin(Margin::symmetric(10, 5)).show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            egui::Grid::new("coop_debug_heaps_grid").num_columns(2).spacing([14.0, 2.0]).show(ui, |ui| {
                                debug_row(
                                    ui,
                                    "Heaps (held / vfx)",
                                    &format!(
                                        "held=0x{:X}/0x{:X} ({})  ·  efx=0x{:X}/0x{:X} ({})",
                                        view.held_heap_block, view.held_heap_ptr, view.held_heap_allocs, view.efx_heap_block, view.efx_heap_ptr, view.efx_heap_allocs
                                    ),
                                    theme::TEXT,
                                );
                                let bcolor = if view.efx_bank_status >= 0xE000 { theme::BAD } else { theme::TEXT };
                                debug_row(
                                    ui,
                                    "VFX runtime",
                                    &format!(
                                        "banks=0x{:X}  act={}  ring={}  ret={}  ·  local={} tx={}",
                                        view.efx_bank_status, view.efx_active_cnt, view.efx_ring_head, view.efx_retired, view.efx_local_active, view.efx_tx_pending
                                    ),
                                    bcolor,
                                );
                            });
                        });

                        theme::section(ui, "Live Controls");
                        let tile_w = ((ui.available_width() - 8.0) / 2.0).max(120.0);
                        egui::Grid::new("coop_debug_toggles_grid").num_columns(2).spacing([8.0, 4.0]).show(ui, |ui| {
                            debug_toggle_tile(ui, tile_w, "No held items (no_held)", "Hide sword and shield models on remote companions.", &mut debug.no_held);
                            debug_toggle_tile(ui, tile_w, "Trace anim (trace_anim)", "Log your Link's and the companion's animation clips every frame, to compare them.", &mut debug.trace_anim);
                            ui.end_row();
                            debug_toggle_tile(ui, tile_w, "Trace VFX (trace_efx)", "Log companion attack VFX capture, playback and unload.", &mut debug.trace_efx);
                            debug_toggle_tile(ui, tile_w, "Interp logs (log_diagnostic)", "Log GPU 120 FPS draw-matching diagnostics.", &mut debug.log_diagnostic);
                            ui.end_row();
                        });
                        theme::custom_row(ui, "Send cadence", |ui| {
                            if theme::segment(ui, "30 Hz", *send_rate == CoopSendRate::Hz30, 64.0).clicked() {
                                *send_rate = CoopSendRate::Hz30;
                            }
                            if theme::segment(ui, "60 Hz", *send_rate == CoopSendRate::Hz60, 64.0).clicked() {
                                *send_rate = CoopSendRate::Hz60;
                            }
                            if theme::segment(ui, "Auto", *send_rate == CoopSendRate::Auto, 64.0).clicked() {
                                *send_rate = CoopSendRate::Auto;
                            }
                        });
                    });
                });
            });
        if closed {
            self.coop_debug_open = false;
        }
    }

    /// Keep the middle of the playfield clear. On the title screen, cover
    /// the inactive title buttons instead. The controls stay in tab order.
    fn tunic_window(&mut self, ctx: &egui::Context, settings: &mut Settings, top: f32) {
        let mut close = false;
        let mut more = false;
        let size = vec2(426.0, 492.0);
        let width = ctx.content_rect().width();
        let offset = if self.menu_open && width >= 760.0 { (width - size.x) * 0.5 - (width * 0.045).min(86.0) } else { 0.0 };
        let popup = theme::modal_at(ctx, "tunic_case", size, top, offset, |ui| {
            let frame = ui.max_rect();
            let compact = frame.height() < 375.0;
            let head = if compact { 42.0 } else { 76.0 };
            let margin = if compact { 10.0 } else { 18.0 };
            let title = Rect::from_min_size(frame.min, vec2(frame.width(), head));
            let inside = frame.shrink2(vec2(margin, 0.0));
            let content = Rect::from_min_max(pos2(inside.left(), title.bottom() + 4.0), inside.right_bottom() - vec2(0.0, margin));
            let mut rack = ui.new_child(UiBuilder::new().max_rect(content).layout(Layout::top_down(Align::Min)));
            rack.spacing_mut().item_spacing.y = if compact { 3.0 } else { 7.0 };
            let bottom = theme::ROW_HEIGHT + 28.0 + rack.spacing().item_spacing.y * 2.0;
            wardrobe(&mut rack, &mut settings.link_colour, (content.height() - bottom).max(128.0));
            theme::toggle_row(&mut rack, "Wear in solo too", &mut settings.solo_tunic);
            rack.horizontal(|ui| {
                let label = if self.return_to_multiplayer { "Back to Multiplayer" } else { "Profile & HUD" };
                if theme::button(ui, label, Tone::Quiet).clicked() {
                    if self.return_to_multiplayer {
                        close = true;
                    } else {
                        more = true;
                    }
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    close |= theme::button(ui, "Done", Tone::Primary).clicked();
                });
            });
            royal::header(ui.painter(), title);
            let side = if compact { 32.0 } else { 60.0 };
            let center = title.left_center() + vec2(margin + side * 0.5, 0.0);
            inventory::tunic(ui.painter(), center, side, settings.link_colour);
            let at = center + vec2(side * 0.5 + 12.0, 0.0);
            if !compact {
                ui.painter().text(at - vec2(0.0, 16.0), Align2::LEFT_CENTER, tr("Equipped"), theme::semibold(12.5), theme::OCHRE);
            }
            let name = garment_name(settings.link_colour);
            let y = if compact { 2.0 } else { 14.0 };
            let label = theme::fit(ui.painter(), name, theme::display(if compact { 18.0 } else { 23.0 }), theme::TEXT, ui.max_rect().right() - at.x);
            ui.painter().galley(at + vec2(0.0, y - label.size().y / 2.0), label, theme::TEXT);
            let mut exit = ui.new_child(UiBuilder::new().max_rect(title.shrink2(vec2(12.0, 0.0))).layout(Layout::right_to_left(Align::Center)));
            close |= theme::close_button(&mut exit).clicked();
        });
        if more {
            self.quick_tunics = false;
        } else if close || (popup.dismissed && !self.has_foreground_dialog()) {
            self.quick_tunics = false;
            self.settings_open = false;
            self.multiplayer_open = self.return_to_multiplayer;
            self.return_to_multiplayer = false;
        }
    }

    pub fn settings(&mut self, ctx: &egui::Context, settings: &mut Settings, own: bool) -> Vec<Action> {
        let mut actions = Vec::new();
        if !self.settings_open {
            return actions;
        }
        let before = settings.clone();
        let top = if self.menu_open { TOP_BAR_HEIGHT } else { 0.0 };
        if self.quick_tunics && self.settings_tab == SettingsTab::Link {
            self.tunic_window(ctx, settings, top);
            if *settings != before {
                actions.push(Action::Settings);
            }
            return actions;
        }
        self.quick_tunics = false;
        let mut closed = false;
        if let Some((_, since)) = self.armed {
            if since.elapsed() > Duration::from_secs(3) {
                self.armed = None;
            }
        }
        let popup = theme::modal(ctx, "settings", vec2(960.0, 620.0), top, |ui| {
            let tabs: Vec<(SettingsTab, &str)> = SettingsTab::ALL.iter().map(|&tab| (tab, tab.label())).collect();
            let mut tab = self.settings_tab;
            closed = theme::tab_bar(ui, &tabs, &mut tab, |ui| {
                if own {
                    theme::chip(ui, "Per game", theme::VIOLET_BRIGHT);
                }
            });
            let step = ui.input(|input| i32::from(input.key_pressed(Key::PageDown)) - i32::from(input.key_pressed(Key::PageUp)));
            if step != 0 {
                let at = SettingsTab::ALL.iter().position(|&t| t == tab).unwrap_or(0) as i32;
                tab = SettingsTab::ALL[(at + step).rem_euclid(SettingsTab::ALL.len() as i32) as usize];
            }
            if tab != self.settings_tab {
                self.settings_tab = tab;
                self.settings_search.clear();
                if tab != SettingsTab::Link {
                    self.return_to_multiplayer = false;
                }
            }

            let body = ui.available_rect_before_wrap();
            ui.allocate_rect(body, Sense::hover());
            let left_width = (body.width() * 0.6).max(body.width().min(392.0)).floor();
            let left = Rect::from_min_max(body.min, pos2(body.left() + left_width, body.bottom()));
            let right = Rect::from_min_max(pos2(left.right(), body.top()), body.max);
            ui.painter().line_segment([pos2(left.right(), body.top() + 14.0), pos2(left.right(), body.bottom() - 14.0)], Stroke::new(1.0, theme::LINE));

            self.detail = None;
            let mut rows = ui.new_child(UiBuilder::new().max_rect(left.shrink2(vec2(0.0, 0.0))).layout(Layout::top_down(Align::Min)));
            egui::ScrollArea::vertical().id_salt("settings rows").auto_shrink([false, false]).show(&mut rows, |ui| {
                egui::Frame::new().inner_margin(Margin { left: 18, right: 16, top: 12, bottom: 16 }).show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 6.0;
                    ui.add(theme::text_field(&mut self.settings_search, "Search settings").desired_width(f32::INFINITY));
                    let query = self.settings_search.trim().to_lowercase();
                    if query.is_empty() {
                        self.settings_page(ui, self.settings_tab, settings, own, &mut actions);
                    } else {
                        let mut any = false;
                        for page in SettingsTab::ALL {
                            if tab_matches(&query, page) {
                                any = true;
                                theme::section(ui, page.label());
                                self.settings_page(ui, page, settings, own, &mut actions);
                            }
                        }
                        if !any {
                            ui.add_space(12.0);
                            ui.label(RichText::new(tf("Nothing matches \u{201c}{}\u{201d}.", &[&self.settings_search.trim()])).color(theme::TEXT_DIM));
                        }
                    }
                });
            });

            let mut pane = ui.new_child(UiBuilder::new().max_rect(right).layout(Layout::top_down(Align::Min)));
            egui::ScrollArea::vertical().id_salt("settings detail").auto_shrink([false, false]).show(&mut pane, |ui| {
                egui::Frame::new().inner_margin(Margin { left: 20, right: 20, top: 16, bottom: 16 }).show(ui, |ui| {
                    self.detail_pane(ui, settings, &mut actions);
                });
            });
        });

        let top_modal_clear = self.game_settings.is_none() && !self.mods_open && !self.albw_essentials_open && !self.has_foreground_dialog();
        if popup.dismissed && top_modal_clear && (self.rebinding.is_some() || self.rebinding_pad.is_some()) {
            self.rebinding = None;
            self.rebinding_pad = None;
        } else if closed || (popup.dismissed && top_modal_clear) {
            self.settings_open = false;
            self.rebinding = None;
            self.rebinding_pad = None;
            self.return_to_multiplayer = false;
        }
        if *settings != before {
            actions.push(Action::Settings);
        }
        actions
    }

    fn describe(&mut self, row: &theme::RowState, title: &str, body: &str) {
        if row.hot {
            self.detail = Some(Detail {
                title: tr(title).into_owned(),
                body: tr(body).into_owned(),
            });
        }
    }

    fn settings_page(&mut self, ui: &mut Ui, page: SettingsTab, settings: &mut Settings, own: bool, actions: &mut Vec<Action>) {
        match page {
            SettingsTab::General => self.page_general(ui, settings, actions),
            SettingsTab::Video => self.page_video(ui, settings),
            SettingsTab::Layout => self.page_layout(ui, settings, actions),
            SettingsTab::Input => self.page_input(ui, settings),
            SettingsTab::Audio => self.page_audio(ui, settings, actions),
            SettingsTab::Gameplay => self.page_gameplay(ui, settings, actions),
            SettingsTab::Link => self.page_link(ui, settings),
            SettingsTab::Cheats => self.page_cheats(ui, actions),
            SettingsTab::Tools => self.page_tools(ui, settings, own, actions),
        }
    }

    fn page_link(&mut self, ui: &mut Ui, settings: &mut Settings) {
        if self.return_to_multiplayer {
            ui.horizontal(|ui| {
                if theme::button_sized(ui, "Back to Multiplayer", Tone::Secondary, 28.0).clicked() {
                    self.settings_open = false;
                    self.return_to_multiplayer = false;
                    self.multiplayer_open = true;
                }
            });
            ui.add_space(4.0);
        }
        wardrobe(ui, &mut settings.link_colour, (ui.available_width() * 0.57).clamp(222.0, 301.0));
        theme::section(ui, "Solo & Identity");
        let row = theme::toggle_row(ui, "Apply tunic colour in solo", &mut settings.solo_tunic);
        self.describe(&row, "Apply tunic colour in solo", "Wear your chosen tunic colour outside multiplayer as well. Turn off to show the tunic currently equipped in your save.");
        let row = theme::custom_row(ui, "Nickname", |ui| {
            ui.add(theme::text_field(&mut settings.nickname, "Player").char_limit(10).desired_width(ui.available_width().min(200.0)));
        });
        self.describe(&row, "Nickname", "The name others see in multiplayer rooms, and the console's own nickname.");
        theme::section(ui, "Companions & HUD");
        let row = theme::toggle_row(ui, "Companion nametags", &mut settings.show_nametags);
        self.describe(&row, "Companion nametags", "Show each other player's nickname floating above their Link in the same room. Never shown on your own Link.");
        if settings.show_nametags {
            let row = theme::choice_row(ui, "Nametag size", &mut settings.nametag_size, &options(&NametagSize::ALL, NametagSize::name));
            self.describe(&row, "Nametag size", "Adjust the scale of companion nametags on the top screen.");
        }
        let row = theme::toggle_row(ui, "Off-screen pointers", &mut settings.show_offscreen_pointers);
        self.describe(&row, "Off-screen pointers", "Show a directional edge pointer with the companion's coloured Link head icon when they are in your room but off-screen.");
        let row = theme::toggle_row(ui, "Companion bomb damage", &mut settings.bomb_friendly_fire);
        self.describe(&row, "Companion bomb damage", "Allow explosions from a companion's bombs to hurt and knock back your Link when standing inside the blast radius.");
        let row = theme::toggle_row(ui, "Auto-join boss arenas", &mut settings.auto_join_boss);
        self.describe(&row, "Auto-join boss arenas", "Automatically warp into a boss arena when a companion starts a boss fight.");
    }

    fn page_general(&mut self, ui: &mut Ui, settings: &mut Settings, actions: &mut Vec<Action>) {
        theme::section(ui, "Library");
        let folder = settings.games.as_ref().and_then(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| tr("None").into_owned());
        let has_folder = settings.games.is_some();
        let row = theme::custom_row(ui, "Games folder", |ui| {
            if ui.add_enabled_ui(has_folder, |ui| theme::button_sized(ui, "Rescan", Tone::Secondary, 24.0)).inner.clicked() {
                actions.push(Action::Rescan);
            }
            if theme::button_sized(ui, "Choose", Tone::Secondary, 24.0).clicked() {
                actions.push(Action::ChooseFolder);
            }
            ui.add(egui::Label::new(RichText::new(folder).font(theme::regular(13.0)).color(theme::TEXT)).truncate());
        });
        self.describe(&row, "Games folder", "The folder ALBW looks in for decrypted .3ds, .cci, .cxi and .cia files of your own cartridges.");
        let row = theme::choice_row(ui, "Console language", &mut settings.language, &options(&Language::ALL, Language::name));
        self.describe(&row, "Console language", "The language the console tells games to use. A Link Between Worlds EUR picks its text language from it. Applies when a game starts or is reset.");
        let row = interface_language(ui, settings);
        self.describe(&row, "Interface language", "The language ALBW's menus and messages use.");

        theme::section(ui, "Emulation");
        let row = theme::choice_row(ui, "Code path", &mut settings.recompiled, &[(true, "Native C"), (false, "Interpreter")]);
        self.describe(&row, "Code path", "Native C runs the game's code recompiled ahead of time to C, much faster. The interpreter runs it instruction by instruction, and is used anyway until a game is recompiled. Applies when a game starts or is reset.");
        let row = theme::choice_row(ui, "Graphics API", &mut settings.renderer, &[(Renderer::Vulkan, "Vulkan"), (Renderer::OpenGl, "OpenGL")]);
        self.describe(&row, "Graphics API", "Vulkan is the fastest on most GPUs and the only one with frame interpolation. OpenGL is there for drivers Vulkan misbehaves on. Applies the next time ALBW opens.");

        theme::section(ui, "Saves");
        let row = theme::action_row(ui, "Import Azahar save", None);
        if row.response.clicked() {
            actions.push(Action::ImportAzaharSave);
        }
        self.describe(&row, "Import Azahar save", "Copies the newest A Link Between Worlds save from Azahar into ALBW's save folder. Azahar's own copy is left as it is.");
        let row = theme::action_row(ui, "Open save folder", Some("user/savedata"));
        if row.response.clicked() {
            actions.push(Action::OpenSaveFolder);
        }
        self.describe(&row, "Open save folder", "Where the game's save files are kept. Back them up from there.");
        let portable = crate::settings::portable_user_dir().is_some();
        let row = theme::info_row(ui, "Data location", if portable { "Portable, next to ALBW" } else { "AppData" }, theme::TEXT_DIM);
        self.describe(&row, "Data location", "With a user folder next to the program, settings and saves stay in it, so the whole folder can be moved or copied.");

        if !self.update_status.is_empty() {
            theme::section(ui, "Updates");
            let row = theme::toggle_row(ui, "Automatic updates", &mut settings.auto_updates);
            self.describe(&row, "Automatic updates", "Check stable GitHub releases at startup. Install after closing all ALBW windows. Your saves, settings and mods stay in place.");
            theme::info_row(ui, "GitHub", &tr(&self.update_status), theme::TEXT_DIM);
        }

        theme::section(ui, "Title screen");
        let has_background = settings.background.is_some();
        let row = theme::custom_row(ui, "Backdrop", |ui| {
            if theme::button_sized(ui, "Choose", Tone::Secondary, 24.0).clicked() {
                actions.push(Action::ChooseBackground);
            }
            if has_background && theme::button_sized(ui, "Default", Tone::Secondary, 24.0).clicked() {
                settings.background = None;
            }
            let name = settings.background.as_ref().and_then(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| tr("Default").into_owned());
            ui.add(egui::Label::new(RichText::new(name).font(theme::regular(13.0)).color(theme::TEXT)).truncate());
        });
        self.describe(&row, "Backdrop", "A picture of your own behind the title screen, such as a screenshot of the game.");
        if has_background {
            let row = theme::slider_row(ui, "Backdrop opacity", &mut settings.background_opacity, 0.15..=1.0, 0.05, |v| format!("{:.0}%", v * 100.0));
            self.describe(&row, "Backdrop opacity", "How strongly your picture shows through the title screen's shade.");
        }
    }

    fn page_video(&mut self, ui: &mut Ui, settings: &mut Settings) {
        theme::section(ui, "Rendering");
        let row = theme::choice_row(ui, "Internal resolution", &mut settings.resolution, &RESOLUTIONS);
        self.describe(&row, "Internal resolution", "How many times the console's 400 x 240 the 3D is drawn at. 4x suits 1080p, 6x suits 1440p. Applies when a game starts or is reset.");
        let row = theme::toggle_row(ui, "Hardware rasterizer", &mut settings.hardware_rasterizer);
        self.describe(&row, "Hardware rasterizer", "Draws the 3D on your GPU. Off, the CPU draws it, at native resolution only and much slower. Applies when a game starts or is reset.");
        let row = theme::toggle_row(ui, "HD texture packs", &mut settings.texture_packs);
        self.describe(&row, "HD texture packs", "Loads Azahar style texture packs from the game's mods folder. Pick which ones under Mods.");

        theme::section(ui, "Pacing");
        let row = theme::choice_row(ui, "Frame rate", &mut settings.target_fps, &options(&FpsTarget::ALL, fps_short));
        self.describe(&row, "Frame rate", "The game always runs at its own speed, 60 pictures a second. 120 shows a picture in between each two of its own, smoother on a screen at 120 Hz or more. 120 needs Vulkan and the hardware rasterizer. To run the game faster, use the speed-up button, under Controls.");
        let row = theme::toggle_row(ui, "VSync", &mut settings.vsync);
        self.describe(&row, "VSync", "Waits for the screen's refresh to present, so frames never tear. Off lowers latency.");
        let can_interpolate = settings.hardware_rasterizer && settings.renderer == Renderer::Vulkan;
        let row = ui.add_enabled_ui(can_interpolate, |ui| theme::toggle_row(ui, "Frame interpolation", &mut settings.frame_interpolation)).inner;
        self.describe(&row, "Frame interpolation", "Blends an extra frame between the game's own, turning 30 FPS scenes into 60. Needs Vulkan and the hardware rasterizer.");

        theme::section(ui, "Image");
        let row = theme::choice_row(ui, "Upscale filter", &mut settings.filter, &options(&Filter::ALL, Filter::name));
        self.describe(&row, "Upscale filter", "How the screens are scaled to the window. Smooth blends, Sharp keeps edges crisp, Pixels keeps every pixel square.");
        let row = theme::toggle_row(ui, "Integer scaling", &mut settings.integer_scale);
        self.describe(&row, "Integer scaling", "Scales the screens by whole multiples only, leaving borders, so pixels stay even.");
        let row = theme::choice_row(ui, "Top screen aspect", &mut settings.top_shape, &[(TopShape::Console, "5:3"), (TopShape::Wide16x9, "16:9"), (TopShape::Wide21x9, "21:9")]);
        self.describe(&row, "Top screen aspect", "The top screen's shape. 16:9 and 21:9 only look right with a matching widescreen code turned on.");
        let row = theme::choice_row(ui, "Rotation", &mut settings.orientation, &options(&Orientation::ALL, Orientation::name));
        self.describe(&row, "Rotation", "Turns the screens, for games held sideways.");

        theme::section(ui, "Stereoscopic 3D");
        let row = theme::choice_row(ui, "3D mode", &mut settings.stereo, &options(&Stereo3d::ALL, Stereo3d::name));
        self.describe(&row, "3D mode", "Shows the top screen's 3D for glasses or 3D displays.");
        if settings.stereo != Stereo3d::Off {
            let mut depth = settings.depth_3d as f32;
            let row = theme::slider_row(ui, "3D depth", &mut depth, 0.0..=100.0, 1.0, |v| format!("{v:.0}%"));
            settings.depth_3d = depth.round() as u32;
            self.describe(&row, "3D depth", "How far apart the two eyes' pictures are.");
        }
    }

    fn page_layout(&mut self, ui: &mut Ui, settings: &mut Settings, actions: &mut Vec<Action>) {
        theme::section(ui, "Arrangement");
        let row = theme::choice_row(ui, "Screen layout", &mut settings.layout, &options(&Screens::ALL, layout_short));
        self.describe(&row, "Screen layout", &tf("{}. F9 goes through the layouts while playing.", &[&tr(settings.layout.name())]));
        let row = theme::custom_row(ui, "Presets", |ui| {
            let presets = [("Streamer", CustomLayoutSettings::streamer_dual()), ("Cinema", CustomLayoutSettings::cinema()), ("Corner", CustomLayoutSettings::large_top_corner())];
            for (label, preset) in presets {
                let active = settings.layout == Screens::Custom && settings.custom_layout == preset;
                if theme::segment(ui, label, active, 74.0).clicked() {
                    settings.layout = Screens::Custom;
                    settings.custom_layout = preset;
                }
            }
        });
        self.describe(&row, "Presets", "Ready made custom layouts: a big top screen with the bottom one tucked in a corner, or beside it for streaming.");

        let mut value = effective_custom_layout(settings.layout, settings.custom_layout);
        let before = value;
        theme::section(ui, "Top screen");
        let row = theme::toggle_row(ui, "Show top screen", &mut value.top_visible);
        self.describe(&row, "Show top screen", "Hide it to play on the bottom screen alone.");
        let row = theme::slider_row(ui, "Top size", &mut value.top_scale, 0.25..=2.5, 0.05, |v| format!("{v:.2}x"));
        self.describe(&row, "Top size", "The top screen's size, 1x being half the window's height.");
        let row = theme::slider_row(ui, "Top across", &mut value.top_x, 0.08..=0.92, 0.01, |v| format!("{:.0}%", v * 100.0));
        self.describe(&row, "Top across", "Where the top screen's middle sits from the window's left edge.");
        let row = theme::slider_row(ui, "Top down", &mut value.top_y, 0.08..=0.92, 0.01, |v| format!("{:.0}%", v * 100.0));
        self.describe(&row, "Top down", "Where the top screen's middle sits from the window's top edge.");
        theme::section(ui, "Bottom screen");
        let row = theme::toggle_row(ui, "Show bottom screen", &mut value.bottom_visible);
        self.describe(&row, "Show bottom screen", "Hide it to play on the top screen alone. The touchpad still touches it.");
        let row = theme::slider_row(ui, "Bottom size", &mut value.bottom_scale, 0.25..=2.5, 0.05, |v| format!("{v:.2}x"));
        self.describe(&row, "Bottom size", "The bottom screen's size, 1x being half the window's height.");
        let row = theme::slider_row(ui, "Bottom across", &mut value.bottom_x, 0.08..=0.92, 0.01, |v| format!("{:.0}%", v * 100.0));
        self.describe(&row, "Bottom across", "Where the bottom screen's middle sits from the window's left edge.");
        let row = theme::slider_row(ui, "Bottom down", &mut value.bottom_y, 0.08..=0.92, 0.01, |v| format!("{:.0}%", v * 100.0));
        self.describe(&row, "Bottom down", "Where the bottom screen's middle sits from the window's top edge.");
        if value != before {
            value.clamp_safe();
            settings.custom_layout = value;
            settings.layout = Screens::Custom;
        }
        let row = theme::action_row(ui, "Reset custom layout", None);
        if row.response.clicked() {
            settings.custom_layout.reset_defaults();
            settings.layout = Screens::Custom;
        }
        self.describe(&row, "Reset custom layout", "Puts both screens back where the custom layout starts.");

        theme::section(ui, "Window");
        let mut scale = settings.scale.clamp(1, 6);
        let row = theme::choice_row(ui, "Window size", &mut scale, &[(1, "1x"), (2, "2x"), (3, "3x"), (4, "4x"), (5, "5x"), (6, "6x")]);
        settings.scale = scale;
        self.describe(&row, "Window size", "The window's size when it opens, in multiples of the console's screens.");
        let row = theme::action_row(ui, "Fullscreen", Some("F11"));
        if row.response.clicked() {
            actions.push(Action::Fullscreen);
        }
        self.describe(&row, "Fullscreen", "Fills the screen with the window. F11 goes back.");
    }

    fn page_input(&mut self, ui: &mut Ui, settings: &mut Settings) {
        theme::section(ui, "Speed up");
        if self.in_multiplayer {
            ui.label(RichText::new(tr("Solo only — disabled while in a multiplayer room.").as_ref()).font(theme::regular(12.0)).color(theme::OCHRE));
        }
        ui.add_enabled_ui(!self.in_multiplayer, |ui| {
            let row = theme::choice_row(ui, "Speed", &mut settings.speed_up, &options(&SpeedUp::ALL, SpeedUp::name));
            self.describe(&row, "Speed", "How fast the speed-up button runs the game. Solo only; disabled in multiplayer. Max goes as fast as the computer can. The sound stops while the game is sped up.");
            let row = theme::choice_row(ui, "Button", &mut settings.speed_up_toggles, &[(false, "Hold"), (true, "Press to toggle")]);
            self.describe(&row, "Speed-up button", "Hold: the game is sped up while the button is held. Press to toggle: one press speeds it up, the next brings it back.");
            let key = if self.rebinding == Some(SPEED_UP_BINDING) { "Press a key…".to_owned() } else { key_name(settings.speed_up_key) };
            let row = theme::action_row(ui, "Keyboard key", Some(&key));
            if row.response.clicked() {
                self.rebinding = Some(SPEED_UP_BINDING);
                self.rebinding_pad = None;
            }
            self.describe(&row, "Speed-up key", "The key that speeds the game up, Tab as it comes. A key one of the console's buttons is on keeps to that button.");
            let pad = if self.rebinding_pad == Some(SPEED_UP_BINDING) { "Press a button…".to_owned() } else { button_name(settings.speed_up_button).to_owned() };
            let row = theme::action_row(ui, "Controller button", Some(&pad));
            if row.response.clicked() {
                self.rebinding_pad = Some(SPEED_UP_BINDING);
                self.rebinding = None;
            }
            self.describe(&row, "Speed-up button", "The controller button that speeds the game up, the right stick's click as it comes. A button one of the console's buttons is on keeps to that button.");
        });

        theme::section(ui, "DualSense");
        let row = theme::choice_row(ui, "Touchpad", &mut settings.touchpad_mode, &options(&TouchpadMode::ALL, touchpad_short));
        self.describe(&row, "Touchpad", "Press to touch: the finger aims, pressing the pad touches the bottom screen. Finger touch: resting a finger touches it.");
        if settings.touchpad_mode == TouchpadMode::ClickToTouch {
            let row = theme::toggle_row(ui, "Show where the finger aims", &mut settings.touchpad_marker);
            self.describe(&row, "Show where the finger aims", "A ring on the bottom screen follows the finger on the touchpad, and fills while pressing the pad touches there.");
        }
        let row = theme::toggle_row(ui, "Background input", &mut settings.allow_background_input);
        self.describe(&row, "Background input", "Keeps reading the controller while another window has focus.");

        theme::section(ui, "Controller buttons");
        let row = theme::action_row(ui, "Reset controller buttons", None);
        if row.response.clicked() {
            settings.pad = PadButtons::default();
            self.rebinding_pad = None;
        }
        self.describe(&row, "Reset controller buttons", "Puts every controller binding back as it came.");
        let waiting_pad = self.rebinding_pad;
        let mut chosen_pad = None;
        let pad: Vec<(String, String)> = settings.pad.all_mut().into_iter().enumerate().map(|(i, (name, button))| (name.to_owned(), if waiting_pad == Some(i) { "Press a button…".to_owned() } else { button_name(*button).to_owned() })).collect();
        binding_grid(ui, &pad, waiting_pad, |index| chosen_pad = Some(index));
        if let Some(index) = chosen_pad {
            self.rebinding_pad = Some(index);
            self.rebinding = None;
        }

        theme::section(ui, "Keyboard keys");
        let row = theme::action_row(ui, "Reset keyboard keys", None);
        if row.response.clicked() {
            settings.keys = Keys::default();
            self.rebinding = None;
        }
        self.describe(&row, "Reset keyboard keys", "Puts every key binding back as it came.");
        let waiting_key = self.rebinding;
        let mut chosen_key = None;
        let keys: Vec<(String, String)> = settings.keys.all_mut().into_iter().enumerate().map(|(i, (name, key))| (name.to_owned(), if waiting_key == Some(i) { "Press a key…".to_owned() } else { key_name(*key) })).collect();
        binding_grid(ui, &keys, waiting_key, |index| chosen_key = Some(index));
        if let Some(index) = chosen_key {
            self.rebinding = Some(index);
            self.rebinding_pad = None;
        }
    }

    fn page_audio(&mut self, ui: &mut Ui, settings: &mut Settings, actions: &mut Vec<Action>) {
        theme::section(ui, "Sound");
        let row = theme::slider_row(ui, "Volume", &mut settings.volume, 0.0..=1.0, 0.01, |v| format!("{:.0}%", v * 100.0));
        self.describe(&row, "Volume", "How loud the game plays.");
        let row = theme::toggle_row(ui, "Mute", &mut settings.mute);
        self.describe(&row, "Mute", "Silences the game without losing the volume set.");
        theme::section(ui, "Sensors");
        let row = theme::choice_row(ui, "Microphone", &mut settings.microphone, &options(&MicrophoneSource::ALL, MicrophoneSource::name));
        self.describe(&row, "Microphone", "What the console's microphone hears. Hold M to blow into it.");
        let row = theme::choice_row(ui, "Camera", &mut settings.camera, &options(&CameraSource::ALL, CameraSource::name));
        self.describe(&row, "Camera", "What the console's cameras see: your webcam, a picture, or nothing.");
        if settings.camera == CameraSource::Picture {
            let name = settings.camera_picture.as_ref().and_then(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned());
            let row = theme::action_row(ui, "Camera picture", Some(name.as_deref().unwrap_or("Choose")));
            if row.response.clicked() {
                actions.push(Action::ChooseCameraPicture);
            }
            self.describe(&row, "Camera picture", "The picture the cameras see.");
        }
    }

    fn page_gameplay(&mut self, ui: &mut Ui, settings: &mut Settings, actions: &mut Vec<Action>) {
        theme::section(ui, "A Link Between Worlds");
        let row = theme::action_row(ui, "Open ALBW Essentials", None);
        if row.response.clicked() {
            self.settings_open = false;
            self.albw_essentials_open = true;
        }
        self.describe(&row, "ALBW Essentials", "Hearts, rupees, move speed, position anchors and live game details, read from the running game.");
        let row = theme::action_row(ui, "Floating Essentials panel", Some("F4"));
        if row.response.clicked() {
            self.settings_open = false;
            actions.push(Action::ToggleEnhancementsPanel);
        }
        self.describe(&row, "Floating Essentials panel", "The same tools in a small window that stays open over the game while you play.");
        let row = theme::toggle_row(ui, "Essentials at start", &mut settings.quick_enhancements_open);
        self.describe(&row, "Essentials at start", "Opens the Essentials panel each time the game starts.");
        theme::section(ui, "Overlay");

        let row = theme::toggle_row(ui, "FPS counter", &mut settings.show_fps);
        self.describe(&row, "FPS counter", "How many frames a second the game draws, in the top right corner.");
        theme::section(ui, "Save states");
        let mut slot = self.slot.clamp(1, 9);
        let row = theme::custom_row(ui, "Slot", |ui| {
            for s in (1u8..=9).rev() {
                if theme::segment(ui, &s.to_string(), slot == s, 24.0).clicked() {
                    slot = s;
                }
            }
        });
        self.slot = slot;
        self.describe(&row, "Save state slot", "Where F5 saves the whole console's state and F8 loads it back. States are kept per game.");
    }

    fn page_cheats(&mut self, ui: &mut Ui, actions: &mut Vec<Action>) {
        theme::section(ui, "Cheats");
        if !self.game_running {
            ui.add(egui::Label::new(RichText::new(tr("Cheats belong to the running game. Start the game to turn its codes on, add some or reload them.").as_ref()).font(theme::regular(12.5)).color(theme::TEXT_DIM)).wrap());
            let row = theme::action_row(ui, "Open cheats folder", None);
            if row.response.clicked() {
                actions.push(Action::CheatsFolder);
            }
            self.describe(&row, "Cheats folder", "Where the cheats files are kept, one per game, in the Azahar format.");
            return;
        }
        let row = theme::action_row(ui, "Manage cheats", None);
        if row.response.clicked() {
            self.cheats_open = true;
        }
        self.describe(&row, "Manage cheats", "Turn the running game's codes on and off.");
        let row = theme::action_row(ui, "Open cheats folder", None);
        if row.response.clicked() {
            actions.push(Action::CheatsFolder);
        }
        self.describe(&row, "Cheats folder", "Where the cheats files are kept, one per game, in the Azahar format.");
        let row = theme::action_row(ui, "Reload cheats", None);
        if row.response.clicked() {
            actions.push(Action::ReloadCheats);
        }
        self.describe(&row, "Reload cheats", "Reads the running game's cheats file again, after editing it by hand.");
        theme::section(ui, "Add a code");
        ui.add(theme::text_field(&mut self.cheat_name, "Name").desired_width(f32::INFINITY));
        ui.add(egui::TextEdit::multiline(&mut self.cheat_code).hint_text(RichText::new("00000000 00000000").color(theme::TEXT_FAINT)).desired_rows(4).desired_width(f32::INFINITY).font(theme::mono(12.5)));
        ui.add_space(4.0);
        if theme::button(ui, "Add code", Tone::Primary).clicked() && !self.cheat_code.trim().is_empty() {
            actions.push(Action::AddCheat(std::mem::take(&mut self.cheat_name), std::mem::take(&mut self.cheat_code)));
        }
    }

    fn page_tools(&mut self, ui: &mut Ui, settings: &mut Settings, own: bool, actions: &mut Vec<Action>) {
        theme::section(ui, "Mods");
        let row = theme::action_row(ui, "Mods & texture packs", None);
        if row.response.clicked() {
            self.mods_open = true;
        }
        self.describe(&row, "Mods & texture packs", "Turn texture packs on and open the mods folders.");
        theme::section(ui, "Settings file");
        let row = theme::action_row(ui, "Export settings", None);
        if row.response.clicked() {
            actions.push(Action::ExportConfig);
        }
        self.describe(&row, "Export settings", "Saves all settings to a file, to keep or share.");
        let row = theme::action_row(ui, "Import settings", None);
        if row.response.clicked() {
            actions.push(Action::ImportConfig);
        }
        self.describe(&row, "Import settings", "Reads settings from a file exported before.");
        let armed = self.armed.is_some_and(|(what, _)| what == "reset");
        let row = theme::action_row(ui, "Reset all settings", Some(if armed { "Click again to reset" } else { "" }));
        if row.response.clicked() {
            if armed {
                let console_id = settings.console_id;
                *settings = Settings { console_id, ..Settings::default() };
                self.armed = None;
            } else {
                self.armed = Some(("reset", Instant::now()));
            }
        }
        self.describe(&row, "Reset all settings", "Puts every setting back as it came, the games folder and bindings included. Saves are not touched.");
        if own {
            ui.add_space(4.0);
            ui.label(RichText::new(tr("The running game has settings of its own. What you change here that it has its own value of changes for it alone, the rest for every game.").as_ref()).font(theme::regular(12.0)).color(theme::TEXT_DIM));
        }
        theme::section(ui, "Help");
        let row = theme::action_row(ui, "Multiplayer rooms", None);
        if row.response.clicked() {
            self.multiplayer_open = true;
        }
        self.describe(&row, "Multiplayer rooms", "Host or join a room for local wireless play over the network.");
        let row = theme::action_row(ui, "Co-op debug window", None);
        if row.response.clicked() {
            self.coop_debug_open = !self.coop_debug_open;
        }
        self.describe(&row, "Co-op debug window", "Inspect live co-op mailbox telemetry, playback clock, held items, VFX banks and debug toggles (F3).");
        let row = theme::action_row(ui, "Copy report info", None);
        if row.response.clicked() {
            actions.push(Action::CopyReport);
        }
        self.describe(&row, "Copy report info", "Copies the game's details and the end of the log, to paste in a bug report.");
    }

    /// Beside the settings: what the row pointed at does, and what the page shows live.
    fn detail_pane(&mut self, ui: &mut Ui, settings: &mut Settings, actions: &mut Vec<Action>) {
        let (title, body) = match &self.detail {
            Some(detail) => (detail.title.clone(), detail.body.clone()),
            None => (tr(self.settings_tab.label()).into_owned(), tr(self.settings_tab.summary()).into_owned()),
        };
        ui.label(RichText::new(title).font(theme::semibold(16.0)).color(theme::TEXT));
        ui.add_space(4.0);
        ui.add(egui::Label::new(RichText::new(body).font(theme::regular(13.0)).color(theme::TEXT_DIM)).wrap());
        ui.add_space(16.0);

        match self.settings_tab {
            SettingsTab::Layout | SettingsTab::Video => {
                ui.label(theme::caps_text(&tr("Preview"), 11.0, theme::TEXT_FAINT));
                ui.add_space(4.0);
                let mut preview = effective_custom_layout(settings.layout, settings.custom_layout);
                if screen_studio_canvas(ui, &mut preview, settings.top_shape.width()) {
                    preview.clamp_safe();
                    settings.layout = Screens::Custom;
                    settings.custom_layout = preview;
                }
                ui.add_space(6.0);
                ui.label(RichText::new(tf("{}  ·  drag a screen to move it", &[&tr(layout_short(settings.layout))])).font(theme::regular(12.0)).color(theme::TEXT_FAINT));
            }
            SettingsTab::Input => {
                ui.label(theme::caps_text(&tr("Touchpad"), 11.0, theme::TEXT_FAINT));
                ui.add_space(4.0);
                dualsense_touchpad_visualizer(ui, self.touch_status, settings.touchpad_mode);
                if self.rebinding.is_some() || self.rebinding_pad.is_some() {
                    ui.add_space(12.0);
                    theme::card_frame().show(ui, |ui| {
                        ui.label(RichText::new(tr("Waiting for input").as_ref()).font(theme::semibold(13.5)).color(theme::OCHRE_BRIGHT));
                        ui.label(RichText::new(tr("Press the button or key to bind. Escape leaves the binding as it was.").as_ref()).color(theme::TEXT_DIM));
                    });
                }
            }
            SettingsTab::General => {
                ui.label(theme::caps_text(&tr("A Link Between Worlds save"), 11.0, theme::TEXT_FAINT));
                ui.add_space(4.0);
                let status = self.azahar_save_status.clone().unwrap_or_else(|| "user/savedata/00040000000EC400".to_owned());
                theme::card_frame().show(ui, |ui| {
                    ui.add(egui::Label::new(RichText::new(status).font(theme::regular(12.5)).color(theme::TEXT)).wrap());
                    ui.add_space(8.0);
                    ui.horizontal_wrapped(|ui| {
                        if theme::button_sized(ui, "Import Azahar save", Tone::Secondary, 26.0).clicked() {
                            actions.push(Action::ImportAzaharSave);
                        }
                        if theme::button_sized(ui, "Open folder", Tone::Quiet, 26.0).clicked() {
                            actions.push(Action::OpenSaveFolder);
                        }
                    });
                });
            }
            SettingsTab::Link => {
                ui.label(theme::caps_text(&tr("Preview"), 11.0, theme::TEXT_FAINT));
                ui.add_space(4.0);
                let scope = if settings.solo_tunic { "Active in solo and multiplayer" } else { "Active in multiplayer only" };
                theme::card_frame().show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.vertical_centered(|ui| {
                        if settings.show_nametags {
                            let default_name = tr("Player");
                            let preview_name = if settings.nickname.trim().is_empty() { default_name.as_ref() } else { settings.nickname.trim() };
                            let (tag_rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 26.0), Sense::hover());
                            paint_nametag(ui.painter(), tag_rect.expand(40.0), tag_rect.center(), preview_name, settings.nametag_size.scale());
                        } else {
                            ui.add_space(4.0);
                        }
                        show_tunic(ui, settings.link_colour, ui.available_width().min(120.0));
                        ui.add_space(6.0);
                        ui.label(RichText::new(tr(scope).as_ref()).font(theme::semibold(12.5)).color(theme::OCHRE_BRIGHT));
                    });
                    ui.add_space(6.0);
                    ui.add(egui::Label::new(RichText::new(tr("Changing colour keeps your current armour and defence.").as_ref()).font(theme::regular(12.0)).color(theme::TEXT_FAINT)).wrap());
                });
            }
            _ => {}
        }
    }

    /// The window of what a game has of its own, when open.
    pub fn game_settings(&mut self, ctx: &egui::Context, settings: &mut Settings) -> Vec<Action> {
        let mut actions = Vec::new();
        let Some((program_id, name)) = self.game_settings.clone() else { return actions };
        let key = game_key(program_id);
        let mut game = settings.per_game.get(&key).cloned().unwrap_or_default();
        let before = game.clone();
        let general: &Settings = settings;
        let mut closed = false;
        let title = tf("Settings for {}", &[&name]);
        let popup = theme::modal(ctx, "game settings", vec2(600.0, 600.0), if self.menu_open { TOP_BAR_HEIGHT } else { 0.0 }, |ui| {
            let mut tab = 0u8;
            closed = theme::tab_bar(ui, &[(0u8, title.as_str())], &mut tab, |_| {});
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                egui::Frame::new().inner_margin(Margin { left: 20, right: 20, top: 12, bottom: 16 }).show(ui, |ui| {
                    ui.add(egui::Label::new(RichText::new(tr("Tick what this game does its own way. The rest follows the general settings.").as_ref()).color(theme::TEXT_DIM)).wrap());
                    theme::section(ui, "Graphics & pacing");
                    own(ui, &mut game.hardware_rasterizer, &general.hardware_rasterizer, rasterizer);
                    own(ui, &mut game.resolution, &general.resolution, resolution);
                    own(ui, &mut game.target_fps, &general.target_fps, target_fps_row);
                    own(ui, &mut game.vsync, &general.vsync, vsync_row);
                    own(ui, &mut game.texture_packs, &general.texture_packs, texture_packs);
                    own(ui, &mut game.frame_interpolation, &general.frame_interpolation, interpolation);
                    theme::section(ui, "Screens");
                    own(ui, &mut game.scale, &general.scale, window_scale);
                    own(ui, &mut game.layout, &general.layout, screens);
                    if game.layout.unwrap_or(general.layout) == Screens::Custom {
                        own(ui, &mut game.custom_layout, &general.custom_layout, custom_screens);
                    }
                    own(ui, &mut game.orientation, &general.orientation, rotation);
                    own(ui, &mut game.filter, &general.filter, filter);
                    own(ui, &mut game.integer_scale, &general.integer_scale, integer_scale);
                    own(ui, &mut game.top_shape, &general.top_shape, top_shape);
                    own(ui, &mut game.stereo, &general.stereo, stereo_3d);
                    own(ui, &mut game.depth_3d, &general.depth_3d, depth_3d);
                    theme::section(ui, "Emulation");
                    own(ui, &mut game.language, &general.language, language);
                    own(ui, &mut game.recompiled, &general.recompiled, code);
                    ui.add_space(10.0);
                    ui.add(egui::Label::new(RichText::new(tr("Resolution, texture packs, language and the code path apply when the game starts or is reset.").as_ref()).font(theme::regular(12.0)).color(theme::TEXT_FAINT)).wrap());
                    ui.add_space(8.0);
                    if ui.add_enabled_ui(game != GameSettings::default(), |ui| theme::button(ui, "Follow the general settings in everything", Tone::Secondary)).inner.clicked() {
                        game = GameSettings::default();
                    }
                });
            });
        });
        if closed || (popup.dismissed && !self.mods_open && !self.albw_essentials_open && !self.has_foreground_dialog()) {
            self.game_settings = None;
        }
        if game != before {
            match game == GameSettings::default() {
                true => drop(settings.per_game.remove(&key)),
                false => drop(settings.per_game.insert(key, game)),
            }
            actions.push(Action::Settings);
        }
        actions
    }

    /// The keyboard a game opened to have text typed in.
    pub fn keyboard(&mut self, ctx: &egui::Context, request: &Request) -> Option<Action> {
        let fresh = self.typing.as_ref().is_none_or(|(asked, _)| asked != request);
        if fresh {
            self.typing = Some((request.clone(), request.text.clone()));
        }
        let (_, text) = self.typing.as_mut()?;
        let confirm = request.buttons.len() - 1;
        let mut action = None;
        theme::dialog(ctx, "Keyboard", "The game asks for text", 380.0, |ui| {
            let field = ui.add(theme::text_field(text, &request.hint).char_limit(request.max_length).desired_width(f32::INFINITY));
            if fresh {
                field.request_focus();
            }
            let valid = request.accepts(text);
            ui.add_space(12.0);
            theme::buttons_right(ui, |ui| {
                for (button, label) in request.buttons.iter().enumerate().rev() {
                    let tone = if button == confirm { Tone::Primary } else { Tone::Secondary };
                    if ui.add_enabled_ui(button != confirm || valid, |ui| theme::button(ui, label, tone)).inner.clicked() {
                        action = Some(Action::Keyboard(text.clone(), button));
                    }
                }
            });
            if valid && field.lost_focus() && ui.input(|input| input.key_pressed(Key::Enter)) {
                action = Some(Action::Keyboard(text.clone(), confirm));
            }
        });
        if action.is_some() {
            self.typing = None;
        }
        action
    }

    /// Asks whether to download a compiler when none is installed.
    pub fn compiler_offer(&mut self, ctx: &egui::Context) -> Option<Action> {
        let games = self.compiler_offer.clone()?;
        let size = crate::zig::download_size().map_or_else(String::new, |size| tf("Download: {} MB · Disk: ~400 MB", &[&(size / 1_000_000)]));
        let mut action = None;
        let popup = theme::dialog(ctx, "Compiler Needed", "A compiler is needed", 440.0, |ui| {
            ui.add(egui::Label::new(RichText::new(tr("No C compiler found. ALBW can download Zig to its own folder to recompile the game.").as_ref()).color(theme::TEXT_DIM)).wrap());
            if !size.is_empty() {
                ui.label(size);
            }
            ui.add_space(14.0);
            theme::buttons_right(ui, |ui| {
                let download = theme::button(ui, "Download and recompile", Tone::Primary);
                if theme::take_focus_request(ui.ctx()) {
                    download.request_focus();
                }
                if download.clicked() {
                    action = Some(Action::DownloadCompiler(games));
                    self.compiler_offer = None;
                }
                if theme::button(ui, "Not now", Tone::Secondary).clicked() {
                    self.compiler_offer = None;
                }
            });
        });
        if popup.dismissed && action.is_none() && self.confirm.is_none() && self.message.is_none() {
            self.compiler_offer = None;
        }
        action
    }

    pub fn message(&mut self, ctx: &egui::Context) {
        let Some(text) = self.message.clone() else { return };
        let room = (ctx.content_rect().height() - 180.0).max(60.0);
        let popup = theme::dialog(ctx, "message", theme::APP_NAME, 460.0, |ui| {
            egui::ScrollArea::vertical().max_height(room).show(ui, |ui| {
                ui.add(egui::Label::new(RichText::new(tr(&text).as_ref()).color(theme::TEXT)).wrap());
            });
            ui.add_space(14.0);
            theme::buttons_right(ui, |ui| {
                let ok = theme::button(ui, "OK", Tone::Primary);
                if theme::take_focus_request(ui.ctx()) {
                    ok.request_focus();
                }
                if ok.clicked() || ui.input(|input| input.key_pressed(Key::Enter) || input.key_pressed(Key::Escape)) {
                    self.message = None;
                    self.report = None;
                }
                if let Some((_, report)) = self.report.as_ref().filter(|(about, _)| *about == text) {
                    if theme::button(ui, "Copy report info", Tone::Secondary).clicked() {
                        ui.ctx().copy_text(report.clone());
                    }
                }
            });
        });
        if popup.dismissed && self.confirm.is_none() {
            self.message = None;
            self.report = None;
        }
    }
}

fn swatch_colour(colour: LinkColour) -> Color32 {
    let [r, g, b] = crate::albw_dye::swatch(colour);
    Color32::from_rgb(r, g, b)
}

/// Native garments first, then dyes. This is a presentation order only:
/// network IDs and save values stay in their original order.
const TUNIC_RACK: [LinkColour; 11] = [
    LinkColour::Green, LinkColour::Blue, LinkColour::MailRed, LinkColour::Red,
    LinkColour::Purple, LinkColour::Gold, LinkColour::Orange, LinkColour::Pink,
    LinkColour::Teal, LinkColour::Black, LinkColour::White,
];

fn garment_name(colour: LinkColour) -> String {
    if !colour.from_game() && colour.skin() != LinkColour::Green {
        return format!("{} · {}", garment_name(colour.skin()), colour.name());
    }
    match colour {
        LinkColour::Blue => tr("Blue mail").into_owned(),
        LinkColour::MailRed => tr("Red mail").into_owned(),
        c => tf("{} tunic", &[&tr(c.name())]),
    }
}

fn show_tunic(ui: &mut Ui, colour: LinkColour, side: f32) {
    let (preview, _) = ui.allocate_exact_size(Vec2::splat(side), Sense::hover());
    inventory::tunic(ui.painter(), preview.center(), side, colour);
    ui.label(RichText::new(garment_name(colour)).font(theme::display(20.0)).color(theme::TEXT));
}

fn wardrobe(ui: &mut Ui, chosen: &mut LinkColour, height: f32) {
    let (area, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    let compact = height < 240.0;
    let gap = if compact { 4.0 } else { 7.0 };
    let section = if compact { 19.0 } else { 29.0 };
    let h = ((height - 2.0 * section - gap * 2.0) / 3.0).floor();
    let mut y = area.top();
    let mut cells = Vec::with_capacity(TUNIC_RACK.len());
    for (index, row) in [&TUNIC_RACK[..3], &TUNIC_RACK[3..7], &TUNIC_RACK[7..]].into_iter().enumerate() {
        if index != 2 {
            let label = if index == 0 { "Skin" } else { "Colour" };
            let at = pos2(area.left() + 2.0, y + section * 0.5 + if compact { 2.0 } else { 4.0 });
            let font = theme::display(if compact { 14.0 } else { 17.0 });
            let text = ui.painter().text(at, Align2::LEFT_CENTER, tr(label), font, theme::OCHRE_BRIGHT);
            let middle = y + section * 0.5;
            let mut end = area.right();
            if index == 1 {
                let rect = Rect::from_center_size(pos2(end - 41.0, middle), vec2(82.0, section - 2.0));
                let reset = ui.interact(rect, Id::new("wardrobe original"), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
                if reset.clicked() {
                    *chosen = chosen.skin();
                }
                let active = chosen.from_game();
                let hot = reset.has_focus() || reset.hovered();
                let ink = if hot { theme::TEXT } else if active { theme::OCHRE_BRIGHT } else { theme::OCHRE };
                reset.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::SelectableLabel, ui.is_enabled(), active, tr("Original").as_ref()));
                if hot || active {
                    ui.painter().rect_stroke(rect.shrink(0.5), 4.0, Stroke::new(1.0, ink), egui::StrokeKind::Inside);
                }
                ui.painter().text(rect.center(), Align2::CENTER_CENTER, tr("Original"), theme::semibold(if compact { 12.0 } else { 13.0 }), ink);
                end = rect.left() - 10.0;
            }
            ui.painter().line_segment([pos2(text.right() + 10.0, middle), pos2(end, middle)], Stroke::new(1.0, theme::LINE));
            y += section;
        }
        let step = (area.width() + gap) / row.len() as f32;
        for (i, &colour) in row.iter().enumerate() {
            let rect = Rect::from_min_size(pos2(area.left() + step * i as f32, y), vec2(step - gap, h));
            let id = Id::new(("wardrobe", colour.id()));
            let mut response = ui.interact(rect, id, Sense::click());
            if chosen.palette() == colour && theme::take_focus_request(ui.ctx()) {
                response.request_focus();
            }
            if response.gained_focus() {
                response.scroll_to_me(None);
            }
            if response.clicked() {
                let next = if colour.from_game() { chosen.on_skin(colour) } else { colour.on_skin(*chosen) };
                if next != *chosen {
                    *chosen = next;
                    response.mark_changed();
                }
            }
            cells.push((colour, response));
        }
        y += h + gap;
    }
    // Paint after input so switching colours never shows two equipped items.
    for (colour, response) in cells {
        let selected = if colour.from_game() { chosen.skin() == colour } else { chosen.palette() == colour };
        let name = match colour {
            LinkColour::Green if response.rect.width() >= 88.0 => "Green tunic",
            LinkColour::Blue => "Blue mail",
            _ => colour.name(),
        };
        response.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::SelectableLabel, ui.is_enabled(), selected, name));
        let hot = response.hovered() || response.has_focus();
        inventory::slot(ui.painter(), response.rect, colour, &tr(name), selected, hot);
        response.on_hover_cursor(CursorIcon::PointingHand);
    }
}

/// a rectangle drawn in dashes, for what is not there yet.
fn dashed_outline(painter: &egui::Painter, rect: Rect, colour: Color32) {
    let stroke = Stroke::new(1.0, colour);
    let r = rect.shrink(0.5);
    for line in [[r.left_top(), r.right_top()], [r.right_top(), r.right_bottom()], [r.right_bottom(), r.left_bottom()], [r.left_bottom(), r.left_top()]] {
        painter.extend(egui::Shape::dashed_line(&line, stroke, 5.0, 4.0));
    }
}

/// what the room list shows while it finds nothing yet.
fn searching_card(ui: &mut Ui) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 50.0), Sense::hover());
    let painter = ui.painter();
    dashed_outline(painter, rect, theme::LINE_STRONG);
    let dots = 1 + (ui.input(|input| input.time) * 2.0) as usize % 3;
    let text = tf("Searching your local network{}", &[&".".repeat(dots)]);
    let galley = painter.layout_no_wrap(text, theme::display_italic(14.0), theme::TEXT_FAINT);
    painter.galley(pos2(rect.left() + 16.0, rect.center().y - galley.size().y / 2.0), galley, theme::TEXT_FAINT);
    ui.ctx().request_repaint_after(Duration::from_millis(500));
}

/// a room found on this computer or the network, and joining it. gives its
/// address when asked to.
fn nearby_card(ui: &mut Ui, room: &NearbyRoom) -> Option<String> {
    let mut join = None;
    egui::Frame::new().fill(theme::RAISED).stroke(Stroke::new(1.0, theme::OCHRE_LINE)).corner_radius(CornerRadius::same(theme::RADIUS)).inner_margin(Margin::symmetric(12, 9)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            let (rect, _) = ui.allocate_exact_size(vec2(18.0, 38.0), Sense::hover());
            theme::icon_signal(ui.painter(), rect.center(), 10.0, theme::OCHRE);
            ui.add_space(4.0);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                ui.label(RichText::new(&room.name).font(theme::semibold(14.5)).color(theme::TEXT));
                let lock = if room.password { tr("  ·  password") } else { std::borrow::Cow::Borrowed("") };
                ui.label(RichText::new(tf("{} of {} players  ·  {}{}", &[&room.members, &room.most, &room.address, &lock.as_ref()])).font(theme::regular(12.5)).color(theme::TEXT_DIM));
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if theme::button(ui, "Join", Tone::Primary).clicked() {
                    join = Some(room.address.clone());
                }
            });
        });
    });
    join
}

const MP_HEADER: f32 = 52.0;
const MP_FOOTER: f32 = 58.0;

/// The multiplayer window's header: its name, how the player stands, and the
/// close button, true when that was clicked.
fn mp_header(ui: &mut Ui, rect: Rect, room: Option<&RoomView>) -> bool {
    let painter = ui.painter_at(rect);
    royal::header(&painter, rect);
    painter.line_segment([rect.left_bottom(), rect.right_bottom()], Stroke::new(1.0, theme::LINE_STRONG));
    theme::icon_users(&painter, pos2(rect.left() + 24.0, rect.center().y), 9.0, theme::OCHRE);
    let title = theme::caps(&painter, &tr("Multiplayer"), 12.5, theme::OCHRE_BRIGHT);
    let title_left = rect.left() + 40.0;
    let title_right = title_left + title.size().x;
    painter.galley(pos2(title_left, rect.center().y - title.size().y / 2.0 + theme::serif_nudge(12.5 * 1.32)), title, theme::OCHRE_BRIGHT);
    let mut right = ui.new_child(UiBuilder::new().max_rect(Rect::from_min_max(pos2(rect.left() + 12.0, rect.top()), pos2(rect.right() - 12.0, rect.bottom()))).layout(Layout::right_to_left(Align::Center)));
    let closed = theme::close_button(&mut right).clicked();
    let (status, colour) = match room {
        None => ("Not in a room", theme::TEXT_DIM),
        Some(room) if room.hosting() => ("Hosting", theme::VIOLET_BRIGHT),
        Some(_) => ("In a room", theme::OCHRE),
    };
    let chips = Rect::from_min_max(pos2(title_right + 14.0, rect.top()), pos2(right.min_rect().left() - 8.0, rect.bottom()));
    if chips.width() > 60.0 {
        let mut left = ui.new_child(UiBuilder::new().max_rect(chips).layout(Layout::left_to_right(Align::Center)));
        theme::chip(&mut left, status, colour);
    }
    closed
}

/// The body split in two columns at `share`, a faint rule between them.
fn mp_split(ui: &mut Ui, body: Rect, share: f32) -> (Rect, Rect) {
    let middle = (body.left() + body.width() * share).round();
    ui.painter().line_segment([pos2(middle, body.top() + 14.0), pos2(middle, body.bottom() - 14.0)], Stroke::new(1.0, theme::LINE));
    (Rect::from_min_max(body.min, pos2(middle, body.bottom())), Rect::from_min_max(pos2(middle, body.top()), body.max))
}

/// One column of the multiplayer window, scrolling when it has to.
fn mp_column(ui: &mut Ui, rect: Rect, salt: &str, add: impl FnOnce(&mut Ui)) {
    let mut column = ui.new_child(UiBuilder::new().max_rect(rect).layout(Layout::top_down(Align::Min)));
    egui::ScrollArea::vertical().id_salt(salt).auto_shrink([false, false]).show(&mut column, |ui| {
        egui::Frame::new().inner_margin(Margin { left: 18, right: 18, top: 2, bottom: 16 }).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 6.0;
            add(ui);
        });
    });
}

/// The room along the top of the window: its name, how this program is in
/// it, and how full it is.
fn room_banner(ui: &mut Ui, rect: Rect, room: &RoomView) {
    let card = Rect::from_min_max(pos2(rect.left(), rect.top() + 16.0), pos2(rect.right(), rect.bottom() - 2.0));
    let painter = ui.painter();
    painter.rect(card, CornerRadius::same(theme::RADIUS), theme::tint(217, 165, 82, 16), Stroke::new(1.0, theme::OCHRE_LINE), StrokeKind::Inside);
    let badge_center = pos2(card.left() + 24.0, card.center().y);
    painter.circle_filled(badge_center, 14.0, theme::OCHRE_WASH);
    theme::icon_users(painter, badge_center, 9.5, theme::OCHRE_BRIGHT);
    let count = painter.layout_no_wrap(format!("{} / {}", room.members.len(), room.most), theme::display(22.0), theme::OCHRE_BRIGHT);
    let players = theme::caps(painter, &tr("Players"), 10.0, theme::TEXT_FAINT);
    let right = card.right() - 18.0;
    let block = count.size().y + players.size().y;
    let top = card.center().y - block / 2.0;
    let count_width = count.size().x.max(players.size().x);
    painter.galley(pos2(right - count.size().x, top), count, theme::OCHRE_BRIGHT);
    painter.galley(pos2(right - players.size().x, top + block - players.size().y), players, theme::TEXT_FAINT);
    let text_left = card.left() + 48.0;
    let room_width = (right - count_width - 24.0 - text_left).max(40.0);
    let mut job = egui::text::LayoutJob::simple_singleline(room.name.clone(), theme::display(22.0), theme::TEXT);
    job.wrap = egui::text::TextWrapping::truncate_at_width(room_width);
    let name = painter.layout_job(job);
    let how = match room.port {
        None if room.internet => tr("Internet").into_owned(),
        Some(port) => tf("Hosted on this computer, port {}", &[&port]),
        None => tr("Joined").into_owned(),
    };
    let how = painter.layout_no_wrap(how, theme::regular(12.5), theme::TEXT_DIM);
    let block = name.size().y + how.size().y;
    let top = card.center().y - block / 2.0;
    painter.galley(pos2(text_left, top + theme::serif_nudge(22.0)), name.clone(), theme::TEXT);
    painter.galley(pos2(text_left, top + name.size().y), how, theme::TEXT_DIM);
}

/// A member of the room: their Link's tunic, name, where they are, and what
/// can be done about them.
fn member_card(ui: &mut Ui, member: &MemberView, hosting: bool, actions: &mut Vec<Action>) {
    let tunic = member.colour.map_or(theme::tint(255, 238, 214, 30), swatch_colour);
    let stroke = if member.you {
        theme::OCHRE_LINE
    } else if member.drawn {
        theme::tint(132, 196, 152, 70)
    } else {
        theme::LINE
    };
    let shown = egui::Frame::new().fill(theme::RAISED).stroke(Stroke::new(1.0, stroke)).corner_radius(CornerRadius::same(theme::RADIUS)).inner_margin(Margin { left: 14, right: 10, top: 9, bottom: 9 }).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            let (rect, _) = ui.allocate_exact_size(Vec2::splat(40.0), Sense::hover());
            if let Some(colour) = member.colour {
                inventory::tunic(ui.painter(), rect.center(), 40.0, colour);
            } else {
                theme::icon_users(ui.painter(), rect.center(), 12.0, theme::TEXT_DIM);
            }
            ui.add_space(4.0);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 3.0;
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    ui.label(RichText::new(&member.nickname).font(theme::semibold(14.5)).color(theme::TEXT));
                    if member.you {
                        theme::chip(ui, "You", theme::OCHRE);
                    }
                    if member.host {
                        theme::chip(ui, "Host", theme::VIOLET_BRIGHT);
                    }
                    if member.drawn {
                        theme::chip(ui, "In your world", theme::GOOD);
                    }
                });
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    if let Some(signal) = member.signal {
                        let (word, colour) = match signal {
                            Signal::Good => ("Live", theme::GOOD),
                            Signal::Late => ("Lagging", theme::OCHRE),
                            Signal::Lost => ("No signal", theme::BAD),
                        };
                        theme::status(ui, word, colour);
                    }
                    let colour = member.colour.map(|colour| format!("{}  ·  ", tr(colour.name()))).unwrap_or_default();
                    ui.add(egui::Label::new(RichText::new(format!("{colour}{}", tr(&member.doing))).font(theme::regular(12.5)).color(theme::TEXT_DIM)).truncate());
                });
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                if hosting && !member.you && theme::button(ui, "Remove", Tone::Danger).on_hover_text(tr("Close their connection to your room.").as_ref()).clicked() {
                    actions.push(Action::ShowOut(member.mac));
                }
                if !member.you && member.can_join && theme::button(ui, "Join", Tone::Secondary).on_hover_text(tr("Warp your Link next to theirs.").as_ref()).clicked() {
                    actions.push(Action::JoinPlayer(member.mac));
                }
            });
        });
    });
    let rect = shown.response.rect;
    ui.painter().rect_filled(Rect::from_min_max(pos2(rect.left() + 1.5, rect.top() + 12.0), pos2(rect.left() + 4.0, rect.bottom() - 12.0)), CornerRadius::same(2), tunic);
}

/// Group the open seats instead of repeating an empty player row.
fn free_spot(ui: &mut Ui, count: usize) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 58.0), Sense::hover());
    let painter = ui.painter();
    dashed_outline(painter, rect, theme::LINE);
    royal::glyph(painter, rect.left_center() + vec2(34.0, 0.0), 24.0, royal::Glyph::Players, theme::TEXT_FAINT);
    let text = if count == 1 { tr("1 open spot").into_owned() } else { tf("{} open spots", &[&count]) };
    let galley = painter.layout_no_wrap(text, theme::regular(14.0), theme::TEXT_FAINT);
    painter.galley(pos2(rect.left() + 62.0, rect.center().y - galley.size().y / 2.0), galley, theme::TEXT_FAINT);
}

/// A button along the top bar, its text in small capitals.
fn bar_button(ui: &mut Ui, label: &str, danger: bool) -> egui::Response {
    let galley = theme::caps(ui.painter(), &tr(label), 11.5, theme::TEXT);
    let home = label == "Title screen" && ui.ctx().content_rect().width() > 900.0;
    let extra = if home { 22.0 } else { 0.0 };
    let (rect, response) = ui.allocate_exact_size(vec2(galley.size().x + 22.0 + extra, 32.0), Sense::click());
    let hot = response.hovered() || response.has_focus();
    if hot {
        ui.painter().rect_filled(rect, CornerRadius::same(7), if danger { theme::tint(226, 116, 98, 30) } else { theme::RAISED_HOVER });
    }
    if response.has_focus() {
        ui.painter().rect_stroke(rect, CornerRadius::same(7), Stroke::new(1.0, theme::OCHRE), StrokeKind::Inside);
    }
    let color = match (danger, hot) {
        (true, true) => Color32::from_rgb(244, 150, 132),
        (true, false) => theme::BAD,
        (false, true) => theme::TEXT,
        (false, false) => theme::TEXT_DIM,
    };
    let galley = theme::caps(ui.painter(), &tr(label), 11.5, color);
    if home {
        royal::glyph(ui.painter(), rect.left_center() + vec2(18.0, 0.0), 17.0, royal::Glyph::Home, color);
    }
    ui.painter().galley(rect.center() - galley.size() / 2.0 + vec2(extra / 2.0, theme::serif_nudge(11.5 * 1.32)), galley, color);
    response.on_hover_cursor(CursorIcon::PointingHand)
}

/// Bindings two to a line, each its name and what it is bound to; `pick` gets the one clicked.
fn binding_grid(ui: &mut Ui, bindings: &[(String, String)], waiting: Option<usize>, mut pick: impl FnMut(usize)) {
    let gap = 6.0;
    let width = ((ui.available_width() - gap) / 2.0).floor();
    for (pair_index, pair) in bindings.chunks(2).enumerate() {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            for (offset, (name, bound)) in pair.iter().enumerate() {
                let index = pair_index * 2 + offset;
                ui.allocate_ui_with_layout(vec2(width, theme::ROW_HEIGHT), Layout::top_down(Align::Min), |ui| {
                    ui.set_width(width);
                    let row = theme::action_row(ui, name, Some(bound));
                    if waiting == Some(index) {
                        ui.painter().rect_stroke(row.response.rect, CornerRadius::same(theme::RADIUS), Stroke::new(1.5, theme::OCHRE_BRIGHT), StrokeKind::Inside);
                    }
                    if row.response.clicked() {
                        pick(index);
                    }
                });
            }
        });
    }
}

fn interface_language(ui: &mut Ui, settings: &mut Settings) -> theme::RowState {
    let row = theme::choice_row(
        ui,
        "Interface language",
        &mut settings.ui_language,
        &options(&crate::i18n::UiLanguage::ALL, crate::i18n::UiLanguage::label),
    );
    if row.response.changed() {
        crate::i18n::set(settings.ui_language.resolve());
        ui.ctx().request_repaint();
    }
    row
}

fn matches_query(query: &str, keywords: &str) -> bool {
    query.split_whitespace().all(|token| keywords.contains(token))
}

fn tab_matches(query: &str, page: SettingsTab) -> bool {
    if matches_query(query, page.keywords()) {
        return true;
    }
    let translated = format!(
        "{} {} {}",
        tr(page.label()),
        tr(page.summary()),
        page.search_labels().iter().map(|label| tr(label)).collect::<Vec<_>>().join(" "),
    )
    .to_lowercase();
    matches_query(query, &translated)
}

fn effective_custom_layout(layout: Screens, custom: CustomLayoutSettings) -> CustomLayoutSettings {
    match layout {
        Screens::Stacked => CustomLayoutSettings::stacked(),
        Screens::SideBySide => CustomLayoutSettings::side_by_side(),
        Screens::LargeTop => CustomLayoutSettings::large_top_corner(),
        Screens::TopOnly => CustomLayoutSettings { top_x: 0.5, top_y: 0.5, top_scale: 2.0, top_visible: true, bottom_visible: false, ..custom },
        Screens::BottomOnly => CustomLayoutSettings { top_visible: false, bottom_x: 0.5, bottom_y: 0.5, bottom_scale: 2.0, bottom_visible: true, ..custom },
        Screens::Custom => custom,
    }
}

fn preview_screen_rect(canvas: Rect, norm_x: f32, norm_y: f32, scale: f32, native_w: f32, native_h: f32) -> Rect {
    let ww = canvas.width().max(1.0);
    let wh = canvas.height().max(1.0);
    let base = (wh / 480.0).max(0.05);
    let eff = (base * scale).max(0.05);
    let width = (native_w * eff).min(ww);
    let height = (native_h * eff).min(wh);
    let x = (norm_x.clamp(0.08, 0.92) * ww - width * 0.5).clamp(0.0, (ww - width).max(0.0));
    let y = (norm_y.clamp(0.08, 0.92) * wh - height * 0.5).clamp(0.0, (wh - height).max(0.0));
    Rect::from_min_size(Pos2::new(canvas.min.x + x, canvas.min.y + y), Vec2::new(width, height))
}

/// A small window with both screens in it, that can be dragged around; true when they moved.
fn screen_studio_canvas(ui: &mut Ui, value: &mut CustomLayoutSettings, top_width: f32) -> bool {
    let canvas_w = ui.available_width().clamp(160.0, 360.0);
    let canvas_h = (canvas_w * 9.0 / 16.0).round();
    let (canvas_rect, _) = ui.allocate_exact_size(Vec2::new(canvas_w, canvas_h), Sense::hover());
    let canvas_id = ui.id().with("screen_studio_canvas");
    let response = ui.interact(canvas_rect, canvas_id, Sense::click_and_drag());

    let top_rect = preview_screen_rect(canvas_rect, value.top_x, value.top_y, value.top_scale, top_width, 240.0);
    let bottom_rect = preview_screen_rect(canvas_rect, value.bottom_x, value.bottom_y, value.bottom_scale, 320.0, 240.0);
    let (top_visible, bottom_visible) = (value.top_visible, value.bottom_visible);
    let pick = move |pos: Pos2| {
        if bottom_visible && bottom_rect.contains(pos) {
            Some(StudioDragTarget::Bottom)
        } else if top_visible && top_rect.contains(pos) {
            Some(StudioDragTarget::Top)
        } else {
            None
        }
    };

    let drag_key = canvas_id.with("drag_target");
    if response.drag_started() {
        let target = response.interact_pointer_pos().and_then(pick);
        ui.ctx().data_mut(|d| d.insert_temp(drag_key, target));
    }
    let active_target = if response.dragged() { ui.ctx().data(|d| d.get_temp::<Option<StudioDragTarget>>(drag_key)).flatten() } else { None };

    let mut changed = false;
    if let Some(target) = active_target {
        let delta = response.drag_delta();
        if delta != Vec2::ZERO {
            let (dx, dy) = (delta.x / canvas_rect.width().max(1.0), delta.y / canvas_rect.height().max(1.0));
            match target {
                StudioDragTarget::Top => {
                    value.top_x = (value.top_x + dx).clamp(0.08, 0.92);
                    value.top_y = (value.top_y + dy).clamp(0.08, 0.92);
                }
                StudioDragTarget::Bottom => {
                    value.bottom_x = (value.bottom_x + dx).clamp(0.08, 0.92);
                    value.bottom_y = (value.bottom_y + dy).clamp(0.08, 0.92);
                }
            }
            value.clamp_safe();
            changed = true;
        }
        ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
    } else if response.drag_stopped() {
        ui.ctx().data_mut(|d| d.insert_temp::<Option<StudioDragTarget>>(drag_key, None));
    }
    let hovered = active_target.or_else(|| ui.ctx().pointer_hover_pos().filter(|pos| canvas_rect.contains(*pos)).and_then(pick));
    if active_target.is_none() && hovered.is_some() {
        ui.ctx().set_cursor_icon(CursorIcon::Grab);
    }

    let painter = ui.painter_at(canvas_rect);
    painter.rect_filled(canvas_rect, CornerRadius::same(8), theme::tint(0, 0, 0, 90));
    for i in 1..4 {
        let fx = canvas_rect.min.x + canvas_rect.width() * (i as f32 / 4.0);
        let fy = canvas_rect.min.y + canvas_rect.height() * (i as f32 / 4.0);
        painter.line_segment([Pos2::new(fx, canvas_rect.min.y), Pos2::new(fx, canvas_rect.max.y)], Stroke::new(1.0, theme::LINE));
        painter.line_segment([Pos2::new(canvas_rect.min.x, fy), Pos2::new(canvas_rect.max.x, fy)], Stroke::new(1.0, theme::LINE));
    }
    let draw_screen = |rect: Rect, label: &str, accent: Color32, hot: bool| {
        let fill = Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), if hot { 60 } else { 34 });
        painter.rect(rect, CornerRadius::same(4), fill, Stroke::new(if hot { 2.0 } else { 1.25 }, accent), StrokeKind::Inside);
        let galley = theme::caps(&painter, &tr(label), 10.5, theme::TEXT);
        painter.galley(rect.center() - galley.size() / 2.0, galley, theme::TEXT);
    };
    if value.top_visible {
        let rect = preview_screen_rect(canvas_rect, value.top_x, value.top_y, value.top_scale, top_width, 240.0);
        draw_screen(rect, "Top", theme::OCHRE, hovered == Some(StudioDragTarget::Top));
    }
    if value.bottom_visible {
        let rect = preview_screen_rect(canvas_rect, value.bottom_x, value.bottom_y, value.bottom_scale, 320.0, 240.0);
        draw_screen(rect, "Bottom", theme::VIOLET, hovered == Some(StudioDragTarget::Bottom));
    }
    painter.rect_stroke(canvas_rect, CornerRadius::same(8), Stroke::new(1.0, theme::LINE_STRONG), StrokeKind::Inside);
    changed
}

/// The DualSense's touchpad, with where a finger rests on it right now.
fn dualsense_touchpad_visualizer(ui: &mut Ui, touch: TouchStatus, mode: TouchpadMode) {
    ui.horizontal(|ui| {
        if touch.connected {
            theme::status(ui, "DualSense connected", theme::GOOD);
        } else {
            theme::status(ui, "No DualSense found", theme::TEXT_FAINT);
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            theme::chip(ui, touchpad_short(mode), if mode == TouchpadMode::Off { theme::TEXT_FAINT } else { theme::OCHRE }).on_hover_text(mode.name());
        });
    });
    ui.add_space(8.0);
    let pad_w = ui.available_width().clamp(160.0, 320.0);
    let pad_h = (pad_w * 0.48).round();
    let (pad_rect, _) = ui.allocate_exact_size(Vec2::new(pad_w, pad_h), Sense::hover());
    let painter = ui.painter_at(pad_rect.expand(20.0));
    let border = if touch.report.clicked {
        theme::VIOLET_BRIGHT
    } else if touch.report.active {
        theme::OCHRE
    } else {
        theme::LINE_STRONG
    };
    painter.rect(pad_rect, CornerRadius { nw: 10, ne: 10, sw: 26, se: 26 }, theme::tint(0, 0, 0, 90), Stroke::new(1.5, border), StrokeKind::Inside);
    painter.line_segment([pos2(pad_rect.center().x, pad_rect.top() + 8.0), pos2(pad_rect.center().x, pad_rect.bottom() - 8.0)], Stroke::new(1.0, theme::LINE));

    if touch.connected && touch.report.active {
        let max_x = if touch.report.max_x == 0 { 1919.0 } else { touch.report.max_x as f32 };
        let max_y = if touch.report.max_y == 0 { 1079.0 } else { touch.report.max_y as f32 };
        let nx = (touch.report.x as f32 / max_x).clamp(0.0, 1.0);
        let ny = (touch.report.y as f32 / max_y).clamp(0.0, 1.0);
        let dot = pos2(pad_rect.min.x + nx * pad_rect.width(), pad_rect.min.y + ny * pad_rect.height());
        let color = if touch.report.clicked { theme::VIOLET_BRIGHT } else { theme::OCHRE_BRIGHT };
        painter.circle_filled(dot, 14.0, Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 50));
        painter.circle_filled(dot, 5.5, color);
        ui.ctx().request_repaint_after(Duration::from_millis(16));
    } else {
        let text = if touch.connected { "Touch the pad to try it" } else { "Connect a DualSense by USB or Bluetooth" };
        let galley = painter.layout_no_wrap(tr(text).into_owned(), theme::regular(12.0), theme::TEXT_FAINT);
        painter.galley(pad_rect.center() - galley.size() / 2.0, galley, theme::TEXT_FAINT);
        ui.ctx().request_repaint_after(Duration::from_millis(if touch.connected { 80 } else { 500 }));
    }
}

/// A row of a game's own settings.
fn own<T: Clone>(ui: &mut Ui, own: &mut Option<T>, general: &T, row: impl FnOnce(&mut Ui, &mut T)) {
    ui.horizontal(|ui| {
        let mut ticked = own.is_some();
        if ui.checkbox(&mut ticked, "").on_hover_text(tr("This game's own value.").as_ref()).changed() {
            *own = ticked.then(|| general.clone());
        }
        let mut value = own.clone().unwrap_or_else(|| general.clone());
        ui.add_enabled_ui(ticked, |ui| row(ui, &mut value));
        if ticked {
            *own = Some(value);
        }
    });
}

fn rasterizer(ui: &mut Ui, value: &mut bool) {
    ui.checkbox(value, tr("Hardware rasterizer").as_ref());
}

fn resolution(ui: &mut Ui, value: &mut u32) {
    ui.add(egui::Slider::new(value, 1..=8).text(tr("Internal resolution").as_ref()).suffix("x"));
}

fn target_fps_row(ui: &mut Ui, value: &mut FpsTarget) {
    egui::ComboBox::from_label(tr("Frame rate").as_ref()).selected_text(tr(value.label()).as_ref()).show_ui(ui, |ui| {
        for t in FpsTarget::ALL {
            ui.selectable_value(value, t, tr(t.label()).as_ref());
        }
    });
}

fn vsync_row(ui: &mut Ui, value: &mut bool) {
    ui.checkbox(value, tr("VSync").as_ref());
}

fn texture_packs(ui: &mut Ui, value: &mut bool) {
    ui.checkbox(value, tr("HD texture packs").as_ref());
}

fn interpolation(ui: &mut Ui, value: &mut bool) {
    ui.checkbox(value, tr("Frame interpolation").as_ref());
}

fn window_scale(ui: &mut Ui, value: &mut u32) {
    ui.add(egui::Slider::new(value, 1..=6).text(tr("Window size").as_ref()).suffix("x"));
}

fn screens(ui: &mut Ui, value: &mut Screens) {
    egui::ComboBox::from_label(tr("Screen layout").as_ref()).selected_text(tr(layout_short(*value)).as_ref()).show_ui(ui, |ui| {
        for layout in Screens::ALL {
            ui.selectable_value(value, layout, tr(layout_short(layout)).as_ref());
        }
    });
}

fn custom_screens(ui: &mut Ui, value: &mut CustomLayoutSettings) {
    ui.vertical(|ui| {
        screen_studio_canvas(ui, value, 400.0);
        ui.add(egui::Slider::new(&mut value.top_scale, 0.25..=2.5).text(tr("Top size").as_ref()));
        ui.add(egui::Slider::new(&mut value.bottom_scale, 0.25..=2.5).text(tr("Bottom size").as_ref()));
        value.clamp_safe();
    });
}

fn rotation(ui: &mut Ui, value: &mut Orientation) {
    egui::ComboBox::from_label(tr("Rotation").as_ref()).selected_text(tr(value.name()).as_ref()).show_ui(ui, |ui| {
        for orientation in Orientation::ALL {
            ui.selectable_value(value, orientation, tr(orientation.name()).as_ref());
        }
    });
}

fn filter(ui: &mut Ui, value: &mut Filter) {
    egui::ComboBox::from_label(tr("Upscale filter").as_ref()).selected_text(tr(value.name()).as_ref()).show_ui(ui, |ui| {
        for filter in Filter::ALL {
            ui.selectable_value(value, filter, tr(filter.name()).as_ref());
        }
    });
}

fn integer_scale(ui: &mut Ui, value: &mut bool) {
    ui.checkbox(value, tr("Integer scaling").as_ref());
}

fn top_shape(ui: &mut Ui, value: &mut TopShape) {
    egui::ComboBox::from_label(tr("Top screen aspect").as_ref()).selected_text(tr(value.name()).as_ref()).show_ui(ui, |ui| {
        for shape in TopShape::ALL {
            ui.selectable_value(value, shape, tr(shape.name()).as_ref());
        }
    });
}

fn stereo_3d(ui: &mut Ui, value: &mut Stereo3d) {
    egui::ComboBox::from_label(tr("3D mode").as_ref()).selected_text(tr(value.name()).as_ref()).show_ui(ui, |ui| {
        for stereo in Stereo3d::ALL {
            ui.selectable_value(value, stereo, tr(stereo.name()).as_ref());
        }
    });
}

fn depth_3d(ui: &mut Ui, value: &mut u32) {
    ui.add(egui::Slider::new(value, 0..=100).text(tr("3D depth").as_ref()).suffix("%"));
}

fn language(ui: &mut Ui, value: &mut Language) {
    egui::ComboBox::from_label(tr("Console language").as_ref()).selected_text(tr(value.name()).as_ref()).show_ui(ui, |ui| {
        for language in Language::ALL {
            ui.selectable_value(value, language, tr(language.name()).as_ref());
        }
    });
}

fn code(ui: &mut Ui, recompiled: &mut bool) {
    ui.radio_value(recompiled, true, tr("Native C when recompiled").as_ref());
    ui.radio_value(recompiled, false, tr("Interpreter").as_ref());
}

/// Where the finger on the DualSense's touchpad aims on the bottom screen, in
/// press to touch: a ring, filled while pressing the pad touches there. Under
/// the menus, ringed in dark to show on a light screen too.
pub fn touch_marker(ctx: &egui::Context, screen: Rect, at: Pos2, pressed: bool) {
    let painter = ctx.layer_painter(egui::LayerId::new(Order::Background, Id::new("touch_marker"))).with_clip_rect(screen);
    let radius = (screen.width() / 320.0 * 5.0).clamp(5.0, 14.0);
    painter.circle_stroke(at, radius + 1.5, Stroke::new(2.5, Color32::from_black_alpha(130)));
    if pressed {
        painter.circle_filled(at, radius, theme::tint(242, 206, 136, 170));
    } else {
        painter.circle_filled(at, radius, theme::tint(12, 10, 9, 70));
        painter.circle_filled(at, 1.8, theme::OCHRE_BRIGHT);
    }
    painter.circle_stroke(at, radius, Stroke::new(1.5, theme::OCHRE_BRIGHT));
}

/// The others' icons on the bottom screen's map, size points across, faded
/// for one held at the map's edge, darker while the game dims the screen.
pub fn map_marks(ctx: &egui::Context, screen: Rect, marks: &[(Pos2, egui::TextureId, bool)], size: f32, dim: bool) {
    let painter = ctx.layer_painter(egui::LayerId::new(Order::Background, Id::new("map_marks"))).with_clip_rect(screen);
    for &(at, texture, edge) in marks {
        let light: u16 = if dim { 110 } else { 255 };
        let alpha: u16 = if edge { 150 } else { 255 };
        let shade = (light * alpha / 255) as u8;
        let tint = Color32::from_rgba_premultiplied(shade, shade, shade, alpha as u8);
        painter.image(texture, Rect::from_center_size(at, vec2(size, size)), Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), tint);
    }
}

pub enum CompanionHudDraw {
    Nametag {
        at: Pos2,
        name: String,
    },
    Offscreen {
        at: Pos2,
        dir: Vec2,
        name: String,
        colour: LinkColour,
        icon: Option<egui::TextureId>,
    },
}

pub fn companion_hud(ctx: &egui::Context, screen: Rect, items: &[CompanionHudDraw], nametag_size: NametagSize, show_nametags: bool) {
    if items.is_empty() {
        return;
    }
    let painter = ctx.layer_painter(egui::LayerId::new(Order::Background, Id::new("companion_hud"))).with_clip_rect(screen);
    let scale = (screen.height() / 240.0).clamp(0.85, 2.25);

    for item in items {
        match item {
            CompanionHudDraw::Nametag { at, name } => {
                if !show_nametags || name.trim().is_empty() {
                    continue;
                }
                paint_nametag(&painter, screen, *at, name, scale * nametag_size.scale());
            }
            CompanionHudDraw::Offscreen { at, dir, name, colour, icon } => {
                let swatch = swatch_colour(*colour);
                let dir_norm = if dir.length_sq() > 1e-6 { dir.normalized() } else { vec2(0.0, 1.0) };
                let perp = vec2(-dir_norm.y, dir_norm.x);
                let radius = (13.5 * scale).clamp(13.0, 24.0);
                let safe_pad = radius + (8.0 * scale).clamp(6.0, 14.0);
                let center = pos2(
                    at.x.clamp(screen.left() + safe_pad, screen.right() - safe_pad),
                    at.y.clamp(screen.top() + safe_pad, screen.bottom() - safe_pad),
                );

                painter.circle_filled(center + vec2(0.0, 1.5), radius + 2.5, Color32::from_black_alpha(120));

                let tip_dist = radius + (7.5 * scale).clamp(6.0, 13.0);
                let base_dist = radius - 1.5;
                let half_base = (5.5 * scale).clamp(4.5, 9.5);
                let tip = center + dir_norm * tip_dist;
                let left_pt = center + dir_norm * base_dist + perp * half_base;
                let right_pt = center + dir_norm * base_dist - perp * half_base;
                let tri = vec![tip, left_pt, right_pt];
                painter.add(egui::Shape::convex_polygon(
                    tri.clone(),
                    swatch,
                    Stroke::new((1.4 * scale).clamp(1.2, 2.4), theme::INK),
                ));

                painter.circle_filled(center, radius, theme::tint(53, 22, 6, 235));
                painter.circle_stroke(center, radius, Stroke::new((2.0 * scale).clamp(1.6, 3.2), swatch));
                painter.circle_stroke(center, radius - (1.8 * scale).clamp(1.4, 2.8), Stroke::new(1.0, theme::OCHRE_BRIGHT));

                if let Some(tex) = icon {
                    let icon_side = (radius * 1.42).round();
                    painter.image(
                        *tex,
                        Rect::from_center_size(center, vec2(icon_side, icon_side)),
                        Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                        Color32::WHITE,
                    );
                } else {
                    theme::icon_tunic(&painter, center, radius * 0.56, swatch, theme::tint(255, 238, 214, 95));
                }

                if show_nametags && !name.trim().is_empty() {
                    let v_off = radius + (10.5 * scale.min(1.6));
                    let place_above = center.y + v_off + 10.0 > screen.bottom() || dir_norm.y > 0.55;
                    let caption_pos = if place_above {
                        center - vec2(0.0, v_off)
                    } else {
                        center + vec2(0.0, v_off)
                    };
                    paint_nametag(&painter, screen, caption_pos, name, (scale * nametag_size.scale() * 0.84).max(0.74));
                }
            }
        }
    }
}

/// Both nearby and off-screen labels are bare text. Outline the glyphs only
/// so their counters stay transparent over grass, sand and dark rooms.
fn paint_nametag(painter: &egui::Painter, screen: Rect, center: Pos2, name: &str, scale: f32) {
    let font_size = (11.5 * scale).clamp(9.5, 22.0);
    let galley = painter.layout_no_wrap(name.trim().to_owned(), theme::semibold(font_size), Color32::WHITE);
    let space = (screen.size() - galley.size() - Vec2::splat(8.0)).max(Vec2::ZERO) * 0.5;
    let at = center.clamp(screen.center() - space, screen.center() + space) - galley.size() * 0.5;
    let radius = (font_size * 0.075).clamp(1.0, 1.65);
    for angle in 0..8 {
        let offset = Vec2::angled(angle as f32 * std::f32::consts::FRAC_PI_4) * radius;
        painter.galley_with_override_text_color(at + offset, galley.clone(), Color32::from_black_alpha(185));
    }
    painter.galley(at, galley, Color32::WHITE);
}

fn mp_coop_options(ui: &mut Ui, settings: &mut Settings) {
    theme::section(ui, "Companions & HUD");
    theme::toggle_row(ui, "Companion nametags", &mut settings.show_nametags)
        .response
        .on_hover_text(tr("Show each companion's nickname above their head (never on your own Link).").as_ref());
    if settings.show_nametags {
        theme::choice_row(ui, "Nametag size", &mut settings.nametag_size, &options(&NametagSize::ALL, NametagSize::name))
            .response
            .on_hover_text(tr("Scale of the companion nametag above their head.").as_ref());
    }
    theme::toggle_row(ui, "Off-screen pointers", &mut settings.show_offscreen_pointers)
        .response
        .on_hover_text(tr("Show a directional edge pointer with the companion's Link head icon when they are off-screen in the same room.").as_ref());
    theme::toggle_row(ui, "Companion bomb damage", &mut settings.bomb_friendly_fire)
        .response
        .on_hover_text(tr("Allow companion bomb explosions to damage and knock back your Link.").as_ref());
    theme::toggle_row(ui, "Auto-join boss arenas", &mut settings.auto_join_boss)
        .response
        .on_hover_text(tr("Automatically warp into a boss arena when a companion starts a boss fight.").as_ref());
}

/// A line a GameOverlay keeps over the game, in the bottom right corner.
pub fn corner(ctx: &egui::Context, text: &str) {
    egui::Area::new(Id::new("overlay corner")).anchor(Align2::RIGHT_BOTTOM, vec2(-14.0, -14.0)).interactable(false).show(ctx, |ui| {
        theme::hud_frame().show(ui, |ui| {
            ui.label(RichText::new(text).font(theme::mono(11.5)).color(theme::TEXT_DIM));
        });
    });
}

fn idle(games: impl Iterator<Item = Wanted>, jobs: &[Job], waiting: &[Wanted]) -> Vec<Wanted> {
    let busy = |id: u64| waiting.iter().any(|wanted| wanted.program_id == id) || jobs.iter().any(|job| job.program_id == id && !job.stage().finished());
    let mut idle: Vec<Wanted> = Vec::new();
    for game in games {
        if !busy(game.program_id) && !idle.iter().any(|wanted| wanted.program_id == game.program_id) {
            idle.push(game);
        }
    }
    idle
}

fn progress_text(job: &Job) -> String {
    let stage = job.stage();
    let text = match &stage {
        Stage::Downloading(arrived) => tf("Downloading compiler {}%", &[&format!("{:.0}", arrived * 100.0)]),
        Stage::Generating => tr("Reading the game's code").into_owned(),
        Stage::Compiling { done, total } => tf("Compiling {} / {}", &[done, total]),
        Stage::Installing => tr("Linking").into_owned(),
        Stage::Done => tr("Done").into_owned(),
        Stage::Failed(error) => tf("Failed: {}", &[&tr(&error)]),
    };
    let seconds = job.elapsed().as_secs();
    let (cached, eta) = job.progress_detail();
    let reused = if cached > 0 { format!("  ·  {}", tf("{} reused", &[&cached])) } else { String::new() };
    let time = eta.map_or_else(
        || format!("{}:{:02}", seconds / 60, seconds % 60),
        |s| tf("~{} left", &[&format!("{}:{:02}", s / 60, s % 60)]),
    );
    format!("{text}{reused}  ·  {time}")
}

/// A key as a person would call it.
pub fn key_name(key: KeyCode) -> String {
    let name = format!("{key:?}");
    for prefix in ["Key", "Digit", "Arrow"] {
        if let Some(rest) = name.strip_prefix(prefix) {
            return rest.to_owned();
        }
    }
    name
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nearby_names_draw_only_text_and_follow_visibility() {
        let ctx = context();
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(640.0, 360.0));
        let items = [CompanionHudDraw::Nametag { at: screen.center(), name: "Player".into() }];
        for visible in [true, false] {
            let frame = ctx.run_ui(egui::RawInput { screen_rect: Some(screen), ..Default::default() }, |ui| {
                companion_hud(ui.ctx(), screen, &items, NametagSize::Medium, visible);
            });
            let mut shown = false;
            for shape in &frame.shapes {
                match &shape.shape {
                    egui::Shape::Text(txt) => {
                        assert_eq!(txt.galley.text(), "Player");
                        shown = true;
                    }
                    egui::Shape::Noop => {}
                    _ => panic!("a nearby name must not draw a plate or dot"),
                }
            }
            assert_eq!(shown, visible);
            frame.drop_without_applying_deltas();
        }
    }

    fn context() -> egui::Context {
        let ctx = egui::Context::default();
        theme::install(&ctx, Vec::new());
        ctx
    }

    fn run(ctx: &egui::Context, screen: Rect, frames: usize, mut ui: impl FnMut(&mut Ui)) {
        for _ in 0..frames {
            let input = egui::RawInput { screen_rect: Some(screen), ..Default::default() };
            ctx.run_ui(input, |root| ui(root)).drop_without_applying_deltas();
        }
    }

    fn short_screen() -> Rect {
        Rect::from_min_size(Pos2::ZERO, Vec2::new(800.0, 360.0))
    }

    fn area(ctx: &egui::Context, id: &str) -> Rect {
        ctx.memory(|memory| memory.area_rect(Id::new(id))).unwrap_or_else(|| panic!("no {id}"))
    }

    #[test]
    fn a_background_fills_the_area_without_stretching() {
        let wide = cover(Vec2::new(200.0, 100.0), [100, 100]);
        assert_eq!((wide.min.x, wide.max.x), (0.0, 1.0));
        assert_eq!((wide.min.y, wide.max.y), (0.25, 0.75));
        let tall = cover(Vec2::new(100.0, 200.0), [100, 100]);
        assert_eq!((tall.min.x, tall.max.x), (0.25, 0.75));
        assert_eq!((tall.min.y, tall.max.y), (0.0, 1.0));
    }

    #[test]
    fn big_pictures_are_scaled_down_keeping_their_shape() {
        let path = std::env::temp_dir().join(format!("zakuro-background-{}.png", std::process::id()));
        image::RgbaImage::from_pixel(BACKGROUND_SIDE * 2, BACKGROUND_SIDE, image::Rgba([10, 20, 30, 255])).save(&path).unwrap();
        let decoded = decode(&path);
        std::fs::remove_file(&path).ok();
        let decoded = decoded.unwrap();
        assert_eq!(decoded.size, [BACKGROUND_SIDE as usize, BACKGROUND_SIDE as usize / 2]);
        assert_eq!(decoded.pixels[0].to_array(), [10, 20, 30, 255]);
        assert!(decode(Path::new("/nowhere/at/all.png")).is_err());
    }

    #[test]
    fn every_settings_page_fits_a_short_screen() {
        let ctx = context();
        let mut settings = Settings::default();
        for own in [false, true] {
            for tab in SettingsTab::ALL {
                let mut menus = Menus { settings_open: true, settings_tab: tab, ..Menus::default() };
                run(&ctx, short_screen(), 3, |ui| {
                    menus.settings(ui.ctx(), &mut settings, own);
                });
                let window = area(&ctx, "settings");
                assert!(short_screen().contains_rect(window), "own={own} {tab:?}: {window:?}");
            }
        }
        assert_eq!(settings, Settings::default(), "drawing the pages changes nothing");
    }

    #[test]
    fn translated_settings_fit_a_short_screen_and_search_works() {
        struct ResetLang;
        impl Drop for ResetLang {
            fn drop(&mut self) {
                crate::i18n::set(crate::i18n::Lang::English);
            }
        }
        let _guard = ResetLang;
        let ctx = egui::Context::default();
        theme::install(&ctx, crate::gui::system_fonts());
        let mut settings = Settings::default();
        for lang in crate::i18n::Lang::ALL {
            crate::i18n::set(lang);
            let mut menus = Menus { library_drawer_open: true, ..Menus::default() };
            run(&ctx, short_screen(), 2, |ui| {
                menus.library(ui, &Library::default(), &settings, &[], &[]);
            });
            assert!(short_screen().contains_rect(area(&ctx, "library_drawer_modal")), "{lang:?}");
            menus.compiler_offer = Some(Vec::new());
            run(&ctx, short_screen(), 3, |ui| {
                menus.compiler_offer(ui.ctx());
            });
            assert!(short_screen().contains_rect(area(&ctx, "Compiler Needed")), "{lang:?}");
            for tab in SettingsTab::ALL {
                let mut menus = Menus { settings_open: true, settings_tab: tab, ..Menus::default() };
                run(&ctx, short_screen(), 2, |ui| {
                    menus.settings(ui.ctx(), &mut settings, false);
                });
                let window = area(&ctx, "settings");
                assert!(short_screen().contains_rect(window), "{lang:?} {tab:?}: {window:?}");
            }
        }
        crate::i18n::set(crate::i18n::Lang::French);
        assert!(tab_matches("vidéo", SettingsTab::Video) || tab_matches("affichage", SettingsTab::Video));
        assert!(tab_matches("dualsense", SettingsTab::Input));
    }

    #[test]
    fn searching_the_settings_finds_pages_by_their_words() {
        let ctx = context();
        let mut settings = Settings::default();
        let mut menus = Menus { settings_open: true, settings_search: "dualsense".to_owned(), ..Menus::default() };
        run(&ctx, short_screen(), 2, |ui| {
            menus.settings(ui.ctx(), &mut settings, false);
        });
        assert!(short_screen().contains_rect(area(&ctx, "settings")));
        assert!(matches_query("dualsense touchpad", SettingsTab::Input.keywords()));
        assert!(!matches_query("dualsense", SettingsTab::Audio.keywords()));
    }

    fn frame_of_a_row(ctx: &egui::Context, click: bool, mut row: impl FnMut(&mut Ui)) {
        let at = egui::pos2(16.0, 16.0);
        let mut events = vec![egui::Event::PointerMoved(at)];
        if click {
            let press = |pressed| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
            events.extend([press(true), press(false)]);
        }
        let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(400.0, 200.0));
        let input = egui::RawInput { screen_rect: Some(screen), events, ..Default::default() };
        let panel = egui::Frame::NONE.inner_margin(8.0);
        ctx.run_ui(input, |ui| drop(panel.show(ui, |ui| row(ui)))).drop_without_applying_deltas();
    }

    #[test]
    fn interface_language_cycles_live_without_changing_the_console() {
        use crate::i18n::{self, UiLanguage};
        let ctx = context();
        let mut settings = Settings::default();
        let console = settings.language;
        for &language in UiLanguage::ALL[1..].iter().chain([&UiLanguage::Auto]) {
            frame_of_a_row(&ctx, false, |ui| { interface_language(ui, &mut settings); });
            frame_of_a_row(&ctx, true, |ui| { interface_language(ui, &mut settings); });
            assert_eq!(settings.ui_language, language);
            assert_eq!(i18n::current(), language.resolve());
            assert_eq!(settings.language, console);
            let restored: Settings = toml::from_str(&toml::to_string(&settings).unwrap()).unwrap();
            assert_eq!(restored.ui_language, language);
            assert!(tab_matches(&tr("Interface language").to_lowercase(), SettingsTab::General));
        }
        i18n::set(i18n::Lang::English);
    }

    #[test]
    fn ticking_a_row_gives_the_game_a_value_of_its_own() {
        let ctx = context();
        let mut value = None;
        for expected in [Some(3), None] {
            frame_of_a_row(&ctx, false, |ui| own(ui, &mut value, &3u32, resolution));
            frame_of_a_row(&ctx, true, |ui| own(ui, &mut value, &3u32, resolution));
            assert_eq!(value, expected);
        }
    }

    #[test]
    fn a_games_settings_fit_a_short_screen() {
        let ctx = context();
        let mut menus = Menus { game_settings: Some((0x0004_0000_0012_3400, "A game".to_owned())), ..Menus::default() };
        let mut settings = Settings::default();
        run(&ctx, short_screen(), 3, |ui| {
            menus.game_settings(ui.ctx(), &mut settings);
        });
        assert!(short_screen().contains_rect(area(&ctx, "game settings")));
        assert!(settings.per_game.is_empty(), "opening the window gives the game nothing");
    }

    #[test]
    fn a_long_message_can_still_be_closed() {
        let ctx = context();
        let mut menus = Menus { message: Some("Recompiling a game failed, it did.\n\n".repeat(200)), ..Menus::default() };
        let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(800.0, 480.0));
        run(&ctx, screen, 3, |ui| menus.message(ui.ctx()));
        let window = area(&ctx, "message");
        assert!(screen.contains_rect(window), "{window:?}");
    }

    #[test]
    fn games_already_in_line_are_left_out() {
        let wanted = |program_id, path: &str| Wanted { program_id, path: path.into() };
        let games = || [wanted(1, "a"), wanted(2, "b"), wanted(3, "c")].into_iter();
        let ids = |games: Vec<Wanted>| games.into_iter().map(|game| game.program_id).collect::<Vec<_>>();
        assert_eq!(ids(idle(games(), &[], &[])), [1, 2, 3]);
        let twice = idle([wanted(1, "a.3ds"), wanted(2, "b"), wanted(1, "a.cci")].into_iter(), &[], &[]);
        assert_eq!(twice, [wanted(1, "a.3ds"), wanted(2, "b")], "the same game twice in the folder");
        assert_eq!(ids(idle(games(), &[], &[wanted(2, "b")])), [1, 3]);
        let job = Job::at_stage(1, Stage::Compiling { done: 1, total: 2 });
        assert_eq!(ids(idle(games(), std::slice::from_ref(&job), &[wanted(2, "b")])), [3]);
        let job = Job::at_stage(1, Stage::Failed("no".to_owned()));
        assert_eq!(ids(idle(games(), std::slice::from_ref(&job), &[])), [1, 2, 3]);
    }

    #[test]
    fn keys_have_short_names() {
        assert_eq!(key_name(KeyCode::KeyX), "X");
        assert_eq!(key_name(KeyCode::ArrowUp), "Up");
        assert_eq!(key_name(KeyCode::Digit1), "1");
        assert_eq!(key_name(KeyCode::Enter), "Enter");
    }

    #[test]
    fn the_menu_over_a_game_fits_and_asks_before_quitting() {
        let ctx = context();
        let mut menus = Menus { menu_open: true, slot: 1, ..Menus::default() };
        let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(800.0, 480.0));
        run(&ctx, screen, 3, |ui| {
            let actions = menus.game(ui, "A Link Between Worlds", Some(ALBW_EUR_PROGRAM_ID), Some(60.0), true, true, &[], 0, Some("saved just now"));
            assert!(actions.is_empty());
        });
        let window = area(&ctx, "pause_menu");
        assert!(screen.contains_rect(window), "{window:?}");
        assert!(window.top() >= TOP_BAR_HEIGHT, "the session page stays below the bar");
        menus.confirm = Some(Confirm::Quit);
        run(&ctx, screen, 2, |ui| {
            let actions = menus.game(ui, "A Link Between Worlds", Some(ALBW_EUR_PROGRAM_ID), None, true, false, &[], 0, None);
            assert!(!actions.contains(&Action::Quit), "quitting waits for an answer");
        });
        let confirm = area(&ctx, "confirm");
        assert!(screen.contains_rect(confirm), "{confirm:?}");
    }

    #[test]
    fn the_other_windows_fit_a_short_screen() {
        let ctx = context();
        let mut menus = Menus { albw_essentials_open: true, mods_open: true, ..Menus::default() };
        let mut settings = Settings::default();
        let mut actions = Vec::new();
        run(&ctx, short_screen(), 2, |ui| {
            menus.essentials_modal(ui.ctx(), |ui| {
                ui.label("Embedded ALBW Essentials");
            });
            menus.mods_modal(ui.ctx(), &mut settings, &mut actions);
        });
        for id in ["albw_essentials_modal", "mods_modal"] {
            assert!(short_screen().contains_rect(area(&ctx, id)), "{id}");
        }
    }

    #[test]
    fn a_controller_moves_through_the_settings() {
        let ctx = context();
        let mut settings = Settings::default();
        let mut menus = Menus { settings_open: true, settings_tab: SettingsTab::Video, ..Menus::default() };
        fn frame(ctx: &egui::Context, menus: &mut Menus, settings: &mut Settings, key: Option<Key>) {
            let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 720.0));
            let events = key.map(|key| egui::Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE }).into_iter().collect();
            let input = egui::RawInput { screen_rect: Some(screen), events, ..Default::default() };
            ctx.run_ui(input, |ui| drop(menus.settings(ui.ctx(), settings, false))).drop_without_applying_deltas();
        }
        frame(&ctx, &mut menus, &mut settings, None);
        theme::request_focus_first(&ctx);
        frame(&ctx, &mut menus, &mut settings, None);
        frame(&ctx, &mut menus, &mut settings, None);
        let first = ctx.memory(|memory| memory.focused());
        assert!(first.is_some(), "the first row takes the focus");
        frame(&ctx, &mut menus, &mut settings, Some(Key::ArrowRight));
        frame(&ctx, &mut menus, &mut settings, None);
        assert_eq!(ctx.memory(|memory| memory.focused()), first, "left and right change the value, not the focus");
        assert_ne!(settings.resolution, Settings::default().resolution, "right picked the next resolution");
        frame(&ctx, &mut menus, &mut settings, Some(Key::ArrowDown));
        frame(&ctx, &mut menus, &mut settings, None);
        assert_ne!(ctx.memory(|memory| memory.focused()), first, "down goes to the next row");
        frame(&ctx, &mut menus, &mut settings, Some(Key::PageDown));
        assert_eq!(menus.settings_tab, SettingsTab::Layout, "the shoulder buttons go through the pages");
    }

    #[test]
    fn a_controller_lands_on_resume_in_the_menu_over_a_game() {
        let ctx = context();
        let mut menus = Menus { menu_open: true, ..Menus::default() };
        let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 720.0));
        let mut frame = |key: Option<Key>| {
            let events = key.map(|key| egui::Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE }).into_iter().collect();
            let input = egui::RawInput { screen_rect: Some(screen), events, ..Default::default() };
            let mut actions = Vec::new();
            ctx.run_ui(input, |ui| actions = menus.game(ui, "A game", None, None, true, false, &[], 0, None)).drop_without_applying_deltas();
            actions
        };
        frame(None);
        theme::request_focus_first(&ctx);
        frame(Some(Key::ArrowDown));
        frame(None);
        assert!(ctx.memory(|memory| memory.focused()).is_some(), "Resume takes the focus");
        let actions = frame(Some(Key::Enter));
        assert_eq!(actions, [Action::Resume]);
    }

    #[test]
    fn the_title_screen_draws_with_and_without_games() {
        let ctx = context();
        let mut menus = Menus::default();
        let library = Library::default();
        let settings = Settings::default();
        run(&ctx, Rect::from_min_size(Pos2::ZERO, Vec2::new(1024.0, 576.0)), 2, |ui| {
            let actions = menus.library(ui, &library, &settings, &[], &[]);
            assert!(actions.is_empty());
        });
        menus.library_drawer_open = true;
        run(&ctx, short_screen(), 2, |ui| {
            menus.library(ui, &library, &settings, &[], &[]);
        });
        assert!(short_screen().contains_rect(area(&ctx, "library_drawer_modal")));
    }

    #[test]
    fn title_shortcut_opens_the_case_and_skin_and_dye_are_independent() {
        let ctx = context();
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1120.0, 680.0));
        let mut menus = Menus { title_selected: 2, settings_search: "graphics".to_owned(), ..Menus::default() };
        let mut settings = Settings::default();
        let library = Library::default();
        let draw = |events: Vec<egui::Event>, menus: &mut Menus, settings: &mut Settings| {
            let mut actions = Vec::new();
            ctx.run_ui(egui::RawInput { screen_rect: Some(screen), events, ..Default::default() }, |ui| {
                actions = menus.library(ui, &library, settings, &[], &[]);
                actions.extend(menus.settings(ui.ctx(), settings, false));
            }).drop_without_applying_deltas();
            actions
        };
        draw(vec![key_event(Key::Enter, false)], &mut menus, &mut settings);
        assert!(menus.settings_open && menus.quick_tunics && menus.settings_search.is_empty());
        for _ in 0..2 {
            draw(vec![], &mut menus, &mut settings);
        }
        let window = area(&ctx, "tunic_case");
        assert!(screen.contains_rect(window));
        for colour in LinkColour::ALL {
            let tile = TUNIC_RACK.iter().position(|&c| c == colour).expect("missing tunic");
            let rect = ctx.read_response(Id::new(("wardrobe", colour.id()))).expect("missing inventory cell").rect;
            assert!(window.contains_rect(rect), "{colour:?}: {rect:?} in {window:?}");
            let pos = rect.center();
            let prev = settings.link_colour;
            let button = |pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
            draw(vec![egui::Event::PointerMoved(pos), button(true)], &mut menus, &mut settings);
            let actions = draw(vec![button(false)], &mut menus, &mut settings);
            let expected = if colour.from_game() { prev.on_skin(colour) } else { colour.on_skin(prev) };
            assert_eq!(settings.link_colour, expected, "tile {tile}");
            assert_eq!(actions.contains(&Action::Settings), prev != expected);
        }
        assert_eq!(settings.link_colour, LinkColour::MailRedWhite);
        let pos = ctx.read_response(Id::new("wardrobe original")).unwrap().rect.center();
        let button = |pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
        draw(vec![egui::Event::PointerMoved(pos), button(true)], &mut menus, &mut settings);
        draw(vec![button(false)], &mut menus, &mut settings);
        assert_eq!(settings.link_colour, LinkColour::MailRed);
        draw(vec![key_event(Key::Escape, false)], &mut menus, &mut settings);
        assert!(!menus.title_modal_open());
    }

    #[test]
    fn wardrobe_keeps_the_gear_and_all_eight_dyes_reachable() {
        assert!(TUNIC_RACK[..3].iter().all(|c| c.from_game()));
        assert!(TUNIC_RACK[3..].iter().all(|c| !c.from_game()));
        for (w, h) in [(800.0, 360.0), (1120.0, 680.0), (1920.0, 1080.0)] {
            let ctx = context();
            let screen = Rect::from_min_size(Pos2::ZERO, vec2(w, h));
            let mut menus = Menus { menu_open: true, ..Menus::default() };
            let mut settings = Settings::default();
            menus.open_tunics(&ctx, false);
            run(&ctx, screen, 4, |ui| {
                menus.settings(ui.ctx(), &mut settings, false);
            });
            let window = area(&ctx, "tunic_case");
            assert!(screen.contains_rect(window) && window.top() > TOP_BAR_HEIGHT);
            if w > 1000.0 {
                assert!(window.left() > screen.center().x);
            }
            let mut occupied = Vec::new();
            for c in LinkColour::ALL {
                let r = ctx.read_response(Id::new(("wardrobe", c.id()))).unwrap().interact_rect;
                assert!(window.contains_rect(r) && r.height() >= 32.0);
                assert!(occupied.iter().all(|&other| !r.intersects(other)));
                occupied.push(r);
            }
        }
    }

    #[test]
    fn f1_slides_in_then_opens_the_wardrobe_even_from_a_room() {
        let ctx = context();
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1120.0, 680.0));
        let mut menus = Menus::default();
        let mut settings = Settings::default();
        let mut frame = |menus: &mut Menus, events: Vec<egui::Event>| {
            ctx.run_ui(egui::RawInput { screen_rect: Some(screen), events, ..Default::default() }, |ui| {
                menus.game(ui, "ALBW", Some(ALBW_EUR_PROGRAM_ID), None, true, false, &[], 0, None);
                menus.settings(ui.ctx(), &mut settings, false);
                if menus.multiplayer_open {
                    menus.multiplayer(ui.ctx(), &mut settings, Some(&host_room(1)));
                }
            }).drop_without_applying_deltas();
        };
        frame(&mut menus, vec![]);
        menus.menu_open = true;
        frame(&mut menus, vec![]);
        let bar = egui::LayerId::new(Order::Foreground, Id::new("fresc_top_bar"));
        let offset = || ctx.layer_transform_to_global(bar).unwrap_or_default().translation.y;
        assert!(offset() < 0.0);
        for _ in 0..22 {
            frame(&mut menus, vec![]);
        }
        assert_eq!(offset(), 0.0);
        menus.multiplayer_open = true;
        frame(&mut menus, vec![]);
        frame(&mut menus, vec![]);
        let pos = pos2(250.0, 26.0);
        let button = |pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
        frame(&mut menus, vec![egui::Event::PointerMoved(pos), button(true)]);
        frame(&mut menus, vec![button(false)]);
        assert!(menus.quick_tunics && menus.settings_open && !menus.multiplayer_open);
        menus.back_in_menu();
        assert!(menus.menu_open && !menus.settings_open && !menus.quick_tunics);
        menus.open_tunics(&ctx, true);
        menus.back_in_menu();
        assert!(menus.menu_open && menus.multiplayer_open && !menus.settings_open);
    }

    #[test]
    fn coop_debug_window_fits_a_short_screen() {
        let ctx = context();
        let mut menus = Menus { coop_debug_open: true, ..Menus::default() };
        let mut debug = CoopDebug::default();
        let mut rate = CoopSendRate::Auto;
        let view = crate::albw_coop::Coop::default().debug_view(None, None);
        run(&ctx, short_screen(), 2, |ui| {
            menus.coop_debug(ui.ctx(), &mut debug, &mut rate, Some(&view));
        });
        let win = area(&ctx, "coop_debug");
        assert!(short_screen().contains_rect(win), "{win:?}");

        let desktop = Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 720.0));
        let mut occupied = view;
        occupied.game_running = true;
        occupied.slots[0].occupied = true;
        occupied.slots[0].label = "player 2".to_owned();
        run(&ctx, desktop, 2, |ui| {
            menus.coop_debug(ui.ctx(), &mut debug, &mut rate, Some(&occupied));
        });
        let win_720 = area(&ctx, "coop_debug");
        assert!(desktop.contains_rect(win_720), "{win_720:?}");
        assert!(win_720.height() < 640.0, "expected occupied Co-op Debug to fit 720p without scrolling, got {:?}", win_720);
    }

    fn key_event(key: Key, shift: bool) -> egui::Event {
        egui::Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers { shift, ..Default::default() } }
    }

    fn client_room() -> RoomView {
        RoomView {
            internet: false,
            name: "player's room".into(),
            addresses: Vec::new(),
            members: vec![
                MemberView { nickname: "player".into(), mac: [1; 6], you: false, host: true, colour: Some(LinkColour::Blue), doing: "Hyrule".into(), drawn: true, signal: Some(Signal::Good), can_join: true },
                MemberView { nickname: "player 2".into(), mac: [2; 6], you: true, host: false, colour: Some(LinkColour::Purple), doing: "Hyrule".into(), drawn: false, signal: None, can_join: false },
            ],
            most: 4,
            port: None,
            download_play: None,
            coop_note: None,
            adventure: None,
        }
    }

    fn host_room(addresses: usize) -> RoomView {
        RoomView {
            internet: false,
            name: "player's room".into(),
            addresses: (0..addresses).map(|i| (format!("Net {i}"), format!("192.168.1.{}:24873", 10 + i))).collect(),
            members: vec![
                MemberView { nickname: "player".into(), mac: [1; 6], you: true, host: true, colour: Some(LinkColour::Blue), doing: "Hyrule".into(), drawn: false, signal: None, can_join: false },
                MemberView { nickname: "player 2".into(), mac: [2; 6], you: false, host: false, colour: Some(LinkColour::Purple), doing: "Hyrule".into(), drawn: true, signal: Some(Signal::Good), can_join: true },
            ],
            most: 4,
            port: Some(24873),
            download_play: None,
            coop_note: None,
            adventure: None,
        }
    }

    /// whether Tab, as many times as it takes, then Space, gives `wanted` in
    /// the multiplayer window over the pause menu, a fresh window each try.
    fn reached_by_tabs(screen: Rect, room: Option<&RoomView>, wanted: &Action) -> bool {
        (0..60).any(|tabs| {
            let ctx = context();
            let mut menus = Menus { menu_open: true, multiplayer_open: true, ..Menus::default() };
            if matches!(wanted, Action::InternetHost | Action::InternetJoin) {
                menus.internet_tab = true;
                menus.internet_code = "K7PM-4QTX".into();
            }
            menus.nearby.push(NearbyRoom { name: "player's room".into(), address: "127.0.0.1:24873".into(), members: 1, most: 4, password: false });
            let mut settings = Settings::default();
            settings.room_address = "127.0.0.1:24873".into();
            let mut frame = |events: Vec<egui::Event>| {
                let mut actions = Vec::new();
                let input = egui::RawInput { screen_rect: Some(screen), events, ..Default::default() };
                ctx.run_ui(input, |ui| {
                    actions.extend(menus.game(ui, "ALBW", Some(ALBW_EUR_PROGRAM_ID), Some(60.0), true, true, &[], 0, None));
                    actions.extend(menus.multiplayer(ui.ctx(), &mut settings, room));
                })
                .drop_without_applying_deltas();
                actions
            };
            frame(Vec::new());
            for _ in 0..tabs {
                frame(vec![key_event(Key::Tab, false)]);
            }
            frame(vec![key_event(Key::Space, false)]).contains(wanted)
        })
    }

    #[test]
    fn pause_multiplayer_and_coop_debug_keyboard_navigation() {
        let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 720.0));
        let step = |ctx: &egui::Context, events: Vec<egui::Event>, f: &mut dyn FnMut(&mut Ui)| {
            let input = egui::RawInput { screen_rect: Some(screen), events, ..Default::default() };
            ctx.run_ui(input, |ui| f(ui)).drop_without_applying_deltas();
        };

        // 1. the pause menu opens Multiplayer by the keyboard
        let ctx = context();
        let mut menus = Menus { menu_open: true, ..Menus::default() };
        step(&ctx, Vec::new(), &mut |ui| {
            let _ = menus.game(ui, "ALBW", Some(ALBW_EUR_PROGRAM_ID), Some(60.0), true, true, &[], 0, None);
        });
        for _ in 0..33 {
            step(&ctx, vec![key_event(Key::Tab, false)], &mut |ui| {
                let _ = menus.game(ui, "ALBW", Some(ALBW_EUR_PROGRAM_ID), Some(60.0), true, true, &[], 0, None);
            });
        }
        step(&ctx, vec![key_event(Key::Space, false)], &mut |ui| {
            let _ = menus.game(ui, "ALBW", Some(ALBW_EUR_PROGRAM_ID), Some(60.0), true, true, &[], 0, None);
        });
        assert!(menus.multiplayer_open, "Tab(33)+Space should open Multiplayer from Pause");

        // 2. every action of the window is reached by the keyboard, in a room
        //    or out of one, as host or guest
        assert!(reached_by_tabs(screen, Some(&client_room()), &Action::LeaveRoom), "a guest leaves the room");
        assert!(reached_by_tabs(screen, Some(&client_room()), &Action::JoinPlayer([1; 6])), "a guest warps to the host");
        assert!(reached_by_tabs(screen, None, &Action::JoinRoom), "a room found is joined");
        assert!(reached_by_tabs(screen, None, &Action::HostRoom), "a room is opened");
        for addresses in [1usize, 2] {
            assert!(reached_by_tabs(screen, Some(&host_room(addresses)), &Action::ShowOut([2; 6])), "the host shows a guest out, {addresses} addresses");
        }
        let small = Rect::from_min_size(Pos2::ZERO, Vec2::new(960.0, 500.0));
        assert!(reached_by_tabs(small, Some(&client_room()), &Action::LeaveRoom), "a small window too");
        for size in [screen, small] {
            assert!(reached_by_tabs(size, None, &Action::InternetHost));
            assert!(reached_by_tabs(size, None, &Action::InternetJoin));
        }

        // 3. Co-op Debug: the first toggle follows the close button.
        let ctx = context();
        let mut menus = Menus { coop_debug_open: true, ..Menus::default() };
        let mut debug = CoopDebug::default();
        let mut rate = CoopSendRate::Auto;
        let view = crate::albw_coop::Coop::default().debug_view(None, None);
        step(&ctx, Vec::new(), &mut |ui| menus.coop_debug(ui.ctx(), &mut debug, &mut rate, Some(&view)));
        for _ in 0..2 {
            step(&ctx, vec![key_event(Key::Tab, false)], &mut |ui| menus.coop_debug(ui.ctx(), &mut debug, &mut rate, Some(&view)));
        }
        step(&ctx, vec![key_event(Key::Space, false)], &mut |ui| menus.coop_debug(ui.ctx(), &mut debug, &mut rate, Some(&view)));
        assert!(debug.no_held, "Tab(2)+Space in Co-op Debug should toggle no_held");

        // 4. the wide pause menu with a save opens Multiplayer too, and the
        //    Co-op Debug window is clicked where it shows
        let wide = Rect::from_min_size(Pos2::ZERO, Vec2::new(964.0, 760.0));
        let step_w = |c: &egui::Context, events: Vec<egui::Event>, f: &mut dyn FnMut(&mut Ui)| {
            let input = egui::RawInput { screen_rect: Some(wide), events, ..Default::default() };
            c.run_ui(input, |ui| f(ui)).drop_without_applying_deltas();
        };
        let cx = context();
        let mut m = Menus { menu_open: true, ..Menus::default() };
        step_w(&cx, Vec::new(), &mut |ui| {
            let _ = m.game(ui, "ALBW", Some(ALBW_EUR_PROGRAM_ID), Some(60.0), true, true, &[], 0, Some("saved just now"));
        });
        for _ in 0..34 {
            step_w(&cx, vec![key_event(Key::Tab, false)], &mut |ui| {
                let _ = m.game(ui, "ALBW", Some(ALBW_EUR_PROGRAM_ID), Some(60.0), true, true, &[], 0, Some("saved just now"));
            });
        }
        step_w(&cx, vec![key_event(Key::Space, false)], &mut |ui| {
            let _ = m.game(ui, "ALBW", Some(ALBW_EUR_PROGRAM_ID), Some(60.0), true, true, &[], 0, Some("saved just now"));
        });
        assert!(m.multiplayer_open, "Tab(34)+Space with saved=Some should open Multiplayer at 964x760");
        assert!(reached_by_tabs(wide, Some(&client_room()), &Action::LeaveRoom), "LeaveRoom at 964x760");

        let cx = context();
        let mut m = Menus { coop_debug_open: true, ..Menus::default() };
        let mut d = CoopDebug::default();
        let mut r = CoopSendRate::Auto;
        let mut occ = crate::albw_coop::Coop::default().debug_view(None, None);
        occ.game_running = true;
        occ.slots[0].occupied = true;
        occ.slots[0].label = "player 2".into();
        step_w(&cx, Vec::new(), &mut |ui| m.coop_debug(ui.ctx(), &mut d, &mut r, Some(&occ)));
        step_w(&cx, Vec::new(), &mut |ui| m.coop_debug(ui.ctx(), &mut d, &mut r, Some(&occ)));
        let click_pos = pos2(wide.right() - 496.0, 601.0);
        step_w(&cx, vec![egui::Event::PointerMoved(click_pos)], &mut |ui| m.coop_debug(ui.ctx(), &mut d, &mut r, Some(&occ)));
        step_w(&cx, vec![egui::Event::PointerButton { pos: click_pos, button: egui::PointerButton::Primary, pressed: true, modifiers: egui::Modifiers::NONE }], &mut |ui| m.coop_debug(ui.ctx(), &mut d, &mut r, Some(&occ)));
        step_w(&cx, vec![egui::Event::PointerButton { pos: click_pos, button: egui::PointerButton::Primary, pressed: false, modifiers: egui::Modifiers::NONE }], &mut |ui| m.coop_debug(ui.ctx(), &mut d, &mut r, Some(&occ)));
        assert!(d.no_held, "clicking logical (right-496, 601) should toggle no_held");
    }

    /// a controller in the multiplayer window opens Link customization in
    /// settings, where arrows navigate tunics and text fields keep arrows.
    #[test]
    fn a_controller_finds_its_way_around_the_multiplayer_window() {
        let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 720.0));
        let ctx = context();
        let mut menus = Menus { multiplayer_open: true, ..Menus::default() };
        let mut settings = Settings::default();
        settings.link_colour = LinkColour::Green;
        let frame = |menus: &mut Menus, events: Vec<egui::Event>, settings: &mut Settings| {
            let input = egui::RawInput { screen_rect: Some(screen), events, ..Default::default() };
            ctx.run_ui(input, |ui| {
                if menus.settings_open {
                    let _ = menus.settings(ui.ctx(), settings, false);
                }
                if menus.multiplayer_open {
                    let _ = menus.multiplayer(ui.ctx(), settings, None);
                }
            })
            .drop_without_applying_deltas();
        };
        frame(&mut menus, Vec::new(), &mut settings);
        frame(&mut menus, Vec::new(), &mut settings);
        frame(&mut menus, vec![key_event(Key::Tab, false)], &mut settings);
        assert!(ctx.text_edit_focused(), "the nickname is first in Multiplayer");
        frame(&mut menus, Vec::new(), &mut settings);
        frame(&mut menus, vec![key_event(Key::ArrowDown, false)], &mut settings);
        assert!(ctx.text_edit_focused(), "a text field keeps the arrows");
        frame(&mut menus, vec![key_event(Key::Tab, false)], &mut settings);
        assert!(!ctx.text_edit_focused(), "Tab leaves it");
        frame(&mut menus, vec![key_event(Key::Space, false)], &mut settings);
        assert!(menus.settings_open && !menus.multiplayer_open, "Customize opens Settings -> Link");
        assert_eq!(menus.settings_tab, SettingsTab::Link);
        assert!(menus.return_to_multiplayer);

        frame(&mut menus, Vec::new(), &mut settings);
        frame(&mut menus, vec![key_event(Key::ArrowRight, false)], &mut settings);
        frame(&mut menus, vec![key_event(Key::Space, false)], &mut settings);
        assert_eq!(settings.link_colour, LinkColour::Blue, "right of Green is Blue");
        frame(&mut menus, vec![key_event(Key::ArrowDown, false)], &mut settings);
        frame(&mut menus, vec![key_event(Key::Space, false)], &mut settings);
        assert_eq!(settings.link_colour, LinkColour::MailBlueGold, "Gold sits below Blue in the first row of dyes");
        assert!(ctx.memory(|memory| memory.focused().is_some()));
    }

    #[test]
    fn clicking_outside_modals_closes_only_top_popup_and_ignores_drag_or_top_bar() {
        let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 720.0));
        let ctx = context();
        let mut menus = Menus { menu_open: true, settings_open: true, ..Menus::default() };
        let mut settings = Settings::default();
        let run = |menus: &mut Menus, settings: &mut Settings, events: Vec<egui::Event>| -> Vec<Action> {
            let mut actions = Vec::new();
            let input = egui::RawInput { screen_rect: Some(screen), events, ..Default::default() };
            ctx.run_ui(input, |ui| {
                actions.extend(menus.game(ui, "ALBW", Some(ALBW_EUR_PROGRAM_ID), Some(60.0), true, false, &[], 0, None));
                actions.extend(menus.settings(ui.ctx(), settings, false));
            })
            .drop_without_applying_deltas();
            actions
        };
        let click = |menus: &mut Menus, settings: &mut Settings, at: Pos2| -> Vec<Action> {
            run(
                menus,
                settings,
                vec![
                    egui::Event::PointerMoved(at),
                    egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed: true, modifiers: egui::Modifiers::NONE },
                ],
            );
            run(
                menus,
                settings,
                vec![egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed: false, modifiers: egui::Modifiers::NONE }],
            )
        };

        run(&mut menus, &mut settings, Vec::new());

        click(&mut menus, &mut settings, pos2(640.0, 48.0));
        assert!(menus.settings_open && menus.menu_open, "clicking inside top_bar never dismisses modals");

        let inside = pos2(640.0, 360.0);
        let outside = pos2(20.0, 680.0);
        run(
            &mut menus,
            &mut settings,
            vec![
                egui::Event::PointerMoved(inside),
                egui::Event::PointerButton { pos: inside, button: egui::PointerButton::Primary, pressed: true, modifiers: egui::Modifiers::NONE },
            ],
        );
        run(
            &mut menus,
            &mut settings,
            vec![
                egui::Event::PointerMoved(outside),
                egui::Event::PointerButton { pos: outside, button: egui::PointerButton::Primary, pressed: false, modifiers: egui::Modifiers::NONE },
            ],
        );
        assert!(menus.settings_open && menus.menu_open, "dragging from inside out must not dismiss");

        click(&mut menus, &mut settings, outside);
        assert!(!menus.settings_open && menus.menu_open, "first outside click closes only top modal (Settings)");

        let actions = click(&mut menus, &mut settings, outside);
        assert!(!menus.menu_open, "second outside click closes pause menu");
        assert!(actions.contains(&Action::Resume), "closing pause menu resumes game");
    }

    #[test]
    fn speed_up_controls_disabled_in_multiplayer() {
        let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 720.0));
        let ctx = context();
        let mut menus = Menus {
            menu_open: true,
            settings_open: true,
            settings_tab: SettingsTab::Input,
            in_multiplayer: true,
            ..Menus::default()
        };
        let mut settings = Settings::default();
        let initial_speed = settings.speed_up;
        let initial_toggle = settings.speed_up_toggles;
        let mut step = |events: Vec<egui::Event>| {
            let input = egui::RawInput { screen_rect: Some(screen), events, ..Default::default() };
            ctx.run_ui(input, |ui| {
                let _ = menus.game(ui, "ALBW", Some(ALBW_EUR_PROGRAM_ID), Some(60.0), true, false, &[], 0, None);
                let _ = menus.settings(ui.ctx(), &mut settings, false);
            })
            .drop_without_applying_deltas();
        };

        step(Vec::new());
        step(vec![key_event(Key::Tab, false)]);
        for _ in 0..8 {
            step(vec![key_event(Key::Tab, false)]);
            step(vec![key_event(Key::ArrowRight, false)]);
            step(vec![key_event(Key::Space, false)]);
        }
        assert_eq!(settings.speed_up, initial_speed);
        assert_eq!(settings.speed_up_toggles, initial_toggle);
        assert!(menus.rebinding.is_none() && menus.rebinding_pad.is_none());
    }

    #[test]
    fn adventure_picker_fits_narrow_and_wide_windows_and_guards_coop_states() {
        let mut settings = Settings::default();
        for (w, h) in [(640.0, 480.0), (1280.0, 720.0)] {
            let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(w, h));
            let ctx = context();
            let mut menus = Menus {
                multiplayer_open: true,
                adventure_modal_open: true,
                adventure_view: AdventureLobbyView {
                    adventures: vec![AdventureEntryView {
                        id: "adv-1".into(),
                        name: "Hyrule Duo".into(),
                        updated: "saved just now".into(),
                        empty: false,
                    }],
                    solo_exports: vec![AdventureEntryView {
                        id: "solo-1".into(),
                        name: "Hyrule Solo".into(),
                        updated: "saved just now".into(),
                        empty: false,
                    }],
                    selected_id: Some("adv-1".into()),
                    active_solo_name: None,
                    can_continue_solo: Some("Hyrule Duo".into()),
                    personal_slots: [true, false, false],
                },
                ..Menus::default()
            };
            run(&ctx, screen, 2, |ui| {
                let _ = menus.multiplayer(ui.ctx(), &mut settings, None);
            });
            let win = area(&ctx, "adventures");
            assert!(screen.contains_rect(win), "{w}x{h}: {win:?}");
        }

        let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 720.0));
        let reaches_state_action = |in_multiplayer: bool, wanted: &Action| -> bool {
            (0..32).any(|tabs| {
                let ctx = context();
                let mut menus = Menus { menu_open: true, in_multiplayer, ..Menus::default() };
                let mut step = |events: Vec<egui::Event>| {
                    let mut actions = Vec::new();
                    let input = egui::RawInput { screen_rect: Some(screen), events, ..Default::default() };
                    ctx.run_ui(input, |ui| {
                        actions.extend(menus.game(ui, "ALBW", Some(ALBW_EUR_PROGRAM_ID), Some(60.0), true, false, &[], 0, Some("saved just now")));
                    })
                    .drop_without_applying_deltas();
                    actions
                };
                step(Vec::new());
                for _ in 0..tabs {
                    step(vec![key_event(Key::Tab, false)]);
                }
                step(vec![key_event(Key::Space, false)]).contains(wanted)
            })
        };
        assert!(!reaches_state_action(true, &Action::SaveState));
        assert!(!reaches_state_action(true, &Action::LoadState));
        assert!(reaches_state_action(false, &Action::SaveState));
        assert!(reaches_state_action(false, &Action::LoadState));
    }
}
