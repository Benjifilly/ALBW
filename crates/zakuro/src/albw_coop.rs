//! Co-op for The Legend of Zelda: A Link Between Worlds (EUR): every
//! player's Link drawn in the others' games, as another Link in their world.
//!
//! Each frame ALBW reads its own Link, where he is, his two animations and
//! where they are, the final transform of his model and his gear, and sends
//! it to the room 30 times a second. What came from the others goes, a
//! little behind and smoothed, into the mailbox the native hook of
//! Player::updateModel draws their Links from (see overrides/albw_hooks.c).
//! The packets carry no address of the game's.

use std::collections::{HashMap, HashSet, VecDeque};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use zakuro_common::memory_map::FCRAM_PADDR;
use zakuro_core::memory::{MemoryRegion, MemoryState, Permission};
use zakuro_core::room::{Connection, Mac};

use crate::albw_bump::{Bump, Other};
use crate::albw_dye;
use crate::albw_life::{write_control, Life, Lives, Mate, Notice, HOOK_LIFE};
use crate::albw_native::{is_heap_ptr, read_f32, read_u16, read_u32, read_u8, write_f32, write_u16, write_u32, AlbwSnapshot, PositionAnchor};
use crate::albw_world::{World, WorldEvent, COOP_WORLD_BLOCK, HOOK_WORLD, WORLD_MAGIC, WORLD_NAME, WORLD_SIZE};
use crate::settings::LinkColour;
use crate::Memory;

/// the mailbox, in the padding after the game's data, shared with the hook.
pub const COOP_BASE: u32 = 0x007A_FB00;
/// changed with each layout of the mailbox, so that a hook built for
/// another leaves it alone.
pub const COOP_MAGIC: u32 = u32::from_le_bytes(*b"FCP7");
/// the look the player's own Link wears, all ones for the game's own.
pub const COOP_LOCAL_COLOUR: u32 = COOP_BASE + 0x04;
pub const COOP_SLOT_CALLS: u32 = 0x007A_FCF0;
pub const COOP_FRAME_CALLS: u32 = 0x007A_FCF8;
pub const SCRATCH_UPDATE_CALLS: u32 = 0x007A_FD08;
pub const SCRATCH_COLOUR_CALLS: u32 = 0x007A_FD0C;
const PTR_RENDERER: u32 = 0x0070_B960;
const PTR_EFX_MGR: u32 = 0x0070_A500;
/// the 512 KiB linear-memory block and guest ExpHeap for remote held items.
pub const COOP_HELD_HEAP_BLOCK: u32 = COOP_BASE + 0x18;
pub const COOP_HELD_HEAP: u32 = COOP_BASE + 0x1C;
const HELD_HEAP_SIZE: u32 = 0x0008_0000;
const HELD_HEAP_MAGIC: [u8; 8] = *b"FRESCHLD";
const HELD_HEAP_NAME: &[u8] = b"fresc_held\0";
/// the 1 MiB linear-memory block and private EFLK state for remote attack VFX.
pub const COOP_EFX_HEAP_BLOCK: u32 = 0x007A_FF44;
pub const COOP_EFX_HEAP: u32 = 0x007A_FF48;
pub const COOP_EFX_TX: u32 = 0x007A_FF4C;
pub const COOP_EFX_RETIRED: u32 = 0x007A_FF50;
#[allow(dead_code)]
pub const COOP_EFX_RETIRED_HB: u32 = 0x007A_FF54;
#[allow(dead_code)]
pub const COOP_EFX_MGR_PRIVATE: u32 = 0x007A_FF58;
#[allow(dead_code)]
pub const COOP_EFX_MGR_SRC: u32 = 0x007A_FF5C;
pub const COOP_EFX_RING_HEAD: u32 = 0x007A_FF60;
#[allow(dead_code)]
pub const COOP_EFX_BANK0: u32 = 0x007A_FF64;
#[allow(dead_code)]
pub const COOP_EFX_PARSER0: u32 = 0x007A_FF6C;
pub const COOP_EFX_ACTIVE_CNT: u32 = 0x007A_FF74;
pub const COOP_EFX_BANK_STATUS: u32 = 0x007A_FF78;
const EFX_HEAP_SIZE: u32 = 0x0010_0000;
const EFX_HEAP_MAGIC: [u8; 8] = *b"FRESCEFX";
const EFX_HEAP_NAME: &[u8] = b"fresc_efx\0";
const EFX_BANKS: usize = 32;
const EFX_MAX_ACTIVE: usize = 32;
const EFX_RING_CAP: usize = 64;
const SND_CAP_CAP: usize = 64;
const SND_PLAY_CAP: usize = 32;
const EFX_HDR_SND_CAP_HEAD: u32 = 0x0038;
const EFX_HDR_SND_PLAY_HEAD: u32 = 0x003C;
#[allow(dead_code)]
const EFX_HDR_SND_PLAY_DONE: u32 = 0x0040;
const EFX_HDR_SND_PLAYED: u32 = 0x0044;
const EFX_HDR_SND_CAPTURED: u32 = 0x0048;
const EFX_OFF_BANK_INFO: u32 = 0x0200;
const EFX_OFF_ACTIVES: u32 = 0x2200;
const EFX_OFF_TX_A: u32 = 0x2600;
const EFX_OFF_TX_B: u32 = 0x3400;
const EFX_OFF_RING: u32 = 0x4200;
const EFX_OFF_SND_CAP: u32 = 0x6A00;
const EFX_OFF_SND_PLAY: u32 = 0x8A00;
const EFX_OFF_HEAP_START: u32 = 0xB000;
const EFX_TX_ACTIVE: u32 = 0x00;
const EFX_TX_COURSE: u32 = 0x04;
const EFX_TX_STAGE: u32 = 0x08;
const EFX_TX_COUNT: u32 = 0x0C;
const EFX_TX_HDR_SIZE: u32 = 0x40;
const EFX_REC_SIZE: u32 = 0x68;
const EFX_REC_UID: u32 = 0x00;
const EFX_REC_KIND: u32 = 0x04;
const EFX_REC_FLAGS: u32 = 0x08;
const EFX_REC_SELECTORS: u32 = 0x0C;
const EFX_REC_MATRIX: u32 = 0x18;
const EFX_REC_NAME: u32 = 0x48;
const EFX_ACT_SIZE: u32 = 0x20;
const EFX_ACT_UID: u32 = 0x00;
const EFX_ACT_STATUS: u32 = 0x18;
const EFX_INFO_SIZE: u32 = 0x80;
const EFX_INFO_READY: u32 = 0x00;
const EFX_INFO_MGR_SRC: u32 = 0x04;
const EFX_INFO_HDR_VA: u32 = 0x08;
const EFX_INFO_RAW_SIZE: u32 = 0x0C;
const EFX_INFO_CONTEXT: u32 = 0x10;
const EFX_INFO_PREFIX: u32 = 0x1C;
const EFX_INFO_COUNTS: u32 = 0x3C;
const EFX_INFO_NAME: u32 = 0x58;
const EFX_RING_STRIDE: u32 = 0xA0;
const EFX_RING_SEQ: u32 = 0x00;
const EFX_RING_ACTOR: u32 = 0x04;
const EFX_RING_ACTOR_KIND: u32 = 0x08;
const EFX_RING_ACTOR_HANDLE: u32 = 0x0C;
const EFX_RING_BANK: u32 = 0x10;
const EFX_RING_INSTANCE: u32 = 0x14;
const EFX_RING_GEN: u32 = 0x18;
const EFX_RING_CORE: u32 = 0x1C;
const EFX_RING_CORE_GEN: u32 = 0x20;
#[allow(dead_code)]
const EFX_RING_HAS_MAT: u32 = 0x24;
const EFX_RING_SELECTORS: u32 = 0x28;
const EFX_RING_MATRIX: u32 = 0x34;
const EFX_RING_BANK_NAME: u32 = 0x64;
const EFX_RING_NAME: u32 = 0x80;
const SND_CAP_STRIDE: u32 = 0x80;
const SND_CAP_SEQ: u32 = 0x00;
const SND_CAP_ACTOR: u32 = 0x04;
const SND_CAP_ACTOR_KIND: u32 = 0x08;
const SND_CAP_ACTOR_HANDLE: u32 = 0x0C;
const SND_CAP_FLAGS: u32 = 0x10;
const SND_CAP_POS: u32 = 0x14;
const SND_CAP_NAME: u32 = 0x20;
const SND_PLAY_STRIDE: u32 = 0x80;
const SND_PLAY_SEQ: u32 = 0x00;
const SND_PLAY_POS: u32 = 0x04;
const SND_PLAY_NAME: u32 = 0x10;
const OFF_ACTOR_COMP: u32 = 0x324;
const OFF_ACTOR_EFLK: u32 = 0x344;
const MAX_EFFECT_EVENTS: usize = 24;
const MAX_SOUND_EVENTS: usize = 24;
const RECENT_DIAG_CAP: usize = 32;

const _: () = assert!(EFX_OFF_BANK_INFO + (EFX_BANKS as u32) * EFX_INFO_SIZE <= 0x1200);
const _: () = assert!(EFX_OFF_ACTIVES + (EFX_MAX_ACTIVE as u32) * EFX_ACT_SIZE <= EFX_OFF_TX_A);
const _: () = assert!(EFX_OFF_TX_A + EFX_TX_HDR_SIZE + (EFX_MAX_ACTIVE as u32) * EFX_REC_SIZE <= EFX_OFF_TX_B);
const _: () = assert!(EFX_OFF_TX_B + EFX_TX_HDR_SIZE + (EFX_MAX_ACTIVE as u32) * EFX_REC_SIZE <= EFX_OFF_RING);
const _: () = assert!(EFX_OFF_RING + (EFX_RING_CAP as u32) * EFX_RING_STRIDE <= EFX_OFF_SND_CAP);
const _: () = assert!(EFX_OFF_SND_CAP + (SND_CAP_CAP as u32) * SND_CAP_STRIDE <= EFX_OFF_SND_PLAY);
const _: () = assert!(EFX_OFF_SND_PLAY + (SND_PLAY_CAP as u32) * SND_PLAY_STRIDE <= 0x9A00);
const _: () = assert!(EFX_OFF_HEAP_START < EFX_HEAP_SIZE);
/// the Links of the others drawn at once.
pub const SLOTS: usize = 2;
const SLOT_BASE: u32 = COOP_BASE + 0x20;
const SLOT_SIZE: u32 = 0xD8;
/// the hook's version that draws the others.
pub const HOOK_COOP: u32 = 7;
pub const HOOK_BOMB_HIT: u32 = 15;
const WLD_BOMB_HIT: u32 = 0x3540;
const BOMB_HIT_REQ_SEQ: u32 = WLD_BOMB_HIT;
const BOMB_HIT_DIR: u32 = WLD_BOMB_HIT + 0x08;
const BOMB_HIT_APPLIED: u32 = WLD_BOMB_HIT + 0x14;
const BOMB_RADIUS_LV1: f32 = 2.0;
const BOMB_RADIUS_LV2: f32 = 3.0;
const BOMB_RADIUS_BIG: f32 = 3.5;

/// what the others hold, sword then shield, each slot's after the warp's
/// scratch, see albw_eur.h.
const HELD_BASE: u32 = 0x007A_FD40;
const HELD_SLOT_SIZE: u32 = 0xC0;
const HELD_SIZE: u32 = 0x60;
const HELD_WANTED: u32 = 0x00;
const HELD_VARIANT: u32 = 0x04;
const HELD_CHAIN: u32 = 0x08;
const HELD_MATRIX: u32 = 0x18;
const HELD_SCALE: u32 = 0x48;
const HELD_STATUS: u32 = 0x5C;
/// where the hook writes the description of a model it builds.
#[cfg(test)]
const HELD_DESCRIPTOR: u32 = 0x007A_FEC0;
/// the vtable of the models the game holds a sword or shield in.
const G3D_VTABLE: u32 = 0x006E_BEF0;
/// the Player's sword and shield, and the models each can be.
const HELD_KINDS: [(u32, &[&str]); 2] = [(0x630, &["SwordA", "SwordB", "SwordC", "SwordD"]), (0x658, &["ShieldA", "ShieldB"])];

/// slot offsets, see albw_eur.h.
const SLOT_ENABLED: u32 = 0x00;
const SLOT_LEASE: u32 = 0x04;
const SLOT_COURSE: u32 = 0x08;
const SLOT_STAGE: u32 = 0x0C;
/// the model the hook built for that Link, BODY_VTABLE.
const SLOT_MODEL: u32 = 0x10;
const SLOT_STATUS: u32 = 0x20;
const SLOT_POSITION: u32 = 0x24;
const SLOT_YAW: u32 = 0x30;
const SLOT_COLOUR: u32 = 0x34;
const SLOT_ANIMATIONS: u32 = 0x38;
const SLOT_TRANSITIONS: u32 = 0x3C;
const SLOT_SCALE: u32 = 0x40;
const SLOT_SEQUENCE: u32 = 0x4C;
const SLOT_VISUAL: u32 = 0x54;
const SLOT_GEAR: u32 = 0x58;
const SLOT_MATRIX: u32 = 0x70;
const SLOT_FINAL_SCALE: u32 = 0xA0;
const SLOT_LAYERS: u32 = 0xAC;
/// a word kept at zero, the flag the hook places a Link with: not merged.
const SLOT_ZERO: u32 = 0xD4;
const COOP_SLOT_ANIM_SEQ_BASE: u32 = 0x007A_FF24;
const COOP_SLOT_ANIM_APPLIED_BASE: u32 = 0x007A_FF34;

/// players speaking another version of the co-op do not see each other.
const PROTOCOL: u16 = 17;
/// a peer's paintings kept, a little more than the playback delay.
const PAINTINGS_KEPT: usize = 24;
/// a push heard holds this many frames, packets come every frame or two.
const PUSH_HOLD: u32 = 3;
const MAX_WORLD_EVENTS: usize = 16;
const SEND_KEEPALIVE: Duration = Duration::from_millis(33);
const SEND_MIN_GAP_60HZ: Duration = Duration::from_millis(7);
const SEND_MIN_GAP_30HZ: Duration = Duration::from_millis(20);
/// how far behind in sender frames the others are drawn, so jitter up to ~40 ms settles before playback.
const TARGET_DELAY_FRAMES: f64 = 6.0;
const DEADBAND_FRAMES: f64 = 0.75;
const MAX_CLOCK_ADJUST: f64 = 0.049;
const MAX_EXTRAPOLATE_FRAMES: f64 = 3.0;
const CLOCK_RESYNC_FRAMES: f64 = 60.0;
/// a player not heard from for this long is gone.
const SILENT: Duration = Duration::from_secs(3);
/// frames the hook keeps drawing a Link with nothing new.
const LEASE: u32 = 30;
/// the vtable of Link's model, Player+600.
const BODY_VTABLE: u32 = 0x006D_A424;
const ANIMATIONS: u16 = 176;
const NO_ANIMATION: u16 = 0xFFFF;

/// one animation of a model and where it is.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Layer {
    pub index: u32,
    pub frame: f32,
    pub previous: f32,
    pub rate: f32,
    pub length: f32,
    pub weight: f32,
    pub fade_step: f32,
    pub fade_frames: u16,
}

/// per-frame animation transition captured on the sender and applied on the receiver at the exact playback frame.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct AnimEvent {
    pub id: u32,
    pub frame: u32,
    pub layer: u8,
    pub index: u16,
    pub fade: u16,
    pub start_frame: f32,
    pub weight: f32,
}

impl AnimEvent {
    fn sane(&self) -> bool {
        self.layer < 2
            && (self.index < ANIMATIONS || self.index == NO_ANIMATION)
            && self.fade <= 60
            && self.start_frame.is_finite()
            && self.start_frame.abs() <= 10_000.0
            && self.weight.is_finite()
            && (0.0..=1.0).contains(&self.weight)
    }
}

/// how a Link looks: his gear, his model's final transform and where his
/// animations are.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Visual {
    /// Root visibility is independent of the sword and shield mesh bits.
    #[serde(skip)] // optional packet trailer, see Packet::encode
    pub hidden: bool,
    pub sword: u32,
    pub sword_visible: bool,
    pub shield: u32,
    pub shield_visible: bool,
    pub gloves: u32,
    pub boots: bool,
    /// merged into a wall, which the others do not draw yet.
    pub merged: bool,
    pub scale: [f32; 3],
    pub matrix: [f32; 12],
    pub layers: [Option<Layer>; 2],
    /// the sword and the shield in his hands, models apart from his own.
    pub held: [Option<Held>; 2],
    /// where he turns his head.
    pub look: Option<Look>,
}

/// where Link turns his head. the game asks it of his model every frame
/// (body +CA, +CD to turn it at once), with the point to look at (+D0: a
/// sign, the weathervane, someone near) and how fast and how far (+11C).
/// his model's joint callback turns the head from these, smoothly; the
/// companion's model has the same callback and is given the same request.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Look {
    pub active: bool,
    pub snap: bool,
    pub target: [f32; 3],
    pub pace: [f32; 2],
}

impl Look {
    fn sane(&self) -> bool {
        self.target.iter().all(|v| v.is_finite() && v.abs() <= 1e6) && self.pace.iter().all(|v| v.is_finite() && (0.0..=16.0).contains(v))
    }
}

/// the body fields of the head's request, see Look.
const BODY_LOOK_ACTIVE: u32 = 0xCA;
const BODY_LOOK_MADE: u32 = 0xCB;
const BODY_LOOK_SNAP: u32 = 0xCD;
const BODY_LOOK_TARGET: u32 = 0xD0;
const BODY_LOOK_PACE: u32 = 0x11C;
/// the way the body faces, which the head's turn is measured from.
const BODY_FACING: u32 = 0x124;

fn read_look(memory: &mut Memory, model: u32) -> Option<Look> {
    let flag = |memory: &mut Memory, at: u32| read_u8(memory, model + at).filter(|&v| v <= 1).map(|v| v == 1);
    let look = Look {
        active: flag(memory, BODY_LOOK_ACTIVE)?,
        snap: flag(memory, BODY_LOOK_SNAP)?,
        target: read_f32s::<3>(memory, model + BODY_LOOK_TARGET)?,
        pace: read_f32s::<2>(memory, model + BODY_LOOK_PACE)?,
    };
    look.sane().then_some(look)
}

/// hands the companion's model the head's request as the game makes it of
/// the player's own (the function at 0x28C948 does the same), facing the way
/// he is placed; none sends the head back to rest.
fn write_look(memory: &mut Memory, model: u32, look: Option<Look>, yaw: u32) {
    if !is_heap_ptr(model) || read_u32(memory, model) != Some(BODY_VTABLE) {
        return;
    }
    let Some(look) = look else {
        let _ = crate::albw_native::write_u8(memory, model + BODY_LOOK_ACTIVE, 0);
        let _ = crate::albw_native::write_u8(memory, model + BODY_LOOK_SNAP, 0);
        return;
    };
    let floats = |memory: &mut Memory, at: u32, values: &[f32]| values.iter().enumerate().all(|(i, &value)| write_f32(memory, model + at + i as u32 * 4, value));
    if floats(memory, BODY_LOOK_TARGET, &look.target) && floats(memory, BODY_LOOK_PACE, &look.pace) && write_u32(memory, model + BODY_FACING, yaw) {
        let _ = crate::albw_native::write_u8(memory, model + BODY_LOOK_SNAP, look.snap as u8);
        let _ = crate::albw_native::write_u8(memory, model + BODY_LOOK_ACTIVE, look.active as u8);
        if look.active {
            let _ = crate::albw_native::write_u8(memory, model + BODY_LOOK_MADE, 1);
        }
    }
}

/// a sword or shield a Link holds: which one, whether it shows, and the
/// final transform of its model.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Held {
    pub variant: u8,
    pub shown: bool,
    pub matrix: [f32; 12],
    pub scale: [f32; 3],
}

/// where a Link is and what he does.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Pose {
    pub course: u8,
    pub stage: u32,
    /// the entrance he came in by, for the others to come the same way.
    pub entrance: u16,
    /// the floor he is on in a dungeon, as its map numbers them.
    pub floor: Option<i16>,
    pub position: [f32; 3],
    pub yaw: u32,
    pub animations: [u16; 2],
    pub transitions: [u16; 2],
    pub visual: Option<Visual>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EffectState {
    pub sid: u32,
    pub bank: String,
    pub name: String,
    pub selectors: [u32; 3],
    pub matrix: [f32; 12],
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EffectEvent {
    pub id: u32,
    pub frame: u32,
    pub sid: u32,
    pub bank: String,
    pub name: String,
    pub selectors: [u32; 3],
    pub matrix: [f32; 12],
    pub once: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SoundEvent {
    pub id: u32,
    pub frame: u32,
    pub pos: [f32; 3],
    pub name: String,
}

fn valid_efx_ident(name: &str, max_len: usize) -> bool {
    !name.is_empty() && name.len() < max_len && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

fn selectors_sane(selectors: &[u32; 3]) -> bool {
    selectors.iter().all(|&s| s <= 256 || s == u32::MAX)
}

fn efx_matrix_sane(matrix: &[f32; 12]) -> bool {
    matrix.iter().enumerate().all(|(i, value)| value.is_finite() && value.abs() <= if i % 4 == 3 { 1e6 } else { 16.0 })
}

fn resolve_unwound_eflk_instance(
    memory: &mut Memory,
    bank: u32,
    name: &str,
    already_live: &HashMap<(u32, u32), LocalEfxEntry>,
) -> Option<(u32, u32, u32, u32)> {
    if !is_heap_ptr(bank) {
        return None;
    }
    let sentinel = bank.wrapping_add(0x44);
    let mut node = read_u32(memory, sentinel)?;
    let count = read_u32(memory, bank + 0x4C).unwrap_or(0).min(32);
    let offset = read_u32(memory, bank + 0x50).unwrap_or(0);
    if offset > 0x40 {
        return None;
    }
    for _ in 0..count {
        if !is_heap_ptr(node) || node == sentinel {
            break;
        }
        let next = read_u32(memory, node).unwrap_or(0);
        let inst = node.wrapping_sub(offset);
        if is_heap_ptr(inst) && read_u32(memory, inst + 0x18) == Some(bank) {
            let gen = read_u32(memory, inst + 0x1C).unwrap_or(0);
            let flags = read_u32(memory, inst + 0x3C).unwrap_or(8);
            if gen != 0 && (flags & 8) == 0 && !already_live.contains_key(&(inst, gen)) {
                let res = read_u32(memory, inst + 0x08).unwrap_or(0);
                let cname_ptr = if is_heap_ptr(res) || (0x0010_0000..0x007B_0000).contains(&res) {
                    read_u32(memory, res + 4).unwrap_or(0)
                } else {
                    0
                };
                if cname_ptr != 0 && read_cstr(memory, cname_ptr, 32).as_deref() == Some(name) {
                    let core = read_u32(memory, inst + 0x20).unwrap_or(0);
                    let core_gen = read_u32(memory, inst + 0x24).unwrap_or(0);
                    return Some((inst, gen, core, core_gen));
                }
            }
        }
        node = next;
    }
    None
}

fn sound_allowed(name: &str) -> bool {
    if !valid_efx_ident(name, 64) {
        return false;
    }
    const EXCLUDED_PREFIXES: &[&str] = &[
        "SE_SYS_",
        "SE_UI_",
        "SE_MENU_",
        "SE_MSG_",
        "SE_BGM_",
        "BGM_",
        "STRM_",
        "SE_HEART_ALERT",
        "SE_PL_HEART_ALERT",
        "SE_LOW_HP",
        "SE_RUPEE_",
        "SE_GET_",
        "SE_ITEM_GET",
        "SE_EVENT_",
        "SE_MAP_",
        "SE_CAMERA_",
        "SE_PAUSE_",
        "SE_TEXT_",
    ];
    !EXCLUDED_PREFIXES.iter().any(|prefix| name.starts_with(prefix))
}

impl EffectState {
    fn sane(&self) -> bool {
        self.sid != 0 && valid_efx_ident(&self.bank, 28) && valid_efx_ident(&self.name, 32) && selectors_sane(&self.selectors) && efx_matrix_sane(&self.matrix)
    }
}

impl EffectEvent {
    fn sane(&self) -> bool {
        self.id != 0 && self.sid != 0 && valid_efx_ident(&self.bank, 28) && valid_efx_ident(&self.name, 32) && selectors_sane(&self.selectors) && efx_matrix_sane(&self.matrix)
    }
}

impl SoundEvent {
    fn sane(&self) -> bool {
        self.id != 0 && sound_allowed(&self.name) && self.pos.iter().all(|v| v.is_finite() && v.abs() <= 1e6)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct BossArena {
    pub course: u8,
    pub stage: u32,
    pub entrance: u16,
    pub boss_kind: u16,
}

impl BossArena {
    pub fn sane(&self) -> bool {
        self.course <= 32 && self.stage <= 100 && crate::albw_enemy::is_boss_kind(self.boss_kind)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct BossInvite {
    pub peer: Mac,
    pub arena: BossArena,
}

/// what a player sends the others.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Packet {
    pub protocol: u16,
    pub program: u64,
    pub sequence: u32,
    pub frame: u32,
    pub sender_tag: u32,
    pub colour: u8,
    /// none in the menus, on the title, or between two scenes.
    pub pose: Option<Pose>,
    pub anim_events: Vec<AnimEvent>,
    pub anim_acks: Vec<(u32, u32)>,
    pub effects: Vec<EffectState>,
    pub effect_events: Vec<EffectEvent>,
    pub effect_acks: Vec<(u32, u32)>,
    pub sound_events: Vec<SoundEvent>,
    pub sound_acks: Vec<(u32, u32)>,
    /// what changed in the sender's world, sent until acked.
    pub world_events: Vec<WorldEvent>,
    pub world_acks: Vec<(u32, u32)>,
    /// the sender's rupees, the group's wallet, while his Link is in play.
    pub wallet: Option<u16>,
    /// the Links the sender's walks into, by their tag, and the step each
    /// takes for it a frame.
    pub pushes: Vec<(u32, [f32; 2])>,
    /// standing, fallen or spectating, see albw_life.
    pub life: u8,
    /// the weathervanes the sender activated.
    pub revive: u32,
    /// the sender's Link as a painting on a wall, see albw_wall.
    pub painting: Option<crate::albw_wall::WallState>,
    /// enemy poses in the sender's room, see albw_enemy.
    pub enemies: Vec<crate::albw_enemy::EnemyPose>,
    /// visible extra held tools (bow, hammer, rods, hookshot...), see albw_item.
    pub tools: Vec<crate::albw_item::HeldTool>,
    /// active cosmetic projectiles and carried objects owned by the sender, see albw_item.
    pub projectiles: Vec<crate::albw_item::ProjectilePose>,
    /// pushable statues currently moved by the sender in their room.
    pub push_blocks: Vec<crate::albw_world::PushBlockPose>,
    /// active boss fight room the sender is currently fighting in.
    pub boss_arena: Option<BossArena>,
}

impl Packet {
    pub fn encode(&self) -> Vec<u8> {
        let Ok(mut bytes) = postcard::to_allocvec(self) else { return Vec::new() };
        // Keep the original postcard prefix byte-for-byte readable by v0.2.
        // FX1 follows projectile order and never carries guest addresses.
        let hidden = self.pose.and_then(|pose| pose.visual).is_some_and(|v| v.hidden);
        if hidden || self.projectiles.iter().any(|p| p.flame.is_some()) {
            bytes.extend_from_slice(b"FX1");
            bytes.push(u8::from(hidden));
            for p in &self.projectiles {
                if p.kind == crate::albw_item::KIND_FIRE_PILLAR {
                    let mut buf = [0; 13];
                    let Ok(track) = postcard::to_slice(&p.flame, &mut buf) else { return Vec::new() };
                    bytes.extend_from_slice(track);
                }
            }
        }
        bytes
    }

    /// a packet of this co-op for this game, none for anything else.
    pub fn decode(bytes: &[u8], program: u64) -> Option<Packet> {
        let (mut packet, tail) = postcard::take_from_bytes::<Packet>(bytes).ok()?;
        if let Some(fx) = tail.strip_prefix(b"FX1") {
            let (hidden, mut rest) = postcard::take_from_bytes::<bool>(fx).ok()?;
            if hidden {
                packet.pose.as_mut()?.visual.as_mut()?.hidden = true;
            }
            for p in &mut packet.projectiles {
                if p.kind == crate::albw_item::KIND_FIRE_PILLAR {
                    (p.flame, rest) = postcard::take_from_bytes(rest).ok()?;
                }
            }
            if !rest.is_empty() {
                return None;
            }
        }
        (packet.protocol == PROTOCOL
            && packet.program == program
            && packet.anim_events.len() <= 32
            && packet.anim_acks.len() <= 8
            && packet.effects.len() <= EFX_MAX_ACTIVE
            && packet.effect_events.len() <= MAX_EFFECT_EVENTS
            && packet.effect_acks.len() <= 8
            && packet.sound_events.len() <= MAX_SOUND_EVENTS
            && packet.sound_acks.len() <= 8
            && packet.world_events.len() <= MAX_WORLD_EVENTS
            && packet.world_acks.len() <= 8
            && packet.wallet.is_none_or(|wallet| wallet <= 9999)
            && Life::from_wire(packet.life).is_some()
            && packet.pushes.len() <= 4
            && packet.pushes.iter().all(|(_, step)| step.iter().all(|v| v.is_finite() && v.abs() <= crate::albw_bump::PUSH_MOST * 2.0))
            && packet.enemies.len() <= crate::albw_enemy::MAX_ENEMY_POSES
            && packet.tools.len() <= crate::albw_item::MAX_HELD_TOOLS
            && packet.projectiles.len() <= crate::albw_item::MAX_PROJECTILES
            && packet.push_blocks.len() <= crate::albw_world::MAX_PUSH_BLOCKS)
            .then_some(packet)
            .filter(|packet| {
                packet.pose.is_none_or(|pose| pose.sane())
                    && packet.painting.as_ref().is_none_or(|painting| painting.sane())
                    && packet.anim_events.iter().all(|event| event.sane())
                    && packet.effects.iter().all(|effect| effect.sane())
                    && packet.effect_events.iter().all(|event| event.sane())
                    && packet.sound_events.iter().all(|event| event.sane())
                    && packet.world_events.iter().all(|event| event.sane())
                    && packet.enemies.iter().all(|pose| pose.sane())
                    && packet.tools.iter().all(|tool| tool.sane())
                    && packet.projectiles.iter().all(|proj| proj.sane())
                    && packet.push_blocks.iter().all(|blk| blk.sane())
                    && packet.boss_arena.is_none_or(|arena| arena.sane())
            })
    }
}

impl Pose {
    /// numbers the hook can be given.
    fn sane(&self) -> bool {
        let finite = |values: &[f32], bound: f32| values.iter().all(|value| value.is_finite() && value.abs() <= bound);
        let animation = |index: u16| index < ANIMATIONS || index == NO_ANIMATION;
        finite(&self.position, 1e6)
            && self.floor.is_none_or(|floor| (-16..=32).contains(&floor))
            && self.animations.iter().all(|&index| animation(index))
            && self.transitions.iter().all(|&frames| frames <= 60)
            && self.visual.is_none_or(|visual| {
                transform_sane(&visual.matrix, &visual.scale)
                    && visual.sword <= 4
                    && visual.shield <= 2
                    && visual.gloves <= 3
                    && visual.layers.iter().flatten().all(|layer| {
                        layer.index < ANIMATIONS as u32
                            && finite(&[layer.frame, layer.previous, layer.length], 10_000.0)
                            && finite(&[layer.rate], 32.0)
                            && layer.weight.is_finite()
                            && (0.0..=1.0).contains(&layer.weight)
                            && layer.fade_step.is_finite()
                            && (0.0..=1.0).contains(&layer.fade_step)
                            && layer.fade_frames <= 60
                    })
                    && visual.held.iter().zip(HELD_KINDS).all(|(held, (_, names))| held.is_none_or(|held| (held.variant as usize) < names.len() && transform_sane(&held.matrix, &held.scale)))
                    && visual.look.is_none_or(|look| look.sane())
            })
    }
}

/// a model's transform the hook can be given: a rotation and scale of
/// sensible size, a place within the world.
fn transform_sane(matrix: &[f32; 12], scale: &[f32; 3]) -> bool {
    matrix.iter().enumerate().all(|(i, value)| value.is_finite() && value.abs() <= if i % 4 == 3 { 1e6 } else { 8.0 }) && scale.iter().all(|value| value.is_finite() && value.abs() <= 8.0)
}

/// the player's own Link as the game has him, none while he is not in play.
pub fn read_pose(memory: &mut Memory, snap: &AlbwSnapshot) -> Option<Pose> {
    if !snap.in_game || snap.scene_pending || !snap.position_finite() {
        return None;
    }
    let model = read_u32(memory, snap.player_ptr + 0x600).filter(|&model| is_heap_ptr(model))?;
    if read_u32(memory, model)? != BODY_VTABLE {
        return None;
    }
    let animation = |memory: &mut Memory, offset: u32| read_u16(memory, model + offset).filter(|&index| index < ANIMATIONS).unwrap_or(NO_ANIMATION);
    let animations = [animation(memory, 0x52), animation(memory, 0x72)];
    let (visual, transitions) = match read_visual(memory, snap.player_ptr, model) {
        Some((visual, transitions)) => (Some(visual), transitions),
        None => (None, [0, 0]),
    };
    let floor = crate::albw_map::dungeon(snap.course).then(|| crate::albw_map::local_floor(memory)).flatten();
    let pose = Pose { course: snap.course, stage: snap.stage, entrance: snap.entrance, floor, position: [snap.pos_x, snap.pos_y, snap.pos_z], yaw: snap.yaw_bin, animations, transitions, visual };
    pose.sane().then_some(pose)
}

/// the name of a model resource the game loaded, "SwordA" and the like.
fn resource_name(memory: &mut Memory, resource: u32) -> Option<String> {
    let raw = read_u32(memory, resource + 8).filter(|&raw| is_heap_ptr(raw))?;
    let name = read_u32(memory, raw + 0x84).filter(|&name| is_heap_ptr(name))?;
    let mut text = [0u8; 16];
    memory.read_bytes(name, &mut text);
    let end = text.iter().position(|&byte| byte == 0)?;
    std::str::from_utf8(&text[..end]).ok().map(str::to_owned)
}

/// a model the game holds a sword or shield in, and the resource it shows.
fn held_model(memory: &mut Memory, root: u32) -> Option<u32> {
    if !is_heap_ptr(root) || read_u32(memory, root)? != G3D_VTABLE {
        return None;
    }
    read_u32(memory, root + 0x50).filter(|&resource| is_heap_ptr(resource))
}

/// the sword and the shield in the player's Link's hands.
fn read_held(memory: &mut Memory, player: u32) -> [Option<Held>; 2] {
    std::array::from_fn(|kind| {
        let (offset, names) = HELD_KINDS[kind];
        let wrapper = read_u32(memory, player + offset).filter(|&wrapper| is_heap_ptr(wrapper))?;
        let root = read_u32(memory, wrapper + 4)?;
        let resource = held_model(memory, root)?;
        let name = resource_name(memory, resource)?;
        let variant = names.iter().position(|known| *known == name)? as u8;
        let shown = match read_u8(memory, root + 0x30)? {
            0 => false,
            1 => true,
            _ => return None,
        };
        let held = Held { variant, shown, matrix: read_f32s::<12>(memory, root + 0x80)?, scale: read_f32s::<3>(memory, root + 0x74)? };
        transform_sane(&held.matrix, &held.scale).then_some(held)
    })
}

/// the model of that sword or shield the player's own game loaded, for the
/// hook to build another from; falls back to the closest loaded variant if
/// the peer's upgrade is not yet loaded locally.
fn local_held(memory: &mut Memory, player: u32, kind: usize, variant: u8) -> Option<(u8, [u32; 4])> {
    let (offset, names) = HELD_KINDS[kind];
    if (variant as usize) >= names.len() {
        return None;
    }
    let wrapper = read_u32(memory, player + offset).filter(|&wrapper| is_heap_ptr(wrapper))?;
    let mut loaded: Vec<(u8, [u32; 4])> = Vec::new();
    for index in 0..4u32 {
        let Some(root) = read_u32(memory, wrapper + 0x1C + index * 4) else {
            continue;
        };
        let Some(resource) = held_model(memory, root) else {
            continue;
        };
        let Some(name) = resource_name(memory, resource) else {
            continue;
        };
        if let Some(v) = names.iter().position(|known| *known == name) {
            let entry = (v as u8, [wrapper, index, root, resource]);
            if v as u8 == variant {
                return Some(entry);
            }
            loaded.push(entry);
        }
    }
    loaded
        .into_iter()
        .min_by_key(|&(v, _)| (v > variant, variant.abs_diff(v)))
}

pub(crate) fn read_f32s<const N: usize>(memory: &mut Memory, at: u32) -> Option<[f32; N]> {
    let mut values = [0.0; N];
    for (i, value) in values.iter_mut().enumerate() {
        *value = read_f32(memory, at + i as u32 * 4)?;
    }
    Some(values)
}

/// whether a mesh of a model shows, by its bit in the model's flags.
pub(crate) fn mesh_visible(memory: &mut Memory, root: u32, mesh: u32) -> Option<bool> {
    let flags = read_u32(memory, root + 0x28).filter(|&flags| is_heap_ptr(flags))?;
    let count = read_u32(memory, root + 0x5C)?;
    let table = read_u32(memory, root + 0x64).filter(|&table| is_heap_ptr(table))?;
    if mesh >= count.min(1024) {
        return None;
    }
    let object = read_u32(memory, table + mesh * 4).filter(|&object| is_heap_ptr(object))?;
    let descriptor = read_u32(memory, object + 0x90).filter(|&descriptor| is_heap_ptr(descriptor))?;
    let index = read_u16(memory, descriptor + 4)? as u32;
    let bits = read_u8(memory, flags + index / 8)?;
    Some(bits & (1 << (index % 8)) != 0)
}

fn read_layer_snapshot(memory: &mut Memory, model: u32, layer_index: usize) -> (u16, u16, f32, f32, Option<Layer>) {
    let entry = model + 0x3C + layer_index as u32 * 0x20;
    let cur = read_u16(memory, entry + 0x16).filter(|&index| index < ANIMATIONS).unwrap_or(NO_ANIMATION);
    let Some(animation) = read_u32(memory, model + 0x4C + layer_index as u32 * 0x20).filter(|&animation| is_heap_ptr(animation)) else {
        return (cur, if cur == NO_ANIMATION { 10 } else { 0 }, 0.0, 0.0, None);
    };
    let anim_fade = read_u32(memory, animation + 0x78).filter(|&frames| frames <= 60).unwrap_or(0) as u16;
    let weight = read_f32(memory, animation + 0x88).filter(|w| w.is_finite() && (0.0..=1.0).contains(w)).unwrap_or(0.0);
    let fade_step = read_f32(memory, animation + 0x8C).filter(|s| s.is_finite() && (0.0..=1.0).contains(s)).unwrap_or(0.0);
    let playing = read_u32(memory, animation + 0x0C);
    let active = read_u32(memory, animation + 0x14).filter(|&active| is_heap_ptr(active));
    let stopped = cur == NO_ANIMATION || playing == Some(0);
    let real_fade = if stopped {
        if anim_fade > 0 {
            anim_fade
        } else if fade_step > 0.001 && fade_step < 0.999 {
            (1.0 / fade_step).round().clamp(1.0, 60.0) as u16
        } else {
            10
        }
    } else if anim_fade > 0 {
        anim_fade
    } else if weight > 0.0 && fade_step > 0.001 && fade_step < 0.999 {
        (1.0 / fade_step).round().clamp(1.0, 60.0) as u16
    } else {
        0
    };
    let layer = if let (Some(1), Some(active)) = (playing, active) {
        if let (Some(index), Some([frame, previous, rate, length])) = (read_u32(memory, active), read_f32s::<4>(memory, active + 8)) {
            if index < ANIMATIONS as u32 {
                Some(Layer { index, frame, previous, rate, length, weight, fade_step, fade_frames: real_fade })
            } else {
                None
            }
        } else {
            None
        }
    } else {
        None
    };
    (cur, real_fade, weight, fade_step, layer)
}

/// Link is a painting on a wall.
pub(crate) fn link_merged(memory: &mut Memory, player: u32) -> bool {
    let speed = read_f32(memory, player + 0x5B0).unwrap_or(1.0);
    (0.0..1.0).contains(&speed) && read_u8(memory, player + 0x6BC) == Some(1)
}

/// Link's gear, his model's final transform and his animations' places, and
/// how long each animation's fade lasts.
fn read_visual(memory: &mut Memory, player: u32, model: u32) -> Option<(Visual, [u16; 2])> {
    let root = read_u32(memory, model + 0x10).filter(|&root| is_heap_ptr(root))?;
    let scale = read_f32s::<3>(memory, root + 0x74)?;
    let matrix = read_f32s::<12>(memory, root + 0x80)?;
    let mut layers = [None; 2];
    let mut transitions = [0u16; 2];
    for i in 0..2 {
        let (_, real_fade, _, _, layer) = read_layer_snapshot(memory, model, i);
        transitions[i] = real_fade;
        layers[i] = layer;
    }
    let shield_state = read_u32(memory, model + 0x20).filter(|&state| is_heap_ptr(state)).and_then(|state| read_u32(memory, state + 0x14)).filter(|&state| is_heap_ptr(state));
    let shield = shield_state.and_then(|state| read_f32(memory, state + 8)).filter(|frame| (0.0..=2.0).contains(frame) && frame.fract() == 0.0)? as u32;
    let sword_mesh = read_u32(memory, model + 0xA4)?;
    let shield_mesh = read_u32(memory, model + 0xA8)?;
    let merged = link_merged(memory, player);
    let visual = Visual {
        hidden: read_u8(memory, root + 0x30) == Some(0),
        sword: read_u32(memory, player + 0x434)?.min(4),
        sword_visible: mesh_visible(memory, root, sword_mesh).unwrap_or(true),
        shield,
        shield_visible: mesh_visible(memory, root, shield_mesh).unwrap_or(true),
        gloves: read_u32(memory, player + 0x434 + 0x78)?.min(3),
        boots: read_u32(memory, player + 0x434 + 0x80)? != 0,
        merged,
        scale,
        matrix,
        layers,
        held: read_held(memory, player),
        look: read_look(memory, model),
    };
    Some((visual, transitions))
}

#[derive(Clone, Debug, PartialEq)]
struct Sample {
    frame: u32,
    pose: Option<Pose>,
    effects: Vec<EffectState>,
}

#[derive(Clone, Debug, PartialEq)]
struct ActiveEffect {
    sid: u32,
    bank: String,
    name: String,
    selectors: [u32; 3],
    matrix: [f32; 12],
    spawned_frame: u32,
    seen_in_state: bool,
    finished: bool,
    once: bool,
}

#[derive(Clone, Debug)]
struct LocalEfxEntry {
    sid: u32,
    bank: u32,
    core: u32,
    core_gen: u32,
    bank_name: String,
    name: String,
    selectors: [u32; 3],
    matrix: [f32; 12],
}

#[derive(Clone, Debug, PartialEq)]
struct EflkBankInfo {
    mgr_src: u32,
    hdr_va: u32,
    raw_size: u32,
    context: [u32; 3],
    prefix: [u32; 8],
    counts: [u32; 7],
    name: String,
}

fn push_recent(log: &mut VecDeque<String>, entry: String) {
    log.push_back(entry);
    while log.len() > RECENT_DIAG_CAP {
        log.pop_front();
    }
}

fn read_cstr(memory: &mut Memory, addr: u32, max_len: usize) -> Option<String> {
    if !((0x0010_0000..0x0078_0000).contains(&addr) || is_heap_ptr(addr)) {
        return None;
    }
    let len = max_len.min(64);
    let mut buf = vec![0u8; len];
    memory.read_bytes(addr, &mut buf);
    let end = buf.iter().position(|&b| b == 0)?;
    (end > 0 && buf[..end].iter().all(|b| b.is_ascii_graphic())).then(|| String::from_utf8_lossy(&buf[..end]).into_owned())
}

fn eflk_parser_prefix(hdr_va: u32, counts: &[u32; 7]) -> Option<[u32; 8]> {
    let particles = counts[1];
    let aux = counts[2];
    let names = counts[3];
    let strings = counts[5];
    let selectors = counts[6];
    let defs = hdr_va.checked_add(28)?;
    let binds = defs.checked_add(particles.checked_mul(104)?)?;
    let ntbl = binds.checked_add(particles.checked_mul(selectors)?.checked_mul(4)?)?;
    let extra = ntbl.checked_add(names.checked_mul(20)?)?;
    let tml = extra.checked_add(aux.checked_mul(60)?)?;
    let str_va = hdr_va.checked_add(strings)?;
    Some([hdr_va, hdr_va, defs, binds, extra, ntbl, tml, str_va])
}

fn extract_live_bank_info(memory: &mut Memory, bank: u32, expected_mgr: Option<u32>, allowed_names: &[&str]) -> Option<EflkBankInfo> {
    if !is_heap_ptr(bank) {
        return None;
    }
    let mgr_src = read_u32(memory, bank + 0x08).filter(|&p| is_heap_ptr(p))?;
    if expected_mgr.is_some_and(|exp| exp != mgr_src) {
        return None;
    }
    let wrapper = read_u32(memory, bank + 0x0C).filter(|&p| is_heap_ptr(p))?;
    let parser = read_u32(memory, wrapper + 0x0C).filter(|&p| is_heap_ptr(p))?;
    let name_ptr = read_u32(memory, wrapper + 0x08)?;
    let name = read_cstr(memory, name_ptr, 32)?;
    if !allowed_names.contains(&name.as_str()) {
        return None;
    }
    let mut context = [0u32; 3];
    for (i, w) in context.iter_mut().enumerate() {
        *w = read_u32(memory, wrapper + 0x20 + i as u32 * 4)?;
    }
    let mut prefix = [0u32; 8];
    for (i, w) in prefix.iter_mut().enumerate() {
        *w = read_u32(memory, parser + i as u32 * 4)?;
    }
    let hdr_va = prefix[0];
    if !is_heap_ptr(hdr_va) {
        return None;
    }
    let mut counts = [0u32; 7];
    for (i, w) in counts.iter_mut().enumerate() {
        *w = read_u32(memory, hdr_va + i as u32 * 4)?;
    }
    if counts[0] != 9 || counts[1..4].iter().any(|&v| v > 512) || counts[6] > 64 {
        return None;
    }
    Some(EflkBankInfo { mgr_src, hdr_va, raw_size: 0, context, prefix, counts, name })
}

fn find_eflk_bank(memory: &mut Memory, mgr_src: u32, context: [u32; 3], wanted_names: &[&str]) -> Option<EflkBankInfo> {
    let registry = read_u32(memory, mgr_src + 0x2C).filter(|&p| is_heap_ptr(p))?;
    let count = read_u32(memory, registry + 4).filter(|&c| (1..=64).contains(&c))?;
    let table = read_u32(memory, registry + 8).filter(|&p| is_heap_ptr(p))?;
    for idx in 0..count {
        let Some(archive) = read_u32(memory, table + idx * 4).filter(|&p| is_heap_ptr(p)) else { continue };
        let mut head = [0u8; 16];
        memory.read_bytes(archive, &mut head);
        if &head[..4] != b"eflk" {
            continue;
        }
        let version = u32::from_le_bytes([head[4], head[5], head[6], head[7]]);
        let entries = u32::from_le_bytes([head[8], head[9], head[10], head[11]]);
        let strings = u32::from_le_bytes([head[12], head[13], head[14], head[15]]);
        if version != 9 || entries == 0 || entries > 4096 || strings < 16 + entries * 8 || strings > 0x0080_0000 {
            continue;
        }
        let mut rec_bytes = vec![0u8; entries as usize * 8];
        memory.read_bytes(archive + 16, &mut rec_bytes);
        let records: Vec<(u32, u32)> = rec_bytes
            .chunks_exact(8)
            .map(|c| (u32::from_le_bytes([c[0], c[1], c[2], c[3]]), u32::from_le_bytes([c[4], c[5], c[6], c[7]])))
            .collect();
        for &(offset, label) in &records {
            if label > 0x10_0000 {
                continue;
            }
            let Some(name) = read_cstr(memory, archive + strings + label, 32) else { continue };
            if !wanted_names.contains(&name.as_str()) {
                continue;
            }
            let mut boundaries = records.iter().filter_map(|&(at, _)| (at > offset).then_some(at));
            let mut end = boundaries.next();
            for at in boundaries {
                end = Some(end.map_or(at, |cur| cur.min(at)));
            }
            if strings > offset {
                end = Some(end.map_or(strings, |cur| cur.min(strings)));
            }
            let Some(size) = end.and_then(|e| e.checked_sub(offset)) else { continue };
            if !(28..=0x4_0000).contains(&size) {
                continue;
            }
            let hdr_va = archive + offset;
            let mut counts = [0u32; 7];
            for (i, w) in counts.iter_mut().enumerate() {
                *w = read_u32(memory, hdr_va + i as u32 * 4)?;
            }
            if counts[0] != 9 || counts[1..5].iter().any(|&v| v > 512) || counts[6] > 64 || counts[5] < 28 || counts[5] >= size {
                continue;
            }
            let Some(prefix) = eflk_parser_prefix(hdr_va, &counts) else { continue };
            let ntbl = prefix[5];
            if ntbl < hdr_va || ntbl - hdr_va + counts[3] * 20 > counts[5] {
                continue;
            }
            let mut parsed = true;
            let mut valid = true;
            for j in 0..counts[3] {
                let Some(rel) = read_u32(memory, ntbl + j * 20) else {
                    valid = false;
                    break;
                };
                let Some(ptr) = read_u32(memory, ntbl + j * 20 + 4) else {
                    valid = false;
                    break;
                };
                if counts[5] + rel >= size || read_cstr(memory, hdr_va + counts[5] + rel, 64).is_none() {
                    valid = false;
                    break;
                }
                parsed &= ptr == hdr_va + counts[5] + rel;
            }
            if !valid {
                continue;
            }
            return Some(EflkBankInfo {
                mgr_src,
                hdr_va,
                raw_size: if parsed { 0 } else { size },
                context,
                prefix,
                counts,
                name,
            });
        }
    }
    None
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct LocalLayerTrack {
    cur: u16,
    frame: f32,
    rate: f32,
    length: f32,
    weight: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct PeerLayerState {
    index: u16,
    fade: u16,
    event_frame: u32,
    start_frame: f32,
    rate: f32,
    length: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct PendingBombBlast {
    pos: [f32; 3],
    radius: f32,
    frame: u32,
}

fn bomb_blast_radius(bank: &str, name: &str, selectors: [u32; 3]) -> Option<f32> {
    if bank == "ObjBombS" && name == "Bomb" {
        let lv2 = selectors[1] == 1 || (selectors[0] == 1 && selectors[1] == u32::MAX);
        Some(if lv2 { BOMB_RADIUS_LV2 } else { BOMB_RADIUS_LV1 })
    } else if bank == "ObjBombL" && name == "Bomb" {
        Some(BOMB_RADIUS_BIG)
    } else {
        None
    }
}

fn bomb_blast_knockback(player_pos: [f32; 3], blast_pos: [f32; 3], radius: f32) -> Option<[f32; 3]> {
    if !radius.is_finite() || radius <= 0.0 || !player_pos.iter().all(|v| v.is_finite()) || !blast_pos.iter().all(|v| v.is_finite()) {
        return None;
    }
    let dx = player_pos[0] - blast_pos[0];
    let dy = ((player_pos[1] + 0.5 - blast_pos[1]).abs() - 0.5).max(0.0);
    let dz = player_pos[2] - blast_pos[2];
    let dist_sq = dx * dx + dy * dy + dz * dz;
    if dist_sq > radius * radius {
        return None;
    }
    let horiz = dx.hypot(dz);
    if horiz > 1e-3 {
        Some([dx / horiz, 0.0, dz / horiz])
    } else {
        Some([0.0, 0.0, 1.0])
    }
}

/// a player heard from, and his last samples.
struct Peer {
    colour: LinkColour,
    samples: VecDeque<Sample>,
    heard: Instant,
    /// playback position in sender game-frame units.
    play_frame: Option<f64>,
    /// exponentially smoothed buffer lead (latest.frame - play_frame) for clock regulation.
    avg_lead: f64,
    /// true once an empty-buffer run hits the brief extrapolation cap and holds pose.
    held: bool,
    last_arrival: Option<(Instant, u32)>,
    last_delta_ms: f64,
    jitter_ms: f64,
    /// counts the samples whose animations' places the hook still has to
    /// take, see SLOT_SEQUENCE.
    phases: u32,
    last_layers: Option<[Option<Layer>; 2]>,
    sender_tag: Option<u32>,
    last_seen_event_id: u32,
    acked_event_id: u32,
    pending_events: VecDeque<AnimEvent>,
    layer_state: [Option<PeerLayerState>; 2],
    anim_seq: [u32; 2],
    last_seen_effect_id: u32,
    acked_effect_id: u32,
    pending_effect_events: VecDeque<EffectEvent>,
    active_effects: HashMap<u32, ActiveEffect>,
    effect_room: Option<(u8, u32)>,
    last_seen_sound_id: u32,
    acked_sound_id: u32,
    pending_sound_events: VecDeque<SoundEvent>,
    due_sounds: VecDeque<SoundEvent>,
    due_bomb_blasts: VecDeque<PendingBombBlast>,
    last_seen_world_id: u32,
    acked_world_id: u32,
    /// world changes heard and not yet given to the game.
    world_inbox: VecDeque<WorldEvent>,
    /// the room he was last seen in, to tell him the world when he comes.
    world_room: Option<(u8, u32)>,
    /// his rupees, last heard.
    wallet: Option<u16>,
    /// his push on the player's Link and the frame it was heard.
    push: Option<(u32, [f32; 2])>,
    life: Life,
    revive: u32,
    /// his paintings as sent, by his frame, drawn with the pose they came with.
    paintings: VecDeque<(u32, crate::albw_wall::WallState)>,
    /// his visible tools and projectiles, aligned with his playback frame.
    items: VecDeque<(u32, Vec<crate::albw_item::HeldTool>, Vec<crate::albw_item::ProjectilePose>)>,
    boss_arena: Option<BossArena>,
}

/// send cadence over the room: LAN sends every frame (60 Hz), online defaults to 30 Hz.
#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
pub enum CoopSendRate {
    #[default]
    Auto,
    Hz60,
    Hz30,
}

impl CoopSendRate {
    pub fn from_env() -> Self {
        match std::env::var("FRESC_COOP_SEND_HZ").ok().as_deref() {
            Some("60") => Self::Hz60,
            Some("30") => Self::Hz30,
            _ => Self::Auto,
        }
    }

    fn uses_60hz(self, lan: bool) -> bool {
        match self {
            Self::Auto => lan,
            Self::Hz60 => true,
            Self::Hz30 => false,
        }
    }
}

/// what the multiplayer window says of a player in co-op.
#[derive(Debug, Clone, PartialEq)]
pub struct PeerView {
    pub colour: LinkColour,
    pub place: Option<(u8, u32)>,
    /// the slot his Link is drawn from, none while the others take them all.
    pub slot: Option<usize>,
    /// how long ago he was last heard from.
    pub heard: Duration,
}

#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
pub struct CoopDebug {
    /// forces HELD_WANTED = 0 for sword and shield diagnostics.
    pub no_held: bool,
    pub log_diagnostic: bool,
    pub trace_anim: bool,
    pub trace_efx: bool,
    pub trace_world: bool,
    pub trace_prog: bool,
    pub trace_enemy: bool,
}

impl CoopDebug {
    pub fn from_env() -> Self {
        Self {
            no_held: std::env::var_os("FRESC_COOP_NO_HELD").is_some_and(|v| v != "0" && !v.is_empty()),
            log_diagnostic: std::env::var_os("FRESC_LOG_MATCHES").is_some_and(|v| v != "0" && !v.is_empty()),
            trace_anim: std::env::var_os("FRESC_TRACE_ANIM").is_some_and(|v| v != "0" && !v.is_empty()),
            trace_efx: std::env::var_os("FRESC_TRACE_EFX").is_some_and(|v| v != "0" && !v.is_empty()),
            trace_world: std::env::var_os("FRESC_TRACE_WORLD").is_some_and(|v| v != "0" && !v.is_empty()),
            trace_prog: std::env::var_os("FRESC_TRACE_PROG").is_some_and(|v| v != "0" && !v.is_empty()),
            trace_enemy: std::env::var_os("FRESC_TRACE_ENEMY").is_some_and(|v| v != "0" && !v.is_empty()),
        }
    }
}

#[derive(Default, Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct HookCounters {
    pub heartbeat: u32,
    pub update_calls: u32,
    pub frame_calls: u32,
    pub slot_calls: [u32; SLOTS],
    pub colour_calls: u32,
    pub renderer_used: u32,
    pub renderer_cap: u32,
}

#[derive(Default)]
pub struct Coop {
    pub debug: CoopDebug,
    pub send_rate: CoopSendRate,
    peers: HashMap<Mac, Peer>,
    /// the peer each slot draws.
    slots: [Option<Mac>; SLOTS],
    /// the FRESCWAL block of the others' paintings, and what each slot shows.
    wall_block: Option<u32>,
    wall_writers: [crate::albw_wall::WallWriter; SLOTS],
    /// the paintings in their players' colours.
    wall_palette: crate::albw_wall::Palette,
    /// each slot's player drawn as a painting last frame.
    wall_painted: [bool; SLOTS],
    sequence: u32,
    emulated_frame: u32,
    sender_tag: u32,
    next_anim_event_id: u32,
    local_anim: [Option<LocalLayerTrack>; 2],
    pending_anim_events: VecDeque<AnimEvent>,
    next_effect_event_id: u32,
    pending_effect_events: VecDeque<EffectEvent>,
    local_effects: Vec<EffectState>,
    efx_ring_seq: u32,
    local_efx_live: HashMap<(u32, u32), LocalEfxEntry>,
    last_bomb_efx_frame: u32,
    next_local_efx_sid: u32,
    remote_efx_uids: HashMap<(Mac, u32), u32>,
    next_remote_efx_uid: u32,
    efx_bank_mgr: u32,
    efx_bank_context: [u32; 3],
    efx_bank_slots: HashMap<String, u8>,
    efx_bank_missing: HashSet<String>,
    efx_tx_flip: bool,
    snd_cap_seq: u32,
    snd_play_seq: u32,
    next_sound_event_id: u32,
    pending_sound_events: VecDeque<SoundEvent>,
    snd_recent_sent: HashMap<String, u32>,
    recent_efx: VecDeque<String>,
    recent_sounds: VecDeque<String>,
    last_sent: Option<Instant>,
    /// the last sample sent, sent again while the game waits on its menu.
    last_packet: Option<Vec<u8>>,
    dyes_ready: bool,
    /// said once a game why a held model could not be built.
    told_full: bool,
    traced_play: Option<f64>,
    last_efx_trace: [u32; 4],
    /// the props, drops and bending grass shared with the others.
    world: World,
    next_world_event_id: u32,
    pending_world_events: VecDeque<WorldEvent>,
    last_world_trace: crate::albw_world::WorldCounters,
    /// the players whose wallet this one took, by their tag.
    wallet_aligned: HashSet<u32>,
    /// chests, doors, items and hearts shared with the others.
    progress: crate::albw_prog::Progress,
    /// the players told this one's progress so far, by their tag.
    prog_told: HashSet<u32>,
    last_prog_trace: crate::albw_prog::ProgCounters,
    /// synchronized enemies and bosses in the current room.
    enemies: crate::albw_enemy::Enemies,
    last_enemy_trace: crate::albw_enemy::EnemyCounters,
    /// remote held tools and cosmetic projectiles in FRESCITM.
    items: crate::albw_item::Items,
    /// the Links are solid to each other.
    bump: Bump,
    /// the pushes for the next packet, by tag.
    pushes_out: Vec<(u32, [f32; 2])>,
    /// where the player's Link was moved to after the last frame.
    bumped: Option<(u8, u32, f32, f32)>,
    bump_traced: u32,
    /// standing, fallen or spectating.
    lives: Lives,
    /// a warp after the Link the spectator watches.
    life_warp: Option<PositionAnchor>,
    /// the spectator's game takes no buttons.
    freeze_input: bool,
    /// frames an event has run in the spectator's game, which ALBW moves on.
    spectator_event: Option<u32>,
    life_notices: Vec<Notice>,
    dismissed_boss: Option<(u8, u32)>,
    auto_warped_boss: Option<(u8, u32)>,
    bomb_hit_seq: u32,
    bomb_hits_requested: u32,
    in_room: bool,
}

/// a tag of the player's for a session, other than the last one: two games
/// started alike must not share one, the shared progression tells its steps
/// apart by it.
fn fresh_tag(last: u32) -> u32 {
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0xA5A5_5A5A, |d| d.as_nanos() as u64);
    let mut seed = nanos ^ ((std::process::id() as u64) << 32) ^ 0x4652_4553_4321_0FED;
    seed ^= seed >> 33;
    seed = seed.wrapping_mul(0xFF51_AFD7_ED55_8CCD);
    seed ^= seed >> 33;
    let tag = (seed as u32).max(1);
    if tag == last { tag.wrapping_add(1).max(1) } else { tag }
}

/// opens the mailbox to the hook and gives the player's Link his tunic,
/// every frame: a state loaded brings back the mailbox it was saved with.
fn publish(memory: &mut Memory, colour: albw_dye::Look) {
    let _ = write_u32(memory, COOP_BASE, COOP_MAGIC) && write_u32(memory, COOP_LOCAL_COLOUR, colour.word());
}

fn valid_coop_block(memory: &mut Memory, linear_base: u32, block: u32, size: u32, magic_bytes: &[u8; 8]) -> bool {
    if block < linear_base || !block.is_multiple_of(0x1000) {
        return false;
    }
    let Some(mapping) = memory.mapping_at(block).copied() else { return false };
    if mapping.state != MemoryState::Continuous
        || mapping.paddr + (block - mapping.base) != FCRAM_PADDR + (block - linear_base)
        || block.checked_add(size).is_none_or(|end| end > mapping.base + mapping.size)
    {
        return false;
    }
    let mut magic = [0u8; 8];
    memory.read_bytes(block, &mut magic);
    &magic == magic_bytes
}

pub(crate) fn ensure_coop_heap(
    memory: &mut Memory,
    linear_base: u32,
    block_mailbox: u32,
    heap_mailbox: Option<u32>,
    size: u32,
    magic: &[u8; 8],
    name: &[u8],
    wipe_len: usize,
) -> Option<(u32, bool)> {
    let existing = read_u32(memory, block_mailbox).unwrap_or(0);
    if valid_coop_block(memory, linear_base, existing, size, magic) {
        return Some((existing, false));
    }
    let candidates: Vec<u32> = memory.mappings().filter(|m| m.state == MemoryState::Continuous && m.size >= size && m.base >= linear_base).map(|m| m.base).collect();
    let vaddr = candidates.into_iter().find(|&base| valid_coop_block(memory, linear_base, base, size, magic)).or_else(|| {
        let block = memory.phys.allocate(MemoryRegion::Application, size).or_else(|| memory.phys.allocate(MemoryRegion::System, size))?;
        let vaddr = linear_base + (block.addr - FCRAM_PADDR);
        memory.map(vaddr, block.addr, block.size, Permission::RW, MemoryState::Continuous);
        Some(vaddr)
    })?;
    let mut header = vec![0u8; wipe_len.max(0x100)];
    header[..8].copy_from_slice(magic);
    header[0x20..0x20 + name.len()].copy_from_slice(name);
    memory.write_bytes(vaddr, &header);
    let ok = write_u32(memory, block_mailbox, vaddr) && heap_mailbox.is_none_or(|heap_mailbox| write_u32(memory, heap_mailbox, 0));
    ok.then_some((vaddr, true))
}

/// keeps the 3 MiB linear-memory block of the others' paintings mapped, see
/// albw_wall.rs.
pub fn ensure_wall_block(memory: &mut Memory, linear_base: u32) -> Option<(u32, bool)> {
    use crate::albw_wall::{COOP_WALL_BLOCK, WALL_MAGIC, WALL_NAME, WALL_SIZE, WALL_WIPE};
    ensure_coop_heap(memory, linear_base, COOP_WALL_BLOCK, None, WALL_SIZE, &WALL_MAGIC, WALL_NAME, WALL_WIPE)
}

/// keeps the 64 KiB linear-memory block of the shared world mapped, with its
/// rings and commands, see albw_world.rs.
pub fn ensure_world_block(memory: &mut Memory, linear_base: u32) -> Option<(u32, bool)> {
    ensure_coop_heap(memory, linear_base, COOP_WORLD_BLOCK, None, WORLD_SIZE, &WORLD_MAGIC, WORLD_NAME, crate::albw_world::WORLD_WIPE as usize)
}

/// keeps the 64 KiB linear-memory block of the shared progression mapped,
/// see albw_prog.rs.
pub fn ensure_prog_block(memory: &mut Memory, linear_base: u32) -> Option<(u32, bool)> {
    use crate::albw_prog::{COOP_PROG_BLOCK, PROG_MAGIC, PROG_NAME, PROG_SIZE, PROG_WIPE};
    ensure_coop_heap(memory, linear_base, COOP_PROG_BLOCK, None, PROG_SIZE as u32, PROG_MAGIC, PROG_NAME, PROG_WIPE)
}

/// keeps the 64 KiB linear-memory block of synchronized enemies mapped,
/// see albw_enemy.rs.
pub fn ensure_enemy_block(memory: &mut Memory, linear_base: u32) -> Option<(u32, bool)> {
    use crate::albw_enemy::{COOP_ENEMY_BLOCK, ENEMY_MAGIC, ENEMY_NAME, ENEMY_SIZE, ENEMY_WIPE};
    ensure_coop_heap(memory, linear_base, COOP_ENEMY_BLOCK, None, ENEMY_SIZE, ENEMY_MAGIC, ENEMY_NAME, ENEMY_WIPE)
}

/// keeps the 1 MiB linear-memory block of remote tools and projectiles mapped,
/// see albw_item.rs.
pub fn ensure_item_block(memory: &mut Memory, linear_base: u32) -> Option<(u32, bool)> {
    use crate::albw_item::{COOP_ITEM_BLOCK, ITM_MAGIC, ITM_NAME, ITM_SIZE, ITM_WIPE};
    ensure_coop_heap(memory, linear_base, COOP_ITEM_BLOCK, None, ITM_SIZE, &ITM_MAGIC, ITM_NAME, ITM_WIPE)
}

#[cfg(test)]
fn valid_held_block(memory: &mut Memory, linear_base: u32, block: u32) -> bool {
    valid_coop_block(memory, linear_base, block, HELD_HEAP_SIZE, &HELD_HEAP_MAGIC)
}

/// keeps a 512 KiB linear-memory block mapped for the hook's sword and shield
/// heap, reusing it across frames and resetting the guest heap pointer if a
/// savestate cleared the mailbox.
pub fn ensure_held_heap(memory: &mut Memory, linear_base: u32) -> bool {
    ensure_coop_heap(memory, linear_base, COOP_HELD_HEAP_BLOCK, Some(COOP_HELD_HEAP), HELD_HEAP_SIZE, &HELD_HEAP_MAGIC, HELD_HEAP_NAME, 0x100).is_some()
}

/// keeps a 1 MiB linear-memory block mapped for private cloned EFLK banks
/// and double-buffered particle TX tables, clearing mailbox state on recovery.
pub fn ensure_efx_heap(memory: &mut Memory, linear_base: u32) -> Option<(u32, bool)> {
    let (block, reset) = ensure_coop_heap(
        memory,
        linear_base,
        COOP_EFX_HEAP_BLOCK,
        Some(COOP_EFX_HEAP),
        EFX_HEAP_SIZE,
        &EFX_HEAP_MAGIC,
        EFX_HEAP_NAME,
        EFX_OFF_HEAP_START as usize,
    )?;
    if reset {
        for addr in (COOP_EFX_TX..=COOP_EFX_BANK_STATUS).step_by(4) {
            let _ = write_u32(memory, addr, 0);
        }
    }
    Some((block, reset))
}

impl Coop {
    pub fn from_env() -> Self {
        Self { debug: CoopDebug::from_env(), send_rate: CoopSendRate::from_env(), ..Self::default() }
    }

    #[allow(dead_code)]
    pub fn set_send_rate(&mut self, rate: CoopSendRate) {
        self.send_rate = rate;
    }

    fn ensure_sender_tag(&mut self) -> u32 {
        if self.sender_tag == 0 {
            self.sender_tag = fresh_tag(0);
        }
        self.sender_tag
    }

    /// detects every local animation transition on every emulated frame so 30 Hz cadence or sub-frame jitter never drops brief swings.
    fn record_local_animations(&mut self, memory: &mut Memory, snap: &AlbwSnapshot) {
        if !snap.in_game || snap.scene_pending {
            self.local_anim = [None; 2];
            return;
        }
        let Some(model) = read_u32(memory, snap.player_ptr + 0x600).filter(|&model| is_heap_ptr(model) && read_u32(memory, model) == Some(BODY_VTABLE)) else {
            self.local_anim = [None; 2];
            return;
        };
        for i in 0..2usize {
            let (cur, real_fade, weight, _, layer) = read_layer_snapshot(memory, model, i);
            let (frame, rate, length) = layer.map_or((0.0, 0.0, 0.0), |l| (l.frame, l.rate, l.length));
            let emit = match self.local_anim[i] {
                None => cur < ANIMATIONS,
                Some(prev) => {
                    let loop_wrap = length > 0.0 && rate > 0.0 && prev.frame >= length * 0.75 && frame <= rate * 2.5 + 0.5;
                    let weight_jump = cur < ANIMATIONS && weight > prev.weight + 0.05;
                    let rewind = cur < ANIMATIONS && prev.frame > frame + 0.001 && !loop_wrap;
                    cur != prev.cur || weight_jump || rewind
                }
            };
            if emit {
                self.next_anim_event_id = self.next_anim_event_id.wrapping_add(1).max(1);
                self.pending_anim_events.push_back(AnimEvent {
                    id: self.next_anim_event_id,
                    frame: self.emulated_frame,
                    layer: i as u8,
                    index: cur,
                    fade: if self.local_anim[i].is_none() { 0 } else { real_fade },
                    start_frame: frame,
                    weight,
                });
            }
            self.local_anim[i] = Some(LocalLayerTrack { cur, frame, rate, length, weight });
        }
        let cap = if self.peers.is_empty() { 8 } else { 32 };
        while self.pending_anim_events.len() > cap {
            self.pending_anim_events.pop_front();
        }
    }

    fn prune_acked(&mut self) {
        if let Some(min_anim) = self.peers.values().map(|peer| peer.acked_event_id).min() {
            while self.pending_anim_events.front().is_some_and(|ev| ev.id <= min_anim) {
                self.pending_anim_events.pop_front();
            }
        }
        if let Some(min_efx) = self.peers.values().map(|peer| peer.acked_effect_id).min() {
            while self.pending_effect_events.front().is_some_and(|ev| ev.id <= min_efx) {
                self.pending_effect_events.pop_front();
            }
        }
        if let Some(min_snd) = self.peers.values().map(|peer| peer.acked_sound_id).min() {
            while self.pending_sound_events.front().is_some_and(|ev| ev.id <= min_snd) {
                self.pending_sound_events.pop_front();
            }
        }
        // with nobody to tell, the world is told whoever comes, in full
        match self.peers.values().map(|peer| peer.acked_world_id).min() {
            Some(min_world) => {
                while self.pending_world_events.front().is_some_and(|ev| ev.id <= min_world) {
                    self.pending_world_events.pop_front();
                }
            }
            None => self.pending_world_events.clear(),
        }
    }

    fn queue_world(&mut self, course: u8, stage: u32, change: crate::albw_world::WorldChange) {
        self.next_world_event_id = self.next_world_event_id.wrapping_add(1).max(1);
        self.pending_world_events.push_back(WorldEvent { id: self.next_world_event_id, course, stage, change });
        while self.pending_world_events.len() > 2048 {
            self.pending_world_events.pop_front();
        }
    }

    /// the world's frame: what changed here goes to the others, what the
    /// others changed in this room to the game, and a player who just came
    /// in is told what is gone and what lies about.
    fn world_frame(&mut self, memory: &mut Memory, snap: &AlbwSnapshot, linear_base: u32, reference: Option<Mac>, me: Mac) {
        self.world.trace = self.debug.trace_world;
        if snap.in_game && snap.hook_version >= HOOK_WORLD {
            if let Some((block, reset)) = ensure_world_block(memory, linear_base) {
                self.world.attach(memory, block, reset);
            }
        }
        let here = (snap.course, snap.stage);
        let walkers: Vec<(Mac, [f32; 3])> = self
            .peers
            .iter()
            .filter_map(|(mac, peer)| {
                let (pose, _) = peer.pose_now().filter(|_| peer.life != Life::Spectating)?;
                ((pose.course, pose.stage) == here && pose.visual.is_none_or(|visual| !visual.merged)).then_some((*mac, pose.position))
            })
            .collect();
        let tag = self.ensure_sender_tag();
        let changes = self.world.frame(memory, snap, tag, &walkers);
        // what a fallen Link's game does is not the group's: the hidden one
        // rides the living and would take their drops twice
        if self.lives.standing() {
            for change in changes {
                self.queue_world(snap.course, snap.stage, change);
            }
        }
        self.progress_frame(memory, snap, linear_base, tag);
        self.enemies.trace = self.debug.trace_enemy;
        if crate::albw_enemy::enabled() && snap.in_game && snap.hook_version >= crate::albw_enemy::HOOK_ENEMY {
            if let Some((block, reset)) = ensure_enemy_block(memory, linear_base) {
                self.enemies.attach(memory, block, reset);
            }
        }
        let mut arrived = false;
        let mut inbox = Vec::new();
        for peer in self.peers.values_mut() {
            let room = peer.samples.back().and_then(|sample| sample.pose).map(|pose| (pose.course, pose.stage));
            if room != peer.world_room {
                peer.world_room = room;
                arrived |= room == Some(here);
            }
            inbox.extend(peer.world_inbox.drain(..));
        }
        for event in &inbox {
            if let crate::albw_world::WorldChange::Progress(step) = &event.change {
                if self.progress.attached() {
                    self.progress.apply(step, self.lives.standing());
                }
                continue;
            }
            if let crate::albw_world::WorldChange::Enemy(enemy_ev) = &event.change {
                if self.enemies.attached() {
                    self.enemies.apply_event(enemy_ev, event.course, event.stage);
                }
                continue;
            }
            if !self.lives.standing() && matches!(event.change, crate::albw_world::WorldChange::Heal { .. }) {
                continue;
            }
            self.world.apply(memory, snap, event);
        }
        // the wallet is the group's: once a session, each takes the rupees of
        // the room's first member, then every gain and spending goes to all
        if let (Some(reference), Some(mine)) = (reference.filter(|reference| *reference != me), self.world.wallet()) {
            if let Some((tag, theirs)) = self.peers.get(&reference).and_then(|peer| Some((peer.sender_tag?, peer.wallet?))) {
                if snap.in_game && !snap.scene_pending && self.world.attached() && self.wallet_aligned.insert(tag) {
                    let delta = theirs as i32 - mine as i32;
                    log::info!("co-op: the wallet is the group's, {mine} rupees become {theirs}");
                    if delta != 0 {
                        self.world.reward(&crate::albw_world::WorldChange::Wallet { delta });
                    }
                }
            }
        }
        if arrived && snap.in_game && !snap.scene_pending && self.world.attached() {
            for change in self.world.snapshot() {
                self.queue_world(snap.course, snap.stage, change);
            }
        }
        if arrived && snap.in_game && !snap.scene_pending && self.enemies.attached() {
            for enemy_ev in self.enemies.snapshot() {
                self.queue_world(snap.course, snap.stage, crate::albw_world::WorldChange::Enemy(enemy_ev));
            }
        }
        let room_peers: Vec<crate::albw_enemy::RoomPeer> = self
            .peers
            .values()
            .filter_map(|peer| {
                let tag = peer.sender_tag?;
                let (pose, _) = peer.pose_now()?;
                ((pose.course, pose.stage) == here).then_some(crate::albw_enemy::RoomPeer {
                    sender_tag: tag,
                    pos: pose.position,
                    // EUR upper-body clips: raise, guard (also while moving), block.
                    guard_yaw: matches!(pose.animations[0], 19..=21).then_some(pose.yaw),
                    alive: peer.life == Life::Alive,
                    merged: pose.visual.is_some_and(|visual| visual.merged),
                })
            })
            .collect();
        let local_merged = is_heap_ptr(snap.player_ptr) && link_merged(memory, snap.player_ptr);
        let enemy_events = self.enemies.frame(
            memory,
            snap,
            tag,
            self.lives.standing(),
            local_merged,
            &room_peers,
            self.world.attached().then_some(&self.world),
        );
        for enemy_ev in enemy_events {
            self.queue_world(snap.course, snap.stage, crate::albw_world::WorldChange::Enemy(enemy_ev));
        }
        if self.debug.trace_enemy && self.enemies.counters != self.last_enemy_trace {
            self.last_enemy_trace = self.enemies.counters;
            log::info!("enemy: hook {:?}", self.enemies.counters);
        }
        if self.debug.trace_world && self.world.counters != self.last_world_trace {
            self.last_world_trace = self.world.counters;
            log::info!("world: hook {:?}", self.world.counters);
        }
    }

    /// the shared progression's frame: what this game progressed goes to the
    /// others, and a player heard for the first time is told all of it.
    fn progress_frame(&mut self, memory: &mut Memory, snap: &AlbwSnapshot, linear_base: u32, tag: u32) {
        use crate::albw_world::WorldChange;
        self.progress.trace = self.debug.trace_prog;
        if crate::albw_prog::wanted() && snap.in_game && snap.hook_version >= crate::albw_prog::HOOK_PROG {
            if let Some((block, reset)) = ensure_prog_block(memory, linear_base) {
                self.progress.attach(memory, block, reset);
            }
        }
        if !self.progress.attached() {
            return;
        }
        for step in self.progress.frame(memory, tag, self.lives.standing()) {
            self.queue_world(snap.course, snap.stage, WorldChange::Progress(step));
        }
        let fresh: Vec<u32> = self.peers.values().filter_map(|peer| peer.sender_tag).filter(|tag| !self.prog_told.contains(tag)).collect();
        if !fresh.is_empty() {
            self.prog_told.extend(fresh);
            let told = self.progress.told();
            if self.debug.trace_prog && !told.is_empty() {
                log::info!("prog: telling {} steps to a player who came", told.len());
            }
            for step in told {
                self.queue_world(snap.course, snap.stage, WorldChange::Progress(step));
            }
        }
        if self.debug.trace_prog && self.progress.counters != self.last_prog_trace {
            self.last_prog_trace = self.progress.counters;
            log::info!("prog: hook {:?}", self.progress.counters);
        }
    }

    /// the Links are solid to each other: the player's is held off the others
    /// shown here and moved by their pushes, his own pushes kept for the next
    /// packet.
    fn bump_frame(&mut self, memory: &mut Memory, snap: &AlbwSnapshot) {
        let free = self.lives.standing() && snap.in_game && !snap.scene_pending && !snap.event_busy && snap.health > 0 && is_heap_ptr(snap.player_ptr) && !link_merged(memory, snap.player_ptr);
        let here = (snap.course, snap.stage);
        let others: Vec<Other> = self
            .slots
            .iter()
            .flatten()
            .filter_map(|mac| {
                let peer = self.peers.get(mac).filter(|peer| peer.life != Life::Spectating)?;
                let (pose, _) = peer.pose_now()?;
                ((pose.course, pose.stage) == here && pose.visual.is_none_or(|visual| !visual.merged)).then_some(Other { id: *mac, at: pose.position })
            })
            .collect();
        let frame = self.emulated_frame;
        let pushed = self
            .peers
            .values()
            .filter_map(|peer| peer.push.filter(|(heard, _)| frame.wrapping_sub(*heard) <= PUSH_HOLD).map(|(_, step)| step))
            .fold([0.0f32; 2], |sum, step| [sum[0] + step[0], sum[1] + step[1]]);
        let me = [snap.pos_x, snap.pos_y, snap.pos_z];
        let out = self.bump.frame(free.then_some(here), me, &others, pushed);
        self.bumped = None;
        if let Some([x, z]) = out.moved {
            let y = if crate::albw_bump::lift_on() { crate::albw_bump::lifted(me, [x, z]) } else { me[1] };
            if write_f32(memory, snap.player_ptr + crate::albw_native::OFF_ACTOR_POS_X, x)
                && write_f32(memory, snap.player_ptr + crate::albw_native::OFF_ACTOR_POS_Y, y)
                && write_f32(memory, snap.player_ptr + crate::albw_native::OFF_ACTOR_POS_Z, z)
            {
                self.bumped = Some((snap.course, snap.stage, x, z));
            }
        }
        self.pushes_out = out.pushes.iter().filter_map(|(mac, step)| Some((self.peers.get(mac)?.sender_tag?, *step))).collect();
        if self.debug.trace_world && free {
            self.bump_traced = self.bump_traced.wrapping_add(1);
            if (out.touching || pushed != [0.0; 2]) && self.bump_traced % 6 == 0 {
                let nearest = others.iter().map(|other| ((me[0] - other.at[0]).powi(2) + (me[2] - other.at[2]).powi(2)).sqrt()).fold(f32::MAX, f32::min);
                log::info!("bump: step {:.3}, nearest {nearest:.3}, pushed {:.3} {:.3}, moved {:?}, pushes {:?}", out.step, pushed[0], pushed[1], out.moved, out.pushes.iter().map(|(_, step)| *step).collect::<Vec<_>>());
            } else if out.step > 0.001 && self.bump_traced % 30 == 0 {
                log::info!("bump: step {:.3} at {:.2} {:.2} {:.2}", out.step, me[0], me[1], me[2]);
            }
        }
    }

    /// the others, as albw_life sees them.
    fn mates(&self) -> Vec<Mate> {
        let mut mates: Vec<Mate> = self
            .peers
            .iter()
            .map(|(mac, peer)| Mate {
                id: *mac,
                life: peer.life,
                revive: peer.revive,
                at: peer.samples.back().and_then(|sample| sample.pose).map(|pose| PositionAnchor {
                    course: pose.course,
                    stage: pose.stage,
                    entrance: pose.entrance,
                    x: pose.position[0],
                    y: pose.position[1],
                    z: pose.position[2],
                    yaw_bin: pose.yaw,
                }),
                shown: peer.pose_now().map(|(pose, _)| pose.position),
            })
            .collect();
        mates.sort_by_key(|mate| mate.id);
        mates
    }

    pub(crate) fn supports_spectating(&self, snap: &AlbwSnapshot) -> bool {
        snap.hook_version >= HOOK_LIFE && self.world.attached()
    }

    /// a fallen Link spectates the living until a weathervane, see albw_life.
    fn life_frame(&mut self, memory: &mut Memory, snap: &AlbwSnapshot) {
        let mates = self.mates();
        let hook = self.supports_spectating(snap);
        let vane = self.lives.standing() && self.lives.vane_activated(memory, snap);
        let told = self.lives.notices.len();
        let step = self.lives.step(snap, &mates, vane, hook);
        if let Some(block) = self.world.block() {
            write_control(memory, block, step.spectate);
        }
        if step.warp.is_some() {
            self.life_warp = step.warp;
        }
        self.freeze_input = self.lives.life == Life::Spectating && !snap.event_busy;
        // an event in a spectator's game (the house's on arrival, a first
        // visit) waits for a button nobody knows to press: ALBW presses it
        self.spectator_event = (self.lives.life == Life::Spectating && snap.event_busy).then(|| self.spectator_event.map_or(0, |frames| frames.saturating_add(1)));
        if self.debug.trace_world && self.lives.life == Life::Spectating && self.emulated_frame % 60 == 0 {
            let watched = self.lives.watching.and_then(|id| mates.iter().find(|mate| mate.id == id));
            let snaps = self.world.block().and_then(|block| read_u32(memory, block + crate::albw_life::LIFE_SNAPS)).unwrap_or(0);
            log::info!(
                "life: spectating at {:.2} {:.2} {:.2} room {}/{}, watching {:?} at {:?}, warp {:?}, put by him {snaps} times",
                snap.pos_x,
                snap.pos_y,
                snap.pos_z,
                snap.course,
                snap.stage,
                watched.map(|mate| mate.life),
                watched.and_then(|mate| mate.shown),
                step.warp.map(|at| (at.course, at.stage))
            );
        }
        let fresh: Vec<Notice> = self.lives.notices.drain(told..).collect();
        for notice in &fresh {
            if let Notice::RevivedBy(mac) = notice {
                // back among the living, with the group's wallet
                if let (Some(theirs), Some(mine)) = (self.peers.get(mac).and_then(|peer| peer.wallet), self.world.wallet()) {
                    let delta = theirs as i32 - mine as i32;
                    if delta != 0 {
                        self.world.reward(&crate::albw_world::WorldChange::Wallet { delta });
                    }
                }
            }
            if self.debug.trace_world {
                log::info!("life: {notice:?}, now {:?}", self.lives.life);
            }
        }
        self.life_notices.extend(fresh);
        self.lives.notices.clear();
    }

    /// what happened to the lives since last asked.
    pub fn take_life_notices(&mut self) -> Vec<Notice> {
        std::mem::take(&mut self.life_notices)
    }

    /// a warp after the Link the spectator watches, once.
    pub fn take_life_warp(&mut self) -> Option<PositionAnchor> {
        self.life_warp.take()
    }

    /// the spectator's game takes no buttons, outside its events.
    pub fn freeze_input(&self) -> bool {
        self.freeze_input
    }

    /// how long an event has run in the spectator's game.
    pub fn spectator_event(&self) -> Option<u32> {
        self.spectator_event
    }

    /// the player's life, whom he watches, the living he can watch and the
    /// fallen.
    pub fn life_view(&self) -> (Life, Option<Mac>, Vec<Mac>, Vec<Mac>) {
        let mates = self.mates();
        let fallen = mates.iter().filter(|mate| mate.life != Life::Alive).map(|mate| mate.id).collect();
        (self.lives.life, self.lives.watching, Lives::watchable(&mates), fallen)
    }

    /// the spectator watches the next or previous of the living.
    pub fn switch_watched(&mut self, by: i32) {
        let mates = self.mates();
        self.lives.switch(&mates, by);
        let fresh: Vec<Notice> = self.lives.notices.drain(..).collect();
        self.life_notices.extend(fresh);
    }

    /// where co-op moved the player's Link after the last frame, once.
    pub fn take_bumped(&mut self) -> Option<(u8, u32, f32, f32)> {
        self.bumped.take()
    }

    fn next_local_sid(&mut self) -> u32 {
        self.next_local_efx_sid = self.next_local_efx_sid.wrapping_add(1).max(1);
        self.next_local_efx_sid
    }

    fn assign_remote_efx_uid(&mut self, mac: Mac, sid: u32) -> u32 {
        if let Some(&uid) = self.remote_efx_uids.get(&(mac, sid)) {
            return uid;
        }
        self.next_remote_efx_uid = self.next_remote_efx_uid.wrapping_add(1).max(1);
        let uid = self.next_remote_efx_uid;
        self.remote_efx_uids.insert((mac, sid), uid);
        uid
    }

    fn actor_allowed_for_local(&self, snap: &AlbwSnapshot, actor: u32, actor_kind: u32, actor_handle: u32, pos: [f32; 3]) -> bool {
        if actor == 0 || actor == snap.player_ptr {
            return true;
        }
        let kind = actor_kind as u16;
        if crate::albw_item::is_carryable_kind(kind) {
            return self.items.is_local_owned(actor_handle);
        }
        if kind == crate::albw_item::KIND_BOMB_S {
            return true;
        }
        if self.items.is_local_owned(actor_handle) {
            return true;
        }
        let dx = pos[0] - snap.pos_x;
        let dz = pos[2] - snap.pos_z;
        dx * dx + dz * dz <= 20.0 * 20.0
    }

    fn record_local_effects(&mut self, memory: &mut Memory, snap: &AlbwSnapshot, linear_base: u32) {
        if !snap.in_game || snap.scene_pending || !is_heap_ptr(snap.player_ptr) {
            self.local_effects.clear();
            self.local_efx_live.clear();
            return;
        }
        let head = read_u32(memory, COOP_EFX_RING_HEAD).unwrap_or(0);
        let block = read_u32(memory, COOP_EFX_HEAP_BLOCK).unwrap_or(0);
        if head < self.efx_ring_seq {
            self.efx_ring_seq = 0;
        }
        if head > self.efx_ring_seq && block != 0 && valid_coop_block(memory, linear_base, block, EFX_HEAP_SIZE, &EFX_HEAP_MAGIC) {
            let start = head.saturating_sub(EFX_RING_CAP as u32).max(self.efx_ring_seq);
            for seq in (start + 1)..=head {
                let slot = block + EFX_OFF_RING + (seq % EFX_RING_CAP as u32) * EFX_RING_STRIDE;
                if read_u32(memory, slot + EFX_RING_SEQ) != Some(seq) {
                    continue;
                }
                let actor = read_u32(memory, slot + EFX_RING_ACTOR).unwrap_or(0);
                let actor_kind = read_u32(memory, slot + EFX_RING_ACTOR_KIND).unwrap_or(0);
                let actor_handle = read_u32(memory, slot + EFX_RING_ACTOR_HANDLE).unwrap_or(0);
                let bank = read_u32(memory, slot + EFX_RING_BANK).unwrap_or(0);
                let mut inst = read_u32(memory, slot + EFX_RING_INSTANCE).unwrap_or(0);
                let mut gen = read_u32(memory, slot + EFX_RING_GEN).unwrap_or(0);
                let mut core = read_u32(memory, slot + EFX_RING_CORE).unwrap_or(0);
                let mut core_gen = read_u32(memory, slot + EFX_RING_CORE_GEN).unwrap_or(0);
                let selectors = [
                    read_u32(memory, slot + EFX_RING_SELECTORS).unwrap_or(u32::MAX),
                    read_u32(memory, slot + EFX_RING_SELECTORS + 4).unwrap_or(u32::MAX),
                    read_u32(memory, slot + EFX_RING_SELECTORS + 8).unwrap_or(0),
                ];
                let Some(mut matrix) = read_f32s::<12>(memory, slot + EFX_RING_MATRIX) else { continue };
                let Some(bank_name) = read_cstr(memory, slot + EFX_RING_BANK_NAME, 28) else { continue };
                let Some(name) = read_cstr(memory, slot + EFX_RING_NAME, 32) else { continue };
                if !valid_efx_ident(&bank_name, 28)
                    || !valid_efx_ident(&name, 32)
                    || !selectors_sane(&selectors)
                    || !efx_matrix_sane(&matrix)
                {
                    continue;
                }
                if inst == 0 || gen == 0 {
                    if let Some((r_inst, r_gen, r_core, r_cgen)) =
                        resolve_unwound_eflk_instance(memory, bank, &name, &self.local_efx_live)
                    {
                        inst = r_inst;
                        gen = r_gen;
                        core = r_core;
                        core_gen = r_cgen;
                    }
                } else if core == 0
                    && is_heap_ptr(inst)
                    && read_u32(memory, inst + 0x18) == Some(bank)
                    && read_u32(memory, inst + 0x1C) == Some(gen)
                {
                    core = read_u32(memory, inst + 0x20).unwrap_or(0);
                    core_gen = read_u32(memory, inst + 0x24).unwrap_or(0);
                }
                if is_heap_ptr(core) && read_u32(memory, core + 0x0C) == Some(core_gen) {
                    if let Some(live_mat) = read_f32s::<12>(memory, core + 0x19C).filter(efx_matrix_sane) {
                        matrix = live_mat;
                    }
                }
                if !self.actor_allowed_for_local(snap, actor, actor_kind, actor_handle, [matrix[3], matrix[7], matrix[11]]) {
                    continue;
                }
                let still_running = inst != 0
                    && gen != 0
                    && is_heap_ptr(inst)
                    && read_u32(memory, inst + 0x18) == Some(bank)
                    && read_u32(memory, inst + 0x1C) == Some(gen)
                    && read_u32(memory, inst + 0x3C).is_some_and(|f| (f & 8) == 0)
                    && is_heap_ptr(core)
                    && read_u32(memory, core + 0x0C) == Some(core_gen)
                    && read_u32(memory, core + 4).is_some_and(|cnt| (cnt as i32) > 0);
                let sid = self.next_local_sid();
                if bank_name == "ObjBombS" && name == "Bomb" {
                    self.last_bomb_efx_frame = self.emulated_frame;
                }
                push_recent(&mut self.recent_efx, format!("local:{bank_name}/{name}"));
                if still_running {
                    self.local_efx_live.insert(
                        (inst, gen),
                        LocalEfxEntry {
                            sid,
                            bank,
                            core,
                            core_gen,
                            bank_name: bank_name.clone(),
                            name: name.clone(),
                            selectors,
                            matrix,
                        },
                    );
                }
                self.next_effect_event_id = self.next_effect_event_id.wrapping_add(1).max(1);
                if self.debug.trace_efx {
                    log::info!(
                        target: "zakuro::efx",
                        "f={} ring+ bank={bank_name:?} name={name:?} sid={sid} once={} sel={selectors:?} pos=({:.1},{:.1},{:.1})",
                        self.emulated_frame,
                        !still_running,
                        matrix[3],
                        matrix[7],
                        matrix[11]
                    );
                }
                self.pending_effect_events.push_back(EffectEvent {
                    id: self.next_effect_event_id,
                    frame: self.emulated_frame,
                    sid,
                    bank: bank_name,
                    name,
                    selectors,
                    matrix,
                    once: !still_running,
                });
            }
            self.efx_ring_seq = head;
        }
        let efx_cap = if self.peers.is_empty() { 16 } else { 64 };
        while self.pending_effect_events.len() > efx_cap {
            self.pending_effect_events.pop_front();
        }

        let mut active = Vec::new();
        self.local_efx_live.retain(|&(inst, gen), entry| {
            let alive = is_heap_ptr(inst)
                && read_u32(memory, inst + 0x18) == Some(entry.bank)
                && read_u32(memory, inst + 0x1C) == Some(gen)
                && read_u32(memory, inst + 0x3C).is_some_and(|f| (f & 8) == 0)
                && is_heap_ptr(entry.core)
                && read_u32(memory, entry.core + 0x0C) == Some(entry.core_gen)
                && read_u32(memory, entry.core + 4).is_some_and(|cnt| (cnt as i32) > 0);
            if !alive {
                return false;
            }
            if let Some(matrix) = read_f32s::<12>(memory, entry.core + 0x19C).filter(efx_matrix_sane) {
                entry.matrix = matrix;
            }
            if active.len() < EFX_MAX_ACTIVE {
                active.push(EffectState {
                    sid: entry.sid,
                    bank: entry.bank_name.clone(),
                    name: entry.name.clone(),
                    selectors: entry.selectors,
                    matrix: entry.matrix,
                });
            }
            true
        });
        self.local_effects = active;
    }

    fn record_local_sounds(&mut self, memory: &mut Memory, snap: &AlbwSnapshot, linear_base: u32) {
        if !snap.in_game || snap.scene_pending || !is_heap_ptr(snap.player_ptr) {
            return;
        }
        let block = read_u32(memory, COOP_EFX_HEAP_BLOCK).unwrap_or(0);
        if block == 0 || !valid_coop_block(memory, linear_base, block, EFX_HEAP_SIZE, &EFX_HEAP_MAGIC) {
            return;
        }
        let head = read_u32(memory, block + EFX_HDR_SND_CAP_HEAD).unwrap_or(0);
        if head < self.snd_cap_seq {
            self.snd_cap_seq = 0;
        }
        if head > self.snd_cap_seq {
            let start = head.saturating_sub(SND_CAP_CAP as u32).max(self.snd_cap_seq);
            for seq in (start + 1)..=head {
                let slot = block + EFX_OFF_SND_CAP + (seq % SND_CAP_CAP as u32) * SND_CAP_STRIDE;
                if read_u32(memory, slot + SND_CAP_SEQ) != Some(seq) {
                    continue;
                }
                let actor = read_u32(memory, slot + SND_CAP_ACTOR).unwrap_or(0);
                let actor_kind = read_u32(memory, slot + SND_CAP_ACTOR_KIND).unwrap_or(0);
                let actor_handle = read_u32(memory, slot + SND_CAP_ACTOR_HANDLE).unwrap_or(0);
                let flags = read_u32(memory, slot + SND_CAP_FLAGS).unwrap_or(0);
                let Some(pos) = read_f32s::<3>(memory, slot + SND_CAP_POS) else { continue };
                if !pos.iter().all(|v| v.is_finite() && v.abs() <= 1e6) {
                    continue;
                }
                let Some(name) = read_cstr(memory, slot + SND_CAP_NAME, 64) else { continue };
                if !sound_allowed(&name) {
                    continue;
                }
                if !self.actor_allowed_for_local(snap, actor, actor_kind, actor_handle, pos) {
                    continue;
                }
                let min_gap = if (flags & 1) != 0 { 12u32 } else { 1u32 };
                if let Some(&last_frame) = self.snd_recent_sent.get(&name) {
                    if self.emulated_frame.wrapping_sub(last_frame) < min_gap {
                        continue;
                    }
                }
                self.snd_recent_sent.insert(name.clone(), self.emulated_frame);
                self.next_sound_event_id = self.next_sound_event_id.wrapping_add(1).max(1);
                push_recent(&mut self.recent_sounds, format!("local:{name}"));
                if self.debug.trace_efx {
                    log::info!(
                        target: "zakuro::efx",
                        "f={} snd+ name={name:?} flags={flags} pos=({:.1},{:.1},{:.1})",
                        self.emulated_frame,
                        pos[0],
                        pos[1],
                        pos[2]
                    );
                }
                self.pending_sound_events.push_back(SoundEvent {
                    id: self.next_sound_event_id,
                    frame: self.emulated_frame,
                    pos,
                    name,
                });
            }
            self.snd_cap_seq = head;
        }
        let snd_cap = if self.peers.is_empty() { 16 } else { 64 };
        while self.pending_sound_events.len() > snd_cap {
            self.pending_sound_events.pop_front();
        }
        if self.snd_recent_sent.len() > 128 {
            let now_f = self.emulated_frame;
            self.snd_recent_sent.retain(|_, last| now_f.wrapping_sub(*last) < 60);
        }
    }

    fn build_packet(&mut self, memory: &mut Memory, snap: &AlbwSnapshot, colour: LinkColour, program: u64) -> Packet {
        let sender_tag = self.ensure_sender_tag();
        self.sequence = self.sequence.wrapping_add(1);
        let anim_events = self.pending_anim_events.iter().take(8).copied().collect();
        let anim_acks = self
            .peers
            .values()
            .filter_map(|peer| peer.sender_tag.filter(|_| peer.last_seen_event_id > 0).map(|tag| (tag, peer.last_seen_event_id)))
            .take(8)
            .collect();
        let effects = if snap.in_game && !snap.scene_pending { self.local_effects.clone() } else { Vec::new() };
        let effect_events = self.pending_effect_events.iter().take(16).cloned().collect();
        let effect_acks = self
            .peers
            .values()
            .filter_map(|peer| peer.sender_tag.filter(|_| peer.last_seen_effect_id > 0).map(|tag| (tag, peer.last_seen_effect_id)))
            .take(8)
            .collect();
        let sound_events = self.pending_sound_events.iter().take(16).cloned().collect();
        let sound_acks = self
            .peers
            .values()
            .filter_map(|peer| peer.sender_tag.filter(|_| peer.last_seen_sound_id > 0).map(|tag| (tag, peer.last_seen_sound_id)))
            .take(8)
            .collect();
        let world_events = self.pending_world_events.iter().take(MAX_WORLD_EVENTS).cloned().collect();
        let world_acks = self
            .peers
            .values()
            .filter_map(|peer| peer.sender_tag.filter(|_| peer.last_seen_world_id > 0).map(|tag| (tag, peer.last_seen_world_id)))
            .take(8)
            .collect();
        Packet {
            protocol: PROTOCOL,
            program,
            sequence: self.sequence,
            frame: self.emulated_frame,
            sender_tag,
            colour: colour.id(),
            pose: read_pose(memory, snap),
            anim_events,
            anim_acks,
            effects,
            effect_events,
            effect_acks,
            sound_events,
            sound_acks,
            world_events,
            world_acks,
            wallet: self.world.wallet().filter(|_| snap.in_game && !snap.scene_pending),
            pushes: if snap.in_game && self.lives.standing() { self.pushes_out.clone() } else { Vec::new() },
            life: self.lives.life.wire(),
            revive: self.lives.revive,
            painting: (snap.in_game && !snap.scene_pending && is_heap_ptr(snap.player_ptr) && link_merged(memory, snap.player_ptr))
                .then(|| crate::albw_wall::read(memory, snap.player_ptr))
                .flatten()
                .map(crate::albw_wall::WallState::for_sending),
            enemies: if snap.in_game && !snap.scene_pending && self.enemies.attached() {
                self.enemies.outgoing_poses().to_vec()
            } else {
                Vec::new()
            },
            tools: if snap.in_game && !snap.scene_pending && self.lives.standing() {
                self.items.local_tools.clone()
            } else {
                Vec::new()
            },
            projectiles: if snap.in_game && !snap.scene_pending && self.lives.standing() {
                self.items.local_projectiles.clone()
            } else {
                Vec::new()
            },
            push_blocks: if snap.in_game && !snap.scene_pending && self.lives.standing() {
                self.world.local_push_blocks()
            } else {
                Vec::new()
            },
            boss_arena: if snap.in_game && !snap.scene_pending && self.lives.standing() {
                self.enemies.active_boss().map(|boss_kind| BossArena {
                    course: snap.course,
                    stage: snap.stage,
                    entrance: snap.entrance,
                    boss_kind,
                })
            } else {
                None
            },
        }
    }

    fn ensure_efx_bank_base(&mut self, memory: &mut Memory, block: u32, player: u32) -> u32 {
        let Some(player_bank) = read_u32(memory, player + OFF_ACTOR_EFLK).filter(|&b| is_heap_ptr(b)) else {
            return 0;
        };
        if read_u32(memory, player_bank + 0x30) != Some(player + OFF_ACTOR_COMP) {
            return 0;
        }
        let mgr_src = read_u32(memory, player_bank + 0x08).filter(|&p| is_heap_ptr(p)).or_else(|| {
            let efx_mgr = read_u32(memory, PTR_EFX_MGR).filter(|&p| is_heap_ptr(p))?;
            read_u32(memory, efx_mgr + 0x10).filter(|&p| is_heap_ptr(p))
        });
        let Some(mgr_src) = mgr_src else {
            return 0;
        };
        let info0_at = block + EFX_OFF_BANK_INFO;
        let cur0_ok = self.efx_bank_mgr == mgr_src
            && read_u32(memory, info0_at + EFX_INFO_READY) == Some(1)
            && read_u32(memory, info0_at + EFX_INFO_MGR_SRC) == Some(mgr_src);
        if !cur0_ok {
            self.efx_bank_slots.clear();
            self.efx_bank_missing.clear();
            self.efx_bank_mgr = mgr_src;
            if let Some(info) = extract_live_bank_info(memory, player_bank, Some(mgr_src), &["PlayerObject"]) {
                self.efx_bank_context = info.context;
                write_efx_bank_info(memory, block, 0, &info);
                self.efx_bank_slots.insert("PlayerObject".to_owned(), 0);
            }
        }
        mgr_src
    }

    fn resolve_efx_bank_slot(&mut self, memory: &mut Memory, block: u32, mgr_src: u32, bank_name: &str) -> Option<u8> {
        if let Some(&slot) = self.efx_bank_slots.get(bank_name) {
            return Some(slot);
        }
        if bank_name == "PlayerObject" {
            return Some(0);
        }
        if mgr_src == 0 || self.efx_bank_missing.contains(bank_name) {
            return None;
        }
        let next_slot = (self.efx_bank_slots.values().copied().max().map_or(1, |m| m.saturating_add(1))) as usize;
        if next_slot >= EFX_BANKS {
            return None;
        }
        let Some(info) = find_eflk_bank(memory, mgr_src, self.efx_bank_context, &[bank_name]) else {
            self.efx_bank_missing.insert(bank_name.to_owned());
            return None;
        };
        write_efx_bank_info(memory, block, next_slot, &info);
        self.efx_bank_slots.insert(bank_name.to_owned(), next_slot as u8);
        Some(next_slot as u8)
    }

    fn sync_efx_mailbox(&mut self, memory: &mut Memory, block: u32, snap: &AlbwSnapshot) {
        if !snap.in_game || snap.scene_pending {
            clear_efx_tx(memory, block);
            return;
        }
        let mut rev_uid: HashMap<u32, (Mac, u32)> = HashMap::with_capacity(self.remote_efx_uids.len());
        for (&(mac, sid), &uid) in &self.remote_efx_uids {
            rev_uid.insert(uid, (mac, sid));
        }
        for i in 0..EFX_MAX_ACTIVE {
            let act = block + EFX_OFF_ACTIVES + i as u32 * EFX_ACT_SIZE;
            let Some(uid) = read_u32(memory, act + EFX_ACT_UID).filter(|&u| u != 0) else { continue };
            if read_u32(memory, act + EFX_ACT_STATUS) == Some(2) {
                if let Some((mac, sid)) = rev_uid.get(&uid).copied() {
                    if let Some(peer) = self.peers.get_mut(&mac) {
                        peer.mark_effect_finished(sid);
                    }
                }
            }
        }
        self.remote_efx_uids.retain(|&(mac, sid), _| self.peers.get(&mac).is_some_and(|peer| peer.active_effects.contains_key(&sid)));

        let mgr_src = self.ensure_efx_bank_base(memory, block, snap.player_ptr);

        let peer_effects: Vec<(Mac, Vec<ActiveEffect>)> = self
            .slots
            .iter()
            .filter_map(|slot| *slot)
            .filter_map(|mac| {
                let peer = self.peers.get(&mac)?;
                let (pose, _) = peer.pose_now()?;
                (pose.course == snap.course && pose.stage == snap.stage).then(|| (mac, peer.desired_effects()))
            })
            .collect();
        let mut records: Vec<(u32, u8, ActiveEffect)> = Vec::new();
        for (mac, list) in peer_effects {
            for eff in list {
                if records.len() >= EFX_MAX_ACTIVE {
                    break;
                }
                let Some(bank_slot) = self.resolve_efx_bank_slot(memory, block, mgr_src, &eff.bank) else {
                    continue;
                };
                let is_new = !self.remote_efx_uids.contains_key(&(mac, eff.sid));
                let uid = self.assign_remote_efx_uid(mac, eff.sid);
                if is_new {
                    push_recent(&mut self.recent_efx, format!("remote:{}/{}", eff.bank, eff.name));
                }
                records.push((uid, bank_slot, eff));
            }
        }
        let tx_off = if self.efx_tx_flip { EFX_OFF_TX_B } else { EFX_OFF_TX_A };
        self.efx_tx_flip = !self.efx_tx_flip;
        let tx = block + tx_off;
        for (idx, (uid, bank_slot, eff)) in records.iter().enumerate() {
            let rec = tx + EFX_TX_HDR_SIZE + idx as u32 * EFX_REC_SIZE;
            let flags = u32::from(eff.once);
            let _ = write_u32(memory, rec + EFX_REC_UID, *uid)
                && write_u32(memory, rec + EFX_REC_KIND, *bank_slot as u32)
                && write_u32(memory, rec + EFX_REC_FLAGS, flags)
                && write_u32(memory, rec + EFX_REC_SELECTORS, eff.selectors[0])
                && write_u32(memory, rec + EFX_REC_SELECTORS + 4, eff.selectors[1])
                && write_u32(memory, rec + EFX_REC_SELECTORS + 8, eff.selectors[2]);
            for (m, &val) in eff.matrix.iter().enumerate() {
                let _ = write_f32(memory, rec + EFX_REC_MATRIX + m as u32 * 4, val);
            }
            write_fixed_cstr(memory, rec + EFX_REC_NAME, 32, &eff.name);
        }
        let _ = write_u32(memory, tx + EFX_TX_COURSE, snap.course as u32)
            && write_u32(memory, tx + EFX_TX_STAGE, snap.stage)
            && write_u32(memory, tx + EFX_TX_COUNT, records.len() as u32)
            && write_u32(memory, tx + EFX_TX_ACTIVE, 1)
            && write_u32(memory, COOP_EFX_TX, tx);
    }

    fn sync_sound_mailbox(&mut self, memory: &mut Memory, block: u32, snap: &AlbwSnapshot) {
        let mut to_play = Vec::new();
        let here = (snap.course, snap.stage);
        for peer in self.peers.values_mut() {
            let same_room = snap.in_game
                && !snap.scene_pending
                && peer.life != Life::Spectating
                && peer.pose_now().is_some_and(|(p, _)| (p.course, p.stage) == here);
            for ev in peer.due_sounds.drain(..) {
                if same_room {
                    to_play.push(ev);
                }
            }
        }
        if !snap.in_game || snap.scene_pending || to_play.is_empty() {
            return;
        }
        for ev in to_play.into_iter().take(SND_PLAY_CAP) {
            self.snd_play_seq = self.snd_play_seq.wrapping_add(1).max(1);
            let seq = self.snd_play_seq;
            let slot = block + EFX_OFF_SND_PLAY + (seq % SND_PLAY_CAP as u32) * SND_PLAY_STRIDE;
            let _ = write_u32(memory, slot + SND_PLAY_SEQ, 0)
                && write_f32(memory, slot + SND_PLAY_POS, ev.pos[0])
                && write_f32(memory, slot + SND_PLAY_POS + 4, ev.pos[1])
                && write_f32(memory, slot + SND_PLAY_POS + 8, ev.pos[2]);
            write_fixed_cstr(memory, slot + SND_PLAY_NAME, 64, &ev.name);
            let _ = write_u32(memory, slot + SND_PLAY_SEQ, seq)
                && write_u32(memory, block + EFX_HDR_SND_PLAY_HEAD, seq);
            push_recent(&mut self.recent_sounds, format!("remote:{}", ev.name));
        }
    }

    fn sync_bomb_damage(&mut self, memory: &mut Memory, snap: &AlbwSnapshot, bomb_friendly_fire: bool) {
        let here = (snap.course, snap.stage);
        let mut blasts = Vec::new();
        for peer in self.peers.values_mut() {
            let same_room = snap.in_game
                && !snap.scene_pending
                && peer.life == Life::Alive
                && peer.pose_now().is_some_and(|(p, _)| (p.course, p.stage) == here);
            for blast in peer.due_bomb_blasts.drain(..) {
                if same_room {
                    blasts.push(blast);
                }
            }
        }
        if !bomb_friendly_fire
            || blasts.is_empty()
            || !snap.in_game
            || snap.scene_pending
            || snap.event_busy
            || !self.lives.standing()
            || snap.hook_version < HOOK_BOMB_HIT
            || !snap.position_finite()
        {
            return;
        }
        if link_merged(memory, snap.player_ptr) {
            return;
        }
        let Some(block) = self.world.block() else { return };
        let player_pos = [snap.pos_x, snap.pos_y, snap.pos_z];
        for blast in blasts {
            if let Some(dir) = bomb_blast_knockback(player_pos, blast.pos, blast.radius) {
                let seq = self.bomb_hit_seq.wrapping_add(1).max(1);
                self.bomb_hit_seq = seq;
                self.bomb_hits_requested = self.bomb_hits_requested.wrapping_add(1);
                let _ = write_f32(memory, block + BOMB_HIT_DIR, dir[0])
                    && write_f32(memory, block + BOMB_HIT_DIR + 4, dir[1])
                    && write_f32(memory, block + BOMB_HIT_DIR + 8, dir[2])
                    && write_u32(memory, block + BOMB_HIT_REQ_SEQ, seq);
                break;
            }
        }
    }

    fn prepare_looks(&mut self, memory: &mut Memory, linear_base: u32, snap: &AlbwSnapshot, local: LinkColour) -> [albw_dye::Look; SLOTS + 1] {
        let mut outfits = [local; SLOTS + 1];
        for (i, mac) in self.slots.iter().enumerate() {
            outfits[i + 1] = mac.and_then(|mac| self.peers.get(&mac)).map_or(LinkColour::Green, |peer| peer.colour);
        }
        let ready = snap.in_game.then(|| read_u32(memory, snap.player_ptr + 0x600)).flatten()
            .filter(|&body| is_heap_ptr(body) && read_u32(memory, body) == Some(BODY_VTABLE))
            .and_then(|body| albw_dye::refresh(memory, linear_base, body, outfits));
        self.dyes_ready = ready.is_some();
        ready.unwrap_or_else(|| outfits.map(|o| o.skin().look()))
    }

    /// Only write the local model override during speculative rendering.
    /// No room traffic, counters, world events or peer simulation.
    pub fn preview_look(&mut self, memory: &mut Memory, linear_base: u32, snap: &AlbwSnapshot, colour: Option<LinkColour>) {
        if let Some(colour) = colour {
            let previous = self.dyes_ready;
            let looks = self.prepare_looks(memory, linear_base, snap, colour);
            self.dyes_ready = previous;
            publish(memory, looks[0]);
        } else if read_u32(memory, COOP_BASE) == Some(COOP_MAGIC) {
            let _ = write_u32(memory, COOP_LOCAL_COLOUR, u32::MAX);
        }
    }

    /// one frame of co-op: the player's Link sent, the others' taken in and
    /// handed to the hook, the dyes kept ready. without a room it puts
    /// everything away, unless `solo_tunic` keeps the chosen tunic active in solo.
    pub fn frame(
        &mut self,
        memory: &mut Memory,
        linear_base: u32,
        room: Option<&Connection>,
        colour: LinkColour,
        solo_tunic: bool,
        bomb_friendly_fire: bool,
        program: u64,
        now: Instant,
    ) {
        let Some(room) = room.filter(|room| room.open()) else {
            if !solo_tunic {
                self.stop(memory);
                return;
            }
            if self.in_room {
                self.stop_room(memory);
            } else if read_u32(memory, COOP_BASE) == Some(COOP_MAGIC)
                && ((0..SLOTS).any(|slot| read_u32(memory, slot_at(slot) + SLOT_ENABLED) == Some(1))
                    || read_u32(memory, COOP_EFX_TX).unwrap_or(0) != 0)
            {
                self.clear_remote_state(memory);
            }
            let snap = AlbwSnapshot::read(memory);
            let looks = self.prepare_looks(memory, linear_base, &snap, colour);
            publish(memory, looks[0]);
            if snap.in_game {
                self.wall_block = crate::albw_wall::wanted().then(|| ensure_wall_block(memory, linear_base).map(|(block, _)| block)).flatten();
                if let Some(block) = self.wall_block {
                    crate::albw_wall::set_enabled(memory, block, crate::albw_wall::enabled());
                    if crate::albw_wall::enabled() {
                        self.wall_palette.frame(memory, linear_base, block, snap.player_ptr, colour, [None; SLOTS]);
                    } else {
                        self.wall_palette.restore(memory);
                    }
                }
            }
            return;
        };
        self.in_room = true;
        let snap = AlbwSnapshot::read(memory);
        self.enemies.sync_room(&snap);
        let mut efx_block = None;
        if snap.in_game {
            ensure_held_heap(memory, linear_base);
            if snap.hook_version >= crate::albw_item::HOOK_ITEM && crate::albw_item::enabled() {
                if let Some((block, reset)) = ensure_item_block(memory, linear_base) {
                    self.items.attach(memory, block, reset);
                }
            }
            self.wall_block = crate::albw_wall::wanted().then(|| ensure_wall_block(memory, linear_base).map(|(block, _)| block)).flatten();
            if let Some(block) = self.wall_block {
                crate::albw_wall::set_enabled(memory, block, crate::albw_wall::enabled());
            }
            if let Some((block, reset)) = ensure_efx_heap(memory, linear_base) {
                if reset {
                    self.efx_ring_seq = 0;
                    self.local_efx_live.clear();
                    self.remote_efx_uids.clear();
                    self.efx_bank_mgr = 0;
                    self.efx_bank_slots.clear();
                    self.efx_bank_missing.clear();
                    self.snd_cap_seq = 0;
                    self.snd_play_seq = 0;
                }
                efx_block = Some(block);
            }
        }
        self.emulated_frame = self.emulated_frame.wrapping_add(1);
        self.record_local_animations(memory, &snap);
        let explosions = self.items.record_local(memory, &snap, self.lives.standing());
        self.record_local_effects(memory, &snap, linear_base);
        self.record_local_sounds(memory, &snap, linear_base);
        for exp in explosions {
            if self.emulated_frame.wrapping_sub(self.last_bomb_efx_frame) <= 4 {
                continue;
            }
            let sid = self.next_local_sid();
            self.next_effect_event_id = self.next_effect_event_id.wrapping_add(1).max(1);
            let mat = [1.0, 0.0, 0.0, exp.pos[0], 0.0, 1.0, 0.0, exp.pos[1], 0.0, 0.0, 1.0, exp.pos[2]];
            self.pending_effect_events.push_back(EffectEvent {
                id: self.next_effect_event_id,
                frame: self.emulated_frame,
                sid,
                bank: "ObjBombS".to_owned(),
                name: "Bomb".to_owned(),
                selectors: [u32::from(exp.lv2), u32::MAX, 0],
                matrix: mat,
                once: true,
            });
            while self.pending_effect_events.len() > 64 {
                self.pending_effect_events.pop_front();
            }
        }
        let hz60 = self.send_rate.uses_60hz(room.is_lan());
        let should_send = if hz60 {
            self.last_sent.is_none_or(|sent| now.duration_since(sent) >= SEND_MIN_GAP_60HZ)
        } else {
            (self.emulated_frame & 1 == 0) && self.last_sent.is_none_or(|sent| now.duration_since(sent) >= SEND_MIN_GAP_30HZ)
        };
        if should_send {
            self.last_sent = Some(now);
            let packet = self.build_packet(memory, &snap, colour, program);
            let bytes = packet.encode();
            room.send_coop(bytes.clone());
            self.last_packet = Some(bytes);
        }
        for (from, bytes) in room.take_coop() {
            if let Some(packet) = Packet::decode(&bytes, program) {
                self.heard(from, packet, now);
            }
        }
        self.peers.retain(|_, peer| now.duration_since(peer.heard) < SILENT);
        self.prune_acked();
        self.assign_slots();
        let looks = self.prepare_looks(memory, linear_base, &snap, colour);
        publish(memory, looks[0]);
        for peer in self.peers.values_mut() {
            peer.tick_frame();
        }
        let reference = room.members().first().map(|member| member.mac);
        self.world_frame(memory, &snap, linear_base, reference, room.mac());
        self.life_frame(memory, &snap);
        self.bump_frame(memory, &snap);
        if !self.told_full && snap.in_game && (0..SLOTS).any(|slot| held_status(memory, slot).contains(&6)) {
            // which of the hook's two checks turned a sword or shield away
            self.told_full = true;
            let renderer = read_u32(memory, 0x0070_B960).unwrap_or(0);
            let (used, most) = (read_u32(memory, renderer + 0x5C).unwrap_or(0), read_u32(memory, renderer + 0x60).unwrap_or(0));
            let needs: Vec<u32> = (0..2)
                .map(|kind| {
                    let resource = local_held(memory, snap.player_ptr, kind, 1).or_else(|| local_held(memory, snap.player_ptr, kind, 0)).map_or(0, |(_, chain)| chain[3]);
                    0x4000 + (0..4).map(|i| read_u32(memory, resource + 0x4C + i * 4).unwrap_or(0)).sum::<u32>()
                })
                .collect();
            log::info!("co-op: a held model was turned away, the renderer holds {used} of {most}, a sword needs 0x{:X} of the heap and a shield 0x{:X}", needs[0], needs[1]);
        }
        for slot in 0..SLOTS {
            let pose = self.slots[slot].and_then(|mac| self.peers.get_mut(&mac)).filter(|peer| peer.life != Life::Spectating).and_then(|peer| peer.pose_now().map(|(pose, anim_seq)| (pose, peer.phase(pose), anim_seq)));
            if let Some(block) = self.wall_block {
                let painting = self.slots[slot]
                    .and_then(|mac| self.peers.get(&mac))
                    .filter(|peer| peer.life != Life::Spectating)
                    .zip(pose.filter(|(pose, ..)| pose.visual.is_some_and(|visual| visual.merged)))
                    .and_then(|(peer, (pose, ..))| peer.painting_now().map(|painting| (painting.clone(), pose.course, pose.stage)));
                self.wall_writers[slot].write(memory, block, slot as u32, painting.as_ref().map(|(painting, course, stage)| (painting, *course, *stage)));
                self.wall_painted[slot] = painting.is_some();
            }
            match pose {
                Some((pose, phases, anim_seq)) if pose.visual.is_none_or(|visual| !visual.merged) => {
                    write_slot(memory, slot, snap.player_ptr, &pose, looks[slot + 1], phases, anim_seq, self.debug.no_held);
                    if let Some(model) = read_u32(memory, slot_at(slot) + SLOT_MODEL) {
                        write_look(memory, model, pose.visual.and_then(|visual| visual.look), pose.yaw);
                    }
                }
                _ => clear_slot(memory, slot),
            }
        }
        if let Some(block) = self.wall_block {
            if crate::albw_wall::enabled() {
                let remote: [Option<LinkColour>; SLOTS] = std::array::from_fn(|slot| self.slots[slot].and_then(|mac| self.peers.get(&mac)).map(|peer| peer.colour));
                self.wall_palette.frame(memory, linear_base, block, snap.player_ptr, colour, remote);
            } else {
                self.wall_palette.restore(memory);
            }
        }
        if let Some(block) = efx_block {
            self.sync_efx_mailbox(memory, block, &snap);
            self.sync_sound_mailbox(memory, block, &snap);
        }
        self.sync_bomb_damage(memory, &snap, bomb_friendly_fire);
        if self.items.attached() {
            let remote_data: Vec<(u32, Vec<crate::albw_item::HeldTool>, Vec<crate::albw_item::ProjectilePose>)> = if self.debug.no_held {
                Vec::new()
            } else {
                self.slots
                    .iter()
                    .flatten()
                    .filter_map(|mac| {
                        let peer = self.peers.get(mac).filter(|p| p.life != Life::Spectating)?;
                        let tag = peer.sender_tag?;
                        let (pose, _) = peer.pose_now()?;
                        ((pose.course, pose.stage) == (snap.course, snap.stage)).then(|| {
                            let (tools, projs) = peer.items_now();
                            let merged = pose.visual.is_some_and(|v| v.merged);
                            (tag, if merged { Vec::new() } else { tools }, projs)
                        })
                    })
                    .collect()
            };
            let refs: Vec<(u32, &[crate::albw_item::HeldTool], &[crate::albw_item::ProjectilePose])> =
                remote_data.iter().map(|(t, tools, projs)| (*t, tools.as_slice(), projs.as_slice())).collect();
            self.items.publish_remote(memory, &snap, &refs);
        }
        if self.debug.trace_anim && snap.in_game {
            if let Some(body) = read_u32(memory, snap.player_ptr + 0x600).filter(|&b| is_heap_ptr(b)) {
                Self::trace_body_anim(memory, "loc", body, self.emulated_frame as f64);
            }
            // the other's model was last posed by the hook from the slot
            // written one tick ago, at that tick's playback frame
            if let (Some(remote), Some(at)) = (read_u32(memory, slot_at(0) + 0x10).filter(|&b| is_heap_ptr(b)), self.traced_play) {
                Self::trace_body_anim(memory, "rem", remote, at);
            }
            self.traced_play = self.slots[0].and_then(|mac| self.peers.get(&mac)).and_then(|peer| peer.play_frame);
        }
        if self.debug.trace_efx && snap.in_game {
            self.trace_effects(memory);
        }
    }

    /// whether the dyes are made and handed to the hook.
    pub fn dyes_ready(&self) -> bool {
        self.dyes_ready
    }

    /// while the game waits on its menu, the others keep the player's Link
    /// where it stands, and are still heard from.
    pub fn keepalive(&mut self, room: Option<&Connection>, program: u64, now: Instant) {
        let Some(room) = room.filter(|room| room.open()) else { return };
        if let Some(bytes) = &self.last_packet {
            if self.last_sent.is_none_or(|sent| now.duration_since(sent) >= SEND_KEEPALIVE) {
                self.last_sent = Some(now);
                room.send_coop(bytes.clone());
            }
        }
        for (from, bytes) in room.take_coop() {
            if let Some(packet) = Packet::decode(&bytes, program) {
                self.heard(from, packet, now);
            }
        }
        self.prune_acked();
    }

    fn heard(&mut self, from: Mac, packet: Packet, now: Instant) {
        let tag = self.ensure_sender_tag();
        let frame = self.emulated_frame;
        let peer = self.peers.entry(from).or_insert_with(|| Peer::new(now));
        peer.push = packet.pushes.iter().find(|(target, _)| *target == tag).map(|(_, step)| (frame, *step));
        for &(ack_tag, ack_id) in &packet.anim_acks {
            if ack_tag == tag {
                peer.acked_event_id = peer.acked_event_id.max(ack_id);
            }
        }
        for &(ack_tag, ack_id) in &packet.effect_acks {
            if ack_tag == tag {
                peer.acked_effect_id = peer.acked_effect_id.max(ack_id);
            }
        }
        for &(ack_tag, ack_id) in &packet.sound_acks {
            if ack_tag == tag {
                peer.acked_sound_id = peer.acked_sound_id.max(ack_id);
            }
        }
        for &(ack_tag, ack_id) in &packet.world_acks {
            if ack_tag == tag {
                peer.acked_world_id = peer.acked_world_id.max(ack_id);
            }
        }
        peer.push_packet(&packet, now);
        let room = packet.pose.map(|p| (p.course, p.stage)).or(peer.world_room);
        if !packet.enemies.is_empty() {
            if let Some((course, stage)) = room {
                self.enemies.receive_poses(packet.sender_tag, packet.frame, course, stage, &packet.enemies);
            }
        }
        if !packet.push_blocks.is_empty() {
            if let Some(room) = room {
                self.world.receive_push_blocks(room, &packet.push_blocks);
            }
        }
    }

    /// gives the slots to the players heard from, keeping each where it was.
    fn assign_slots(&mut self) {
        for slot in self.slots.iter_mut() {
            if slot.is_some_and(|mac| !self.peers.contains_key(&mac)) {
                *slot = None;
            }
        }
        let mut waiting: Vec<Mac> = self.peers.keys().filter(|mac| !self.slots.contains(&Some(**mac))).copied().collect();
        waiting.sort();
        for slot in self.slots.iter_mut().filter(|slot| slot.is_none()) {
            *slot = waiting.pop();
        }
    }

    fn clear_remote_state(&mut self, memory: &mut Memory) {
        if read_u32(memory, COOP_BASE) == Some(COOP_MAGIC) {
            for slot in 0..SLOTS {
                clear_slot(memory, slot);
            }
            let block = read_u32(memory, COOP_EFX_HEAP_BLOCK).unwrap_or(0);
            if block != 0 {
                clear_efx_tx(memory, block);
            } else {
                let _ = write_u32(memory, COOP_EFX_TX, 0);
            }
        }
        if let Some(block) = self.wall_block {
            for slot in 0..SLOTS {
                self.wall_writers[slot].write(memory, block, slot as u32, None);
            }
        }
        self.items.clear_remote(memory);
    }

    fn reset_room_fields(&mut self) {
        self.peers.clear();
        self.slots = [None; SLOTS];
        self.wall_painted = [false; SLOTS];
        self.sequence = 0;
        self.emulated_frame = 0;
        self.sender_tag = fresh_tag(self.sender_tag);
        self.next_anim_event_id = 0;
        self.local_anim = [None; 2];
        self.pending_anim_events.clear();
        self.next_effect_event_id = 0;
        self.pending_effect_events.clear();
        self.local_effects.clear();
        self.efx_ring_seq = 0;
        self.local_efx_live.clear();
        self.last_bomb_efx_frame = 0;
        self.remote_efx_uids.clear();
        self.efx_bank_mgr = 0;
        self.efx_bank_context = [0; 3];
        self.efx_bank_slots.clear();
        self.efx_bank_missing.clear();
        self.efx_tx_flip = false;
        self.snd_cap_seq = 0;
        self.snd_play_seq = 0;
        self.next_sound_event_id = 0;
        self.pending_sound_events.clear();
        self.snd_recent_sent.clear();
        self.recent_efx.clear();
        self.recent_sounds.clear();
        self.last_sent = None;
        self.last_packet = None;
        self.told_full = false;
        self.world.forget();
        self.next_world_event_id = 0;
        self.pending_world_events.clear();
        self.wallet_aligned.clear();
        self.progress.forget();
        self.prog_told.clear();
        self.enemies.forget();
        self.items.forget();
        self.bump.forget();
        self.lives.forget();
        self.bomb_hit_seq = 0;
        self.bomb_hits_requested = 0;
        self.life_warp = None;
        self.freeze_input = false;
        self.spectator_event = None;
        self.pushes_out.clear();
        self.bumped = None;
        self.life_notices.clear();
        self.dismissed_boss = None;
        self.auto_warped_boss = None;
        self.in_room = false;
    }

    fn stop_room(&mut self, memory: &mut Memory) {
        self.clear_remote_state(memory);
        self.enemies.stop(memory);
        self.items.stop(memory);
        self.reset_room_fields();
    }

    /// leaves the room: the others' Links go, the player's own wears his
    /// tunic again.
    pub fn stop(&mut self, memory: &mut Memory) {
        self.clear_remote_state(memory);
        if read_u32(memory, COOP_BASE) == Some(COOP_MAGIC) {
            let _ = write_u32(memory, COOP_LOCAL_COLOUR, u32::MAX);
        }
        self.wall_palette.restore(memory);
        self.enemies.stop(memory);
        self.items.stop(memory);
        self.forget();
    }

    /// a new game: what the mailbox held is gone with the old one.
    pub fn forget(&mut self) {
        self.reset_room_fields();
        self.dyes_ready = false;
    }

    /// what the multiplayer window says of a member of the room.
    pub fn view(&self, mac: Mac, now: Instant) -> Option<PeerView> {
        let peer = self.peers.get(&mac)?;
        let place = peer.samples.back().and_then(|sample| sample.pose.map(|pose| (pose.course, pose.stage)));
        let slot = self.slots.iter().position(|slot| *slot == Some(mac));
        Some(PeerView { colour: peer.colour, place, slot, heard: now.saturating_duration_since(peer.heard) })
    }

    /// where a member's Link stands now, to go there.
    pub fn whereabouts(&self, mac: Mac) -> Option<PositionAnchor> {
        let pose = self.peers.get(&mac)?.samples.back()?.pose?;
        Some(PositionAnchor { course: pose.course, stage: pose.stage, entrance: pose.entrance, x: pose.position[0], y: pose.position[1], z: pose.position[2], yaw_bin: pose.yaw })
    }

    /// the others for the map: their tunic and where their Link is, none
    /// for one between two scenes or watching the others.
    pub fn companions(&self) -> Vec<crate::albw_map::Companion> {
        let mut out: Vec<_> = self
            .peers
            .iter()
            .map(|(&mac, peer)| crate::albw_map::Companion {
                mac,
                colour: peer.colour,
                place: peer.samples.back().and_then(|sample| sample.pose).filter(|_| peer.life != Life::Spectating).map(|pose| crate::albw_map::Place { course: pose.course, floor: pose.floor, at: pose.position }),
            })
            .collect();
        out.sort_by_key(|companion| companion.mac);
        out
    }

    pub fn same_room_companions(&self, course: u8, stage: u32) -> Vec<crate::albw_cam::ScreenCompanion> {
        let mut out: Vec<_> = self
            .peers
            .iter()
            .filter_map(|(&mac, peer)| {
                if peer.life != Life::Alive {
                    return None;
                }
                let (pose, _) = peer.pose_now()?;
                ((pose.course, pose.stage) == (course, stage)).then(|| crate::albw_cam::ScreenCompanion {
                    mac,
                    colour: peer.colour,
                    pos: pose.position,
                    merged: pose.visual.is_some_and(|v| v.merged),
                })
            })
            .collect();
        out.sort_by_key(|c| c.mac);
        out
    }

    pub fn probe_bomb_hits(&self, memory: &mut Memory) -> (u32, u32) {
        let applied = self
            .world
            .block()
            .and_then(|block| read_u32(memory, block + BOMB_HIT_APPLIED))
            .unwrap_or(0);
        (self.bomb_hits_requested, applied)
    }

    pub fn boss_invite(&mut self, snap: &AlbwSnapshot) -> Option<BossInvite> {
        let mut active: Vec<(Mac, BossArena)> = self
            .peers
            .iter()
            .filter_map(|(&mac, peer)| {
                (peer.life == Life::Alive).then_some(peer.boss_arena?).map(|arena| (mac, arena))
            })
            .collect();
        active.sort_by_key(|(mac, _)| *mac);
        if let Some(dismissed) = self.dismissed_boss {
            if !active.iter().any(|(_, a)| (a.course, a.stage) == dismissed) {
                self.dismissed_boss = None;
            }
        }
        if let Some(warped) = self.auto_warped_boss {
            if !active.iter().any(|(_, a)| (a.course, a.stage) == warped) {
                self.auto_warped_boss = None;
            }
        }
        if !self.lives.standing() || !snap.in_game || snap.scene_pending {
            return None;
        }
        let here = (snap.course, snap.stage);
        active.into_iter().find_map(|(peer, arena)| {
            let room = (arena.course, arena.stage);
            (room != here && self.dismissed_boss != Some(room)).then_some(BossInvite { peer, arena })
        })
    }

    pub fn dismiss_boss_invite(&mut self, arena: BossArena) {
        self.dismissed_boss = Some((arena.course, arena.stage));
    }

    pub fn should_auto_join_boss(&mut self, arena: BossArena) -> bool {
        let room = (arena.course, arena.stage);
        if self.auto_warped_boss == Some(room) {
            return false;
        }
        self.auto_warped_boss = Some(room);
        true
    }

    /// what the hook did with a slot last frame: 1 drawn, 2 hidden, 3 could
    /// not build the model, 4 the scene changed under it.
    pub fn slot_status(memory: &mut Memory, slot: usize) -> Option<u32> {
        read_u32(memory, SLOT_BASE + slot as u32 * SLOT_SIZE + SLOT_STATUS)
    }
}

impl Peer {
    fn new(now: Instant) -> Self {
        Self {
            colour: LinkColour::Green,
            samples: VecDeque::new(),
            heard: now,
            play_frame: None,
            avg_lead: TARGET_DELAY_FRAMES,
            held: false,
            last_arrival: None,
            last_delta_ms: 0.0,
            jitter_ms: 0.0,
            phases: 0,
            last_layers: None,
            sender_tag: None,
            last_seen_event_id: 0,
            acked_event_id: 0,
            pending_events: VecDeque::new(),
            layer_state: [None; 2],
            anim_seq: [0; 2],
            last_seen_effect_id: 0,
            acked_effect_id: 0,
            pending_effect_events: VecDeque::new(),
            active_effects: HashMap::new(),
            effect_room: None,
            last_seen_sound_id: 0,
            acked_sound_id: 0,
            pending_sound_events: VecDeque::new(),
            due_sounds: VecDeque::new(),
            due_bomb_blasts: VecDeque::new(),
            last_seen_world_id: 0,
            acked_world_id: 0,
            world_inbox: VecDeque::new(),
            world_room: None,
            wallet: None,
            push: None,
            life: Life::Alive,
            revive: 0,
            paintings: VecDeque::new(),
            items: VecDeque::new(),
            boss_arena: None,
        }
    }

    fn push_packet(&mut self, packet: &Packet, now: Instant) {
        self.colour = LinkColour::from_id(packet.colour).unwrap_or_default();
        if self.sender_tag != Some(packet.sender_tag) {
            let restarted = self.sender_tag.is_some();
            self.sender_tag = Some(packet.sender_tag);
            self.last_seen_event_id = 0;
            self.pending_events.clear();
            self.last_seen_effect_id = 0;
            self.pending_effect_events.clear();
            self.active_effects.clear();
            self.effect_room = None;
            self.last_seen_sound_id = 0;
            self.pending_sound_events.clear();
            self.due_sounds.clear();
            self.due_bomb_blasts.clear();
            self.last_seen_world_id = 0;
            self.world_inbox.clear();
            self.world_room = None;
            if restarted {
                self.samples.clear();
                self.items.clear();
                self.boss_arena = None;
                self.play_frame = None;
                self.avg_lead = TARGET_DELAY_FRAMES;
                self.held = false;
                self.last_arrival = None;
                self.last_delta_ms = 0.0;
                self.jitter_ms = 0.0;
                self.layer_state = [None; 2];
            }
        }
        let initial_packet = self.samples.is_empty();
        self.wallet = packet.wallet;
        self.life = Life::from_wire(packet.life).unwrap_or_default();
        self.revive = packet.revive;
        self.boss_arena = if self.life == Life::Alive && packet.pose.is_some() {
            packet.boss_arena
        } else {
            None
        };
        match &packet.painting {
            Some(painting) => {
                self.paintings.push_back((packet.frame, painting.clone()));
                while self.paintings.len() > PAINTINGS_KEPT {
                    self.paintings.pop_front();
                }
            }
            None => self.paintings.clear(),
        }
        if packet.pose.is_some() {
            if self.items.back().is_none_or(|(f, ..)| packet.frame > *f) {
                self.items.push_back((packet.frame, packet.tools.clone(), packet.projectiles.clone()));
                while self.items.len() > PAINTINGS_KEPT {
                    self.items.pop_front();
                }
            }
        } else {
            self.items.clear();
        }
        self.push_sample(packet.frame, packet.pose, &packet.effects, now);
        for &ev in &packet.anim_events {
            if ev.id <= self.last_seen_event_id {
                continue;
            }
            self.last_seen_event_id = ev.id;
            if initial_packet && ev.frame.saturating_add(16) < packet.frame {
                continue;
            }
            if !self.pending_events.iter().any(|existing| existing.id == ev.id) {
                let pos = self.pending_events.iter().position(|existing| (existing.frame, existing.id) > (ev.frame, ev.id)).unwrap_or(self.pending_events.len());
                self.pending_events.insert(pos, ev);
                while self.pending_events.len() > 64 {
                    self.pending_events.pop_front();
                }
            }
        }
        for ev in &packet.effect_events {
            if ev.id <= self.last_seen_effect_id {
                continue;
            }
            self.last_seen_effect_id = ev.id;
            if initial_packet && ev.frame.saturating_add(16) < packet.frame {
                continue;
            }
            if !self.pending_effect_events.iter().any(|existing| existing.id == ev.id) {
                let pos = self.pending_effect_events.iter().position(|existing| (existing.frame, existing.id) > (ev.frame, ev.id)).unwrap_or(self.pending_effect_events.len());
                self.pending_effect_events.insert(pos, ev.clone());
                while self.pending_effect_events.len() > 64 {
                    self.pending_effect_events.pop_front();
                }
            }
        }
        for ev in &packet.sound_events {
            if ev.id <= self.last_seen_sound_id {
                continue;
            }
            self.last_seen_sound_id = ev.id;
            if initial_packet && ev.frame.saturating_add(16) < packet.frame {
                continue;
            }
            if !self.pending_sound_events.iter().any(|existing| existing.id == ev.id) {
                let pos = self.pending_sound_events.iter().position(|existing| (existing.frame, existing.id) > (ev.frame, ev.id)).unwrap_or(self.pending_sound_events.len());
                self.pending_sound_events.insert(pos, ev.clone());
                while self.pending_sound_events.len() > 64 {
                    self.pending_sound_events.pop_front();
                }
            }
        }
        for ev in &packet.world_events {
            if ev.id <= self.last_seen_world_id {
                continue;
            }
            self.last_seen_world_id = ev.id;
            self.world_inbox.push_back(ev.clone());
            while self.world_inbox.len() > 512 {
                self.world_inbox.pop_front();
            }
        }
    }

    #[cfg(test)]
    fn push(&mut self, frame: u32, pose: Option<Pose>, now: Instant) {
        self.push_sample(frame, pose, &[], now);
    }

    fn push_sample(&mut self, frame: u32, pose: Option<Pose>, effects: &[EffectState], now: Instant) {
        self.heard = now;
        let was_hidden = self.samples.back().is_some_and(|last| last.pose.is_none());
        if let Some(last) = self.samples.back() {
            if frame < last.frame {
                if last.frame - frame > CLOCK_RESYNC_FRAMES as u32 {
                    self.samples.clear();
                    self.play_frame = None;
                    self.avg_lead = TARGET_DELAY_FRAMES;
                    self.held = false;
                    self.last_arrival = None;
                    self.last_delta_ms = 0.0;
                    self.jitter_ms = 0.0;
                    self.pending_events.clear();
                    self.layer_state = [None; 2];
                    self.pending_effect_events.clear();
                    self.active_effects.clear();
                    self.effect_room = None;
                    self.pending_sound_events.clear();
                    self.due_sounds.clear();
                } else {
                    return;
                }
            } else if frame == last.frame {
                return;
            }
        }
        if let Some((prev_at, prev_frame)) = self.last_arrival {
            if frame > prev_frame {
                let dt_ms = now.saturating_duration_since(prev_at).as_secs_f64() * 1000.0;
                let expected_ms = (frame - prev_frame) as f64 * (1000.0 / 60.0);
                let dev = (dt_ms - expected_ms).abs();
                self.last_delta_ms = dt_ms;
                self.jitter_ms += 0.125 * (dev - self.jitter_ms);
            }
        }
        self.last_arrival = Some((now, frame));
        self.samples.push_back(Sample { frame, pose, effects: effects.to_vec() });
        while self.samples.len() > 32 {
            self.samples.pop_front();
        }
        if self.play_frame.is_none() || (was_hidden && pose.is_some()) {
            self.play_frame = Some(frame as f64 - TARGET_DELAY_FRAMES);
            self.avg_lead = TARGET_DELAY_FRAMES;
            self.held = false;
            self.pending_effect_events.clear();
            self.active_effects.clear();
            self.effect_room = None;
            self.pending_sound_events.clear();
            self.due_sounds.clear();
        }
    }

    fn sample_layer_hint(&self, event_frame: u32, layer_idx: usize, index: u32) -> (f32, f32) {
        self.samples
            .iter()
            .filter(|s| s.frame >= event_frame)
            .find_map(|s| s.pose?.visual?.layers[layer_idx].filter(|l| l.index == index))
            .map_or((1.0, 0.0), |l| (l.rate, l.length))
    }

    fn apply_due_events(&mut self) {
        let Some(play) = self.play_frame else { return };
        while let Some(&ev) = self.pending_events.front() {
            if (ev.frame as f64) > play {
                break;
            }
            self.pending_events.pop_front();
            let l = ev.layer as usize;
            if l < 2 {
                let (rate, length) = self.sample_layer_hint(ev.frame, l, ev.index as u32);
                self.layer_state[l] = Some(PeerLayerState { index: ev.index, fade: ev.fade, event_frame: ev.frame, start_frame: ev.start_frame, rate, length });
                self.anim_seq[l] = self.anim_seq[l].wrapping_add(1).max(1);
            }
        }
        while let Some(ev) = self.pending_effect_events.front() {
            if (ev.frame as f64) > play {
                break;
            }
            let ev = self.pending_effect_events.pop_front().unwrap();
            if (ev.frame as f64) + 30.0 < play {
                continue;
            }
            if let Some(radius) = bomb_blast_radius(&ev.bank, &ev.name, ev.selectors) {
                let pos = [ev.matrix[3], ev.matrix[7], ev.matrix[11]];
                let dup = self.due_bomb_blasts.iter().any(|prev| {
                    ev.frame.saturating_sub(prev.frame) <= 4
                        && (prev.pos[0] - pos[0]).hypot(prev.pos[2] - pos[2]) < 0.5
                        && (prev.pos[1] - pos[1]).abs() < 1.0
                });
                if !dup {
                    self.due_bomb_blasts.push_back(PendingBombBlast { pos, radius, frame: ev.frame });
                    while self.due_bomb_blasts.len() > 8 {
                        self.due_bomb_blasts.pop_front();
                    }
                }
            }
            self.active_effects.entry(ev.sid).or_insert(ActiveEffect {
                sid: ev.sid,
                bank: ev.bank,
                name: ev.name,
                selectors: ev.selectors,
                matrix: ev.matrix,
                spawned_frame: if ev.once { play.max(0.0).floor() as u32 } else { ev.frame },
                seen_in_state: false,
                finished: false,
                once: ev.once,
            });
        }
        while let Some(ev) = self.pending_sound_events.front() {
            if (ev.frame as f64) > play {
                break;
            }
            let ev = self.pending_sound_events.pop_front().unwrap();
            if (ev.frame as f64) + 30.0 < play {
                continue;
            }
            self.due_sounds.push_back(ev);
            while self.due_sounds.len() > SND_PLAY_CAP {
                self.due_sounds.pop_front();
            }
        }
        self.sync_effects_at_play_frame();
    }

    fn sync_effects_at_play_frame(&mut self) {
        let Some(play) = self.play_frame else { return };
        let Some(pose) = self.pose_at_frame(play) else {
            self.active_effects.clear();
            self.effect_room = None;
            return;
        };
        let room = (pose.course, pose.stage);
        if self.effect_room.is_some_and(|prev| prev != room) {
            self.active_effects.clear();
        }
        self.effect_room = Some(room);
        let interpolated = self.sample_effects_at_frame(play);
        for st in &interpolated {
            if let Some(act) = self.active_effects.get_mut(&st.sid) {
                if !act.finished {
                    act.matrix = st.matrix;
                    act.selectors = st.selectors;
                    act.seen_in_state = true;
                }
            } else {
                self.active_effects.insert(
                    st.sid,
                    ActiveEffect {
                        sid: st.sid,
                        bank: st.bank.clone(),
                        name: st.name.clone(),
                        selectors: st.selectors,
                        matrix: st.matrix,
                        spawned_frame: play.max(0.0).floor() as u32,
                        seen_in_state: true,
                        finished: false,
                        once: false,
                    },
                );
            }
        }
        self.active_effects.retain(|&sid, act| {
            let in_sample = interpolated.iter().any(|s| s.sid == sid);
            if act.finished {
                return in_sample;
            }
            if in_sample {
                return true;
            }
            if act.once {
                return play < act.spawned_frame as f64 + 1.0;
            }
            if act.seen_in_state {
                return false;
            }
            play <= act.spawned_frame as f64 + 90.0
        });
    }

    fn mark_effect_finished(&mut self, sid: u32) {
        if let Some(act) = self.active_effects.get_mut(&sid) {
            act.finished = true;
        }
    }

    fn desired_effects(&self) -> Vec<ActiveEffect> {
        let mut items: Vec<ActiveEffect> = self.active_effects.values().filter(|act| !act.finished).cloned().collect();
        items.sort_by_key(|act| (act.bank == "PlayerObject", act.spawned_frame, act.sid));
        items
    }

    fn sample_effects_at_frame(&self, target: f64) -> Vec<EffectState> {
        let Some(first) = self.samples.front() else { return Vec::new() };
        let Some(latest) = self.samples.back() else { return Vec::new() };
        let after = self.samples.iter().position(|s| s.frame as f64 >= target);
        let (before, after) = match after {
            Some(0) => return if first.pose.is_some() { first.effects.clone() } else { Vec::new() },
            None => {
                if latest.pose.is_none() {
                    return Vec::new();
                }
                let late_frames = (target - latest.frame as f64).clamp(0.0, MAX_EXTRAPOLATE_FRAMES) as f32;
                let mut out = latest.effects.clone();
                if late_frames > 0.0 {
                    if let Some(prev) = self.samples.len().checked_sub(2).map(|idx| &self.samples[idx]) {
                        let df = latest.frame.saturating_sub(prev.frame) as f32;
                        if (1.0..=8.0).contains(&df) && prev.pose.zip(latest.pose).is_some_and(|(pa, pb)| (pa.course, pa.stage) == (pb.course, pb.stage)) {
                            let scale = late_frames / df;
                            for ef in &mut out {
                                if let Some(pe) = prev.effects.iter().find(|p| p.sid == ef.sid) {
                                    for row in 0..3 {
                                        let i = row * 4 + 3;
                                        ef.matrix[i] += (ef.matrix[i] - pe.matrix[i]) * scale;
                                    }
                                }
                            }
                        }
                    }
                }
                return out;
            }
            Some(index) => (&self.samples[index - 1], &self.samples[index]),
        };
        let (Some(a), Some(b)) = (before.pose, after.pose) else {
            return if after.pose.is_some() { after.effects.clone() } else { before.effects.clone() };
        };
        if (a.course, a.stage) != (b.course, b.stage) {
            return after.effects.clone();
        }
        let span_frames = (after.frame.saturating_sub(before.frame)).max(1) as f64;
        let t = ((target - before.frame as f64) / span_frames).clamp(0.0, 1.0) as f32;
        let mut out = Vec::new();
        for eb in &after.effects {
            if let Some(ea) = before.effects.iter().find(|p| p.sid == eb.sid) {
                let mut blended = eb.clone();
                blended.matrix = std::array::from_fn(|i| ea.matrix[i] + (eb.matrix[i] - ea.matrix[i]) * t);
                if t < 0.5 {
                    blended.selectors = ea.selectors;
                }
                out.push(blended);
            } else if t >= 0.5 {
                out.push(eb.clone());
            }
        }
        if t < 0.5 {
            for ea in &before.effects {
                if !after.effects.iter().any(|p| p.sid == ea.sid) {
                    out.push(ea.clone());
                }
            }
        }
        out
    }

    fn tick_frame(&mut self) {
        let Some(latest) = self.samples.back().map(|s| s.frame as f64) else { return };
        let Some(play) = self.play_frame else {
            self.play_frame = Some(latest - TARGET_DELAY_FRAMES);
            self.avg_lead = TARGET_DELAY_FRAMES;
            self.held = false;
            self.apply_due_events();
            return;
        };
        let lead = latest - play;
        if lead > CLOCK_RESYNC_FRAMES {
            let target = (latest - TARGET_DELAY_FRAMES).max(play);
            self.play_frame = Some(target);
            self.avg_lead = latest - target;
            self.held = false;
            self.apply_due_events();
            return;
        }
        self.avg_lead += 0.08 * (lead - self.avg_lead);
        let error = self.avg_lead - TARGET_DELAY_FRAMES;
        let adjust = if error.abs() <= DEADBAND_FRAMES {
            0.0
        } else {
            ((error.abs() - DEADBAND_FRAMES) * 0.02).min(MAX_CLOCK_ADJUST) * error.signum()
        };
        let step = 1.0 + adjust;
        let limit = latest + MAX_EXTRAPOLATE_FRAMES;
        if play >= limit {
            self.held = true;
        } else {
            let next = (play + step).min(limit).max(play);
            self.held = next >= limit;
            self.play_frame = Some(next);
        }
        self.apply_due_events();
        let keep_after = (self.play_frame.unwrap_or(0.0).max(0.0).floor() as u32).saturating_sub(4);
        while self.samples.len() > 2 && self.samples[1].frame < keep_after {
            self.samples.pop_front();
        }
    }

    fn resolve_layer(&self, target: f64, layer_idx: usize, st: PeerLayerState, fallback: Option<Layer>) -> Option<Layer> {
        if st.index == NO_ANIMATION {
            return None;
        }
        let after_idx = self.samples.iter().position(|s| s.frame as f64 >= target);
        let (before_s, after_s) = match after_idx {
            Some(0) => (None, Some(&self.samples[0])),
            Some(i) => (Some(&self.samples[i - 1]), Some(&self.samples[i])),
            None => (self.samples.back(), None),
        };
        let get_layer = |s: Option<&Sample>| -> Option<(u32, Layer)> {
            let s = s?;
            let l = s.pose?.visual?.layers[layer_idx]?;
            (l.index == st.index as u32).then_some((s.frame, l))
        };
        let post_before = get_layer(before_s).filter(|(f, _)| *f >= st.event_frame);
        let post_after = get_layer(after_s).filter(|(f, _)| *f >= st.event_frame);
        match (post_before, post_after) {
            (Some(_), Some(_)) => fallback.or_else(|| {
                post_before.map(|(bf, mut l)| {
                    advance_layer(&mut l, (target - bf as f64).max(0.0) as f32);
                    l
                })
            }),
            (None, Some((af, lb))) => {
                let span = af.saturating_sub(st.event_frame).max(1) as f64;
                let t = ((target - st.event_frame as f64) / span).clamp(0.0, 1.0) as f32;
                let mut out = lb;
                let mut step = lb.frame - st.start_frame;
                let looped = step < 0.0 && lb.length > 0.0 && -step > lb.length / 2.0 && lb.rate > 0.0;
                if looped {
                    step += lb.length;
                }
                let mut frame = st.start_frame + step * t;
                if looped && frame >= lb.length {
                    frame -= lb.length;
                }
                out.frame = frame.max(0.0);
                out.previous = out.frame;
                Some(out)
            }
            (Some((bf, mut la)), None) => {
                // the game stops an animation where it was the frame before
                // the next one starts and fades out from there: played on up
                // to that frame, never past it
                let until = self.pending_events.iter().find(|ev| ev.layer as usize == layer_idx).map_or(target, |ev| target.min(ev.frame as f64 - 1.0));
                let dt = (until - bf as f64).clamp(0.0, MAX_EXTRAPOLATE_FRAMES) as f32;
                advance_layer(&mut la, dt);
                Some(la)
            }
            (None, None) => {
                let dt = (target - st.event_frame as f64).clamp(0.0, MAX_EXTRAPOLATE_FRAMES) as f32;
                let mut l = Layer {
                    index: st.index as u32,
                    frame: st.start_frame,
                    previous: st.start_frame,
                    rate: st.rate,
                    length: st.length,
                    weight: 0.0,
                    fade_step: 0.0,
                    fade_frames: st.fade,
                };
                advance_layer(&mut l, dt);
                Some(l)
            }
        }
    }

    /// the painting he sent with the pose being played: the newest no later.
    fn painting_now(&self) -> Option<&crate::albw_wall::WallState> {
        let target = self.play_frame?;
        self.paintings.iter().rev().find(|(frame, _)| *frame as f64 <= target).or_else(|| self.paintings.front()).map(|(_, painting)| painting)
    }

    fn items_now(&self) -> (Vec<crate::albw_item::HeldTool>, Vec<crate::albw_item::ProjectilePose>) {
        let Some(target) = self.play_frame else {
            return (Vec::new(), Vec::new());
        };
        if self.items.is_empty() {
            return (Vec::new(), Vec::new());
        }
        let after_idx = self.items.iter().position(|(f, ..)| *f as f64 >= target);
        match after_idx {
            Some(0) => {
                let (_, t, p) = &self.items[0];
                (t.clone(), p.clone())
            }
            None => {
                let (_, t, p) = self.items.back().unwrap();
                (t.clone(), p.clone())
            }
            Some(i) => {
                let (fa, ta, pa) = &self.items[i - 1];
                let (fb, tb, pb) = &self.items[i];
                let span = fb.saturating_sub(*fa).max(1) as f64;
                let alpha = ((target - *fa as f64) / span).clamp(0.0, 1.0) as f32;
                (
                    crate::albw_item::interpolate_tools(ta, tb, alpha),
                    crate::albw_item::interpolate_projectiles(pa, pb, alpha),
                )
            }
        }
    }

    /// the interpolated pose at the current playback game frame, paired with
    /// per-layer animation event sequence counters.
    fn pose_now(&self) -> Option<(Pose, [u32; 2])> {
        let target = self.play_frame?;
        let mut pose = self.pose_at_frame(target)?;
        for i in 0..2 {
            if let Some(st) = self.layer_state[i] {
                pose.animations[i] = st.index;
                pose.transitions[i] = st.fade;
                if let Some(visual) = pose.visual.as_mut() {
                    visual.layers[i] = self.resolve_layer(target, i, st, visual.layers[i]);
                }
            }
        }
        Some((pose, self.anim_seq))
    }

    fn pose_at_frame(&self, target: f64) -> Option<Pose> {
        let first = self.samples.front()?;
        let latest = self.samples.back()?;
        let after = self.samples.iter().position(|s| s.frame as f64 >= target);
        let (before, after) = match after {
            Some(0) => return first.pose,
            None => {
                let latest_pose = latest.pose?;
                let prev = self.samples.len().checked_sub(2).and_then(|idx| self.samples[idx].pose.map(|p| (self.samples[idx].frame, p)));
                let late_frames = (target - latest.frame as f64).clamp(0.0, MAX_EXTRAPOLATE_FRAMES) as f32;
                return Some(extrapolate(prev, (latest.frame, latest_pose), late_frames));
            }
            Some(index) => (&self.samples[index - 1], &self.samples[index]),
        };
        let (Some(a), Some(b)) = (before.pose, after.pose) else { return after.pose.or(before.pose) };
        if (a.course, a.stage) != (b.course, b.stage) {
            return Some(b);
        }
        let span_frames = (after.frame.saturating_sub(before.frame)).max(1) as f32;
        let t = ((target - before.frame as f64) / span_frames as f64).clamp(0.0, 1.0) as f32;
        Some(blend_span(&a, &b, t, span_frames / 60.0))
    }

    /// the count the hook compares to take the animations' places once a
    /// sample, then let them run on between samples.
    fn phase(&mut self, pose: Pose) -> u32 {
        let layers = pose.visual.map(|visual| visual.layers);
        if layers != self.last_layers {
            self.last_layers = layers;
            self.phases = self.phases.wrapping_add(1);
        }
        self.phases
    }
}

/// plays an animation on a few frames. one the game plays once stops on its
/// last frame (a slash, the charge held) and is never taken back to its
/// start; one that loops only goes round its end where two samples show it,
/// a few frames held at worst.
fn advance_layer(layer: &mut Layer, delta_frames: f32) {
    let mut frame = (layer.frame + layer.rate * delta_frames).max(0.0);
    if layer.length > 0.0 {
        frame = frame.min(layer.length);
    }
    layer.frame = frame;
    layer.previous = frame;
}

/// brief extrapolation past the latest sample before holding pose, capped in frames.
fn extrapolate(prev: Option<(u32, Pose)>, (latest_frame, mut latest): (u32, Pose), late_frames: f32) -> Pose {
    if late_frames <= 0.0 {
        return latest;
    }
    if let Some((prev_frame, prev)) = prev {
        let df = latest_frame.saturating_sub(prev_frame) as f32;
        if (1.0..=8.0).contains(&df) && (prev.course, prev.stage) == (latest.course, latest.stage) {
            let scale = late_frames / df;
            let delta: [f32; 3] = std::array::from_fn(|i| (latest.position[i] - prev.position[i]) * scale);
            for (p, d) in latest.position.iter_mut().zip(delta) {
                *p += d;
            }
            let turn = latest.yaw.wrapping_sub(prev.yaw) as i32;
            latest.yaw = latest.yaw.wrapping_add((turn as f32 * scale) as i32 as u32);
            if let Some(visual) = latest.visual.as_mut() {
                for row in 0..3 {
                    visual.matrix[row * 4 + 3] += delta[row];
                    for held in visual.held.iter_mut().flatten() {
                        held.matrix[row * 4 + 3] += delta[row];
                    }
                }
            }
        }
    }
    if let Some(visual) = latest.visual.as_mut() {
        for layer in visual.layers.iter_mut().flatten() {
            advance_layer(layer, late_frames);
        }
    }
    latest
}

/// a pose t of the way from a to b: where he is and how he is turned move
/// smoothly, the rest is the nearer sample's.
#[cfg(test)]
fn blend(a: &Pose, b: &Pose, t: f32) -> Pose {
    blend_span(a, b, t, 1.0 / 30.0)
}

fn blend_span(a: &Pose, b: &Pose, t: f32, span: f32) -> Pose {
    let lerp = |x: f32, y: f32| x + (y - x) * t;
    let mut pose = if t < 0.5 { *a } else { *b };
    pose.position = std::array::from_fn(|i| lerp(a.position[i], b.position[i]));
    let turn = b.yaw.wrapping_sub(a.yaw) as i32;
    pose.yaw = a.yaw.wrapping_add((turn as f32 * t) as i32 as u32);
    if let (Some(va), Some(vb), Some(visual)) = (a.visual, b.visual, pose.visual.as_mut()) {
        visual.matrix = std::array::from_fn(|i| lerp(va.matrix[i], vb.matrix[i]));
        visual.scale = std::array::from_fn(|i| lerp(va.scale[i], vb.scale[i]));
        let span_frames = span.clamp(0.0, 0.1) * 60.0;
        // each animation's place moves on between the two, round its end
        // when it looped in between, or at its own rate across a switch
        for (i, layer) in visual.layers.iter_mut().enumerate() {
            if let (Some(la), Some(lb), Some(layer)) = (va.layers[i], vb.layers[i], layer.as_mut()) {
                if la.index == lb.index && la.length == lb.length {
                    let mut step = lb.frame - la.frame;
                    let looped = step < 0.0 && la.length > 0.0 && -step > la.length / 2.0;
                    if looped {
                        step += la.length;
                    }
                    let mut frame = la.frame + step * t;
                    if looped && frame >= la.length {
                        frame -= la.length;
                    }
                    layer.frame = frame;
                    layer.previous = frame;
                    continue;
                }
            }
            if let Some(layer) = layer.as_mut() {
                let delta = if t < 0.5 { t * span_frames } else { -(1.0 - t) * span_frames };
                advance_layer(layer, delta);
            }
        }
        // what he holds moves with him, the same way
        for (kind, held) in visual.held.iter_mut().enumerate() {
            if let (Some(ha), Some(hb), Some(held)) = (va.held[kind], vb.held[kind], held.as_mut()) {
                if (ha.variant, ha.shown) == (hb.variant, hb.shown) {
                    held.matrix = std::array::from_fn(|i| lerp(ha.matrix[i], hb.matrix[i]));
                    held.scale = std::array::from_fn(|i| lerp(ha.scale[i], hb.scale[i]));
                }
            }
        }
    }
    pose
}

fn slot_at(slot: usize) -> u32 {
    SLOT_BASE + slot as u32 * SLOT_SIZE
}

fn held_at(slot: usize, kind: usize) -> u32 {
    HELD_BASE + slot as u32 * HELD_SLOT_SIZE + kind as u32 * HELD_SIZE
}

/// hands the hook what a Link holds: 1 and the model of the player's own
/// game to build it from, 2 when that game has no such model loaded, 0 for
/// nothing shown.
fn write_held(memory: &mut Memory, slot: usize, player: u32, held: [Option<Held>; 2]) {
    for (kind, held) in held.iter().enumerate() {
        let at = held_at(slot, kind);
        let Some(held) = held.filter(|held| held.shown) else {
            let _ = write_u32(memory, at + HELD_WANTED, 0);
            continue;
        };
        let Some((effective_variant, chain)) = local_held(memory, player, kind, held.variant) else {
            let _ = write_u32(memory, at + HELD_WANTED, 2);
            continue;
        };
        let floats = |memory: &mut Memory, at: u32, values: &[f32]| values.iter().enumerate().all(|(i, &value)| write_f32(memory, at + i as u32 * 4, value));
        let ok = write_u32(memory, at + HELD_VARIANT, effective_variant as u32)
            && chain.iter().enumerate().all(|(i, &word)| write_u32(memory, at + HELD_CHAIN + i as u32 * 4, word))
            && floats(memory, at + HELD_MATRIX, &held.matrix)
            && floats(memory, at + HELD_SCALE, &held.scale);
        let _ = write_u32(memory, at + HELD_WANTED, if ok { 1 } else { 0 });
    }
}

/// hands a pose to the hook, the slot turned on last.
fn write_slot(memory: &mut Memory, slot: usize, player: u32, pose: &Pose, colour: albw_dye::Look, phases: u32, anim_seq: [u32; 2], no_held: bool) {
    if pose.visual.is_some_and(|v| v.hidden) {
        // Hide the entire render slot, while keeping the peer in the room,
        // its position and animation timeline intact.
        clear_slot(memory, slot);
        return;
    }
    let base = slot_at(slot);
    let floats = |memory: &mut Memory, at: u32, values: &[f32]| values.iter().enumerate().all(|(i, &value)| write_f32(memory, at + i as u32 * 4, value));
    let mut ok = write_u32(memory, base + SLOT_COURSE, pose.course as u32)
        && write_u32(memory, base + SLOT_STAGE, pose.stage)
        && floats(memory, base + SLOT_POSITION, &pose.position)
        && write_u32(memory, base + SLOT_YAW, pose.yaw)
        && write_u32(memory, base + SLOT_COLOUR, colour.word())
        && write_u16(memory, base + SLOT_ANIMATIONS, pose.animations[0])
        && write_u16(memory, base + SLOT_ANIMATIONS + 2, pose.animations[1])
        && write_u16(memory, base + SLOT_TRANSITIONS, pose.transitions[0])
        && write_u16(memory, base + SLOT_TRANSITIONS + 2, pose.transitions[1])
        && floats(memory, base + SLOT_SCALE, &[1.0, 1.0, 1.0])
        && write_u32(memory, base + SLOT_ZERO, 0)
        && write_u32(memory, base + SLOT_SEQUENCE, phases)
        && write_u32(memory, COOP_SLOT_ANIM_SEQ_BASE + (slot as u32 * 2) * 4, anim_seq[0])
        && write_u32(memory, COOP_SLOT_ANIM_SEQ_BASE + (slot as u32 * 2 + 1) * 4, anim_seq[1]);
    match pose.visual {
        Some(visual) => {
            let gear = [visual.sword, visual.sword_visible as u32, visual.shield, visual.shield_visible as u32, visual.gloves, visual.boots as u32];
            ok &= gear.iter().enumerate().all(|(i, &value)| write_u32(memory, base + SLOT_GEAR + i as u32 * 4, value))
                && floats(memory, base + SLOT_MATRIX, &visual.matrix)
                && floats(memory, base + SLOT_FINAL_SCALE, &visual.scale);
            for (i, layer) in visual.layers.iter().enumerate() {
                let at = base + SLOT_LAYERS + i as u32 * 0x14;
                ok &= match layer {
                    Some(layer) => write_u32(memory, at, layer.index) && floats(memory, at + 4, &[layer.frame, layer.previous, layer.rate, layer.length]),
                    None => write_u32(memory, at, u32::MAX),
                };
            }
            ok &= write_u32(memory, base + SLOT_VISUAL, 1);
            write_held(memory, slot, player, if no_held { [None; 2] } else { visual.held });
        }
        None => {
            ok &= write_u32(memory, base + SLOT_VISUAL, 0);
            write_held(memory, slot, player, [None; 2]);
        }
    }
    if ok {
        let _ = write_u32(memory, base + SLOT_LEASE, LEASE) && write_u32(memory, base + SLOT_ENABLED, 1);
    }
}

fn write_fixed_cstr(memory: &mut Memory, addr: u32, len: usize, text: &str) {
    let mut buf = vec![0u8; len];
    let bytes = text.as_bytes();
    let copy = bytes.len().min(len.saturating_sub(1));
    buf[..copy].copy_from_slice(&bytes[..copy]);
    memory.write_bytes(addr, &buf);
}

fn clear_efx_tx(memory: &mut Memory, block: u32) {
    let _ = write_u32(memory, COOP_EFX_TX, 0);
    if is_heap_ptr(block) {
        let _ = write_u32(memory, block + EFX_OFF_TX_A + EFX_TX_ACTIVE, 0)
            && write_u32(memory, block + EFX_OFF_TX_A + EFX_TX_COUNT, 0)
            && write_u32(memory, block + EFX_OFF_TX_B + EFX_TX_ACTIVE, 0)
            && write_u32(memory, block + EFX_OFF_TX_B + EFX_TX_COUNT, 0);
        for kind in 0..EFX_BANKS {
            let _ = write_u32(memory, block + EFX_OFF_BANK_INFO + kind as u32 * EFX_INFO_SIZE + EFX_INFO_READY, 0);
        }
    }
}

fn write_efx_bank_info(memory: &mut Memory, block: u32, kind: usize, info: &EflkBankInfo) {
    let base = block + EFX_OFF_BANK_INFO + kind as u32 * EFX_INFO_SIZE;
    let _ = write_u32(memory, base + EFX_INFO_READY, 0)
        && write_u32(memory, base + EFX_INFO_MGR_SRC, info.mgr_src)
        && write_u32(memory, base + EFX_INFO_HDR_VA, info.hdr_va)
        && write_u32(memory, base + EFX_INFO_RAW_SIZE, info.raw_size);
    for (i, &w) in info.context.iter().enumerate() {
        let _ = write_u32(memory, base + EFX_INFO_CONTEXT + i as u32 * 4, w);
    }
    for (i, &w) in info.prefix.iter().enumerate() {
        let _ = write_u32(memory, base + EFX_INFO_PREFIX + i as u32 * 4, w);
    }
    for (i, &w) in info.counts.iter().enumerate() {
        let _ = write_u32(memory, base + EFX_INFO_COUNTS + i as u32 * 4, w);
    }
    write_fixed_cstr(memory, base + EFX_INFO_NAME, 32, &info.name);
    let _ = write_u32(memory, base + EFX_INFO_READY, 1);
}

fn clear_slot(memory: &mut Memory, slot: usize) {
    let _ = write_u32(memory, slot_at(slot) + SLOT_ENABLED, 0);
    for kind in 0..2 {
        let _ = write_u32(memory, held_at(slot, kind) + HELD_WANTED, 0);
    }
}

/// what the hook did with what a slot's Link holds, sword then shield: 1
/// drawn, 2 hidden, 3 not loaded in this game, 5 to 7 could not build it.
pub fn held_status(memory: &mut Memory, slot: usize) -> [u16; 2] {
    std::array::from_fn(|kind| read_u16(memory, held_at(slot, kind) + HELD_STATUS).unwrap_or(0))
}

pub fn read_hook_counters(memory: &mut Memory) -> HookCounters {
    let renderer = read_u32(memory, PTR_RENDERER).filter(|&p| is_heap_ptr(p)).unwrap_or(0);
    HookCounters {
        heartbeat: read_u32(memory, crate::albw_native::SCRATCH_HEARTBEAT).unwrap_or(0),
        update_calls: read_u32(memory, SCRATCH_UPDATE_CALLS).unwrap_or(0),
        frame_calls: read_u32(memory, COOP_FRAME_CALLS).unwrap_or(0),
        slot_calls: std::array::from_fn(|i| read_u32(memory, COOP_SLOT_CALLS + i as u32 * 4).unwrap_or(0)),
        colour_calls: read_u32(memory, SCRATCH_COLOUR_CALLS).unwrap_or(0),
        renderer_used: if renderer != 0 { read_u32(memory, renderer + 0x5C).unwrap_or(0) } else { 0 },
        renderer_cap: if renderer != 0 { read_u32(memory, renderer + 0x60).unwrap_or(0) } else { 0 },
    }
}

pub fn read_tunic_diagnostic(memory: &mut Memory) -> Option<(u32, u32, u32, u32, u32)> {
    let snap = AlbwSnapshot::read(memory);
    let body = read_u32(memory, snap.player_ptr + 0x600).filter(|&b| is_heap_ptr(b)).unwrap_or(0);
    let state_res = if body != 0 { albw_dye::tunic_resource(memory, body).map_or(0, |(_, res)| res) } else { 0 };
    Some((
        read_u32(memory, COOP_LOCAL_COLOUR).unwrap_or(u32::MAX),
        read_u32(memory, albw_dye::DYE_OWNER).unwrap_or(0),
        body,
        state_res,
        read_u32(memory, albw_dye::DYE_SOURCE).unwrap_or(0),
    ))
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct CoopSlotDebugView {
    pub occupied: bool,
    pub label: String,
    pub colour: LinkColour,
    pub mbox_enabled: bool,
    pub play_frame: Option<f64>,
    pub latest_frame: Option<u32>,
    pub lead_frames: Option<f64>,
    pub avg_lead: f64,
    pub extrapolating: bool,
    pub held: bool,
    pub sample_count: usize,
    pub jitter_ms: f64,
    pub last_delta_ms: f64,
    pub peer_anim_seq: [u32; 2],
    pub mbox_anim_seq: [u32; 2],
    pub mbox_anim_applied: [u32; 2],
    pub held_status: [u16; 2],
    pub efx_pending: usize,
    pub efx_active: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct CoopDebugView {
    pub game_running: bool,
    pub room_open: bool,
    pub effective_60hz: bool,
    pub local_frame: u32,
    pub target_delay_frames: f64,
    pub mailbox_magic: u32,
    pub expected_magic: u32,
    pub hook_version: u32,
    pub expected_hook_version: u32,
    pub local_colour: u32,
    pub counters: HookCounters,
    pub held_heap_block: u32,
    pub held_heap_ptr: u32,
    pub held_heap_allocs: u32,
    pub efx_heap_block: u32,
    pub efx_heap_ptr: u32,
    pub efx_heap_allocs: u32,
    pub efx_bank_status: u32,
    pub efx_active_cnt: u32,
    pub efx_ring_head: u32,
    pub efx_retired: u32,
    pub efx_local_active: usize,
    pub efx_tx_pending: usize,
    pub efx_banks: Vec<String>,
    pub recent_efx: Vec<String>,
    pub recent_sounds: Vec<String>,
    pub snd_captured: u32,
    pub snd_played: u32,
    pub peer_count: usize,
    pub slots: [CoopSlotDebugView; SLOTS],
}

fn format_mac(mac: Mac) -> String {
    format!("{:02X}:{:02X}:{:02X}:{:02X}:{:02X}:{:02X}", mac[0], mac[1], mac[2], mac[3], mac[4], mac[5])
}

#[derive(Debug, Clone, Serialize)]
pub struct PeerProbeSummary {
    pub mac: String,
    pub nickname: String,
    pub colour: LinkColour,
    pub sender_tag: Option<u32>,
    pub course: Option<u8>,
    pub stage: Option<u32>,
    pub entrance: Option<u16>,
    pub pos: Option<[f32; 3]>,
    pub drawn: bool,
    pub slot: Option<usize>,
    pub life: &'static str,
    pub heard_ms: u64,
    pub lead_frames: Option<f64>,
    pub jitter_ms: f64,
    pub boss_arena: Option<BossArena>,
}

fn life_label(life: Life) -> &'static str {
    match life {
        Life::Alive => "alive",
        Life::Fallen => "fallen",
        Life::Spectating => "spectating",
    }
}

impl Coop {
    pub fn sender_tag(&self) -> u32 {
        self.sender_tag
    }

    pub fn probe_enemies(&mut self, memory: &mut Memory, local_pos: Option<[f32; 3]>) -> crate::albw_enemy::EnemyProbe {
        self.enemies.probe(memory, Some(&self.world), self.sender_tag, local_pos)
    }

    pub fn probe_world(&self) -> crate::albw_world::WorldProbe {
        self.world.probe()
    }

    pub fn probe_prog(&self) -> crate::albw_prog::ProgProbe {
        self.progress.probe()
    }

    pub fn probe_wall(&self) -> (bool, [bool; SLOTS]) {
        (crate::albw_wall::enabled(), self.wall_painted)
    }

    pub fn probe_items(&mut self, memory: &mut Memory) -> crate::albw_item::ItemProbe {
        self.items.probe(memory)
    }

    pub fn peer_summaries(&self, room: Option<&Connection>, here: Option<(u8, u32)>) -> Vec<PeerProbeSummary> {
        let names: HashMap<Mac, String> = room.map(|c| c.members().into_iter().map(|m| (m.mac, m.nickname)).collect()).unwrap_or_default();
        let now = Instant::now();
        let mut out: Vec<PeerProbeSummary> = self
            .peers
            .iter()
            .map(|(&mac, peer)| {
                let slot = self.slots.iter().position(|&s| s == Some(mac));
                let latest_sample = peer.samples.back();
                let pose = latest_sample.and_then(|s| s.pose.as_ref());
                let place = pose.map(|p| (p.course, p.stage));
                let lead_frames = latest_sample.map(|s| s.frame).zip(peer.play_frame).map(|(l, p)| l as f64 - p);
                PeerProbeSummary {
                    mac: format_mac(mac),
                    nickname: names.get(&mac).cloned().unwrap_or_else(|| format_mac(mac)),
                    colour: peer.colour,
                    sender_tag: peer.sender_tag,
                    course: pose.map(|p| p.course),
                    stage: pose.map(|p| p.stage),
                    entrance: pose.map(|p| p.entrance),
                    pos: pose.map(|p| p.position),
                    drawn: slot.is_some() && place.is_some() && place == here,
                    slot,
                    life: life_label(peer.life),
                    heard_ms: now.saturating_duration_since(peer.heard).as_millis() as u64,
                    lead_frames,
                    jitter_ms: peer.jitter_ms,
                    boss_arena: peer.boss_arena,
                }
            })
            .collect();
        out.sort_by(|a, b| a.mac.cmp(&b.mac));
        out
    }

    pub fn set_trace_flags(
        &mut self,
        enemy: Option<bool>,
        world: Option<bool>,
        prog: Option<bool>,
        anim: Option<bool>,
        efx: Option<bool>,
        no_held: Option<bool>,
    ) {
        if let Some(v) = enemy {
            self.debug.trace_enemy = v;
            self.enemies.trace = v;
        }
        if let Some(v) = world {
            self.debug.trace_world = v;
            self.world.trace = v;
        }
        if let Some(v) = prog {
            self.debug.trace_prog = v;
            self.progress.trace = v;
        }
        if let Some(v) = anim {
            self.debug.trace_anim = v;
        }
        if let Some(v) = efx {
            self.debug.trace_efx = v;
        }
        if let Some(v) = no_held {
            self.debug.no_held = v;
        }
    }

    pub fn debug_view(&self, memory: Option<&mut Memory>, room: Option<&Connection>) -> CoopDebugView {
        let names: HashMap<Mac, String> = room.map(|c| c.members().into_iter().map(|m| (m.mac, m.nickname)).collect()).unwrap_or_default();
        let lan = room.filter(|c| c.open()).is_some_and(Connection::is_lan);
        let (
            game_running,
            mailbox_magic,
            hook_version,
            local_colour,
            counters,
            held_heap_block,
            held_heap_ptr,
            held_heap_allocs,
            efx_heap_block,
            efx_heap_ptr,
            efx_heap_allocs,
            efx_bank_status,
            efx_active_cnt,
            efx_ring_head,
            efx_retired,
            snd_captured,
            snd_played,
            mbox_enabled,
            mbox_anim_seq,
            mbox_anim_applied,
            slot_held,
        ) = match memory {
            Some(memory) => {
                let held_ptr = read_u32(memory, COOP_HELD_HEAP).unwrap_or(0);
                let held_allocs = if is_heap_ptr(held_ptr) { read_u32(memory, held_ptr + 0x88 + 8).unwrap_or(0) } else { 0 };
                let efx_block = read_u32(memory, COOP_EFX_HEAP_BLOCK).unwrap_or(0);
                let efx_ptr = read_u32(memory, COOP_EFX_HEAP).unwrap_or(0);
                let efx_allocs = if is_heap_ptr(efx_ptr) { read_u32(memory, efx_ptr + 0x88 + 8).unwrap_or(0) } else { 0 };
                let (snd_cap, snd_play) = if is_heap_ptr(efx_block) {
                    (
                        read_u32(memory, efx_block + EFX_HDR_SND_CAPTURED).unwrap_or(0),
                        read_u32(memory, efx_block + EFX_HDR_SND_PLAYED).unwrap_or(0),
                    )
                } else {
                    (0, 0)
                };
                let mbox_en = std::array::from_fn(|s| read_u32(memory, slot_at(s) + SLOT_ENABLED).unwrap_or(0) != 0);
                let mbox_seq = std::array::from_fn(|s| [read_u32(memory, COOP_SLOT_ANIM_SEQ_BASE + (s as u32 * 2) * 4).unwrap_or(0), read_u32(memory, COOP_SLOT_ANIM_SEQ_BASE + (s as u32 * 2 + 1) * 4).unwrap_or(0)]);
                let mbox_app = std::array::from_fn(|s| [read_u32(memory, COOP_SLOT_ANIM_APPLIED_BASE + (s as u32 * 2) * 4).unwrap_or(0), read_u32(memory, COOP_SLOT_ANIM_APPLIED_BASE + (s as u32 * 2 + 1) * 4).unwrap_or(0)]);
                let sheld = std::array::from_fn(|s| held_status(memory, s));
                (
                    true,
                    read_u32(memory, COOP_BASE).unwrap_or(0),
                    read_u32(memory, crate::albw_native::SCRATCH_HOOK_VERSION).unwrap_or(0),
                    read_u32(memory, COOP_LOCAL_COLOUR).unwrap_or(u32::MAX),
                    read_hook_counters(memory),
                    read_u32(memory, COOP_HELD_HEAP_BLOCK).unwrap_or(0),
                    held_ptr,
                    held_allocs,
                    efx_block,
                    efx_ptr,
                    efx_allocs,
                    read_u32(memory, COOP_EFX_BANK_STATUS).unwrap_or(0),
                    read_u32(memory, COOP_EFX_ACTIVE_CNT).unwrap_or(0),
                    read_u32(memory, COOP_EFX_RING_HEAD).unwrap_or(0),
                    read_u32(memory, COOP_EFX_RETIRED).unwrap_or(0),
                    snd_cap,
                    snd_play,
                    mbox_en,
                    mbox_seq,
                    mbox_app,
                    sheld,
                )
            }
            None => (
                false,
                0,
                0,
                u32::MAX,
                HookCounters::default(),
                0,
                0,
                0,
                0,
                0,
                0,
                0,
                0,
                0,
                0,
                0,
                0,
                [false; SLOTS],
                [[0; 2]; SLOTS],
                [[0; 2]; SLOTS],
                [[0; 2]; SLOTS],
            ),
        };
        let slots = std::array::from_fn(|s| {
            if let Some(mac) = self.slots[s] {
                if let Some(peer) = self.peers.get(&mac) {
                    let latest = peer.samples.back().map(|sample| sample.frame);
                    let lead = latest.zip(peer.play_frame).map(|(l, p)| l as f64 - p);
                    let extrapolating = lead.is_some_and(|d| d < 0.0) && !peer.held;
                    return CoopSlotDebugView {
                        occupied: true,
                        label: names.get(&mac).cloned().unwrap_or_else(|| format_mac(mac)),
                        colour: peer.colour,
                        mbox_enabled: mbox_enabled[s],
                        play_frame: peer.play_frame,
                        latest_frame: latest,
                        lead_frames: lead,
                        avg_lead: peer.avg_lead,
                        extrapolating,
                        held: peer.held,
                        sample_count: peer.samples.len(),
                        jitter_ms: peer.jitter_ms,
                        last_delta_ms: peer.last_delta_ms,
                        peer_anim_seq: peer.anim_seq,
                        mbox_anim_seq: mbox_anim_seq[s],
                        mbox_anim_applied: mbox_anim_applied[s],
                        held_status: slot_held[s],
                        efx_pending: peer.pending_effect_events.len(),
                        efx_active: peer.active_effects.len(),
                    };
                }
            }
            CoopSlotDebugView {
                occupied: false,
                label: "Empty".to_owned(),
                colour: LinkColour::Green,
                mbox_enabled: mbox_enabled[s],
                play_frame: None,
                latest_frame: None,
                lead_frames: None,
                avg_lead: 0.0,
                extrapolating: false,
                held: false,
                sample_count: 0,
                jitter_ms: 0.0,
                last_delta_ms: 0.0,
                peer_anim_seq: [0; 2],
                mbox_anim_seq: mbox_anim_seq[s],
                mbox_anim_applied: mbox_anim_applied[s],
                held_status: slot_held[s],
                efx_pending: 0,
                efx_active: 0,
            }
        });
        let mut efx_banks: Vec<(u8, String)> = self.efx_bank_slots.iter().map(|(k, &v)| (v, k.clone())).collect();
        efx_banks.sort_by_key(|(slot, _)| *slot);
        CoopDebugView {
            game_running,
            room_open: room.is_some_and(Connection::open),
            effective_60hz: self.send_rate.uses_60hz(lan),
            local_frame: self.emulated_frame,
            target_delay_frames: TARGET_DELAY_FRAMES,
            mailbox_magic,
            expected_magic: COOP_MAGIC,
            hook_version,
            expected_hook_version: HOOK_COOP,
            local_colour,
            counters,
            held_heap_block,
            held_heap_ptr,
            held_heap_allocs,
            efx_heap_block,
            efx_heap_ptr,
            efx_heap_allocs,
            efx_bank_status,
            efx_active_cnt,
            efx_ring_head,
            efx_retired,
            efx_local_active: self.local_effects.len(),
            efx_tx_pending: self.pending_effect_events.len(),
            efx_banks: efx_banks.into_iter().map(|(_, name)| name).collect(),
            recent_efx: self.recent_efx.iter().cloned().collect(),
            recent_sounds: self.recent_sounds.iter().cloned().collect(),
            snd_captured,
            snd_played,
            peer_count: self.peers.len(),
            slots,
        }
    }
}

impl Coop {
    /// one line per frame: for each layer the clip asked for, the fade, and
    /// both clip lists the game blends (the current one at +0C/+14, the one
    /// fading out at +18/+20), each clip's index, frame, rate and weight.
    fn trace_body_anim(memory: &mut Memory, tag: &str, model: u32, at: f64) {
        use std::fmt::Write;
        let mut line = format!("{tag} f={at:.2}");
        for i in 0..2u32 {
            let entry = model + 0x3C + i * 0x20;
            let cur = read_u16(memory, entry + 0x16).unwrap_or(0xFFFF);
            let anim = read_u32(memory, model + 0x4C + i * 0x20).unwrap_or(0);
            if !is_heap_ptr(anim) {
                continue;
            }
            let mode = read_u32(memory, anim).unwrap_or(0);
            let w = read_f32(memory, anim + 0x88).unwrap_or(0.0);
            let step = read_f32(memory, anim + 0x8C).unwrap_or(0.0);
            let afade = read_u32(memory, anim + 0x78).unwrap_or(0);
            let _ = write!(line, " | L{i} cur={cur} m={mode} w={w:.3} s={step:.3} af={afade}");
            for (name, count_at, list_at) in [("A", 0x0Cu32, 0x14u32), ("B", 0x18, 0x20)] {
                let count = read_u32(memory, anim + count_at).unwrap_or(0);
                let list = read_u32(memory, anim + list_at).unwrap_or(0);
                let _ = write!(line, " {name}{count}");
                if is_heap_ptr(list) {
                    for e in 0..count.min(3) {
                        let p = list + e * 0x28;
                        let idx = read_u32(memory, p).unwrap_or(0xFFFF);
                        let fr = read_f32(memory, p + 0x08).unwrap_or(0.0);
                        let rt = read_f32(memory, p + 0x10).unwrap_or(0.0);
                        let ln = read_f32(memory, p + 0x14).unwrap_or(0.0);
                        let ew = read_f32(memory, p + 0x20).unwrap_or(0.0);
                        let _ = write!(line, "[{idx} {fr:.2}/{ln:.0} r{rt:.2} w{ew:.2}]");
                    }
                }
            }
        }
        log::info!(target: "zakuro::anim", "{line}");
    }

    fn trace_effects(&mut self, memory: &mut Memory) {
        if !self.debug.trace_efx {
            return;
        }
        let f = self.emulated_frame;
        let head = read_u32(memory, COOP_EFX_RING_HEAD).unwrap_or(0);
        let active_cnt = read_u32(memory, COOP_EFX_ACTIVE_CNT).unwrap_or(0);
        let bank_status = read_u32(memory, COOP_EFX_BANK_STATUS).unwrap_or(0);
        let retired = read_u32(memory, COOP_EFX_RETIRED).unwrap_or(0);
        let tx = read_u32(memory, COOP_EFX_TX).unwrap_or(0);
        let tx_cnt = if tx != 0 { read_u32(memory, tx + EFX_TX_COUNT).unwrap_or(0) } else { 0 };
        let state = [head ^ (tx_cnt << 24), active_cnt, bank_status, retired];
        if self.last_efx_trace != state || f % 120 == 20 {
            self.last_efx_trace = state;
            let snap = AlbwSnapshot::read(memory);
            let p = snap.player_ptr;
            let pb = read_u32(memory, p + OFF_ACTOR_EFLK).unwrap_or(0);
            let pb30 = if is_heap_ptr(pb) { read_u32(memory, pb + 0x30).unwrap_or(0) } else { 0 };
            let mgr = if is_heap_ptr(pb) { read_u32(memory, pb + 0x08).unwrap_or(0) } else { 0 };
            let wrap = if is_heap_ptr(pb) { read_u32(memory, pb + 0x0C).unwrap_or(0) } else { 0 };
            let wname = if is_heap_ptr(wrap) { read_u32(memory, wrap + 0x08).and_then(|a| read_cstr(memory, a, 32)) } else { None };
            let pars = if is_heap_ptr(wrap) { read_u32(memory, wrap + 0x0C).unwrap_or(0) } else { 0 };
            let hdr = if is_heap_ptr(pars) { read_u32(memory, pars).unwrap_or(0) } else { 0 };
            let cnt0 = if is_heap_ptr(hdr) { read_u32(memory, hdr).unwrap_or(0) } else { 0 };
            let cnt6 = if is_heap_ptr(hdr) { read_u32(memory, hdr + 24).unwrap_or(0) } else { 0 };
            let block = read_u32(memory, COOP_EFX_HEAP_BLOCK).unwrap_or(0);
            let info0_r = if is_heap_ptr(block) { read_u32(memory, block + EFX_OFF_BANK_INFO + EFX_INFO_READY).unwrap_or(99) } else { 88 };
            let eheap = read_u32(memory, COOP_EFX_HEAP).unwrap_or(0);
            let mgr_p = read_u32(memory, COOP_EFX_MGR_PRIVATE).unwrap_or(0);
            let mgr_s = read_u32(memory, COOP_EFX_MGR_SRC).unwrap_or(0);
            let pars0 = read_u32(memory, COOP_EFX_PARSER0).unwrap_or(0);
            let b0 = read_u32(memory, COOP_EFX_BANK0).unwrap_or(0);
            let slot0_en = read_u32(memory, slot_at(0) + SLOT_ENABLED).unwrap_or(0);
            let fcalls = read_u32(memory, COOP_FRAME_CALLS).unwrap_or(0);
            let ucalls = read_u32(memory, SCRATCH_UPDATE_CALLS).unwrap_or(0);
            let tx_act = if is_heap_ptr(tx) { read_u32(memory, tx + EFX_TX_ACTIVE).unwrap_or(99) } else { 88 };
            let tx_c = if is_heap_ptr(tx) { read_u32(memory, tx + EFX_TX_COURSE).unwrap_or(99) } else { 88 };
            let tx_s = if is_heap_ptr(tx) { read_u32(memory, tx + EFX_TX_STAGE).unwrap_or(99) } else { 88 };
            let rec0_name = if tx_cnt > 0 && is_heap_ptr(tx) { read_cstr(memory, tx + EFX_TX_HDR_SIZE + EFX_REC_NAME, 32) } else { None };
            let extracted_ok = is_heap_ptr(pb) && extract_live_bank_info(memory, pb, if is_heap_ptr(mgr) { Some(mgr) } else { None }, &["PlayerObject"]).is_some();
            let done_flag = read_u32(memory, 0x007A_FF20).unwrap_or(99);
            let hb_now = read_u32(memory, 0x007A_FD00).unwrap_or(0);
            let hb_done = read_u32(memory, 0x007A_FCFC).unwrap_or(0);
            let lit_1c9c = read_u32(memory, 0x004A_1C9C).unwrap_or(0);
            let lit_2778 = read_u32(memory, 0x004A_2778).unwrap_or(0);
            let lit_1e4c = read_u32(memory, 0x004A_1CF4).unwrap_or(0);
            let pb_vt = if is_heap_ptr(pb) { read_u32(memory, pb + 0x10).unwrap_or(0) } else { 0 };
            let pb_vt0 = if pb_vt != 0 { read_u32(memory, pb_vt).unwrap_or(0) } else { 0 };
            let pb_vt0_fn0 = if pb_vt0 != 0 { read_u32(memory, pb_vt0).unwrap_or(0) } else { 0 };
            let pw = if is_heap_ptr(mgr_p) { read_u32(memory, mgr_p + 4).unwrap_or(0) } else { 0 };
            let pw_c = if is_heap_ptr(mgr_p) { read_u32(memory, mgr_p + 0xC).unwrap_or(0) } else { 0 };
            let pw_p = if is_heap_ptr(pw) { read_u32(memory, pw + 0xC).unwrap_or(0) } else { 0 };
            let pw_b = if is_heap_ptr(pw) { read_u32(memory, pw + 0x10).unwrap_or(0) } else { 0 };
            let b_54 = if is_heap_ptr(pw_b) { read_u32(memory, pw_b + 0x54).unwrap_or(0) } else { 0 };
            let b_58 = if is_heap_ptr(pw_b) { read_u32(memory, pw_b + 0x58).unwrap_or(0) } else { 0 };
            let b_vt = if is_heap_ptr(pw_b) { read_u32(memory, pw_b + 0x10).unwrap_or(0) } else { 0 };
            let p_h = if is_heap_ptr(pw_p) { read_u32(memory, pw_p).unwrap_or(0) } else { 0 };
            let euse = if is_heap_ptr(eheap) { read_u32(memory, eheap + 0x88 + 8).unwrap_or(0) } else { 0 };
            let ms24 = if is_heap_ptr(mgr_s) { read_u32(memory, mgr_s + 0x24).unwrap_or(0) } else { 0 };
            log::info!(
                target: "zakuro::efx",
                "f={f} ring={head} local={} tx_ev={} tx_cnt={tx_cnt}({rec0_name:?}) act={active_cnt} banks={bank_status:#x} ret={retired} | p=0x{p:X} pb=0x{pb:X} pb30==c={} wname={wname:?} pars=0x{pars:X} hdr=0x{hdr:X} c0={cnt0} c6={cnt6} ext={extracted_ok} info0_r={info0_r} eheap=0x{eheap:X}(u={euse}) mp=0x{mgr_p:X}(pw=0x{pw:X},n={pw_c},p=0x{pw_p:X}[h=0x{p_h:X}],b=0x{pw_b:X}[54=0x{b_54:X},58=0x{b_58:X},vt=0x{b_vt:X}]) ms=0x{mgr_s:X}(ms24=0x{ms24:X}) pbvt=0x{pb_vt:X}->0x{pb_vt0:X}(fn0=0x{pb_vt0_fn0:X}) p0=0x{pars0:X} b0=0x{b0:X} lit=(0x{lit_1c9c:X},0x{lit_2778:X},0x{lit_1e4c:X}) tx=0x{tx:X}(act={tx_act} cs={tx_c}/{tx_s} cur={}/{}) s0={slot0_en} done={done_flag} hb={hb_done}/{hb_now} upd={ucalls} frm={fcalls}",
                self.local_effects.len(),
                self.pending_effect_events.len(),
                pb30 == p + OFF_ACTOR_COMP,
                snap.course,
                snap.stage,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::albw_native;

    fn layer(index: u32, frame: f32, rate: f32, length: f32) -> Layer {
        Layer { index, frame, previous: (frame - 1.0).max(0.0), rate, length, weight: 0.0, fade_step: 0.0, fade_frames: 0 }
    }

    fn pose(x: f32, yaw: u32) -> Pose {
        let matrix = [1.0, 0.0, 0.0, x, 0.0, 1.0, 0.0, 3.0, 0.0, 0.0, 1.0, 50.0];
        Pose {
            course: 0,
            stage: 26,
            entrance: 2,
            floor: None,
            position: [x, 3.0, 50.0],
            yaw,
            animations: [12, NO_ANIMATION],
            transitions: [4, 0],
            visual: Some(Visual {
                hidden: false,
                sword: 1,
                sword_visible: false,
                shield: 0,
                shield_visible: true,
                gloves: 0,
                boots: false,
                merged: false,
                scale: [1.0; 3],
                matrix,
                layers: [Some(layer(12, 3.0, 1.0, 30.0)), None],
                held: [Some(Held { variant: 0, shown: true, matrix, scale: [1.0; 3] }), None],
                look: Some(Look { active: true, snap: false, target: [6.0, 3.5, 47.5], pace: [0.07, 0.5] }),
            }),
        }
    }

    #[test]
    fn a_beam_ends_in_a_burst_played_once_on_both_sides() {
        let matrix = [1.0f32, 0.0, 0.0, 6.0, 0.0, 1.0, 0.0, 3.5, 0.0, 0.0, 1.0, 48.1];
        let start = Instant::now();
        let mut peer = Peer::new(start);
        for frame in 10..14u32 {
            peer.push(frame, Some(pose(6.0, 0)), start + Duration::from_millis(16 * frame as u64));
        }
        peer.pending_effect_events.push_back(EffectEvent {
            id: 1,
            frame: 11,
            sid: 5,
            bank: "ObjSwordBeam".to_owned(),
            name: "Break".to_owned(),
            selectors: [u32::MAX, 0, 0],
            matrix,
            once: true,
        });
        peer.play_frame = Some(11.4);
        peer.apply_due_events();
        assert!(peer.active_effects.get(&5).is_some_and(|act| act.once), "started");
        peer.play_frame = Some(12.4);
        peer.sync_effects_at_play_frame();
        assert!(!peer.active_effects.contains_key(&5), "stopped the frame after, to play out on its own");
    }

    #[test]
    fn the_head_turns_where_the_other_looks() {
        let mut memory = Memory::new(false, 64 * 1024 * 1024);
        let block = memory.phys.allocate(MemoryRegion::Base, 0x3000).unwrap();
        memory.map(0x1400_0000, block.addr, 0x3000, Permission::RW, MemoryState::Private);
        let player = 0x1400_0000;
        let mine = 0x1400_1000;
        let theirs = 0x1400_2000;
        for model in [mine, theirs] {
            assert!(write_u32(&mut memory, model, BODY_VTABLE));
        }
        // the game asked the player's model to look at the weathervane
        assert!(albw_native::write_u8(&mut memory, mine + BODY_LOOK_ACTIVE, 1));
        for (i, v) in [6.0f32, 3.5, 47.5].into_iter().enumerate() {
            assert!(write_f32(&mut memory, mine + BODY_LOOK_TARGET + i as u32 * 4, v));
        }
        assert!(write_f32(&mut memory, mine + BODY_LOOK_PACE, 0.07) && write_f32(&mut memory, mine + BODY_LOOK_PACE + 4, 0.5));
        let look = read_look(&mut memory, mine).expect("a request the game made");
        assert_eq!(look, Look { active: true, snap: false, target: [6.0, 3.5, 47.5], pace: [0.07, 0.5] });

        let mut sent = pose(6.0, 0x8000_0000);
        sent.visual.as_mut().unwrap().look = Some(look);
        let packet = Packet { protocol: PROTOCOL, program: albw_native::TITLE_ID, sequence: 1, frame: 1, sender_tag: 1, colour: 0, pose: Some(sent), anim_events: Vec::new(), anim_acks: Vec::new(), effects: Vec::new(), effect_events: Vec::new(), effect_acks: Vec::new(), sound_events: Vec::new(), sound_acks: Vec::new(), world_events: Vec::new(), world_acks: Vec::new(), wallet: None, pushes: Vec::new(), life: 0, revive: 0, painting: None, enemies: Vec::new(), tools: Vec::new(), projectiles: Vec::new(), push_blocks: Vec::new(), boss_arena: None };
        let heard = Packet::decode(&packet.encode(), albw_native::TITLE_ID).expect("goes through").pose.unwrap();
        write_look(&mut memory, theirs, heard.visual.unwrap().look, heard.yaw);
        assert_eq!(read_look(&mut memory, theirs), Some(look), "the companion's model is asked the same");
        assert_eq!(read_u8(&mut memory, theirs + BODY_LOOK_MADE), Some(1), "as the game's own request leaves it");
        assert_eq!(read_u32(&mut memory, theirs + BODY_FACING), Some(0x8000_0000), "measured from the way he faces");

        // the request ends: the head goes back to rest on its own
        write_look(&mut memory, theirs, Some(Look { active: false, ..look }), heard.yaw);
        assert_eq!(read_u8(&mut memory, theirs + BODY_LOOK_ACTIVE), Some(0));
        assert_eq!(read_u8(&mut memory, theirs + BODY_LOOK_MADE), Some(1), "left for the callback to clear once the head is back");
        write_look(&mut memory, theirs, None, heard.yaw);
        assert_eq!(read_u8(&mut memory, theirs + BODY_LOOK_ACTIVE), Some(0));

        // nothing written to a model that is not Link's, nor taken from a wild packet
        write_look(&mut memory, player, Some(look), 0);
        assert_eq!(read_u8(&mut memory, player + BODY_LOOK_ACTIVE), Some(0));
        let mut wild = packet.clone();
        wild.pose.as_mut().unwrap().visual.as_mut().unwrap().look = Some(Look { target: [f32::NAN, 0.0, 0.0], ..look });
        assert!(Packet::decode(&wild.encode(), albw_native::TITLE_ID).is_none());
    }

    fn pose_packet() -> Packet {
        Packet {
            protocol: PROTOCOL,
            program: albw_native::TITLE_ID,
            sequence: 7,
            frame: 100,
            sender_tag: 0x1122_3344,
            colour: LinkColour::Purple.id(),
            pose: Some(pose(6.0, 0)),
            anim_events: Vec::new(),
            anim_acks: Vec::new(),
            effects: Vec::new(),
            effect_events: Vec::new(),
            effect_acks: Vec::new(),
            sound_events: Vec::new(),
            sound_acks: Vec::new(),
            world_events: Vec::new(),
            world_acks: Vec::new(),
            wallet: None,
            pushes: Vec::new(),
            life: 0,
            revive: 0,
            painting: None,
            enemies: Vec::new(),
            tools: Vec::new(),
            projectiles: Vec::new(),
            push_blocks: Vec::new(),
            boss_arena: None,
        }
    }

    #[test]
    fn visibility_and_flame_clocks_extend_legacy_packets_without_changing_their_prefix() {
        use crate::albw_item::{FlamePhase, ProjectilePose, KIND_FIRE_PILLAR};
        let mut packet = pose_packet();
        let visual = packet.pose.as_mut().unwrap().visual.as_mut().unwrap();
        visual.hidden = true;
        packet.projectiles.push(ProjectilePose {
            serial: 1, kind: KIND_FIRE_PILLAR, variant: 1, mesh_mask: 0, lean: 0.0,
            matrix: visual.matrix, scale: visual.scale, blink: None, chain: Vec::new(),
            flame: Some(FlamePhase { spin: 1.0, scroll: 60.0, fade: 24.0 }),
        });
        let bytes = packet.encode();
        let legacy = postcard::to_allocvec(&packet).unwrap();
        assert!(bytes.starts_with(&legacy));
        let old_reader = postcard::from_bytes::<Packet>(&bytes).unwrap();
        assert!(!old_reader.pose.unwrap().visual.unwrap().hidden);
        assert!(old_reader.projectiles[0].flame.is_none());
        assert_eq!(Packet::decode(&legacy, packet.program), Some(old_reader));
        assert_eq!(Packet::decode(&bytes, packet.program), Some(packet.clone()));
        assert!(Packet::decode(&bytes[..bytes.len() - 1], packet.program).is_none());
        packet.projectiles[0].flame.as_mut().unwrap().spin = f32::NAN;
        assert!(Packet::decode(&packet.encode(), packet.program).is_none());
    }

    #[test]
    fn damage_blink_hides_and_restores_the_whole_slot() {
        let mut memory = Memory::new(false, 64 * 1024 * 1024);
        let block = memory.phys.allocate(MemoryRegion::Base, 0x2000).unwrap();
        memory.map(0x007A_F000, block.addr, 0x2000, Permission::RW, MemoryState::Private);
        let mut sample = pose(6.0, 0);
        for hidden in [false, true, false] {
            sample.visual.as_mut().unwrap().hidden = hidden;
            write_slot(&mut memory, 0, 0, &sample, LinkColour::Red.look(), 3, [5, 7], false);
            assert_eq!(read_u32(&mut memory, slot_at(0) + SLOT_ENABLED), Some(u32::from(!hidden)));
            assert_eq!(read_u32(&mut memory, held_at(0, 0) + HELD_WANTED), Some(if hidden { 0 } else { 2 }));
        }
    }

    #[test]
    fn packets_go_through_for_this_game_only() {
        let packet = pose_packet();
        let bytes = packet.encode();
        assert!(bytes.len() < 400, "a sample stays small, {} bytes", bytes.len());
        assert_eq!(Packet::decode(&bytes, albw_native::TITLE_ID), Some(packet.clone()));
        assert_eq!(Packet::decode(&bytes, 0x0004_0000_0012_5600), None, "another game's");
        let mut wild = packet.clone();
        wild.pose.as_mut().unwrap().position[0] = f32::NAN;
        assert_eq!(Packet::decode(&wild.encode(), albw_native::TITLE_ID), None, "numbers the hook cannot take");
        let mut sword = packet;
        sword.pose.as_mut().unwrap().visual.as_mut().unwrap().held[0].as_mut().unwrap().variant = 4;
        assert_eq!(Packet::decode(&sword.encode(), albw_native::TITLE_ID), None, "a sword the game does not have");
        assert_eq!(Packet::decode(b"junk", albw_native::TITLE_ID), None);
    }

    #[test]
    fn the_others_are_drawn_a_little_behind_and_smoothly() {
        let start = Instant::now();
        let mut peer = Peer::new(start);
        peer.push(0, Some(pose(0.0, 0)), start);
        peer.push(2, Some(pose(4.0, 0x1000_0000)), start + Duration::from_millis(33));
        let between = peer.pose_at_frame(1.0).unwrap();
        assert!((between.position[0] - 2.0).abs() < 0.01, "halfway, {}", between.position[0]);
        assert!((between.visual.unwrap().matrix[3] - 2.0).abs() < 0.01, "the transform too");
        assert!((between.visual.unwrap().held[0].unwrap().matrix[3] - 2.0).abs() < 0.01, "and the sword in his hand");
        assert_eq!(between.yaw, 0x0800_0000);

        // brief extrapolation when buffer runs dry, then held pose, never backwards
        let ext = peer.pose_at_frame(3.5).unwrap();
        assert!((ext.position[0] - 7.0).abs() < 0.01, "extrapolated 1.5 frames, {}", ext.position[0]);
        let late = peer.pose_at_frame(120.0).unwrap();
        assert!((late.position[0] - 10.0).abs() < 0.01, "held at 3 frames max extrapolation, {}", late.position[0]);
        assert_eq!(peer.phase(late), 1);
        assert_eq!(peer.phase(late), 1, "the same places are taken once");

        // an animation that looped between two samples goes round its end
        let at = |frame: f32| {
            let mut pose = pose(0.0, 0);
            pose.visual.as_mut().unwrap().layers[0] = Some(layer(1, frame, 1.0, 119.0));
            pose
        };
        let round = blend(&at(118.0), &at(2.0), 0.5).visual.unwrap().layers[0].unwrap();
        assert!((round.frame - 0.5).abs() < 0.01, "past its end and round, {}", round.frame);
        let on = extrapolate(None, (10, at(118.0)), 3.0).visual.unwrap().layers[0].unwrap();
        assert!((on.frame - 119.0).abs() < 0.01, "played on to its end with nothing showing it loops, {}", on.frame);

        // one the game plays once rests on its last frame, as the slash (11
        // frames) and the 51 frames held after the L button do: never back
        // to its first
        let ended = |index: u32, length: f32| {
            let mut pose = pose(0.0, 0);
            pose.visual.as_mut().unwrap().layers[0] = Some(layer(index, length, 1.0, length));
            pose
        };
        let held = blend(&ended(83, 51.0), &ended(83, 51.0), 0.43).visual.unwrap().layers[0].unwrap();
        assert!((held.frame - 51.0).abs() < 0.01, "a held end stays held, {}", held.frame);
        let mut next = pose(0.0, 0);
        next.visual.as_mut().unwrap().layers[0] = Some(layer(79, 0.0, 1.0, 27.0));
        let leaving = blend_span(&ended(23, 11.0), &next, 0.43, 1.0 / 60.0).visual.unwrap().layers[0].unwrap();
        assert!((leaving.index, leaving.frame) == (23, 11.0), "the slash fades out from its end, {leaving:?}");
        let late = extrapolate(None, (10, ended(23, 11.0)), 2.0).visual.unwrap().layers[0].unwrap();
        assert!((late.frame - 11.0).abs() < 0.01, "and holds it when samples are late, {}", late.frame);
    }

    #[test]
    fn an_animation_left_holds_where_the_game_stopped_it() {
        let start = Instant::now();
        let mut peer = Peer::new(start);
        let mut running = pose(0.0, 0);
        running.visual.as_mut().unwrap().layers[0] = Some(layer(11, 41.14, 2.5, 60.0));
        let mut stopping = pose(0.0, 0);
        stopping.visual.as_mut().unwrap().layers[0] = Some(layer(79, 0.0, 1.0, 27.0));
        peer.push(100, Some(running), start);
        peer.push(101, Some(stopping), start + Duration::from_millis(16));
        let run = PeerLayerState { index: 11, fade: 0, event_frame: 90, start_frame: 0.0, rate: 2.5, length: 60.0 };
        peer.pending_events.push_back(AnimEvent { id: 9, frame: 101, layer: 0, index: 79, fade: 6, start_frame: 0.0, weight: 0.83 });
        let held = peer.resolve_layer(100.93, 0, run, None).unwrap();
        assert!((held.frame - 41.14).abs() < 0.01, "the run fades out from the frame the game left it on, {}", held.frame);
        peer.pending_events.clear();
        let on = peer.resolve_layer(100.93, 0, run, None).unwrap();
        assert!((on.frame - (41.14 + 0.93 * 2.5)).abs() < 0.01, "with no switch known it plays on, {}", on.frame);
    }

    #[test]
    fn frame_clock_stays_within_five_percent_under_jitter() {
        // simulate sender at 60Hz walking at constant speed v=2.0/frame, with 0..40ms FIFO TCP jitter
        let start = Instant::now();
        let v = 2.0f32;
        let frame_ms = 1000.0 / 60.0;
        let mut peer = Peer::new(start);
        let mut seed = 0x1234_5678u32;
        let mut deliveries: Vec<(f64, u32)> = Vec::new();
        let mut last_arrival = 0.0f64;
        for f in 0..240u32 {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            let jitter_ms = (seed % 41) as f64;
            let arrival = (f as f64 * frame_ms + jitter_ms).max(last_arrival);
            last_arrival = arrival;
            deliveries.push((arrival, f));
        }

        let mut next_rx = 0usize;
        let mut positions = Vec::new();
        for rx in 0..235u32 {
            let rx_ms = rx as f64 * frame_ms;
            let now = start + Duration::from_secs_f64(rx_ms / 1000.0);
            while next_rx < deliveries.len() && deliveries[next_rx].0 <= rx_ms {
                let sf = deliveries[next_rx].1;
                peer.push(sf, Some(pose(sf as f32 * v, 0)), now);
                next_rx += 1;
            }
            peer.tick_frame();
            if let Some((p, _)) = peer.pose_now() {
                if peer.play_frame.is_some_and(|pf| pf >= 1.0) {
                    positions.push(p.position[0]);
                }
            }
        }
        assert!(positions.len() > 150, "steady playback window too short: {}", positions.len());
        let mut max_rel_err = 0.0f32;
        for pair in positions.windows(2) {
            let step = pair[1] - pair[0];
            let err = (step - v).abs() / v;
            if err > max_rel_err {
                max_rel_err = err;
            }
            assert!(step >= 0.0, "playback must never move backwards: {step}");
        }
        assert!(max_rel_err <= 0.05, "step variance exceeded 5%: {max_rel_err}");

        // silence after moving: brief extrapolation up to 3 frames, then held, never backwards on resume
        let before_silence = *positions.last().unwrap();
        let mut after_silence = Vec::new();
        for _ in 0..15 {
            peer.tick_frame();
            after_silence.push(peer.pose_now().unwrap().0.position[0]);
        }
        assert!(after_silence[0] >= before_silence);
        assert!((after_silence.last().unwrap() - after_silence[after_silence.len() - 2]).abs() < 1e-4, "held pose once buffer ran dry");
        // resume at latest frame: play_frame must not step backwards
        let latest_f = peer.samples.back().unwrap().frame;
        for f in (latest_f + 1)..(latest_f + 15) {
            peer.push(f, Some(pose(f as f32 * v, 0)), start);
        }
        peer.tick_frame();
        let resumed = peer.pose_now().unwrap().0.position[0];
        assert!(resumed >= *after_silence.last().unwrap() - 0.01, "never moved backwards after silence: {} -> {}", after_silence.last().unwrap(), resumed);
    }

    #[test]
    fn send_rate_defaults_to_60hz_on_lan_and_30hz_online() {
        assert!(CoopSendRate::Auto.uses_60hz(true));
        assert!(!CoopSendRate::Auto.uses_60hz(false));
        assert!(CoopSendRate::Hz60.uses_60hz(false));
        assert!(!CoopSendRate::Hz30.uses_60hz(true));
    }

    #[test]
    fn slots_go_to_the_mailbox_and_away_with_the_room() {
        let mut memory = Memory::new(false, 64 * 1024 * 1024);
        let block = memory.phys.allocate(MemoryRegion::Base, 0x2000).unwrap();
        memory.map(0x007A_F000, block.addr, 0x2000, Permission::RW, MemoryState::Private);
        write_slot(&mut memory, 1, 0, &pose(6.0, 0x4000_0000), LinkColour::Red.look(), 3, [5, 7], false);
        let base = slot_at(1);
        assert_eq!(read_u32(&mut memory, base + SLOT_ENABLED), Some(1));
        assert_eq!(read_u32(&mut memory, base + SLOT_LEASE), Some(LEASE));
        assert_eq!(read_u32(&mut memory, base + SLOT_STAGE), Some(26));
        assert_eq!(read_f32(&mut memory, base + SLOT_POSITION), Some(6.0));
        assert_eq!(read_u32(&mut memory, base + SLOT_COLOUR), Some(3), "the first dye");
        assert_eq!(read_u32(&mut memory, held_at(1, 0) + HELD_WANTED), Some(2), "a sword this game has not loaded");
        assert_eq!(read_u32(&mut memory, held_at(1, 1) + HELD_WANTED), Some(0), "no shield shown");
        assert!(held_at(SLOTS, 0) <= HELD_DESCRIPTOR && HELD_DESCRIPTOR + 0x40 <= 0x007B_0000, "what they hold, apart from the rest");
        assert_eq!(read_u16(&mut memory, base + SLOT_ANIMATIONS), Some(12));
        assert_eq!(read_u32(&mut memory, base + SLOT_SEQUENCE), Some(3));
        assert_eq!(read_u32(&mut memory, COOP_SLOT_ANIM_SEQ_BASE + 8), Some(5));
        assert_eq!(read_u32(&mut memory, COOP_SLOT_ANIM_SEQ_BASE + 12), Some(7));
        assert!(COOP_SLOT_ANIM_APPLIED_BASE + SLOTS as u32 * 8 <= 0x007B_0000, "anim sequence state fits inside mailbox page");
        assert_eq!(read_u32(&mut memory, base + SLOT_VISUAL), Some(1));
        assert_eq!(read_f32(&mut memory, base + SLOT_MATRIX + 12), Some(6.0));
        assert_eq!(read_u32(&mut memory, base + SLOT_LAYERS + 0x14), Some(u32::MAX), "the second animation is none");
        assert!(base + SLOT_SIZE <= 0x007A_FD00, "the mailbox ends before the warp's scratch");

        // a state loaded out of a room brings back the mailbox it was saved with
        assert!(write_u32(&mut memory, COOP_BASE, COOP_MAGIC) && write_u32(&mut memory, COOP_LOCAL_COLOUR, 2));
        let mut coop = Coop::default();
        coop.frame(&mut memory, 0x1400_0000, None, LinkColour::Blue, false, true, albw_native::TITLE_ID, Instant::now());
        assert_eq!(read_u32(&mut memory, base + SLOT_ENABLED), Some(0));
        assert_eq!(read_u32(&mut memory, held_at(1, 0) + HELD_WANTED), Some(0), "nor what he held");
        assert_eq!(read_u32(&mut memory, COOP_LOCAL_COLOUR), Some(u32::MAX), "his own tunic again");

        // solo_tunic keeps COOP_LOCAL_COLOUR active outside a room while keeping remote slots disabled
        write_slot(&mut memory, 1, 0, &pose(6.0, 0x4000_0000), LinkColour::Red.look(), 3, [5, 7], false);
        coop.frame(&mut memory, 0x1400_0000, None, LinkColour::Blue, true, true, albw_native::TITLE_ID, Instant::now());
        assert_eq!(read_u32(&mut memory, base + SLOT_ENABLED), Some(0));
        assert_eq!(read_u32(&mut memory, COOP_LOCAL_COLOUR), Some(1));

        // and one loaded in a room, from before it, takes the mailbox away
        assert!(write_u32(&mut memory, COOP_BASE, 0));
        publish(&mut memory, LinkColour::MailRed.look());
        assert_eq!(read_u32(&mut memory, COOP_BASE), Some(COOP_MAGIC), "the next frame opens it again");
        assert_eq!(read_u32(&mut memory, COOP_LOCAL_COLOUR), Some(2), "the game's red mail");

        // debug toggle suppresses held items while leaving the rest of the slot intact
        write_slot(&mut memory, 1, 0, &pose(6.0, 0x4000_0000), LinkColour::Red.look(), 3, [5, 7], true);
        assert_eq!(read_u32(&mut memory, held_at(1, 0) + HELD_WANTED), Some(0), "sword suppressed when no_held");
        assert_eq!(read_u32(&mut memory, held_at(1, 1) + HELD_WANTED), Some(0), "shield suppressed when no_held");
    }

    #[test]
    fn held_heap_block_is_allocated_reused_and_recovered() {
        let mut memory = Memory::new(false, 64 * 1024 * 1024);
        let mailbox = memory.phys.allocate(MemoryRegion::Base, 0x2000).unwrap();
        memory.map(0x007A_F000, mailbox.addr, 0x2000, Permission::RW, MemoryState::Private);
        let linear_base = 0x1400_0000;

        assert!(ensure_held_heap(&mut memory, linear_base));
        let block = read_u32(&mut memory, COOP_HELD_HEAP_BLOCK).unwrap();
        assert!(block >= linear_base);
        let mapping = *memory.mapping_at(block).unwrap();
        assert_eq!(mapping.state, MemoryState::Continuous);
        assert!(mapping.size >= HELD_HEAP_SIZE);
        let mut magic = [0u8; 8];
        memory.read_bytes(block, &mut magic);
        assert_eq!(magic, HELD_HEAP_MAGIC);

        let fake_heap = block + 0x100;
        assert!(write_u32(&mut memory, COOP_HELD_HEAP, fake_heap));
        assert!(ensure_held_heap(&mut memory, linear_base));
        assert_eq!(read_u32(&mut memory, COOP_HELD_HEAP_BLOCK), Some(block));
        assert_eq!(read_u32(&mut memory, COOP_HELD_HEAP), Some(fake_heap), "valid block preserves guest heap pointer");

        // simulate savestate restoring pre-heap mailbox words while mapping persists or clears
        assert!(write_u32(&mut memory, COOP_HELD_HEAP_BLOCK, 0));
        assert!(write_u32(&mut memory, COOP_HELD_HEAP, 0xDEADBEEF));
        assert!(ensure_held_heap(&mut memory, linear_base));
        assert_eq!(read_u32(&mut memory, COOP_HELD_HEAP_BLOCK), Some(block));
        assert_eq!(read_u32(&mut memory, COOP_HELD_HEAP), Some(0), "recovered block resets guest heap pointer for re-init");
    }

    #[test]
    fn animation_frames_advance_smoothly_across_animation_switch() {
        let mut a = pose(0.0, 0);
        a.visual.as_mut().unwrap().layers[0] = Some(layer(1, 10.0, 1.0, 30.0));
        let mut b = pose(0.0, 0);
        b.animations[0] = 2;
        b.visual.as_mut().unwrap().layers[0] = Some(layer(2, 2.0, 1.0, 20.0));

        let early = blend_span(&a, &b, 0.25, 1.0 / 30.0).visual.unwrap().layers[0].unwrap();
        assert_eq!(early.index, 1);
        assert!((early.frame - 10.5).abs() < 0.01, "outgoing animation keeps advancing, {}", early.frame);

        let mid = blend_span(&a, &b, 0.75, 1.0 / 30.0).visual.unwrap().layers[0].unwrap();
        assert_eq!(mid.index, 2);
        assert!((mid.frame - 1.5).abs() < 0.01, "incoming animation progresses toward sample frame, {}", mid.frame);

        // incoming starting at frame 0 clamps cleanly instead of wrapping backwards to clip end
        b.visual.as_mut().unwrap().layers[0] = Some(layer(2, 0.2, 1.0, 20.0));
        let zero_clamp = blend_span(&a, &b, 0.5, 1.0 / 30.0).visual.unwrap().layers[0].unwrap();
        assert_eq!(zero_clamp.frame, 0.0);
    }

    #[test]
    fn sender_detects_every_frame_transition_even_at_30hz_and_same_id_retrigger() {
        let mut memory = Memory::new(false, 64 * 1024 * 1024);
        for (va, size) in [(0x0070_9000u32, 0xA000u32), (0x0800_0000u32, 0x10000u32)] {
            let block = memory.phys.allocate(MemoryRegion::Base, size).unwrap();
            memory.map(va, block.addr, size, Permission::RW, MemoryState::Private);
        }
        let game = 0x0800_0000u32;
        let event_mgr = 0x0800_1000u32;
        let task_mgr = 0x0800_2000u32;
        let singleton = 0x0800_3000u32;
        let player = 0x0800_4000u32;
        let model = 0x0800_5000u32;
        let anim0 = 0x0800_6000u32;
        let act0 = 0x0800_7000u32;
        let anim1 = 0x0800_8000u32;
        let act1 = 0x0800_9000u32;
        memory.write_bytes(task_mgr + albw_native::OFF_TASK_MODE, &[0]);
        memory.write_bytes(game + albw_native::OFF_GAME_SCENE_REQUEST, &[0xFF]);
        memory.write_bytes(player + albw_native::OFF_PLAYER_HEALTH, &[12, 12]);
        let _ = write_u32(&mut memory, albw_native::PTR_GAME_MGR, game)
            && write_u32(&mut memory, albw_native::PTR_EVENT_MGR, event_mgr)
            && write_u32(&mut memory, albw_native::PTR_TASK_MGR, task_mgr)
            && write_u32(&mut memory, albw_native::PTR_PLAYER_SINGLETON, singleton)
            && write_u32(&mut memory, task_mgr, albw_native::TASK_MGR_VTABLE)
            && write_u32(&mut memory, singleton + albw_native::OFF_PLAYER_FROM_SINGLETON, player)
            && write_f32(&mut memory, player + albw_native::OFF_ACTOR_POS_X, 0.0)
            && write_f32(&mut memory, player + albw_native::OFF_ACTOR_POS_Y, 0.0)
            && write_f32(&mut memory, player + albw_native::OFF_ACTOR_POS_Z, 0.0)
            && write_u32(&mut memory, player + 0x600, model)
            && write_u32(&mut memory, model, BODY_VTABLE)
            && write_u32(&mut memory, model + 0x4C, anim0)
            && write_u32(&mut memory, anim0 + 0x14, act0)
            && write_u32(&mut memory, model + 0x6C, anim1)
            && write_u32(&mut memory, anim1 + 0x14, act1);

        let set_layer = |mem: &mut Memory, entry: u32, anim: u32, act: u32, cur: u16, playing: u32, fade: u32, weight: f32, step: f32, fr: f32, len: f32| {
            let _ = write_u16(mem, entry + 0x16, cur)
                && write_u32(mem, anim + 0x0C, playing)
                && write_u32(mem, anim + 0x78, fade)
                && write_f32(mem, anim + 0x88, weight)
                && write_f32(mem, anim + 0x8C, step)
                && write_u32(mem, act, cur as u32)
                && write_f32(mem, act + 0x08, fr)
                && write_f32(mem, act + 0x0C, fr)
                && write_f32(mem, act + 0x10, 1.0)
                && write_f32(mem, act + 0x14, len);
        };

        let mut coop = Coop::default();
        let snap = AlbwSnapshot::read(&mut memory);
        assert!(snap.in_game && !snap.scene_pending);

        // frame 1: idle (cur=1)
        coop.emulated_frame = 1;
        set_layer(&mut memory, model + 0x3C, anim0, act0, 1, 1, 6, 0.0, 0.167, 5.0, 119.0);
        set_layer(&mut memory, model + 0x5C, anim1, act1, NO_ANIMATION, 0, 0, 0.0, 0.1, 0.0, 0.0);
        coop.record_local_animations(&mut memory, &snap);
        assert_eq!(coop.pending_anim_events.len(), 1);

        // frame 2: instant slash windup (cur=23, fade=0), skipped if 30 Hz sent only odd frames
        coop.emulated_frame = 2;
        set_layer(&mut memory, model + 0x3C, anim0, act0, 23, 1, 0, 0.0, 1.0, 0.0, 11.0);
        coop.record_local_animations(&mut memory, &snap);

        // frame 3: 1-frame transient spin windup (cur=25, fade=0)
        coop.emulated_frame = 3;
        set_layer(&mut memory, model + 0x3C, anim0, act0, 25, 1, 0, 0.0, 1.0, 0.0, 7.0);
        coop.record_local_animations(&mut memory, &snap);

        // frame 6: re-trigger same animation ID (25 -> 25 with rewind)
        coop.emulated_frame = 5;
        set_layer(&mut memory, model + 0x3C, anim0, act0, 25, 1, 0, 0.0, 1.0, 3.0, 7.0);
        coop.record_local_animations(&mut memory, &snap);
        coop.emulated_frame = 6;
        set_layer(&mut memory, model + 0x3C, anim0, act0, 25, 1, 0, 0.0, 1.0, 0.0, 7.0);
        coop.record_local_animations(&mut memory, &snap);

        // frame 7: upper layer starts slash then stops with 0xFFFF fade-out
        coop.emulated_frame = 7;
        set_layer(&mut memory, model + 0x5C, anim1, act1, 23, 1, 0, 0.0, 1.0, 0.0, 11.0);
        coop.record_local_animations(&mut memory, &snap);
        coop.emulated_frame = 8;
        set_layer(&mut memory, model + 0x5C, anim1, act1, NO_ANIMATION, 0, 0, 0.9, 0.1, 0.0, 0.0);
        coop.record_local_animations(&mut memory, &snap);

        let events: Vec<_> = coop.pending_anim_events.iter().copied().collect();
        assert_eq!(events.len(), 6, "captured all transitions including same-id retrigger and stop: {events:?}");
        assert_eq!((events[1].frame, events[1].index, events[1].fade), (2, 23, 0));
        assert_eq!((events[2].frame, events[2].index, events[2].fade), (3, 25, 0));
        assert_eq!((events[3].frame, events[3].index), (6, 25));
        assert_eq!((events[4].layer, events[4].index), (1, 23));
        assert_eq!((events[5].layer, events[5].index, events[5].fade), (1, NO_ANIMATION, 10), "upper-layer stop never hard-cuts");
    }

    #[test]
    fn anim_events_deliver_reliably_until_acked_and_apply_at_exact_play_frame() {
        let start = Instant::now();
        let peer_mac: Mac = [1, 2, 3, 4, 5, 6];
        let mut peer = Peer::new(start);

        // packet at frame 102 delivers both an unacked event from skipped frame 101 and current 102
        let mut p102 = pose(2.0, 0);
        p102.animations = [1, NO_ANIMATION];
        let ev101 = AnimEvent { id: 2, frame: 101, layer: 0, index: 23, fade: 0, start_frame: 0.0, weight: 0.0 };
        let ev102 = AnimEvent { id: 3, frame: 102, layer: 0, index: 25, fade: 0, start_frame: 0.0, weight: 0.0 };
        let ev105 = AnimEvent { id: 4, frame: 105, layer: 0, index: 1, fade: 6, start_frame: 0.0, weight: 0.833 };

        let pkt100 = Packet { protocol: PROTOCOL, program: albw_native::TITLE_ID, sequence: 1, frame: 100, sender_tag: 77, colour: LinkColour::Blue.id(), pose: Some(pose(0.0, 0)), anim_events: vec![AnimEvent { id: 1, frame: 100, layer: 0, index: 12, fade: 0, start_frame: 3.0, weight: 0.0 }], anim_acks: Vec::new(), effects: Vec::new(), effect_events: Vec::new(), effect_acks: Vec::new(), sound_events: Vec::new(), sound_acks: Vec::new(), world_events: Vec::new(), world_acks: Vec::new(), wallet: None, pushes: Vec::new(), life: 0, revive: 0, painting: None, enemies: Vec::new(), tools: Vec::new(), projectiles: Vec::new(), push_blocks: Vec::new(), boss_arena: None };
        peer.push_packet(&pkt100, start);
        let pkt106 = Packet { protocol: PROTOCOL, program: albw_native::TITLE_ID, sequence: 2, frame: 106, sender_tag: 77, colour: LinkColour::Blue.id(), pose: Some(p102), anim_events: vec![ev101, ev102, ev105], anim_acks: Vec::new(), effects: Vec::new(), effect_events: Vec::new(), effect_acks: Vec::new(), sound_events: Vec::new(), sound_acks: Vec::new(), world_events: Vec::new(), world_acks: Vec::new(), wallet: None, pushes: Vec::new(), life: 0, revive: 0, painting: None, enemies: Vec::new(), tools: Vec::new(), projectiles: Vec::new(), push_blocks: Vec::new(), boss_arena: None };
        peer.push_packet(&pkt106, start + Duration::from_millis(90));
        assert!(Packet::decode(&pkt106.encode(), albw_native::TITLE_ID).is_some());
        assert!(pkt106.encode().len() < 400);

        // advance play_frame step-by-step and verify events trigger on their exact frames
        peer.play_frame = Some(100.25);
        peer.apply_due_events();
        let (p0, seq0) = peer.pose_now().unwrap();
        assert_eq!(p0.animations[0], 12);
        assert_eq!(seq0[0], 1);

        peer.play_frame = Some(101.25);
        peer.apply_due_events();
        let (p1, seq1) = peer.pose_now().unwrap();
        assert_eq!((p1.animations[0], p1.transitions[0], seq1[0]), (23, 0, 2));

        peer.play_frame = Some(102.25);
        peer.apply_due_events();
        let (p2, seq2) = peer.pose_now().unwrap();
        assert_eq!((p2.animations[0], seq2[0]), (25, 3));

        peer.play_frame = Some(105.25);
        peer.apply_due_events();
        let (p5, seq5) = peer.pose_now().unwrap();
        assert_eq!((p5.animations[0], p5.transitions[0], seq5[0]), (1, 6, 4));

        // sender retains pending events until acknowledged by peer
        let mut sender = Coop::default();
        sender.sender_tag = 77;
        sender.peers.insert(peer_mac, Peer::new(start));
        sender.pending_anim_events.push_back(ev101);
        sender.pending_anim_events.push_back(ev102);
        let ack = Packet { protocol: PROTOCOL, program: albw_native::TITLE_ID, sequence: 1, frame: 50, sender_tag: 88, colour: 0, pose: None, anim_events: Vec::new(), anim_acks: vec![(77, 2)], effects: Vec::new(), effect_events: Vec::new(), effect_acks: Vec::new(), sound_events: Vec::new(), sound_acks: Vec::new(), world_events: Vec::new(), world_acks: Vec::new(), wallet: None, pushes: Vec::new(), life: 0, revive: 0, painting: None, enemies: Vec::new(), tools: Vec::new(), projectiles: Vec::new(), push_blocks: Vec::new(), boss_arena: None };
        sender.heard(peer_mac, ack, start);
        sender.prune_acked();
        assert_eq!(sender.pending_anim_events.len(), 1);
        assert_eq!(sender.pending_anim_events[0].id, 3);
    }

    #[test]
    fn held_heap_falls_back_to_system_when_application_is_full() {
        let mut memory = Memory::new(false, 64 * 1024 * 1024);
        let mailbox = memory.phys.allocate(MemoryRegion::Base, 0x2000).unwrap();
        memory.map(0x007A_F000, mailbox.addr, 0x2000, Permission::RW, MemoryState::Private);
        while memory.phys.allocate(MemoryRegion::Application, 0x10_0000).is_some() {}
        while memory.phys.allocate(MemoryRegion::Application, 0x1000).is_some() {}

        let linear_base = 0x1400_0000;
        let app_end = linear_base + 64 * 1024 * 1024;
        assert!(ensure_held_heap(&mut memory, linear_base));
        let block = read_u32(&mut memory, COOP_HELD_HEAP_BLOCK).unwrap();
        assert!(block >= app_end && block + HELD_HEAP_SIZE <= 0x1F00_0000, "block {block:#x} landed outside System linear window");
        let mapping = *memory.mapping_at(block).unwrap();
        assert_eq!(mapping.state, MemoryState::Continuous);
        assert!(valid_held_block(&mut memory, linear_base, block));

        assert!(write_u32(&mut memory, COOP_HELD_HEAP_BLOCK, 0));
        assert!(write_u32(&mut memory, COOP_HELD_HEAP, 0xDEADBEEF));
        assert!(ensure_held_heap(&mut memory, linear_base));
        assert_eq!(read_u32(&mut memory, COOP_HELD_HEAP_BLOCK), Some(block));
        assert_eq!(read_u32(&mut memory, COOP_HELD_HEAP), Some(0));
    }

    #[test]
    fn efx_heap_allocated_reused_and_recovered() {
        let mut memory = Memory::new(false, 64 * 1024 * 1024);
        let mailbox = memory.phys.allocate(MemoryRegion::Base, 0x2000).unwrap();
        memory.map(0x007A_F000, mailbox.addr, 0x2000, Permission::RW, MemoryState::Private);
        let linear_base = 0x1400_0000;

        let (block, reset) = ensure_efx_heap(&mut memory, linear_base).unwrap();
        assert!(reset);
        assert!(block >= linear_base);
        let mapping = *memory.mapping_at(block).unwrap();
        assert_eq!(mapping.state, MemoryState::Continuous);
        assert!(mapping.size >= EFX_HEAP_SIZE);
        let mut magic = [0u8; 8];
        memory.read_bytes(block, &mut magic);
        assert_eq!(magic, EFX_HEAP_MAGIC);
        assert_eq!(read_u32(&mut memory, COOP_EFX_HEAP_BLOCK), Some(block));
        assert_eq!(read_u32(&mut memory, COOP_EFX_HEAP), Some(0));

        assert!(write_u32(&mut memory, COOP_EFX_HEAP, block + EFX_OFF_HEAP_START));
        assert!(write_u32(&mut memory, COOP_EFX_BANK0, block + EFX_OFF_HEAP_START + 0x100));
        let (block2, reset2) = ensure_efx_heap(&mut memory, linear_base).unwrap();
        assert_eq!((block2, reset2), (block, false));
        assert_eq!(read_u32(&mut memory, COOP_EFX_BANK0), Some(block + EFX_OFF_HEAP_START + 0x100));

        // savestate rollback zeroes COOP_EFX_HEAP_BLOCK: recovery reuses block and resets mailbox pointers
        assert!(write_u32(&mut memory, COOP_EFX_HEAP_BLOCK, 0));
        assert!(write_u32(&mut memory, COOP_EFX_TX, 0xCAFE_BABE));
        let (block3, reset3) = ensure_efx_heap(&mut memory, linear_base).unwrap();
        assert_eq!((block3, reset3), (block, true));
        assert_eq!(read_u32(&mut memory, COOP_EFX_HEAP), Some(0));
        assert_eq!(read_u32(&mut memory, COOP_EFX_TX), Some(0));
    }

    #[test]
    fn efx_validation_and_matrix_bounds_rejected() {
        let base_mat = [1.0, 0.0, 0.0, 12.0, 0.0, 1.0, 0.0, 3.0, 0.0, 0.0, 1.0, 40.0];
        let mut pkt = Packet {
            protocol: PROTOCOL,
            program: albw_native::TITLE_ID,
            sequence: 1,
            frame: 50,
            sender_tag: 9,
            colour: 0,
            pose: None,
            anim_events: Vec::new(),
            anim_acks: Vec::new(),
            effects: vec![EffectState { sid: 1, bank: "PlayerObject".to_owned(), name: "HammerDown".to_owned(), selectors: [4, u32::MAX, 0], matrix: base_mat }],
            effect_events: vec![EffectEvent { id: 1, frame: 50, sid: 1, bank: "ObjShockWave".to_owned(), name: "Impact".to_owned(), selectors: [0, u32::MAX, 0], matrix: base_mat, once: true }],
            effect_acks: Vec::new(),
            sound_events: vec![SoundEvent { id: 1, frame: 50, pos: [12.0, 3.0, 40.0], name: "SE_ARROW_HIT_WOOD".to_owned() }],
            sound_acks: Vec::new(),
            world_events: Vec::new(),
            world_acks: Vec::new(),
            wallet: None,
            pushes: Vec::new(),
            life: 0,
            revive: 0,
            painting: None,
            enemies: Vec::new(),
            tools: Vec::new(),
            projectiles: Vec::new(),
            push_blocks: Vec::new(),
            boss_arena: None,
        };
        assert!(Packet::decode(&pkt.encode(), albw_native::TITLE_ID).is_some());

        for (bank, name) in [
            ("PlayerObject", "ChargreTerritory"),
            ("PlayerObject", "Shield"),
            ("PlayerObject", "ReactInvalid"),
            ("ObjIceRod", "Sight"),
            ("ObjIcicle", "Break"),
            ("ObjPotLight", "Break"),
        ] {
            pkt.effects[0].bank = bank.to_owned();
            pkt.effects[0].name = name.to_owned();
            assert!(Packet::decode(&pkt.encode(), albw_native::TITLE_ID).is_some(), "{bank}/{name} should decode");
        }

        pkt.sound_events[0].name = "SE_SYS_DECIDE".to_owned();
        assert!(Packet::decode(&pkt.encode(), albw_native::TITLE_ID).is_none());
        pkt.sound_events[0].name = "SE_ARROW_HIT_WOOD".to_owned();

        pkt.effect_events[0].matrix[3] = f32::NAN;
        assert!(Packet::decode(&pkt.encode(), albw_native::TITLE_ID).is_none());

        pkt.effect_events[0].matrix[3] = 12.0;
        pkt.effect_events[0].matrix[0] = 99.0;
        assert!(Packet::decode(&pkt.encode(), albw_native::TITLE_ID).is_none());

        pkt.effect_events[0].matrix[0] = 1.0;
        pkt.effect_events[0].name = "Bad\0Name".to_owned();
        assert!(Packet::decode(&pkt.encode(), albw_native::TITLE_ID).is_none());
    }

    #[test]
    fn packet_v5_effects_round_trip() {
        let m0 = [1.0, 0.0, 0.0, 10.0, 0.0, 1.0, 0.0, 2.0, 0.0, 0.0, 1.0, 20.0];
        let m1 = [1.0, 0.0, 0.0, 15.0, 0.0, 1.0, 0.0, 2.0, 0.0, 0.0, 1.0, 25.0];
        let pkt = Packet {
            protocol: PROTOCOL,
            program: albw_native::TITLE_ID,
            sequence: 11,
            frame: 222,
            sender_tag: 0x5566_7788,
            colour: LinkColour::Red.id(),
            pose: Some(pose(10.0, 0)),
            anim_events: Vec::new(),
            anim_acks: Vec::new(),
            effects: vec![
                EffectState { sid: 1, bank: "PlayerObject".to_owned(), name: "Chargre".to_owned(), selectors: [4, u32::MAX, 0], matrix: m0 },
                EffectState { sid: 2, bank: "ObjSwordBeam".to_owned(), name: "SwordBeam".to_owned(), selectors: [0, u32::MAX, 0], matrix: m1 },
            ],
            effect_events: vec![
                EffectEvent { id: 7, frame: 222, sid: 2, bank: "ObjSwordBeam".to_owned(), name: "SwordBeam".to_owned(), selectors: [0, u32::MAX, 0], matrix: m1, once: false },
            ],
            effect_acks: vec![(0x1234, 9)],
            sound_events: vec![SoundEvent { id: 3, frame: 222, pos: [10.0, 2.0, 20.0], name: "SE_HAMMER_HIT".to_owned() }],
            sound_acks: vec![(0x1234, 2)],
            world_events: Vec::new(),
            world_acks: Vec::new(),
            wallet: None,
            pushes: Vec::new(),
            life: 0,
            revive: 0,
            painting: None,
            enemies: Vec::new(),
            tools: Vec::new(),
            projectiles: Vec::new(),
            push_blocks: Vec::new(),
            boss_arena: None,
        };
        let encoded = pkt.encode();
        assert!(encoded.len() < 700, "packet stayed compact ({} bytes)", encoded.len());
        assert_eq!(Packet::decode(&encoded, albw_native::TITLE_ID), Some(pkt));
    }

    fn setup_efx_test_world() -> (Memory, u32, u32, u32, u32) {
        let mut memory = Memory::new(false, 64 * 1024 * 1024);
        let globals = memory.phys.allocate(MemoryRegion::Base, 0xA000).unwrap();
        memory.map(0x0070_9000, globals.addr, 0xA000, Permission::RW, MemoryState::Private);
        let mailbox = memory.phys.allocate(MemoryRegion::Base, 0x2000).unwrap();
        memory.map(0x007A_F000, mailbox.addr, 0x2000, Permission::RW, MemoryState::Private);
        let app = memory.phys.allocate(MemoryRegion::Application, 0x20_0000).unwrap();
        let heap = 0x1400_0000;
        memory.map(heap, app.addr, 0x20_0000, Permission::RW, MemoryState::Continuous);
        let (block, _) = ensure_efx_heap(&mut memory, heap).unwrap();

        let game = heap + 0x1000;
        let singleton = heap + 0x2000;
        let player = heap + 0x3000;
        let task = heap + 0x4000;
        assert!(write_u32(&mut memory, albw_native::PTR_GAME_MGR, game));
        assert!(write_u32(&mut memory, albw_native::PTR_PLAYER_SINGLETON, singleton));
        assert!(write_u32(&mut memory, singleton + albw_native::OFF_PLAYER_FROM_SINGLETON, player));
        assert!(write_u32(&mut memory, albw_native::PTR_TASK_MGR, task));
        assert!(write_u32(&mut memory, task, albw_native::TASK_MGR_VTABLE));
        memory.write_bytes(player + albw_native::OFF_PLAYER_HEALTH, &[20]);
        memory.write_bytes(player + albw_native::OFF_PLAYER_MAX_HEALTH, &[20]);
        memory.write_bytes(game + albw_native::OFF_GAME_COURSE, &[0]);
        assert!(write_u32(&mut memory, game + albw_native::OFF_GAME_STAGE, 26));
        memory.write_bytes(game + albw_native::OFF_GAME_SCENE_REQUEST, &[0xFF]);
        (memory, heap, block, game, player)
    }

    #[test]
    fn sword_beam_and_burst_playback_interpolation_and_acks() {
        let (mut memory, heap, block, _game, player) = setup_efx_test_world();
        let linear_base = heap;

        let beam_actor = heap + 0x6000;
        let beam_bank = heap + 0x7000;
        let beam_node = heap + 0x8000;
        let beam_core = heap + 0x9000;
        assert!(write_u32(&mut memory, beam_node + 0x18, beam_bank));
        assert!(write_u32(&mut memory, beam_node + 0x1C, 7));
        assert!(write_u32(&mut memory, beam_node + 0x20, beam_core));
        assert!(write_u32(&mut memory, beam_node + 0x24, 3));
        assert!(write_u32(&mut memory, beam_core + 0x04, 1));
        assert!(write_u32(&mut memory, beam_core + 0x0C, 3));
        let beam_mat = [1.0f32, 0.0, 0.0, 20.0, 0.0, 1.0, 0.0, 3.0, 0.0, 0.0, 1.0, 50.0];
        for (i, &val) in beam_mat.iter().enumerate() {
            assert!(write_f32(&mut memory, beam_core + 0x19C + i as u32 * 4, val));
        }
        assert!(write_f32(&mut memory, player + albw_native::OFF_ACTOR_POS_X, 20.0));
        assert!(write_f32(&mut memory, player + albw_native::OFF_ACTOR_POS_Z, 50.0));

        let write_ring = |mem: &mut Memory, seq: u32, actor: u32, kind: u32, bank: u32, inst: u32, gen: u32, core: u32, cgen: u32, bname: &str, name: &str, mat: &[f32; 12]| {
            let slot = block + EFX_OFF_RING + (seq % EFX_RING_CAP as u32) * EFX_RING_STRIDE;
            assert!(write_u32(mem, slot + EFX_RING_SEQ, seq));
            assert!(write_u32(mem, slot + EFX_RING_ACTOR, actor));
            assert!(write_u32(mem, slot + EFX_RING_ACTOR_KIND, kind));
            assert!(write_u32(mem, slot + EFX_RING_ACTOR_HANDLE, 0));
            assert!(write_u32(mem, slot + EFX_RING_BANK, bank));
            assert!(write_u32(mem, slot + EFX_RING_INSTANCE, inst));
            assert!(write_u32(mem, slot + EFX_RING_GEN, gen));
            assert!(write_u32(mem, slot + EFX_RING_CORE, core));
            assert!(write_u32(mem, slot + EFX_RING_CORE_GEN, cgen));
            assert!(write_u32(mem, slot + EFX_RING_HAS_MAT, 1));
            assert!(write_u32(mem, slot + EFX_RING_SELECTORS, 0));
            assert!(write_u32(mem, slot + EFX_RING_SELECTORS + 4, u32::MAX));
            assert!(write_u32(mem, slot + EFX_RING_SELECTORS + 8, 2));
            for (i, &v) in mat.iter().enumerate() {
                assert!(write_f32(mem, slot + EFX_RING_MATRIX + i as u32 * 4, v));
            }
            write_fixed_cstr(mem, slot + EFX_RING_BANK_NAME, 28, bname);
            write_fixed_cstr(mem, slot + EFX_RING_NAME, 32, name);
            assert!(write_u32(mem, COOP_EFX_RING_HEAD, seq));
        };
        let burst_mat = [1.0f32, 0.0, 0.0, 36.0, 0.0, 1.0, 0.0, 3.0, 0.0, 0.0, 1.0, 50.0];
        write_ring(&mut memory, 1, beam_actor, 52, beam_bank, beam_node, 7, beam_core, 3, "ObjSwordBeam", "SwordBeam", &beam_mat);
        write_ring(&mut memory, 2, beam_actor, 52, beam_bank, heap + 0x8500, 9, 0, 0, "ObjSwordBeam", "Break", &burst_mat);

        let snap = AlbwSnapshot::read(&mut memory);
        let mut sender = Coop::default();
        sender.emulated_frame = 100;
        sender.record_local_effects(&mut memory, &snap, linear_base);
        assert_eq!(sender.pending_effect_events.len(), 2, "both beam launch and 1-frame burst captured");
        assert!(!sender.pending_effect_events[0].once);
        assert!(sender.pending_effect_events[1].once, "already-stopped burst auto-detected as once");
        assert_eq!(sender.pending_effect_events[0].selectors, [0, u32::MAX, 2]);
        assert_eq!(sender.local_effects.len(), 1, "only live flying beam stays in continuous state");
        assert_eq!(sender.local_effects[0].bank, "ObjSwordBeam");
        assert_eq!(sender.local_effects[0].name, "SwordBeam");

        let now = Instant::now();
        let peer_mac: Mac = [9, 8, 7, 6, 5, 4];
        let mut peer = Peer::new(now);
        let sid_beam = sender.local_effects[0].sid;
        let ev_beam = sender.pending_effect_events[0].clone();
        let ev_burst = sender.pending_effect_events[1].clone();
        let beam_next_mat = [1.0f32, 0.0, 0.0, 24.0, 0.0, 1.0, 0.0, 3.0, 0.0, 0.0, 1.0, 50.0];
        let pkt100 = Packet {
            protocol: PROTOCOL,
            program: albw_native::TITLE_ID,
            sequence: 1,
            frame: 100,
            sender_tag: 42,
            colour: 0,
            pose: Some(pose(0.0, 0)),
            anim_events: Vec::new(),
            anim_acks: Vec::new(),
            effects: vec![EffectState { sid: sid_beam, bank: "ObjSwordBeam".to_owned(), name: "SwordBeam".to_owned(), selectors: [0, u32::MAX, 2], matrix: beam_mat }],
            effect_events: vec![ev_beam],
            effect_acks: Vec::new(),
            sound_events: Vec::new(),
            sound_acks: Vec::new(),
            world_events: Vec::new(),
            world_acks: Vec::new(),
            wallet: None,
            pushes: Vec::new(),
            life: 0,
            revive: 0,
            painting: None,
            enemies: Vec::new(),
            tools: Vec::new(),
            projectiles: Vec::new(),
            push_blocks: Vec::new(),
            boss_arena: None,
        };
        let pkt102 = Packet {
            protocol: PROTOCOL,
            program: albw_native::TITLE_ID,
            sequence: 2,
            frame: 102,
            sender_tag: 42,
            colour: 0,
            pose: Some(pose(2.0, 0)),
            anim_events: Vec::new(),
            anim_acks: Vec::new(),
            effects: vec![EffectState { sid: sid_beam, bank: "ObjSwordBeam".to_owned(), name: "SwordBeam".to_owned(), selectors: [0, u32::MAX, 2], matrix: beam_next_mat }],
            effect_events: vec![ev_burst.clone()],
            effect_acks: Vec::new(),
            sound_events: Vec::new(),
            sound_acks: Vec::new(),
            world_events: Vec::new(),
            world_acks: Vec::new(),
            wallet: None,
            pushes: Vec::new(),
            life: 0,
            revive: 0,
            painting: None,
            enemies: Vec::new(),
            tools: Vec::new(),
            projectiles: Vec::new(),
            push_blocks: Vec::new(),
            boss_arena: None,
        };
        peer.push_packet(&pkt100, now);
        peer.push_packet(&pkt102, now + Duration::from_millis(33));
        peer.play_frame = Some(101.0);
        peer.apply_due_events();
        let desired = peer.desired_effects();
        assert_eq!(desired.len(), 2, "interpolated beam + 1-frame burst active at play=101");
        let beam_eff = desired.iter().find(|e| e.sid == sid_beam).unwrap();
        assert!((beam_eff.matrix[3] - 22.0).abs() < 0.01, "rectilinear beam matrix interpolated halfway, got {}", beam_eff.matrix[3]);

        peer.mark_effect_finished(ev_burst.sid);
        peer.sync_effects_at_play_frame();
        assert_eq!(peer.desired_effects().len(), 1);

        sender.sender_tag = 42;
        sender.peers.insert(peer_mac, peer);
        let ack_pkt = Packet { protocol: PROTOCOL, program: albw_native::TITLE_ID, sequence: 1, frame: 10, sender_tag: 99, colour: 0, pose: None, anim_events: Vec::new(), anim_acks: Vec::new(), effects: Vec::new(), effect_events: Vec::new(), effect_acks: vec![(42, ev_burst.id)], sound_events: Vec::new(), sound_acks: Vec::new(), world_events: Vec::new(), world_acks: Vec::new(), wallet: None, pushes: Vec::new(), life: 0, revive: 0, painting: None, enemies: Vec::new(), tools: Vec::new(), projectiles: Vec::new(), push_blocks: Vec::new(), boss_arena: None };
        sender.heard(peer_mac, ack_pkt, now);
        sender.prune_acked();
        assert!(sender.pending_effect_events.is_empty());
    }

    #[test]
    fn efx_tx_cleared_on_stop_and_scene_change() {
        let (mut memory, _heap, block, game, _player) = setup_efx_test_world();
        assert!(write_u32(&mut memory, COOP_BASE, COOP_MAGIC));

        let mut coop = Coop::default();
        let peer_mac: Mac = [1, 1, 2, 2, 3, 3];
        let now = Instant::now();
        let charge_mat = [1.0, 0.0, 0.0, 5.0, 0.0, 1.0, 0.0, 3.0, 0.0, 0.0, 1.0, 50.0];
        let mut p = Peer::new(now);
        p.push_sample(10, Some(pose(5.0, 0)), &[EffectState { sid: 1, bank: "PlayerObject".to_owned(), name: "Chargre".to_owned(), selectors: [4, u32::MAX, 0], matrix: charge_mat }], now);
        p.play_frame = Some(10.0);
        p.sync_effects_at_play_frame();
        assert_eq!(p.desired_effects().len(), 1);
        coop.peers.insert(peer_mac, p);
        coop.assign_slots();

        let snap_live = AlbwSnapshot::read(&mut memory);
        coop.sync_efx_mailbox(&mut memory, block, &snap_live);
        let tx = read_u32(&mut memory, COOP_EFX_TX).unwrap();
        assert!(tx == block + EFX_OFF_TX_A || tx == block + EFX_OFF_TX_B);
        assert_eq!(read_u32(&mut memory, tx + EFX_TX_ACTIVE), Some(1));
        assert_eq!(read_u32(&mut memory, tx + EFX_TX_COUNT), Some(1));
        assert_eq!(read_u32(&mut memory, tx + EFX_TX_HDR_SIZE + EFX_REC_FLAGS), Some(0), "Chargre stays continuous while held");

        coop.peers.get_mut(&peer_mac).unwrap().push_sample(11, Some(pose(5.0, 0)), &[], now);
        coop.peers.get_mut(&peer_mac).unwrap().play_frame = Some(11.0);
        coop.peers.get_mut(&peer_mac).unwrap().sync_effects_at_play_frame();
        assert!(coop.peers.get(&peer_mac).unwrap().desired_effects().is_empty(), "sustained Chargre stops when dropped");

        {
            let peer = coop.peers.get_mut(&peer_mac).unwrap();
            let spin = EffectState { sid: 7, bank: "PlayerObject".to_owned(), name: "RollCutEX".to_owned(), selectors: [4, u32::MAX, 0], matrix: charge_mat };
            peer.push_sample(12, Some(pose(5.0, 0)), std::slice::from_ref(&spin), now);
            peer.push_sample(13, Some(pose(5.0, 0)), std::slice::from_ref(&spin), now);
            peer.active_effects.insert(
                7,
                ActiveEffect { sid: 7, bank: spin.bank.clone(), name: spin.name.clone(), selectors: spin.selectors, matrix: spin.matrix, spawned_frame: 12, seen_in_state: false, finished: false, once: false },
            );
            peer.play_frame = Some(12.0);
            peer.sync_effects_at_play_frame();
            assert!(peer.desired_effects().iter().any(|act| act.sid == 7), "the spin plays while the sender's does");
            peer.push_sample(14, Some(pose(5.0, 0)), &[], now);
            peer.play_frame = Some(14.0);
            peer.sync_effects_at_play_frame();
            assert!(peer.desired_effects().iter().all(|act| act.sid != 7), "and stops as the sender's game stops it");
        }

        memory.write_bytes(game + albw_native::OFF_GAME_SCENE_REQUEST, &[2]);
        let snap_pending = AlbwSnapshot::read(&mut memory);
        coop.sync_efx_mailbox(&mut memory, block, &snap_pending);
        assert_eq!(read_u32(&mut memory, COOP_EFX_TX), Some(0));

        assert!(write_u32(&mut memory, COOP_EFX_TX, block + EFX_OFF_TX_A));
        coop.stop(&mut memory);
        assert_eq!(read_u32(&mut memory, COOP_EFX_TX), Some(0));
    }

    #[test]
    fn debug_view_reads_mailbox_and_peer_clock() {
        let (mut memory, _heap, block, _game, _player) = setup_efx_test_world();
        assert!(write_u32(&mut memory, COOP_BASE, COOP_MAGIC));
        assert!(write_u32(&mut memory, crate::albw_native::SCRATCH_HOOK_VERSION, HOOK_COOP));
        assert!(write_u32(&mut memory, crate::albw_native::SCRATCH_HEARTBEAT, 42));
        assert!(write_u32(&mut memory, COOP_FRAME_CALLS, 41));
        assert!(write_u32(&mut memory, COOP_SLOT_CALLS, 40));
        assert!(write_u32(&mut memory, COOP_EFX_BANK_STATUS, 0x3));
        assert!(write_u32(&mut memory, COOP_EFX_ACTIVE_CNT, 2));
        assert!(write_u32(&mut memory, COOP_EFX_RING_HEAD, 7));

        let mut coop = Coop::default();
        let mac: Mac = [0xAA, 0xBB, 0xCC, 0x01, 0x02, 0x03];
        let t0 = Instant::now();
        let mut peer = Peer::new(t0);
        peer.push_sample(100, Some(pose(1.0, 0)), &[], t0);
        peer.push_sample(101, Some(pose(2.0, 0)), &[], t0 + Duration::from_millis(24));
        peer.tick_frame();
        coop.peers.insert(mac, peer);
        coop.assign_slots();
        write_slot(&mut memory, 0, 0, &pose(2.0, 0), LinkColour::Blue.look(), 1, [9, 11], false);
        assert!(write_u32(&mut memory, COOP_SLOT_ANIM_APPLIED_BASE, 9));

        let view = coop.debug_view(Some(&mut memory), None);
        assert_eq!(view.mailbox_magic, COOP_MAGIC);
        assert_eq!(view.hook_version, HOOK_COOP);
        assert_eq!(view.counters.heartbeat, 42);
        assert_eq!(view.counters.frame_calls, 41);
        assert_eq!(view.counters.slot_calls[0], 40);
        assert_eq!(view.efx_heap_block, block);
        assert_eq!(view.efx_bank_status, 0x3);
        assert_eq!(view.efx_active_cnt, 2);
        assert_eq!(view.efx_ring_head, 7);
        assert!(view.slots[0].occupied);
        assert!(view.slots[0].jitter_ms > 0.0);
        assert!(view.slots[0].lead_frames.is_some());
        assert_eq!(view.slots[0].mbox_anim_seq, [9, 11]);
        assert_eq!(view.slots[0].mbox_anim_applied[0], 9);
    }

    #[test]
    fn each_session_gets_a_tag_of_its_own() {
        let mut coop = Coop::default();
        coop.forget();
        let first = coop.ensure_sender_tag();
        assert!(first > 1, "not the 1 every game used to start with");
        coop.forget();
        let second = coop.ensure_sender_tag();
        assert!(second != 0 && second != first);
        assert_ne!(fresh_tag(7), 7);
    }

    #[test]
    fn local_held_falls_back_to_loaded_variant() {
        let (mut memory, heap, _block, _game, player) = setup_efx_test_world();
        let wrapper = heap + 0x1_0000;
        let root_a = heap + 0x1_1000;
        let res_a = heap + 0x1_2000;
        let raw_a = heap + 0x1_3000;
        let name_a = heap + 0x1_3200;
        assert!(write_u32(&mut memory, player + 0x658, wrapper));
        assert!(write_u32(&mut memory, wrapper + 0x1C, root_a));
        assert!(write_u32(&mut memory, root_a, G3D_VTABLE));
        assert!(write_u32(&mut memory, root_a + 0x50, res_a));
        assert!(write_u32(&mut memory, res_a + 8, raw_a));
        assert!(write_u32(&mut memory, raw_a + 0x84, name_a));
        memory.write_bytes(name_a, b"ShieldA\0");

        let (eff_var, chain) = local_held(&mut memory, player, 1, 1).expect("ShieldB falls back to loaded ShieldA");
        assert_eq!(eff_var, 0);
        assert_eq!(chain, [wrapper, 0, root_a, res_a]);
    }

    #[test]
    fn bomb_explosion_effect_event_validates_and_decodes() {
        let mat = [1.0, 0.0, 0.0, 4.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, -8.0];
        let mut pkt = Packet {
            protocol: PROTOCOL,
            program: albw_native::TITLE_ID,
            sequence: 1,
            frame: 40,
            sender_tag: 55,
            colour: 0,
            pose: None,
            anim_events: Vec::new(),
            anim_acks: Vec::new(),
            effects: Vec::new(),
            effect_events: vec![EffectEvent {
                id: 1,
                frame: 40,
                sid: 9,
                bank: "ObjBombS".to_owned(),
                name: "Bomb".to_owned(),
                selectors: [1, u32::MAX, 0],
                matrix: mat,
                once: true,
            }],
            effect_acks: Vec::new(),
            sound_events: Vec::new(),
            sound_acks: Vec::new(),
            world_events: Vec::new(),
            world_acks: Vec::new(),
            wallet: None,
            pushes: Vec::new(),
            life: 0,
            revive: 0,
            painting: None,
            enemies: Vec::new(),
            tools: Vec::new(),
            projectiles: Vec::new(),
            push_blocks: Vec::new(),
            boss_arena: None,
        };
        assert!(Packet::decode(&pkt.encode(), albw_native::TITLE_ID).is_some());
        pkt.effect_events[0].bank = "Bad Bank".to_owned();
        assert!(Packet::decode(&pkt.encode(), albw_native::TITLE_ID).is_none());
    }

    #[test]
    fn universal_sound_capture_filtering_and_replay() {
        let (mut memory, heap, block, _game, player) = setup_efx_test_world();
        let linear_base = heap;

        let write_cap = |mem: &mut Memory, seq: u32, actor: u32, flags: u32, pos: [f32; 3], name: &str| {
            let slot = block + EFX_OFF_SND_CAP + (seq % SND_CAP_CAP as u32) * SND_CAP_STRIDE;
            assert!(write_u32(mem, slot + SND_CAP_ACTOR, actor));
            assert!(write_u32(mem, slot + SND_CAP_ACTOR_KIND, 0));
            assert!(write_u32(mem, slot + SND_CAP_ACTOR_HANDLE, 0));
            assert!(write_u32(mem, slot + SND_CAP_FLAGS, flags));
            for (i, &v) in pos.iter().enumerate() {
                assert!(write_f32(mem, slot + SND_CAP_POS + i as u32 * 4, v));
            }
            write_fixed_cstr(mem, slot + SND_CAP_NAME, 64, name);
            assert!(write_u32(mem, slot + SND_CAP_SEQ, seq));
            assert!(write_u32(mem, block + EFX_HDR_SND_CAP_HEAD, seq));
        };

        write_cap(&mut memory, 1, player, 0, [5.0, 2.0, 10.0], "SE_ARROW_HIT_WOOD");
        write_cap(&mut memory, 2, player, 0, [5.0, 2.0, 10.0], "SE_SYS_DECIDE");
        write_cap(&mut memory, 3, player, 1, [5.0, 2.0, 10.0], "SE_FIREROD_LOOP");
        write_cap(&mut memory, 4, player, 1, [5.0, 2.0, 10.0], "SE_FIREROD_LOOP");

        let snap = AlbwSnapshot::read(&mut memory);
        let mut sender = Coop::default();
        sender.emulated_frame = 20;
        sender.record_local_sounds(&mut memory, &snap, linear_base);
        assert_eq!(sender.pending_sound_events.len(), 2, "UI sound dropped and duplicate hold debounced");
        assert_eq!(sender.pending_sound_events[0].name, "SE_ARROW_HIT_WOOD");
        assert_eq!(sender.pending_sound_events[1].name, "SE_FIREROD_LOOP");

        let now = Instant::now();
        let peer_mac: Mac = [1, 2, 3, 4, 5, 6];
        let mut receiver = Coop::default();
        let pkt = Packet {
            protocol: PROTOCOL,
            program: albw_native::TITLE_ID,
            sequence: 1,
            frame: 20,
            sender_tag: 77,
            colour: 0,
            pose: Some(pose(5.0, 0)),
            anim_events: Vec::new(),
            anim_acks: Vec::new(),
            effects: Vec::new(),
            effect_events: Vec::new(),
            effect_acks: Vec::new(),
            sound_events: sender.pending_sound_events.iter().cloned().collect(),
            sound_acks: Vec::new(),
            world_events: Vec::new(),
            world_acks: Vec::new(),
            wallet: None,
            pushes: Vec::new(),
            life: 0,
            revive: 0,
            painting: None,
            enemies: Vec::new(),
            tools: Vec::new(),
            projectiles: Vec::new(),
            push_blocks: Vec::new(),
            boss_arena: None,
        };
        receiver.heard(peer_mac, pkt, now);
        receiver.peers.get_mut(&peer_mac).unwrap().play_frame = Some(20.0);
        receiver.peers.get_mut(&peer_mac).unwrap().apply_due_events();
        receiver.sync_sound_mailbox(&mut memory, block, &snap);

        assert_eq!(read_u32(&mut memory, block + EFX_HDR_SND_PLAY_HEAD), Some(2));
        let slot1 = block + EFX_OFF_SND_PLAY + SND_PLAY_STRIDE;
        assert_eq!(read_u32(&mut memory, slot1 + SND_PLAY_SEQ), Some(1));
        assert_eq!(read_cstr(&mut memory, slot1 + SND_PLAY_NAME, 64).as_deref(), Some("SE_ARROW_HIT_WOOD"));
        assert_eq!(read_f32(&mut memory, slot1 + SND_PLAY_POS), Some(5.0));
    }

    #[test]
    fn provisional_unwound_eflk_resolves_from_bank_list_and_bursts() {
        let (mut memory, heap, block, _game, player) = setup_efx_test_world();
        let linear_base = heap;
        let bank = heap + 0x0014_0000;
        let inst = heap + 0x0014_0200;
        let core = heap + 0x0014_0400;
        let res = heap + 0x0014_0600;
        let name_addr = heap + 0x0014_0700;
        write_fixed_cstr(&mut memory, name_addr, 32, "Wind");
        assert!(write_u32(&mut memory, res + 4, name_addr));

        assert!(write_u32(&mut memory, bank + 0x44, inst));
        assert!(write_u32(&mut memory, bank + 0x48, inst));
        assert!(write_u32(&mut memory, bank + 0x4C, 1));
        assert!(write_u32(&mut memory, bank + 0x50, 0));

        assert!(write_u32(&mut memory, inst + 0x00, bank + 0x44));
        assert!(write_u32(&mut memory, inst + 0x04, bank + 0x44));
        assert!(write_u32(&mut memory, inst + 0x08, res));
        assert!(write_u32(&mut memory, inst + 0x18, bank));
        assert!(write_u32(&mut memory, inst + 0x1C, 99));
        assert!(write_u32(&mut memory, inst + 0x20, core));
        assert!(write_u32(&mut memory, inst + 0x24, 77));
        assert!(write_u32(&mut memory, inst + 0x3C, 0));

        assert!(write_u32(&mut memory, core + 0x04, 1));
        assert!(write_u32(&mut memory, core + 0x0C, 77));
        let core_mat = [1.0f32, 0.0, 0.0, 12.5, 0.0, 1.0, 0.0, 3.0, 0.0, 0.0, 1.0, 44.0];
        for (i, &v) in core_mat.iter().enumerate() {
            assert!(write_f32(&mut memory, core + 0x19C + i as u32 * 4, v));
        }

        let write_ring = |mem: &mut Memory, seq: u32, bname: &str, ename: &str, mat: [f32; 12]| {
            let slot = block + EFX_OFF_RING + (seq % EFX_RING_CAP as u32) * EFX_RING_STRIDE;
            assert!(write_u32(mem, slot + EFX_RING_ACTOR, player));
            assert!(write_u32(mem, slot + EFX_RING_ACTOR_KIND, 49));
            assert!(write_u32(mem, slot + EFX_RING_ACTOR_HANDLE, 0));
            assert!(write_u32(mem, slot + EFX_RING_BANK, bank));
            assert!(write_u32(mem, slot + EFX_RING_INSTANCE, 0));
            assert!(write_u32(mem, slot + EFX_RING_GEN, 0));
            assert!(write_u32(mem, slot + EFX_RING_CORE, 0));
            assert!(write_u32(mem, slot + EFX_RING_CORE_GEN, 0));
            assert!(write_u32(mem, slot + EFX_RING_SELECTORS, u32::MAX));
            assert!(write_u32(mem, slot + EFX_RING_SELECTORS + 4, u32::MAX));
            assert!(write_u32(mem, slot + EFX_RING_SELECTORS + 8, 0));
            for (i, &v) in mat.iter().enumerate() {
                assert!(write_f32(mem, slot + EFX_RING_MATRIX + i as u32 * 4, v));
            }
            write_fixed_cstr(mem, slot + EFX_RING_BANK_NAME, 28, bname);
            write_fixed_cstr(mem, slot + EFX_RING_NAME, 32, ename);
            assert!(write_u32(mem, slot + EFX_RING_SEQ, seq));
            assert!(write_u32(mem, COOP_EFX_RING_HEAD, seq));
        };

        let init_mat = [1.0f32, 0.0, 0.0, 5.0, 0.0, 1.0, 0.0, 2.0, 0.0, 0.0, 1.0, 10.0];
        write_ring(&mut memory, 1, "ObjTornade", "Wind", init_mat);
        write_ring(&mut memory, 2, "ObjShockWave", "Impact", init_mat);

        let snap = AlbwSnapshot::read(&mut memory);
        let mut sender = Coop::default();
        sender.emulated_frame = 30;
        sender.record_local_effects(&mut memory, &snap, linear_base);

        assert_eq!(sender.pending_effect_events.len(), 2);
        assert_eq!(sender.pending_effect_events[0].bank, "ObjTornade");
        assert_eq!(sender.pending_effect_events[0].name, "Wind");
        assert!(!sender.pending_effect_events[0].once, "resolved live instance from bank+0x44");
        assert_eq!(sender.pending_effect_events[0].matrix[3], 12.5);
        assert_eq!(sender.local_effects.len(), 1);

        assert_eq!(sender.pending_effect_events[1].bank, "ObjShockWave");
        assert_eq!(sender.pending_effect_events[1].name, "Impact");
        assert!(sender.pending_effect_events[1].once, "finished unwound burst still fires one-shot");
    }

    #[test]
    fn push_blocks_and_boss_arena_round_trip_and_invite() {
        let now = Instant::now();
        let peer_mac: Mac = [7, 7, 7, 7, 7, 7];
        let arena = BossArena { course: 9, stage: 4, entrance: 0, boss_kind: 556 };
        let blk = crate::albw_world::PushBlockPose {
            actor: crate::albw_world::ActorId { kind: 11, placement: 2, at: [1000, 0, 2000] },
            pos: [2.5, 0.0, 2.0],
            yaw: 0x4000_0000,
            moving: true,
        };
        let mut pkt = Packet {
            protocol: PROTOCOL,
            program: albw_native::TITLE_ID,
            sequence: 1,
            frame: 10,
            sender_tag: 42,
            colour: 0,
            pose: Some(Pose { course: 9, stage: 4, ..pose(1.0, 0) }),
            anim_events: Vec::new(),
            anim_acks: Vec::new(),
            effects: Vec::new(),
            effect_events: Vec::new(),
            effect_acks: Vec::new(),
            sound_events: Vec::new(),
            sound_acks: Vec::new(),
            world_events: Vec::new(),
            world_acks: Vec::new(),
            wallet: None,
            pushes: Vec::new(),
            life: 0,
            revive: 0,
            painting: None,
            enemies: Vec::new(),
            tools: Vec::new(),
            projectiles: Vec::new(),
            push_blocks: vec![blk],
            boss_arena: Some(arena),
        };
        assert_eq!(Packet::decode(&pkt.encode(), albw_native::TITLE_ID), Some(pkt.clone()));

        let mut coop = Coop::default();
        coop.heard(peer_mac, pkt.clone(), now);
        let snap_other = AlbwSnapshot { in_game: true, course: 0, stage: 26, ..AlbwSnapshot::default() };
        assert_eq!(coop.boss_invite(&snap_other), Some(BossInvite { peer: peer_mac, arena }));
        assert!(coop.should_auto_join_boss(arena));
        assert!(!coop.should_auto_join_boss(arena));
        coop.dismiss_boss_invite(arena);
        assert_eq!(coop.boss_invite(&snap_other), None);

        let snap_same = AlbwSnapshot { in_game: true, course: 9, stage: 4, ..AlbwSnapshot::default() };
        assert_eq!(coop.boss_invite(&snap_same), None);

        pkt.boss_arena = Some(BossArena { boss_kind: 526, ..arena });
        assert_eq!(Packet::decode(&pkt.encode(), albw_native::TITLE_ID), None);
    }

    #[test]
    fn remote_bomb_blast_radius_knockback_and_same_room_companions() {
        assert_eq!(bomb_blast_radius("ObjBombS", "Bomb", [0, 0, 9]), Some(BOMB_RADIUS_LV1));
        assert_eq!(bomb_blast_radius("ObjBombS", "Bomb", [0, 1, 9]), Some(BOMB_RADIUS_LV2));
        assert_eq!(bomb_blast_radius("ObjBombS", "Bomb", [1, u32::MAX, 0]), Some(BOMB_RADIUS_LV2));
        assert_eq!(bomb_blast_radius("ObjBombL", "Bomb", [0, 0, 0]), Some(BOMB_RADIUS_BIG));
        assert_eq!(bomb_blast_radius("PlayerObject", "Sword", [0, 0, 0]), None);

        let dir = bomb_blast_knockback([3.0, 1.0, 5.0], [1.5, 1.0, 5.0], BOMB_RADIUS_LV1).unwrap();
        assert!((dir[0] - 1.0).abs() < 1e-4 && dir[1] == 0.0 && dir[2].abs() < 1e-4);
        assert!(bomb_blast_knockback([4.0, 1.0, 5.0], [1.5, 1.0, 5.0], BOMB_RADIUS_LV1).is_none());
        assert!(bomb_blast_knockback([4.0, 1.0, 5.0], [1.5, 1.0, 5.0], BOMB_RADIUS_LV2).is_some());
        assert!(bomb_blast_knockback([2.0, 5.0, 5.0], [1.5, 1.0, 5.0], BOMB_RADIUS_LV1).is_none());

        let now = Instant::now();
        let mut coop = Coop::default();
        let p_alive: Mac = [1, 1, 1, 1, 1, 1];
        let p_spec: Mac = [2, 2, 2, 2, 2, 2];
        let p_other_room: Mac = [3, 3, 3, 3, 3, 3];
        let mk_pkt = |tag, course, stage, life, colour| Packet {
            protocol: PROTOCOL,
            program: albw_native::TITLE_ID,
            sequence: 1,
            frame: 10,
            sender_tag: tag,
            colour,
            pose: Some(Pose { course, stage, ..pose(4.0, 0) }),
            anim_events: Vec::new(),
            anim_acks: Vec::new(),
            effects: Vec::new(),
            effect_events: Vec::new(),
            effect_acks: Vec::new(),
            sound_events: Vec::new(),
            sound_acks: Vec::new(),
            world_events: Vec::new(),
            world_acks: Vec::new(),
            wallet: None,
            pushes: Vec::new(),
            life,
            revive: 0,
            painting: None,
            enemies: Vec::new(),
            tools: Vec::new(),
            projectiles: Vec::new(),
            push_blocks: Vec::new(),
            boss_arena: None,
        };
        coop.heard(p_alive, mk_pkt(11, 0, 26, Life::Alive.wire(), LinkColour::Blue.id()), now);
        coop.heard(p_spec, mk_pkt(12, 0, 26, Life::Spectating.wire(), LinkColour::Red.id()), now);
        coop.heard(p_other_room, mk_pkt(13, 15, 1, Life::Alive.wire(), LinkColour::Purple.id()), now);
        for peer in coop.peers.values_mut() {
            peer.tick_frame();
        }
        let comps = coop.same_room_companions(0, 26);
        assert_eq!(comps.len(), 1);
        assert_eq!(comps[0].mac, p_alive);
        assert_eq!(comps[0].colour, LinkColour::Blue);
    }
}
