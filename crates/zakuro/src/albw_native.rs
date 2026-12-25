//! A Link Between Worlds (EUR, 00040000000EC400 v1.0) read from the game's
//! memory, and the quality of life tools that change it: auto-heal, move
//! speed, and anchors Link can warp back to from anywhere, through the
//! game's own scene change.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use zakuro_core::memory::Memory;

#[allow(dead_code)]
pub const TITLE_ID: u64 = 0x0004_0000_000E_C400;

pub const HEAP_MIN: u32 = 0x0800_0000;
pub const HEAP_MAX: u32 = 0x1F00_0000;

pub const PTR_GAME_MGR: u32 = 0x0070_9DF8;
pub const PTR_EVENT_MGR: u32 = 0x0070_B728;
pub const PTR_PLAYER_SINGLETON: u32 = 0x0070_FB60;
/// the task manager: its vtable and a zero at +0x25 while the main game
/// runs, not the title demo or file select, which own a Player too.
pub const PTR_TASK_MGR: u32 = 0x0071_2468;
pub const TASK_MGR_VTABLE: u32 = 0x006E_F5D8;
pub const OFF_TASK_MODE: u32 = 0x25;

pub const OFF_GAME_COURSE: u32 = 0x18;
pub const OFF_GAME_STAGE: u32 = 0x1C;
pub const OFF_GAME_ENTRANCE: u32 = 0x20;
/// the scene asked for next, -1 while none is, through a door's fade too.
pub const OFF_GAME_SCENE_REQUEST: u32 = 0x48;
/// non-zero while an event drives Link: a scene change, a door, a cutscene.
pub const OFF_EVENT_RUNNING: u32 = 0x44;

pub const OFF_PLAYER_FROM_SINGLETON: u32 = 0x10;
pub const OFF_ACTOR_POS_X: u32 = 0x3D0;
pub const OFF_ACTOR_POS_Y: u32 = 0x3D4;
pub const OFF_ACTOR_POS_Z: u32 = 0x3D8;
pub const OFF_ACTOR_YAW: u32 = 0x3E8;
pub const OFF_PLAYER_RUPEES: u32 = 0x4FC;
pub const OFF_PLAYER_MAIAMAI: u32 = 0x508;
pub const OFF_PLAYER_HEALTH: u32 = 0x598;
pub const OFF_PLAYER_MAX_HEALTH: u32 = 0x599;
/// Link's action, whose +0x42 is 0 standing and 1 walking.
pub const OFF_PLAYER_ACTION: u32 = 0x614;
pub const OFF_ACTION_STATE: u32 = 0x42;

pub const SCRATCH_HEARTBEAT: u32 = 0x007A_FD00;
pub const SCRATCH_PLAYER_PTR: u32 = 0x007A_FD04;
/// the version of the native hook, which warps between areas from 2 on.
pub const SCRATCH_HOOK_VERSION: u32 = 0x007A_FD1C;
pub const SCRATCH_WARP_REQUEST: u32 = 0x007A_FD20;
pub const SCRATCH_WARP_DONE: u32 = 0x007A_FD24;
pub const SCRATCH_WARP_RESULT: u32 = 0x007A_FD28;
pub const SCRATCH_WARP_SCENE: u32 = 0x007A_FD2C;
pub const HOOK_WARPS: u32 = 3;

pub const MAX_RUPEES: u16 = 9999;
pub const MAX_MAIAMAI: u8 = 100;
pub const ANCHOR_SLOTS: usize = 4;

/// frames a warp waits for the game to take it, then for Link to land.
const WARP_PATIENCE: u32 = 60 * 6;
const LANDING_PATIENCE: u32 = 60 * 12;
/// frames without Player_calc that tell the old scene went.
const LOADING_STILL: u32 = 3;
/// frames Link stands in the new scene before he is placed, his entrance
/// done.
const SETTLE_FRAMES: u32 = 8;

pub const fn is_heap_ptr(ptr: u32) -> bool {
    ptr >= HEAP_MIN && ptr < HEAP_MAX
}

pub const fn is_valid_max_health(max_health: u8) -> bool {
    max_health >= 12 && max_health <= 80 && max_health % 4 == 0
}

pub fn yaw_bin_to_degrees(yaw_bin: u32) -> f32 {
    (yaw_bin as f64 * 360.0 / 4_294_967_296.0) as f32
}

/// a course as the game numbers them, its names at 0x120024 (FieldLight,
/// FieldDark, IndoorLight, IndoorDark, CaveLight, CaveDark, Dummy7,
/// CrossBattle, Demo, DungeonEast to DungeonBoss, AttractionLight,
/// AttractionDark, EnemyAttackS, M and L).
pub fn course_name(course: u8) -> &'static str {
    match course {
        0 => "Hyrule",
        1 => "Lorule",
        2 => "Hyrule interior",
        3 => "Lorule interior",
        4 => "Hyrule cave",
        5 => "Lorule cave",
        7 => "Battle arena",
        8 => "Cutscene",
        9 => "Eastern Palace",
        10 => "House of Gales",
        11 => "Tower of Hera",
        12 => "Hyrule Castle",
        13 => "Dark Palace",
        14 => "Swamp Palace",
        15 => "Skull Woods",
        16 => "Thieves' Hideout",
        17 => "Ice Ruins",
        18 => "Desert Palace",
        19 => "Turtle Rock",
        20 => "Lorule Castle",
        21 => "Final battle",
        22 => "Hyrule game",
        23 => "Lorule game",
        24..=26 => "Treacherous Tower",
        _ => "Unknown area",
    }
}

fn format_quarter_units(units: u8) -> String {
    let whole = units / 4;
    match units % 4 {
        0 => format!("{whole}"),
        1 => format!("{whole}.25"),
        2 => format!("{whole}.5"),
        _ => format!("{whole}.75"),
    }
}

pub fn format_hearts(health: u8, max_health: u8) -> String {
    format!("{}/{}", format_quarter_units(health), format_quarter_units(max_health))
}

fn can_read(memory: &Memory, addr: u32, size: u32) -> bool {
    let Some(end) = size.checked_sub(1).and_then(|d| addr.checked_add(d)) else {
        return false;
    };
    memory.is_readable(addr, size) && memory.is_readable(end, 1)
}

fn can_write(memory: &Memory, addr: u32, size: u32) -> bool {
    let Some(end) = size.checked_sub(1).and_then(|d| addr.checked_add(d)) else {
        return false;
    };
    memory.is_writable(addr, size) && memory.is_writable(end, 1)
}

pub fn read_u8(memory: &mut Memory, addr: u32) -> Option<u8> {
    if !can_read(memory, addr, 1) {
        return None;
    }
    let mut buf = [0u8; 1];
    memory.read_bytes(addr, &mut buf);
    Some(buf[0])
}

pub fn read_u16(memory: &mut Memory, addr: u32) -> Option<u16> {
    if !can_read(memory, addr, 2) {
        return None;
    }
    let mut buf = [0u8; 2];
    memory.read_bytes(addr, &mut buf);
    Some(u16::from_le_bytes(buf))
}

pub fn read_u32(memory: &mut Memory, addr: u32) -> Option<u32> {
    if !can_read(memory, addr, 4) {
        return None;
    }
    let mut buf = [0u8; 4];
    memory.read_bytes(addr, &mut buf);
    Some(u32::from_le_bytes(buf))
}

pub fn read_f32(memory: &mut Memory, addr: u32) -> Option<f32> {
    read_u32(memory, addr).map(f32::from_bits)
}

pub fn write_u8(memory: &mut Memory, addr: u32, value: u8) -> bool {
    if !can_write(memory, addr, 1) {
        return false;
    }
    memory.write_bytes(addr, &[value]);
    true
}

pub fn write_u16(memory: &mut Memory, addr: u32, value: u16) -> bool {
    if !can_write(memory, addr, 2) {
        return false;
    }
    memory.write_bytes(addr, &value.to_le_bytes());
    true
}

pub fn write_u32(memory: &mut Memory, addr: u32, value: u32) -> bool {
    if !can_write(memory, addr, 4) {
        return false;
    }
    memory.write_bytes(addr, &value.to_le_bytes());
    true
}

pub fn write_f32(memory: &mut Memory, addr: u32, value: f32) -> bool {
    if !value.is_finite() {
        return false;
    }
    write_u32(memory, addr, value.to_bits())
}

/// whether the main game runs, its task manager in its main game mode.
fn main_game_running(memory: &mut Memory) -> bool {
    let manager = read_u32(memory, PTR_TASK_MGR).unwrap_or(0);
    is_heap_ptr(manager)
        && manager % 4 == 0
        && read_u32(memory, manager) == Some(TASK_MGR_VTABLE)
        && read_u8(memory, manager + OFF_TASK_MODE) == Some(0)
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct AlbwSnapshot {
    pub hook_beats: u32,
    pub hook_active: bool,
    pub hook_version: u32,
    pub game_ptr: u32,
    #[allow(dead_code)]
    pub singleton_ptr: u32,
    pub player_ptr: u32,
    /// a save is being played, not the title demo or file select.
    pub in_game: bool,
    /// an event drives Link, a door or a cutscene.
    pub event_busy: bool,
    /// the game is changing scene.
    pub scene_pending: bool,
    /// Link's action, 0 standing, 1 walking, more for the rest.
    pub action_state: u16,
    pub course: u8,
    pub stage: u32,
    pub entrance: u16,
    pub pos_x: f32,
    pub pos_y: f32,
    pub pos_z: f32,
    pub yaw_bin: u32,
    pub yaw_deg: f32,
    pub rupees: u16,
    pub maiamai: u8,
    pub health: u8,
    pub max_health: u8,
}

impl AlbwSnapshot {
    pub fn read(memory: &mut Memory) -> Self {
        let hook_beats = read_u32(memory, SCRATCH_HEARTBEAT).unwrap_or(0);
        let hook_version = read_u32(memory, SCRATCH_HOOK_VERSION).unwrap_or(0);
        let hooked_player = read_u32(memory, SCRATCH_PLAYER_PTR).unwrap_or(0);

        let raw_game = read_u32(memory, PTR_GAME_MGR).unwrap_or(0);
        let game_ptr = if is_heap_ptr(raw_game) { raw_game } else { 0 };

        let raw_singleton = read_u32(memory, PTR_PLAYER_SINGLETON).unwrap_or(0);
        let singleton_ptr = if is_heap_ptr(raw_singleton) { raw_singleton } else { 0 };
        let singleton_player = if singleton_ptr != 0 { read_u32(memory, singleton_ptr + OFF_PLAYER_FROM_SINGLETON).unwrap_or(0) } else { 0 };

        // the hook's pointer while a Player is live, none once the singleton
        // lets go of it, so that a stale one does not linger on the title
        let player_ptr = match (is_heap_ptr(singleton_player), is_heap_ptr(hooked_player)) {
            (true, true) => hooked_player,
            (true, false) => singleton_player,
            _ => 0,
        };

        let (course, stage, entrance, scene_pending) = if game_ptr != 0 {
            (
                read_u8(memory, game_ptr + OFF_GAME_COURSE).unwrap_or(0),
                read_u32(memory, game_ptr + OFF_GAME_STAGE).unwrap_or(0),
                read_u16(memory, game_ptr + OFF_GAME_ENTRANCE).unwrap_or(0),
                read_u8(memory, game_ptr + OFF_GAME_SCENE_REQUEST).is_some_and(|request| request != 0xFF),
            )
        } else {
            (0, 0, 0, false)
        };
        let events = read_u32(memory, PTR_EVENT_MGR).unwrap_or(0);
        let event_busy = is_heap_ptr(events) && read_u32(memory, events + OFF_EVENT_RUNNING).unwrap_or(0) != 0;

        let mut snap = Self {
            hook_beats,
            hook_active: hook_beats > 0,
            hook_version,
            game_ptr,
            singleton_ptr,
            player_ptr,
            event_busy,
            scene_pending,
            action_state: u16::MAX,
            course,
            stage,
            entrance,
            ..Self::default()
        };

        if player_ptr != 0 {
            let max_health = read_u8(memory, player_ptr + OFF_PLAYER_MAX_HEALTH).unwrap_or(0);
            let health = read_u8(memory, player_ptr + OFF_PLAYER_HEALTH).unwrap_or(0);
            let pos_x = read_f32(memory, player_ptr + OFF_ACTOR_POS_X).unwrap_or(f32::NAN);
            let pos_y = read_f32(memory, player_ptr + OFF_ACTOR_POS_Y).unwrap_or(f32::NAN);
            let pos_z = read_f32(memory, player_ptr + OFF_ACTOR_POS_Z).unwrap_or(f32::NAN);
            let yaw_bin = read_u32(memory, player_ptr + OFF_ACTOR_YAW).unwrap_or(0);
            let action = read_u32(memory, player_ptr + OFF_PLAYER_ACTION).unwrap_or(0);
            snap.action_state = if is_heap_ptr(action) { read_u16(memory, action + OFF_ACTION_STATE).unwrap_or(u16::MAX) } else { u16::MAX };
            snap.max_health = max_health;
            snap.health = health;
            snap.pos_x = pos_x;
            snap.pos_y = pos_y;
            snap.pos_z = pos_z;
            snap.yaw_bin = yaw_bin;
            snap.yaw_deg = yaw_bin_to_degrees(yaw_bin);
            snap.rupees = read_u16(memory, player_ptr + OFF_PLAYER_RUPEES).unwrap_or(0).min(MAX_RUPEES);
            snap.maiamai = read_u8(memory, player_ptr + OFF_PLAYER_MAIAMAI).unwrap_or(0).min(MAX_MAIAMAI);
            snap.in_game = is_valid_max_health(max_health)
                && health <= max_health
                && pos_x.is_finite()
                && pos_y.is_finite()
                && pos_z.is_finite()
                && main_game_running(memory);
        }
        snap
    }

    /// whether Link stands or walks with nothing else driving him, when
    /// the game takes a scene change and a placement holds.
    pub fn idle(&self) -> bool {
        self.in_game && !self.event_busy && !self.scene_pending && self.action_state <= 1
    }

    pub fn position_finite(&self) -> bool {
        self.pos_x.is_finite() && self.pos_y.is_finite() && self.pos_z.is_finite()
    }

    pub fn warps_between_areas(&self) -> bool {
        self.hook_version >= HOOK_WARPS
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct PositionAnchor {
    pub course: u8,
    pub stage: u32,
    pub entrance: u16,
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub yaw_bin: u32,
}

impl PositionAnchor {
    pub fn from_snapshot(snap: &AlbwSnapshot) -> Option<Self> {
        if !snap.in_game || !snap.pos_x.is_finite() || !snap.pos_y.is_finite() || !snap.pos_z.is_finite() {
            return None;
        }
        Some(Self { course: snap.course, stage: snap.stage, entrance: snap.entrance, x: snap.pos_x, y: snap.pos_y, z: snap.pos_z, yaw_bin: snap.yaw_bin })
    }

    pub fn is_valid(&self) -> bool {
        self.x.is_finite() && self.y.is_finite() && self.z.is_finite()
    }

    /// whether Link is in the anchor's area and room.
    pub fn matches_location(&self, snap: &AlbwSnapshot) -> bool {
        self.is_valid() && self.same_room(snap)
    }

    fn same_room(&self, snap: &AlbwSnapshot) -> bool {
        snap.in_game && snap.course == self.course && snap.stage == self.stage
    }
}

/// the assists and the anchors kept on disk, the anchors under their
/// number from 1.
#[derive(Debug, Serialize, Deserialize)]
struct SavedEssentials {
    #[serde(default)]
    auto_heal: bool,
    #[serde(default = "normal_speed")]
    speed: f32,
    #[serde(default)]
    anchors: std::collections::BTreeMap<String, PositionAnchor>,
}

fn normal_speed() -> f32 {
    1.0
}

/// where a warp stands.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum WarpStage {
    /// asked of the game, which takes it on Link's next calc while he stands
    /// or walks.
    Asked { serial: u32, waited: u32 },
    /// the game changes scene. GameMgr names the new one from the fade on,
    /// while the old Link still stands, so Link is placed once the old scene
    /// went (Player_calc stopped for a few frames, or the Player changed)
    /// and he stood in the new one for a moment.
    Landing { waited: u32, from_player: u32, beats: u32, still: u32, gone: bool, settled: u32 },
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Warp {
    pub slot: Option<usize>,
    pub target: PositionAnchor,
    pub stage: WarpStage,
    /// to another player's Link, in co-op.
    pub joining: bool,
}

/// how a warp ended, to tell the player.
#[derive(Debug, Clone, PartialEq)]
pub enum WarpOutcome {
    Arrived(Option<usize>),
    /// by the other player's Link.
    Joined,
    Refused,
    TimedOut,
}

#[derive(Debug, Clone, PartialEq)]
pub struct AlbwEnhancements {
    pub auto_heal: bool,
    pub speed_mult: f32,
    pub anchors: [Option<PositionAnchor>; ANCHOR_SLOTS],
    pub warp: Option<Warp>,
    /// where Link was after the last frame, for the speed boost.
    last_position: Option<(u8, u32, f32, f32)>,
    file: Option<PathBuf>,
}

impl Default for AlbwEnhancements {
    fn default() -> Self {
        Self { auto_heal: false, speed_mult: 1.0, anchors: [None; ANCHOR_SLOTS], warp: None, last_position: None, file: None }
    }
}

impl AlbwEnhancements {
    /// the tools with their assists and anchors kept in the data
    /// directory's user folder.
    pub fn with_data_dir(data: Option<&Path>) -> Self {
        let file = data.map(|data| data.join("user").join("albw_essentials.toml"));
        let mut tools = Self { file, ..Self::default() };
        let Some(saved) = tools.file.as_ref().and_then(|file| std::fs::read_to_string(file).ok()).and_then(|text| toml::from_str::<SavedEssentials>(&text).ok()) else {
            return tools;
        };
        tools.auto_heal = saved.auto_heal;
        tools.speed_mult = saved.speed;
        tools.speed_mult = tools.clamped_speed();
        for (number, anchor) in saved.anchors {
            let slot = number.parse::<usize>().ok().and_then(|number| number.checked_sub(1)).and_then(|slot| tools.anchors.get_mut(slot));
            if let Some(slot) = slot.filter(|_| anchor.is_valid()) {
                *slot = Some(anchor);
            }
        }
        tools
    }

    /// writes the assists and the anchors to the user folder.
    pub fn keep(&self) {
        let Some(file) = &self.file else { return };
        let anchors = self.anchors.iter().enumerate().filter_map(|(slot, anchor)| Some(((slot + 1).to_string(), (*anchor)?))).collect();
        let saved = SavedEssentials { auto_heal: self.auto_heal, speed: self.clamped_speed(), anchors };
        let Ok(text) = toml::to_string_pretty(&saved) else { return };
        if let Some(dir) = file.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        if let Err(error) = std::fs::write(file, text) {
            log::warn!("could not keep the Essentials in {}, {error}", file.display());
        }
    }

    pub fn clamped_speed(&self) -> f32 {
        if self.speed_mult.is_finite() {
            self.speed_mult.clamp(1.0, 2.0)
        } else {
            1.0
        }
    }

    /// the tools that act every frame, once the game ran it: the heal, the
    /// speed boost, and a warp under way. says how a warp ended.
    pub fn after_frame(&mut self, memory: &mut Memory, snap: &AlbwSnapshot) -> Option<WarpOutcome> {
        if self.auto_heal && snap.in_game && snap.health > 0 && snap.health < snap.max_health && is_valid_max_health(snap.max_health) {
            let _ = write_u8(memory, snap.player_ptr + OFF_PLAYER_HEALTH, snap.max_health);
        }
        self.boost(memory, snap);
        self.step_warp(memory, snap)
    }

    /// moves Link on by the share of his step past 1x while he walks, the
    /// game moving him the rest. never across a room change or a jump.
    fn boost(&mut self, memory: &mut Memory, snap: &AlbwSnapshot) {
        if !snap.in_game || self.warp.is_some() {
            self.last_position = None;
            return;
        }
        let speed = self.clamped_speed();
        let mut position = (snap.course, snap.stage, snap.pos_x, snap.pos_z);
        if speed > 1.001 && !snap.event_busy && snap.action_state == 1 {
            if let Some((_, _, x, z)) = self.last_position.filter(|&(course, stage, _, _)| (course, stage) == (snap.course, snap.stage)) {
                let (dx, dz) = (snap.pos_x - x, snap.pos_z - z);
                let distance = (dx * dx + dz * dz).sqrt();
                if distance > 0.001 && distance < 8.0 {
                    let (bx, bz) = (snap.pos_x + dx * (speed - 1.0), snap.pos_z + dz * (speed - 1.0));
                    if write_f32(memory, snap.player_ptr + OFF_ACTOR_POS_X, bx) && write_f32(memory, snap.player_ptr + OFF_ACTOR_POS_Z, bz) {
                        position = (snap.course, snap.stage, bx, bz);
                    }
                }
            }
        }
        self.last_position = Some(position);
    }

    /// co-op moved Link after the boost took his step: the next starts there.
    pub fn link_moved(&mut self, (course, stage, x, z): (u8, u32, f32, f32)) {
        if self.last_position.is_some() {
            self.last_position = Some((course, stage, x, z));
        }
    }

    pub fn refill_hearts(&self, memory: &mut Memory, snap: &AlbwSnapshot) -> bool {
        if !snap.in_game || !is_valid_max_health(snap.max_health) {
            return false;
        }
        write_u8(memory, snap.player_ptr + OFF_PLAYER_HEALTH, snap.max_health)
    }

    pub fn set_rupees(&self, memory: &mut Memory, snap: &AlbwSnapshot, rupees: u16) -> bool {
        if !snap.in_game {
            return false;
        }
        let before = read_u16(memory, snap.player_ptr + OFF_PLAYER_RUPEES).unwrap_or(snap.rupees).min(MAX_RUPEES);
        let target = rupees.min(MAX_RUPEES);
        if !write_u16(memory, snap.player_ptr + OFF_PLAYER_RUPEES, target) {
            return false;
        }
        crate::albw_world::note_external_wallet_delta(snap.player_ptr, target as i32 - before as i32);
        true
    }

    pub fn add_rupees(&self, memory: &mut Memory, snap: &AlbwSnapshot, delta: u16) -> bool {
        if !snap.in_game {
            return false;
        }
        let before = read_u16(memory, snap.player_ptr + OFF_PLAYER_RUPEES).unwrap_or(snap.rupees).min(MAX_RUPEES);
        self.set_rupees(memory, snap, before.saturating_add(delta))
    }

    pub fn save_anchor(&mut self, slot: usize, snap: &AlbwSnapshot) -> bool {
        let Some(anchor) = PositionAnchor::from_snapshot(snap) else { return false };
        let Some(entry) = self.anchors.get_mut(slot) else { return false };
        *entry = Some(anchor);
        self.keep();
        true
    }

    pub fn clear_anchor(&mut self, slot: usize) -> bool {
        let Some(entry) = self.anchors.get_mut(slot) else { return false };
        let had = entry.take().is_some();
        self.keep();
        had
    }

    /// whether Link can warp to the anchor now: standing or walking, and in
    /// its room or with a hook that changes scene.
    pub fn can_warp(&self, slot: usize, snap: &AlbwSnapshot) -> bool {
        self.warp.is_none()
            && snap.idle()
            && self.anchors.get(slot).copied().flatten().is_some_and(|anchor| anchor.matches_location(snap) || snap.warps_between_areas())
    }

    /// warps Link to an anchor: straight there in its room, or through the
    /// game's scene change to its entrance, then onto it once he lands.
    pub fn warp_to_anchor(&mut self, memory: &mut Memory, slot: usize, snap: &AlbwSnapshot) -> bool {
        let Some(anchor) = self.anchors.get(slot).copied().flatten() else { return false };
        if !self.can_warp(slot, snap) {
            return false;
        }
        if anchor.matches_location(snap) {
            return place(memory, snap, &anchor);
        }
        self.change_scene(memory, Some(slot), anchor)
    }

    /// warps Link next to another player's Link: straight there in his
    /// room, or through the scene change to the entrance that player came in
    /// by, then onto where he stood once Link lands.
    pub fn warp_to_player(&mut self, memory: &mut Memory, target: PositionAnchor, snap: &AlbwSnapshot) -> bool {
        if self.warp.is_some() || !snap.idle() || !target.is_valid() {
            return false;
        }
        if target.matches_location(snap) {
            return place(memory, snap, &target);
        }
        if !snap.warps_between_areas() || !self.change_scene(memory, None, target) {
            return false;
        }
        if let Some(warp) = self.warp.as_mut() {
            warp.joining = true;
        }
        true
    }

    /// reloads the room Link is in at the entrance he came through, to get
    /// him out of a spot he is stuck in.
    pub fn reload_room(&mut self, memory: &mut Memory, snap: &AlbwSnapshot) -> bool {
        if self.warp.is_some() || !snap.idle() || !snap.warps_between_areas() {
            return false;
        }
        let Some(mut here) = PositionAnchor::from_snapshot(snap) else { return false };
        here.x = f32::NAN;
        self.change_scene(memory, None, here)
    }

    pub fn warp_to_coords(
        &mut self,
        memory: &mut Memory,
        course: u8,
        stage: u32,
        entrance: u16,
        pos: Option<[f32; 3]>,
        snap: &AlbwSnapshot,
    ) -> Result<(), &'static str> {
        if !snap.in_game {
            return Err("not in game");
        }
        if self.warp.is_some() {
            return Err("a warp is already under way");
        }
        if !snap.idle() {
            return Err("Link is not idle");
        }
        let (x, y, z) = match pos {
            Some([x, y, z]) if x.is_finite() && y.is_finite() && z.is_finite() => (x, y, z),
            Some(_) => return Err("position must be finite"),
            None => (f32::NAN, f32::NAN, f32::NAN),
        };
        let target = PositionAnchor { course, stage, entrance, x, y, z, yaw_bin: snap.yaw_bin };
        if pos.is_some() && target.matches_location(snap) {
            return if place(memory, snap, &target) { Ok(()) } else { Err("could not place Link") };
        }
        if !snap.warps_between_areas() {
            return Err("native warp hook not active");
        }
        if !self.change_scene(memory, None, target) {
            return Err("could not request scene change");
        }
        Ok(())
    }

    fn change_scene(&mut self, memory: &mut Memory, slot: Option<usize>, target: PositionAnchor) -> bool {
        let serial = read_u32(memory, SCRATCH_WARP_REQUEST).unwrap_or(0).max(read_u32(memory, SCRATCH_WARP_DONE).unwrap_or(0)).wrapping_add(1).max(1);
        let mut scene = [0u8; 12];
        scene[0] = target.course;
        scene[4..8].copy_from_slice(&target.stage.to_le_bytes());
        scene[8..10].copy_from_slice(&target.entrance.to_le_bytes());
        scene[10] = 1;
        let mut written = true;
        for (i, chunk) in scene.chunks(4).enumerate() {
            written &= write_u32(memory, SCRATCH_WARP_SCENE + i as u32 * 4, u32::from_le_bytes(chunk.try_into().expect("four bytes")));
        }
        if !written || !write_u32(memory, SCRATCH_WARP_REQUEST, serial) {
            return false;
        }
        self.warp = Some(Warp { slot, target, stage: WarpStage::Asked { serial, waited: 0 }, joining: false });
        true
    }

    fn step_warp(&mut self, memory: &mut Memory, snap: &AlbwSnapshot) -> Option<WarpOutcome> {
        let warp = self.warp?;
        let (stage, outcome) = match warp.stage {
            WarpStage::Asked { serial, waited } => {
                if read_u32(memory, SCRATCH_WARP_DONE) == Some(serial) {
                    // the scene change gives 0 back for a scene it took too, the
                    // request it leaves in GameMgr tells
                    if read_u32(memory, SCRATCH_WARP_RESULT).unwrap_or(0) != 0 || snap.scene_pending {
                        let landing = WarpStage::Landing { waited: 0, from_player: snap.player_ptr, beats: snap.hook_beats, still: 0, gone: false, settled: 0 };
                        (Some(landing), None)
                    } else {
                        (None, Some(WarpOutcome::Refused))
                    }
                } else if waited > WARP_PATIENCE {
                    // the request stays unanswered, nothing takes it later
                    let _ = write_u32(memory, SCRATCH_WARP_DONE, serial);
                    (None, Some(WarpOutcome::TimedOut))
                } else {
                    (Some(WarpStage::Asked { serial, waited: waited + 1 }), None)
                }
            }
            WarpStage::Landing { waited, from_player, beats, still, gone, settled } => {
                let still = if snap.hook_beats == beats { still + 1 } else { 0 };
                let gone = gone || still >= LOADING_STILL || !snap.in_game || snap.player_ptr != from_player;
                let standing = gone && still < LOADING_STILL && warp.target.same_room(snap) && snap.idle();
                let settled = if standing { settled + 1 } else { 0 };
                if settled >= SETTLE_FRAMES {
                    if warp.target.is_valid() {
                        place(memory, snap, &warp.target);
                    }
                    (None, Some(if warp.joining { WarpOutcome::Joined } else { WarpOutcome::Arrived(warp.slot) }))
                } else if waited > LANDING_PATIENCE {
                    (None, Some(WarpOutcome::TimedOut))
                } else {
                    (Some(WarpStage::Landing { waited: waited + 1, from_player, beats: snap.hook_beats, still, gone, settled }), None)
                }
            }
        };
        self.warp = stage.map(|stage| Warp { stage, ..warp });
        outcome
    }
}

/// puts Link on an anchor in the room he is in, facing its way.
fn place(memory: &mut Memory, snap: &AlbwSnapshot, anchor: &PositionAnchor) -> bool {
    write_f32(memory, snap.player_ptr + OFF_ACTOR_POS_X, anchor.x)
        && write_f32(memory, snap.player_ptr + OFF_ACTOR_POS_Y, anchor.y)
        && write_f32(memory, snap.player_ptr + OFF_ACTOR_POS_Z, anchor.z)
        && write_u32(memory, snap.player_ptr + OFF_ACTOR_YAW, anchor.yaw_bin)
}

#[cfg(test)]
mod tests {
    use super::*;
    use zakuro_core::memory::{MemoryRegion, MemoryState, Permission};

    const HEAP: u32 = 0x0810_0000;

    fn test_memory() -> (Memory, u32, u32) {
        let mut memory = Memory::new(false, 64 * 1024 * 1024);
        let bss_block = memory.phys.allocate(MemoryRegion::Base, 0x20000).unwrap();
        memory.map(0x0070_0000, bss_block.addr, 0x20000, Permission::RW, MemoryState::Static);
        let scratch_block = memory.phys.allocate(MemoryRegion::Base, 0x2000).unwrap();
        memory.map(0x007A_F000, scratch_block.addr, 0x2000, Permission::RW, MemoryState::Private);
        let heap_block = memory.phys.allocate(MemoryRegion::Base, 0x8000).unwrap();
        memory.map(HEAP, heap_block.addr, 0x8000, Permission::RW, MemoryState::Private);

        let (game_ptr, singleton_ptr, player_ptr) = (HEAP, HEAP + 0x1000, HEAP + 0x2000);
        let (task, events, action) = (HEAP + 0x4000, HEAP + 0x5000, HEAP + 0x6000);
        assert!(write_u32(&mut memory, PTR_GAME_MGR, game_ptr));
        assert!(write_u32(&mut memory, PTR_PLAYER_SINGLETON, singleton_ptr));
        assert!(write_u32(&mut memory, singleton_ptr + OFF_PLAYER_FROM_SINGLETON, player_ptr));
        assert!(write_u32(&mut memory, PTR_TASK_MGR, task));
        assert!(write_u32(&mut memory, task, TASK_MGR_VTABLE));
        assert!(write_u32(&mut memory, PTR_EVENT_MGR, events));
        assert!(write_u32(&mut memory, player_ptr + OFF_PLAYER_ACTION, action));
        assert!(write_u16(&mut memory, action + OFF_ACTION_STATE, 1));

        assert!(write_u8(&mut memory, game_ptr + OFF_GAME_COURSE, 6));
        assert!(write_u32(&mut memory, game_ptr + OFF_GAME_STAGE, 2));
        assert!(write_u16(&mut memory, game_ptr + OFF_GAME_ENTRANCE, 0x0003));
        assert!(write_u8(&mut memory, game_ptr + OFF_GAME_SCENE_REQUEST, 0xFF));
        assert!(write_f32(&mut memory, player_ptr + OFF_ACTOR_POS_X, 12.5));
        assert!(write_f32(&mut memory, player_ptr + OFF_ACTOR_POS_Y, 4.0));
        assert!(write_f32(&mut memory, player_ptr + OFF_ACTOR_POS_Z, -88.25));
        assert!(write_u32(&mut memory, player_ptr + OFF_ACTOR_YAW, 0x4000_0000));
        assert!(write_u16(&mut memory, player_ptr + OFF_PLAYER_RUPEES, 350));
        assert!(write_u8(&mut memory, player_ptr + OFF_PLAYER_MAIAMAI, 17));
        assert!(write_u8(&mut memory, player_ptr + OFF_PLAYER_HEALTH, 8));
        assert!(write_u8(&mut memory, player_ptr + OFF_PLAYER_MAX_HEALTH, 20));
        (memory, game_ptr, player_ptr)
    }

    #[test]
    fn course_names_cover_all_verified_zones() {
        assert_eq!(course_name(0), "Hyrule");
        assert_eq!(course_name(9), "Eastern Palace");
        assert_eq!(course_name(12), "Hyrule Castle");
        assert_eq!(course_name(25), "Treacherous Tower");
        assert_eq!(course_name(255), "Unknown area");
    }

    #[test]
    fn heart_formatting_handles_quarters_and_whole_hearts() {
        assert_eq!(format_hearts(12, 12), "3/3");
        assert_eq!(format_hearts(9, 12), "2.25/3");
        assert_eq!(format_hearts(0, 80), "0/20");
    }

    #[test]
    fn the_title_demo_is_not_a_game_being_played() {
        let (mut memory, _, _) = test_memory();
        assert!(AlbwSnapshot::read(&mut memory).in_game);
        let task = read_u32(&mut memory, PTR_TASK_MGR).unwrap();
        assert!(write_u8(&mut memory, task + OFF_TASK_MODE, 2));
        assert!(!AlbwSnapshot::read(&mut memory).in_game, "file select and its demo own a Player too");
    }

    #[test]
    fn heal_rupees_and_a_warp_in_the_same_room() {
        let (mut memory, _, player_ptr) = test_memory();
        let snap = AlbwSnapshot::read(&mut memory);
        assert!(snap.in_game && snap.idle());
        assert_eq!((snap.course, snap.stage, snap.health, snap.max_health, snap.rupees), (6, 2, 8, 20, 350));
        assert!((snap.yaw_deg - 90.0).abs() < 0.01);

        let mut tools = AlbwEnhancements { auto_heal: true, ..AlbwEnhancements::default() };
        assert!(tools.save_anchor(0, &snap));
        assert!(tools.add_rupees(&mut memory, &snap, 100));
        assert_eq!(read_u16(&mut memory, player_ptr + OFF_PLAYER_RUPEES), Some(450));
        assert!(tools.set_rupees(&mut memory, &snap, 60000));
        assert_eq!(read_u16(&mut memory, player_ptr + OFF_PLAYER_RUPEES), Some(MAX_RUPEES));
        assert_eq!(tools.after_frame(&mut memory, &snap), None);
        assert_eq!(read_u8(&mut memory, player_ptr + OFF_PLAYER_HEALTH), Some(20), "the heal works without the hook");

        assert!(write_f32(&mut memory, player_ptr + OFF_ACTOR_POS_X, 99.0));
        let moved = AlbwSnapshot::read(&mut memory);
        assert!(tools.warp_to_anchor(&mut memory, 0, &moved));
        assert_eq!(read_f32(&mut memory, player_ptr + OFF_ACTOR_POS_X), Some(12.5));
        assert!(tools.warp.is_none(), "in the same room it lands at once");
        crate::albw_world::clear_external_wallet_delta(player_ptr);
    }

    #[test]
    fn a_warp_to_another_area_goes_through_the_scene_change() {
        let (mut memory, game_ptr, player_ptr) = test_memory();
        let mut tools = AlbwEnhancements::default();
        assert!(tools.save_anchor(1, &AlbwSnapshot::read(&mut memory)));
        assert!(write_u8(&mut memory, game_ptr + OFF_GAME_COURSE, 0));
        let elsewhere = AlbwSnapshot::read(&mut memory);
        assert!(!tools.can_warp(1, &elsewhere), "an old hook only warps in the room");
        assert!(write_u32(&mut memory, SCRATCH_HOOK_VERSION, HOOK_WARPS));
        let elsewhere = AlbwSnapshot::read(&mut memory);
        assert!(tools.warp_to_anchor(&mut memory, 1, &elsewhere));
        let serial = read_u32(&mut memory, SCRATCH_WARP_REQUEST).unwrap();
        assert_eq!(read_u8(&mut memory, SCRATCH_WARP_SCENE), Some(6));
        assert_eq!(read_u32(&mut memory, SCRATCH_WARP_SCENE + 4), Some(2));
        assert_eq!(read_u16(&mut memory, SCRATCH_WARP_SCENE + 8), Some(3));
        assert_eq!(tools.after_frame(&mut memory, &elsewhere), None);

        // the hook takes it and the game asks for the scene
        assert!(write_u32(&mut memory, SCRATCH_WARP_DONE, serial));
        assert!(write_u32(&mut memory, SCRATCH_WARP_RESULT, 1));
        assert!(write_u8(&mut memory, game_ptr + OFF_GAME_SCENE_REQUEST, 6));
        assert_eq!(frames(&mut tools, &mut memory, 2, true), None);
        assert!(matches!(tools.warp.map(|warp| warp.stage), Some(WarpStage::Landing { .. })));
        // GameMgr names the new scene from the fade on, the old Link still there
        assert!(write_u8(&mut memory, game_ptr + OFF_GAME_SCENE_REQUEST, 0xFF));
        assert!(write_u8(&mut memory, game_ptr + OFF_GAME_COURSE, 6));
        assert!(write_f32(&mut memory, player_ptr + OFF_ACTOR_POS_X, 99.0));
        assert_eq!(frames(&mut tools, &mut memory, 30, true), None);
        assert_eq!(read_f32(&mut memory, player_ptr + OFF_ACTOR_POS_X), Some(99.0), "the old Link is left alone");
        // the scene loads, then Link stands at the entrance of the new one
        assert_eq!(frames(&mut tools, &mut memory, LOADING_STILL + 2, false), None);
        assert!(write_f32(&mut memory, player_ptr + OFF_ACTOR_POS_X, -3.0));
        assert_eq!(frames(&mut tools, &mut memory, SETTLE_FRAMES - 1, true), None);
        assert_eq!(frames(&mut tools, &mut memory, 1, true), Some(WarpOutcome::Arrived(Some(1))));
        assert_eq!(read_f32(&mut memory, player_ptr + OFF_ACTOR_POS_X), Some(12.5), "placed on the anchor once landed");

        // a refused one ends at once
        assert!(write_u8(&mut memory, game_ptr + OFF_GAME_COURSE, 0));
        let elsewhere = AlbwSnapshot::read(&mut memory);
        assert!(tools.warp_to_anchor(&mut memory, 1, &elsewhere));
        let serial = read_u32(&mut memory, SCRATCH_WARP_REQUEST).unwrap();
        assert!(write_u32(&mut memory, SCRATCH_WARP_DONE, serial));
        assert!(write_u32(&mut memory, SCRATCH_WARP_RESULT, 0));
        assert_eq!(tools.after_frame(&mut memory, &elsewhere), Some(WarpOutcome::Refused));

        // one taken with 0 given back still lands, its request in GameMgr
        assert!(tools.warp_to_anchor(&mut memory, 1, &elsewhere));
        let serial = read_u32(&mut memory, SCRATCH_WARP_REQUEST).unwrap();
        assert!(write_u32(&mut memory, SCRATCH_WARP_DONE, serial));
        assert!(write_u8(&mut memory, game_ptr + OFF_GAME_SCENE_REQUEST, 6));
        let taken = AlbwSnapshot::read(&mut memory);
        assert_eq!(tools.after_frame(&mut memory, &taken), None);
        assert!(matches!(tools.warp.map(|warp| warp.stage), Some(WarpStage::Landing { .. })));
    }

    /// runs frames, the hook beating or not, until a warp ends.
    fn frames(tools: &mut AlbwEnhancements, memory: &mut Memory, count: u32, beating: bool) -> Option<WarpOutcome> {
        for _ in 0..count {
            if beating {
                let beat = read_u32(memory, SCRATCH_HEARTBEAT).unwrap_or(0);
                assert!(write_u32(memory, SCRATCH_HEARTBEAT, beat + 1));
            }
            let snap = AlbwSnapshot::read(memory);
            if let Some(outcome) = tools.after_frame(memory, &snap) {
                return Some(outcome);
            }
        }
        None
    }

    #[test]
    fn a_room_reload_ends_once_the_room_came_back() {
        let (mut memory, game_ptr, player_ptr) = test_memory();
        assert!(write_u32(&mut memory, SCRATCH_HOOK_VERSION, HOOK_WARPS));
        let mut tools = AlbwEnhancements::default();
        let here = AlbwSnapshot::read(&mut memory);
        assert!(tools.reload_room(&mut memory, &here));
        assert_eq!(read_u32(&mut memory, SCRATCH_WARP_SCENE + 4), Some(2));
        let serial = read_u32(&mut memory, SCRATCH_WARP_REQUEST).unwrap();
        assert!(write_u32(&mut memory, SCRATCH_WARP_DONE, serial));
        assert!(write_u32(&mut memory, SCRATCH_WARP_RESULT, 0));
        assert!(write_u8(&mut memory, game_ptr + OFF_GAME_SCENE_REQUEST, 6));
        assert_eq!(frames(&mut tools, &mut memory, 3, true), None);
        assert!(write_u8(&mut memory, game_ptr + OFF_GAME_SCENE_REQUEST, 0xFF));
        assert_eq!(frames(&mut tools, &mut memory, 30, true), None, "the same room before it loads is no arrival");
        assert_eq!(frames(&mut tools, &mut memory, LOADING_STILL, false), None);
        assert!(write_f32(&mut memory, player_ptr + OFF_ACTOR_POS_X, 40.0));
        assert_eq!(frames(&mut tools, &mut memory, SETTLE_FRAMES, true), Some(WarpOutcome::Arrived(None)));
        assert_eq!(read_f32(&mut memory, player_ptr + OFF_ACTOR_POS_X), Some(40.0), "left at the entrance");
    }

    #[test]
    fn walking_is_sped_up_by_the_share_past_one() {
        let (mut memory, _, player_ptr) = test_memory();
        let mut tools = AlbwEnhancements { speed_mult: 1.5, ..AlbwEnhancements::default() };
        let start = AlbwSnapshot::read(&mut memory);
        tools.after_frame(&mut memory, &start);
        assert!(write_f32(&mut memory, player_ptr + OFF_ACTOR_POS_X, 13.5));
        let walked = AlbwSnapshot::read(&mut memory);
        tools.after_frame(&mut memory, &walked);
        assert_eq!(read_f32(&mut memory, player_ptr + OFF_ACTOR_POS_X), Some(14.0));
    }

    #[test]
    fn assists_and_anchors_are_kept_on_disk() {
        let dir = std::env::temp_dir().join(format!("fresc-essentials-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let (mut memory, _, _) = test_memory();
        let mut tools = AlbwEnhancements::with_data_dir(Some(&dir));
        assert!(!tools.auto_heal);
        assert!(tools.save_anchor(2, &AlbwSnapshot::read(&mut memory)));
        tools.auto_heal = true;
        tools.speed_mult = 1.5;
        tools.keep();
        let again = AlbwEnhancements::with_data_dir(Some(&dir));
        assert_eq!(again.anchors[2].map(|anchor| anchor.course), Some(6));
        assert!(again.anchors[0].is_none());
        assert!(again.auto_heal);
        assert_eq!(again.speed_mult, 1.5);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn rupee_cheats_track_live_clamped_external_deltas_without_leaking_to_world() {
        use crate::albw_world::{clear_external_wallet_delta, World, WorldChange};

        let (mut memory, _, _) = test_memory();
        let player_block = memory.phys.allocate(MemoryRegion::Base, 0x1000).unwrap();
        let player_ptr = 0x0892_0000;
        memory.map(player_ptr, player_block.addr, 0x1000, Permission::RW, MemoryState::Private);
        let world_block_phys = memory.phys.allocate(MemoryRegion::Base, 0x1_0000).unwrap();
        let world_block = 0x0893_0000;
        memory.map(world_block, world_block_phys.addr, 0x1_0000, Permission::RW, MemoryState::Private);

        assert!(write_u32(&mut memory, HEAP + 0x1000 + OFF_PLAYER_FROM_SINGLETON, player_ptr));
        assert!(write_u32(&mut memory, player_ptr + OFF_PLAYER_ACTION, HEAP + 0x6000));
        assert!(write_u16(&mut memory, player_ptr + OFF_PLAYER_RUPEES, 9850));
        assert!(write_u8(&mut memory, player_ptr + OFF_PLAYER_HEALTH, 8));
        assert!(write_u8(&mut memory, player_ptr + OFF_PLAYER_MAX_HEALTH, 20));
        assert!(write_u32(&mut memory, SCRATCH_HEARTBEAT, 10));

        let mut world = World::default();
        world.attach(&mut memory, world_block, true);
        let stale = AlbwSnapshot::read(&mut memory);
        assert_eq!((stale.player_ptr, stale.rupees), (player_ptr, 9850));
        assert!(world.frame(&mut memory, &stale, 1, &[]).is_empty());

        let tools = AlbwEnhancements::default();
        assert!(tools.add_rupees(&mut memory, &stale, 100));
        assert!(tools.add_rupees(&mut memory, &stale, 100));
        assert_eq!(read_u16(&mut memory, player_ptr + OFF_PLAYER_RUPEES), Some(MAX_RUPEES));

        assert!(write_u32(&mut memory, SCRATCH_HEARTBEAT, 11));
        let after_add = AlbwSnapshot::read(&mut memory);
        assert!(world.frame(&mut memory, &after_add, 1, &[]).is_empty());

        assert!(tools.set_rupees(&mut memory, &stale, 500));
        assert_eq!(read_u16(&mut memory, player_ptr + OFF_PLAYER_RUPEES), Some(500));
        assert!(write_u16(&mut memory, player_ptr + OFF_PLAYER_RUPEES, 505));
        assert!(write_u32(&mut memory, SCRATCH_HEARTBEAT, 12));
        let after_set = AlbwSnapshot::read(&mut memory);
        assert_eq!(world.frame(&mut memory, &after_set, 1, &[]), vec![WorldChange::Wallet { delta: 5 }]);
        clear_external_wallet_delta(player_ptr);
    }
}
