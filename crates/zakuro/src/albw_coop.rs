//! Co-op for The Legend of Zelda: A Link Between Worlds (EUR): every
//! player's Link drawn in the others' games, as another Link in their world.
//!
//! Each frame ALBW reads its own Link, where he is, his two animations and
//! where they are, the final transform of his model and his gear, and sends
//! it to the room 30 times a second. What came from the others goes, a
//! little behind and smoothed, into the mailbox the native hook of
//! Player::updateModel draws their Links from (see overrides/albw_hooks.c).
//! The packets carry no address of the game's.

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use zakuro_common::memory_map::FCRAM_PADDR;
use zakuro_core::memory::{MemoryRegion, MemoryState, Permission};
use zakuro_core::room::{Connection, Mac};

use crate::albw_bump::{Bump, Other};
use crate::albw_dye;
use crate::albw_life::{write_control, Life, Lives, Mate, Notice, HOOK_LIFE};
use crate::albw_native::{is_heap_ptr, read_f32, read_u16, read_u32, read_u8, write_f32, write_u16, write_u32, AlbwSnapshot, PositionAnchor};
use crate::albw_world::wallet::{AuthorityBinding, ResyncReason, WalletMsg};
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
// The native player heap can hold one extra body. Only reserve this block
// when a second remote player actually needs a model (after sound scratch).
const SECOND_BODY_BLOCK: u32 = 0x007A_FF98;
const SECOND_BODY_HEAP: u32 = SECOND_BODY_BLOCK + 4;
const SECOND_BODY_SIZE: u32 = 0x0002_0000;

fn ensure_second_body_heap(memory: &mut Memory, linear_base: u32) -> bool {
    ensure_coop_heap(
        memory,
        linear_base,
        SECOND_BODY_BLOCK,
        Some(SECOND_BODY_HEAP),
        SECOND_BODY_SIZE,
        b"FRESCBDY",
        b"fresc_body\0",
        0x100,
    )
    .is_some()
}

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

const PROTOCOL: u16 = zakuro_core::room::COOP_PROTOCOL;
const ADV_MAGIC: &[u8; 4] = b"ADV1";

pub fn is_adventure_frame(bytes: &[u8]) -> bool {
    bytes.starts_with(ADV_MAGIC)
}
const WALLET_BATCH: usize = 32;
const WALLET_QUEUE: usize = 512;
/// a peer's paintings kept, a little more than the playback delay.
const PAINTINGS_KEPT: usize = 24;
/// a push heard holds this many frames, packets come every frame or two.
const PUSH_HOLD: u32 = 3;
const MAX_WORLD_EVENTS: usize = 16;
const MAX_COOP_BODY: usize = zakuro_core::room::LARGEST - 64;
const SNAP_MAGIC: &[u8; 3] = b"SN1";
const SNAP_CHUNK_MAX: usize = 8 * 1024;
const SNAP_MAX_CHUNKS: u16 = crate::albw_prog::SNAPSHOT_MAX_BYTES.div_ceil(SNAP_CHUNK_MAX) as u16;
const SNAP_MISSING_CAP: usize = 16;
const SNAP_CHUNK_RESEND: Duration = Duration::from_millis(500);
const SNAP_TRANSFER_TIMEOUT: Duration = Duration::from_secs(15);
const SNAP_LEGACY_FALLBACK: Duration = Duration::from_secs(4);
const SNAP_MAX_RETRIES: u8 = 4;
const SNAP_MAX_REQ_RETRIES: u8 = 3;
const SNAP_ACK_INTERVAL: Duration = Duration::from_millis(250);
const SNAP_ACK_GAP_INTERVAL: Duration = Duration::from_millis(100);
const SNAP_PENDING_CAP: usize = 64;
const SNAP_ASSEMBLED_CAP: usize = 16;
const SNAP_HIGH_WATER_CAP: usize = 128;
const PENDING_WORLD_CAP: usize = 2048;
const WORLD_INBOX_CAP: usize = 512;
const WORLD_INBOX_PRIORITY_CAP: usize = 4096;
const DEFERRED_PROGRESS_CAP: usize = 16_384;
const PROGRESS_QUEUE_FEED_LIMIT: usize = 512;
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
const LIVING_PEER_DROP_GRACE: Duration = Duration::from_secs(30);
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
    pub wallet_msgs: Vec<WalletMsg>,
    pub resources: Option<crate::albw_prog::resources::Frame>,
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

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum SnapFrame {
    Request {
        target_tag: u32,
    },
    Chunk {
        target_tag: u32,
        epoch: u64,
        chunk_idx: u16,
        chunk_count: u16,
        total_len: u32,
        crc32: u32,
        data: Vec<u8>,
    },
    Ack {
        target_tag: u32,
        epoch: u64,
        received_up_to: u16,
        missing: Vec<u16>,
        done: bool,
    },
}

impl SnapFrame {
    fn sane(&self) -> bool {
        match self {
            SnapFrame::Request { target_tag } => *target_tag != 0,
            SnapFrame::Chunk { target_tag, epoch, chunk_idx, chunk_count, total_len, data, .. } => {
                if *target_tag == 0
                    || *epoch == 0
                    || *chunk_count == 0
                    || *chunk_count > SNAP_MAX_CHUNKS
                    || *chunk_idx >= *chunk_count
                    || *total_len == 0
                    || *total_len as usize > crate::albw_prog::SNAPSHOT_MAX_BYTES
                    || data.is_empty()
                    || data.len() > SNAP_CHUNK_MAX
                {
                    return false;
                }
                let total = *total_len as usize;
                if total.div_ceil(SNAP_CHUNK_MAX) != *chunk_count as usize {
                    return false;
                }
                let expected_len = if *chunk_idx + 1 < *chunk_count {
                    SNAP_CHUNK_MAX
                } else {
                    total - (*chunk_idx as usize * SNAP_CHUNK_MAX)
                };
                data.len() == expected_len
            }
            SnapFrame::Ack { target_tag, epoch, received_up_to, missing, done } => {
                *target_tag != 0
                    && *epoch != 0
                    && *received_up_to <= SNAP_MAX_CHUNKS
                    && missing.len() <= SNAP_MISSING_CAP
                    && missing.iter().all(|&idx| idx < SNAP_MAX_CHUNKS)
                    && (!*done || missing.is_empty())
            }
        }
    }
}

struct OutgoingSnap {
    epoch: u64,
    bytes: Vec<u8>,
    crc32: u32,
    chunk_count: u16,
    next_idx: u16,
    resend_queue: VecDeque<u16>,
    acked_up_to: u16,
    retries: u8,
    last_sent_at: Option<Instant>,
    last_ack_at: Instant,
    done: bool,
}

struct IncomingSnap {
    sender_tag: u32,
    epoch: u64,
    total_len: u32,
    crc32: u32,
    chunk_count: u16,
    chunks: Vec<Option<Vec<u8>>>,
    received_count: u16,
    max_received_idx: u16,
    last_activity: Instant,
    last_ack_at: Option<Instant>,
    done: bool,
}

impl Packet {
    fn has_fx1(&self) -> bool {
        let hidden = self.pose.and_then(|pose| pose.visual).is_some_and(|v| v.hidden);
        hidden || self.projectiles.iter().any(|p| p.flame.is_some())
    }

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

    pub fn encode_with_snap(&self, snap: Option<&SnapFrame>) -> Vec<u8> {
        let mut bytes = self.encode();
        if bytes.is_empty() {
            return bytes;
        }
        if let Some(frame) = snap {
            if self.has_fx1() || !frame.sane() {
                return bytes;
            }
            let Ok(encoded_snap) = postcard::to_allocvec(frame) else {
                return bytes;
            };
            bytes.extend_from_slice(SNAP_MAGIC);
            bytes.extend_from_slice(&encoded_snap);
        }
        bytes
    }

    pub fn decode_with_snap(bytes: &[u8], program: u64) -> Option<(Packet, Option<SnapFrame>)> {
        if is_adventure_frame(bytes) {
            return None;
        }
        let (mut packet, tail) = postcard::take_from_bytes::<Packet>(bytes).ok()?;
        let mut snap = None;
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
        } else if let Some(sn) = tail.strip_prefix(SNAP_MAGIC) {
            let (frame, rest) = postcard::take_from_bytes::<SnapFrame>(sn).ok()?;
            if !rest.is_empty() || !frame.sane() {
                return None;
            }
            snap = Some(frame);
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
            && packet.resources.as_ref().is_none_or(|frame| frame.sane())
            && packet.wallet_msgs.len() <= WALLET_BATCH
            && packet.wallet_msgs.iter().all(|msg| msg.sane(packet.sender_tag))
            && !packet.world_events.iter().any(|e| matches!(e.change, crate::albw_world::WorldChange::Wallet { .. }))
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
            .map(|packet| (packet, snap))
    }

    /// a packet of this co-op for this game, none for anything else.
    #[allow(dead_code)]
    pub fn decode(bytes: &[u8], program: u64) -> Option<Packet> {
        Self::decode_with_snap(bytes, program).map(|(packet, _)| packet)
    }
}

fn fit_coop_packet_with_snap(packet: &mut Packet, snap: Option<&SnapFrame>) -> Option<(Vec<u8>, bool)> {
    let attach = snap.filter(|_| !packet.has_fx1());
    let encode_if_fits = |packet: &Packet, s: Option<&SnapFrame>| -> Option<Vec<u8>> {
        let bytes = packet.encode_with_snap(s);
        (!bytes.is_empty() && bytes.len() <= MAX_COOP_BODY).then_some(bytes)
    };
    if let Some(s) = attach {
        if let Some(bytes) = encode_if_fits(packet, Some(s)) {
            return Some((bytes, true));
        }
        if packet.painting.take().is_some() {
            if let Some(bytes) = encode_if_fits(packet, Some(s)) {
                return Some((bytes, true));
            }
        }
        if !packet.tools.is_empty() {
            packet.tools.clear();
            if let Some(bytes) = encode_if_fits(packet, Some(s)) {
                return Some((bytes, true));
            }
        }
        if !packet.projectiles.is_empty() {
            packet.projectiles.clear();
            if let Some(bytes) = encode_if_fits(packet, Some(s)) {
                return Some((bytes, true));
            }
        }
        if !packet.effects.is_empty() {
            packet.effects.clear();
            if let Some(bytes) = encode_if_fits(packet, Some(s)) {
                return Some((bytes, true));
            }
        }
        if !packet.effect_events.is_empty() {
            packet.effect_events.clear();
            if let Some(bytes) = encode_if_fits(packet, Some(s)) {
                return Some((bytes, true));
            }
        }
        if !packet.sound_events.is_empty() {
            packet.sound_events.clear();
            if let Some(bytes) = encode_if_fits(packet, Some(s)) {
                return Some((bytes, true));
            }
        }
        if !packet.anim_events.is_empty() {
            packet.anim_events.clear();
            if let Some(bytes) = encode_if_fits(packet, Some(s)) {
                return Some((bytes, true));
            }
        }
        if !packet.enemies.is_empty() {
            packet.enemies.clear();
            if let Some(bytes) = encode_if_fits(packet, Some(s)) {
                return Some((bytes, true));
            }
        }
        if !packet.push_blocks.is_empty() {
            packet.push_blocks.clear();
            if let Some(bytes) = encode_if_fits(packet, Some(s)) {
                return Some((bytes, true));
            }
        }
        if !packet.pushes.is_empty() {
            packet.pushes.clear();
            if let Some(bytes) = encode_if_fits(packet, Some(s)) {
                return Some((bytes, true));
            }
        }
    }
    fit_coop_packet(packet).map(|bytes| (bytes, false))
}

fn fit_coop_packet(packet: &mut Packet) -> Option<Vec<u8>> {
    fn encode_if_fits(packet: &Packet) -> Option<Vec<u8>> {
        let bytes = packet.encode();
        (!bytes.is_empty() && bytes.len() <= MAX_COOP_BODY).then_some(bytes)
    }

    if let Some(bytes) = encode_if_fits(packet) {
        return Some(bytes);
    }
    if packet.painting.take().is_some() {
        if let Some(bytes) = encode_if_fits(packet) {
            return Some(bytes);
        }
    }
    if !packet.tools.is_empty() {
        packet.tools.clear();
        if let Some(bytes) = encode_if_fits(packet) {
            return Some(bytes);
        }
    }
    if !packet.projectiles.is_empty() {
        packet.projectiles.clear();
        if let Some(bytes) = encode_if_fits(packet) {
            return Some(bytes);
        }
    }
    if !packet.effects.is_empty() {
        packet.effects.clear();
        if let Some(bytes) = encode_if_fits(packet) {
            return Some(bytes);
        }
    }
    if !packet.effect_events.is_empty() {
        packet.effect_events.clear();
        if let Some(bytes) = encode_if_fits(packet) {
            return Some(bytes);
        }
    }
    if !packet.sound_events.is_empty() {
        packet.sound_events.clear();
        if let Some(bytes) = encode_if_fits(packet) {
            return Some(bytes);
        }
    }
    if !packet.anim_events.is_empty() {
        packet.anim_events.clear();
        if let Some(bytes) = encode_if_fits(packet) {
            return Some(bytes);
        }
    }
    if !packet.enemies.is_empty() {
        packet.enemies.clear();
        if let Some(bytes) = encode_if_fits(packet) {
            return Some(bytes);
        }
    }
    if !packet.push_blocks.is_empty() {
        packet.push_blocks.clear();
        if let Some(bytes) = encode_if_fits(packet) {
            return Some(bytes);
        }
    }
    if !packet.pushes.is_empty() {
        packet.pushes.clear();
        if let Some(bytes) = encode_if_fits(packet) {
            return Some(bytes);
        }
    }
    let had_world = !packet.world_events.is_empty();
    let first_is_progress = packet.world_events.first().is_some_and(|ev| matches!(ev.change, crate::albw_world::WorldChange::Progress(_)));
    while !packet.world_events.is_empty() {
        packet.world_events.pop();
        if let Some(bytes) = encode_if_fits(packet) {
            if had_world && packet.world_events.is_empty() {
                log::warn!("co-op: single world event exceeded {MAX_COOP_BODY} bytes (progress={first_is_progress}); skipped in this packet");
            }
            return Some(bytes);
        }
    }
    if packet.boss_arena.take().is_some() || packet.pose.take().is_some() {
        if let Some(bytes) = encode_if_fits(packet) {
            return Some(bytes);
        }
    }
    if !packet.anim_acks.is_empty() || !packet.effect_acks.is_empty() || !packet.sound_acks.is_empty() || !packet.world_acks.is_empty() {
        packet.anim_acks.clear();
        packet.effect_acks.clear();
        packet.sound_acks.clear();
        packet.world_acks.clear();
        if let Some(bytes) = encode_if_fits(packet) {
            return Some(bytes);
        }
    }
    log::warn!("co-op: outgoing packet still exceeded {MAX_COOP_BODY} bytes after shedding; skipped");
    None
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
    /// the last sample sent, kept as a template for pause keepalives.
    last_packet: Option<Packet>,
    ack_cursor: usize,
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
    wallet_ready: bool,
    wallet_sync_at: Option<Instant>,
    wallet_binding: crate::albw_world::wallet::AuthorityBinding,
    wallet_host: Option<crate::albw_world::wallet::WalletHost>,
    wallet_client: Option<crate::albw_world::wallet::WalletClient>,
    wallet_paused_inbox: VecDeque<(Mac, crate::albw_world::wallet::WalletMsg)>,
    wallet_paused_outbox: VecDeque<crate::albw_world::wallet::WalletMsg>,
    /// chests, doors, items and hearts shared with the others.
    progress: crate::albw_prog::Progress,
    deferred_progress: VecDeque<crate::albw_prog::ProgEvent>,
    deferred_progress_seen: HashSet<(u32, u32)>,
    /// the players told this one's progress so far, by their tag.
    prog_told: HashSet<u32>,
    next_snap_epoch: u64,
    snap_capable: HashSet<Mac>,
    outgoing_snaps: HashMap<u32, OutgoingSnap>,
    incoming_snaps: HashMap<Mac, IncomingSnap>,
    pending_snap_frames: VecDeque<SnapFrame>,
    assembled_snaps: VecDeque<(Mac, u32, u64, Vec<u8>)>,
    snap_requests_pending: HashMap<u32, u8>,
    prog_legacy_wait: HashMap<u32, Instant>,
    prog_high_water: BTreeMap<u32, (u32, u64)>,
    prog_high_water_tick: u64,
    last_applied_snap_epoch: HashMap<u32, (u64, u64)>,
    snap_last_paused_at: Option<Instant>,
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
    living_peer_grace: HashMap<Mac, Instant>,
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

    fn is_cosmetic_world_change(change: &crate::albw_world::WorldChange) -> bool {
        use crate::albw_world::WorldChange;
        matches!(
            change,
            WorldChange::Break { .. }
                | WorldChange::Drop { .. }
                | WorldChange::Gone { .. }
                | WorldChange::Prop { .. }
                | WorldChange::PushBlock { .. }
                | WorldChange::Heal { .. }
        )
    }

    fn collect_acks(peers: &HashMap<Mac, Peer>, cursor: usize, select: impl Fn(&Peer) -> u32) -> Vec<(u32, u32)> {
        let mut eligible: Vec<(Mac, u32, u32)> = peers
            .iter()
            .filter_map(|(&mac, peer)| {
                let id = select(peer);
                (id > 0).then_some((mac, peer.sender_tag?, id))
            })
            .collect();
        if eligible.is_empty() {
            return Vec::new();
        }
        eligible.sort_by_key(|(mac, _, _)| *mac);
        let len = eligible.len();
        let start = cursor % len;
        let take = len.min(8);
        (0..take)
            .map(|offset| {
                let (_, tag, id) = eligible[(start + offset) % len];
                (tag, id)
            })
            .collect()
    }

    fn any_pending_ack(&self) -> bool {
        self.peers.values().any(|peer| {
            peer.sender_tag.is_some()
                && (peer.last_seen_event_id > 0
                    || peer.last_seen_effect_id > 0
                    || peer.last_seen_sound_id > 0
                    || peer.last_seen_world_id > 0)
        })
    }

    fn evict_silent_peers(&mut self, now: Instant) {
        let mut evicted_tags = Vec::new();
        let mut evicted_living = Vec::new();
        let mut evicted_macs = Vec::new();
        self.peers.retain(|&mac, peer| {
            let keep = now.saturating_duration_since(peer.heard) < SILENT;
            if !keep {
                evicted_macs.push(mac);
                if let Some(tag) = peer.sender_tag {
                    evicted_tags.push(tag);
                }
                if peer.life == Life::Alive {
                    evicted_living.push(mac);
                }
            }
            keep
        });
        for mac in evicted_macs {
            self.snap_capable.remove(&mac);
            if self.incoming_snaps.get(&mac).is_some_and(|inc| !inc.done) {
                self.incoming_snaps.remove(&mac);
            }
        }
        for mac in evicted_living {
            self.living_peer_grace.insert(mac, now);
        }
        self.living_peer_grace.retain(|_, lost_at| now.saturating_duration_since(*lost_at) < LIVING_PEER_DROP_GRACE);
        for tag in evicted_tags {
            if !self.peers.values().any(|peer| peer.sender_tag == Some(tag)) {
                self.prog_told.remove(&tag);
                self.outgoing_snaps.remove(&tag);
                self.prog_legacy_wait.remove(&tag);
                self.snap_requests_pending.remove(&tag);
            }
        }
    }

    fn shift_snap_timers(&mut self, dt: Duration) {
        if dt.is_zero() {
            return;
        }
        for out in self.outgoing_snaps.values_mut() {
            if let Some(sent) = out.last_sent_at.as_mut() {
                *sent += dt;
            }
            out.last_ack_at += dt;
        }
        for inc in self.incoming_snaps.values_mut() {
            inc.last_activity += dt;
            if let Some(ack) = inc.last_ack_at.as_mut() {
                *ack += dt;
            }
        }
        for started in self.prog_legacy_wait.values_mut() {
            *started += dt;
        }
    }

    fn enqueue_snap_frame(&mut self, frame: SnapFrame) {
        if !frame.sane() {
            return;
        }
        if self.pending_snap_frames.len() >= SNAP_PENDING_CAP {
            self.pending_snap_frames.pop_front();
        }
        self.pending_snap_frames.push_back(frame);
    }

    fn request_snapshot_retry(&mut self, target_tag: u32) {
        let count = self.snap_requests_pending.entry(target_tag).or_insert(0);
        if *count >= SNAP_MAX_REQ_RETRIES {
            return;
        }
        *count += 1;
        self.enqueue_snap_frame(SnapFrame::Request { target_tag });
    }

    fn start_outgoing_snap(&mut self, target_tag: u32, now: Instant) {
        if !self.progress.attached() {
            return;
        }
        self.next_snap_epoch = self.next_snap_epoch.wrapping_add(1).max(1);
        let epoch = self.next_snap_epoch;
        let Some(bytes) = self.progress.build_snapshot(epoch) else {
            return;
        };
        if bytes.is_empty() || bytes.len() > crate::albw_prog::SNAPSHOT_MAX_BYTES {
            return;
        }
        let crc32 = crate::albw_prog::crc32(&bytes);
        let chunk_count = bytes.len().div_ceil(SNAP_CHUNK_MAX) as u16;
        self.outgoing_snaps.insert(
            target_tag,
            OutgoingSnap {
                epoch,
                bytes,
                crc32,
                chunk_count,
                next_idx: 0,
                resend_queue: VecDeque::new(),
                acked_up_to: 0,
                retries: 0,
                last_sent_at: None,
                last_ack_at: now,
                done: false,
            },
        );
    }

    fn make_chunk_frame(target_tag: u32, out: &OutgoingSnap, idx: u16) -> Option<SnapFrame> {
        let start = idx as usize * SNAP_CHUNK_MAX;
        let end = (start + SNAP_CHUNK_MAX).min(out.bytes.len());
        if start >= end {
            return None;
        }
        Some(SnapFrame::Chunk {
            target_tag,
            epoch: out.epoch,
            chunk_idx: idx,
            chunk_count: out.chunk_count,
            total_len: out.bytes.len() as u32,
            crc32: out.crc32,
            data: out.bytes[start..end].to_vec(),
        })
    }

    fn next_outgoing_snap_frame(&mut self, now: Instant) -> Option<SnapFrame> {
        if let Some(frame) = self.pending_snap_frames.pop_front() {
            return Some(frame);
        }
        let active_tags: HashSet<u32> = self.peers.values().filter_map(|p| p.sender_tag).collect();
        self.outgoing_snaps.retain(|tag, out| !out.done && active_tags.contains(tag) && now.saturating_duration_since(out.last_ack_at) < SNAP_TRANSFER_TIMEOUT);
        let mut tags: Vec<u32> = self.outgoing_snaps.keys().copied().collect();
        tags.sort_unstable();
        let mut drop_tags = Vec::new();
        let mut chosen = None;
        for tag in tags {
            let Some(out) = self.outgoing_snaps.get_mut(&tag) else { continue };
            if let Some(idx) = out.resend_queue.pop_front() {
                if let Some(frame) = Self::make_chunk_frame(tag, out, idx) {
                    out.last_sent_at = Some(now);
                    chosen = Some(frame);
                    break;
                }
            }
            if out.next_idx < out.chunk_count {
                let idx = out.next_idx;
                out.next_idx += 1;
                if let Some(frame) = Self::make_chunk_frame(tag, out, idx) {
                    out.last_sent_at = Some(now);
                    chosen = Some(frame);
                    break;
                }
            }
            if out.acked_up_to < out.chunk_count && out.last_sent_at.is_none_or(|t| now.saturating_duration_since(t) >= SNAP_CHUNK_RESEND) {
                if out.retries >= SNAP_MAX_RETRIES {
                    drop_tags.push(tag);
                    continue;
                }
                out.retries += 1;
                for idx in out.acked_up_to..out.chunk_count {
                    out.resend_queue.push_back(idx);
                }
                if let Some(idx) = out.resend_queue.pop_front() {
                    if let Some(frame) = Self::make_chunk_frame(tag, out, idx) {
                        out.last_sent_at = Some(now);
                        chosen = Some(frame);
                        break;
                    }
                }
            }
        }
        for tag in drop_tags {
            self.outgoing_snaps.remove(&tag);
        }
        chosen
    }

    fn build_snap_control_packet(&mut self, program: u64) -> Packet {
        let sender_tag = self.ensure_sender_tag();
        let colour = self.last_packet.as_ref().map_or(0, |p| p.colour);
        Packet {
            protocol: PROTOCOL,
            program,
            sequence: self.sequence,
            frame: self.emulated_frame,
            sender_tag,
            colour,
            pose: None,
            anim_events: Vec::new(),
            anim_acks: Vec::new(),
            effects: Vec::new(),
            effect_events: Vec::new(),
            effect_acks: Vec::new(),
            sound_events: Vec::new(),
            sound_acks: Vec::new(),
            world_events: Vec::new(),
            world_acks: Vec::new(),
            wallet_msgs: Vec::new(),
            resources: None,
            pushes: Vec::new(),
            life: self.lives.life.wire(),
            revive: self.lives.revive,
            painting: None,
            enemies: Vec::new(),
            tools: Vec::new(),
            projectiles: Vec::new(),
            push_blocks: Vec::new(),
            boss_arena: None,
        }
    }

    fn handle_snap_frame(&mut self, from: Mac, sender_tag: u32, frame: SnapFrame, now: Instant) {
        self.snap_capable.insert(from);
        self.prog_legacy_wait.remove(&sender_tag);
        let my_tag = self.ensure_sender_tag();
        let target_tag = match &frame {
            SnapFrame::Request { target_tag } | SnapFrame::Chunk { target_tag, .. } | SnapFrame::Ack { target_tag, .. } => *target_tag,
        };
        if target_tag != my_tag {
            return;
        }
        match frame {
            SnapFrame::Request { .. } => {
                let already_queued = self
                    .outgoing_snaps
                    .get(&sender_tag)
                    .is_some_and(|out| out.next_idx == 0 && out.last_sent_at.is_none());
                if !already_queued {
                    self.start_outgoing_snap(sender_tag, now);
                }
            }
            SnapFrame::Ack { epoch, received_up_to, missing, done, .. } => {
                let mut remove = false;
                if let Some(out) = self.outgoing_snaps.get_mut(&sender_tag) {
                    if out.epoch == epoch {
                        out.last_ack_at = now;
                        if done {
                            out.done = true;
                            remove = true;
                        } else {
                            let clamped = received_up_to.min(out.chunk_count);
                            if clamped > out.acked_up_to {
                                out.acked_up_to = clamped;
                                out.retries = 0;
                            }
                            out.resend_queue.retain(|&idx| idx >= out.acked_up_to);
                            for idx in missing {
                                if idx < out.chunk_count && idx >= out.acked_up_to && !out.resend_queue.contains(&idx) && out.resend_queue.len() < out.chunk_count as usize {
                                    out.resend_queue.push_back(idx);
                                }
                            }
                        }
                    }
                }
                if remove {
                    self.outgoing_snaps.remove(&sender_tag);
                }
            }
            SnapFrame::Chunk { epoch, chunk_idx, chunk_count, total_len, crc32, data, .. } => {
                if let Some(&(applied_epoch, _)) = self.last_applied_snap_epoch.get(&sender_tag) {
                    if epoch < applied_epoch {
                        return;
                    }
                    if epoch == applied_epoch {
                        self.enqueue_snap_frame(SnapFrame::Ack {
                            target_tag: sender_tag,
                            epoch,
                            received_up_to: chunk_count,
                            missing: Vec::new(),
                            done: true,
                        });
                        return;
                    }
                }
                let reset = match self.incoming_snaps.get(&from) {
                    Some(existing) if existing.sender_tag == sender_tag && existing.epoch > epoch => return,
                    Some(existing) if existing.sender_tag == sender_tag && existing.epoch == epoch => {
                        if existing.chunk_count != chunk_count || existing.total_len != total_len || existing.crc32 != crc32 {
                            self.incoming_snaps.remove(&from);
                            self.pending_snap_frames.retain(|f| !matches!(f, SnapFrame::Ack { target_tag, epoch: ack_epoch, .. } if *target_tag == sender_tag && *ack_epoch == epoch));
                            self.request_snapshot_retry(sender_tag);
                            return;
                        }
                        false
                    }
                    _ => true,
                };
                if reset {
                    self.incoming_snaps.insert(
                        from,
                        IncomingSnap {
                            sender_tag,
                            epoch,
                            total_len,
                            crc32,
                            chunk_count,
                            chunks: vec![None; chunk_count as usize],
                            received_count: 0,
                            max_received_idx: 0,
                            last_activity: now,
                            last_ack_at: None,
                            done: false,
                        },
                    );
                }
                let (completed, ack_frame, bad_crc) = {
                    let Some(inc) = self.incoming_snaps.get_mut(&from) else { return };
                    inc.last_activity = now;
                    if inc.done {
                        (
                            None,
                            Some(SnapFrame::Ack {
                                target_tag: sender_tag,
                                epoch: inc.epoch,
                                received_up_to: inc.chunk_count,
                                missing: Vec::new(),
                                done: true,
                            }),
                            false,
                        )
                    } else {
                        if inc.chunks[chunk_idx as usize].is_none() {
                            inc.chunks[chunk_idx as usize] = Some(data);
                            inc.received_count += 1;
                            inc.max_received_idx = inc.max_received_idx.max(chunk_idx);
                        }
                        if inc.received_count == inc.chunk_count {
                            let mut assembled = Vec::with_capacity(inc.total_len as usize);
                            for chunk in inc.chunks.iter().flatten() {
                                assembled.extend_from_slice(chunk);
                            }
                            if assembled.len() == inc.total_len as usize && crate::albw_prog::crc32(&assembled) == inc.crc32 {
                                inc.done = true;
                                inc.chunks.clear();
                                inc.last_ack_at = Some(now);
                                (
                                    Some(assembled),
                                    Some(SnapFrame::Ack {
                                        target_tag: sender_tag,
                                        epoch: inc.epoch,
                                        received_up_to: inc.chunk_count,
                                        missing: Vec::new(),
                                        done: true,
                                    }),
                                    false,
                                )
                            } else {
                                (None, None, true)
                            }
                        } else {
                            let mut received_up_to = 0u16;
                            while (received_up_to as usize) < inc.chunks.len() && inc.chunks[received_up_to as usize].is_some() {
                                received_up_to += 1;
                            }
                            let missing: Vec<u16> = (received_up_to..=inc.max_received_idx)
                                .filter(|&i| inc.chunks[i as usize].is_none())
                                .take(SNAP_MISSING_CAP)
                                .collect();
                            let gap_due = !missing.is_empty() && inc.last_ack_at.is_none_or(|t| now.saturating_duration_since(t) >= SNAP_ACK_GAP_INTERVAL);
                            let periodic_due = inc.last_ack_at.is_none_or(|t| now.saturating_duration_since(t) >= SNAP_ACK_INTERVAL) || inc.received_count.is_multiple_of(4);
                            let ack = (gap_due || periodic_due).then(|| {
                                inc.last_ack_at = Some(now);
                                SnapFrame::Ack {
                                    target_tag: sender_tag,
                                    epoch: inc.epoch,
                                    received_up_to,
                                    missing,
                                    done: false,
                                }
                            });
                            (None, ack, false)
                        }
                    }
                };
                if bad_crc {
                    self.incoming_snaps.remove(&from);
                    self.pending_snap_frames.retain(|f| !matches!(f, SnapFrame::Ack { target_tag, epoch: ack_epoch, .. } if *target_tag == sender_tag && *ack_epoch == epoch));
                    self.request_snapshot_retry(sender_tag);
                    return;
                }
                if let Some(assembled) = completed {
                    self.snap_requests_pending.remove(&sender_tag);
                    self.assembled_snaps.retain(|(m, t, _, _)| !(*m == from && *t == sender_tag));
                    if self.assembled_snaps.len() >= SNAP_ASSEMBLED_CAP {
                        self.assembled_snaps.pop_front();
                    }
                    self.assembled_snaps.push_back((from, sender_tag, epoch, assembled));
                }
                if let Some(ack) = ack_frame {
                    self.enqueue_snap_frame(ack);
                }
            }
        }
    }

    fn active_cursor_tags(&self) -> Vec<u32> {
        let mut tags = Vec::with_capacity(self.peers.len() + 1);
        if self.sender_tag != 0 {
            tags.push(self.sender_tag);
        }
        for peer in self.peers.values() {
            if let Some(tag) = peer.sender_tag.filter(|&t| t != 0) {
                if !tags.contains(&tag) {
                    tags.push(tag);
                }
            }
        }
        tags
    }

    fn next_cursor_tick(&mut self) -> u64 {
        self.prog_high_water_tick = self.prog_high_water_tick.wrapping_add(1).max(1);
        self.prog_high_water_tick
    }

    fn is_stale_snap_epoch(&self, sender_tag: u32, epoch: u64) -> bool {
        self.last_applied_snap_epoch.get(&sender_tag).is_some_and(|&(applied, _)| epoch <= applied)
    }

    fn record_applied_snap_epoch(&mut self, sender_tag: u32, epoch: u64) {
        if sender_tag == 0 || epoch == 0 {
            return;
        }
        let tick = self.next_cursor_tick();
        self.last_applied_snap_epoch
            .entry(sender_tag)
            .and_modify(|(cur_epoch, cur_tick)| {
                *cur_epoch = (*cur_epoch).max(epoch);
                *cur_tick = tick;
            })
            .or_insert((epoch, tick));
        if self.last_applied_snap_epoch.len() > SNAP_HIGH_WATER_CAP {
            let pinned: HashSet<u32> = self.active_cursor_tags().into_iter().collect();
            while self.last_applied_snap_epoch.len() > SNAP_HIGH_WATER_CAP {
                let drop_key = self
                    .last_applied_snap_epoch
                    .iter()
                    .filter(|(k, _)| !pinned.contains(k))
                    .min_by_key(|(&k, &(_, t))| (t, k))
                    .map(|(&k, _)| k);
                let Some(key) = drop_key else { break };
                self.last_applied_snap_epoch.remove(&key);
            }
        }
    }

    fn high_water_id(&self, tag: u32) -> Option<u32> {
        self.prog_high_water.get(&tag).map(|&(id, _)| id)
    }

    fn record_high_water(&mut self, tag: u32, id: u32) {
        if tag == 0 || id == 0 {
            return;
        }
        let tick = self.next_cursor_tick();
        self.prog_high_water
            .entry(tag)
            .and_modify(|(cur_id, cur_tick)| {
                *cur_id = (*cur_id).max(id);
                *cur_tick = tick;
            })
            .or_insert((id, tick));
        if self.prog_high_water.len() > SNAP_HIGH_WATER_CAP {
            let pinned: HashSet<u32> = self.active_cursor_tags().into_iter().collect();
            while self.prog_high_water.len() > SNAP_HIGH_WATER_CAP {
                let drop_key = self
                    .prog_high_water
                    .iter()
                    .filter(|(k, _)| !pinned.contains(k))
                    .min_by_key(|(&k, &(_, t))| (t, k))
                    .map(|(&k, _)| k);
                let Some(key) = drop_key else { break };
                log::warn!("prog: evicting inactive high-water cursor for tag {key}");
                self.prog_high_water.remove(&key);
            }
        }
    }

    fn maintain_incoming_snaps(&mut self, now: Instant) {
        let mut retry_tags = Vec::new();
        self.incoming_snaps.retain(|_, inc| {
            if inc.done {
                return true;
            }
            let alive = now.saturating_duration_since(inc.last_activity) < SNAP_TRANSFER_TIMEOUT;
            if !alive {
                retry_tags.push(inc.sender_tag);
            }
            alive
        });
        for tag in retry_tags {
            self.request_snapshot_retry(tag);
        }
    }

    fn has_active_incoming_snap(&self) -> bool {
        self.incoming_snaps.values().any(|inc| !inc.done)
    }

    fn suppress_ravio_reclaim(&mut self, now: Instant, mates: &[Mate]) -> bool {
        self.living_peer_grace.retain(|_, lost_at| now.saturating_duration_since(*lost_at) < LIVING_PEER_DROP_GRACE);
        crate::albw_life::suppress_reclaim_with_grace(self.lives.life, mates, !self.living_peer_grace.is_empty())
    }

    fn defer_progress(&mut self, step: crate::albw_prog::ProgEvent) -> bool {
        let key = (step.sender, step.id);
        if self.deferred_progress_seen.contains(&key) {
            return true;
        }
        if self.deferred_progress.len() >= DEFERRED_PROGRESS_CAP {
            return false;
        }
        self.deferred_progress_seen.insert(key);
        self.deferred_progress.push_back(step);
        true
    }

    fn flush_deferred_progress(&mut self) {
        if !self.progress.attached() || self.has_active_incoming_snap() {
            return;
        }
        let standing = self.lives.standing();
        while self.progress.probe().queue_len < PROGRESS_QUEUE_FEED_LIMIT {
            let Some(step) = self.deferred_progress.pop_front() else {
                break;
            };
            if self.high_water_id(step.sender).is_some_and(|hi| step.id <= hi) {
                continue;
            }
            self.progress.apply(&step, standing);
            self.record_high_water(step.sender, step.id);
        }
        if self.deferred_progress.is_empty() {
            self.deferred_progress_seen.clear();
        }
    }

    fn ingest_world_events(&mut self, from: Mac, events: &[WorldEvent]) {
        for ev in events {
            let last_seen = self.peers.get(&from).map_or(0, |peer| peer.last_seen_world_id);
            if ev.id <= last_seen {
                continue;
            }
            if let crate::albw_world::WorldChange::Progress(step) = &ev.change {
                if !self.defer_progress(*step) {
                    break;
                }
                if let Some(peer) = self.peers.get_mut(&from) {
                    peer.last_seen_world_id = ev.id;
                }
                continue;
            }
            let Some(peer) = self.peers.get_mut(&from) else { break };
            if peer.world_inbox.len() >= WORLD_INBOX_CAP {
                if let Some(idx) = peer.world_inbox.iter().position(|queued| Self::is_cosmetic_world_change(&queued.change)) {
                    peer.world_inbox.remove(idx);
                } else if peer.world_inbox.len() >= WORLD_INBOX_PRIORITY_CAP {
                    break;
                }
            }
            peer.world_inbox.push_back(ev.clone());
            peer.last_seen_world_id = ev.id;
        }
    }

    fn queue_world(&mut self, course: u8, stage: u32, change: crate::albw_world::WorldChange) {
        self.next_world_event_id = self.next_world_event_id.wrapping_add(1).max(1);
        self.pending_world_events.push_back(WorldEvent { id: self.next_world_event_id, course, stage, change });
        while self.pending_world_events.len() > PENDING_WORLD_CAP {
            match self.pending_world_events.iter().position(|ev| !matches!(ev.change, crate::albw_world::WorldChange::Progress(_))) {
                Some(idx) => {
                    self.pending_world_events.remove(idx);
                }
                None => break,
            }
        }
    }

    /// the world's frame: what changed here goes to the others, what the
    /// others changed in this room to the game, and a player who just came
    /// in is told what is gone and what lies about.
    fn world_frame(&mut self, memory: &mut Memory, snap: &AlbwSnapshot, linear_base: u32, now: Instant) {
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
        self.wallet_frame(memory, snap, &changes, now);
        // what a fallen Link's game does is not the group's: the hidden one
        // rides the living and would take their drops twice
        if self.lives.standing() {
            for change in changes {
                if matches!(change, crate::albw_world::WorldChange::Wallet { .. }) {
                    continue;
                }
                self.queue_world(snap.course, snap.stage, change);
            }
        }
        self.progress_frame(memory, snap, linear_base, tag, now);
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
                } else {
                    self.defer_progress(*step);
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
    fn progress_frame(&mut self, memory: &mut Memory, snap: &AlbwSnapshot, linear_base: u32, tag: u32, now: Instant) {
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
        self.progress.start_resources(memory, snap, self.wallet_binding);
        let active_tags = self.active_cursor_tags();
        self.progress.set_active_cursor_tags(&active_tags);
        let mates = self.mates();
        let suppress = self.suppress_ravio_reclaim(now, &mates);
        self.progress.set_suppress_reclaim(memory, suppress);
        self.maintain_incoming_snaps(now);
        while let Some((from, sender_tag, epoch, bytes)) = self.assembled_snaps.pop_front() {
            if self.is_stale_snap_epoch(sender_tag, epoch) {
                continue;
            }
            match self.progress.apply_snapshot(&bytes) {
                Ok(cursors) => {
                    self.record_applied_snap_epoch(sender_tag, epoch);
                    for (cursor_tag, cursor_id) in cursors {
                        self.record_high_water(cursor_tag, cursor_id);
                    }
                    self.snap_requests_pending.remove(&sender_tag);
                    if self.debug.trace_prog {
                        log::info!("prog: applied snapshot epoch {epoch} ({} bytes) from tag {sender_tag}", bytes.len());
                    }
                }
                Err(reason) => {
                    log::warn!("prog: snapshot epoch {epoch} from tag {sender_tag} rejected: {reason}");
                    self.incoming_snaps.remove(&from);
                    self.request_snapshot_retry(sender_tag);
                }
            }
        }
        self.flush_deferred_progress();
        for step in self.progress.frame(memory, tag, self.lives.standing()) {
            self.record_high_water(step.sender, step.id);
            self.queue_world(snap.course, snap.stage, WorldChange::Progress(step));
        }
        self.settle_shop();
        self.progress.finish_resources(memory, snap);
        let fresh: Vec<(Mac, u32)> = self
            .peers
            .iter()
            .filter_map(|(&mac, peer)| {
                let peer_tag = peer.sender_tag?;
                (!self.prog_told.contains(&peer_tag)).then_some((mac, peer_tag))
            })
            .collect();
        for (mac, peer_tag) in fresh {
            self.prog_told.insert(peer_tag);
            self.start_outgoing_snap(peer_tag, now);
            if !self.snap_capable.contains(&mac) {
                self.prog_legacy_wait.entry(peer_tag).or_insert(now);
            }
        }
        let mut fallback_tags = Vec::new();
        self.prog_legacy_wait.retain(|&peer_tag, started| {
            let Some((&mac, _)) = self.peers.iter().find(|(_, p)| p.sender_tag == Some(peer_tag)) else {
                return false;
            };
            if self.snap_capable.contains(&mac) {
                return false;
            }
            if now.saturating_duration_since(*started) >= SNAP_LEGACY_FALLBACK {
                fallback_tags.push(peer_tag);
                return false;
            }
            true
        });
        for peer_tag in fallback_tags {
            self.outgoing_snaps.remove(&peer_tag);
            let told = self.progress.told();
            if self.debug.trace_prog && !told.is_empty() {
                log::info!("prog: legacy fallback telling {} steps to tag {peer_tag}", told.len());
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
    fn life_frame(&mut self, memory: &mut Memory, snap: &AlbwSnapshot, now: Instant) {
        let mates = self.mates();
        let hook = self.supports_spectating(snap);
        let vane = self.lives.standing() && self.lives.vane_activated(memory, snap);
        let told = self.lives.notices.len();
        let step = self.lives.step(snap, &mates, vane, hook);
        let suppress = self.suppress_ravio_reclaim(now, &mates);
        self.progress.set_suppress_reclaim(memory, suppress);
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
        let cursor = self.ack_cursor;
        let anim_acks = Self::collect_acks(&self.peers, cursor, |peer| peer.last_seen_event_id);
        let effects = if snap.in_game && !snap.scene_pending { self.local_effects.clone() } else { Vec::new() };
        let effect_events = self.pending_effect_events.iter().take(16).cloned().collect();
        let effect_acks = Self::collect_acks(&self.peers, cursor, |peer| peer.last_seen_effect_id);
        let sound_events = self.pending_sound_events.iter().take(16).cloned().collect();
        let sound_acks = Self::collect_acks(&self.peers, cursor, |peer| peer.last_seen_sound_id);
        let world_events = self.pending_world_events.iter().take(MAX_WORLD_EVENTS).cloned().collect();
        let world_acks = Self::collect_acks(&self.peers, cursor, |peer| peer.last_seen_world_id);
        self.ack_cursor = self.ack_cursor.wrapping_add(8);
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
            wallet_msgs: Vec::new(),
            resources: None,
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
            self.frame_closed(memory, linear_base, colour, solo_tunic);
            return;
        };
        let incoming = room.take_coop();
        self.frame_with_packets(memory, linear_base, room, incoming, colour, solo_tunic, bomb_friendly_fire, program, now);
    }

    pub fn frame_with_packets(
        &mut self,
        memory: &mut Memory,
        linear_base: u32,
        room: &Connection,
        incoming: Vec<(Mac, Vec<u8>)>,
        colour: LinkColour,
        solo_tunic: bool,
        bomb_friendly_fire: bool,
        program: u64,
        now: Instant,
    ) {
        if !room.open() {
            self.frame_closed(memory, linear_base, colour, solo_tunic);
            return;
        }
        self.frame_open(memory, linear_base, room, incoming, colour, bomb_friendly_fire, program, now);
    }

    fn frame_closed(&mut self, memory: &mut Memory, linear_base: u32, colour: LinkColour, solo_tunic: bool) {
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
    }

    fn frame_open(
        &mut self,
        memory: &mut Memory,
        linear_base: u32,
        room: &Connection,
        incoming: Vec<(Mac, Vec<u8>)>,
        colour: LinkColour,
        bomb_friendly_fire: bool,
        program: u64,
        now: Instant,
    ) {
        self.in_room = true;
        if let Some(prev) = self.snap_last_paused_at.take() {
            self.shift_snap_timers(now.saturating_duration_since(prev));
        }
        let snap = AlbwSnapshot::read(memory);
        self.bind_wallet(room, &snap);
        self.wallet_tick(now);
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
            let next_snap = self.next_outgoing_snap_frame(now);
            let mut packet = self.build_packet(memory, &snap, colour, program);
            self.fill_wallet_packet(&mut packet);
            packet.resources = self.progress.resources.outbound(now);
            if let Some((bytes, carried)) = fit_coop_packet_with_snap(&mut packet, next_snap.as_ref()) {
                if room.send_coop(bytes) {
                    self.wallet_paused_outbox.drain(..packet.wallet_msgs.len());
                }
                packet.wallet_msgs.clear();
                packet.resources = None;
                self.last_packet = Some(packet);
                if let (false, Some(frame)) = (carried, next_snap) {
                    let mut ctrl = self.build_snap_control_packet(program);
                    if let Some((ctrl_bytes, true)) = fit_coop_packet_with_snap(&mut ctrl, Some(&frame)) {
                        room.send_coop(ctrl_bytes);
                    }
                }
            }
        }
        for (from, bytes) in incoming {
            if let Some((packet, snap_frame)) = Packet::decode_with_snap(&bytes, program) {
                self.heard_with_snap(from, packet, snap_frame, now);
            }
        }
        self.evict_silent_peers(now);
        self.prune_acked();
        self.assign_slots();
        let looks = self.prepare_looks(memory, linear_base, &snap, colour);
        publish(memory, looks[0]);
        for peer in self.peers.values_mut() {
            peer.tick_frame();
        }
        self.world_frame(memory, &snap, linear_base, now);
        self.life_frame(memory, &snap, now);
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
                let painting = if snap.in_game {
                    self.slots[slot]
                        .and_then(|mac| self.peers.get(&mac))
                        .filter(|peer| peer.life != Life::Spectating)
                        .zip(pose.filter(|(pose, ..)| pose.visual.is_some_and(|visual| visual.merged)))
                        .and_then(|(peer, (pose, ..))| peer.painting_now().map(|painting| (painting.clone(), pose.course, pose.stage)))
                } else {
                    None
                };
                self.wall_writers[slot].write(memory, block, slot as u32, painting.as_ref().map(|(painting, course, stage)| (painting, *course, *stage)));
                self.wall_painted[slot] = painting.is_some();
            }
            match pose {
                Some((pose, phases, anim_seq)) if snap.in_game && pose.visual.is_none_or(|visual| !visual.merged) => {
                    if slot == 1 && !ensure_second_body_heap(memory, linear_base) {
                        clear_slot(memory, slot);
                        continue;
                    }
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
            let remote_data: Vec<(u32, Vec<crate::albw_item::HeldTool>, Vec<crate::albw_item::ProjectilePose>)> = if self.debug.no_held || !snap.in_game {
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

    /// An unhosted generic LAN server has no wallet authority. The creator
    /// seeds the ledger only after the save has supplied a real balance.
    pub fn bind_wallet(&mut self, room: &Connection, snap: &AlbwSnapshot) {
        if self.wallet_binding != AuthorityBinding::None {
            return;
        }
        let Some(host_mac) = room.host_mac() else { return };
        let self_mac = room.mac();
        if room.is_host() {
            if !snap.in_game || snap.scene_pending || snap.player_ptr == 0 {
                return;
            }
            self.set_wallet_authority(AuthorityBinding::Host { self_mac });
            let host = self.wallet_host.as_mut().unwrap();
            // An edit made just before opening the room is already in RAM.
            let external = crate::albw_world::take_external_wallet_delta(snap.player_ptr);
            host.ledger.balance = i32::from(snap.rupees).saturating_sub(external).clamp(0, 9999) as u16;
            host.record_local_cheat_delta(external);
            self.wallet_ready = true;
        } else {
            self.set_wallet_authority(AuthorityBinding::Client { self_mac, host_mac });
        }
    }

    /// Keep the host ledger outside emulated state. A guest instead asks
    /// for the latest balance with its new sender tag.
    pub fn after_savestate(&mut self) {
        let binding = self.wallet_binding;
        let host = self.wallet_host.take();
        let mut resources = std::mem::take(&mut self.progress.resources);
        self.forget();
        if binding.is_host() && resources.active() {
            resources.after_load();
            self.progress.resources = resources;
        }
        if let Some(mut host) = host {
            host.rebind_sender(self.ensure_sender_tag());
            self.wallet_binding = binding;
            self.wallet_host = Some(host);
            self.wallet_ready = true;
            self.on_host_savestate_loaded();
        } else if binding != AuthorityBinding::None {
            self.set_wallet_authority(binding);
        }
    }

    fn settle_shop(&mut self) {
        let Some(host) = self.wallet_host.as_mut() else { return };
        self.progress.resources.settle_sales(host, |msg| {
            if self.wallet_paused_outbox.len() < WALLET_QUEUE {
                self.wallet_paused_outbox.push_back(msg);
            } else {
                self.wallet_sync_at = None;
            }
        });
    }

    fn wallet_receive(&mut self, from: Mac, msgs: &[WalletMsg]) {
        if self.wallet_binding.is_host() {
            for msg in msgs {
                if matches!(msg, WalletMsg::Request(_) | WalletMsg::ResyncRequest { .. })
                    && self.wallet_paused_inbox.len() < WALLET_QUEUE {
                    self.wallet_paused_inbox.push_back((from, *msg));
                }
            }
        } else if self.wallet_binding.host_mac() == Some(from) {
            let Some(client) = &mut self.wallet_client else { return };
            for &msg in msgs {
                let previous_epoch = client.epoch;
                if let Ok(plan) = client.on_authoritative_msg(from, msg) {
                    if client.epoch != previous_epoch {
                        self.wallet_paused_outbox.clear();
                    }
                    if matches!(msg, WalletMsg::Resync { epoch, .. } if epoch == client.epoch) {
                        self.wallet_ready = true;
                    }
                    if plan.resync_requested {
                        self.wallet_sync_at = None;
                    }
                }
            }
        }
    }

    /// Runs on the menu clock too. Keep room for both replies to a stale
    /// request and never discard a transaction just because a packet is full.
    fn wallet_tick(&mut self, now: Instant) {
        let replies = self.arbitrate_wallet_paused();
        self.wallet_paused_outbox.extend(replies);
        let sync = self.wallet_sync_at.is_none_or(|t| now.saturating_duration_since(t) >= Duration::from_secs(2));
        if sync && self.wallet_paused_outbox.len() < WALLET_QUEUE {
            if let Some(host) = &self.wallet_host {
                self.wallet_paused_outbox.push_back(host.ledger.build_resync(ResyncReason::Reconnect));
            } else if let Some(client) = &self.wallet_client {
                // Initial alignment and repair after an outbox/receive overflow.
                if !self.wallet_ready || self.wallet_sync_at.is_none() {
                    self.wallet_paused_outbox.push_back(client.resync_request());
                }
            }
            self.wallet_sync_at = Some(now);
        }
        if let Some(client) = &mut self.wallet_client {
            if self.wallet_paused_outbox.is_empty() {
                self.wallet_paused_outbox.extend(client.poll_retransmits(now));
            }
        }
    }

    fn fill_wallet_packet(&self, packet: &mut Packet) {
        packet.wallet_msgs = self.wallet_paused_outbox.iter().take(WALLET_BATCH).copied().collect();
    }

    fn wallet_frame(&mut self, memory: &mut Memory, snap: &AlbwSnapshot, changes: &[crate::albw_world::WorldChange], now: Instant) {
        use crate::albw_world::WorldChange;
        if !snap.in_game || snap.scene_pending || !self.world.attached() {
            return;
        }
        let external = self.world.observed_external_delta();
        if let Some(host) = &mut self.wallet_host {
            host.record_local_cheat_delta(external);
        }
        if let Some(client) = &mut self.wallet_client {
            client.record_local_cheat_delta(external);
        }
        if !self.lives.standing() {
            return;
        }
        // Only associate an unambiguous disappearance on the same tick.
        // Combined gains and shops must not consume an unrelated drop ID.
        let mut origins = changes.iter().filter_map(|change| match change {
            WorldChange::Gone { origin } => self.world.drop_rupee_source(*origin),
            _ => None,
        });
        let source = origins.next().filter(|_| origins.next().is_none());
        for change in changes {
            let WorldChange::Wallet { delta } = *change else { continue };
            let source = if delta > 0 { source } else { None };
            let msg = if let Some(host) = &mut self.wallet_host {
                host.on_local_host_wallet_delta(delta, source)
            } else if let Some(client) = &mut self.wallet_client {
                client.record_gameplay_delta(delta, source, now)
            } else {
                None
            };
            if let Some(msg) = msg {
                if self.wallet_paused_outbox.len() < WALLET_QUEUE {
                    self.wallet_paused_outbox.push_back(msg);
                } else {
                    self.wallet_sync_at = None;
                }
            }
        }
        if !self.wallet_ready {
            return;
        }
        let correction = if let Some(host) = &mut self.wallet_host {
            host.plan_host_ram_reconcile(snap.rupees)
        } else if let Some(client) = &self.wallet_client {
            client.plan_resync_ram_correction(snap.rupees)
        } else {
            return;
        };
        self.world.reconcile_wallet(memory, correction);
    }

    fn set_wallet_authority(&mut self, binding: crate::albw_world::wallet::AuthorityBinding) {
        use crate::albw_world::wallet::{AuthorityBinding, WalletClient, WalletHost};
        let tag = self.ensure_sender_tag();
        let cur_balance = self.world.wallet().unwrap_or(0);
        self.wallet_binding = binding;
        self.wallet_ready = false;
        self.wallet_sync_at = None;
        self.wallet_paused_inbox.clear();
        self.wallet_paused_outbox.clear();
        match binding {
            AuthorityBinding::None => {
                self.wallet_host = None;
                self.wallet_client = None;
            }
            AuthorityBinding::Host { .. } => {
                match self.wallet_host.as_mut() {
                    Some(host) => host.set_binding(binding),
                    None => self.wallet_host = Some(WalletHost::new(binding, cur_balance, tag)),
                }
                self.wallet_client = None;
            }
            AuthorityBinding::Client { .. } => {
                self.wallet_host = None;
                match self.wallet_client.as_mut() {
                    Some(client) => client.set_binding(binding),
                    None => self.wallet_client = Some(WalletClient::new(binding, tag, cur_balance)),
                }
            }
        }
    }

    fn on_host_savestate_loaded(&mut self) -> Option<crate::albw_world::wallet::WalletMsg> {
        let msg = self.wallet_host.as_mut()?.on_host_savestate_loaded().ok()?;
        self.wallet_paused_outbox.push_back(msg.clone());
        Some(msg)
    }

    fn arbitrate_wallet_paused(&mut self) -> Vec<crate::albw_world::wallet::WalletMsg> {
        let Some(host) = self.wallet_host.as_mut() else {
            self.wallet_paused_inbox.clear();
            return Vec::new();
        };
        let mut out = Vec::new();
        while self.wallet_paused_outbox.len() + out.len() + 2 <= WALLET_QUEUE {
            let Some((from_mac, msg)) = self.wallet_paused_inbox.pop_front() else { break };
            if let Ok(replies) = host.handle_msg(from_mac, msg) {
                out.extend(replies);
            }
        }
        out
    }

    fn build_keepalive_packet(&mut self, program: u64) -> Option<Packet> {
        let sender_tag = self.ensure_sender_tag();
        let cursor = self.ack_cursor;
        let anim_acks = Self::collect_acks(&self.peers, cursor, |peer| peer.last_seen_event_id);
        let effect_acks = Self::collect_acks(&self.peers, cursor, |peer| peer.last_seen_effect_id);
        let sound_acks = Self::collect_acks(&self.peers, cursor, |peer| peer.last_seen_sound_id);
        let world_acks = Self::collect_acks(&self.peers, cursor, |peer| peer.last_seen_world_id);
        let mut pkt = match self.last_packet.clone() {
            Some(pkt) => pkt,
            None if self.any_pending_ack() || !self.wallet_paused_outbox.is_empty() => Packet {
                protocol: PROTOCOL,
                program,
                sequence: 0,
                frame: self.emulated_frame,
                sender_tag,
                colour: 0,
                pose: None,
                anim_events: Vec::new(),
                anim_acks: Vec::new(),
                effects: Vec::new(),
                effect_events: Vec::new(),
                effect_acks: Vec::new(),
                sound_events: Vec::new(),
                sound_acks: Vec::new(),
                world_events: Vec::new(),
                world_acks: Vec::new(),
                wallet_msgs: Vec::new(),
                resources: None,
                pushes: Vec::new(),
                life: self.lives.life.wire(),
                revive: self.lives.revive,
                painting: None,
                enemies: Vec::new(),
                tools: Vec::new(),
                projectiles: Vec::new(),
                push_blocks: Vec::new(),
                boss_arena: None,
            },
            None => return None,
        };
        self.sequence = self.sequence.wrapping_add(1);
        self.ack_cursor = self.ack_cursor.wrapping_add(8);
        pkt.protocol = PROTOCOL;
        pkt.program = program;
        pkt.sequence = self.sequence;
        pkt.frame = self.emulated_frame;
        pkt.sender_tag = sender_tag;
        pkt.anim_events.clear();
        pkt.anim_acks = anim_acks;
        pkt.effects.clear();
        pkt.effect_events.clear();
        pkt.effect_acks = effect_acks;
        pkt.sound_events.clear();
        pkt.sound_acks = sound_acks;
        self.fill_wallet_packet(&mut pkt);
        pkt.world_events.clear();
        pkt.world_acks = world_acks;
        pkt.pushes.clear();
        pkt.enemies.clear();
        pkt.tools.clear();
        pkt.projectiles.clear();
        pkt.push_blocks.clear();
        fit_coop_packet(&mut pkt).map(|_| pkt)
    }

    /// while the game waits on its menu, the others keep the player's Link
    /// where it stands, and are still heard from.
    #[allow(dead_code)]
    pub fn keepalive(&mut self, room: Option<&Connection>, program: u64, now: Instant) {
        let Some(room) = room.filter(|room| room.open()) else { return };
        let incoming = room.take_coop();
        self.keepalive_with_packets(Some(room), incoming, program, now);
    }

    pub fn keepalive_with_packets(&mut self, room: Option<&Connection>, incoming: Vec<(Mac, Vec<u8>)>, program: u64, now: Instant) {
        let Some(room) = room.filter(|room| room.open()) else { return };
        if let Some(prev) = self.snap_last_paused_at.replace(now) {
            self.shift_snap_timers(now.saturating_duration_since(prev));
        }
        for (from, bytes) in incoming {
            if let Some((packet, snap_frame)) = Packet::decode_with_snap(&bytes, program) {
                self.heard_with_snap(from, packet, snap_frame, now);
            }
        }
        self.evict_silent_peers(now);
        self.prune_acked();
        self.wallet_tick(now);
        let interval = if self.wallet_paused_outbox.is_empty() { SEND_KEEPALIVE } else { SEND_MIN_GAP_30HZ };
        if self.last_sent.is_none_or(|sent| now.duration_since(sent) >= interval) {
            if let Some(mut packet) = self.build_keepalive_packet(program) {
                self.last_sent = Some(now);
                packet.resources = self.progress.resources.outbound(now);
                if let Some(bytes) = fit_coop_packet(&mut packet) {
                    if room.send_coop(bytes) {
                        self.wallet_paused_outbox.drain(..packet.wallet_msgs.len());
                    }
                }
            }
        }
    }

    #[cfg(test)]
    fn heard(&mut self, from: Mac, packet: Packet, now: Instant) {
        self.heard_with_snap(from, packet, None, now);
    }

    fn heard_with_snap(&mut self, from: Mac, packet: Packet, snap_frame: Option<SnapFrame>, now: Instant) {
        let tag = self.ensure_sender_tag();
        let frame = self.emulated_frame;
        self.living_peer_grace.remove(&from);
        self.wallet_receive(from, &packet.wallet_msgs);
        if let Some(msg) = &packet.resources {
            self.progress.resource_message(from, packet.sender_tag, tag, msg);
            self.settle_shop();
        }
        let old_tag = self.peers.get(&from).and_then(|peer| peer.sender_tag);
        let pure_snap_ctrl = snap_frame.is_some()
            && packet.pose.is_none()
            && packet.anim_events.is_empty()
            && packet.effect_events.is_empty()
            && packet.sound_events.is_empty()
            && packet.world_events.is_empty()
            && packet.anim_acks.is_empty()
            && packet.effect_acks.is_empty()
            && packet.sound_acks.is_empty()
            && packet.world_acks.is_empty()
            && packet.pushes.is_empty()
            && packet.painting.is_none()
            && packet.effects.is_empty()
            && packet.enemies.is_empty()
            && packet.tools.is_empty()
            && packet.projectiles.is_empty()
            && packet.push_blocks.is_empty()
            && packet.boss_arena.is_none();
        let incoming_push = packet.pushes.iter().find(|(target, _)| *target == tag).map(|(_, step)| (frame, *step));
        let peer = self.peers.entry(from).or_insert_with(|| Peer::new(now));
        if pure_snap_ctrl && old_tag == Some(packet.sender_tag) {
            peer.heard = now;
            peer.colour = LinkColour::from_id(packet.colour).unwrap_or_default();
        } else {
            peer.push_packet(&packet, now);
            peer.push = incoming_push;
        }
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
        if let Some(old) = old_tag.filter(|&old| old != packet.sender_tag) {
            if !self.peers.values().any(|p| p.sender_tag == Some(old)) {
                self.prog_told.remove(&old);
                self.outgoing_snaps.remove(&old);
                self.prog_legacy_wait.remove(&old);
                self.snap_requests_pending.remove(&old);
                self.prog_high_water.remove(&old);
                self.last_applied_snap_epoch.remove(&old);
                self.deferred_progress.retain(|step| step.sender != old);
                self.deferred_progress_seen.retain(|&(sender, _)| sender != old);
            }
            if self.incoming_snaps.get(&from).is_some_and(|inc| inc.sender_tag == old && !inc.done) {
                self.incoming_snaps.remove(&from);
            }
            self.assembled_snaps.retain(|(m, t, _, _)| !(*m == from && *t == old));
        }
        if let Some(frame) = snap_frame {
            self.handle_snap_frame(from, packet.sender_tag, frame, now);
        }
        if pure_snap_ctrl {
            return;
        }
        self.ingest_world_events(from, &packet.world_events);
        let room = packet.pose.map(|p| (p.course, p.stage)).or_else(|| self.peers.get(&from).and_then(|p| p.world_room));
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
        self.progress.stop_resources(memory);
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
        self.ack_cursor = 0;
        self.told_full = false;
        self.world.forget();
        self.next_world_event_id = 0;
        self.pending_world_events.clear();
        self.wallet_ready = false;
        self.wallet_sync_at = None;
        self.wallet_binding = crate::albw_world::wallet::AuthorityBinding::None;
        self.wallet_host = None;
        self.wallet_client = None;
        self.wallet_paused_inbox.clear();
        self.wallet_paused_outbox.clear();
        self.progress.forget();
        self.deferred_progress.clear();
        self.deferred_progress_seen.clear();
        self.prog_told.clear();
        self.next_snap_epoch = 0;
        self.snap_capable.clear();
        self.outgoing_snaps.clear();
        self.incoming_snaps.clear();
        self.pending_snap_frames.clear();
        self.assembled_snaps.clear();
        self.snap_requests_pending.clear();
        self.prog_legacy_wait.clear();
        self.prog_high_water.clear();
        self.prog_high_water_tick = 0;
        self.last_applied_snap_epoch.clear();
        self.snap_last_paused_at = None;
        self.enemies.forget();
        self.items.forget();
        self.bump.forget();
        self.lives.forget();
        self.living_peer_grace.clear();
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
                self.acked_event_id = 0;
                self.acked_effect_id = 0;
                self.acked_sound_id = 0;
                self.acked_world_id = 0;
                self.paintings.clear();
                self.push = None;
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
        let packet = Packet { protocol: PROTOCOL, program: albw_native::TITLE_ID, sequence: 1, frame: 1, sender_tag: 1, colour: 0, pose: Some(sent), anim_events: Vec::new(), anim_acks: Vec::new(), effects: Vec::new(), effect_events: Vec::new(), effect_acks: Vec::new(), sound_events: Vec::new(), sound_acks: Vec::new(), world_events: Vec::new(), world_acks: Vec::new(), wallet_msgs: Vec::new(), resources: None, pushes: Vec::new(), life: 0, revive: 0, painting: None, enemies: Vec::new(), tools: Vec::new(), projectiles: Vec::new(), push_blocks: Vec::new(), boss_arena: None };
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
            wallet_msgs: Vec::new(),
            resources: None,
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
    fn second_body_heap_does_not_alias_held_models_or_sound_scratch() {
        let mut memory = Memory::new(false, 64 * 1024 * 1024);
        let mailbox = memory.phys.allocate(MemoryRegion::Base, 0x2000).unwrap();
        memory.map(0x007A_F000, mailbox.addr, 0x2000, Permission::RW, MemoryState::Private);
        let base = 0x1400_0000;
        assert!(write_u32(&mut memory, 0x007A_FF94, 0x1234));
        assert!(ensure_held_heap(&mut memory, base));
        let held = read_u32(&mut memory, COOP_HELD_HEAP_BLOCK).unwrap();
        assert!(ensure_second_body_heap(&mut memory, base));
        let body = read_u32(&mut memory, SECOND_BODY_BLOCK).unwrap();
        assert!(body >= held + HELD_HEAP_SIZE || held >= body + SECOND_BODY_SIZE);
        assert!(valid_coop_block(&mut memory, base, body, SECOND_BODY_SIZE, b"FRESCBDY"));
        assert!(write_u32(&mut memory, SECOND_BODY_HEAP, body + 0x100));
        assert!(ensure_second_body_heap(&mut memory, base));
        assert_eq!(read_u32(&mut memory, SECOND_BODY_HEAP), Some(body + 0x100));
        assert_eq!(read_u32(&mut memory, 0x007A_FF94), Some(0x1234));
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

        let pkt100 = Packet { protocol: PROTOCOL, program: albw_native::TITLE_ID, sequence: 1, frame: 100, sender_tag: 77, colour: LinkColour::Blue.id(), pose: Some(pose(0.0, 0)), anim_events: vec![AnimEvent { id: 1, frame: 100, layer: 0, index: 12, fade: 0, start_frame: 3.0, weight: 0.0 }], anim_acks: Vec::new(), effects: Vec::new(), effect_events: Vec::new(), effect_acks: Vec::new(), sound_events: Vec::new(), sound_acks: Vec::new(), world_events: Vec::new(), world_acks: Vec::new(), wallet_msgs: Vec::new(), resources: None, pushes: Vec::new(), life: 0, revive: 0, painting: None, enemies: Vec::new(), tools: Vec::new(), projectiles: Vec::new(), push_blocks: Vec::new(), boss_arena: None };
        peer.push_packet(&pkt100, start);
        let pkt106 = Packet { protocol: PROTOCOL, program: albw_native::TITLE_ID, sequence: 2, frame: 106, sender_tag: 77, colour: LinkColour::Blue.id(), pose: Some(p102), anim_events: vec![ev101, ev102, ev105], anim_acks: Vec::new(), effects: Vec::new(), effect_events: Vec::new(), effect_acks: Vec::new(), sound_events: Vec::new(), sound_acks: Vec::new(), world_events: Vec::new(), world_acks: Vec::new(), wallet_msgs: Vec::new(), resources: None, pushes: Vec::new(), life: 0, revive: 0, painting: None, enemies: Vec::new(), tools: Vec::new(), projectiles: Vec::new(), push_blocks: Vec::new(), boss_arena: None };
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
        let ack = Packet { protocol: PROTOCOL, program: albw_native::TITLE_ID, sequence: 1, frame: 50, sender_tag: 88, colour: 0, pose: None, anim_events: Vec::new(), anim_acks: vec![(77, 2)], effects: Vec::new(), effect_events: Vec::new(), effect_acks: Vec::new(), sound_events: Vec::new(), sound_acks: Vec::new(), world_events: Vec::new(), world_acks: Vec::new(), wallet_msgs: Vec::new(), resources: None, pushes: Vec::new(), life: 0, revive: 0, painting: None, enemies: Vec::new(), tools: Vec::new(), projectiles: Vec::new(), push_blocks: Vec::new(), boss_arena: None };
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
            wallet_msgs: Vec::new(),
            resources: None,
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
            wallet_msgs: Vec::new(),
            resources: None,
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
            wallet_msgs: Vec::new(),
            resources: None,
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
            wallet_msgs: Vec::new(),
            resources: None,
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
        let ack_pkt = Packet { protocol: PROTOCOL, program: albw_native::TITLE_ID, sequence: 1, frame: 10, sender_tag: 99, colour: 0, pose: None, anim_events: Vec::new(), anim_acks: Vec::new(), effects: Vec::new(), effect_events: Vec::new(), effect_acks: vec![(42, ev_burst.id)], sound_events: Vec::new(), sound_acks: Vec::new(), world_events: Vec::new(), world_acks: Vec::new(), wallet_msgs: Vec::new(), resources: None, pushes: Vec::new(), life: 0, revive: 0, painting: None, enemies: Vec::new(), tools: Vec::new(), projectiles: Vec::new(), push_blocks: Vec::new(), boss_arena: None };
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
            wallet_msgs: Vec::new(),
            resources: None,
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
            wallet_msgs: Vec::new(),
            resources: None,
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
            wallet_msgs: Vec::new(),
            resources: None,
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
            wallet_msgs: Vec::new(),
            resources: None,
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

    fn test_prog_event(sender: u32, id: u32, course: u8, index: u16) -> crate::albw_prog::ProgEvent {
        crate::albw_prog::ProgEvent {
            sender,
            id,
            change: crate::albw_prog::ProgChange::Flag { course, stage: 1, kind: 3, index, value: true },
        }
    }

    fn test_break_event(id: u32, index: u16) -> WorldEvent {
        let prop = crate::albw_world::PropId {
            family: crate::albw_world::Family::Grass,
            kind: 316,
            placement: 1,
            batch: [0, 0, 0],
            index,
            at: [index as i32, 0, 0],
        };
        WorldEvent { id, course: 0, stage: 1, change: crate::albw_world::WorldChange::Break { prop, how: 1, silent: false } }
    }

    #[test]
    fn progress_events_are_deferred_before_attach_and_drained_without_truncation() {
        let (mut memory, heap, _block, _game, _player) = setup_efx_test_world();
        let now = Instant::now();
        let peer_mac: Mac = [0x10, 0x20, 0x30, 0x00, 0x00, 0x02];
        let mut coop = Coop::default();
        assert!(!coop.progress.attached());

        let total = 1200u32;
        for chunk_start in (0..total).step_by(MAX_WORLD_EVENTS) {
            let chunk_end = (chunk_start + MAX_WORLD_EVENTS as u32).min(total);
            let mut pkt = pose_packet();
            pkt.sender_tag = 0xBEEF;
            pkt.world_events = ((chunk_start + 1)..=chunk_end)
                .map(|id| {
                    let i = id - 1;
                    let step = test_prog_event(0xBEEF, id, (i / 255) as u8, (i % 255) as u16);
                    WorldEvent { id, course: 0, stage: 1, change: crate::albw_world::WorldChange::Progress(step) }
                })
                .collect();
            coop.heard(peer_mac, pkt, now);
        }
        assert_eq!(coop.deferred_progress.len(), total as usize);
        assert_eq!(coop.peers.get(&peer_mac).unwrap().last_seen_world_id, total);

        let (prog_block, prog_reset) = ensure_prog_block(&mut memory, heap).unwrap();
        coop.progress.attach(&mut memory, prog_block, prog_reset);
        coop.flush_deferred_progress();
        assert_eq!(coop.progress.probe().queue_len, PROGRESS_QUEUE_FEED_LIMIT);
        assert_eq!(coop.deferred_progress.len(), total as usize - PROGRESS_QUEUE_FEED_LIMIT);

        let mut total_written = 0u32;
        for _ in 0..32 {
            coop.flush_deferred_progress();
            let _ = coop.progress.frame(&mut memory, 0xCAFE, true);
            let written = read_u32(&mut memory, prog_block + crate::albw_prog::PRG_CMD_WRITTEN as u32).unwrap();
            assert!(write_u32(&mut memory, prog_block + crate::albw_prog::PRG_CMD_DONE as u32, written));
            total_written = written;
            if coop.deferred_progress.is_empty() && coop.progress.probe().queue_len == 0 {
                break;
            }
        }
        assert_eq!(total_written, total);
        assert!(coop.deferred_progress.is_empty());
        assert!(coop.deferred_progress_seen.is_empty());
    }

    #[test]
    fn mixed_and_sender_bursts_never_evict_or_prematurely_ack_progress() {
        let now = Instant::now();
        let peer_mac: Mac = [0x02, 0x5A, 0x4B, 0, 0, 2];
        let mut coop = Coop::default();

        for id in 1..=600u32 {
            let mut pkt = pose_packet();
            pkt.sender_tag = 42;
            pkt.world_events = vec![test_break_event(id, (id % 64) as u16)];
            coop.heard(peer_mac, pkt, now);
        }
        let prog_step = test_prog_event(42, 1, 0, 7);
        let mut prog_pkt = pose_packet();
        prog_pkt.sender_tag = 42;
        prog_pkt.world_events = vec![WorldEvent { id: 601, course: 0, stage: 1, change: crate::albw_world::WorldChange::Progress(prog_step) }];
        coop.heard(peer_mac, prog_pkt, now);
        assert_eq!(coop.peers.get(&peer_mac).unwrap().world_inbox.len(), WORLD_INBOX_CAP);
        assert_eq!(coop.deferred_progress.len(), 1);
        assert_eq!(coop.deferred_progress[0], prog_step);
        assert_eq!(coop.peers.get(&peer_mac).unwrap().last_seen_world_id, 601);

        let mut priority_pkt = pose_packet();
        priority_pkt.sender_tag = 42;
        let base_id = 602u32;
        for batch in 0..((WORLD_INBOX_PRIORITY_CAP / MAX_WORLD_EVENTS) + 2) {
            priority_pkt.world_events = (0..MAX_WORLD_EVENTS as u32)
                .map(|j| WorldEvent { id: base_id + batch as u32 * MAX_WORLD_EVENTS as u32 + j, course: 0, stage: 1, change: crate::albw_world::WorldChange::Wallet { delta: 1 } })
                .collect();
            coop.heard(peer_mac, priority_pkt.clone(), now);
        }
        let peer = coop.peers.get(&peer_mac).unwrap();
        assert_eq!(peer.world_inbox.len(), WORLD_INBOX_PRIORITY_CAP);
        let expected_last = base_id + WORLD_INBOX_PRIORITY_CAP as u32 - 1;
        assert_eq!(peer.last_seen_world_id, expected_last, "must stop advancing ack watermark when priority inbox is full");

        let mut sender = Coop::default();
        sender.queue_world(0, 1, crate::albw_world::WorldChange::Progress(prog_step));
        for i in 0..2500u16 {
            sender.queue_world(0, 1, crate::albw_world::WorldChange::Break {
                prop: crate::albw_world::PropId { family: crate::albw_world::Family::Grass, kind: 316, placement: 1, batch: [0, 0, 0], index: i, at: [i as i32, 0, 0] },
                how: 1,
                silent: false,
            });
        }
        assert_eq!(sender.pending_world_events.len(), PENDING_WORLD_CAP);
        assert!(matches!(sender.pending_world_events.front().unwrap().change, crate::albw_world::WorldChange::Progress(ev) if ev == prog_step));
    }

    #[test]
    fn keepalive_refreshes_acks_without_reemitting_stale_events_and_passes_dedup() {
        let server = zakuro_core::room::Server::start(0, "keepalive", "", 4).unwrap();
        let addr = format!("127.0.0.1:{}", server.port());
        let conn_a = Connection::join(&addr, "a", "").unwrap();
        let conn_b = Connection::join(&addr, "b", "").unwrap();
        let now = Instant::now();

        let mut coop_a = Coop::default();
        coop_a.sender_tag = 111;
        coop_a.emulated_frame = 50;
        let mut stale = pose_packet();
        stale.sender_tag = 111;
        stale.frame = 50;
        stale.anim_events.push(AnimEvent { id: 1, frame: 50, layer: 0, index: 12, fade: 0, start_frame: 0.0, weight: 0.0 });
        stale.effect_events.push(EffectEvent { id: 1, frame: 50, sid: 1, bank: "PlayerObject".to_owned(), name: "Sword".to_owned(), selectors: [u32::MAX; 3], matrix: [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0], once: true });
        stale.sound_events.push(SoundEvent { id: 1, frame: 50, pos: [0.0; 3], name: "SE_HAMMER_HIT".to_owned() });
        stale.world_events.push(test_break_event(9, 1));
        stale.pushes.push((222, [0.01, 0.0]));
        coop_a.last_packet = Some(stale.clone());
        let mut peer_b = Peer::new(now);
        peer_b.sender_tag = Some(222);
        peer_b.last_seen_world_id = 5;
        coop_a.peers.insert(conn_b.mac(), peer_b);
        coop_a.keepalive(Some(&conn_a), albw_native::TITLE_ID, now);

        let wait_one = |conn: &Connection| {
            for _ in 0..200 {
                let msgs = conn.take_coop();
                if !msgs.is_empty() {
                    return msgs;
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            Vec::new()
        };
        let got = wait_one(&conn_b);
        assert_eq!(got.len(), 1);
        let decoded = Packet::decode(&got[0].1, albw_native::TITLE_ID).unwrap();
        assert_eq!(decoded.frame, 50);
        assert!(decoded.pose.is_some());
        assert!(decoded.anim_events.is_empty());
        assert!(decoded.effects.is_empty());
        assert!(decoded.effect_events.is_empty());
        assert!(decoded.sound_events.is_empty());
        assert!(decoded.world_events.is_empty());
        assert!(decoded.pushes.is_empty());
        assert!(decoded.enemies.is_empty());
        assert!(decoded.tools.is_empty());
        assert!(decoded.projectiles.is_empty());
        assert!(decoded.push_blocks.is_empty());
        assert_eq!(decoded.world_acks, vec![(222, 5)]);

        let mut coop_b = Coop::default();
        coop_b.sender_tag = 222;
        coop_b.pending_world_events.push_back(test_break_event(5, 1));
        coop_b.pending_world_events.push_back(test_break_event(6, 2));
        let earlier = pose_packet();
        let mut base_a = earlier;
        base_a.sender_tag = 111;
        base_a.frame = 50;
        coop_b.heard(conn_a.mac(), base_a, now);
        let later = now + Duration::from_millis(100);
        coop_b.heard(conn_a.mac(), decoded, later);
        coop_b.prune_acked();
        assert_eq!(coop_b.peers.get(&conn_a.mac()).unwrap().heard, later);
        assert_eq!(coop_b.pending_world_events.len(), 1);
        assert_eq!(coop_b.pending_world_events[0].id, 6);

        let mut ack_only = Coop::default();
        ack_only.sender_tag = 333;
        let mut p = Peer::new(now);
        p.sender_tag = Some(222);
        p.last_seen_world_id = 9;
        ack_only.peers.insert(conn_b.mac(), p);
        let minimal = ack_only.build_keepalive_packet(albw_native::TITLE_ID).unwrap();
        assert!(minimal.pose.is_none());
        assert_eq!(minimal.world_acks, vec![(222, 9)]);
    }

    #[test]
    fn ack_round_robin_covers_sixteen_peers_without_starvation() {
        let now = Instant::now();
        let mut coop = Coop::default();
        for i in 1..=16u8 {
            let mac: Mac = [0x02, 0x5A, 0x4B, 0, 0, i];
            let mut peer = Peer::new(now);
            peer.sender_tag = Some(1000 + i as u32);
            peer.last_seen_world_id = i as u32;
            coop.peers.insert(mac, peer);
        }
        let first = Coop::collect_acks(&coop.peers, 0, |p| p.last_seen_world_id);
        let second = Coop::collect_acks(&coop.peers, 8, |p| p.last_seen_world_id);
        assert_eq!(first.len(), 8);
        assert_eq!(second.len(), 8);
        let mut covered: HashSet<u32> = first.into_iter().chain(second).map(|(tag, _)| tag).collect();
        for i in 1..=16u32 {
            assert!(covered.remove(&(1000 + i)));
        }
        assert!(covered.is_empty());
    }

    #[test]
    fn silent_eviction_clears_prog_told_but_keeps_wallet_authority() {
        let t0 = Instant::now();
        let mac: Mac = [0x02, 0x5A, 0x4B, 0, 0, 2];
        let mut coop = Coop::default();
        let mut peer = Peer::new(t0);
        peer.sender_tag = Some(555);
        coop.peers.insert(mac, peer);
        coop.prog_told.insert(555);
        coop.set_wallet_authority(AuthorityBinding::Host { self_mac: [1; 6] });

        coop.evict_silent_peers(t0 + SILENT);
        assert!(coop.peers.is_empty());
        assert!(!coop.prog_told.contains(&555), "returning peer must receive progress catch-up");
        assert!(coop.wallet_host.is_some(), "transient stall must not clobber mid-session wallet deltas");
    }

    #[test]
    fn sender_tag_change_resets_peer_state_and_keeps_new_push() {
        let t0 = Instant::now();
        let mac: Mac = [0x02, 0x5A, 0x4B, 0, 0, 2];
        let mut coop = Coop::default();
        coop.sender_tag = 999;
        coop.prog_told.insert(101);
        coop.set_wallet_authority(AuthorityBinding::Client { self_mac: [3; 6], host_mac: mac });
        assert!(coop.defer_progress(test_prog_event(101, 1, 0, 3)));
        assert!(coop.defer_progress(test_prog_event(202, 1, 0, 4)));

        let mut old_pkt = pose_packet();
        old_pkt.sender_tag = 101;
        old_pkt.frame = 10;
        old_pkt.world_acks.push((999, 7));
        old_pkt.world_events.push(test_break_event(4, 1));
        coop.heard(mac, old_pkt, t0);
        assert_eq!(coop.peers.get(&mac).unwrap().acked_world_id, 7);
        assert_eq!(coop.peers.get(&mac).unwrap().world_inbox.len(), 1);

        let mut new_pkt = pose_packet();
        new_pkt.sender_tag = 303;
        new_pkt.frame = 2;
        new_pkt.pushes.push((999, [0.01, 0.0]));
        coop.heard(mac, new_pkt, t0 + Duration::from_millis(16));

        let peer = coop.peers.get(&mac).unwrap();
        assert_eq!(peer.sender_tag, Some(303));
        assert_eq!(peer.acked_world_id, 0);
        assert_eq!(peer.last_seen_world_id, 0);
        assert!(peer.world_inbox.is_empty());
        assert!(peer.paintings.is_empty());
        assert_eq!(peer.push.map(|(_, step)| step), Some([0.01, 0.0]));
        assert!(!coop.prog_told.contains(&101));
        assert_eq!(coop.wallet_binding.host_mac(), Some(mac));
        assert_eq!(coop.deferred_progress.len(), 1);
        assert_eq!(coop.deferred_progress[0].sender, 202);
    }

    #[test]
    fn reset_and_stop_clear_coop_queues_and_rotate_sender_tag() {
        let mut memory = Memory::new(false, 64 * 1024 * 1024);
        let block = memory.phys.allocate(MemoryRegion::Base, 0x2000).unwrap();
        memory.map(0x007A_F000, block.addr, 0x2000, Permission::RW, MemoryState::Private);
        assert!(write_u32(&mut memory, COOP_BASE, COOP_MAGIC));

        let mut coop = Coop::default();
        let old_tag = coop.ensure_sender_tag();
        coop.last_packet = Some(pose_packet());
        coop.ack_cursor = 8;
        coop.pending_world_events.push_back(test_break_event(1, 0));
        coop.prog_told.insert(77);
        coop.set_wallet_authority(AuthorityBinding::Host { self_mac: [1; 6] });
        assert!(coop.defer_progress(test_prog_event(77, 1, 0, 1)));

        coop.stop(&mut memory);
        assert!(coop.last_packet.is_none());
        assert_eq!(coop.ack_cursor, 0);
        assert!(coop.pending_world_events.is_empty());
        assert!(coop.prog_told.is_empty());
        assert_eq!(coop.wallet_binding, AuthorityBinding::None);
        assert!(coop.deferred_progress.is_empty());
        assert!(coop.deferred_progress_seen.is_empty());
        assert_ne!(coop.ensure_sender_tag(), old_tag);
        assert_eq!(read_u32(&mut memory, COOP_LOCAL_COLOUR), Some(u32::MAX));
    }

    #[test]
    fn ravio_suppress_reclaim_mailbox_tracks_solo_coop_revive_and_team_wipe() {
        let (mut memory, heap, _block, _game, player) = setup_efx_test_world();
        assert!(write_f32(&mut memory, player + crate::albw_native::OFF_ACTOR_POS_X, 20.0));
        assert!(write_f32(&mut memory, player + crate::albw_native::OFF_ACTOR_POS_Z, 50.0));
        assert!(write_u32(&mut memory, crate::albw_native::SCRATCH_HOOK_VERSION, HOOK_LIFE));
        let (world_block, world_reset) = ensure_world_block(&mut memory, heap).unwrap();
        let (prog_block, prog_reset) = ensure_prog_block(&mut memory, heap).unwrap();
        let now = Instant::now();
        let mac_b: Mac = [0x02, 0x5A, 0x4B, 0, 0, 2];
        let mac_c: Mac = [0x02, 0x5A, 0x4B, 0, 0, 3];
        let snap = AlbwSnapshot::read(&mut memory);
        let mut coop = Coop::default();
        coop.world.attach(&mut memory, world_block, world_reset);
        coop.progress.attach(&mut memory, prog_block, prog_reset);

        let prg_suppress_reclaim = 0x00B8u32;
        let check = |coop: &mut Coop, mem: &mut Memory, at: Instant, expected: bool| {
            coop.life_frame(mem, &snap, at);
            assert_eq!(coop.progress.suppress_reclaim(), expected);
            assert_eq!(read_u32(mem, prog_block + prg_suppress_reclaim), Some(u32::from(expected)));
        };

        check(&mut coop, &mut memory, now, false);

        coop.lives.life = Life::Fallen;
        check(&mut coop, &mut memory, now, false);

        let mut peer_b = Peer::new(now);
        peer_b.sender_tag = Some(200);
        peer_b.life = Life::Alive;
        peer_b.push(1, Some(pose(20.0, 0)), now);
        coop.peers.insert(mac_b, peer_b);
        check(&mut coop, &mut memory, now, true);

        coop.lives.life = Life::Spectating;
        coop.peers.get_mut(&mac_b).unwrap().revive = 1;
        check(&mut coop, &mut memory, now, true);
        assert_eq!(coop.lives.life, Life::Alive);

        coop.lives.life = Life::Spectating;
        coop.peers.get_mut(&mac_b).unwrap().life = Life::Fallen;
        check(&mut coop, &mut memory, now, false);
        assert_eq!(coop.lives.life, Life::Spectating);

        let mut peer_c = Peer::new(now);
        peer_c.sender_tag = Some(300);
        peer_c.life = Life::Alive;
        coop.peers.insert(mac_c, peer_c);
        check(&mut coop, &mut memory, now, true);

        coop.peers.get_mut(&mac_c).unwrap().life = Life::Fallen;
        check(&mut coop, &mut memory, now, false);

        coop.peers.get_mut(&mac_b).unwrap().life = Life::Alive;
        coop.peers.get_mut(&mac_b).unwrap().samples.clear();
        check(&mut coop, &mut memory, now, true);

        let dropped_at = now + SILENT;
        coop.evict_silent_peers(dropped_at);
        check(&mut coop, &mut memory, dropped_at, true);
        assert_eq!(coop.lives.life, Life::Alive);

        check(&mut coop, &mut memory, dropped_at + LIVING_PEER_DROP_GRACE, false);
        assert_eq!(coop.lives.life, Life::Alive);
    }

    #[test]
    fn oversized_packet_sheds_cosmetics_before_world_events_and_fits_room_envelope() {
        #[derive(Serialize)]
        #[allow(dead_code)]
        enum FromRoomMirror {
            Welcome { mac: Mac, name: String },
            Refused(String),
            Members(Vec<u8>),
            Packet { from: Mac, body: Vec<u8> },
            Coop { from: Mac, body: Vec<u8> },
        }

        let prog_step = test_prog_event(42, 7, 0, 9);
        let base_enemy = crate::albw_enemy::EnemyPose {
            key: crate::albw_enemy::EnemyKey::Static { kind: 10, placement: 1, spawn: [0, 0, 0] },
            owner_epoch: 1,
            pos: [1.0, 2.0, 3.0],
            yaw: 0,
            anim: 0xFFFF,
            flags: 0,
        };
        let huge_painting = crate::albw_wall::WallState {
            variant: 0,
            scale: [1.0, 1.0, 1.0],
            matrix: [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0],
            meshes: vec![true; 64],
            phases: [None, None, None],
            surface: Some(crate::albw_wall::Surface {
                triangles: 90,
                positions: vec![1.25f32; 9_000],
                vectors: vec![0.5f32; 9_000],
                uv: vec![0.25f32; 6_000],
                matrix: [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0],
                projection: [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0],
                uv_transform: None,
            }),
        };
        let base_pkt = Packet {
            protocol: PROTOCOL,
            program: albw_native::TITLE_ID,
            sequence: 10,
            frame: 100,
            sender_tag: 42,
            colour: 0,
            pose: Some(pose(5.0, 0)),
            anim_events: vec![AnimEvent { id: 1, frame: 100, layer: 0, index: 1, fade: 0, start_frame: 0.0, weight: 1.0 }],
            anim_acks: vec![(99, 5)],
            effects: vec![EffectState {
                sid: 1,
                bank: "ObjBombS".to_owned(),
                name: "Bomb".to_owned(),
                selectors: [0, u32::MAX, 0],
                matrix: [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0],
            }],
            effect_events: vec![EffectEvent {
                id: 1,
                frame: 100,
                sid: 1,
                bank: "ObjBombS".to_owned(),
                name: "Bomb".to_owned(),
                selectors: [0, u32::MAX, 0],
                matrix: [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0],
                once: true,
            }],
            effect_acks: vec![(99, 6)],
            sound_events: vec![SoundEvent { id: 1, frame: 100, pos: [0.0; 3], name: "SE_PL_SWD".to_owned() }],
            sound_acks: vec![(99, 7)],
            world_events: vec![
                test_break_event(1, 0),
                WorldEvent { id: 2, course: 0, stage: 1, change: crate::albw_world::WorldChange::Progress(prog_step) },
            ],
            world_acks: vec![(99, 8)],
            wallet_msgs: vec![WalletMsg::Resync { epoch: 1, seq: 1, balance: 123, reason: ResyncReason::Initial }],
            resources: None,
            pushes: vec![(99, [crate::albw_bump::PUSH_MOST, 0.0])],
            life: Life::Alive.wire(),
            revive: 0,
            painting: Some(huge_painting),
            enemies: vec![base_enemy.clone()],
            tools: vec![crate::albw_item::HeldTool {
                slot: 1,
                mesh_mask: 1,
                matrix: [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0],
                scale: [1.0; 3],
            }],
            projectiles: vec![crate::albw_item::ProjectilePose {
                serial: 1,
                kind: crate::albw_item::KIND_BOMB_S,
                variant: 0,
                mesh_mask: 1,
                lean: 0.0,
                matrix: [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0],
                scale: [1.0; 3],
                blink: None,
                flame: None,
                chain: Vec::new(),
            }],
            push_blocks: vec![crate::albw_world::PushBlockPose {
                actor: crate::albw_world::ActorId { kind: 11, placement: 1, at: [0, 0, 0] },
                pos: [1.0, 0.0, 2.0],
                yaw: 0,
                moving: false,
            }],
            boss_arena: None,
        };

        assert!(base_pkt.encode().len() > zakuro_core::room::LARGEST);
        let mut cosmetic_shed = base_pkt.clone();
        let bytes = fit_coop_packet(&mut cosmetic_shed).expect("fits after dropping painting");
        assert!(bytes.len() <= MAX_COOP_BODY);
        let wrapped = postcard::to_allocvec(&FromRoomMirror::Coop { from: [0x02, 0x5A, 0x4B, 0, 0, 1], body: bytes.clone() }).unwrap();
        assert!(wrapped.len() <= zakuro_core::room::LARGEST);
        let decoded = Packet::decode(&bytes, albw_native::TITLE_ID).expect("decodes");
        assert!(decoded.painting.is_none());
        assert_eq!(decoded.world_events.len(), 2);
        assert!(matches!(decoded.world_events[1].change, crate::albw_world::WorldChange::Progress(ev) if ev == prog_step));
        assert_eq!(decoded.enemies.len(), 1);

        let mut coop = Coop::default();
        coop.last_packet = Some(base_pkt.clone());
        let mut peer = Peer::new(Instant::now());
        peer.sender_tag = Some(99);
        peer.last_seen_world_id = 42;
        coop.peers.insert([0x02, 0x5A, 0x4B, 0, 0, 9], peer);
        let keepalive_pkt = coop.build_keepalive_packet(albw_native::TITLE_ID).expect("keepalive fits");
        assert!(keepalive_pkt.painting.is_none());
        assert!(keepalive_pkt.encode().len() <= MAX_COOP_BODY);
        assert_eq!(keepalive_pkt.world_acks, vec![(99, 42)]);

        let make_big_world = |id: u32, hit_count: usize| WorldEvent {
            id,
            course: 0,
            stage: 1,
            change: crate::albw_world::WorldChange::Enemy(crate::albw_enemy::EnemyEvent::Snapshot {
                key: crate::albw_enemy::EnemyKey::Static { kind: 10, placement: id as i16, spawn: [0, 0, 0] },
                base_hp: 100,
                hits: (0..hit_count as u32).map(|i| (1, i + 1, 1)).collect(),
                floor_damage: 0,
                dead: false,
                is_boss: false,
            }),
        };
        let mut coop_q = Coop::default();
        let mut batch_pkt = base_pkt.clone();
        batch_pkt.painting = None;
        batch_pkt.world_events = (1..=14u32).map(|id| make_big_world(id, 1800)).collect();
        batch_pkt.world_events.push(WorldEvent { id: 15, course: 0, stage: 1, change: crate::albw_world::WorldChange::Progress(prog_step) });
        coop_q.pending_world_events = batch_pkt.world_events.iter().cloned().collect();
        assert!(batch_pkt.encode().len() > zakuro_core::room::LARGEST);
        let trimmed = fit_coop_packet(&mut batch_pkt).expect("trimmed batch fits");
        assert!(trimmed.len() <= MAX_COOP_BODY);
        assert!(batch_pkt.tools.is_empty() && batch_pkt.projectiles.is_empty() && batch_pkt.effects.is_empty());
        assert!(!batch_pkt.world_events.is_empty() && batch_pkt.world_events.len() < 15);
        assert_eq!(batch_pkt.world_events[0].id, 1);
        assert_eq!(coop_q.pending_world_events.len(), 15);
        assert!(matches!(coop_q.pending_world_events.back().unwrap().change, crate::albw_world::WorldChange::Progress(ev) if ev == prog_step));

        let mut single_huge = base_pkt;
        single_huge.painting = None;
        single_huge.world_events = vec![make_big_world(1, 25_000)];
        let skipped = fit_coop_packet(&mut single_huge).expect("skips single huge world event safely");
        assert!(skipped.len() <= MAX_COOP_BODY);
        assert!(single_huge.world_events.is_empty());
    }

    #[test]
    fn ravio_micro_disconnect_grace_protects_rentals_without_hiding_real_wipes() {
        let (mut memory, heap, _block, _game, player) = setup_efx_test_world();
        assert!(write_f32(&mut memory, player + crate::albw_native::OFF_ACTOR_POS_X, 20.0));
        assert!(write_f32(&mut memory, player + crate::albw_native::OFF_ACTOR_POS_Z, 50.0));
        assert!(write_u32(&mut memory, crate::albw_native::SCRATCH_HOOK_VERSION, HOOK_LIFE));
        let (world_block, world_reset) = ensure_world_block(&mut memory, heap).unwrap();
        let (prog_block, prog_reset) = ensure_prog_block(&mut memory, heap).unwrap();
        let t0 = Instant::now();
        let mac_b: Mac = [0x02, 0x5A, 0x4B, 0, 0, 2];
        let mac_c: Mac = [0x02, 0x5A, 0x4B, 0, 0, 3];
        let snap = AlbwSnapshot::read(&mut memory);
        let mk_pkt = |tag: u32, life: u8| Packet {
            protocol: PROTOCOL,
            program: albw_native::TITLE_ID,
            sequence: 1,
            frame: 10,
            sender_tag: tag,
            colour: 0,
            pose: Some(pose(20.0, 0)),
            anim_events: Vec::new(),
            anim_acks: Vec::new(),
            effects: Vec::new(),
            effect_events: Vec::new(),
            effect_acks: Vec::new(),
            sound_events: Vec::new(),
            sound_acks: Vec::new(),
            world_events: Vec::new(),
            world_acks: Vec::new(),
            wallet_msgs: Vec::new(),
            resources: None,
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
        let prg_suppress_reclaim = 0x00B8u32;
        let check = |coop: &mut Coop, mem: &mut Memory, at: Instant, expected: bool| {
            coop.life_frame(mem, &snap, at);
            assert_eq!(coop.progress.suppress_reclaim(), expected);
            assert_eq!(read_u32(mem, prog_block + prg_suppress_reclaim), Some(u32::from(expected)));
        };

        let mut coop = Coop::default();
        coop.world.attach(&mut memory, world_block, world_reset);
        coop.progress.attach(&mut memory, prog_block, prog_reset);

        coop.lives.life = Life::Fallen;
        check(&mut coop, &mut memory, t0, false);

        coop.heard(mac_b, mk_pkt(200, Life::Alive.wire()), t0);
        check(&mut coop, &mut memory, t0, true);

        let drop1 = t0 + SILENT;
        coop.evict_silent_peers(drop1);
        assert!(coop.peers.is_empty());
        check(&mut coop, &mut memory, drop1, true);
        check(&mut coop, &mut memory, drop1 + Duration::from_secs(20), true);

        let back_alive = drop1 + Duration::from_secs(5);
        coop.heard(mac_b, mk_pkt(200, Life::Alive.wire()), back_alive);
        assert!(coop.living_peer_grace.is_empty());
        check(&mut coop, &mut memory, back_alive, true);

        let drop2 = back_alive + SILENT;
        coop.evict_silent_peers(drop2);
        check(&mut coop, &mut memory, drop2, true);
        let back_fallen = drop2 + Duration::from_secs(2);
        coop.heard(mac_b, mk_pkt(201, Life::Fallen.wire()), back_fallen);
        assert!(coop.living_peer_grace.is_empty());
        check(&mut coop, &mut memory, back_fallen, false);

        coop.evict_silent_peers(back_fallen + SILENT);
        assert!(coop.living_peer_grace.is_empty());
        check(&mut coop, &mut memory, back_fallen + SILENT, false);

        let t1 = back_fallen + SILENT + Duration::from_secs(1);
        coop.lives.life = Life::Spectating;
        coop.heard(mac_b, mk_pkt(202, Life::Alive.wire()), t1);
        check(&mut coop, &mut memory, t1, true);
        let drop_spec = t1 + SILENT;
        coop.evict_silent_peers(drop_spec);
        check(&mut coop, &mut memory, drop_spec, true);
        check(&mut coop, &mut memory, drop_spec + LIVING_PEER_DROP_GRACE, false);

        let t2 = drop_spec + LIVING_PEER_DROP_GRACE + Duration::from_secs(1);
        coop.lives.life = Life::Fallen;
        coop.heard(mac_b, mk_pkt(203, Life::Fallen.wire()), t2);
        coop.heard(mac_c, mk_pkt(300, Life::Alive.wire()), t2);
        check(&mut coop, &mut memory, t2, true);
        coop.peers.get_mut(&mac_b).unwrap().heard = t2 + SILENT;
        let drop_c = t2 + SILENT;
        coop.evict_silent_peers(drop_c);
        assert!(coop.peers.contains_key(&mac_b) && !coop.peers.contains_key(&mac_c));
        check(&mut coop, &mut memory, drop_c, true);
        coop.heard(mac_c, mk_pkt(300, Life::Fallen.wire()), drop_c + Duration::from_secs(1));
        check(&mut coop, &mut memory, drop_c + Duration::from_secs(1), false);

        let t3 = drop_c + Duration::from_secs(2);
        coop.heard(mac_c, mk_pkt(301, Life::Alive.wire()), t3);
        coop.evict_silent_peers(t3 + SILENT);
        assert!(!coop.living_peer_grace.is_empty());
        coop.stop(&mut memory);
        assert!(coop.living_peer_grace.is_empty());
        coop.progress.attach(&mut memory, prog_block, prog_reset);
        coop.lives.life = Life::Fallen;
        check(&mut coop, &mut memory, t3 + SILENT, false);
    }

    fn setup_prog_coop_node(tag: u32, x: f32, z: f32, hp: u8, stamina: f32) -> (Coop, Memory, u32, u32, u32, AlbwSnapshot) {
        let (mut memory, heap, _block, _game, player) = setup_efx_test_world();
        assert!(write_f32(&mut memory, player + crate::albw_native::OFF_ACTOR_POS_X, x));
        assert!(write_f32(&mut memory, player + crate::albw_native::OFF_ACTOR_POS_Z, z));
        assert!(crate::albw_native::write_u8(&mut memory, player + 0x598, hp));
        assert!(crate::albw_native::write_u8(&mut memory, player + 0x599, 12));
        assert!(write_f32(&mut memory, player + 0x5F8, stamina));
        assert!(write_u32(&mut memory, crate::albw_native::SCRATCH_HOOK_VERSION, crate::albw_prog::HOOK_PROG));
        let (world_block, world_reset) = ensure_world_block(&mut memory, heap).unwrap();
        let (prog_block, prog_reset) = ensure_prog_block(&mut memory, heap).unwrap();
        let snap = AlbwSnapshot::read(&mut memory);
        let mut coop = Coop::default();
        coop.sender_tag = tag;
        coop.world.attach(&mut memory, world_block, world_reset);
        coop.progress.attach(&mut memory, prog_block, prog_reset);
        (coop, memory, heap, prog_block, player, snap)
    }

    fn make_snap_test_pkt(tag: u32, frame: u32, world_events: Vec<WorldEvent>) -> Packet {
        Packet {
            protocol: PROTOCOL,
            program: albw_native::TITLE_ID,
            sequence: frame,
            frame,
            sender_tag: tag,
            colour: 0,
            pose: Some(pose(5.0, 0)),
            anim_events: Vec::new(),
            anim_acks: Vec::new(),
            effects: Vec::new(),
            effect_events: Vec::new(),
            effect_acks: Vec::new(),
            sound_events: Vec::new(),
            sound_acks: Vec::new(),
            world_events,
            world_acks: Vec::new(),
            wallet_msgs: Vec::new(),
            resources: None,
            pushes: Vec::new(),
            life: Life::Alive.wire(),
            revive: 0,
            painting: None,
            enemies: Vec::new(),
            tools: Vec::new(),
            projectiles: Vec::new(),
            push_blocks: Vec::new(),
            boss_arena: None,
        }
    }

    fn pump_sn1_pair(
        a: &mut Coop,
        a_mac: Mac,
        b: &mut Coop,
        b_mac: Mac,
        now: Instant,
    ) -> usize {
        let mut moved = 0usize;
        if let Some(sf) = a.next_outgoing_snap_frame(now) {
            let pkt = a.build_snap_control_packet(albw_native::TITLE_ID);
            let bytes = pkt.encode_with_snap(Some(&sf));
            let (dec_pkt, dec_sf) = Packet::decode_with_snap(&bytes, albw_native::TITLE_ID).expect("decodes a->b");
            b.heard_with_snap(a_mac, dec_pkt, dec_sf, now);
            moved += 1;
        }
        if let Some(sf) = b.next_outgoing_snap_frame(now) {
            let pkt = b.build_snap_control_packet(albw_native::TITLE_ID);
            let bytes = pkt.encode_with_snap(Some(&sf));
            let (dec_pkt, dec_sf) = Packet::decode_with_snap(&bytes, albw_native::TITLE_ID).expect("decodes b->a");
            a.heard_with_snap(b_mac, dec_pkt, dec_sf, now);
            moved += 1;
        }
        moved
    }

    fn decode_prog_snap(coop: &Coop) -> crate::albw_prog::ProgSnapshot {
        let bytes = coop.progress.build_snapshot(1).expect("snapshot builds");
        crate::albw_prog::ProgSnapshot::decode_checked(&bytes).expect("snapshot decodes")
    }

    #[test]
    fn a_and_b_progress_b_leaves_then_c_joins_a_receives_b_progress() {
        use crate::albw_prog::{BottleAction, ProgChange, ProgEvent};

        let mac_a: Mac = [0x02, 0x5A, 0x4B, 0, 0, 1];
        let mac_b: Mac = [0x02, 0x5A, 0x4B, 0, 0, 2];
        let mac_c: Mac = [0x02, 0x5A, 0x4B, 0, 0, 3];
        let t0 = Instant::now();

        let (mut a, mut a_mem, a_heap, _, _, a_snap) = setup_prog_coop_node(101, 10.0, 20.0, 12, 100.0);
        let (mut b, mut b_mem, b_heap, _, _, b_snap) = setup_prog_coop_node(202, 15.0, 25.0, 12, 100.0);
        let (mut c, mut c_mem, c_heap, _, c_player, c_snap) = setup_prog_coop_node(303, 99.0, 77.0, 9, 42.5);

        a.progress.apply(&ProgEvent { sender: 101, id: 1, change: ProgChange::Flag { course: 0, stage: 1, kind: 3, index: 0, value: true } }, true);
        a.progress.apply(&ProgEvent { sender: 101, id: 2, change: ProgChange::Slot { slot: 0, level: 2, stamina_scroll: false } }, true);
        a.progress.apply(&ProgEvent { sender: 101, id: 3, change: ProgChange::Heart { container: true, source: None } }, true);

        let b_events = vec![
            ProgEvent { sender: 202, id: 1, change: ProgChange::Flag { course: 2, stage: 3, kind: 3, index: 12, value: true } },
            ProgEvent { sender: 202, id: 2, change: ProgChange::Slot { slot: 3, level: 1, stamina_scroll: false } },
            ProgEvent { sender: 202, id: 3, change: ProgChange::MaiamaiAdd { source: None } },
            ProgEvent { sender: 202, id: 4, change: ProgChange::Bottle { action: BottleAction::Empty, source: None } },
            ProgEvent { sender: 202, id: 5, change: ProgChange::Heart { container: false, source: None } },
        ];
        let world_evs: Vec<WorldEvent> = b_events
            .iter()
            .enumerate()
            .map(|(i, &ev)| WorldEvent { id: (i + 1) as u32, course: 2, stage: 3, change: crate::albw_world::WorldChange::Progress(ev) })
            .collect();
        let pkt_b = make_snap_test_pkt(202, 1, world_evs);
        let bytes_b = pkt_b.encode_with_snap(None);
        let (dec_b, _) = Packet::decode_with_snap(&bytes_b, albw_native::TITLE_ID).unwrap();
        a.heard_with_snap(mac_b, dec_b, None, t0);
        b.heard_with_snap(mac_a, make_snap_test_pkt(101, 1, Vec::new()), None, t0);
        a.progress_frame(&mut a_mem, &a_snap, a_heap, 101, t0);
        b.progress_frame(&mut b_mem, &b_snap, b_heap, 202, t0);

        a.evict_silent_peers(t0 + SILENT);
        assert!(a.peers.is_empty());

        let t1 = t0 + SILENT + Duration::from_secs(1);
        a.heard_with_snap(mac_c, make_snap_test_pkt(303, 1, Vec::new()), None, t1);
        c.heard_with_snap(mac_a, make_snap_test_pkt(101, 2, Vec::new()), None, t1);
        a.progress_frame(&mut a_mem, &a_snap, a_heap, 101, t1);
        for step in 0..8 {
            let at = t1 + Duration::from_millis(step * 20);
            if pump_sn1_pair(&mut a, mac_a, &mut c, mac_c, at) == 0 {
                break;
            }
        }
        c.progress_frame(&mut c_mem, &c_snap, c_heap, 303, t1 + Duration::from_millis(200));

        let c_state = decode_prog_snap(&c);
        assert!(c_state.course_flags.contains(&(0, 0)));
        assert!(c_state.course_flags.contains(&(2, 12)));
        assert_eq!(c_state.slots.get(&0).copied(), Some(2));
        assert_eq!(c_state.slots.get(&3).copied(), Some(1));
        assert_eq!(c_state.max_health, 16);
        assert_eq!(c_state.heart_pieces, 1);
        assert_eq!(c_state.maiamai_total, 1);
        assert_eq!(c_state.bottles, 1);
        assert_eq!(read_u8(&mut c_mem, c_player + 0x598), Some(9));
        assert_eq!(read_f32(&mut c_mem, c_player + 0x5F8), Some(42.5));
        assert_eq!(read_f32(&mut c_mem, c_player + crate::albw_native::OFF_ACTOR_POS_X), Some(99.0));
        assert_eq!(read_f32(&mut c_mem, c_player + crate::albw_native::OFF_ACTOR_POS_Z), Some(77.0));
    }

    #[test]
    fn snapshot_transfer_handles_over_1024_events_after_log_eviction() {
        let mac_a: Mac = [0x02, 0x5A, 0x4B, 0, 0, 1];
        let mac_c: Mac = [0x02, 0x5A, 0x4B, 0, 0, 3];
        let t0 = Instant::now();
        let (mut a, mut a_mem, a_heap, _, _, a_snap) = setup_prog_coop_node(111, 0.0, 0.0, 12, 100.0);
        let (mut c, mut c_mem, c_heap, _, _, c_snap) = setup_prog_coop_node(333, 0.0, 0.0, 12, 100.0);

        let total = 4000u32;
        for i in 0..total {
            let course = (i / 256) as u8;
            let index = (i % 256) as u16;
            a.progress.apply(&test_prog_event(111, i + 1, course, index), true);
        }
        assert!(a.progress.told().len() <= 1024);

        let raw = a.progress.build_snapshot(1).unwrap();
        assert!(raw.len() > SNAP_CHUNK_MAX);

        a.heard_with_snap(mac_c, make_snap_test_pkt(333, 1, Vec::new()), None, t0);
        c.heard_with_snap(mac_a, make_snap_test_pkt(111, 1, Vec::new()), None, t0);
        a.progress_frame(&mut a_mem, &a_snap, a_heap, 111, t0);
        for step in 0..20 {
            let at = t0 + Duration::from_millis(step * 20);
            if pump_sn1_pair(&mut a, mac_a, &mut c, mac_c, at) == 0 {
                break;
            }
        }
        c.progress_frame(&mut c_mem, &c_snap, c_heap, 333, t0 + Duration::from_millis(500));

        let c_state = decode_prog_snap(&c);
        assert_eq!(c_state.course_flags.len(), total as usize);
        assert!(c_state.course_flags.contains(&(0, 0)));
        assert!(c_state.course_flags.contains(&(15, 159)));
    }

    #[test]
    fn snapshot_transfer_handles_concurrent_deltas_without_double_apply() {
        use crate::albw_prog::{ProgChange, ProgEvent};

        let mac_a: Mac = [0x02, 0x5A, 0x4B, 0, 0, 1];
        let mac_c: Mac = [0x02, 0x5A, 0x4B, 0, 0, 3];
        let t0 = Instant::now();
        let (mut a, mut a_mem, a_heap, _, _, a_snap) = setup_prog_coop_node(120, 0.0, 0.0, 12, 100.0);
        let (mut c, mut c_mem, c_heap, _, _, c_snap) = setup_prog_coop_node(320, 0.0, 0.0, 12, 100.0);

        for i in 0..4000u32 {
            a.progress.apply(&test_prog_event(120, i + 1, (i / 256) as u8, (i % 256) as u16), true);
        }
        let maiamai_1 = ProgEvent { sender: 120, id: 4001, change: ProgChange::MaiamaiAdd { source: None } };
        let heart_1 = ProgEvent { sender: 120, id: 4002, change: ProgChange::Heart { container: false, source: None } };
        let maiamai_2 = ProgEvent { sender: 120, id: 4003, change: ProgChange::MaiamaiAdd { source: None } };
        a.progress.apply(&maiamai_1, true);
        a.progress.apply(&heart_1, true);

        a.heard_with_snap(mac_c, make_snap_test_pkt(320, 1, Vec::new()), None, t0);
        c.heard_with_snap(mac_a, make_snap_test_pkt(120, 1, Vec::new()), None, t0);
        a.progress_frame(&mut a_mem, &a_snap, a_heap, 120, t0);

        let sf0 = a.next_outgoing_snap_frame(t0).unwrap();
        let b0 = a.build_snap_control_packet(albw_native::TITLE_ID).encode_with_snap(Some(&sf0));
        let (dp0, ds0) = Packet::decode_with_snap(&b0, albw_native::TITLE_ID).unwrap();
        c.heard_with_snap(mac_a, dp0, ds0, t0);
        assert!(c.has_active_incoming_snap());

        let live_deltas = vec![
            WorldEvent { id: 1, course: 0, stage: 1, change: crate::albw_world::WorldChange::Progress(maiamai_1) },
            WorldEvent { id: 2, course: 0, stage: 1, change: crate::albw_world::WorldChange::Progress(heart_1) },
            WorldEvent { id: 3, course: 0, stage: 1, change: crate::albw_world::WorldChange::Progress(maiamai_2) },
        ];
        c.heard_with_snap(mac_a, make_snap_test_pkt(120, 2, live_deltas), None, t0 + Duration::from_millis(10));
        c.progress_frame(&mut c_mem, &c_snap, c_heap, 320, t0 + Duration::from_millis(10));
        assert_eq!(c.deferred_progress.len(), 3);

        for step in 1..20 {
            let at = t0 + Duration::from_millis(step * 20);
            if pump_sn1_pair(&mut a, mac_a, &mut c, mac_c, at) == 0 {
                break;
            }
        }
        c.progress_frame(&mut c_mem, &c_snap, c_heap, 320, t0 + Duration::from_millis(500));

        let c_state = decode_prog_snap(&c);
        assert_eq!(c_state.maiamai_total, 2);
        assert_eq!(c_state.heart_pieces, 1);
        assert!(c.deferred_progress.is_empty());
    }

    #[test]
    fn snapshot_transfer_handles_duplicates_out_of_order_crc_error_and_reconnect() {
        let mac_a: Mac = [0x02, 0x5A, 0x4B, 0, 0, 1];
        let mac_c: Mac = [0x02, 0x5A, 0x4B, 0, 0, 3];
        let t0 = Instant::now();
        let (mut a, mut a_mem, a_heap, _, _, a_snap) = setup_prog_coop_node(130, 0.0, 0.0, 12, 100.0);
        let (mut c, mut c_mem, c_heap, _, _, c_snap) = setup_prog_coop_node(330, 0.0, 0.0, 12, 100.0);

        for i in 0..4000u32 {
            a.progress.apply(&test_prog_event(130, i + 1, (i / 256) as u8, (i % 256) as u16), true);
        }
        a.heard_with_snap(mac_c, make_snap_test_pkt(330, 1, Vec::new()), None, t0);
        c.heard_with_snap(mac_a, make_snap_test_pkt(130, 1, Vec::new()), None, t0);
        a.progress_frame(&mut a_mem, &a_snap, a_heap, 130, t0);

        let mut chunks = Vec::new();
        while let Some(sf) = a.next_outgoing_snap_frame(t0) {
            chunks.push(sf);
        }
        assert!(chunks.len() >= 2);
        let first_epoch = match &chunks[0] {
            SnapFrame::Chunk { epoch, .. } => *epoch,
            _ => panic!("expected chunk"),
        };

        let mut bad = chunks.clone();
        if let SnapFrame::Chunk { data, .. } = &mut bad[0] {
            data[0] ^= 0xFF;
        }
        for sf in bad {
            c.heard_with_snap(mac_a, a.build_snap_control_packet(albw_native::TITLE_ID), Some(sf), t0);
        }
        assert!(c.assembled_snaps.is_empty());
        let req = c.next_outgoing_snap_frame(t0 + Duration::from_millis(10)).expect("requests retry");
        assert_eq!(req, SnapFrame::Request { target_tag: 130 });
        a.heard_with_snap(mac_c, c.build_snap_control_packet(albw_native::TITLE_ID), Some(req), t0 + Duration::from_millis(10));

        let mut retry_chunks = Vec::new();
        while let Some(sf) = a.next_outgoing_snap_frame(t0 + Duration::from_millis(20)) {
            retry_chunks.push(sf);
        }
        let retry_epoch = match &retry_chunks[0] {
            SnapFrame::Chunk { epoch, .. } => *epoch,
            _ => panic!("expected chunk"),
        };
        assert!(retry_epoch > first_epoch);

        c.heard_with_snap(mac_a, a.build_snap_control_packet(albw_native::TITLE_ID), Some(retry_chunks[1].clone()), t0 + Duration::from_millis(30));
        let gap_ack = c.next_outgoing_snap_frame(t0 + Duration::from_millis(40)).expect("gap ack");
        assert!(matches!(gap_ack, SnapFrame::Ack { epoch, received_up_to: 0, ref missing, done: false, .. } if epoch == retry_epoch && missing.contains(&0)));

        let t_drop = t0 + Duration::from_millis(40) + SILENT;
        a.evict_silent_peers(t_drop);
        c.evict_silent_peers(t_drop);
        assert!(a.outgoing_snaps.is_empty());
        assert!(!c.has_active_incoming_snap());

        let t_re = t_drop + Duration::from_secs(1);
        a.heard_with_snap(mac_c, make_snap_test_pkt(330, 2, Vec::new()), None, t_re);
        c.heard_with_snap(mac_a, make_snap_test_pkt(130, 2, Vec::new()), None, t_re);
        a.progress_frame(&mut a_mem, &a_snap, a_heap, 130, t_re);
        let sf_dup = a.next_outgoing_snap_frame(t_re).unwrap();
        c.heard_with_snap(mac_a, a.build_snap_control_packet(albw_native::TITLE_ID), Some(sf_dup.clone()), t_re);
        c.heard_with_snap(mac_a, a.build_snap_control_packet(albw_native::TITLE_ID), Some(sf_dup), t_re);
        for step in 1..20 {
            let at = t_re + Duration::from_millis(step * 20);
            if pump_sn1_pair(&mut a, mac_a, &mut c, mac_c, at) == 0 {
                break;
            }
        }
        c.progress_frame(&mut c_mem, &c_snap, c_heap, 330, t_re + Duration::from_millis(500));
        assert_eq!(decode_prog_snap(&c).course_flags.len(), 4000);
    }

    #[test]
    fn sn1_trailer_is_ignored_by_legacy_protocol_17_fx1_only_decoder_and_fits_64kib() {
        #[derive(Serialize)]
        #[allow(dead_code)]
        enum FromRoomMirror {
            Welcome { mac: Mac, name: String },
            Refused(String),
            Members(Vec<u8>),
            Packet { from: Mac, body: Vec<u8> },
            Coop { from: Mac, body: Vec<u8> },
        }

        fn legacy_decode(bytes: &[u8], program: u64) -> Option<Packet> {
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
            (packet.protocol == PROTOCOL && packet.program == program).then_some(packet)
        }

        let chunk = SnapFrame::Chunk {
            target_tag: 77,
            epoch: 3,
            chunk_idx: 0,
            chunk_count: 2,
            total_len: (SNAP_CHUNK_MAX + 512) as u32,
            crc32: 0x1234_5678,
            data: vec![0xAB; SNAP_CHUNK_MAX],
        };
        let mut pkt = make_snap_test_pkt(11, 5, Vec::new());
        let (bytes, carried) = fit_coop_packet_with_snap(&mut pkt, Some(&chunk)).expect("fits");
        assert!(carried);
        assert!(bytes.len() <= MAX_COOP_BODY);
        let wrapped = postcard::to_allocvec(&FromRoomMirror::Coop { from: [2, 0, 0, 0, 0, 1], body: bytes.clone() }).unwrap();
        assert!(wrapped.len() <= zakuro_core::room::LARGEST);
        assert_eq!(legacy_decode(&bytes, albw_native::TITLE_ID).unwrap(), pkt);
        let (dec_pkt, dec_sf) = Packet::decode_with_snap(&bytes, albw_native::TITLE_ID).unwrap();
        assert_eq!(dec_pkt, pkt);
        assert_eq!(dec_sf, Some(chunk.clone()));

        let mut hidden_pkt = make_snap_test_pkt(11, 6, Vec::new());
        hidden_pkt.pose.as_mut().unwrap().visual = Some(Visual {
            hidden: true,
            sword: 0,
            sword_visible: false,
            shield: 0,
            shield_visible: false,
            gloves: 0,
            boots: false,
            merged: false,
            scale: [1.0; 3],
            matrix: [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0],
            layers: [None, None],
            held: [None, None],
            look: None,
        });
        let fx_only = hidden_pkt.encode_with_snap(Some(&chunk));
        let (dec_fx, dec_fx_sf) = Packet::decode_with_snap(&fx_only, albw_native::TITLE_ID).unwrap();
        assert!(dec_fx.pose.unwrap().visual.unwrap().hidden);
        assert!(dec_fx_sf.is_none());

        let mut mixed = fx_only;
        mixed.extend_from_slice(SNAP_MAGIC);
        mixed.extend_from_slice(&postcard::to_allocvec(&chunk).unwrap());
        assert!(Packet::decode_with_snap(&mixed, albw_native::TITLE_ID).is_none());

        let base = pkt.encode();
        for bad_sf in [
            SnapFrame::Chunk {
                target_tag: 77,
                epoch: 1,
                chunk_idx: 2,
                chunk_count: 2,
                total_len: (SNAP_CHUNK_MAX + 1) as u32,
                crc32: 0,
                data: vec![1],
            },
            SnapFrame::Chunk {
                target_tag: 77,
                epoch: 1,
                chunk_idx: 0,
                chunk_count: SNAP_MAX_CHUNKS + 1,
                total_len: (crate::albw_prog::SNAPSHOT_MAX_BYTES + 1) as u32,
                crc32: 0,
                data: vec![1; SNAP_CHUNK_MAX],
            },
            SnapFrame::Ack {
                target_tag: 77,
                epoch: 1,
                received_up_to: 0,
                missing: (0..=SNAP_MISSING_CAP as u16).collect(),
                done: false,
            },
        ] {
            let mut bad_bytes = base.clone();
            bad_bytes.extend_from_slice(SNAP_MAGIC);
            bad_bytes.extend_from_slice(&postcard::to_allocvec(&bad_sf).unwrap());
            assert!(Packet::decode(&bad_bytes, albw_native::TITLE_ID).is_none());
        }
    }

    #[test]
    fn snapshot_sync_preserves_individual_state_and_legacy_fallback() {
        let mac_l: Mac = [0x02, 0x5A, 0x4B, 0, 0, 9];
        let t0 = Instant::now();
        let (mut a, mut a_mem, a_heap, prog_block, a_player, a_snap) = setup_prog_coop_node(140, 11.0, 22.0, 7, 33.0);

        let slot = prog_block + (crate::albw_prog::PRG_CAP_BASE + crate::albw_prog::PRG_CAP_SIZE) as u32;
        assert!(write_u32(&mut a_mem, slot + crate::albw_prog::CAP_SEQ as u32, 1));
        assert!(write_u32(&mut a_mem, slot + crate::albw_prog::CAP_TYPE as u32, crate::albw_prog::CAP_TYPE_FLAG));
        assert!(write_u32(&mut a_mem, slot + crate::albw_prog::CAP_A as u32, 3));
        assert!(write_u32(&mut a_mem, slot + crate::albw_prog::CAP_B as u32, 5));
        assert!(write_u32(&mut a_mem, slot + crate::albw_prog::CAP_C as u32, 1));
        assert!(write_u32(&mut a_mem, slot + crate::albw_prog::CAP_COURSE as u32, 0));
        assert!(write_u32(&mut a_mem, slot + crate::albw_prog::CAP_STAGE as u32, 1));
        assert!(write_u32(&mut a_mem, slot + crate::albw_prog::CAP_CALLER_LR as u32, 0));
        assert!(write_u32(&mut a_mem, prog_block + crate::albw_prog::PRG_CAP_HEAD as u32, 1));
        a.progress_frame(&mut a_mem, &a_snap, a_heap, 140, t0);
        a.pending_world_events.clear();

        a.heard_with_snap(mac_l, make_snap_test_pkt(999, 1, Vec::new()), None, t0);
        a.progress_frame(&mut a_mem, &a_snap, a_heap, 140, t0);
        assert!(a.outgoing_snaps.contains_key(&999));
        assert!(a.pending_world_events.is_empty());

        a.snap_last_paused_at = Some(t0);
        a.shift_snap_timers(Duration::from_secs(60));
        a.progress_frame(&mut a_mem, &a_snap, a_heap, 140, t0 + Duration::from_secs(60));
        assert!(a.outgoing_snaps.contains_key(&999));
        assert!(a.pending_world_events.is_empty());

        a.progress_frame(&mut a_mem, &a_snap, a_heap, 140, t0 + Duration::from_secs(60) + SNAP_LEGACY_FALLBACK);
        assert!(!a.outgoing_snaps.contains_key(&999));
        assert_eq!(a.pending_world_events.len(), 1);
        assert!(matches!(a.pending_world_events[0].change, crate::albw_world::WorldChange::Progress(ev) if ev.sender == 140 && ev.id == 1));
        assert_eq!(read_u8(&mut a_mem, a_player + 0x598), Some(7));
        assert_eq!(read_f32(&mut a_mem, a_player + 0x5F8), Some(33.0));
        assert_eq!(read_f32(&mut a_mem, a_player + crate::albw_native::OFF_ACTOR_POS_X), Some(11.0));
        assert_eq!(read_f32(&mut a_mem, a_player + crate::albw_native::OFF_ACTOR_POS_Z), Some(22.0));
    }

    #[test]
    fn stale_snapshot_with_lower_or_equal_epoch_is_rejected_before_apply() {
        let mac_a: Mac = [0x02, 0x5A, 0x4B, 0, 0, 1];
        let t0 = Instant::now();
        let (mut a, _, _, _, _, _) = setup_prog_coop_node(150, 0.0, 0.0, 12, 100.0);
        let (mut c, mut c_mem, c_heap, _, _, c_snap) = setup_prog_coop_node(350, 0.0, 0.0, 12, 100.0);
        c.heard_with_snap(mac_a, make_snap_test_pkt(150, 1, Vec::new()), None, t0);

        a.progress.apply(&test_prog_event(150, 1, 0, 10), true);
        let snap_5 = a.progress.build_snapshot(5).unwrap();
        let chunk = |epoch: u64, data: &[u8]| SnapFrame::Chunk {
            target_tag: 350,
            epoch,
            chunk_idx: 0,
            chunk_count: 1,
            total_len: data.len() as u32,
            crc32: crate::albw_prog::crc32(data),
            data: data.to_vec(),
        };

        c.handle_snap_frame(mac_a, 150, chunk(5, &snap_5), t0);
        c.progress_frame(&mut c_mem, &c_snap, c_heap, 350, t0);
        assert!(decode_prog_snap(&c).course_flags.contains(&(0, 10)));
        assert_eq!(c.last_applied_snap_epoch.get(&150).map(|&(e, _)| e), Some(5));
        c.pending_snap_frames.clear();

        a.progress.apply(&test_prog_event(150, 2, 0, 11), true);
        let snap_extra = a.progress.build_snapshot(4).unwrap();

        c.handle_snap_frame(mac_a, 150, chunk(4, &snap_extra), t0 + Duration::from_millis(10));
        assert!(c.assembled_snaps.is_empty());
        assert!(c.pending_snap_frames.is_empty());

        c.handle_snap_frame(mac_a, 150, chunk(5, &snap_extra), t0 + Duration::from_millis(20));
        assert!(c.assembled_snaps.is_empty());
        assert!(matches!(c.pending_snap_frames.pop_front(), Some(SnapFrame::Ack { target_tag: 150, epoch: 5, done: true, .. })));

        c.assembled_snaps.push_back((mac_a, 150, 4, snap_extra.clone()));
        c.progress_frame(&mut c_mem, &c_snap, c_heap, 350, t0 + Duration::from_millis(30));
        assert!(!decode_prog_snap(&c).course_flags.contains(&(0, 11)));

        let snap_6 = a.progress.build_snapshot(6).unwrap();
        c.handle_snap_frame(mac_a, 150, chunk(6, &snap_6), t0 + Duration::from_millis(40));
        c.progress_frame(&mut c_mem, &c_snap, c_heap, 350, t0 + Duration::from_millis(40));
        assert!(decode_prog_snap(&c).course_flags.contains(&(0, 11)));
        assert_eq!(c.last_applied_snap_epoch.get(&150).map(|&(e, _)| e), Some(6));
    }

    #[test]
    fn wiped_ravio_rental_is_not_resurrected_by_stale_snapshot_or_reattach() {
        use crate::albw_prog::{ProgChange, ProgEvent};

        let mac_a: Mac = [0x02, 0x5A, 0x4B, 0, 0, 1];
        let mac_b: Mac = [0x02, 0x5A, 0x4B, 0, 0, 2];
        let t0 = Instant::now();
        let (mut a, mut a_mem, a_heap, a_prog_block, _, a_snap) = setup_prog_coop_node(160, 0.0, 0.0, 12, 100.0);
        let (mut b, mut b_mem, b_heap, _, _, b_snap) = setup_prog_coop_node(260, 0.0, 0.0, 12, 100.0);
        let (mut c, mut c_mem, c_heap, c_prog_block, c_player, c_snap) = setup_prog_coop_node(360, 0.0, 0.0, 12, 100.0);

        let rent_ev = ProgEvent { sender: 160, id: 1, change: ProgChange::Slot { slot: 3, level: 1, stamina_scroll: false } };
        a.progress.apply(&rent_ev, true);
        b.progress.apply(&rent_ev, true);
        c.progress.apply(&rent_ev, true);
        a.progress_frame(&mut a_mem, &a_snap, a_heap, 160, t0);
        b.progress_frame(&mut b_mem, &b_snap, b_heap, 260, t0);
        c.progress_frame(&mut c_mem, &c_snap, c_heap, 360, t0);
        let stale_b_snap = b.progress.build_snapshot(1).unwrap();

        let slot_addr = a_prog_block + (crate::albw_prog::PRG_CAP_BASE + crate::albw_prog::PRG_CAP_SIZE) as u32;
        assert!(write_u32(&mut a_mem, slot_addr + crate::albw_prog::CAP_SEQ as u32, 1));
        assert!(write_u32(&mut a_mem, slot_addr + crate::albw_prog::CAP_TYPE as u32, crate::albw_prog::CAP_TYPE_SLOT));
        assert!(write_u32(&mut a_mem, slot_addr + crate::albw_prog::CAP_A as u32, 3));
        assert!(write_u32(&mut a_mem, slot_addr + crate::albw_prog::CAP_B as u32, 0));
        assert!(write_u32(&mut a_mem, slot_addr + crate::albw_prog::CAP_C as u32, 1));
        assert!(write_u32(&mut a_mem, slot_addr + crate::albw_prog::CAP_COURSE as u32, 0));
        assert!(write_u32(&mut a_mem, slot_addr + crate::albw_prog::CAP_STAGE as u32, 1));
        assert!(write_u32(&mut a_mem, slot_addr + crate::albw_prog::CAP_CALLER_LR as u32, 0x0033_AD5C));
        assert!(write_u32(&mut a_mem, a_prog_block + crate::albw_prog::PRG_CAP_HEAD as u32, 1));
        a.progress_frame(&mut a_mem, &a_snap, a_heap, 160, t0 + Duration::from_millis(20));
        assert_eq!(decode_prog_snap(&a).slots.get(&3).copied().unwrap_or(0), 0);

        let wipe_snap_a = a.progress.build_snapshot(2).unwrap();
        c.heard_with_snap(mac_a, make_snap_test_pkt(160, 1, Vec::new()), None, t0 + Duration::from_millis(30));
        c.handle_snap_frame(
            mac_a,
            160,
            SnapFrame::Chunk {
                target_tag: 360,
                epoch: 2,
                chunk_idx: 0,
                chunk_count: 1,
                total_len: wipe_snap_a.len() as u32,
                crc32: crate::albw_prog::crc32(&wipe_snap_a),
                data: wipe_snap_a,
            },
            t0 + Duration::from_millis(30),
        );
        c.progress_frame(&mut c_mem, &c_snap, c_heap, 360, t0 + Duration::from_millis(30));
        assert_eq!(decode_prog_snap(&c).slots.get(&3).copied().unwrap_or(0), 0);

        c.heard_with_snap(mac_b, make_snap_test_pkt(260, 1, Vec::new()), None, t0 + Duration::from_millis(40));
        c.handle_snap_frame(
            mac_b,
            260,
            SnapFrame::Chunk {
                target_tag: 360,
                epoch: 3,
                chunk_idx: 0,
                chunk_count: 1,
                total_len: stale_b_snap.len() as u32,
                crc32: crate::albw_prog::crc32(&stale_b_snap),
                data: stale_b_snap,
            },
            t0 + Duration::from_millis(40),
        );
        c.progress_frame(&mut c_mem, &c_snap, c_heap, 360, t0 + Duration::from_millis(40));
        assert_eq!(decode_prog_snap(&c).slots.get(&3).copied().unwrap_or(0), 0);

        let inv = c_player + 0x0800;
        assert!(write_u32(&mut c_mem, c_player + 0x40C, inv));
        assert!(write_u32(&mut c_mem, inv + 0x28 + 3 * 4, 1));
        c.progress.attach(&mut c_mem, c_prog_block, false);
        assert_eq!(decode_prog_snap(&c).slots.get(&3).copied().unwrap_or(0), 0);

        let rerent_ev = ProgEvent { sender: 160, id: 2, change: ProgChange::Slot { slot: 3, level: 1, stamina_scroll: false } };
        a.progress.apply(&rerent_ev, true);
        let rerent_snap = a.progress.build_snapshot(3).unwrap();
        c.handle_snap_frame(
            mac_a,
            160,
            SnapFrame::Chunk {
                target_tag: 360,
                epoch: 3,
                chunk_idx: 0,
                chunk_count: 1,
                total_len: rerent_snap.len() as u32,
                crc32: crate::albw_prog::crc32(&rerent_snap),
                data: rerent_snap,
            },
            t0 + Duration::from_millis(50),
        );
        c.progress_frame(&mut c_mem, &c_snap, c_heap, 360, t0 + Duration::from_millis(50));
        assert_eq!(decode_prog_snap(&c).slots.get(&3).copied(), Some(1));
    }

    #[test]
    fn prog_high_water_bounds_churn_with_lru_while_pinning_active_peers() {
        use crate::albw_prog::{ProgChange, ProgEvent};

        let mac_p: Mac = [0x02, 0x5A, 0x4B, 0, 0, 5];
        let t0 = Instant::now();
        let (mut c, mut c_mem, c_heap, _, _, c_snap) = setup_prog_coop_node(100, 0.0, 0.0, 12, 100.0);
        c.heard_with_snap(mac_p, make_snap_test_pkt(500, 1, Vec::new()), None, t0);

        c.record_high_water(100, 10);
        c.record_high_water(500, 42);
        for churn_tag in 1000..1160u32 {
            c.record_high_water(churn_tag, 1);
        }
        assert!(c.prog_high_water.len() <= SNAP_HIGH_WATER_CAP);
        assert_eq!(c.high_water_id(100), Some(10));
        assert_eq!(c.high_water_id(500), Some(42));
        assert!(c.high_water_id(1000).is_none());
        assert_eq!(c.high_water_id(1159), Some(1));

        let dup_ev = ProgEvent { sender: 500, id: 42, change: ProgChange::MaiamaiAdd { source: None } };
        let new_ev = ProgEvent { sender: 500, id: 43, change: ProgChange::MaiamaiAdd { source: None } };
        assert!(c.defer_progress(dup_ev));
        assert!(c.defer_progress(new_ev));
        c.progress_frame(&mut c_mem, &c_snap, c_heap, 100, t0);
        assert_eq!(decode_prog_snap(&c).maiamai_total, 1);
    }

    #[test]
    fn v18_rejects_old_versions_unbounded_batches_and_legacy_wallet_events() {
        let mut p = pose_packet();
        let decode = |pkt: &Packet| Packet::decode(&pkt.encode(), albw_native::TITLE_ID);
        p.protocol = 17;
        assert!(decode(&p).is_none());
        p.protocol = PROTOCOL;
        let msg = WalletMsg::Resync { epoch: 1, seq: 2, balance: 500, reason: ResyncReason::Initial };
        p.wallet_msgs = vec![msg; WALLET_BATCH];
        assert_eq!(decode(&p).unwrap().wallet_msgs, p.wallet_msgs);
        p.wallet_msgs.push(msg);
        assert!(decode(&p).is_none());
        p.wallet_msgs = vec![WalletMsg::Resync { epoch: 1, seq: 2, balance: 10000, reason: ResyncReason::Initial }];
        assert!(decode(&p).is_none());
        p.wallet_msgs.clear();
        p.world_events.push(WorldEvent { id: 1, course: 1, stage: 1, change: crate::albw_world::WorldChange::Wallet { delta: 10 } });
        assert!(decode(&p).is_none());
    }

    #[test]
    fn paused_lan_host_arbitrates_two_spends_and_keeps_balance_on_f8() {
        use zakuro_core::room::Server;
        let (server, host) = Server::host(0, "wallet", "", 3, "Host").unwrap();
        let join = |name| Connection::join(&format!("127.0.0.1:{}", server.port()), name, "").unwrap();
        let a = join("A");
        let b = join("B");
        let mut peers = [Coop::default(), Coop::default(), Coop::default()];
        let rooms = [&host, &a, &b];
        let snap = AlbwSnapshot { in_game: true, player_ptr: 0x0900_0000, rupees: 500, ..Default::default() };
        for (c, r) in peers.iter_mut().zip(rooms) {
            c.bind_wallet(r, &snap);
        }
        let pump = |peers: &mut [Coop; 3], done: fn(&[Coop; 3]) -> bool| {
            let end = Instant::now() + Duration::from_secs(5);
            while !done(peers) {
                for (c, r) in peers.iter_mut().zip(rooms) {
                    c.keepalive(Some(r), albw_native::TITLE_ID, Instant::now());
                }
                assert!(Instant::now() < end, "wallet did not settle");
                std::thread::sleep(Duration::from_millis(5));
            }
        };
        pump(&mut peers, |ps| ps.iter().all(|c| c.wallet_ready));
        let mut requests = Vec::new();
        for c in &mut peers[1..] {
            let client = c.wallet_client.as_mut().unwrap();
            assert_eq!(client.committed_balance, 500);
            let request = client.record_gameplay_delta(-300, None, Instant::now()).unwrap();
            requests.push(request);
            c.wallet_paused_outbox.extend([request, request]);
        }
        pump(&mut peers, |ps| ps[1..].iter().all(|c| {
            let client = c.wallet_client.as_ref().unwrap();
            client.pending_local.is_empty() && client.target_ram_balance() == 200
        }));
        let ledger = &peers[0].wallet_host.as_ref().unwrap().ledger;
        assert_eq!((ledger.seq, ledger.balance), (1, 200));
        peers[0].after_savestate();
        peers[1].wallet_paused_outbox.push_back(requests[0]);
        pump(&mut peers, |ps| ps[1..].iter().all(|c| c.wallet_client.as_ref().unwrap().epoch == 2));
        let ledger = &peers[0].wallet_host.as_ref().unwrap().ledger;
        assert_eq!((ledger.epoch, ledger.balance), (2, 200));
        assert!(peers[0].wallet_host.as_ref().unwrap().pending_host_ram_reconcile);
    }

    #[test]
    fn wallet_reconciles_real_world_observations_without_echo_or_cheat_leak() {
        let (mut memory, heap, _, _, player) = setup_efx_test_world();
        let (block, reset) = ensure_world_block(&mut memory, heap).unwrap();
        let mut c = Coop::default();
        c.world.attach(&mut memory, block, reset);
        let mut snap = AlbwSnapshot { in_game: true, player_ptr: player, rupees: 500, ..Default::default() };
        let tick = |c: &mut Coop, mem: &mut Memory, snap: &AlbwSnapshot| {
            let changes = c.world.frame(mem, snap, 22, &[]);
            c.wallet_frame(mem, snap, &changes, Instant::now());
        };
        c.set_wallet_authority(AuthorityBinding::Host { self_mac: [1;6] });
        c.wallet_host.as_mut().unwrap().ledger.balance = 500;
        c.wallet_ready = true;
        tick(&mut c, &mut memory, &snap);
        snap.rupees = 625;
        c.world.absorb_external_wallet_delta(100);
        tick(&mut c, &mut memory, &snap);
        let host = c.wallet_host.as_ref().unwrap();
        assert_eq!((host.ledger.balance, host.local_cheat_offset), (525, 100));
        assert!(matches!(c.wallet_paused_outbox.front(), Some(WalletMsg::Commit { applied_delta: 25, .. })));
        snap.rupees = 325;
        tick(&mut c, &mut memory, &snap);
        assert_eq!(c.wallet_host.as_ref().unwrap().ledger.balance, 225);
        c.after_savestate();
        assert_eq!(c.wallet_host.as_mut().unwrap().plan_host_ram_reconcile(500), -275);
        let reply = c.wallet_host.as_mut().unwrap().on_local_host_wallet_delta(-5, None);
        assert!(matches!(reply, Some(WalletMsg::Commit { req_sender_tag, .. }) if req_sender_tag == c.sender_tag));
    }

    #[test]
    fn coop_wallet_authority_hooks_arbitrate_paused_and_isolate_savestate() {
        use crate::albw_world::wallet::{AuthorityBinding, RejectReason, ResyncReason, TxEnvelope, TxPayload, WalletError, WalletMsg, WalletTx};

        let host_mac: Mac = [0x02, 0x41, 0x4C, 0, 0, 1];
        let mac_b: Mac = [0x02, 0x41, 0x4C, 0, 0, 2];
        let mac_c: Mac = [0x02, 0x41, 0x4C, 0, 0, 3];
        let mut host_coop = Coop::default();
        assert_eq!(host_coop.wallet_binding, AuthorityBinding::None);
        assert!(host_coop.on_host_savestate_loaded().is_none());

        host_coop.set_wallet_authority(AuthorityBinding::Host { self_mac: host_mac });
        host_coop.wallet_host.as_mut().unwrap().ledger.balance = 500;
        let spend_b = WalletMsg::Request(TxEnvelope { tx_id: 1, sender_tag: 200, epoch: 1, payload: TxPayload::Wallet(WalletTx::Spend { amount: 300 }) });
        let spend_c = WalletMsg::Request(TxEnvelope { tx_id: 1, sender_tag: 300, epoch: 1, payload: TxPayload::Wallet(WalletTx::Spend { amount: 300 }) });
        host_coop.wallet_paused_inbox.push_back((mac_b, spend_b));
        host_coop.wallet_paused_inbox.push_back((mac_c, spend_c));
        let replies = host_coop.arbitrate_wallet_paused();
        assert_eq!(replies.len(), 2);
        assert!(matches!(replies[0], WalletMsg::Commit { req_mac, balance: 200, .. } if req_mac == mac_b));
        assert!(matches!(replies[1], WalletMsg::Reject { req_mac, reason: RejectReason::InsufficientFunds { available: 200 }, balance: 200, .. } if req_mac == mac_c));

        let resync = host_coop.on_host_savestate_loaded().expect("host resync");
        assert!(matches!(resync, WalletMsg::Resync { epoch: 2, balance: 200, reason: ResyncReason::HostSavestate, .. }));
        assert_eq!(host_coop.wallet_paused_outbox.len(), 1);

        let mut client_coop = Coop::default();
        client_coop.set_wallet_authority(AuthorityBinding::Client { self_mac: mac_b, host_mac });
        let spoof = client_coop.wallet_client.as_mut().unwrap().on_authoritative_msg(mac_c, resync.clone());
        assert!(matches!(spoof, Err(WalletError::SpoofedAuthority { expected: Some(h), got }) if h == host_mac && got == mac_c));
        let accepted = client_coop.wallet_client.as_mut().unwrap().on_authoritative_msg(host_mac, resync).unwrap();
        assert_eq!(accepted.op_wallet_delta, 200);
        assert_eq!(client_coop.wallet_client.as_ref().unwrap().committed_balance, 200);
        assert_eq!(client_coop.wallet_client.as_ref().unwrap().epoch, 2);

        host_coop.forget();
        assert_eq!(host_coop.wallet_binding, AuthorityBinding::None);
        assert!(host_coop.wallet_host.is_none());
        assert!(host_coop.wallet_paused_outbox.is_empty());
    }

    #[test]
    fn protocol_is_20_and_adventure_frames_are_ignored_by_packet_decoder() {
        assert_eq!(PROTOCOL, 20);
        assert!(is_adventure_frame(b"ADV1hello"));
        assert!(!is_adventure_frame(b"FX1"));
        assert!(Packet::decode_with_snap(b"ADV1\x01\x02\x03", albw_native::TITLE_ID).is_none());
    }

    #[test]
    fn title_screen_keeps_remote_slot_disabled_even_when_peer_is_in_hyrule() {
        let mut memory = Memory::new(false, 64 * 1024 * 1024);
        let block = memory.phys.allocate(MemoryRegion::Base, 0x2000).unwrap();
        memory.map(0x007A_F000, block.addr, 0x2000, Permission::RW, MemoryState::Private);
        assert!(write_u32(&mut memory, slot_at(0) + SLOT_ENABLED, 1));
        assert!(!AlbwSnapshot::read(&mut memory).in_game);

        let server = zakuro_core::room::Server::start(0, "title-guard", "", 4).unwrap();
        let conn = Connection::join(&format!("127.0.0.1:{}", server.port()), "guest", "").unwrap();
        let peer_mac: Mac = [2, 0x5A, 0x4B, 0, 0, 1];
        let mut pkt = pose_packet();
        if let Some(p) = pkt.pose.as_mut() {
            p.course = 0;
            p.stage = 17;
        }
        let now = Instant::now();
        let mut coop = Coop::default();
        for tick in 0..4u32 {
            pkt.sequence = 7 + tick;
            pkt.frame = 100 + tick;
            coop.frame_with_packets(
                &mut memory,
                0x1400_0000,
                &conn,
                vec![(peer_mac, pkt.encode())],
                LinkColour::Green,
                false,
                true,
                albw_native::TITLE_ID,
                now + Duration::from_millis(u64::from(tick) * 16),
            );
        }
        assert_eq!(coop.slots[0], Some(peer_mac));
        assert!(coop.peers.get(&peer_mac).and_then(|p| p.pose_now()).is_some());
        assert_eq!(read_u32(&mut memory, slot_at(0) + SLOT_ENABLED), Some(0));
    }
}
