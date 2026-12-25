//! what the user chose, kept between runs in the system's place for
//! settings.

use std::path::{Path, PathBuf};

use gilrs::Button;
use serde::{Deserialize, Serialize};
use winit::keyboard::KeyCode;
use zakuro_core::services::hid::PadState;
use zakuro_gpu::{CustomScreenBox, ScreenLayout, ScreenOrientation};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Renderer {
    #[default]
    Vulkan,
    OpenGl,
}

/// How many pictures a second are shown. The game always runs at its own
/// speed: 120 shows a picture in between each two of its own. 90 and
/// unlocked, which sped the game up, read as 60.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FpsTarget {
    #[default]
    #[serde(alias = "hz90", alias = "unlocked")]
    Native60,
    Hz120,
}

impl FpsTarget {
    pub const ALL: [Self; 2] = [FpsTarget::Native60, FpsTarget::Hz120];

    pub fn label(self) -> &'static str {
        match self {
            FpsTarget::Native60 => "60 FPS",
            FpsTarget::Hz120 => "120 FPS",
        }
    }
}

/// Three native outfits, each with its original colour or one of eight dyes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LinkColour {
    #[default]
    Green,
    Blue,
    Red,
    Purple,
    Gold,
    Orange,
    Pink,
    Teal,
    Black,
    White,
    MailRed,
    // Preserve the first eleven IDs and their existing settings names.
    MailBlueRed,
    MailBluePurple,
    MailBlueGold,
    MailBlueOrange,
    MailBluePink,
    MailBlueTeal,
    MailBlueBlack,
    MailBlueWhite,
    MailRedRed,
    MailRedPurple,
    MailRedGold,
    MailRedOrange,
    MailRedPink,
    MailRedTeal,
    MailRedBlack,
    MailRedWhite,
}

impl LinkColour {
    pub const ALL: [Self; 11] = [
        LinkColour::Green,
        LinkColour::Blue,
        LinkColour::Red,
        LinkColour::Purple,
        LinkColour::Gold,
        LinkColour::Orange,
        LinkColour::Pink,
        LinkColour::Teal,
        LinkColour::Black,
        LinkColour::White,
        LinkColour::MailRed,
    ];

    const BLUE_DYES: [Self; 8] = [Self::MailBlueRed, Self::MailBluePurple, Self::MailBlueGold, Self::MailBlueOrange, Self::MailBluePink, Self::MailBlueTeal, Self::MailBlueBlack, Self::MailBlueWhite];
    const RED_DYES: [Self; 8] = [Self::MailRedRed, Self::MailRedPurple, Self::MailRedGold, Self::MailRedOrange, Self::MailRedPink, Self::MailRedTeal, Self::MailRedBlack, Self::MailRedWhite];

    pub fn skin(self) -> Self {
        match self.id() {
            1 | 11..=18 => Self::Blue,
            10 | 19..=26 => Self::MailRed,
            _ => Self::Green,
        }
    }

    /// The original eleven swatches also serve as map and wall palettes.
    pub fn palette(self) -> Self {
        match self.id() {
            id @ 11..=26 => Self::ALL[2 + (id as usize - 11) % 8],
            _ => self,
        }
    }

    pub fn on_skin(self, skin: Self) -> Self {
        match self.look() {
            crate::albw_dye::Look::Game(_) => skin.skin(),
            crate::albw_dye::Look::Dye(i) => match skin.skin() {
                Self::Blue => Self::BLUE_DYES[i],
                Self::MailRed => Self::RED_DYES[i],
                _ => self.palette(),
            },
        }
    }

    pub fn name(self) -> &'static str {
        match self.palette() {
            LinkColour::Green => "Green",
            LinkColour::Blue => "Blue",
            LinkColour::Red => "Red",
            LinkColour::Purple => "Purple",
            LinkColour::Gold => "Gold",
            LinkColour::Orange => "Orange",
            LinkColour::Pink => "Pink",
            LinkColour::Teal => "Teal",
            LinkColour::Black => "Shadow",
            LinkColour::White => "White",
            LinkColour::MailRed => "Red mail",
            _ => unreachable!(),
        }
    }

    /// whether it is one of the game's own tunics rather than a dye.
    pub fn from_game(self) -> bool {
        matches!(self.look(), crate::albw_dye::Look::Game(_))
    }

    /// what the game's model is given for it.
    pub fn look(self) -> crate::albw_dye::Look {
        use crate::albw_dye::Look;
        match self.palette() {
            LinkColour::Green => Look::Game(0),
            LinkColour::Blue => Look::Game(1),
            LinkColour::MailRed => Look::Game(2),
            LinkColour::Red => Look::Dye(0),
            LinkColour::Purple => Look::Dye(1),
            LinkColour::Gold => Look::Dye(2),
            LinkColour::Orange => Look::Dye(3),
            LinkColour::Pink => Look::Dye(4),
            LinkColour::Teal => Look::Dye(5),
            LinkColour::Black => Look::Dye(6),
            LinkColour::White => Look::Dye(7),
            _ => unreachable!(),
        }
    }

    /// the number the others are sent.
    pub fn id(self) -> u8 {
        self as u8
    }

    pub fn from_id(id: u8) -> Option<Self> {
        match id {
            11..=18 => Some(Self::BLUE_DYES[id as usize - 11]),
            19..=26 => Some(Self::RED_DYES[id as usize - 19]),
            _ => Self::ALL.get(id as usize).copied(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NametagSize {
    Compact,
    #[default]
    Medium,
    Large,
}

impl NametagSize {
    pub const ALL: [Self; 3] = [Self::Compact, Self::Medium, Self::Large];

    pub fn name(self) -> &'static str {
        match self {
            Self::Compact => "Compact",
            Self::Medium => "Medium",
            Self::Large => "Large",
        }
    }

    pub fn scale(self) -> f32 {
        match self {
            Self::Compact => 0.84,
            Self::Medium => 1.0,
            Self::Large => 1.22,
        }
    }
}

/// How fast the speed-up button runs the game.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SpeedUp {
    Times1_5,
    #[default]
    Times2,
    Times3,
    Times4,
    Unlimited,
}

impl SpeedUp {
    pub const ALL: [Self; 5] = [SpeedUp::Times1_5, SpeedUp::Times2, SpeedUp::Times3, SpeedUp::Times4, SpeedUp::Unlimited];

    /// times the game's own speed, none for as fast as the computer goes.
    pub fn factor(self) -> Option<f32> {
        match self {
            SpeedUp::Times1_5 => Some(1.5),
            SpeedUp::Times2 => Some(2.0),
            SpeedUp::Times3 => Some(3.0),
            SpeedUp::Times4 => Some(4.0),
            SpeedUp::Unlimited => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            SpeedUp::Times1_5 => "1.5x",
            SpeedUp::Times2 => "2x",
            SpeedUp::Times3 => "3x",
            SpeedUp::Times4 => "4x",
            SpeedUp::Unlimited => "Max",
        }
    }
}

/// How the screens are arranged in the window.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Screens {
    #[default]
    Stacked,
    SideBySide,
    TopOnly,
    BottomOnly,
    LargeTop,
    Custom,
}

impl Screens {
    pub const ALL: [Screens; 6] = [
        Screens::Stacked,
        Screens::SideBySide,
        Screens::LargeTop,
        Screens::TopOnly,
        Screens::BottomOnly,
        Screens::Custom,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Screens::Stacked => "Top over bottom",
            Screens::SideBySide => "Screens side by side",
            Screens::TopOnly => "Top screen only",
            Screens::BottomOnly => "Bottom screen only",
            Screens::LargeTop => "Big top screen, small bottom one",
            Screens::Custom => "Custom layout",
        }
    }

    pub fn screens(self) -> ScreenLayout {
        match self {
            Screens::Stacked => ScreenLayout::Stacked,
            Screens::SideBySide => ScreenLayout::SideBySide,
            Screens::TopOnly => ScreenLayout::TopOnly,
            Screens::BottomOnly => ScreenLayout::BottomOnly,
            Screens::LargeTop => ScreenLayout::LargeTop,
            Screens::Custom => CustomLayoutSettings::default().to_screen_layout(),
        }
    }

    /// the one after it, going round.
    pub fn next(self) -> Screens {
        let at = Screens::ALL.iter().position(|&layout| layout == self).unwrap_or(0);
        Screens::ALL[(at + 1) % Screens::ALL.len()]
    }

    /// with one screen showing, the other one alone, else the same.
    pub fn other_screen(self) -> Screens {
        match self {
            Screens::TopOnly => Screens::BottomOnly,
            Screens::BottomOnly => Screens::TopOnly,
            both => both,
        }
    }
}

/// Free placement parameters for each screen when `layout == Screens::Custom`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CustomLayoutSettings {
    pub top_x: f32,
    pub top_y: f32,
    pub top_scale: f32,
    pub top_visible: bool,
    pub bottom_x: f32,
    pub bottom_y: f32,
    pub bottom_scale: f32,
    pub bottom_visible: bool,
}

impl Default for CustomLayoutSettings {
    fn default() -> Self {
        Self::large_top_corner()
    }
}

impl CustomLayoutSettings {
    pub fn stacked() -> Self {
        Self {
            top_x: 0.5,
            top_y: 0.25,
            top_scale: 1.0,
            top_visible: true,
            bottom_x: 0.5,
            bottom_y: 0.75,
            bottom_scale: 1.0,
            bottom_visible: true,
        }
    }

    pub fn side_by_side() -> Self {
        Self {
            top_x: 0.28,
            top_y: 0.5,
            top_scale: 1.15,
            top_visible: true,
            bottom_x: 0.80,
            bottom_y: 0.5,
            bottom_scale: 0.95,
            bottom_visible: true,
        }
    }

    pub fn large_top_corner() -> Self {
        Self {
            top_x: 0.34,
            top_y: 0.5,
            top_scale: 1.35,
            top_visible: true,
            bottom_x: 0.86,
            bottom_y: 0.72,
            bottom_scale: 0.75,
            bottom_visible: true,
        }
    }

    pub fn cinema() -> Self {
        Self {
            top_x: 0.36,
            top_y: 0.50,
            top_scale: 1.45,
            top_visible: true,
            bottom_x: 0.87,
            bottom_y: 0.74,
            bottom_scale: 0.72,
            bottom_visible: true,
        }
    }

    pub fn streamer_dual() -> Self {
        Self {
            top_x: 0.33,
            top_y: 0.50,
            top_scale: 1.30,
            top_visible: true,
            bottom_x: 0.84,
            bottom_y: 0.34,
            bottom_scale: 0.88,
            bottom_visible: true,
        }
    }

    pub fn reset_defaults(&mut self) {
        *self = Self::default();
    }

    pub fn clamp_safe(&mut self) {
        self.top_x = self.top_x.clamp(0.08, 0.92);
        self.top_y = self.top_y.clamp(0.08, 0.92);
        self.bottom_x = self.bottom_x.clamp(0.08, 0.92);
        self.bottom_y = self.bottom_y.clamp(0.08, 0.92);
        self.top_scale = self.top_scale.clamp(0.25, 2.5);
        self.bottom_scale = self.bottom_scale.clamp(0.25, 2.5);
    }

    pub fn to_screen_layout(self) -> ScreenLayout {
        ScreenLayout::Custom {
            top: CustomScreenBox { x: self.top_x, y: self.top_y, scale: self.top_scale, visible: self.top_visible },
            bottom: CustomScreenBox { x: self.bottom_x, y: self.bottom_y, scale: self.bottom_scale, visible: self.bottom_visible },
        }
    }
}

/// How the PS5 DualSense center touchpad maps to the 3DS bottom screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TouchpadMode {
    Off,
    #[default]
    ClickToTouch,
    DirectTouch,
}

impl TouchpadMode {
    pub const ALL: [TouchpadMode; 3] = [TouchpadMode::ClickToTouch, TouchpadMode::DirectTouch, TouchpadMode::Off];

    pub fn name(self) -> &'static str {
        match self {
            TouchpadMode::Off => "Off",
            TouchpadMode::ClickToTouch => "DualSense touchpad (press to touch)",
            TouchpadMode::DirectTouch => "DualSense touchpad (finger touch)",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Orientation {
    #[default]
    North,
    East,
    South,
    West,
}

impl Orientation {
    pub const ALL: [Orientation; 4] = [Orientation::North, Orientation::East, Orientation::South, Orientation::West];

    pub fn name(self) -> &'static str {
        match self {
            Orientation::North => "0 degree",
            Orientation::East => "90 degree",
            Orientation::South => "180 degree",
            Orientation::West => "270 degree",
        }
    }

    pub fn screen_orientation(self) -> ScreenOrientation {
        match self {
            Orientation::North => ScreenOrientation::North,
            Orientation::East => ScreenOrientation::East,
            Orientation::South => ScreenOrientation::South,
            Orientation::West => ScreenOrientation::West,
        }
    }
}

/// how the screens' pixels look scaled up to the window.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Filter {
    #[default]
    Smooth,
    Sharp,
    Pixels,
}

impl Filter {
    pub const ALL: [Filter; 3] = [Filter::Smooth, Filter::Sharp, Filter::Pixels];

    pub fn name(self) -> &'static str {
        match self {
            Filter::Smooth => "Smooth",
            Filter::Sharp => "Sharp",
            Filter::Pixels => "Pixels",
        }
    }

    pub fn screens(self) -> zakuro_gpu::ScreenFilter {
        match self {
            Filter::Smooth => zakuro_gpu::ScreenFilter::Smooth,
            Filter::Sharp => zakuro_gpu::ScreenFilter::Sharp,
            Filter::Pixels => zakuro_gpu::ScreenFilter::Pixels,
        }
    }
}

/// the top screen's shape. a game draws into 400x240 whatever this is, so
/// anything but the console's own only looks right with a widescreen code
/// on, which makes the game draw a wider scene into those pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TopShape {
    #[default]
    Console,
    Wide16x9,
    Wide21x9,
}

impl TopShape {
    pub const ALL: [TopShape; 3] = [TopShape::Console, TopShape::Wide16x9, TopShape::Wide21x9];

    pub fn name(self) -> &'static str {
        match self {
            TopShape::Console => "The console's, 5:3",
            TopShape::Wide16x9 => "16:9",
            TopShape::Wide21x9 => "21:9",
        }
    }

    /// the top screen's width at its height of 240.
    pub fn width(self) -> f32 {
        match self {
            TopShape::Console => 400.0,
            TopShape::Wide16x9 => 240.0 * 16.0 / 9.0,
            TopShape::Wide21x9 => 560.0,
        }
    }
}

/// how the top screen's 3D shows, for games that draw it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Stereo3d {
    /// games draw flat, as with the console's 3D slider down.
    #[default]
    Off,
    Anaglyph,
    SideBySide,
    HalfSideBySide,
    Interlaced,
}

impl Stereo3d {
    pub const ALL: [Stereo3d; 5] = [Stereo3d::Off, Stereo3d::Anaglyph, Stereo3d::SideBySide, Stereo3d::HalfSideBySide, Stereo3d::Interlaced];

    pub fn name(self) -> &'static str {
        match self {
            Stereo3d::Off => "Off",
            Stereo3d::Anaglyph => "Red and cyan glasses",
            Stereo3d::SideBySide => "Side by side",
            Stereo3d::HalfSideBySide => "Side by side, half width",
            Stereo3d::Interlaced => "Alternate rows",
        }
    }

    pub fn mode(self) -> zakuro_gpu::StereoMode {
        match self {
            Stereo3d::Off => zakuro_gpu::StereoMode::Off,
            Stereo3d::Anaglyph => zakuro_gpu::StereoMode::Anaglyph,
            Stereo3d::SideBySide => zakuro_gpu::StereoMode::SideBySide,
            Stereo3d::HalfSideBySide => zakuro_gpu::StereoMode::HalfSideBySide,
            Stereo3d::Interlaced => zakuro_gpu::StereoMode::Interlaced,
        }
    }
}

/// the console's system language, which a title reads from cfg:u and picks
/// its localised text and files by, the codes the console numbers them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Language {
    Japanese,
    #[default]
    English,
    French,
    German,
    Italian,
    Spanish,
    ChineseSimplified,
    Korean,
    Dutch,
    Portuguese,
    Russian,
    ChineseTraditional,
}

impl Language {
    pub const ALL: [Language; 12] = [
        Language::Japanese,
        Language::English,
        Language::French,
        Language::German,
        Language::Italian,
        Language::Spanish,
        Language::ChineseSimplified,
        Language::Korean,
        Language::Dutch,
        Language::Portuguese,
        Language::Russian,
        Language::ChineseTraditional,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Language::Japanese => "Japanese",
            Language::English => "English",
            Language::French => "French",
            Language::German => "German",
            Language::Italian => "Italian",
            Language::Spanish => "Spanish",
            Language::ChineseSimplified => "Chinese (Simplified)",
            Language::Korean => "Korean",
            Language::Dutch => "Dutch",
            Language::Portuguese => "Portuguese",
            Language::Russian => "Russian",
            Language::ChineseTraditional => "Chinese (Traditional)",
        }
    }

    /// the number the console's blocks give the language.
    pub fn code(self) -> u8 {
        match self {
            Language::Japanese => 0,
            Language::English => 1,
            Language::French => 2,
            Language::German => 3,
            Language::Italian => 4,
            Language::Spanish => 5,
            Language::ChineseSimplified => 6,
            Language::Korean => 7,
            Language::Dutch => 8,
            Language::Portuguese => 9,
            Language::Russian => 10,
            Language::ChineseTraditional => 11,
        }
    }
}

/// what the console's cameras see.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum CameraSource {
    /// the computer's camera, on only while a game takes pictures.
    #[default]
    Webcam,
    /// a picture from a file, a QR code's say.
    Picture,
    /// nothing, black.
    Nothing,
}

impl CameraSource {
    pub const ALL: [CameraSource; 3] = [CameraSource::Webcam, CameraSource::Picture, CameraSource::Nothing];

    pub fn name(self) -> &'static str {
        match self {
            CameraSource::Webcam => "The computer's camera",
            CameraSource::Picture => "A picture",
            CameraSource::Nothing => "Nothing",
        }
    }
}

/// what the console's microphone hears.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum MicrophoneSource {
    /// the computer's microphone, open only while a game listens.
    Computer,
    /// nothing, but for the blowing key. the default, as some games listen
    /// all the time, Super Mario 3D Land from its start, and the computer's
    /// microphone would stay open with them.
    #[default]
    Nothing,
}

impl MicrophoneSource {
    pub const ALL: [MicrophoneSource; 2] = [MicrophoneSource::Computer, MicrophoneSource::Nothing];

    pub fn name(self) -> &'static str {
        match self {
            MicrophoneSource::Computer => "The computer's microphone",
            MicrophoneSource::Nothing => "Nothing",
        }
    }
}

/// the keys the console's buttons, circle pad and C-stick are on.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Keys {
    pub a: KeyCode,
    pub b: KeyCode,
    pub x: KeyCode,
    pub y: KeyCode,
    pub l: KeyCode,
    pub r: KeyCode,
    pub start: KeyCode,
    pub select: KeyCode,
    pub up: KeyCode,
    pub down: KeyCode,
    pub left: KeyCode,
    pub right: KeyCode,
    pub circle_up: KeyCode,
    pub circle_down: KeyCode,
    pub circle_left: KeyCode,
    pub circle_right: KeyCode,
    pub zl: KeyCode,
    pub zr: KeyCode,
    pub c_up: KeyCode,
    pub c_down: KeyCode,
    pub c_left: KeyCode,
    pub c_right: KeyCode,
}

impl Default for Keys {
    fn default() -> Self {
        Keys {
            a: KeyCode::KeyX,
            b: KeyCode::KeyZ,
            x: KeyCode::KeyS,
            y: KeyCode::KeyA,
            l: KeyCode::KeyQ,
            r: KeyCode::KeyW,
            start: KeyCode::Enter,
            select: KeyCode::Backspace,
            up: KeyCode::ArrowUp,
            down: KeyCode::ArrowDown,
            left: KeyCode::ArrowLeft,
            right: KeyCode::ArrowRight,
            circle_up: KeyCode::KeyI,
            circle_down: KeyCode::KeyK,
            circle_left: KeyCode::KeyJ,
            circle_right: KeyCode::KeyL,
            zl: KeyCode::Digit1,
            zr: KeyCode::Digit2,
            c_up: KeyCode::KeyT,
            c_down: KeyCode::KeyG,
            c_left: KeyCode::KeyF,
            c_right: KeyCode::KeyH,
        }
    }
}

impl Keys {
    /// whether a console button is on key.
    pub fn binds(&self, key: KeyCode) -> bool {
        self.clone().all_mut().into_iter().any(|(_, bound)| *bound == key)
    }

    /// every binding with the name it goes by, to show and change them.
    pub fn all_mut(&mut self) -> [(&'static str, &mut KeyCode); 22] {
        [
            ("A", &mut self.a),
            ("B", &mut self.b),
            ("X", &mut self.x),
            ("Y", &mut self.y),
            ("L", &mut self.l),
            ("R", &mut self.r),
            ("Start", &mut self.start),
            ("Select", &mut self.select),
            ("D-pad up", &mut self.up),
            ("D-pad down", &mut self.down),
            ("D-pad left", &mut self.left),
            ("D-pad right", &mut self.right),
            ("Circle pad up", &mut self.circle_up),
            ("Circle pad down", &mut self.circle_down),
            ("Circle pad left", &mut self.circle_left),
            ("Circle pad right", &mut self.circle_right),
            ("ZL", &mut self.zl),
            ("ZR", &mut self.zr),
            ("C-stick up", &mut self.c_up),
            ("C-stick down", &mut self.c_down),
            ("C-stick left", &mut self.c_left),
            ("C-stick right", &mut self.c_right),
        ]
    }
}

/// the controller buttons the console's buttons are on, the face buttons
/// where the 3DS has them rather than by their letters. the circle pad is
/// the left stick and the C-stick the right one.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PadButtons {
    pub a: Button,
    pub b: Button,
    pub x: Button,
    pub y: Button,
    pub l: Button,
    pub r: Button,
    pub start: Button,
    pub select: Button,
    pub up: Button,
    pub down: Button,
    pub left: Button,
    pub right: Button,
    pub zl: Button,
    pub zr: Button,
}

impl Default for PadButtons {
    fn default() -> Self {
        PadButtons {
            a: Button::East,
            b: Button::South,
            x: Button::North,
            y: Button::West,
            l: Button::LeftTrigger,
            r: Button::RightTrigger,
            start: Button::Start,
            select: Button::Select,
            up: Button::DPadUp,
            down: Button::DPadDown,
            left: Button::DPadLeft,
            right: Button::DPadRight,
            zl: Button::LeftTrigger2,
            zr: Button::RightTrigger2,
        }
    }
}

impl PadButtons {
    /// every binding with the name it goes by, to show and change them.
    pub fn all_mut(&mut self) -> [(&'static str, &mut Button); 14] {
        [
            ("A", &mut self.a),
            ("B", &mut self.b),
            ("X", &mut self.x),
            ("Y", &mut self.y),
            ("L", &mut self.l),
            ("R", &mut self.r),
            ("Start", &mut self.start),
            ("Select", &mut self.select),
            ("D-pad up", &mut self.up),
            ("D-pad down", &mut self.down),
            ("D-pad left", &mut self.left),
            ("D-pad right", &mut self.right),
            ("ZL", &mut self.zl),
            ("ZR", &mut self.zr),
        ]
    }

    /// each of the console's buttons and the controller button it is on.
    pub fn map(&self) -> [(PadState, Button); 14] {
        [
            (PadState::A, self.a),
            (PadState::B, self.b),
            (PadState::X, self.x),
            (PadState::Y, self.y),
            (PadState::L, self.l),
            (PadState::R, self.r),
            (PadState::START, self.start),
            (PadState::SELECT, self.select),
            (PadState::UP, self.up),
            (PadState::DOWN, self.down),
            (PadState::LEFT, self.left),
            (PadState::RIGHT, self.right),
            (PadState::ZL, self.zl),
            (PadState::ZR, self.zr),
        ]
    }
}

/// what a game has of its own, over the general settings. each one left
/// out follows them.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GameSettings {
    pub hardware_rasterizer: Option<bool>,
    pub resolution: Option<u32>,
    pub texture_packs: Option<bool>,
    pub frame_interpolation: Option<bool>,
    pub scale: Option<u32>,
    #[serde(deserialize_with = "or_default")]
    pub layout: Option<Screens>,
    pub custom_layout: Option<CustomLayoutSettings>,
    #[serde(deserialize_with = "or_default")]
    pub orientation: Option<Orientation>,
    #[serde(deserialize_with = "or_default")]
    pub filter: Option<Filter>,
    pub integer_scale: Option<bool>,
    #[serde(deserialize_with = "or_default")]
    pub top_shape: Option<TopShape>,
    #[serde(deserialize_with = "or_default")]
    pub stereo: Option<Stereo3d>,
    pub depth_3d: Option<u32>,
    #[serde(deserialize_with = "or_default")]
    pub language: Option<Language>,
    pub recompiled: Option<bool>,
    #[serde(deserialize_with = "or_default")]
    pub target_fps: Option<FpsTarget>,
    pub vsync: Option<bool>,
    pub allow_background_input: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// the folder the library lists games from.
    pub games: Option<PathBuf>,
    /// the console's system language, which titles pick their localised
    /// text and files by.
    #[serde(deserialize_with = "or_default")]
    pub language: Language,
    #[serde(deserialize_with = "or_default")]
    pub renderer: Renderer,
    /// draw the 3D on the GPU rather than in software.
    pub hardware_rasterizer: bool,
    /// how many times the console's resolution the GPU draws the 3D at.
    pub resolution: u32,
    /// draw the texture packs put in games' mods folders.
    pub texture_packs: bool,
    /// draw a picture in between each two of a game at 30 frames a second.
    pub frame_interpolation: bool,
    /// run a game's recompiled code when it has some, rather than
    /// interpreting everything.
    pub recompiled: bool,
    /// window size, times the console's.
    pub scale: u32,
    #[serde(deserialize_with = "or_default")]
    pub layout: Screens,
    pub custom_layout: CustomLayoutSettings,
    #[serde(deserialize_with = "or_default")]
    pub orientation: Orientation,
    /// how the screens' pixels look scaled up.
    #[serde(deserialize_with = "or_default")]
    pub filter: Filter,
    /// scale the screens by whole numbers only, leaving a border.
    pub integer_scale: bool,
    /// how wide the top screen shows.
    #[serde(deserialize_with = "or_default")]
    pub top_shape: TopShape,
    /// how the 3D shows.
    #[serde(deserialize_with = "or_default")]
    pub stereo: Stereo3d,
    /// how deep games draw the 3D, the console's slider, 0 to 100.
    pub depth_3d: u32,
    /// each eye gets the other's picture.
    pub swap_eyes: bool,
    /// 0 to 1.
    pub volume: f32,
    pub mute: bool,
    pub show_fps: bool,
    #[serde(default)]
    pub quick_enhancements_open: bool,
    #[serde(default, deserialize_with = "or_default")]
    pub target_fps: FpsTarget,
    #[serde(default = "default_true")]
    pub vsync: bool,
    #[serde(default)]
    pub allow_background_input: bool,
    /// a picture behind the library.
    pub background: Option<PathBuf>,
    /// how much of it shows, 0 to 1.
    pub background_opacity: f32,
    pub keys: Keys,
    pub pad: PadButtons,
    #[serde(deserialize_with = "or_default")]
    pub touchpad_mode: TouchpadMode,
    /// in press to touch, a mark on the bottom screen where the finger aims.
    #[serde(default = "default_true")]
    pub touchpad_marker: bool,
    /// how fast the speed-up button runs the game.
    #[serde(deserialize_with = "or_default")]
    pub speed_up: SpeedUp,
    /// the speed-up button turns the speed up on and off, rather than
    /// speeding the game up while it is held.
    pub speed_up_toggles: bool,
    /// the key and the controller button that speed the game up, when no
    /// button of the console's is on them.
    pub speed_up_key: KeyCode,
    pub speed_up_button: Button,
    /// the enhancements turned on, by name, for each game by its title id.
    pub enhancements: std::collections::BTreeMap<String, Vec<String>>,
    /// what each game has of its own, by its title id.
    pub per_game: std::collections::BTreeMap<String, GameSettings>,
    /// each game's texture packs by its title id, in the order they win,
    /// and whether each draws.
    pub texture_pack_choices: std::collections::BTreeMap<String, Vec<crate::packs::PackChoice>>,
    /// what the console's cameras see, and the picture when it is one.
    #[serde(deserialize_with = "or_default")]
    pub camera: CameraSource,
    pub camera_picture: Option<PathBuf>,
    /// what the console's microphone hears.
    #[serde(deserialize_with = "or_default")]
    pub microphone: MicrophoneSource,
    /// the name the player goes by in rooms, the console's own too.
    pub nickname: String,
    /// the tunic the player's Link wears in co-op, and optionally in solo.
    #[serde(deserialize_with = "or_default")]
    pub link_colour: LinkColour,
    #[serde(default = "default_true")]
    pub solo_tunic: bool,
    #[serde(default = "default_true")]
    pub auto_updates: bool,
    #[serde(default, deserialize_with = "or_default")]
    pub ui_language: crate::i18n::UiLanguage,
    #[serde(default)]
    pub auto_join_boss: bool,
    #[serde(default = "default_true")]
    pub show_nametags: bool,
    #[serde(default, deserialize_with = "or_default")]
    pub nametag_size: NametagSize,
    #[serde(default = "default_true")]
    pub show_offscreen_pointers: bool,
    #[serde(default = "default_true")]
    pub bomb_friendly_fire: bool,
    /// the number that tells this console apart over local wireless, made
    /// once.
    pub console_id: u64,
    /// the room last joined, and the one opened, its name and port.
    pub room_address: String,
    pub room_name: String,
    pub room_port: u16,
    #[serde(default)]
    pub last_adventure_id: Option<String>,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            games: None,
            language: Language::English,
            renderer: Renderer::Vulkan,
            hardware_rasterizer: true,
            resolution: 3,
            texture_packs: true,
            frame_interpolation: false,
            recompiled: true,
            scale: 2,
            layout: Screens::Stacked,
            custom_layout: CustomLayoutSettings::default(),
            orientation: Orientation::North,
            filter: Filter::Smooth,
            integer_scale: false,
            top_shape: TopShape::Console,
            stereo: Stereo3d::Off,
            depth_3d: 50,
            swap_eyes: false,
            volume: 1.0,
            mute: false,
            show_fps: false,
            quick_enhancements_open: false,
            target_fps: FpsTarget::Native60,
            vsync: true,
            allow_background_input: false,
            background: None,
            background_opacity: 0.35,
            keys: Keys::default(),
            pad: PadButtons::default(),
            touchpad_mode: TouchpadMode::default(),
            touchpad_marker: true,
            speed_up: SpeedUp::default(),
            speed_up_toggles: false,
            speed_up_key: KeyCode::Tab,
            speed_up_button: Button::RightThumb,
            enhancements: std::collections::BTreeMap::new(),
            per_game: std::collections::BTreeMap::new(),
            texture_pack_choices: std::collections::BTreeMap::new(),
            camera: CameraSource::Webcam,
            camera_picture: None,
            microphone: MicrophoneSource::Nothing,
            nickname: String::new(),
            link_colour: LinkColour::Green,
            solo_tunic: true,
            auto_updates: true,
            ui_language: crate::i18n::UiLanguage::Auto,
            auto_join_boss: false,
            show_nametags: true,
            nametag_size: NametagSize::Medium,
            show_offscreen_pointers: true,
            bomb_friendly_fire: true,
            console_id: 0,
            room_address: String::new(),
            room_name: String::new(),
            room_port: zakuro_core::room::DEFAULT_PORT,
            last_adventure_id: None,
        }
    }
}

fn default_true() -> bool {
    true
}

/// a setting's value, or its default when the file holds one this build
/// does not know, a newer Zakuro's say, so that one value does not lose all
/// the others.
fn or_default<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de> + Default,
{
    let value = toml::Value::deserialize(deserializer)?;
    Ok(T::deserialize(value).unwrap_or_default())
}

impl GameSettings {
    /// the settings with these over them.
    fn over(&self, settings: &mut Settings) {
        settings.hardware_rasterizer = self.hardware_rasterizer.unwrap_or(settings.hardware_rasterizer);
        settings.resolution = self.resolution.unwrap_or(settings.resolution);
        settings.texture_packs = self.texture_packs.unwrap_or(settings.texture_packs);
        settings.frame_interpolation = self.frame_interpolation.unwrap_or(settings.frame_interpolation);
        settings.scale = self.scale.unwrap_or(settings.scale);
        settings.layout = self.layout.unwrap_or(settings.layout);
        settings.custom_layout = self.custom_layout.unwrap_or(settings.custom_layout);
        settings.orientation = self.orientation.unwrap_or(settings.orientation);
        settings.filter = self.filter.unwrap_or(settings.filter);
        settings.integer_scale = self.integer_scale.unwrap_or(settings.integer_scale);
        settings.top_shape = self.top_shape.unwrap_or(settings.top_shape);
        settings.stereo = self.stereo.unwrap_or(settings.stereo);
        settings.depth_3d = self.depth_3d.unwrap_or(settings.depth_3d);
        settings.language = self.language.unwrap_or(settings.language);
        settings.recompiled = self.recompiled.unwrap_or(settings.recompiled);
        settings.target_fps = self.target_fps.unwrap_or(settings.target_fps);
        settings.vsync = self.vsync.unwrap_or(settings.vsync);
        settings.allow_background_input = self.allow_background_input.unwrap_or(settings.allow_background_input);
    }

    /// takes what changed from before to after in a game's settings: what
    /// this game has its own value of becomes its own, the rest goes to the
    /// general settings.
    fn take(&mut self, before: &Settings, after: &Settings, general: &mut Settings) {
        macro_rules! each {
            ($($field:ident),*) => {$(
                if after.$field != before.$field {
                    match self.$field.as_mut() {
                        Some(own) => *own = after.$field.clone(),
                        None => general.$field = after.$field.clone(),
                    }
                }
            )*};
        }
        overridable!(each);
    }
}

/// hands every setting a game can have its own value of to the macro given.
macro_rules! overridable {
    ($then:ident) => {
        $then!(
            hardware_rasterizer,
            resolution,
            texture_packs,
            frame_interpolation,
            scale,
            layout,
            custom_layout,
            orientation,
            filter,
            integer_scale,
            top_shape,
            stereo,
            depth_3d,
            language,
            recompiled,
            target_fps,
            vsync,
            allow_background_input
        )
    };
}
use overridable;

/// what a game goes by in the settings file, its title id.
pub fn game_key(program_id: u64) -> String {
    format!("{program_id:016X}")
}

impl Settings {
    /// the settings a game plays with, or the general ones without a game.
    pub fn for_game(&self, program_id: Option<u64>) -> Settings {
        let mut settings = self.clone();
        if let Some(own) = program_id.and_then(|id| self.per_game.get(&game_key(id))) {
            own.over(&mut settings);
        }
        settings
    }

    /// puts the edits made to a game's settings, before to after, where they
    /// belong: the game's own values where it has some, the general settings
    /// for everything else.
    pub fn take_game_edit(&mut self, program_id: u64, before: &Settings, after: &Settings) {
        let key = game_key(program_id);
        // what a game cannot have its own value of is taken as it is, what it
        // can stays general until the edit says otherwise
        let mut out = Settings { per_game: self.per_game.clone(), ..after.clone() };
        macro_rules! general {
            ($($field:ident),*) => {$( out.$field = self.$field.clone(); )*};
        }
        overridable!(general);
        match self.per_game.get(&key).cloned() {
            Some(mut own) => {
                own.take(before, after, &mut out);
                out.per_game.insert(key, own);
            }
            None => GameSettings::default().take(before, after, &mut out),
        }
        *self = out;
    }

    /// Resolved GPU layout including custom screen coordinates when selected.
    pub fn screen_layout(&self) -> ScreenLayout {
        match self.layout {
            Screens::Custom => self.custom_layout.to_screen_layout(),
            other => other.screens(),
        }
    }

    /// whether a game has anything of its own.
    pub fn has_own(&self, program_id: u64) -> bool {
        self.per_game.contains_key(&game_key(program_id))
    }

    /// where the console's 3D slider is, down while the 3D is off, so games
    /// do not draw a picture nobody sees.
    pub fn slider_3d(&self) -> f32 {
        if self.stereo == Stereo3d::Off {
            0.0
        } else {
            self.depth_3d.min(100) as f32 / 100.0
        }
    }

    /// the 3D the presenter shows.
    pub fn stereo(&self) -> zakuro_gpu::Stereo {
        zakuro_gpu::Stereo { mode: self.stereo.mode(), swap: self.swap_eyes }
    }

    pub fn to_toml(&self) -> Result<String, String> {
        toml::to_string_pretty(self).map_err(|error| error.to_string())
    }

    pub fn from_toml(text: &str) -> Result<Self, String> {
        toml::from_str(text).map_err(|error| error.to_string())
    }

    /// the saved settings, or the defaults when there are none.
    pub fn load() -> Settings {
        let Some(path) = path() else { return Settings::default() };
        match std::fs::read_to_string(&path) {
            Ok(text) => Self::from_toml(&text).unwrap_or_else(|error| {
                // kept aside, the next save would write over it
                let aside = path.with_extension("toml.bad");
                let _ = std::fs::copy(&path, &aside);
                log::warn!("could not read {}, {error}, using the defaults, it is kept as {}", path.display(), aside.display());
                Settings::default()
            }),
            Err(_) => Settings::default(),
        }
    }

    pub fn save(&self) {
        let Some(path) = path() else { return };
        let written = self.to_toml().and_then(|text| write(&path, &text).map_err(|error| error.to_string()));
        if let Err(error) = written {
            log::warn!("could not save the settings to {}, {error}", path.display());
        }
    }
}

fn write(path: &Path, text: &str) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(path, text)
}

/// The folder next to ALBW a portable run keeps everything in.
fn portable_root() -> Option<PathBuf> {
    let candidates = [std::env::current_exe().ok().and_then(|exe| exe.parent().map(Path::to_path_buf)), std::env::current_dir().ok()];
    candidates.into_iter().flatten().find(|dir| dir.join("user").is_dir() || dir.join("overrides").is_dir())
}

/// Which ALBW open at once this one is: the first keeps the player's own
/// folder, each other one at the same time a player folder of its own.
static PLAYER: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
/// The lock that keeps the folder this run took, let go of at exit.
static HELD: std::sync::OnceLock<std::fs::File> = std::sync::OnceLock::new();
/// The most ALBW open at once that each get a folder of their own.
const PLAYERS: u32 = 8;

pub fn player() -> u32 {
    PLAYER.get().copied().unwrap_or(1)
}

/// Where player's data is kept apart from the others': the folder itself
/// for the first, `players/<n>` in it for the others.
pub fn player_folder(base: PathBuf, player: u32) -> PathBuf {
    if player <= 1 {
        base
    } else {
        base.join("players").join(player.to_string())
    }
}

/// Portable `./user` directory when running from the project/release folder,
/// the one of this run's player.
pub fn portable_user_dir() -> Option<PathBuf> {
    portable_user_dir_of(player())
}

pub fn portable_user_dir_of(player: u32) -> Option<PathBuf> {
    portable_root().map(|root| player_folder(root, player).join("user"))
}

/// Takes the first folder no other ALBW open right now has: the player's
/// own, or the next player's. Says which player this run is.
pub fn claim_player() -> u32 {
    let claimed = (1..=PLAYERS)
        .find_map(|player| {
            let user = portable_user_dir_of(player).or_else(|| path_of(player).and_then(|path| path.parent().map(Path::to_path_buf)))?;
            std::fs::create_dir_all(&user).ok()?;
            let file = std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(user.join("fresc.lock")).ok()?;
            file.try_lock().ok()?;
            let _ = HELD.set(file);
            Some(player)
        })
        .unwrap_or(1);
    let _ = PLAYER.set(claimed);
    claimed
}

/// the system's place for a program's settings.
fn path() -> Option<PathBuf> {
    path_of(player())
}

/// where a player's settings are kept.
pub fn path_of(player: u32) -> Option<PathBuf> {
    if let Some(user_dir) = portable_user_dir_of(player) {
        return Some(user_dir.join("settings.toml"));
    }
    let var = |name: &str| std::env::var_os(name).filter(|value| !value.is_empty()).map(PathBuf::from);
    let dir = if cfg!(windows) {
        var("APPDATA")
    } else if cfg!(target_os = "macos") {
        var("HOME").map(|home| home.join("Library/Application Support"))
    } else {
        var("XDG_CONFIG_HOME").or_else(|| var("HOME").map(|home| home.join(".config")))
    };
    dir.map(|dir| player_folder(dir.join("fresc"), player).join("settings.toml"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn outfits_preserve_old_ids_and_roundtrip_all_skins() {
        for (i, colour) in LinkColour::ALL.into_iter().enumerate() {
            assert_eq!(colour.id() as usize, i);
        }
        assert_eq!(serde_json::to_string(&LinkColour::Purple).unwrap(), r#""purple""#);
        for id in 0..27 {
            let outfit = LinkColour::from_id(id).unwrap();
            assert_eq!(outfit.id(), id);
            assert_eq!(outfit.palette().on_skin(outfit.skin()), outfit);
            let name = serde_json::to_string(&outfit).unwrap();
            assert_eq!(serde_json::from_str::<LinkColour>(&name).unwrap(), outfit);
        }
        assert_eq!(LinkColour::from_id(27), None);
        assert_eq!(LinkColour::from_id(255), None);
    }

    #[test]
    fn settings_come_back_as_they_were_saved() {
        let mut settings =
            Settings { games: Some("/games".into()), show_fps: true, layout: Screens::TopOnly, language: Language::German, ..Settings::default() };
        settings.keys.a = KeyCode::KeyK;
        settings.pad.a = Button::South;
        let text = toml::to_string_pretty(&settings).unwrap();
        assert_eq!(toml::from_str::<Settings>(&text).unwrap(), settings);
    }

    #[test]
    fn a_value_this_build_does_not_know_keeps_the_others() {
        let settings: Settings = toml::from_str("show_fps = true\nlayout = \"three_screens\"\nfilter = \"crt\"\n").unwrap();
        assert!(settings.show_fps);
        assert_eq!(settings.layout, Screens::default());
        assert_eq!(settings.filter, Filter::default());
    }

    /// a change made while a game plays lands in its own value when it has
    /// one, in the general settings otherwise, and no other game's own
    /// value moves.
    #[test]
    fn edits_while_playing_go_where_they_hold() {
        let id = 0x0004_0000_000E_C400;
        let mut settings = Settings { target_fps: FpsTarget::Native60, vsync: true, nickname: "a".into(), ..Settings::default() };
        settings.per_game.insert(game_key(id), GameSettings { target_fps: Some(FpsTarget::Hz120), ..GameSettings::default() });
        let before = settings.for_game(Some(id));
        assert_eq!(before.target_fps, FpsTarget::Hz120);
        let mut after = before.clone();
        after.target_fps = FpsTarget::Native60;
        after.vsync = false;
        after.nickname = "b".into();
        settings.take_game_edit(id, &before, &after);
        assert_eq!(settings.per_game[&game_key(id)].target_fps, Some(FpsTarget::Native60), "the game's own");
        assert_eq!(settings.for_game(Some(id)).target_fps, FpsTarget::Native60, "what it plays with now");
        assert!(!settings.vsync, "one it has no value of, for every game");
        assert_eq!(settings.nickname, "b");
        assert_eq!(settings.target_fps, FpsTarget::Native60, "the general one untouched");
        let unchanged = settings.clone();
        settings.take_game_edit(id, &settings.for_game(Some(id)), &unchanged.for_game(Some(id)));
        assert_eq!(settings, unchanged, "nothing changed, nothing moves");
    }

    #[test]
    fn missing_fields_take_their_defaults() {
        let settings: Settings = toml::from_str("show_fps = true\n[keys]\na = \"KeyK\"\n").unwrap();
        assert!(settings.show_fps);
        assert_eq!(settings.keys.a, KeyCode::KeyK);
        assert_eq!(settings.keys.b, Keys::default().b);
        assert_eq!(settings.scale, 2);
        assert_eq!(settings.layout, Screens::Stacked);
    }

    /// a game plays with what it has of its own, and with the general
    /// settings in everything else, and no other game is touched.
    #[test]
    fn a_game_has_its_own_settings_over_the_general_ones() {
        let mut settings = Settings { resolution: 2, layout: Screens::SideBySide, ..Settings::default() };
        settings.per_game.insert(
            game_key(0x0004_0000_0012_3400),
            GameSettings { orientation: Some(Orientation::East), resolution: Some(5), recompiled: Some(false), ..GameSettings::default() },
        );
        let game = settings.for_game(Some(0x0004_0000_0012_3400));
        assert_eq!(game.orientation, Orientation::East);
        assert_eq!(game.resolution, 5);
        assert!(!game.recompiled);
        assert_eq!(game.layout, Screens::SideBySide);
        for other in [Some(0x0004_0000_0012_3500), None] {
            let general = settings.for_game(other);
            assert_eq!(general, settings);
        }
        assert!(settings.has_own(0x0004_0000_0012_3400));
        assert!(!settings.has_own(0x0004_0000_0012_3500));
    }

    #[test]
    fn a_games_settings_come_back_as_they_were_saved() {
        let mut settings = Settings::default();
        settings.per_game.insert(
            game_key(0x0004_0000_0012_3400),
            GameSettings { orientation: Some(Orientation::West), language: Some(Language::Japanese), texture_packs: Some(false), ..GameSettings::default() },
        );
        let text = toml::to_string_pretty(&settings).unwrap();
        let own = text.split("[per_game.").nth(1).unwrap();
        assert!(!own.contains("resolution"), "only what it has of its own is written for a game");
        assert_eq!(toml::from_str::<Settings>(&text).unwrap(), settings);
    }

    /// a value of a newer Zakuro leaves the game following the general
    /// setting, and takes nothing else with it.
    #[test]
    fn a_value_this_build_does_not_know_follows_the_general_setting() {
        let text = "[per_game.0004000000123400]\nlayout = \"three_screens\"\nresolution = 4\n";
        let settings: Settings = toml::from_str(text).unwrap();
        let own = &settings.per_game[&game_key(0x0004_0000_0012_3400)];
        assert_eq!(own.layout, None);
        assert_eq!(own.resolution, Some(4));
    }

    #[test]
    fn layouts_go_round() {
        let mut layout = Screens::Stacked;
        for _ in 0..Screens::ALL.len() {
            layout = layout.next();
        }
        assert_eq!(layout, Screens::Stacked);
    }

    #[test]
    fn custom_layout_and_touchpad_roundtrip() {
        let mut settings = Settings::default();
        settings.layout = Screens::Custom;
        settings.touchpad_mode = TouchpadMode::DirectTouch;
        settings.custom_layout = CustomLayoutSettings::side_by_side();
        let text = toml::to_string_pretty(&settings).unwrap();
        let loaded: Settings = toml::from_str(&text).unwrap();
        assert_eq!(loaded.layout, Screens::Custom);
        assert_eq!(loaded.touchpad_mode, TouchpadMode::DirectTouch);
        assert_eq!(loaded.custom_layout, CustomLayoutSettings::side_by_side());
        assert!(matches!(loaded.screen_layout(), ScreenLayout::Custom { .. }));
    }

    #[test]
    fn cinema_and_streamer_dual_presets_work() {
        let cinema = CustomLayoutSettings::cinema();
        assert_eq!(cinema.top_x, 0.36);
        assert_eq!(cinema.top_y, 0.50);
        assert_eq!(cinema.top_scale, 1.45);
        assert_eq!(cinema.bottom_x, 0.87);
        assert_eq!(cinema.bottom_y, 0.74);
        assert_eq!(cinema.bottom_scale, 0.72);
        assert!(cinema.top_visible && cinema.bottom_visible);
        assert!(matches!(cinema.to_screen_layout(), ScreenLayout::Custom { .. }));

        let streamer = CustomLayoutSettings::streamer_dual();
        assert_eq!(streamer.top_x, 0.33);
        assert_eq!(streamer.top_y, 0.50);
        assert_eq!(streamer.top_scale, 1.30);
        assert_eq!(streamer.bottom_x, 0.84);
        assert_eq!(streamer.bottom_y, 0.34);
        assert_eq!(streamer.bottom_scale, 0.88);
        assert!(streamer.top_visible && streamer.bottom_visible);
        assert!(matches!(streamer.to_screen_layout(), ScreenLayout::Custom { .. }));
    }

    #[test]
    fn settings_toml_roundtrip_and_legacy_defaults() {
        let legacy = "show_fps = true\nscale = 3\n";
        let parsed = Settings::from_toml(legacy).unwrap();
        assert!(parsed.show_fps);
        assert_eq!(parsed.scale, 3);
        assert!(!parsed.quick_enhancements_open);

        let mut custom = Settings::default();
        assert!(parsed.solo_tunic);
        assert!(parsed.show_nametags);
        assert_eq!(parsed.nametag_size, NametagSize::Medium);
        assert!(parsed.show_offscreen_pointers);
        assert!(parsed.bomb_friendly_fire);
        custom.quick_enhancements_open = true;
        custom.solo_tunic = false;
        custom.show_nametags = false;
        custom.nametag_size = NametagSize::Large;
        custom.show_offscreen_pointers = false;
        custom.bomb_friendly_fire = false;
        custom.custom_layout = CustomLayoutSettings::cinema();
        let text = custom.to_toml().unwrap();
        let loaded = Settings::from_toml(&text).unwrap();
        assert_eq!(loaded, custom);
        assert!(Settings::from_toml("not = [valid toml").is_err());
    }

    #[test]
    fn fps_target_and_custom_clamping_work() {
        assert_eq!(FpsTarget::Hz120.label(), "120 FPS");
        for (old, now) in [("native60", FpsTarget::Native60), ("hz90", FpsTarget::Native60), ("unlocked", FpsTarget::Native60), ("hz120", FpsTarget::Hz120)] {
            let parsed = Settings::from_toml(&format!("target_fps = \"{old}\"\n")).unwrap();
            assert_eq!(parsed.target_fps, now, "{old} no longer speeds the game up");
        }
        let speed = Settings::from_toml("speed_up = \"times3\"\nspeed_up_toggles = true\nspeed_up_key = \"KeyG\"\nspeed_up_button = \"LeftThumb\"\n").unwrap();
        assert_eq!((speed.speed_up, speed.speed_up_toggles, speed.speed_up_key, speed.speed_up_button), (SpeedUp::Times3, true, KeyCode::KeyG, Button::LeftThumb));
        assert_eq!(Settings::default().speed_up.factor(), Some(2.0));
        assert_eq!(SpeedUp::Unlimited.factor(), None);

        let mut custom = CustomLayoutSettings {
            top_x: 0.01,
            top_y: 0.99,
            top_scale: 0.1,
            top_visible: true,
            bottom_x: 0.99,
            bottom_y: 0.01,
            bottom_scale: 5.0,
            bottom_visible: true,
        };
        custom.clamp_safe();
        assert_eq!(custom.top_x, 0.08);
        assert_eq!(custom.top_y, 0.92);
        assert_eq!(custom.top_scale, 0.25);
        assert_eq!(custom.bottom_x, 0.92);
        assert_eq!(custom.bottom_y, 0.08);
        assert_eq!(custom.bottom_scale, 2.5);

        let mut s = Settings::default();
        assert_eq!(s.target_fps, FpsTarget::Native60);
        assert!(s.vsync);
        assert!(!s.allow_background_input);

        s.target_fps = FpsTarget::Hz120;
        s.vsync = false;
        let serialized = s.to_toml().unwrap();
        let loaded = Settings::from_toml(&serialized).unwrap();
        assert_eq!(loaded.target_fps, FpsTarget::Hz120);
        assert!(!loaded.vsync);
    }
}
