//! Shared progression logic and FRESCPRG layout for A Link Between Worlds (EUR).
#![allow(dead_code)]

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use serde::{Deserialize, Serialize};

use crate::albw_native::{read_u32, write_u32};
use crate::Memory;

#[path = "albw_resources.rs"]
pub mod resources;

pub const COOP_WALL_BLOCK: u32 = 0x007A_FF80;
pub const COOP_ENEMY_BLOCK_RESERVED: u32 = 0x007A_FF84;
pub const COOP_PROG_BLOCK: u32 = 0x007A_FF88;

pub const PROG_SIZE: usize = 0x0001_0000;
pub const PROG_MAGIC: &[u8; 8] = b"FRESCPRG";
pub const PROG_NAME: &[u8] = b"";
pub const PROG_VERSION: u32 = 1;
pub const PROG_WIPE: usize = 0x4100;

pub const PRG_MAGIC: usize = 0x0000;
pub const PRG_VERSION: usize = 0x0008;
pub const PRG_ENABLED: usize = 0x000C;
pub const PRG_REPLAYING_HB: usize = 0x0010;
pub const PRG_GIVING_HB: usize = 0x0014;
pub const PRG_HOOK_HB: usize = 0x0018;
pub const PROG_HEADER_END: usize = 0x0020;

pub const PRG_COUNTERS: usize = 0x0020;
pub const PRG_COUNTER_COUNT: usize = 10;
pub const PRG_COUNTERS_END: usize = 0x0080;

pub const PRG_HEADS_START: usize = 0x0080;
pub const PRG_CAP_HEAD: usize = 0x0080;
pub const PRG_CAP_READ: usize = 0x0084;
pub const PRG_CMD_WRITTEN: usize = 0x0088;
pub const PRG_CMD_DONE: usize = 0x008C;
pub const PRG_LAST_FLAG_COURSE: usize = 0x0090;
pub const PRG_LAST_FLAG_KIND: usize = 0x0094;
pub const PRG_LAST_FLAG_INDEX: usize = 0x0098;
pub const PRG_LAST_FLAG_HB: usize = 0x009C;
pub const PRG_LAST_FLAG_STAGE: usize = 0x00A0;
// A chest or locked door setting its kind 3 flag that is already set (another player
// opened it first): the hooks give no reward and spend no key for it.
pub const PRG_SET_AGAIN_COURSE: usize = 0x00A4;
pub const PRG_SET_AGAIN_INDEX: usize = 0x00A8;
pub const PRG_SET_AGAIN_HB: usize = 0x00AC;
pub const PRG_SET_AGAIN_LR: usize = 0x00B0;
// Who set the last flag (a chest's open, a door's): a grant or a key spend takes it
// as its source, and a grant uses it up.
pub const PRG_LAST_FLAG_LR: usize = 0x00B4;
pub const PRG_SUPPRESS_RECLAIM: usize = 0x00B8;
pub const PRG_CMD_ACTIVE_SEQ: usize = 0x00BC;
pub const PRG_RESOURCES: usize = 0x00C0;
pub const PRG_HEADS_END: usize = 0x0100;

pub const PRG_CAP_BASE: usize = 0x0100;
pub const PRG_CAP_CAP: usize = 256;
pub const PRG_CAP_SIZE: usize = 0x20;
pub const CAP_SEQ: usize = 0x00;
pub const CAP_TYPE: usize = 0x04;
pub const CAP_A: usize = 0x08;
pub const CAP_B: usize = 0x0C;
pub const CAP_C: usize = 0x10;
pub const CAP_COURSE: usize = 0x14;
pub const CAP_STAGE: usize = 0x18;
pub const CAP_CALLER_LR: usize = 0x1C;

pub const PRG_CMD_BASE: usize = 0x2100;
pub const PRG_CMD_CAP: usize = 128;
pub const PRG_CMD_SIZE: usize = 0x40;
pub const CMD_SEQ: usize = 0x00;
pub const CMD_OP: usize = 0x04;
pub const CMD_A: usize = 0x08;
pub const CMD_B: usize = 0x0C;
pub const CMD_C: usize = 0x10;
pub const CMD_D: usize = 0x14;
pub const CMD_E: usize = 0x18;
pub const CMD_RESULT: usize = 0x1C;
pub const CMD_RESERVED_END: usize = 0x40;
pub const PROG_FREE_START: usize = 0x4100;

pub const CAP_TYPE_FLAG: u32 = 1;
pub const CAP_TYPE_GRANT: u32 = 2;
pub const CAP_TYPE_SLOT: u32 = 3;
pub const CAP_TYPE_KEY: u32 = 4;
pub const CAP_TYPE_SHOP: u32 = 5;

// Legacy door refunds remain available without a host. Hosted dungeons use resources.
pub const CAP_KEY_SMALL_SPEND: u32 = 1;
pub const CAP_KEY_BOSS_SPEND: u32 = 3;
pub const CAP_KEY_MAIAMAI_ADD: u32 = 4;
pub const CAP_KEY_MAIAMAI_SPEND: u32 = 5;
pub const CAP_KEY_HEART_PIECE_ADD: u32 = 6;
pub const CAP_KEY_HEART_CONTAINER_ADD: u32 = 7;
pub const CAP_KEY_BOTTLE_EMPTY_ADD: u32 = 8;
pub const CAP_KEY_BOTTLE_LETTER: u32 = 9;
pub const CAP_KEY_BOTTLE_MILK_UPGRADE: u32 = 10;
pub const CAP_KEY_BOTTLE_MILK_CLEAR: u32 = 11;
pub const CAP_KEY_SWORD_PKG_CLEAR: u32 = 12;

pub const OP_SET_FLAG: u32 = 1;
pub const OP_SET_EVENT: u32 = 2;
pub const OP_GRANT_ITEM: u32 = 3;
pub const OP_SET_SLOT: u32 = 4;
pub const OP_KEY_REFUND: u32 = 5;
pub const OP_HEART_ADD: u32 = 6;
pub const OP_MAIAMAI_SYNC: u32 = 7;
pub const OP_BOTTLE_QUEST: u32 = 8;

pub const CMD_PENDING: u32 = 0;
pub const CMD_APPLIED: u32 = 1;
pub const CMD_NOT_NOW: u32 = 2;
pub const CMD_REFUSED: u32 = 3;
pub const CMD_INTERRUPTED: u32 = 4;
pub const CMD_IN_PROGRESS: u32 = 5;

pub const SLOT_MODE_EXACT: u8 = 0;
pub const SLOT_MODE_MONOTONE_MAX: u8 = 1;
pub const SLOT_MODE_STAMINA_SCROLL: u8 = 2;
pub const SLOT_MODE_RECLAIM_RENTED: u8 = 3;

pub const HEART_KIND_PIECE: u8 = 0;
pub const HEART_KIND_CONTAINER: u8 = 1;
pub const HEART_KIND_SET_ABS: u8 = 2;

pub const BOTTLE_ACTION_EMPTY: u8 = 0;
pub const BOTTLE_ACTION_LETTER: u8 = 1;
pub const BOTTLE_ACTION_MILK_UPGRADE: u8 = 2;
pub const BOTTLE_ACTION_CLEAR_QUEST: u8 = 3;

pub const COURSE_CAP: u8 = 64;
pub const PERSISTED_COURSES: u8 = 32;
pub const KIND1_BITS: u16 = 32;
pub const KIND2_BITS: u16 = 256;
pub const KIND3_BITS: u16 = 256;
pub const EVENT_FLAG_MAX: u16 = 1016;
pub const EVENT_BITS: u16 = 1024;
pub const GRANT_ITEM_COUNT: u16 = 0x61;
pub const INVENTORY_SLOTS: u8 = 45;
pub const SMALL_KEY_MAX: u8 = 8;
pub const BOSS_KEY_MAX: u8 = 1;
pub const HEART_MIN: u8 = 12;
pub const HEART_MAX: u8 = 80;
pub const HEART_PIECES_PER_CONTAINER: u8 = 4;
pub const MAIAMAI_MAX: u8 = 100;
pub const BOTTLE_COUNT: usize = 5;
pub const BOTTLE_SLOT_START: u8 = 0x12;
pub const BOTTLE_SLOT_END: u8 = 0x16;
pub const BOTTLE_CONTENT_MAX: u8 = 0x0D;
pub const BOTTLE_LETTER_CONTENT: u8 = 0x0B;
pub const BOTTLE_MILK_CONTENT: u8 = 0x0D;
pub const RAVIO_SLOTS: [u8; 9] = [2, 3, 4, 6, 7, 8, 9, 10, 11];
pub const RAVIO_LEVEL_MAX: u32 = 3;
pub const RUPEE_IDS_EXCLUDED: [u16; 6] = [0x05, 0x06, 0x07, 0x2D, 0x2E, 0x5B];
pub const WORLD_ITEMS_EXCLUDED: [u16; 4] = [0x3A, 0x3B, 0x3C, 0x5A];
pub const KEY_ITEMS_LOCAL: [u16; 2] = [0x01, 0x02];
pub const LOCAL_EVENT_FLAGS: [u16; 6] = [0x6D, 0x37E, 0x383, 0x384, 0x385, 0x3C4];
pub const SAGE_EVENT_FLAGS: [u16; 7] = [0x219, 0x22D, 0x241, 0x255, 0x269, 0x27D, 0x291];
pub const ORE_EVENT_FLAG: u16 = 0x3BB;
pub const BOTTLE_LETTER_EVENT_FLAG: u16 = 0x394;

const LR_MILK_TURNIN: u32 = 0x0030_B00C;
const LR_SWORD_PKG_TURNIN: u32 = 0x0030_AFD8;
const LR_RAVIO_RECLAIM: u32 = 0x0033_AD5C;
const LR_STAMINA_SCROLL: u32 = 0x0028_F088;
// Return addresses seen in 0x004AD9C0 (0x00588BEC tail-jumps there, keeping lr).
pub const LR_CHEST_OPEN_FLAG: u32 = 0x0032_6FE4;
pub const LR_DOOR_KEY_FLAG: u32 = 0x0013_72CC;
pub const LR_DOOR_BOSS_FLAG: u32 = 0x0017_3834;
// GrantItem's return address in ObjGetItem, which ignores its result.
pub const LR_OBJ_GET_ITEM_GRANT: u32 = 0x0028_EE1C;
// The key spends' return addresses in MojDoorKey and MojDoorBoss.
pub const LR_DOOR_KEY_SPEND: u32 = 0x0013_732C;
pub const LR_DOOR_BOSS_SPEND: u32 = 0x0017_3894;
pub const SET_AGAIN_GRANT_WINDOW: u32 = 180;
pub const SET_AGAIN_SPEND_WINDOW: u32 = 1;
const SLOT_SWORD: u8 = 0x00;
const SLOT_SHIELD: u8 = 0x01;
const SLOT_BOW_OF_LIGHT: u8 = 0x05;
const SLOT_LANTERN: u8 = 0x0C;
const SLOT_NET: u8 = 0x0D;
const SLOT_HINT_GLASSES: u8 = 0x0E;
const SLOT_BELL: u8 = 0x0F;
const SLOT_BRACELET: u8 = 0x17;
const SLOT_POUCH: u8 = 0x27;
const SLOT_STAMINA_SCROLL: u8 = 0x26;
const SLOT_SWORD_PKG: u8 = 0x24;
const SLOT_SPIN_ATTACK: u8 = 0x2C;
const NONE_U32: u32 = u32::MAX;
const MAX_SNAPSHOT_SOURCES: usize = 2048;
pub const SNAPSHOT_MAX_BYTES: usize = 128 * 1024;
const SNAPSHOT_MAGIC: &[u8; 4] = b"PSN1";
const SNAPSHOT_VERSION_V1: u32 = 1;
const SNAPSHOT_VERSION: u32 = 2;
const SNAPSHOT_HEADER_SIZE: usize = 16;
const MAX_INCLUDED_CURSORS: usize = 64;
const MAX_SNAPSHOT_CURSORS: usize = 128;
const SNAPSHOT_QUEUE_FEED_LIMIT: usize = 512;
const SNAPSHOT_PENDING_CAP: usize = 32_768;

const PTR_COURSE_MGR: u32 = 0x0070_C8E0;
const PTR_EVENT_MGR: u32 = 0x0070_B728;
const EVENT_REMAP: u32 = 0x0069_BC52;
const OFF_INVENTORY: u32 = 0x40C;
const INV_SLOTS: u32 = 0x28;
const INV_BOTTLES: u32 = 0x70;
const INV_MAIAMAI_FOUND: u32 = 0xFC;
const COURSE_BLOCKS: u32 = 0x44;
const COURSE_BLOCK_SIZE: u32 = 0x16C;
const COURSE_FLAG3_OFFSET: u32 = 0x11C;

pub fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = !0u32;
    for &byte in bytes {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
        }
    }
    !crc
}

const _: () = assert!(crate::albw_world::COOP_WORLD_BLOCK + 4 <= COOP_WALL_BLOCK);
const _: () = assert!(crate::albw_wall::COOP_WALL_BLOCK == COOP_WALL_BLOCK);
const _: () = assert!(COOP_WALL_BLOCK == 0x007A_FF80);
const _: () = assert!(COOP_ENEMY_BLOCK_RESERVED == 0x007A_FF84);
const _: () = assert!(COOP_PROG_BLOCK == 0x007A_FF88);
const _: () = assert!(COOP_WALL_BLOCK + 4 <= COOP_ENEMY_BLOCK_RESERVED);
const _: () = assert!(COOP_ENEMY_BLOCK_RESERVED + 4 <= COOP_PROG_BLOCK);
const _: () = assert!(COOP_PROG_BLOCK + 4 <= 0x007B_0000);

const _: () = assert!(PRG_MAGIC + 8 <= PRG_VERSION);
const _: () = assert!(PRG_VERSION + 4 <= PRG_ENABLED);
const _: () = assert!(PRG_ENABLED + 4 <= PRG_REPLAYING_HB);
const _: () = assert!(PRG_REPLAYING_HB + 4 <= PRG_GIVING_HB);
const _: () = assert!(PRG_GIVING_HB + 4 <= PRG_HOOK_HB);
const _: () = assert!(PRG_HOOK_HB + 4 <= PROG_HEADER_END);
const _: () = assert!(PROG_HEADER_END <= PRG_COUNTERS);
const _: () = assert!(PRG_COUNTERS + PRG_COUNTER_COUNT * 4 <= PRG_COUNTERS_END);
const _: () = assert!(PRG_COUNTERS_END <= PRG_HEADS_START);
const _: () = assert!(PRG_CAP_HEAD + 4 <= PRG_CAP_READ);
const _: () = assert!(PRG_CAP_READ + 4 <= PRG_CMD_WRITTEN);
const _: () = assert!(PRG_CMD_WRITTEN + 4 <= PRG_CMD_DONE);
const _: () = assert!(PRG_CMD_DONE + 4 <= PRG_LAST_FLAG_COURSE);
const _: () = assert!(PRG_LAST_FLAG_COURSE + 4 <= PRG_LAST_FLAG_KIND);
const _: () = assert!(PRG_LAST_FLAG_KIND + 4 <= PRG_LAST_FLAG_INDEX);
const _: () = assert!(PRG_LAST_FLAG_INDEX + 4 <= PRG_LAST_FLAG_HB);
const _: () = assert!(PRG_LAST_FLAG_HB + 4 <= PRG_LAST_FLAG_STAGE);
const _: () = assert!(PRG_LAST_FLAG_STAGE + 4 <= PRG_SET_AGAIN_COURSE);
const _: () = assert!(PRG_SET_AGAIN_COURSE + 4 <= PRG_SET_AGAIN_INDEX);
const _: () = assert!(PRG_SET_AGAIN_INDEX + 4 <= PRG_SET_AGAIN_HB);
const _: () = assert!(PRG_SET_AGAIN_HB + 4 <= PRG_SET_AGAIN_LR);
const _: () = assert!(PRG_SET_AGAIN_LR + 4 <= PRG_LAST_FLAG_LR);
const _: () = assert!(PRG_LAST_FLAG_LR + 4 <= PRG_SUPPRESS_RECLAIM);
const _: () = assert!(PRG_SUPPRESS_RECLAIM + 4 <= PRG_CMD_ACTIVE_SEQ);
const _: () = assert!(PRG_CMD_ACTIVE_SEQ + 4 <= PRG_RESOURCES && PRG_RESOURCES + 4 <= PRG_HEADS_END);
const _: () = assert!(PRG_HEADS_END <= PRG_CAP_BASE);
const _: () = assert!(PRG_CAP_CAP.is_power_of_two());
const _: () = assert!(PRG_CAP_BASE + PRG_CAP_CAP * PRG_CAP_SIZE <= PRG_CMD_BASE);
const _: () = assert!(PRG_CMD_CAP.is_power_of_two());
const _: () = assert!(PRG_CMD_BASE + PRG_CMD_CAP * PRG_CMD_SIZE <= PROG_FREE_START);
const _: () = assert!(PROG_FREE_START == PROG_WIPE);
const _: () = assert!(PROG_FREE_START <= PROG_SIZE);

const _: () = assert!(CAP_SEQ + 4 <= CAP_TYPE);
const _: () = assert!(CAP_TYPE + 4 <= CAP_A);
const _: () = assert!(CAP_A + 4 <= CAP_B);
const _: () = assert!(CAP_B + 4 <= CAP_C);
const _: () = assert!(CAP_C + 4 <= CAP_COURSE);
const _: () = assert!(CAP_COURSE + 4 <= CAP_STAGE);
const _: () = assert!(CAP_STAGE + 4 <= CAP_CALLER_LR);
const _: () = assert!(CAP_CALLER_LR + 4 <= PRG_CAP_SIZE);

const _: () = assert!(CMD_SEQ + 4 <= CMD_OP);
const _: () = assert!(CMD_OP + 4 <= CMD_A);
const _: () = assert!(CMD_A + 4 <= CMD_B);
const _: () = assert!(CMD_B + 4 <= CMD_C);
const _: () = assert!(CMD_C + 4 <= CMD_D);
const _: () = assert!(CMD_D + 4 <= CMD_E);
const _: () = assert!(CMD_E + 4 <= CMD_RESULT);
const _: () = assert!(CMD_RESULT + 4 <= CMD_RESERVED_END);
const _: () = assert!(CMD_RESERVED_END == PRG_CMD_SIZE);

const _: () = assert!(EVENT_FLAG_MAX < EVENT_BITS);
const _: () = assert!(HEART_MIN < HEART_MAX);
const _: () = assert!(HEART_MAX % HEART_PIECES_PER_CONTAINER == 0);
const _: () = assert!((BOTTLE_SLOT_END - BOTTLE_SLOT_START + 1) as usize == BOTTLE_COUNT);

/// Canonical source flag used to deduplicate chest opens and door spends.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct SourceKey {
    pub course: u8,
    pub flag_kind: u8,
    pub flag_index: u16,
}

impl SourceKey {
    pub fn sane(&self) -> bool {
        self.course < COURSE_CAP && flag_bounds_sane(self.flag_kind, self.flag_index)
    }
}

/// Two competing chest/source claims resolved deterministically by (seq, sender).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChestClaim {
    pub sender: u32,
    pub seq: u32,
    pub source: SourceKey,
}

pub fn arbitrate_chest_claim(a: ChestClaim, b: ChestClaim) -> ChestClaim {
    if (a.seq, a.sender) <= (b.seq, b.sender) { a } else { b }
}

/// The C hooks' rule once 0x004AD9C0 has seen a chest or locked door set a flag that was
/// already set (another player opened it while it still looked shut here): the next
/// GrantItem from ObjGetItem gives nothing, and the door's key spend costs nothing.
/// `mark_hb` is 0 when no mark is pending; the hook clears it once it has skipped.
pub fn set_again_skips(hb: u32, mark_hb: u32, mark_lr: u32, call_lr: u32) -> bool {
    if mark_hb == 0 {
        return false;
    }
    let age = hb.wrapping_sub(mark_hb);
    match (mark_lr, call_lr & !1) {
        (LR_CHEST_OPEN_FLAG, LR_OBJ_GET_ITEM_GRANT) => age <= SET_AGAIN_GRANT_WINDOW,
        (LR_DOOR_KEY_FLAG, LR_DOOR_KEY_SPEND) | (LR_DOOR_BOSS_FLAG, LR_DOOR_BOSS_SPEND) => age <= SET_AGAIN_SPEND_WINDOW,
        _ => false,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum BottleAction {
    Empty,
    Letter,
    MilkUpgrade,
    ClearQuest,
}

impl BottleAction {
    fn from_code(code: u8) -> Option<Self> {
        match code {
            BOTTLE_ACTION_EMPTY => Some(Self::Empty),
            BOTTLE_ACTION_LETTER => Some(Self::Letter),
            BOTTLE_ACTION_MILK_UPGRADE => Some(Self::MilkUpgrade),
            BOTTLE_ACTION_CLEAR_QUEST => Some(Self::ClearQuest),
            _ => None,
        }
    }

    fn code(self) -> u8 {
        match self {
            Self::Empty => BOTTLE_ACTION_EMPTY,
            Self::Letter => BOTTLE_ACTION_LETTER,
            Self::MilkUpgrade => BOTTLE_ACTION_MILK_UPGRADE,
            Self::ClearQuest => BOTTLE_ACTION_CLEAR_QUEST,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, Default)]
pub enum BottleQuestState {
    #[default]
    None,
    Letter,
    PremiumMilk,
    TurnedIn,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, Default)]
pub enum QuestStep {
    #[default]
    Unobtained,
    Held,
    TurnedIn,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ProgChange {
    Flag { course: u8, stage: u32, kind: u8, index: u16, value: bool },
    GrantItem { item_id: u16, origin_course: u8, source: Option<SourceKey> },
    Slot { slot: u8, level: u32, stamina_scroll: bool },
    DoorSpend { course: u8, is_boss: bool, door: SourceKey },
    Heart { container: bool, source: Option<SourceKey> },
    MaiamaiAdd { source: Option<SourceKey> },
    MaiamaiSpend { count: u8 },
    Bottle { action: BottleAction, source: Option<SourceKey> },
    SwordPkgClear,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ProgEvent {
    pub sender: u32,
    pub id: u32,
    pub change: ProgChange,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ReplayOp {
    SetFlag { kind: u8, index: u16, value: bool, course: u8, stage: u32 },
    SetEvent { flag: u16, value: bool, notify_world: bool },
    GrantItem { item_id: u16, origin_course: u8, refresh_hud: bool },
    SetSlot { slot: u8, level: u32, mode: u8, refresh_hud: bool },
    KeyRefund { course: u8, is_boss: bool },
    HeartAdd { kind: u8, max_health: u8, heart_pieces: u8, heal_if_alive: bool },
    MaiamaiSync { set_abs: bool, total: u8, unspent: u8 },
    BottleQuest { action: u8, target_content: u8, refresh_hud: bool },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RawCapEntry {
    pub seq: u32,
    pub cap_type: u32,
    pub a: u32,
    pub b: u32,
    pub c: u32,
    pub course: u32,
    pub stage: u32,
    pub caller_lr: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RawCmdEntry {
    pub seq: u32,
    pub op: u32,
    pub a: u32,
    pub b: u32,
    pub c: u32,
    pub d: u32,
    pub e: u32,
    pub result: u32,
}

fn read_le_u32(bytes: &[u8], off: usize) -> Option<u32> {
    let slice = bytes.get(off..off + 4)?;
    let arr: [u8; 4] = slice.try_into().ok()?;
    Some(u32::from_le_bytes(arr))
}

fn write_le_u32(dst: &mut [u8], off: usize, value: u32) -> Option<()> {
    let slice = dst.get_mut(off..off + 4)?;
    slice.copy_from_slice(&value.to_le_bytes());
    Some(())
}

pub fn flag_bounds_sane(kind: u8, index: u16) -> bool {
    match kind {
        1 => (1..KIND1_BITS).contains(&index),
        2 => (1..KIND2_BITS).contains(&index),
        3 => index < KIND3_BITS,
        4 => (1..=EVENT_FLAG_MAX).contains(&index),
        _ => false,
    }
}

pub fn is_local_event_flag(flag: u16) -> bool {
    LOCAL_EVENT_FLAGS.contains(&flag)
}

pub fn slot_max_level(slot: u8) -> Option<u32> {
    match slot {
        SLOT_SWORD => Some(5),
        SLOT_SHIELD => Some(3),
        2..=4 | 6..=11 => Some(RAVIO_LEVEL_MAX),
        SLOT_LANTERN | SLOT_NET => Some(3),
        SLOT_HINT_GLASSES | SLOT_BELL => Some(2),
        0x17..=0x1D => Some(2),
        0x1E => Some(3),
        0x1F => Some(4),
        0x20 | 0x21 => Some(2),
        SLOT_SWORD_PKG => Some(2),
        SLOT_STAMINA_SCROLL | SLOT_POUCH => Some(2),
        0x28..=0x2B => Some(2),
        SLOT_SPIN_ATTACK => Some(3),
        // Excludes Bow of Light (0x05), consumable fruits (0x10..0x11), bottles (0x12..0x16), and unused slots.
        _ => None,
    }
}

fn slot_has_hud_refresh(slot: u8) -> bool {
    matches!(slot, SLOT_SWORD | 0x02..=0x04 | 0x06..=0x0F | SLOT_POUCH)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum GrantAction {
    Compass,
    HeartContainer,
    HeartPiece,
    EmptyBottle,
    Maiamai,
    MessageBottle,
    MilkUpgrade,
    SwordLv1,
    MasterOre(u8),
    StaminaScroll,
    Slot { slot: u8, level: u32, refresh_hud: bool },
}

fn classify_grant_item(item_id: u16) -> Option<GrantAction> {
    if item_id >= GRANT_ITEM_COUNT
        || RUPEE_IDS_EXCLUDED.contains(&item_id)
        || WORLD_ITEMS_EXCLUDED.contains(&item_id)
        || KEY_ITEMS_LOCAL.contains(&item_id)
    {
        return None;
    }
    match item_id {
        0x03 => Some(GrantAction::Compass),
        0x04 => Some(GrantAction::HeartContainer),
        0x08 => Some(GrantAction::HeartPiece),
        0x09 => Some(GrantAction::Slot { slot: 0x09, level: 2, refresh_hud: true }),
        0x0A => Some(GrantAction::Slot { slot: 0x07, level: 2, refresh_hud: true }),
        0x0B => Some(GrantAction::Slot { slot: 0x0A, level: 2, refresh_hud: true }),
        0x0C => Some(GrantAction::Slot { slot: 0x02, level: 2, refresh_hud: true }),
        0x0D => Some(GrantAction::Slot { slot: 0x08, level: 2, refresh_hud: true }),
        0x0E => Some(GrantAction::Slot { slot: 0x0B, level: 2, refresh_hud: true }),
        0x0F => Some(GrantAction::Slot { slot: 0x03, level: 2, refresh_hud: true }),
        0x10 => Some(GrantAction::Slot { slot: 0x06, level: 2, refresh_hud: true }),
        0x11 => Some(GrantAction::Slot { slot: 0x04, level: 2, refresh_hud: true }),
        0x12 | 0x29 => Some(GrantAction::Slot { slot: SLOT_SHIELD, level: 2, refresh_hud: false }),
        0x13 => Some(GrantAction::EmptyBottle),
        0x16 => Some(GrantAction::Slot { slot: 0x1D, level: 2, refresh_hud: false }),
        0x17 => Some(GrantAction::Slot { slot: 0x19, level: 2, refresh_hud: false }),
        0x18 => Some(GrantAction::Slot { slot: 0x18, level: 2, refresh_hud: false }),
        0x19 => Some(GrantAction::Slot { slot: 0x1A, level: 2, refresh_hud: false }),
        0x1A => Some(GrantAction::Slot { slot: SLOT_LANTERN, level: 2, refresh_hud: true }),
        0x1B => Some(GrantAction::SwordLv1),
        0x1C => Some(GrantAction::Slot { slot: SLOT_SWORD, level: 3, refresh_hud: true }),
        0x1D => Some(GrantAction::Slot { slot: SLOT_SWORD, level: 4, refresh_hud: true }),
        0x1E => Some(GrantAction::Slot { slot: SLOT_SWORD, level: 5, refresh_hud: true }),
        0x1F => Some(GrantAction::Slot { slot: 0x1C, level: 2, refresh_hud: false }),
        0x20 => Some(GrantAction::Slot { slot: 0x09, level: 1, refresh_hud: true }),
        0x21 => Some(GrantAction::Slot { slot: 0x07, level: 1, refresh_hud: true }),
        0x22 => Some(GrantAction::Slot { slot: 0x0A, level: 1, refresh_hud: true }),
        0x23 => Some(GrantAction::Slot { slot: 0x02, level: 1, refresh_hud: true }),
        0x24 => Some(GrantAction::Slot { slot: 0x08, level: 1, refresh_hud: true }),
        0x25 => Some(GrantAction::Slot { slot: 0x0B, level: 1, refresh_hud: true }),
        0x26 => Some(GrantAction::Slot { slot: 0x03, level: 1, refresh_hud: true }),
        0x27 => Some(GrantAction::Slot { slot: 0x06, level: 1, refresh_hud: true }),
        0x28 => Some(GrantAction::Slot { slot: 0x04, level: 1, refresh_hud: true }),
        0x2A => Some(GrantAction::Slot { slot: SLOT_BRACELET, level: 2, refresh_hud: false }),
        0x2C => Some(GrantAction::Slot { slot: SLOT_BELL, level: 2, refresh_hud: true }),
        0x2F => Some(GrantAction::Slot { slot: 0x1E, level: 2, refresh_hud: false }),
        0x30 => Some(GrantAction::Slot { slot: SLOT_NET, level: 2, refresh_hud: true }),
        0x31 => Some(GrantAction::Slot { slot: 0x1E, level: 3, refresh_hud: false }),
        0x32 => Some(GrantAction::Maiamai),
        0x33 => Some(GrantAction::Slot { slot: 0x21, level: 2, refresh_hud: false }),
        0x35 => Some(GrantAction::Slot { slot: SLOT_HINT_GLASSES, level: 2, refresh_hud: true }),
        0x3D => Some(GrantAction::Slot { slot: SLOT_SWORD_PKG, level: 2, refresh_hud: false }),
        0x3E => Some(GrantAction::Slot { slot: 0x1B, level: 2, refresh_hud: false }),
        0x3F => Some(GrantAction::Slot { slot: 0x1F, level: 3, refresh_hud: false }),
        0x40 => Some(GrantAction::Slot { slot: 0x1F, level: 4, refresh_hud: false }),
        0x41 => Some(GrantAction::Slot { slot: SLOT_SHIELD, level: 3, refresh_hud: false }),
        0x42 => Some(GrantAction::MasterOre(0x29)),
        0x43 => Some(GrantAction::MasterOre(0x28)),
        0x44 => Some(GrantAction::MasterOre(0x2B)),
        0x45 => Some(GrantAction::StaminaScroll),
        0x46 => Some(GrantAction::Slot { slot: SLOT_POUCH, level: 2, refresh_hud: true }),
        0x47 => Some(GrantAction::Slot { slot: 0x20, level: 2, refresh_hud: false }),
        0x48 => Some(GrantAction::MasterOre(0x2A)),
        0x49 => Some(GrantAction::MessageBottle),
        0x4A => Some(GrantAction::MilkUpgrade),
        0x4D => Some(GrantAction::Slot { slot: 0x09, level: 3, refresh_hud: true }),
        0x4E => Some(GrantAction::Slot { slot: 0x07, level: 3, refresh_hud: true }),
        0x4F => Some(GrantAction::Slot { slot: 0x0A, level: 3, refresh_hud: true }),
        0x50 => Some(GrantAction::Slot { slot: 0x02, level: 3, refresh_hud: true }),
        0x51 => Some(GrantAction::Slot { slot: 0x08, level: 3, refresh_hud: true }),
        0x52 => Some(GrantAction::Slot { slot: 0x0B, level: 3, refresh_hud: true }),
        0x53 => Some(GrantAction::Slot { slot: 0x03, level: 3, refresh_hud: true }),
        0x54 => Some(GrantAction::Slot { slot: 0x06, level: 3, refresh_hud: true }),
        0x55 => Some(GrantAction::Slot { slot: 0x04, level: 3, refresh_hud: true }),
        0x56 => Some(GrantAction::Slot { slot: SLOT_SPIN_ATTACK, level: 3, refresh_hud: false }),
        0x58 => Some(GrantAction::Slot { slot: SLOT_LANTERN, level: 3, refresh_hud: true }),
        0x59 => Some(GrantAction::Slot { slot: SLOT_NET, level: 3, refresh_hud: true }),
        0x5F => Some(GrantAction::Slot { slot: 0x07, level: 1, refresh_hud: false }),
        _ => None,
    }
}

impl ProgChange {
    pub fn sane(&self) -> bool {
        match *self {
            Self::Flag { course, stage, kind, index, .. } => {
                if kind == 0 || kind > 4 || course >= COURSE_CAP || !flag_bounds_sane(kind, index) {
                    return false;
                }
                if kind == 1 && stage == NONE_U32 {
                    return false;
                }
                if kind == 4 && is_local_event_flag(index) {
                    return false;
                }
                true
            }
            Self::GrantItem { item_id, origin_course, source } => {
                origin_course < COURSE_CAP && classify_grant_item(item_id).is_some() && source.is_none_or(|s| s.sane())
            }
            Self::Slot { slot, level, stamina_scroll } => {
                let Some(max) = slot_max_level(slot) else { return false };
                level <= max && (!stamina_scroll || (slot == SLOT_STAMINA_SCROLL && level == 2))
            }
            Self::DoorSpend { course, door, .. } => course < COURSE_CAP && door.sane() && door.course == course && door.flag_kind == 3,
            Self::Heart { source, .. } | Self::MaiamaiAdd { source } | Self::Bottle { source, .. } => {
                source.is_none_or(|s| s.sane())
            }
            Self::MaiamaiSpend { count } => (1..=MAIAMAI_MAX).contains(&count),
            Self::SwordPkgClear => true,
        }
    }
}

impl ProgEvent {
    pub fn sane(&self) -> bool {
        self.id != 0 && self.change.sane()
    }

    pub fn encode(&self) -> Option<Vec<u8>> {
        self.sane().then(|| postcard::to_allocvec(self).ok()).flatten()
    }

    pub fn decode(bytes: &[u8]) -> Option<Self> {
        let event: Self = postcard::from_bytes(bytes).ok()?;
        event.sane().then_some(event)
    }
}

impl ReplayOp {
    pub fn sane(&self) -> bool {
        match *self {
            Self::SetFlag { kind, index, course, stage, .. } => {
                (1..=3).contains(&kind) && course < COURSE_CAP && flag_bounds_sane(kind, index) && (kind != 1 || stage != NONE_U32)
            }
            Self::SetEvent { flag, .. } => (1..=EVENT_FLAG_MAX).contains(&flag) && !is_local_event_flag(flag),
            Self::GrantItem { item_id, origin_course, .. } => origin_course < COURSE_CAP && classify_grant_item(item_id).is_some(),
            Self::SetSlot { slot, level, mode, .. } => {
                if mode == SLOT_MODE_RECLAIM_RENTED {
                    return RAVIO_SLOTS.contains(&slot) && level == 0;
                }
                let Some(max) = slot_max_level(slot) else { return false };
                level <= max && mode <= SLOT_MODE_STAMINA_SCROLL && (mode != SLOT_MODE_STAMINA_SCROLL || (slot == SLOT_STAMINA_SCROLL && level == 2))
            }
            Self::KeyRefund { course, .. } => course < COURSE_CAP,
            Self::HeartAdd { kind, max_health, heart_pieces, .. } => {
                kind <= HEART_KIND_SET_ABS
                    && (kind != HEART_KIND_SET_ABS
                        || ((HEART_MIN..=HEART_MAX).contains(&max_health)
                            && (max_health & 3) == 0
                            && heart_pieces < HEART_PIECES_PER_CONTAINER
                            && max_health + heart_pieces <= HEART_MAX))
            }
            Self::MaiamaiSync { set_abs, total, unspent } => !set_abs || (unspent <= total && total <= MAIAMAI_MAX),
            Self::BottleQuest { action, target_content, .. } => BottleAction::from_code(action).is_some() && target_content <= BOTTLE_CONTENT_MAX,
        }
    }

    pub fn to_raw_cmd(&self, seq: u32) -> RawCmdEntry {
        match *self {
            Self::SetFlag { kind, index, value, course, stage } => RawCmdEntry {
                seq,
                op: OP_SET_FLAG,
                a: kind as u32,
                b: index as u32,
                c: value as u32,
                d: course as u32,
                e: stage,
                result: CMD_PENDING,
            },
            Self::SetEvent { flag, value, notify_world } => RawCmdEntry {
                seq,
                op: OP_SET_EVENT,
                a: flag as u32,
                b: value as u32,
                c: notify_world as u32,
                d: 0,
                e: 0,
                result: CMD_PENDING,
            },
            Self::GrantItem { item_id, origin_course, refresh_hud } => RawCmdEntry {
                seq,
                op: OP_GRANT_ITEM,
                a: item_id as u32,
                b: origin_course as u32,
                c: refresh_hud as u32,
                d: 0,
                e: 0,
                result: CMD_PENDING,
            },
            Self::SetSlot { slot, level, mode, refresh_hud } => RawCmdEntry {
                seq,
                op: OP_SET_SLOT,
                a: slot as u32,
                b: level,
                c: mode as u32,
                d: refresh_hud as u32,
                e: 0,
                result: CMD_PENDING,
            },
            Self::KeyRefund { course, is_boss } => RawCmdEntry {
                seq,
                op: OP_KEY_REFUND,
                a: course as u32,
                b: is_boss as u32,
                c: 0,
                d: 0,
                e: 0,
                result: CMD_PENDING,
            },
            Self::HeartAdd { kind, max_health, heart_pieces, heal_if_alive } => RawCmdEntry {
                seq,
                op: OP_HEART_ADD,
                a: kind as u32,
                b: max_health as u32,
                c: heart_pieces as u32,
                d: heal_if_alive as u32,
                e: 0,
                result: CMD_PENDING,
            },
            Self::MaiamaiSync { set_abs, total, unspent } => RawCmdEntry {
                seq,
                op: OP_MAIAMAI_SYNC,
                a: set_abs as u32,
                b: total as u32,
                c: unspent as u32,
                d: 0,
                e: 0,
                result: CMD_PENDING,
            },
            Self::BottleQuest { action, target_content, refresh_hud } => RawCmdEntry {
                seq,
                op: OP_BOTTLE_QUEST,
                a: action as u32,
                b: target_content as u32,
                c: refresh_hud as u32,
                d: 0,
                e: 0,
                result: CMD_PENDING,
            },
        }
    }
}

impl RawCapEntry {
    pub fn sane(&self) -> bool {
        if self.seq == 0 {
            return false;
        }
        match self.cap_type {
            CAP_TYPE_FLAG => {
                let Ok(kind) = u8::try_from(self.a) else { return false };
                let Ok(index) = u16::try_from(self.b) else { return false };
                if kind == 0 || kind > 4 || self.c > 1 || !flag_bounds_sane(kind, index) {
                    return false;
                }
                if kind == 4 {
                    self.course < COURSE_CAP as u32 || self.course == NONE_U32
                } else {
                    self.course < COURSE_CAP as u32 && (kind != 1 || self.stage != NONE_U32)
                }
            }
            CAP_TYPE_GRANT => {
                let course_ok = self.course < COURSE_CAP as u32 || self.course == NONE_U32;
                let has_src = (self.c & 1) != 0;
                let src_ok = if has_src {
                    self.course < COURSE_CAP as u32
                        && u8::try_from(self.b >> 16).is_ok_and(|k| flag_bounds_sane(k, (self.b & 0xFFFF) as u16))
                } else {
                    true
                };
                self.a < GRANT_ITEM_COUNT as u32 && course_ok && src_ok
            }
            CAP_TYPE_SLOT => {
                let Ok(slot) = u8::try_from(self.a) else { return false };
                // a bottle slot is 2 while held, its content is kept at inv + 0xDC
                let max = match slot {
                    BOTTLE_SLOT_START..=BOTTLE_SLOT_END => Some(2),
                    _ => slot_max_level(slot),
                };
                let Some(max) = max else { return false };
                self.b <= max && self.c <= max
            }
            CAP_TYPE_SHOP => self.caller_lr == 0x0031_20fc
                && matches!(self.a, 0x09..=0x11 | 0x20..=0x28)
                && (1..=9999).contains(&self.b),
            CAP_TYPE_KEY => match self.a {
                CAP_KEY_SMALL_SPEND | CAP_KEY_BOSS_SPEND => {
                    let most = u32::from(if self.a == CAP_KEY_BOSS_SPEND { BOSS_KEY_MAX } else { SMALL_KEY_MAX });
                    self.course < COURSE_CAP as u32 && self.b >> 16 == 3 && flag_bounds_sane(3, (self.b & 0xFFFF) as u16) && (1..=most).contains(&self.c)
                }
                CAP_KEY_MAIAMAI_ADD => self.c <= MAIAMAI_MAX as u32,
                CAP_KEY_MAIAMAI_SPEND => (1..=MAIAMAI_MAX as u32).contains(&self.b) && self.c <= MAIAMAI_MAX as u32,
                CAP_KEY_HEART_PIECE_ADD | CAP_KEY_HEART_CONTAINER_ADD => true,
                CAP_KEY_BOTTLE_EMPTY_ADD | CAP_KEY_BOTTLE_LETTER | CAP_KEY_BOTTLE_MILK_UPGRADE | CAP_KEY_BOTTLE_MILK_CLEAR | CAP_KEY_SWORD_PKG_CLEAR => true,
                _ => false,
            },
            _ => false,
        }
    }

    pub fn encode(&self) -> [u8; PRG_CAP_SIZE] {
        let mut out = [0u8; PRG_CAP_SIZE];
        let _ = self.encode_into(&mut out);
        out
    }

    pub fn encode_into(&self, dst: &mut [u8]) -> Option<usize> {
        if dst.len() < PRG_CAP_SIZE {
            return None;
        }
        write_le_u32(dst, CAP_SEQ, self.seq)?;
        write_le_u32(dst, CAP_TYPE, self.cap_type)?;
        write_le_u32(dst, CAP_A, self.a)?;
        write_le_u32(dst, CAP_B, self.b)?;
        write_le_u32(dst, CAP_C, self.c)?;
        write_le_u32(dst, CAP_COURSE, self.course)?;
        write_le_u32(dst, CAP_STAGE, self.stage)?;
        write_le_u32(dst, CAP_CALLER_LR, self.caller_lr)?;
        Some(PRG_CAP_SIZE)
    }

    pub fn decode(bytes: &[u8]) -> Option<Self> {
        if bytes.len() < PRG_CAP_SIZE {
            return None;
        }
        let entry = Self {
            seq: read_le_u32(bytes, CAP_SEQ)?,
            cap_type: read_le_u32(bytes, CAP_TYPE)?,
            a: read_le_u32(bytes, CAP_A)?,
            b: read_le_u32(bytes, CAP_B)?,
            c: read_le_u32(bytes, CAP_C)?,
            course: read_le_u32(bytes, CAP_COURSE)?,
            stage: read_le_u32(bytes, CAP_STAGE)?,
            caller_lr: read_le_u32(bytes, CAP_CALLER_LR)?,
        };
        entry.sane().then_some(entry)
    }

    pub fn to_ravio_reclaim(&self) -> Option<u8> {
        if !self.sane() || self.cap_type != CAP_TYPE_SLOT {
            return None;
        }
        let slot = self.a as u8;
        let lr = self.caller_lr & !1;
        (lr == LR_RAVIO_RECLAIM && RAVIO_SLOTS.contains(&slot) && self.c == 1 && self.b == 0).then_some(slot)
    }

    pub fn to_change(&self) -> Option<ProgChange> {
        if !self.sane() {
            return None;
        }
        let change = match self.cap_type {
            CAP_TYPE_FLAG => {
                let kind = self.a as u8;
                let course = if kind == 4 && self.course == NONE_U32 { 0 } else { self.course as u8 };
                ProgChange::Flag { course, stage: self.stage, kind, index: self.b as u16, value: self.c != 0 }
            }
            CAP_TYPE_GRANT => {
                let origin_course = if self.course < COURSE_CAP as u32 { self.course as u8 } else { 0 };
                let source = ((self.c & 1) != 0).then(|| SourceKey {
                    course: origin_course,
                    flag_kind: (self.b >> 16) as u8,
                    flag_index: (self.b & 0xFFFF) as u16,
                });
                ProgChange::GrantItem { item_id: self.a as u16, origin_course, source }
            }
            CAP_TYPE_SLOT => {
                let slot = self.a as u8;
                let level = self.b;
                let before = self.c;
                let lr = self.caller_lr & !1;
                if RAVIO_SLOTS.contains(&slot) && (level < before || lr == LR_RAVIO_RECLAIM) {
                    return None;
                }
                if (BOTTLE_SLOT_START..=BOTTLE_SLOT_END).contains(&slot) {
                    if level == 0 && lr == LR_MILK_TURNIN {
                        return Some(ProgChange::Bottle { action: BottleAction::ClearQuest, source: None });
                    }
                    return None;
                }
                if slot == SLOT_SWORD_PKG && (level == 0 || lr == LR_SWORD_PKG_TURNIN) {
                    ProgChange::SwordPkgClear
                } else if slot == SLOT_STAMINA_SCROLL && level == 2 {
                    ProgChange::Slot { slot, level, stamina_scroll: true }
                } else {
                    ProgChange::Slot { slot, level, stamina_scroll: false }
                }
            }
            CAP_TYPE_KEY => {
                let course = if self.course < COURSE_CAP as u32 { self.course as u8 } else { 0 };
                match self.a {
                    CAP_KEY_SMALL_SPEND | CAP_KEY_BOSS_SPEND => ProgChange::DoorSpend {
                        course,
                        is_boss: self.a == CAP_KEY_BOSS_SPEND,
                        door: SourceKey { course, flag_kind: 3, flag_index: (self.b & 0xFFFF) as u16 },
                    },
                    CAP_KEY_MAIAMAI_ADD => ProgChange::MaiamaiAdd { source: None },
                    CAP_KEY_MAIAMAI_SPEND => ProgChange::MaiamaiSpend { count: self.b as u8 },
                    CAP_KEY_HEART_PIECE_ADD => ProgChange::Heart { container: false, source: None },
                    CAP_KEY_HEART_CONTAINER_ADD => ProgChange::Heart { container: true, source: None },
                    CAP_KEY_BOTTLE_EMPTY_ADD => ProgChange::Bottle { action: BottleAction::Empty, source: None },
                    CAP_KEY_BOTTLE_LETTER => ProgChange::Bottle { action: BottleAction::Letter, source: None },
                    CAP_KEY_BOTTLE_MILK_UPGRADE => ProgChange::Bottle { action: BottleAction::MilkUpgrade, source: None },
                    CAP_KEY_BOTTLE_MILK_CLEAR => ProgChange::Bottle { action: BottleAction::ClearQuest, source: None },
                    CAP_KEY_SWORD_PKG_CLEAR => ProgChange::SwordPkgClear,
                    _ => return None,
                }
            }
            _ => return None,
        };
        change.sane().then_some(change)
    }
}

impl RawCmdEntry {
    pub fn sane(&self) -> bool {
        self.seq != 0 && self.result <= CMD_IN_PROGRESS && self.to_replay_op().is_some()
    }

    pub fn to_replay_op(&self) -> Option<ReplayOp> {
        let op = match self.op {
            OP_SET_FLAG => ReplayOp::SetFlag {
                kind: u8::try_from(self.a).ok()?,
                index: u16::try_from(self.b).ok()?,
                value: match self.c {
                    0 => false,
                    1 => true,
                    _ => return None,
                },
                course: u8::try_from(self.d).ok()?,
                stage: self.e,
            },
            OP_SET_EVENT => ReplayOp::SetEvent {
                flag: u16::try_from(self.a).ok()?,
                value: match self.b {
                    0 => false,
                    1 => true,
                    _ => return None,
                },
                notify_world: match self.c {
                    0 => false,
                    1 => true,
                    _ => return None,
                },
            },
            OP_GRANT_ITEM => ReplayOp::GrantItem {
                item_id: u16::try_from(self.a).ok()?,
                origin_course: u8::try_from(self.b).ok()?,
                refresh_hud: match self.c {
                    0 => false,
                    1 => true,
                    _ => return None,
                },
            },
            OP_SET_SLOT => ReplayOp::SetSlot {
                slot: u8::try_from(self.a).ok()?,
                level: self.b,
                mode: u8::try_from(self.c).ok()?,
                refresh_hud: match self.d {
                    0 => false,
                    1 => true,
                    _ => return None,
                },
            },
            OP_KEY_REFUND => ReplayOp::KeyRefund {
                course: u8::try_from(self.a).ok()?,
                is_boss: match self.b {
                    0 => false,
                    1 => true,
                    _ => return None,
                },
            },
            OP_HEART_ADD => ReplayOp::HeartAdd {
                kind: u8::try_from(self.a).ok()?,
                max_health: u8::try_from(self.b).ok()?,
                heart_pieces: u8::try_from(self.c).ok()?,
                heal_if_alive: match self.d {
                    0 => false,
                    1 => true,
                    _ => return None,
                },
            },
            OP_MAIAMAI_SYNC => ReplayOp::MaiamaiSync {
                set_abs: match self.a {
                    0 => false,
                    1 => true,
                    _ => return None,
                },
                total: u8::try_from(self.b).ok()?,
                unspent: u8::try_from(self.c).ok()?,
            },
            OP_BOTTLE_QUEST => ReplayOp::BottleQuest {
                action: u8::try_from(self.a).ok()?,
                target_content: u8::try_from(self.b).ok()?,
                refresh_hud: match self.c {
                    0 => false,
                    1 => true,
                    _ => return None,
                },
            },
            _ => return None,
        };
        op.sane().then_some(op)
    }

    pub fn encode(&self) -> [u8; PRG_CMD_SIZE] {
        let mut out = [0u8; PRG_CMD_SIZE];
        let _ = self.encode_into(&mut out);
        out
    }

    pub fn encode_into(&self, dst: &mut [u8]) -> Option<usize> {
        if dst.len() < PRG_CMD_SIZE {
            return None;
        }
        dst[..PRG_CMD_SIZE].fill(0);
        write_le_u32(dst, CMD_SEQ, self.seq)?;
        write_le_u32(dst, CMD_OP, self.op)?;
        write_le_u32(dst, CMD_A, self.a)?;
        write_le_u32(dst, CMD_B, self.b)?;
        write_le_u32(dst, CMD_C, self.c)?;
        write_le_u32(dst, CMD_D, self.d)?;
        write_le_u32(dst, CMD_E, self.e)?;
        write_le_u32(dst, CMD_RESULT, self.result)?;
        Some(PRG_CMD_SIZE)
    }

    pub fn decode(bytes: &[u8]) -> Option<Self> {
        if bytes.len() < PRG_CMD_SIZE {
            return None;
        }
        let entry = Self {
            seq: read_le_u32(bytes, CMD_SEQ)?,
            op: read_le_u32(bytes, CMD_OP)?,
            a: read_le_u32(bytes, CMD_A)?,
            b: read_le_u32(bytes, CMD_B)?,
            c: read_le_u32(bytes, CMD_C)?,
            d: read_le_u32(bytes, CMD_D)?,
            e: read_le_u32(bytes, CMD_E)?,
            result: read_le_u32(bytes, CMD_RESULT)?,
        };
        entry.sane().then_some(entry)
    }
}

/// Dynamic noise filter that locally mutes noisy EventMgr flags (> 6 toggles in 180 frames).
#[derive(Debug, Default, Clone)]
pub struct FlagNoiseFilter {
    recent: BTreeMap<u16, VecDeque<u32>>,
    muted: BTreeSet<u16>,
}

impl FlagNoiseFilter {
    pub fn allow(&mut self, flag: u16, frame: u32) -> bool {
        if self.muted.contains(&flag) {
            return false;
        }
        let times = self.recent.entry(flag).or_default();
        while times.front().is_some_and(|&t| frame.saturating_sub(t) > 180) {
            times.pop_front();
        }
        times.push_back(frame);
        if times.len() > 6 {
            self.muted.insert(flag);
            self.recent.remove(&flag);
            return false;
        }
        true
    }

    pub fn is_muted(&self, flag: u16) -> bool {
        self.muted.contains(&flag)
    }
}

#[derive(Deserialize)]
struct ProgSnapshotV1 {
    epoch: u64,
    included_cursors: BTreeMap<u32, u32>,
    course_flags: BTreeSet<(u8, u16)>,
    event_flags: BTreeSet<u16>,
    slots: BTreeMap<u8, u32>,
    sword_pkg: QuestStep,
    max_health: u8,
    heart_pieces: u8,
    maiamai_total: u8,
    maiamai_spent: u8,
    bottles: u8,
    bottle_quest: BottleQuestState,
    claimed_sources: BTreeMap<SourceKey, u32>,
}

/// Aggregated persisted progression snapshot for join-in-progress synchronization.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProgSnapshot {
    pub epoch: u64,
    pub included_cursors: BTreeMap<u32, u32>,
    pub course_flags: BTreeSet<(u8, u16)>,
    pub event_flags: BTreeSet<u16>,
    pub slots: BTreeMap<u8, u32>,
    pub sword_pkg: QuestStep,
    pub max_health: u8,
    pub heart_pieces: u8,
    pub maiamai_total: u8,
    pub maiamai_spent: u8,
    pub bottles: u8,
    pub bottle_quest: BottleQuestState,
    pub claimed_sources: BTreeMap<SourceKey, u32>,
    pub ravio_epochs: BTreeMap<u8, u32>,
}

impl Default for ProgSnapshot {
    fn default() -> Self {
        Self {
            epoch: 0,
            included_cursors: BTreeMap::new(),
            course_flags: BTreeSet::new(),
            event_flags: BTreeSet::new(),
            slots: BTreeMap::new(),
            sword_pkg: QuestStep::Unobtained,
            max_health: HEART_MIN,
            heart_pieces: 0,
            maiamai_total: 0,
            maiamai_spent: 0,
            bottles: 0,
            bottle_quest: BottleQuestState::None,
            claimed_sources: BTreeMap::new(),
            ravio_epochs: BTreeMap::new(),
        }
    }
}

impl ProgSnapshot {
    pub fn encode(&self) -> Option<Vec<u8>> {
        if !self.sane() {
            return None;
        }
        let payload = postcard::to_allocvec(self).ok()?;
        let total = SNAPSHOT_HEADER_SIZE.checked_add(payload.len())?;
        if total > SNAPSHOT_MAX_BYTES {
            return None;
        }
        let mut out = Vec::with_capacity(total);
        out.extend_from_slice(SNAPSHOT_MAGIC);
        out.extend_from_slice(&SNAPSHOT_VERSION.to_le_bytes());
        out.extend_from_slice(&(payload.len() as u32).to_le_bytes());
        out.extend_from_slice(&crc32(&payload).to_le_bytes());
        out.extend_from_slice(&payload);
        Some(out)
    }

    pub fn decode(bytes: &[u8]) -> Option<Self> {
        Self::decode_checked(bytes).ok()
    }

    pub fn decode_checked(bytes: &[u8]) -> Result<Self, &'static str> {
        if bytes.len() < SNAPSHOT_HEADER_SIZE || bytes.len() > SNAPSHOT_MAX_BYTES {
            return Err("snapshot size out of bounds");
        }
        if &bytes[0..4] != SNAPSHOT_MAGIC {
            return Err("invalid snapshot magic");
        }
        let version = read_le_u32(bytes, 4).ok_or("missing snapshot version")?;
        if version != SNAPSHOT_VERSION_V1 && version != SNAPSHOT_VERSION {
            return Err("unsupported snapshot version");
        }
        let payload_len = read_le_u32(bytes, 8).ok_or("missing snapshot length")? as usize;
        let expected_crc = read_le_u32(bytes, 12).ok_or("missing snapshot crc")?;
        let payload = bytes.get(SNAPSHOT_HEADER_SIZE..).ok_or("truncated snapshot")?;
        if payload.len() != payload_len {
            return Err("snapshot length mismatch");
        }
        if crc32(payload) != expected_crc {
            return Err("snapshot crc mismatch");
        }
        let snap = if version == SNAPSHOT_VERSION_V1 {
            let (v1, tail): (ProgSnapshotV1, _) =
                postcard::take_from_bytes(payload).map_err(|_| "snapshot decode failed")?;
            if !tail.is_empty() {
                return Err("snapshot trailing bytes");
            }
            Self {
                epoch: v1.epoch,
                included_cursors: v1.included_cursors,
                course_flags: v1.course_flags,
                event_flags: v1.event_flags,
                slots: v1.slots,
                sword_pkg: v1.sword_pkg,
                max_health: v1.max_health,
                heart_pieces: v1.heart_pieces,
                maiamai_total: v1.maiamai_total,
                maiamai_spent: v1.maiamai_spent,
                bottles: v1.bottles,
                bottle_quest: v1.bottle_quest,
                claimed_sources: v1.claimed_sources,
                ravio_epochs: BTreeMap::new(),
            }
        } else {
            let (v2, tail): (Self, _) =
                postcard::take_from_bytes(payload).map_err(|_| "snapshot decode failed")?;
            if !tail.is_empty() {
                return Err("snapshot trailing bytes");
            }
            v2
        };
        if !snap.sane() {
            return Err("snapshot failed bounds check");
        }
        Ok(snap)
    }

    pub fn sane(&self) -> bool {
        if self.included_cursors.len() > MAX_INCLUDED_CURSORS || self.included_cursors.values().any(|&id| id == 0) {
            return false;
        }
        if self.ravio_epochs.len() > RAVIO_SLOTS.len() || self.ravio_epochs.keys().any(|s| !RAVIO_SLOTS.contains(s)) {
            return false;
        }
        if self.course_flags.iter().any(|&(c, idx)| c >= COURSE_CAP || idx >= KIND3_BITS) {
            return false;
        }
        if self.event_flags.iter().any(|&f| !(1..=EVENT_FLAG_MAX).contains(&f) || is_local_event_flag(f)) {
            return false;
        }
        for (&idx, &lvl) in &self.slots {
            match slot_max_level(idx) {
                Some(max) if lvl > 0 && lvl <= max => {}
                _ => return false,
            }
        }
        let pkg_lvl = self.slots.get(&SLOT_SWORD_PKG).copied().unwrap_or(0);
        let expected_pkg_slot = if self.sword_pkg == QuestStep::Held { 2 } else { 0 };
        if pkg_lvl != expected_pkg_slot {
            return false;
        }
        if !(HEART_MIN..=HEART_MAX).contains(&self.max_health)
            || (self.max_health & 3) != 0
            || self.heart_pieces >= HEART_PIECES_PER_CONTAINER
            || self.max_health + self.heart_pieces > HEART_MAX
        {
            return false;
        }
        if self.maiamai_total > MAIAMAI_MAX || self.maiamai_spent > self.maiamai_total {
            return false;
        }
        if self.bottles as usize > BOTTLE_COUNT {
            return false;
        }
        if self.claimed_sources.len() > MAX_SNAPSHOT_SOURCES || self.claimed_sources.keys().any(|s| !s.sane()) {
            return false;
        }
        true
    }
}

/// What a locally seen event gives: whether to send it, and what to replay here.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LocalApplied {
    pub broadcast: bool,
    pub replay: Vec<ReplayOp>,
}

/// A locked door this player spent a key on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct LocalDoor {
    sender: u32,
    course: u8,
    is_boss: bool,
    refunded: bool,
}

/// Authoritative progression state shared across players.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProgState {
    seen_events: BTreeSet<(u32, u32)>,
    included_cursors: BTreeMap<u32, u32>,
    room_flags: BTreeMap<(u8, u32, u16), bool>,
    temp_course_flags: BTreeMap<(u8, u16), bool>,
    course_flags: BTreeMap<(u8, u16), bool>,
    event_flags: BTreeMap<u16, bool>,
    slots: [u32; INVENTORY_SLOTS as usize],
    ravio_epochs: BTreeMap<u8, u32>,
    sword_pkg: QuestStep,
    max_health: u8,
    heart_pieces: u8,
    maiamai_total: u8,
    maiamai_spent: u8,
    bottles: u8,
    bottle_quest: BottleQuestState,
    claimed_sources: BTreeMap<SourceKey, u32>,
    // Lowest player seen spending a key on each door, and the doors this player paid for.
    door_first: BTreeMap<SourceKey, u32>,
    local_doors: BTreeMap<SourceKey, LocalDoor>,
}

impl Default for ProgState {
    fn default() -> Self {
        Self {
            seen_events: BTreeSet::new(),
            included_cursors: BTreeMap::new(),
            room_flags: BTreeMap::new(),
            temp_course_flags: BTreeMap::new(),
            course_flags: BTreeMap::new(),
            event_flags: BTreeMap::new(),
            slots: [0; INVENTORY_SLOTS as usize],
            ravio_epochs: BTreeMap::new(),
            sword_pkg: QuestStep::Unobtained,
            max_health: HEART_MIN,
            heart_pieces: 0,
            maiamai_total: 0,
            maiamai_spent: 0,
            bottles: 0,
            bottle_quest: BottleQuestState::None,
            claimed_sources: BTreeMap::new(),
            door_first: BTreeMap::new(),
            local_doors: BTreeMap::new(),
        }
    }
}

impl ProgState {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn course_flag(&self, course: u8, index: u16) -> bool {
        self.course_flags.get(&(course, index)).copied().unwrap_or(false)
    }

    pub fn event_flag(&self, flag: u16) -> bool {
        self.event_flags.get(&flag).copied().unwrap_or(false)
    }

    pub fn slot_level(&self, slot: u8) -> u32 {
        self.slots.get(slot as usize).copied().unwrap_or(0)
    }

    pub fn max_health(&self) -> u8 {
        self.max_health
    }

    pub fn heart_pieces(&self) -> u8 {
        self.heart_pieces
    }

    pub fn total_heart_quarters(&self) -> u8 {
        (self.max_health + self.heart_pieces).min(HEART_MAX)
    }

    pub fn maiamai_total(&self) -> u8 {
        self.maiamai_total
    }

    pub fn maiamai_unspent(&self) -> u8 {
        self.maiamai_total.saturating_sub(self.effective_maiamai_spent())
    }

    pub fn bottles(&self) -> u8 {
        self.bottles
    }

    pub fn bottle_quest(&self) -> BottleQuestState {
        self.bottle_quest
    }

    pub fn sword_pkg(&self) -> QuestStep {
        self.sword_pkg
    }

    pub fn claim_owner(&self, source: SourceKey) -> Option<u32> {
        self.claimed_sources.get(&source).copied()
    }

    pub fn included_cursors(&self) -> &BTreeMap<u32, u32> {
        &self.included_cursors
    }

    pub fn record_cursor(&mut self, sender: u32, id: u32) {
        if id == 0 {
            return;
        }
        self.included_cursors
            .entry(sender)
            .and_modify(|cur| *cur = (*cur).max(id))
            .or_insert(id);
        while self.included_cursors.len() > MAX_INCLUDED_CURSORS {
            let Some(&drop_key) = self
                .included_cursors
                .iter()
                .filter(|(&k, _)| k != sender)
                .min_by_key(|(&k, &v)| (v, k))
                .map(|(k, _)| k)
            else {
                break;
            };
            self.included_cursors.remove(&drop_key);
        }
    }

    pub fn ravio_epoch(&self, slot: u8) -> u32 {
        self.ravio_epochs.get(&slot).copied().unwrap_or(0)
    }

    fn bump_ravio_rent_epoch(&mut self, slot: u8) {
        let cur = self.ravio_epoch(slot);
        let next = if cur % 2 == 0 { cur.saturating_add(1) } else { cur.saturating_add(2) };
        self.ravio_epochs.insert(slot, next);
    }

    fn bump_ravio_wipe_epoch(&mut self, slot: u8) {
        let cur = self.ravio_epoch(slot);
        let next = if cur % 2 == 0 { cur.saturating_add(2) } else { cur.saturating_add(1) };
        self.ravio_epochs.insert(slot, next);
    }

    pub fn record_ravio_wipe(&mut self, slot: u8) -> bool {
        if !RAVIO_SLOTS.contains(&slot) || self.slots[slot as usize] >= 2 {
            return false;
        }
        let dropped = self.slots[slot as usize] == 1;
        self.slots[slot as usize] = 0;
        self.bump_ravio_wipe_epoch(slot);
        dropped
    }

    pub fn drop_rented_slot(&mut self, slot: u8) -> bool {
        if !RAVIO_SLOTS.contains(&slot) || self.slots[slot as usize] != 1 {
            return false;
        }
        self.slots[slot as usize] = 0;
        self.bump_ravio_wipe_epoch(slot);
        true
    }

    pub fn drop_rented_on_team_wipe(&mut self) -> Vec<ReplayOp> {
        let mut ops = Vec::new();
        for slot in RAVIO_SLOTS {
            if self.drop_rented_slot(slot) {
                ops.push(ReplayOp::SetSlot {
                    slot,
                    level: 0,
                    mode: SLOT_MODE_RECLAIM_RENTED,
                    refresh_hud: slot_has_hud_refresh(slot),
                });
            }
        }
        ops
    }

    fn effective_maiamai_spent(&self) -> u8 {
        let nice_count = RAVIO_SLOTS.iter().filter(|&&s| self.slots[s as usize] >= 3).count() as u8;
        self.maiamai_total.min(self.maiamai_spent.max(nice_count.saturating_mul(10)))
    }

    fn claim_grant_source(&mut self, source: Option<SourceKey>, sender: u32) -> bool {
        let Some(key) = source else { return true };
        if self.claimed_sources.contains_key(&key) {
            return false;
        }
        self.claimed_sources.insert(key, sender);
        true
    }

    /// Two players who spend a key on the same door before hearing of each other: the
    /// lowest player keeps the spend and the others get their key back.
    fn note_door_spend(&mut self, door: SourceKey, sender: u32) -> Vec<ReplayOp> {
        let first = self.door_first.entry(door).or_insert(sender);
        *first = (*first).min(sender);
        let first = *first;
        match self.local_doors.get_mut(&door) {
            Some(local) if !local.refunded && first < local.sender => {
                local.refunded = true;
                vec![ReplayOp::KeyRefund { course: local.course, is_boss: local.is_boss }]
            }
            _ => Vec::new(),
        }
    }

    /// Records a locally observed progression event: whether to broadcast it, and what
    /// this player's game must replay (only a key given back after a door race).
    pub fn apply_local(&mut self, event: &ProgEvent) -> LocalApplied {
        if !event.sane() || !self.seen_events.insert((event.sender, event.id)) {
            return LocalApplied::default();
        }
        self.record_cursor(event.sender, event.id);
        if let ProgChange::DoorSpend { course, is_boss, door } = event.change {
            self.local_doors.entry(door).or_insert(LocalDoor { sender: event.sender, course, is_boss, refunded: false });
            return LocalApplied { broadcast: true, replay: self.note_door_spend(door, event.sender) };
        }
        LocalApplied { broadcast: !self.apply_change(event.sender, event.change).is_empty(), replay: Vec::new() }
    }

    /// Applies a remote event idempotently, returning replay commands for C.
    pub fn apply_remote(&mut self, event: &ProgEvent) -> Vec<ReplayOp> {
        if !event.sane() || !self.seen_events.insert((event.sender, event.id)) {
            return Vec::new();
        }
        self.record_cursor(event.sender, event.id);
        self.apply_change(event.sender, event.change)
    }

    pub fn apply_event(&mut self, event: &ProgEvent) -> Vec<ReplayOp> {
        self.apply_remote(event)
    }

    fn apply_change(&mut self, sender: u32, change: ProgChange) -> Vec<ReplayOp> {
        let mut ops = Vec::new();
        match change {
            ProgChange::Flag { course, stage, kind, index, value } => {
                self.apply_flag(course, stage, kind, index, value, true, &mut ops);
            }
            ProgChange::GrantItem { item_id, origin_course, source } => {
                if !self.claim_grant_source(source, sender) {
                    return ops;
                }
                if let Some(action) = classify_grant_item(item_id) {
                    self.apply_grant_action(action, item_id, origin_course, &mut ops);
                }
            }
            ProgChange::Slot { slot, level, stamina_scroll } => {
                self.apply_slot(slot, level, stamina_scroll, slot_has_hud_refresh(slot), &mut ops);
            }
            ProgChange::DoorSpend { door, .. } => {
                ops = self.note_door_spend(door, sender);
            }
            ProgChange::Heart { container, source } => {
                if !self.claim_grant_source(source, sender) {
                    return ops;
                }
                self.apply_heart(container, &mut ops);
            }
            ProgChange::MaiamaiAdd { source } => {
                if !self.claim_grant_source(source, sender) {
                    return ops;
                }
                self.apply_maiamai_add(&mut ops);
            }
            ProgChange::MaiamaiSpend { count } => {
                self.apply_maiamai_spend(count, &mut ops);
            }
            ProgChange::Bottle { action, source } => {
                if matches!(action, BottleAction::Empty | BottleAction::Letter) && !self.claim_grant_source(source, sender) {
                    return ops;
                }
                self.apply_bottle(action, &mut ops);
            }
            ProgChange::SwordPkgClear => {
                self.advance_sword_pkg(QuestStep::TurnedIn, &mut ops);
            }
        }
        ops
    }

    #[allow(clippy::too_many_arguments)]
    fn apply_flag(&mut self, course: u8, stage: u32, kind: u8, index: u16, value: bool, notify_world: bool, ops: &mut Vec<ReplayOp>) {
        // the room's and the visit's flags go back to 0 as the game leaves
        // them, without a word: each change the hook saw is passed on
        match kind {
            1 => {
                self.room_flags.insert((course, stage, index), value);
                ops.push(ReplayOp::SetFlag { kind: 1, index, value, course, stage });
            }
            2 => {
                self.temp_course_flags.insert((course, index), value);
                ops.push(ReplayOp::SetFlag { kind: 2, index, value, course, stage: 0 });
            }
            3 => {
                let cur = self.course_flag(course, index);
                if cur != value {
                    self.course_flags.insert((course, index), value);
                    ops.push(ReplayOp::SetFlag { kind: 3, index, value, course, stage: 0 });
                }
            }
            4 => {
                let cur = self.event_flag(index);
                if cur != value {
                    self.event_flags.insert(index, value);
                    ops.push(ReplayOp::SetEvent { flag: index, value, notify_world });
                }
            }
            _ => {}
        }
    }

    fn apply_grant_action(&mut self, action: GrantAction, item_id: u16, origin_course: u8, ops: &mut Vec<ReplayOp>) {
        match action {
            GrantAction::Compass => self.apply_flag(origin_course, 0, 3, 0, true, false, ops),
            GrantAction::HeartContainer => self.apply_heart(true, ops),
            GrantAction::HeartPiece => self.apply_heart(false, ops),
            GrantAction::EmptyBottle => self.apply_bottle(BottleAction::Empty, ops),
            GrantAction::Maiamai => self.apply_maiamai_add(ops),
            GrantAction::MessageBottle => {
                self.apply_bottle(BottleAction::Letter, ops);
                self.apply_flag(0, 0, 4, BOTTLE_LETTER_EVENT_FLAG, true, true, ops);
            }
            GrantAction::MilkUpgrade => self.apply_bottle(BottleAction::MilkUpgrade, ops),
            GrantAction::SwordLv1 => {
                let old_sword = self.slots[SLOT_SWORD as usize];
                let old_spin = self.slots[SLOT_SPIN_ATTACK as usize];
                if old_sword < 2 {
                    self.slots[SLOT_SWORD as usize] = 2;
                    self.slots[SLOT_SPIN_ATTACK as usize] = old_spin.max(2);
                    ops.push(ReplayOp::GrantItem { item_id, origin_course, refresh_hud: true });
                } else if old_spin < 2 {
                    self.slots[SLOT_SPIN_ATTACK as usize] = 2;
                    ops.push(ReplayOp::SetSlot { slot: SLOT_SPIN_ATTACK, level: 2, mode: SLOT_MODE_MONOTONE_MAX, refresh_hud: false });
                }
            }
            GrantAction::MasterOre(slot) => {
                self.apply_slot(slot, 2, false, false, ops);
                self.apply_flag(0, 0, 4, ORE_EVENT_FLAG, true, true, ops);
            }
            GrantAction::StaminaScroll => self.apply_slot(SLOT_STAMINA_SCROLL, 2, true, false, ops),
            GrantAction::Slot { slot, level, refresh_hud } => self.apply_slot(slot, level, false, refresh_hud, ops),
        }
    }

    fn apply_slot(&mut self, slot: u8, level: u32, stamina_scroll: bool, refresh_hud: bool, ops: &mut Vec<ReplayOp>) {
        if slot == SLOT_SWORD_PKG {
            if level == 0 {
                self.advance_sword_pkg(QuestStep::TurnedIn, ops);
            } else if level >= 2 {
                self.advance_sword_pkg(QuestStep::Held, ops);
            }
            return;
        }
        let Some(cur) = self.slots.get(slot as usize).copied() else { return };
        // Monotone max prevents Ravio death reclaim (1 -> 0) and any gear downgrade.
        if level <= cur {
            return;
        }
        let old_unspent = self.maiamai_unspent();
        if RAVIO_SLOTS.contains(&slot) && cur == 0 && level == 1 {
            self.bump_ravio_rent_epoch(slot);
        }
        self.slots[slot as usize] = level;
        let mode = if stamina_scroll && slot == SLOT_STAMINA_SCROLL {
            SLOT_MODE_STAMINA_SCROLL
        } else {
            SLOT_MODE_MONOTONE_MAX
        };
        ops.push(ReplayOp::SetSlot { slot, level, mode, refresh_hud });
        if RAVIO_SLOTS.contains(&slot) && level >= 3 {
            let new_unspent = self.maiamai_unspent();
            if new_unspent != old_unspent {
                ops.push(ReplayOp::MaiamaiSync { set_abs: true, total: self.maiamai_total, unspent: new_unspent });
            }
        }
    }

    fn advance_sword_pkg(&mut self, target: QuestStep, ops: &mut Vec<ReplayOp>) {
        if target <= self.sword_pkg {
            return;
        }
        let was_held = self.sword_pkg == QuestStep::Held;
        self.sword_pkg = target;
        match target {
            QuestStep::Held => {
                self.slots[SLOT_SWORD_PKG as usize] = 2;
                ops.push(ReplayOp::SetSlot { slot: SLOT_SWORD_PKG, level: 2, mode: SLOT_MODE_EXACT, refresh_hud: false });
            }
            QuestStep::TurnedIn => {
                self.slots[SLOT_SWORD_PKG as usize] = 0;
                if was_held {
                    ops.push(ReplayOp::SetSlot { slot: SLOT_SWORD_PKG, level: 0, mode: SLOT_MODE_EXACT, refresh_hud: false });
                }
            }
            QuestStep::Unobtained => {}
        }
    }

    fn apply_heart(&mut self, container: bool, ops: &mut Vec<ReplayOp>) {
        let before = self.total_heart_quarters();
        if before >= HEART_MAX {
            return;
        }
        if container {
            self.max_health = (self.max_health + HEART_PIECES_PER_CONTAINER).min(HEART_MAX);
            if self.max_health == HEART_MAX {
                self.heart_pieces = 0;
            }
            ops.push(ReplayOp::HeartAdd { kind: HEART_KIND_CONTAINER, max_health: self.max_health, heart_pieces: self.heart_pieces, heal_if_alive: true });
        } else {
            let next_pieces = self.heart_pieces + 1;
            if next_pieces >= HEART_PIECES_PER_CONTAINER {
                self.heart_pieces = 0;
                self.max_health = (self.max_health + HEART_PIECES_PER_CONTAINER).min(HEART_MAX);
            } else {
                self.heart_pieces = next_pieces;
            }
            ops.push(ReplayOp::HeartAdd { kind: HEART_KIND_PIECE, max_health: self.max_health, heart_pieces: self.heart_pieces, heal_if_alive: true });
        }
    }

    fn apply_maiamai_add(&mut self, ops: &mut Vec<ReplayOp>) {
        if self.maiamai_total >= MAIAMAI_MAX {
            return;
        }
        let old_unspent = self.maiamai_unspent();
        self.maiamai_total += 1;
        let new_unspent = self.maiamai_unspent();
        if new_unspent == old_unspent + 1 {
            ops.push(ReplayOp::MaiamaiSync { set_abs: false, total: self.maiamai_total, unspent: new_unspent });
        } else {
            ops.push(ReplayOp::MaiamaiSync { set_abs: true, total: self.maiamai_total, unspent: new_unspent });
        }
    }

    fn apply_maiamai_spend(&mut self, count: u8, ops: &mut Vec<ReplayOp>) {
        let old_unspent = self.maiamai_unspent();
        let next_spent = self.maiamai_total.min(self.maiamai_spent.saturating_add(count));
        self.maiamai_spent = next_spent;
        let new_unspent = self.maiamai_unspent();
        if new_unspent != old_unspent {
            ops.push(ReplayOp::MaiamaiSync { set_abs: true, total: self.maiamai_total, unspent: new_unspent });
        }
    }

    fn apply_bottle(&mut self, action: BottleAction, ops: &mut Vec<ReplayOp>) {
        match action {
            BottleAction::Empty => {
                if (self.bottles as usize) < BOTTLE_COUNT {
                    self.bottles += 1;
                    ops.push(ReplayOp::BottleQuest { action: BOTTLE_ACTION_EMPTY, target_content: 0, refresh_hud: true });
                }
            }
            BottleAction::Letter => {
                if self.bottle_quest < BottleQuestState::Letter {
                    self.bottle_quest = BottleQuestState::Letter;
                    ops.push(ReplayOp::BottleQuest { action: BOTTLE_ACTION_LETTER, target_content: BOTTLE_LETTER_CONTENT, refresh_hud: true });
                }
            }
            BottleAction::MilkUpgrade => {
                if self.bottle_quest == BottleQuestState::None {
                    self.bottle_quest = BottleQuestState::PremiumMilk;
                    ops.push(ReplayOp::BottleQuest { action: BOTTLE_ACTION_LETTER, target_content: BOTTLE_LETTER_CONTENT, refresh_hud: true });
                    ops.push(ReplayOp::BottleQuest { action: BOTTLE_ACTION_MILK_UPGRADE, target_content: BOTTLE_MILK_CONTENT, refresh_hud: true });
                    self.apply_flag(0, 0, 4, BOTTLE_LETTER_EVENT_FLAG, true, true, ops);
                } else if self.bottle_quest == BottleQuestState::Letter {
                    self.bottle_quest = BottleQuestState::PremiumMilk;
                    ops.push(ReplayOp::BottleQuest { action: BOTTLE_ACTION_MILK_UPGRADE, target_content: BOTTLE_MILK_CONTENT, refresh_hud: true });
                }
            }
            BottleAction::ClearQuest => {
                if self.bottle_quest < BottleQuestState::TurnedIn {
                    let had_item = matches!(self.bottle_quest, BottleQuestState::Letter | BottleQuestState::PremiumMilk);
                    self.bottle_quest = BottleQuestState::TurnedIn;
                    if had_item {
                        ops.push(ReplayOp::BottleQuest { action: BOTTLE_ACTION_CLEAR_QUEST, target_content: 0, refresh_hud: true });
                    }
                }
            }
        }
    }

    pub fn to_snapshot(&self) -> ProgSnapshot {
        self.to_snapshot_with_epoch(0)
    }

    pub fn to_snapshot_with_epoch(&self, epoch: u64) -> ProgSnapshot {
        let course_flags = self.course_flags.iter().filter_map(|(&k, &v)| v.then_some(k)).collect();
        let event_flags = if events_shared() {
            self.event_flags.iter().filter_map(|(&k, &v)| (v && !is_local_event_flag(k)).then_some(k)).collect()
        } else {
            BTreeSet::new()
        };
        let slots = self
            .slots
            .iter()
            .enumerate()
            .filter_map(|(s, &lvl)| (lvl > 0).then_some((s as u8, lvl)))
            .collect();
        ProgSnapshot {
            epoch,
            included_cursors: self.included_cursors.clone(),
            course_flags,
            event_flags,
            slots,
            sword_pkg: self.sword_pkg,
            max_health: self.max_health,
            heart_pieces: self.heart_pieces,
            maiamai_total: self.maiamai_total,
            maiamai_spent: self.effective_maiamai_spent(),
            bottles: self.bottles,
            bottle_quest: self.bottle_quest,
            claimed_sources: self.claimed_sources.clone(),
            ravio_epochs: self.ravio_epochs.iter().filter_map(|(&s, &e)| (e > 0).then_some((s, e))).collect(),
        }
    }

    pub fn merge_snapshot(&mut self, snap: &ProgSnapshot) -> Vec<ReplayOp> {
        let mut ops = Vec::new();
        if !snap.sane() {
            return ops;
        }
        for (&sender, &id) in &snap.included_cursors {
            self.record_cursor(sender, id);
        }
        for &(course, index) in &snap.course_flags {
            self.apply_flag(course, 0, 3, index, true, false, &mut ops);
        }
        if events_shared() {
            for &flag in &snap.event_flags {
                self.apply_flag(0, 0, 4, flag, true, false, &mut ops);
            }
        }
        for (&src, &owner) in &snap.claimed_sources {
            self.claimed_sources
                .entry(src)
                .and_modify(|cur| *cur = (*cur).min(owner))
                .or_insert(owner);
        }
        for (&slot, &level) in &snap.slots {
            if slot == SLOT_SWORD_PKG || RAVIO_SLOTS.contains(&slot) {
                continue;
            }
            if slot == SLOT_SWORD && level >= 2 && self.slots[SLOT_SWORD as usize] < 2 {
                self.apply_grant_action(GrantAction::SwordLv1, 0x1B, 0, &mut ops);
                if level > 2 {
                    self.apply_slot(SLOT_SWORD, level, false, true, &mut ops);
                }
            } else {
                let stamina = slot == SLOT_STAMINA_SCROLL && level == 2;
                self.apply_slot(slot, level, stamina, slot_has_hud_refresh(slot), &mut ops);
            }
        }
        for slot in RAVIO_SLOTS {
            let local_level = self.slots[slot as usize];
            let local_epoch = self.ravio_epoch(slot);
            let remote_level = snap.slots.get(&slot).copied().unwrap_or(0);
            let remote_epoch = snap.ravio_epochs.get(&slot).copied().unwrap_or(0);
            let refresh_hud = slot_has_hud_refresh(slot);
            if remote_level >= 2 || local_level >= 2 {
                if remote_level > local_level {
                    self.apply_slot(slot, remote_level, false, refresh_hud, &mut ops);
                }
                let max_epoch = local_epoch.max(remote_epoch);
                if max_epoch > 0 {
                    self.ravio_epochs.insert(slot, max_epoch);
                }
            } else if remote_epoch > local_epoch {
                self.ravio_epochs.insert(slot, remote_epoch);
                if remote_level == 1 && local_level == 0 {
                    self.slots[slot as usize] = 1;
                    ops.push(ReplayOp::SetSlot { slot, level: 1, mode: SLOT_MODE_MONOTONE_MAX, refresh_hud });
                } else if remote_level == 0 && local_level == 1 {
                    self.slots[slot as usize] = 0;
                    ops.push(ReplayOp::SetSlot { slot, level: 0, mode: SLOT_MODE_RECLAIM_RENTED, refresh_hud });
                }
            } else if remote_epoch == 0 && local_epoch == 0 && remote_level == 1 && local_level == 0 {
                self.slots[slot as usize] = 1;
                self.ravio_epochs.insert(slot, 1);
                ops.push(ReplayOp::SetSlot { slot, level: 1, mode: SLOT_MODE_MONOTONE_MAX, refresh_hud });
            }
        }
        self.advance_sword_pkg(snap.sword_pkg, &mut ops);

        let old_quarters = self.total_heart_quarters();
        let remote_quarters = (snap.max_health + snap.heart_pieces).min(HEART_MAX);
        if remote_quarters > old_quarters {
            let mut delta = remote_quarters - old_quarters;
            while delta >= HEART_PIECES_PER_CONTAINER {
                self.max_health = (self.max_health + HEART_PIECES_PER_CONTAINER).min(HEART_MAX);
                if self.max_health == HEART_MAX {
                    self.heart_pieces = 0;
                }
                delta -= HEART_PIECES_PER_CONTAINER;
                ops.push(ReplayOp::HeartAdd {
                    kind: HEART_KIND_CONTAINER,
                    max_health: self.max_health,
                    heart_pieces: self.heart_pieces,
                    heal_if_alive: false,
                });
            }
            while delta > 0 {
                let next_pieces = self.heart_pieces + 1;
                if next_pieces >= HEART_PIECES_PER_CONTAINER {
                    self.heart_pieces = 0;
                    self.max_health = (self.max_health + HEART_PIECES_PER_CONTAINER).min(HEART_MAX);
                } else {
                    self.heart_pieces = next_pieces;
                }
                delta -= 1;
                ops.push(ReplayOp::HeartAdd {
                    kind: HEART_KIND_PIECE,
                    max_health: self.max_health,
                    heart_pieces: self.heart_pieces,
                    heal_if_alive: false,
                });
            }
        }

        let old_total = self.maiamai_total;
        self.maiamai_total = self.maiamai_total.max(snap.maiamai_total).min(MAIAMAI_MAX);
        self.maiamai_spent = self.maiamai_total.min(self.maiamai_spent.max(snap.maiamai_spent));
        let maiamai_delta = self.maiamai_total.saturating_sub(old_total);
        let unspent = self.maiamai_unspent();
        for i in 1..=maiamai_delta {
            ops.push(ReplayOp::MaiamaiSync {
                set_abs: false,
                total: old_total + i,
                unspent,
            });
        }

        while self.bottles < snap.bottles {
            self.apply_bottle(BottleAction::Empty, &mut ops);
        }
        if snap.bottle_quest > self.bottle_quest {
            match (self.bottle_quest, snap.bottle_quest) {
                (BottleQuestState::None, BottleQuestState::Letter) => self.apply_bottle(BottleAction::Letter, &mut ops),
                (BottleQuestState::None, BottleQuestState::PremiumMilk) => self.apply_bottle(BottleAction::MilkUpgrade, &mut ops),
                (BottleQuestState::Letter, BottleQuestState::PremiumMilk) => self.apply_bottle(BottleAction::MilkUpgrade, &mut ops),
                (_, BottleQuestState::TurnedIn) => self.apply_bottle(BottleAction::ClearQuest, &mut ops),
                _ => {}
            }
        }
        ops
    }
}

/// the hook version that has the shared progression (overrides/albw_prog.c).
pub const HOOK_PROG: u32 = 10;
/// half the world's queue, which a newcomer's catching up goes through.
const OWN_LOG_MOST: usize = 1024;
const REPLAY_QUEUE_CAP: usize = 1024;
const REPLAY_QUEUE_HARD_CAP: usize = 4096;
const HELD_QUEUE_CAP: usize = 256;
const RETRY_DELAY_FRAMES: u32 = 30;
const MAX_CMD_RETRIES: u8 = 8;
const RECLAIM_WINDOW_FRAMES: u32 = 600;

fn is_durable_change(change: &ProgChange) -> bool {
    !matches!(change, ProgChange::Flag { kind: 1 | 2, .. } | ProgChange::DoorSpend { .. })
}

fn is_durable_replay_op(op: &ReplayOp) -> bool {
    !matches!(op, ReplayOp::SetFlag { kind: 1 | 2, .. })
}

fn should_retry_not_now(op: &ReplayOp) -> bool {
    is_durable_replay_op(op)
}

fn is_idempotent_replay_op(op: &ReplayOp) -> bool {
    matches!(
        op,
        ReplayOp::SetFlag { .. }
            | ReplayOp::SetEvent { .. }
            | ReplayOp::SetSlot { mode: SLOT_MODE_MONOTONE_MAX | SLOT_MODE_STAMINA_SCROLL | SLOT_MODE_RECLAIM_RENTED, .. }
            | ReplayOp::KeyRefund { .. }
    )
}

fn is_rental_grant_for_slot(change: &ProgChange, target_slot: u8) -> bool {
    match *change {
        ProgChange::Slot { slot, level: 1, .. } => slot == target_slot,
        ProgChange::GrantItem { item_id, .. } => matches!(
            classify_grant_item(item_id),
            Some(GrantAction::Slot { slot, level: 1, .. }) if slot == target_slot
        ),
        _ => false,
    }
}

/// shared progression, on by default (FRESC_PROG=0 to disable).
pub fn wanted() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        std::env::var("FRESC_PROG").map_or(true, |value| {
            let v = value.trim();
            v != "0" && !v.is_empty()
        })
    })
}

/// the game's event flags (kind 4) are caught and only logged, until a log of
/// a whole play says which of them are each player's own (spec 7.1).
fn events_shared() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("FRESC_PROG_EVENTS").is_ok_and(|value| value.trim() == "1"))
}

/// what reaches the other game: always relative to what is in its memory,
/// never one of the absolute values of a state that knows only this session.
fn replayable(op: &ReplayOp) -> bool {
    match *op {
        ReplayOp::SetFlag { .. } | ReplayOp::KeyRefund { .. } => true,
        ReplayOp::SetEvent { .. } => events_shared(),
        ReplayOp::GrantItem { item_id, .. } => item_id == 0x1B,
        ReplayOp::SetSlot { mode, .. } => mode != SLOT_MODE_EXACT,
        ReplayOp::HeartAdd { kind, .. } => kind != HEART_KIND_SET_ABS,
        ReplayOp::MaiamaiSync { set_abs, .. } => !set_abs,
        ReplayOp::BottleQuest { action, .. } => action == BOTTLE_ACTION_EMPTY,
    }
}

/// what the hook counted (overrides/albw_prog.c, P_*), for the log.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct ProgCounters {
    pub flags: u32,
    pub events: u32,
    pub grants: u32,
    pub slots: u32,
    pub keys: u32,
    pub skipped: u32,
    pub done: u32,
    pub not_now: u32,
    pub refused: u32,
    pub interrupted: u32,
}

#[derive(Debug, Clone, Serialize)]
pub struct ProgProbe {
    pub attached: bool,
    pub enabled: bool,
    pub events_shared: bool,
    pub counters: ProgCounters,
    pub logged_events: usize,
    pub queue_len: usize,
    pub held_len: usize,
}

#[derive(Default)]
struct PendingSnapshotOps {
    flags: BTreeMap<(u8, u8, u32, u16), bool>,
    events: BTreeMap<u16, (bool, bool)>,
    grant_sword: Option<(u16, u8, bool)>,
    slots: BTreeMap<u8, (u32, u8, bool)>,
    other: VecDeque<ReplayOp>,
    hearts: VecDeque<ReplayOp>,
    maiamai_adds: u8,
    bottle_adds: u8,
}

impl PendingSnapshotOps {
    fn is_empty(&self) -> bool {
        self.flags.is_empty()
            && self.events.is_empty()
            && self.grant_sword.is_none()
            && self.slots.is_empty()
            && self.other.is_empty()
            && self.hearts.is_empty()
            && self.maiamai_adds == 0
            && self.bottle_adds == 0
    }

    fn has_reclaim_for(&self, slot: u8) -> bool {
        self.slots
            .get(&slot)
            .is_some_and(|&(_, mode, _)| mode == SLOT_MODE_RECLAIM_RENTED)
    }

    fn push(&mut self, op: ReplayOp) -> bool {
        match op {
            ReplayOp::SetFlag { kind, index, value, course, stage } => {
                self.flags.insert((kind, course, stage, index), value);
                true
            }
            ReplayOp::SetEvent { flag, value, notify_world } => {
                self.events
                    .entry(flag)
                    .and_modify(|entry| {
                        entry.0 = value;
                        entry.1 |= notify_world;
                    })
                    .or_insert((value, notify_world));
                true
            }
            ReplayOp::GrantItem { item_id, origin_course, refresh_hud } => {
                self.grant_sword = Some(match self.grant_sword {
                    Some((id, c, hud)) => (id, c, hud || refresh_hud),
                    None => (item_id, origin_course, refresh_hud),
                });
                true
            }
            ReplayOp::SetSlot { slot, level, mode, refresh_hud } => {
                self.slots
                    .entry(slot)
                    .and_modify(|entry| {
                        let (cur_lvl, cur_mode, cur_hud) = *entry;
                        let keep_new = if mode == SLOT_MODE_RECLAIM_RENTED {
                            cur_lvl <= 1
                        } else if cur_mode == SLOT_MODE_RECLAIM_RENTED {
                            level >= 1
                        } else {
                            level >= cur_lvl
                        };
                        if keep_new {
                            *entry = (level, mode, cur_hud || refresh_hud);
                        } else {
                            entry.2 |= refresh_hud;
                        }
                    })
                    .or_insert((level, mode, refresh_hud));
                true
            }
            ReplayOp::HeartAdd { .. } => {
                let cap = usize::from(HEART_MAX - HEART_MIN);
                if self.hearts.len() >= cap {
                    return false;
                }
                self.hearts.push_back(op);
                true
            }
            ReplayOp::MaiamaiSync { set_abs: false, .. } => {
                self.maiamai_adds = self.maiamai_adds.saturating_add(1).min(MAIAMAI_MAX);
                true
            }
            ReplayOp::BottleQuest { action: BOTTLE_ACTION_EMPTY, .. } => {
                self.bottle_adds = self.bottle_adds.saturating_add(1).min(BOTTLE_COUNT as u8);
                true
            }
            other => {
                if self.other.len() >= SNAPSHOT_PENDING_CAP {
                    return false;
                }
                self.other.push_back(other);
                true
            }
        }
    }

    fn pop_next_non_heart(&mut self) -> Option<ReplayOp> {
        if let Some((&(kind, course, stage, index), &value)) = self.flags.iter().next() {
            self.flags.remove(&(kind, course, stage, index));
            return Some(ReplayOp::SetFlag { kind, index, value, course, stage });
        }
        if let Some((&flag, &(value, notify_world))) = self.events.iter().next() {
            self.events.remove(&flag);
            return Some(ReplayOp::SetEvent { flag, value, notify_world });
        }
        if let Some((item_id, origin_course, refresh_hud)) = self.grant_sword.take() {
            return Some(ReplayOp::GrantItem { item_id, origin_course, refresh_hud });
        }
        if let Some((&slot, &(level, mode, refresh_hud))) = self.slots.iter().next() {
            self.slots.remove(&slot);
            return Some(ReplayOp::SetSlot { slot, level, mode, refresh_hud });
        }
        if self.maiamai_adds > 0 {
            self.maiamai_adds -= 1;
            return Some(ReplayOp::MaiamaiSync { set_abs: false, total: 0, unspent: 0 });
        }
        if self.bottle_adds > 0 {
            self.bottle_adds -= 1;
            return Some(ReplayOp::BottleQuest { action: BOTTLE_ACTION_EMPTY, target_content: 0, refresh_hud: true });
        }
        self.other.pop_front()
    }
}

/// the shared progression's side of a frame: the hook's captures read and
/// turned into events for the others, theirs turned into commands for the hook.
#[derive(Default)]
pub struct Progress {
    pub resources: resources::Shared,
    pub trace: bool,
    block: u32,
    cap_seq: u32,
    written: u32,
    queue: VecDeque<(ReplayOp, u8)>,
    /// hearts for a fallen Link, given once he stands again.
    held: VecDeque<(ReplayOp, u8)>,
    in_flight: BTreeMap<u32, (ReplayOp, u8)>,
    retry_wait: VecDeque<(ReplayOp, u8, u32)>,
    snapshot_pending: PendingSnapshotOps,
    snapshot_resync_pending: bool,
    snapshot_cursors: BTreeMap<u32, (u32, u64)>,
    pinned_cursor_tags: BTreeSet<u32>,
    cursor_tick: u64,
    suppress_reclaim: bool,
    reclaim_window_frames: u32,
    state: ProgState,
    noise: FlagNoiseFilter,
    next_id: u32,
    /// this player's own events, told again to whoever joins.
    log: VecDeque<ProgEvent>,
    frames: u32,
    pub counters: ProgCounters,
}

impl Progress {
    /// the block the hook reads, kept enabled every frame.
    pub fn attach(&mut self, memory: &mut Memory, block: u32, reset: bool) {
        if reset || block != self.block {
            let had_block = self.block != 0;
            self.block = block;
            self.cap_seq = read_u32(memory, block + PRG_CAP_HEAD as u32).unwrap_or(0);
            self.written = read_u32(memory, block + PRG_CMD_DONE as u32).unwrap_or(0);
            let _ = write_u32(memory, block + PRG_CMD_WRITTEN as u32, self.written);
            if had_block {
                let mut requeued = VecDeque::new();
                for (_, (op, retries)) in std::mem::take(&mut self.in_flight) {
                    if should_retry_not_now(&op) && retries < MAX_CMD_RETRIES {
                        requeued.push_back((op, retries));
                    }
                }
                self.queue.retain(|(op, _)| is_durable_replay_op(op));
                while let Some(entry) = requeued.pop_back() {
                    self.queue.push_front(entry);
                }
                self.trim_queue();
            }
            self.read_ram_baseline(memory, had_block);
        }
        let _ = write_u32(memory, block + PRG_VERSION as u32, PROG_VERSION)
            && write_u32(memory, block + PRG_SUPPRESS_RECLAIM as u32, u32::from(self.suppress_reclaim))
            && write_u32(memory, block + PRG_ENABLED as u32, 1);
    }

    fn has_pending_reclaim_for(&self, slot: u8) -> bool {
        let is_reclaim = |op: &ReplayOp| matches!(op, ReplayOp::SetSlot { slot: s, mode: SLOT_MODE_RECLAIM_RENTED, .. } if *s == slot);
        self.snapshot_pending.has_reclaim_for(slot)
            || self.queue.iter().any(|(op, _)| is_reclaim(op))
            || self.in_flight.values().any(|(op, _)| is_reclaim(op))
            || self.retry_wait.iter().any(|(op, _, _)| is_reclaim(op))
    }

    fn read_ram_baseline(&mut self, memory: &mut Memory, is_reattach: bool) {
        use crate::albw_native::{
            is_heap_ptr, is_valid_max_health, read_u16, read_u8, OFF_GAME_COURSE, OFF_PLAYER_FROM_SINGLETON,
            OFF_PLAYER_MAX_HEALTH, PTR_GAME_MGR, PTR_PLAYER_SINGLETON,
        };
        let singleton = read_u32(memory, PTR_PLAYER_SINGLETON).unwrap_or(0);
        let player = if is_heap_ptr(singleton) {
            read_u32(memory, singleton + OFF_PLAYER_FROM_SINGLETON).unwrap_or(0)
        } else {
            0
        };
        if is_heap_ptr(player) {
            if let Some(max_hp) = read_u8(memory, player + OFF_PLAYER_MAX_HEALTH) {
                if is_valid_max_health(max_hp) && max_hp > self.state.max_health {
                    self.state.max_health = max_hp;
                    if max_hp == HEART_MAX {
                        self.state.heart_pieces = 0;
                    }
                }
            }
            let inv = player + OFF_INVENTORY;
            for slot in 0..INVENTORY_SLOTS {
                let Some(max) = slot_max_level(slot) else { continue };
                let Some(level) = read_u32(memory, inv + INV_SLOTS + slot as u32 * 4) else { continue };
                if slot == SLOT_SWORD_PKG {
                    if level == 2 && self.state.sword_pkg == QuestStep::Unobtained {
                        self.state.sword_pkg = QuestStep::Held;
                        self.state.slots[slot as usize] = 2;
                    }
                } else if RAVIO_SLOTS.contains(&slot) && level == 1 {
                    if !is_reattach && self.state.ravio_epoch(slot) == 0 && self.state.slots[slot as usize] == 0 && !self.has_pending_reclaim_for(slot) {
                        self.state.slots[slot as usize] = 1;
                        self.state.ravio_epochs.insert(slot, 1);
                    }
                } else if level <= max && level > self.state.slots[slot as usize] {
                    self.state.slots[slot as usize] = level;
                }
            }
            if let Some(found) = read_u8(memory, inv + INV_MAIAMAI_FOUND) {
                if found <= MAIAMAI_MAX {
                    self.state.maiamai_total = self.state.maiamai_total.max(found);
                }
            }
            let mut bottle_count = 0u8;
            for i in 0..BOTTLE_COUNT {
                if read_u32(memory, inv + INV_BOTTLES + i as u32 * 4).is_some_and(|v| v != 0) {
                    bottle_count += 1;
                }
            }
            self.state.bottles = self.state.bottles.max(bottle_count);
        }

        let game = read_u32(memory, PTR_GAME_MGR).unwrap_or(0);
        let mgr = read_u32(memory, PTR_COURSE_MGR).unwrap_or(0);
        if is_heap_ptr(game) && is_heap_ptr(mgr) {
            if let Some(cur_course) = read_u8(memory, game + OFF_GAME_COURSE) {
                if cur_course < COURSE_CAP
                    && read_u32(memory, mgr + 0x40) == Some(mgr + COURSE_BLOCKS + cur_course as u32 * COURSE_BLOCK_SIZE)
                {
                    for course in 0..COURSE_CAP {
                        let base = mgr + COURSE_BLOCKS + course as u32 * COURSE_BLOCK_SIZE + COURSE_FLAG3_OFFSET;
                        if read_u32(memory, base).is_none() {
                            break;
                        }
                        for word_idx in 0..8u32 {
                            let Some(word) = read_u32(memory, base + word_idx * 4) else { break };
                            if word == 0 {
                                continue;
                            }
                            for bit in 0..32u32 {
                                if (word & (1u32 << bit)) != 0 {
                                    self.state.course_flags.insert((course, (word_idx * 32 + bit) as u16), true);
                                }
                            }
                        }
                    }
                }
            }
        }

        if events_shared() {
            let events = read_u32(memory, PTR_EVENT_MGR).unwrap_or(0);
            if is_heap_ptr(events) {
                for flag in 1..=EVENT_FLAG_MAX {
                    if is_local_event_flag(flag) {
                        continue;
                    }
                    let Some(bit) = read_u16(memory, EVENT_REMAP + flag as u32 * 2) else { continue };
                    if bit == 0 || bit >= EVENT_BITS {
                        continue;
                    }
                    let Some(word) = read_u32(memory, events + 0x48 + (bit as u32 >> 5) * 4) else { continue };
                    if (word & (1u32 << (bit & 31))) != 0 {
                        self.state.event_flags.insert(flag, true);
                    }
                }
            }
        }
    }

    fn next_cursor_tick(&mut self) -> u64 {
        self.cursor_tick = self.cursor_tick.wrapping_add(1).max(1);
        self.cursor_tick
    }

    pub fn set_active_cursor_tags(&mut self, active: &[u32]) {
        self.pinned_cursor_tags.clear();
        for &tag in active {
            self.pinned_cursor_tags.insert(tag);
            let tick = self.next_cursor_tick();
            if let Some(entry) = self.snapshot_cursors.get_mut(&tag) {
                entry.1 = tick;
            }
        }
        self.evict_snapshot_cursors();
    }

    fn evict_snapshot_cursors(&mut self) {
        while self.snapshot_cursors.len() > MAX_SNAPSHOT_CURSORS {
            let Some((&drop_tag, &(drop_id, _))) = self
                .snapshot_cursors
                .iter()
                .filter(|(&k, _)| !self.pinned_cursor_tags.contains(&k))
                .min_by_key(|(&k, &(_, tick))| (tick, k))
            else {
                break;
            };
            self.snapshot_cursors.remove(&drop_tag);
            log::warn!("prog: snapshot_cursors exceeded {MAX_SNAPSHOT_CURSORS}, evicted inactive tag {drop_tag:08X} (id {drop_id})");
        }
    }

    fn touch_snapshot_cursor(&mut self, sender: u32, id: u32) {
        if id == 0 {
            return;
        }
        let tick = self.next_cursor_tick();
        self.snapshot_cursors
            .entry(sender)
            .and_modify(|(cur, last)| {
                *cur = (*cur).max(id);
                *last = tick;
            })
            .or_insert((id, tick));
        self.evict_snapshot_cursors();
    }

    pub fn record_cursor(&mut self, sender: u32, id: u32) {
        self.state.record_cursor(sender, id);
    }

    pub fn build_snapshot(&self, epoch: u64) -> Option<Vec<u8>> {
        let mut snap = self.state.to_snapshot_with_epoch(epoch);
        if snap.included_cursors.len() > MAX_INCLUDED_CURSORS {
            let mut keep: Vec<(u32, u32)> = Vec::with_capacity(MAX_INCLUDED_CURSORS);
            for (&tag, &id) in &snap.included_cursors {
                if self.pinned_cursor_tags.contains(&tag) {
                    keep.push((tag, id));
                }
            }
            let mut rest: Vec<(u64, u32, u32)> = snap
                .included_cursors
                .iter()
                .filter(|(&tag, _)| !self.pinned_cursor_tags.contains(&tag))
                .map(|(&tag, &id)| {
                    let tick = self.snapshot_cursors.get(&tag).map_or(0, |&(_, t)| t);
                    (tick, tag, id)
                })
                .collect();
            rest.sort_by(|a, b| b.cmp(a));
            for (_, tag, id) in rest {
                if keep.len() >= MAX_INCLUDED_CURSORS {
                    break;
                }
                keep.push((tag, id));
            }
            snap.included_cursors = keep.into_iter().take(MAX_INCLUDED_CURSORS).collect();
        }
        snap.encode()
    }

    pub fn apply_snapshot(&mut self, bytes: &[u8]) -> Result<BTreeMap<u32, u32>, &'static str> {
        let mut snap = ProgSnapshot::decode_checked(bytes)?;
        if self.resources.active() {
            // A guest save or a delayed legacy snapshot cannot pay for an upgrade.
            snap.maiamai_total = 0;
            snap.maiamai_spent = 0;
            for slot in RAVIO_SLOTS {
                snap.slots.remove(&slot);
                snap.ravio_epochs.remove(&slot);
            }
        }
        let cursors = snap.included_cursors.clone();
        for (&sender, &id) in &cursors {
            self.touch_snapshot_cursor(sender, id);
        }
        for op in self.state.merge_snapshot(&snap) {
            if !replayable(&op) {
                continue;
            }
            if let ReplayOp::SetSlot { slot, mode: SLOT_MODE_RECLAIM_RENTED, .. } = op {
                self.prune_rental_log(slot);
            }
            if !self.snapshot_pending.push(op) {
                self.snapshot_resync_pending = true;
                log::warn!("prog: snapshot_pending hit safety cap, scheduling resync from canonical state");
            }
        }
        Ok(cursors)
    }

    pub fn has_pending_snapshot_ops(&self) -> bool {
        !self.snapshot_pending.is_empty() || self.snapshot_resync_pending
    }

    fn drain_snapshot_pending(&mut self, standing: bool) {
        while self.queue.len() < SNAPSHOT_QUEUE_FEED_LIMIT {
            let Some(op) = self.snapshot_pending.pop_next_non_heart() else { break };
            self.enqueue_replay(op, 0);
        }
        while let Some(op) = self.snapshot_pending.hearts.front().copied() {
            if !standing {
                if self.held.len() >= HELD_QUEUE_CAP {
                    break;
                }
                self.snapshot_pending.hearts.pop_front();
                self.push_held(op, 0);
            } else {
                if self.queue.len() >= SNAPSHOT_QUEUE_FEED_LIMIT {
                    break;
                }
                self.snapshot_pending.hearts.pop_front();
                self.enqueue_replay(op, 0);
            }
        }
        if self.snapshot_pending.is_empty() && self.snapshot_resync_pending {
            self.snapshot_resync_pending = false;
            let snap = self.state.to_snapshot();
            for &(course, index) in &snap.course_flags {
                let _ = self.snapshot_pending.push(ReplayOp::SetFlag { kind: 3, index, value: true, course, stage: 0 });
            }
            if events_shared() {
                for &flag in &snap.event_flags {
                    let _ = self.snapshot_pending.push(ReplayOp::SetEvent { flag, value: true, notify_world: false });
                }
            }
            for (&slot, &level) in &snap.slots {
                if slot == SLOT_SWORD_PKG {
                    continue;
                }
                if slot == SLOT_SWORD && level >= 2 {
                    let _ = self.snapshot_pending.push(ReplayOp::GrantItem { item_id: 0x1B, origin_course: 0, refresh_hud: true });
                    if level > 2 {
                        let _ = self.snapshot_pending.push(ReplayOp::SetSlot { slot, level, mode: SLOT_MODE_MONOTONE_MAX, refresh_hud: true });
                    }
                } else {
                    let mode = if slot == SLOT_STAMINA_SCROLL && level == 2 { SLOT_MODE_STAMINA_SCROLL } else { SLOT_MODE_MONOTONE_MAX };
                    let _ = self.snapshot_pending.push(ReplayOp::SetSlot { slot, level, mode, refresh_hud: slot_has_hud_refresh(slot) });
                }
            }
        }
    }

    pub fn set_suppress_reclaim(&mut self, memory: &mut Memory, suppress: bool) {
        if self.suppress_reclaim && !suppress {
            self.reclaim_window_frames = RECLAIM_WINDOW_FRAMES;
        }
        self.suppress_reclaim = suppress;
        if self.block != 0 {
            let _ = write_u32(memory, self.block + PRG_SUPPRESS_RECLAIM as u32, u32::from(suppress));
        }
    }

    pub fn suppress_reclaim(&self) -> bool {
        self.suppress_reclaim
    }

    pub fn drop_rented_on_team_wipe(&mut self) {
        self.resources.reclaim_rentals();
        for op in self.state.drop_rented_on_team_wipe() {
            if let ReplayOp::SetSlot { slot, .. } = op {
                self.prune_rental_log(slot);
            }
            self.enqueue_replay(op, 0);
        }
    }

    fn prune_rental_log(&mut self, slot: u8) {
        self.log.retain(|ev| !is_rental_grant_for_slot(&ev.change, slot));
    }

    pub fn attached(&self) -> bool {
        self.block != 0
    }

    pub fn probe(&self) -> ProgProbe {
        ProgProbe {
            attached: self.block != 0,
            enabled: wanted(),
            events_shared: events_shared(),
            counters: self.counters,
            logged_events: self.log.len(),
            queue_len: self.queue.len(),
            held_len: self.held.len(),
        }
    }

    /// a new game, or the room left.
    pub fn forget(&mut self) {
        *self = Self { trace: self.trace, ..Self::default() };
    }

    /// this player's own events so far, for a player who just came.
    pub fn told(&self) -> Vec<ProgEvent> {
        self.log.iter().copied().collect()
    }

    /// one frame: what this game progressed, to send. A fallen Link's game is
    /// read and let go, his progress is not the group's.
    pub fn frame(&mut self, memory: &mut Memory, sender: u32, standing: bool) -> Vec<ProgEvent> {
        let mut out = Vec::new();
        if self.block == 0 {
            return out;
        }
        self.frames = self.frames.wrapping_add(1);
        if self.suppress_reclaim {
            self.reclaim_window_frames = self.reclaim_window_frames.saturating_sub(1);
        }
        let _ = write_u32(memory, self.block + PRG_SUPPRESS_RECLAIM as u32, u32::from(self.suppress_reclaim));
        let head = read_u32(memory, self.block + PRG_CAP_HEAD as u32).unwrap_or(0);
        let gap = head.wrapping_sub(self.cap_seq);
        if head < self.cap_seq || gap > PRG_CAP_CAP as u32 * 4 {
            if head > self.cap_seq {
                log::warn!("prog: capture ring jumped from {} to {head}, resyncing", self.cap_seq);
            }
            self.cap_seq = head;
        } else if gap > PRG_CAP_CAP as u32 {
            log::warn!("prog: capture ring overflowed ({gap} entries since {}), some entries may be lost", self.cap_seq);
        }
        while self.cap_seq != head {
            self.cap_seq = self.cap_seq.wrapping_add(1).max(1);
            let seq = self.cap_seq;
            let mut bytes = [0u8; PRG_CAP_SIZE];
            memory.read_bytes(self.block + (PRG_CAP_BASE + (seq as usize % PRG_CAP_CAP) * PRG_CAP_SIZE) as u32, &mut bytes);
            let Some(entry) = RawCapEntry::decode(&bytes).filter(|entry| entry.seq == seq) else { continue };
            if self.resources.capture(entry, standing) { continue; }
            if let Some(slot) = entry.to_ravio_reclaim() {
                if self.trace {
                    log::info!("prog: caught ravio reclaim slot {slot} (lr {:08X}){}", entry.caller_lr, if self.suppress_reclaim { ", suppressed" } else { "" });
                }
                if !self.suppress_reclaim && self.state.slot_level(slot) <= 1 {
                    self.resources.reclaim_rentals();
                    self.state.record_ravio_wipe(slot);
                    self.prune_rental_log(slot);
                    self.next_id = self.next_id.wrapping_add(1).max(1);
                    let event = ProgEvent {
                        sender,
                        id: self.next_id,
                        change: ProgChange::Slot { slot, level: 0, stamina_scroll: false },
                    };
                    self.state.seen_events.insert((event.sender, event.id));
                    self.state.record_cursor(event.sender, event.id);
                    out.push(event);
                }
                continue;
            }
            let Some(change) = entry.to_change() else { continue };
            if self.trace {
                log::info!("prog: caught {change:?} (lr {:08X}){}", entry.caller_lr, if standing { "" } else { ", fallen, not told" });
            }
            if !standing {
                continue;
            }
            if let ProgChange::Flag { kind: 4, index, .. } = change {
                if !events_shared() || !self.noise.allow(index, self.frames) {
                    continue;
                }
            }
            self.next_id = self.next_id.wrapping_add(1).max(1);
            let event = ProgEvent { sender, id: self.next_id, change };
            let applied = self.state.apply_local(&event);
            if applied.broadcast {
                out.push(event);
                if is_durable_change(&event.change) {
                    self.log.push_back(event);
                    while self.log.len() > OWN_LOG_MOST {
                        self.log.pop_front();
                    }
                }
            }
            for op in applied.replay {
                self.enqueue_replay(op, 0);
            }
        }
        let _ = write_u32(memory, self.block + PRG_CAP_READ as u32, self.cap_seq);
        self.tick_retries();
        self.drain_snapshot_pending(standing);
        if standing {
            let drained: Vec<(ReplayOp, u8)> = self.held.drain(..).collect();
            for (op, retries) in drained {
                self.enqueue_replay(op, retries);
            }
        }
        self.flush(memory);
        self.counters = read_counters(memory, self.block);
        out
    }

    /// what another player's game progressed.
    pub fn apply(&mut self, event: &ProgEvent, standing: bool) {
        if self.resources.active() && resources::exclusive(event.change) { return; }
        if let Some((hi, tick)) = self.snapshot_cursors.get_mut(&event.sender) {
            if event.id <= *hi {
                self.cursor_tick = self.cursor_tick.wrapping_add(1).max(1);
                *tick = self.cursor_tick;
                return;
            }
        }
        if let ProgChange::Slot { slot, level: 0, stamina_scroll: false } = event.change {
            if RAVIO_SLOTS.contains(&slot) && event.sane() {
                if (!self.suppress_reclaim || self.reclaim_window_frames > 0) && self.state.seen_events.insert((event.sender, event.id)) {
                    self.state.record_cursor(event.sender, event.id);
                    if self.state.slot_level(slot) == 1 {
                        self.resources.reclaim_rentals();
                    }
                    if self.state.record_ravio_wipe(slot) {
                        self.prune_rental_log(slot);
                        self.enqueue_replay(
                            ReplayOp::SetSlot {
                                slot,
                                level: 0,
                                mode: SLOT_MODE_RECLAIM_RENTED,
                                refresh_hud: slot_has_hud_refresh(slot),
                            },
                            0,
                        );
                    }
                }
                return;
            }
        }
        for op in self.state.apply_remote(event) {
            if !replayable(&op) {
                if self.trace {
                    log::info!("prog: {op:?} from {:08X} kept out of the game", event.sender);
                }
                continue;
            }
            if self.trace {
                log::info!("prog: replaying {op:?} from {:08X}", event.sender);
            }
            if matches!(op, ReplayOp::HeartAdd { .. }) && !standing {
                self.push_held(op, 0);
            } else {
                self.enqueue_replay(op, 0);
            }
        }
    }

    fn push_held(&mut self, op: ReplayOp, retries: u8) {
        self.held.push_back((op, retries));
        while self.held.len() > HELD_QUEUE_CAP {
            self.held.pop_front();
        }
    }

    fn enqueue_replay(&mut self, op: ReplayOp, retries: u8) {
        self.queue.push_back((op, retries));
        self.trim_queue();
    }

    fn schedule_retry(&mut self, op: ReplayOp, retries: u8) {
        self.retry_wait.push_back((op, retries, RETRY_DELAY_FRAMES));
        while self.retry_wait.len() > REPLAY_QUEUE_CAP {
            self.retry_wait.pop_front();
        }
    }

    fn trim_queue(&mut self) {
        while self.queue.len() > REPLAY_QUEUE_CAP {
            if let Some(pos) = self.queue.iter().position(|(existing, _)| !is_durable_replay_op(existing)) {
                self.queue.remove(pos);
            } else if self.queue.len() > REPLAY_QUEUE_HARD_CAP {
                self.queue.pop_front();
                log::warn!("prog: replay queue exceeded hard cap ({REPLAY_QUEUE_HARD_CAP}), dropped oldest op");
            } else {
                break;
            }
        }
    }

    fn tick_retries(&mut self) {
        if self.retry_wait.is_empty() {
            return;
        }
        let waiting = std::mem::take(&mut self.retry_wait);
        for (op, retries, left) in waiting {
            if left > 1 {
                self.retry_wait.push_back((op, retries, left - 1));
            } else if matches!(op, ReplayOp::HeartAdd { .. }) {
                self.push_held(op, retries);
            } else {
                self.enqueue_replay(op, retries);
            }
        }
    }

    fn retry_or_warn(&mut self, op: ReplayOp, retries: u8, reason: &str) {
        if retries < MAX_CMD_RETRIES {
            if self.trace {
                log::info!("prog: retrying {reason} {op:?} (attempt {})", retries + 1);
            }
            self.schedule_retry(op, retries + 1);
        } else {
            log::warn!("prog: gave up retrying {reason} {op:?} after {MAX_CMD_RETRIES} attempts");
        }
    }

    fn poll_in_flight(&mut self, memory: &mut Memory, done: u32) {
        let finished: Vec<u32> = self
            .in_flight
            .keys()
            .copied()
            .filter(|&seq| done.wrapping_sub(seq) < 0x8000_0000)
            .collect();
        for seq in finished {
            let Some((op, retries)) = self.in_flight.remove(&seq) else { continue };
            let at = self.block + (PRG_CMD_BASE + (seq as usize % PRG_CMD_CAP) * PRG_CMD_SIZE) as u32;
            if read_u32(memory, at + CMD_SEQ as u32) != Some(seq) {
                continue;
            }
            let result = read_u32(memory, at + CMD_RESULT as u32).unwrap_or(CMD_PENDING);
            match result {
                CMD_NOT_NOW if should_retry_not_now(&op) => {
                    self.retry_or_warn(op, retries, "not now");
                }
                CMD_INTERRUPTED => {
                    if is_durable_replay_op(&op) && is_idempotent_replay_op(&op) {
                        self.retry_or_warn(op, retries, "interrupted");
                    } else {
                        log::warn!("prog: interrupted non-idempotent {op:?} (seq {seq}); not retrying to avoid double-apply");
                    }
                }
                CMD_REFUSED => {
                    log::warn!("prog: refused {op:?} (seq {seq})");
                }
                _ => {}
            }
        }
    }

    /// the commands waiting, as many as the hook has room for.
    fn flush(&mut self, memory: &mut Memory) {
        let done = read_u32(memory, self.block + PRG_CMD_DONE as u32).unwrap_or(0);
        if self.written.wrapping_sub(done) > PRG_CMD_CAP as u32 {
            self.in_flight.clear();
            self.written = done;
        } else {
            self.poll_in_flight(memory, done);
        }
        while self.written.wrapping_sub(done) < PRG_CMD_CAP as u32 - 1 {
            let Some((op, retries)) = self.queue.pop_front() else { break };
            let seq = self.written.wrapping_add(1).max(1);
            let at = self.block + (PRG_CMD_BASE + (seq as usize % PRG_CMD_CAP) * PRG_CMD_SIZE) as u32;
            let mut bytes = op.to_raw_cmd(seq).encode();
            bytes[CMD_SEQ..CMD_SEQ + 4].fill(0);
            memory.write_bytes(at, &bytes);
            let _ = write_u32(memory, at + CMD_SEQ as u32, seq);
            self.in_flight.insert(seq, (op, retries));
            self.written = seq;
            let _ = write_u32(memory, self.block + PRG_CMD_WRITTEN as u32, seq);
        }
    }
}

fn read_counters(memory: &mut Memory, block: u32) -> ProgCounters {
    let mut c = [0u32; PRG_COUNTER_COUNT];
    for (i, value) in c.iter_mut().enumerate() {
        *value = read_u32(memory, block + (PRG_COUNTERS + i * 4) as u32).unwrap_or(0);
    }
    ProgCounters {
        flags: c[0],
        events: c[1],
        grants: c[2],
        slots: c[3],
        keys: c[4],
        skipped: c[5],
        done: c[6],
        not_now: c[7],
        refused: c[8],
        interrupted: c[9],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn evt(sender: u32, id: u32, change: ProgChange) -> ProgEvent {
        ProgEvent { sender, id, change }
    }

    #[test]
    fn idempotency_across_event_types() {
        let mut state = ProgState::new();
        let src_chest = SourceKey { course: 4, flag_kind: 3, flag_index: 12 };
        let events = [
            evt(1, 1, ProgChange::Flag { course: 4, stage: 1, kind: 1, index: 3, value: true }),
            evt(1, 2, ProgChange::Flag { course: 4, stage: 1, kind: 2, index: 7, value: true }),
            evt(1, 3, ProgChange::Flag { course: 4, stage: 1, kind: 3, index: 12, value: true }),
            evt(1, 4, ProgChange::Flag { course: 0, stage: 0, kind: 4, index: 0x219, value: true }),
            evt(1, 5, ProgChange::GrantItem { item_id: 0x0D, origin_course: 4, source: None }),
            evt(1, 8, ProgChange::Heart { container: false, source: Some(src_chest) }),
            evt(1, 9, ProgChange::MaiamaiAdd { source: None }),
            evt(1, 10, ProgChange::Bottle { action: BottleAction::Empty, source: None }),
            evt(1, 11, ProgChange::GrantItem { item_id: 0x45, origin_course: 0, source: None }),
        ];

        for e in &events {
            assert!(e.sane(), "expected sane event: {e:?}");
            let first = state.apply_remote(e);
            assert!(!first.is_empty(), "first apply must emit replay op for {e:?}");
            let second = state.apply_remote(e);
            assert!(second.is_empty(), "duplicate apply must emit nothing for {e:?}");
        }
        assert_eq!(state.slot_level(0x08), 2);
        assert_eq!(state.slot_level(SLOT_STAMINA_SCROLL), 2);
        assert_eq!(state.heart_pieces(), 1);
        assert_eq!(state.maiamai_total(), 1);
        assert_eq!(state.bottles(), 1);
        assert!(state.event_flag(0x219));
    }

    #[test]
    fn simultaneous_two_player_chest_open_gives_flag_to_both_and_reward_once() {
        let chest_key = SourceKey { course: 5, flag_kind: 3, flag_index: 21 };
        let p1_flag = evt(1, 1, ProgChange::Flag { course: 5, stage: 2, kind: 3, index: 21, value: true });
        let p1_item = evt(1, 2, ProgChange::GrantItem { item_id: 0x08, origin_course: 5, source: Some(chest_key) });
        let p2_flag = evt(2, 1, ProgChange::Flag { course: 5, stage: 2, kind: 3, index: 21, value: true });
        let p2_item = evt(2, 2, ProgChange::GrantItem { item_id: 0x08, origin_course: 5, source: Some(chest_key) });

        // Client 1 opened locally, then receives Client 2's packets.
        let mut p1 = ProgState::new();
        assert!(p1.apply_local(&p1_flag).broadcast);
        assert!(p1.apply_local(&p1_item).broadcast);
        assert!(p1.apply_remote(&p2_flag).is_empty());
        assert!(p1.apply_remote(&p2_item).is_empty());
        assert!(p1.course_flag(5, 21));
        assert_eq!(p1.heart_pieces(), 1);

        // Client 2 also opened locally, then receives Client 1's packets.
        let mut p2 = ProgState::new();
        assert!(p2.apply_local(&p2_flag).broadcast);
        assert!(p2.apply_local(&p2_item).broadcast);
        assert!(p2.apply_remote(&p1_flag).is_empty());
        assert!(p2.apply_remote(&p1_item).is_empty());
        assert!(p2.course_flag(5, 21));
        assert_eq!(p2.heart_pieces(), 1);

        // Client 3 (observer) gets both; flag applied once, heart piece applied once.
        let mut p3 = ProgState::new();
        assert_eq!(p3.apply_remote(&p1_flag).len(), 1);
        assert_eq!(p3.apply_remote(&p1_item).len(), 1);
        assert!(p3.apply_remote(&p2_flag).is_empty());
        assert!(p3.apply_remote(&p2_item).is_empty());
        assert_eq!(p3.heart_pieces(), 1);
        assert_eq!(p3.claim_owner(chest_key), Some(1));

        // Deterministic tie-break check.
        let c1 = ChestClaim { sender: 2, seq: 10, source: chest_key };
        let c2 = ChestClaim { sender: 1, seq: 10, source: chest_key };
        let c3 = ChestClaim { sender: 9, seq: 9, source: chest_key };
        assert_eq!(arbitrate_chest_claim(c1, c2).sender, 1);
        assert_eq!(arbitrate_chest_claim(c2, c3).sender, 9);
    }

    #[test]
    fn keys_stay_with_the_finder_and_a_door_race_gives_one_key_back() {
        // The key items themselves are never shared, wherever they come from.
        let chest = SourceKey { course: 7, flag_kind: 3, flag_index: 4 };
        for key in KEY_ITEMS_LOCAL {
            assert!(!evt(1, 1, ProgChange::GrantItem { item_id: key, origin_course: 7, source: Some(chest) }).sane());
        }
        // Only the chest's flag goes over, so the other player cannot loot it again.
        let mut other = ProgState::new();
        let ops = other.apply_remote(&evt(1, 2, ProgChange::Flag { course: 7, stage: 3, kind: 3, index: 4, value: true }));
        assert_eq!(ops, vec![ReplayOp::SetFlag { kind: 3, index: 4, value: true, course: 7, stage: 0 }]);

        // A door opened by one player costs the others nothing.
        let door = SourceKey { course: 7, flag_kind: 3, flag_index: 5 };
        let spend = |sender: u32, is_boss: bool| evt(sender, 10, ProgChange::DoorSpend { course: 7, is_boss, door });
        assert!(other.apply_remote(&spend(1, false)).is_empty());

        // Both spend on the same door before hearing of each other: player 1 keeps the
        // spend, player 2 gets the key back, once, in either order.
        let refund = vec![ReplayOp::KeyRefund { course: 7, is_boss: false }];
        let mut p1 = ProgState::new();
        assert_eq!(p1.apply_local(&spend(1, false)), LocalApplied { broadcast: true, replay: Vec::new() });
        assert!(p1.apply_remote(&spend(2, false)).is_empty());

        let mut p2 = ProgState::new();
        assert!(p2.apply_local(&spend(2, false)).replay.is_empty());
        assert_eq!(p2.apply_remote(&spend(1, false)), refund);
        assert!(p2.apply_remote(&spend(1, false)).is_empty());

        let mut late = ProgState::new();
        assert!(late.apply_remote(&spend(1, false)).is_empty());
        assert_eq!(late.apply_local(&spend(2, false)).replay, refund);

        let mut p3 = ProgState::new();
        assert!(p3.apply_local(&spend(3, true)).replay.is_empty());
        assert_eq!(p3.apply_remote(&spend(2, true)), vec![ReplayOp::KeyRefund { course: 7, is_boss: true }]);
        assert!(p3.apply_remote(&spend(1, true)).is_empty());

        // Door spends come from the ring with the door's flag, and the refund goes back as a command.
        let cap = RawCapEntry { seq: 3, cap_type: CAP_TYPE_KEY, a: CAP_KEY_SMALL_SPEND, b: (3 << 16) | 5, c: 1, course: 7, stage: 3, caller_lr: LR_DOOR_KEY_SPEND };
        assert_eq!(cap.to_change(), Some(ProgChange::DoorSpend { course: 7, is_boss: false, door }));
        let boss = RawCapEntry { a: CAP_KEY_BOSS_SPEND, caller_lr: LR_DOOR_BOSS_SPEND, ..cap };
        assert_eq!(boss.to_change(), Some(ProgChange::DoorSpend { course: 7, is_boss: true, door }));
        assert!(!RawCapEntry { c: 0, ..cap }.sane());
        assert!(!RawCapEntry { b: (2 << 16) | 5, ..cap }.sane());
        assert!(!RawCapEntry { a: 2, ..cap }.sane());
        assert!(!RawCapEntry { c: 2, ..boss }.sane());
        let cmd = ReplayOp::KeyRefund { course: 7, is_boss: true }.to_raw_cmd(4);
        assert_eq!(RawCmdEntry::decode(&cmd.encode()).and_then(|cmd| cmd.to_replay_op()), Some(ReplayOp::KeyRefund { course: 7, is_boss: true }));
    }

    #[test]
    fn a_chest_or_door_another_player_opened_first_gives_and_costs_nothing() {
        let hb = 1000;
        assert!(set_again_skips(hb, hb - 40, LR_CHEST_OPEN_FLAG, LR_OBJ_GET_ITEM_GRANT));
        assert!(set_again_skips(hb, hb - SET_AGAIN_GRANT_WINDOW, LR_CHEST_OPEN_FLAG, LR_OBJ_GET_ITEM_GRANT));
        assert!(!set_again_skips(hb, hb - SET_AGAIN_GRANT_WINDOW - 1, LR_CHEST_OPEN_FLAG, LR_OBJ_GET_ITEM_GRANT));
        assert!(!set_again_skips(hb, 0, LR_CHEST_OPEN_FLAG, LR_OBJ_GET_ITEM_GRANT));
        assert!(!set_again_skips(hb, hb, LR_CHEST_OPEN_FLAG, LR_MILK_TURNIN));
        assert!(set_again_skips(hb, hb, LR_DOOR_KEY_FLAG, LR_DOOR_KEY_SPEND));
        assert!(set_again_skips(hb, hb - 1, LR_DOOR_BOSS_FLAG, LR_DOOR_BOSS_SPEND | 1));
        assert!(!set_again_skips(hb, hb - 2, LR_DOOR_KEY_FLAG, LR_DOOR_KEY_SPEND));
        assert!(!set_again_skips(hb, hb, LR_DOOR_KEY_FLAG, LR_DOOR_BOSS_SPEND));
        assert!(!set_again_skips(hb, hb, LR_DOOR_BOSS_FLAG, LR_OBJ_GET_ITEM_GRANT));
        assert!(set_again_skips(3, u32::MAX - 2, LR_CHEST_OPEN_FLAG, LR_OBJ_GET_ITEM_GRANT));
    }

    #[test]
    fn handing_in_the_premium_milk_is_taken_from_the_bottle_write() {
        // 0x0030B008 writes the bottle's slot from 2 (held) to 0
        let turn_in = RawCapEntry { seq: 9, cap_type: CAP_TYPE_SLOT, a: 0x14, b: 0, c: 2, course: 0, stage: 0, caller_lr: LR_MILK_TURNIN };
        assert_eq!(RawCapEntry::decode(&turn_in.encode()), Some(turn_in));
        assert_eq!(turn_in.to_change(), Some(ProgChange::Bottle { action: BottleAction::ClearQuest, source: None }));
        // Any other bottle write stays local.
        assert_eq!(RawCapEntry { caller_lr: 0x0030_0000, ..turn_in }.to_change(), None);
        assert_eq!(RawCapEntry { b: 2, c: 0, ..turn_in }.to_change(), None);
        assert!(!RawCapEntry { c: 3, ..turn_in }.sane());
    }

    #[test]
    fn ravio_and_gear_monotonicity_rejects_death_reclaim() {
        let mut state = ProgState::new();
        // 0 -> 1 (rented)
        assert_eq!(state.apply_remote(&evt(1, 1, ProgChange::GrantItem { item_id: 0x24, origin_course: 0, source: None })).len(), 1);
        assert_eq!(state.slot_level(0x08), 1);

        // Death reclaim 1 -> 0 must be ignored on remote and filtered on RawCapEntry.
        assert!(state.apply_remote(&evt(1, 2, ProgChange::Slot { slot: 0x08, level: 0, stamina_scroll: false })).is_empty());
        assert_eq!(state.slot_level(0x08), 1);

        let reclaim_cap = RawCapEntry { seq: 5, cap_type: CAP_TYPE_SLOT, a: 0x08, b: 0, c: 1, course: 0, stage: 0, caller_lr: LR_RAVIO_RECLAIM };
        assert!(reclaim_cap.to_change().is_none());

        // 1 -> 2 (bought) -> 3 (Nice), then reject 3 -> 1.
        assert_eq!(state.apply_remote(&evt(1, 3, ProgChange::GrantItem { item_id: 0x0D, origin_course: 0, source: None })).len(), 1);
        assert_eq!(state.slot_level(0x08), 2);
        assert_eq!(state.apply_remote(&evt(1, 4, ProgChange::GrantItem { item_id: 0x51, origin_course: 0, source: None })).len(), 1);
        assert_eq!(state.slot_level(0x08), 3);
        assert!(state.apply_remote(&evt(2, 1, ProgChange::GrantItem { item_id: 0x24, origin_course: 0, source: None })).is_empty());
        assert_eq!(state.slot_level(0x08), 3);

        // Captain's sword package: Unobtained -> Held(2) -> TurnedIn(0), cannot revert to Held(2).
        assert_eq!(state.apply_remote(&evt(1, 5, ProgChange::GrantItem { item_id: 0x3D, origin_course: 0, source: None })).len(), 1);
        assert_eq!(state.slot_level(SLOT_SWORD_PKG), 2);
        assert_eq!(state.apply_remote(&evt(1, 6, ProgChange::SwordPkgClear)).len(), 1);
        assert_eq!(state.slot_level(SLOT_SWORD_PKG), 0);
        assert!(state.apply_remote(&evt(2, 2, ProgChange::GrantItem { item_id: 0x3D, origin_course: 0, source: None })).is_empty());
        assert_eq!(state.sword_pkg(), QuestStep::TurnedIn);
    }

    #[test]
    fn hearts_maiamais_bottles_and_sages_rules() {
        let mut state = ProgState::new();
        // 4 heart pieces roll over to +4 max_health (12 -> 16), plus 1 container -> 20.
        for i in 1..=4u32 {
            state.apply_remote(&evt(1, i, ProgChange::GrantItem { item_id: 0x08, origin_course: 0, source: None }));
        }
        assert_eq!((state.max_health(), state.heart_pieces()), (16, 0));
        state.apply_remote(&evt(1, 5, ProgChange::GrantItem { item_id: 0x04, origin_course: 2, source: None }));
        assert_eq!((state.max_health(), state.heart_pieces()), (20, 0));

        // Maiamai add + spend + Nice item sync.
        for i in 10..=24u32 {
            state.apply_remote(&evt(1, i, ProgChange::GrantItem { item_id: 0x32, origin_course: 0, source: None }));
        }
        assert_eq!((state.maiamai_total(), state.maiamai_unspent()), (15, 15));
        state.apply_remote(&evt(1, 25, ProgChange::MaiamaiSpend { count: 10 }));
        assert_eq!((state.maiamai_total(), state.maiamai_unspent()), (15, 5));

        // Out-of-order Bottle MilkUpgrade before Letter still completes cleanly and ignores late Letter.
        let ops = state.apply_remote(&evt(1, 30, ProgChange::GrantItem { item_id: 0x4A, origin_course: 0, source: None }));
        assert_eq!(state.bottle_quest(), BottleQuestState::PremiumMilk);
        assert!(ops.contains(&ReplayOp::BottleQuest { action: BOTTLE_ACTION_LETTER, target_content: 0x0B, refresh_hud: true }));
        assert!(ops.contains(&ReplayOp::BottleQuest { action: BOTTLE_ACTION_MILK_UPGRADE, target_content: 0x0D, refresh_hud: true }));
        assert!(state.apply_remote(&evt(2, 31, ProgChange::GrantItem { item_id: 0x49, origin_course: 0, source: None })).is_empty());
        assert_eq!(state.apply_remote(&evt(1, 32, ProgChange::Bottle { action: BottleAction::ClearQuest, source: None })).len(), 1);
        assert_eq!(state.bottle_quest(), BottleQuestState::TurnedIn);

        // Sages & Master Ore set 0x3BB.
        for (i, &sage) in SAGE_EVENT_FLAGS.iter().enumerate() {
            state.apply_remote(&evt(1, 40 + i as u32, ProgChange::Flag { course: 0, stage: 0, kind: 4, index: sage, value: true }));
            assert!(state.event_flag(sage));
        }
        let ore_ops = state.apply_remote(&evt(1, 50, ProgChange::GrantItem { item_id: 0x42, origin_course: 3, source: None }));
        assert_eq!(ore_ops.len(), 2);
        assert!(state.event_flag(ORE_EVENT_FLAG));
        assert_eq!(state.slot_level(0x29), 2);
    }

    #[test]
    fn sane_rejects_every_out_of_bounds_and_excluded_value() {
        // kind 0 excluded
        assert!(!evt(1, 1, ProgChange::Flag { course: 0, stage: 1, kind: 0, index: 1, value: true }).sane());
        // kind > 4 excluded
        assert!(!evt(1, 1, ProgChange::Flag { course: 0, stage: 1, kind: 5, index: 1, value: true }).sane());
        // kind 1 index 0 & >= 32 excluded; kind 2 >= 256 excluded; kind 3 index 0 IS valid (compass), >= 256 invalid
        assert!(!evt(1, 1, ProgChange::Flag { course: 0, stage: 1, kind: 1, index: 0, value: true }).sane());
        assert!(!evt(1, 1, ProgChange::Flag { course: 0, stage: 1, kind: 1, index: 32, value: true }).sane());
        assert!(!evt(1, 1, ProgChange::Flag { course: 0, stage: 1, kind: 2, index: 256, value: true }).sane());
        assert!(evt(1, 1, ProgChange::Flag { course: 2, stage: 0, kind: 3, index: 0, value: true }).sane());
        assert!(!evt(1, 1, ProgChange::Flag { course: 2, stage: 0, kind: 3, index: 256, value: true }).sane());
        // course >= 64 invalid
        assert!(!evt(1, 1, ProgChange::Flag { course: 64, stage: 0, kind: 3, index: 1, value: true }).sane());
        // kind 4 event flag bounds & local exclusion
        assert!(!evt(1, 1, ProgChange::Flag { course: 0, stage: 0, kind: 4, index: 0, value: true }).sane());
        assert!(!evt(1, 1, ProgChange::Flag { course: 0, stage: 0, kind: 4, index: 1017, value: true }).sane());
        assert!(!evt(1, 1, ProgChange::Flag { course: 0, stage: 0, kind: 4, index: 0x37E, value: true }).sane());
        // rupees & albw_world items & local consumables & out-of-range item_id rejected
        for bad_item in [0x00u16, 0x01, 0x02, 0x05, 0x06, 0x07, 0x2D, 0x2E, 0x5B, 0x3A, 0x3B, 0x3C, 0x5A, 0x14, 0x5C, 0x5E, 0x61] {
            assert!(!evt(1, 1, ProgChange::GrantItem { item_id: bad_item, origin_course: 0, source: None }).sane(), "item 0x{bad_item:02X} should be rejected");
        }
        // slots & levels
        assert!(!evt(1, 1, ProgChange::Slot { slot: 0x05, level: 2, stamina_scroll: false }).sane());
        assert!(!evt(1, 1, ProgChange::Slot { slot: 0x08, level: 4, stamina_scroll: false }).sane());
        assert!(!evt(1, 1, ProgChange::Slot { slot: 45, level: 1, stamina_scroll: false }).sane());
        assert!(!evt(1, 1, ProgChange::Slot { slot: 0x08, level: 2, stamina_scroll: true }).sane());
        // door spends, maiamai, id == 0
        let door = SourceKey { course: 1, flag_kind: 3, flag_index: 9 };
        assert!(evt(1, 1, ProgChange::DoorSpend { course: 1, is_boss: false, door }).sane());
        assert!(!evt(1, 1, ProgChange::DoorSpend { course: 64, is_boss: false, door: SourceKey { course: 64, ..door } }).sane());
        assert!(!evt(1, 1, ProgChange::DoorSpend { course: 2, is_boss: false, door }).sane());
        assert!(!evt(1, 1, ProgChange::DoorSpend { course: 1, is_boss: true, door: SourceKey { flag_kind: 2, ..door } }).sane());
        assert!(!evt(1, 1, ProgChange::MaiamaiSpend { count: 0 }).sane());
        assert!(!evt(1, 1, ProgChange::MaiamaiSpend { count: 101 }).sane());
        assert!(!evt(1, 0, ProgChange::SwordPkgClear).sane());

        // Snapshot bounds check
        let mut bad_snap = ProgSnapshot::default();
        bad_snap.max_health = 84;
        assert!(!bad_snap.sane());
        let mut bad_maiamai = ProgSnapshot::default();
        bad_maiamai.maiamai_total = 10;
        bad_maiamai.maiamai_spent = 11;
        assert!(!bad_maiamai.sane());
        let mut bad_bottles = ProgSnapshot::default();
        bad_bottles.bottles = 6;
        assert!(!bad_bottles.sane());
    }

    #[test]
    fn join_snapshot_merge_is_commutative_idempotent_and_catches_up() {
        let mut host = ProgState::new();
        host.apply_remote(&evt(1, 1, ProgChange::Flag { course: 3, stage: 0, kind: 3, index: 0, value: true }));
        host.apply_remote(&evt(1, 2, ProgChange::Flag { course: 0, stage: 0, kind: 4, index: 0x219, value: true }));
        host.apply_remote(&evt(1, 3, ProgChange::GrantItem { item_id: 0x1D, origin_course: 0, source: None }));
        host.apply_remote(&evt(1, 4, ProgChange::GrantItem { item_id: 0x4D, origin_course: 0, source: None }));
        host.apply_remote(&evt(1, 6, ProgChange::GrantItem { item_id: 0x04, origin_course: 3, source: None }));
        host.apply_remote(&evt(1, 7, ProgChange::GrantItem { item_id: 0x32, origin_course: 0, source: None }));
        host.apply_remote(&evt(1, 8, ProgChange::GrantItem { item_id: 0x13, origin_course: 0, source: None }));

        let mut peer = ProgState::new();
        peer.apply_remote(&evt(2, 1, ProgChange::GrantItem { item_id: 0x0C, origin_course: 0, source: None }));
        peer.apply_remote(&evt(2, 2, ProgChange::Flag { course: 0, stage: 0, kind: 4, index: 0x22D, value: true }));

        let snap_h = host.to_snapshot();
        let snap_p = peer.to_snapshot();
        assert!(snap_h.sane() && snap_p.sane());

        // Commutativity: merge(H, P) == merge(P, H)
        let mut ab = ProgState::new();
        assert!(!ab.merge_snapshot(&snap_h).is_empty());
        ab.merge_snapshot(&snap_p);

        let mut ba = ProgState::new();
        ba.merge_snapshot(&snap_p);
        ba.merge_snapshot(&snap_h);
        assert_eq!(ab.to_snapshot(), ba.to_snapshot());

        // Idempotency: merging again emits nothing.
        assert!(ab.merge_snapshot(&snap_h).is_empty());
        assert!(ab.merge_snapshot(&snap_p).is_empty());
        assert_eq!(ab.slot_level(SLOT_SWORD), 4);
        assert_eq!(ab.slot_level(0x09), 3);
        assert_eq!(ab.slot_level(0x02), 2);
        assert_eq!(ab.max_health(), 16);
        assert!(ab.course_flag(3, 0));
        assert_eq!(ab.event_flag(0x219), events_shared());
        assert_eq!(ab.event_flag(0x22D), events_shared());

        // Postcard roundtrip on ProgSnapshot & ProgEvent.
        let encoded_snap = snap_h.encode().unwrap();
        let decoded_snap = ProgSnapshot::decode(&encoded_snap).unwrap();
        assert_eq!(decoded_snap, snap_h);
        assert!(decoded_snap.sane());

        let sample = evt(1, 99, ProgChange::GrantItem { item_id: 0x45, origin_course: 2, source: Some(SourceKey { course: 2, flag_kind: 3, flag_index: 9 }) });
        let wire = sample.encode().unwrap();
        assert_eq!(ProgEvent::decode(&wire), Some(sample));
        assert!(ProgEvent::decode(&wire[..wire.len() - 1]).is_none());
    }

    #[test]
    fn binary_ring_entry_encode_decode_and_validation() {
        let cap = RawCapEntry {
            seq: 7,
            cap_type: CAP_TYPE_GRANT,
            a: 0x08,
            b: (3 << 16) | 19,
            c: 1,
            course: 5,
            stage: 2,
            caller_lr: 0x0028_EE1C,
        };
        let buf = cap.encode();
        assert_eq!(RawCapEntry::decode(&buf), Some(cap));
        assert_eq!(
            cap.to_change(),
            Some(ProgChange::GrantItem {
                item_id: 0x08,
                origin_course: 5,
                source: Some(SourceKey { course: 5, flag_kind: 3, flag_index: 19 }),
            })
        );
        // Short slice and invalid kind/seq rejected without panic.
        assert!(RawCapEntry::decode(&buf[..PRG_CAP_SIZE - 1]).is_none());
        let bad_kind = RawCapEntry { seq: 1, cap_type: CAP_TYPE_FLAG, a: 0, b: 1, c: 1, course: 0, stage: 1, caller_lr: 0 };
        assert!(RawCapEntry::decode(&bad_kind.encode()).is_none());
        let bad_grant_src = RawCapEntry { b: 0x0103_0005, ..cap };
        assert!(!bad_grant_src.sane());
        assert!(RawCapEntry::decode(&bad_grant_src.encode()).is_none());
        let bad_seq = RawCapEntry { seq: 0, ..cap };
        assert!(RawCapEntry::decode(&bad_seq.encode()).is_none());

        // Command entry roundtrip via ReplayOp.
        let op = ReplayOp::SetSlot { slot: 0x26, level: 2, mode: SLOT_MODE_STAMINA_SCROLL, refresh_hud: false };
        let cmd = op.to_raw_cmd(12);
        let cmd_buf = cmd.encode();
        assert_eq!(RawCmdEntry::decode(&cmd_buf), Some(cmd));
        assert_eq!(cmd.to_replay_op(), Some(op));
        assert!(RawCmdEntry::decode(&cmd_buf[..PRG_CMD_SIZE - 1]).is_none());
        let bad_cmd = RawCmdEntry { op: 99, ..cmd };
        assert!(RawCmdEntry::decode(&bad_cmd.encode()).is_none());
    }

    const BLOCK: u32 = 0x0901_0000;

    fn prog_memory() -> Memory {
        use zakuro_core::memory::{MemoryRegion, MemoryState, Permission};
        let mut memory = Memory::new(false, 64 * 1024 * 1024);
        let block = memory.phys.allocate(MemoryRegion::Application, PROG_SIZE as u32).unwrap();
        memory.map(BLOCK, block.addr, PROG_SIZE as u32, Permission::RW, MemoryState::Private);
        memory
    }

    fn caught(memory: &mut Memory, entry: RawCapEntry) {
        memory.write_bytes(BLOCK + (PRG_CAP_BASE + (entry.seq as usize % PRG_CAP_CAP) * PRG_CAP_SIZE) as u32, &entry.encode());
        assert!(write_u32(memory, BLOCK + PRG_CAP_HEAD as u32, entry.seq));
    }

    fn commands(memory: &mut Memory) -> Vec<ReplayOp> {
        let written = read_u32(memory, BLOCK + PRG_CMD_WRITTEN as u32).unwrap();
        let mut ops = Vec::new();
        let mut done = read_u32(memory, BLOCK + PRG_CMD_DONE as u32).unwrap();
        while done != written {
            done += 1;
            let mut bytes = [0u8; PRG_CMD_SIZE];
            memory.read_bytes(BLOCK + (PRG_CMD_BASE + (done as usize % PRG_CMD_CAP) * PRG_CMD_SIZE) as u32, &mut bytes);
            let cmd = RawCmdEntry::decode(&bytes).unwrap();
            assert_eq!(cmd.seq, done);
            ops.push(cmd.to_replay_op().unwrap());
        }
        assert!(write_u32(memory, BLOCK + PRG_CMD_DONE as u32, done));
        ops
    }

    #[test]
    fn a_chest_opened_here_goes_out_and_one_opened_there_comes_back_as_commands() {
        let mut memory = prog_memory();
        let mut progress = Progress::default();
        progress.attach(&mut memory, BLOCK, true);
        assert_eq!(read_u32(&mut memory, BLOCK + PRG_ENABLED as u32), Some(1));

        let source = SourceKey { course: 5, flag_kind: 3, flag_index: 21 };
        caught(&mut memory, RawCapEntry { seq: 1, cap_type: CAP_TYPE_FLAG, a: 3, b: 21, c: 1, course: 5, stage: 2, caller_lr: LR_CHEST_OPEN_FLAG });
        caught(&mut memory, RawCapEntry { seq: 2, cap_type: CAP_TYPE_GRANT, a: 0x08, b: (3 << 16) | 21, c: 1, course: 5, stage: 2, caller_lr: LR_OBJ_GET_ITEM_GRANT });
        let out = progress.frame(&mut memory, 7, true);
        assert_eq!(out.iter().map(|event| event.change).collect::<Vec<_>>(), vec![
            ProgChange::Flag { course: 5, stage: 2, kind: 3, index: 21, value: true },
            ProgChange::GrantItem { item_id: 0x08, origin_course: 5, source: Some(source) },
        ]);
        assert!(out.iter().all(|event| event.sender == 7) && out[0].id != out[1].id);
        assert_eq!(read_u32(&mut memory, BLOCK + PRG_CAP_READ as u32), Some(2));
        assert_eq!(progress.told(), out);

        // a fallen Link's game, an event flag, a rupee and a key are not told
        caught(&mut memory, RawCapEntry { seq: 3, cap_type: CAP_TYPE_FLAG, a: 3, b: 22, c: 1, course: 5, stage: 2, caller_lr: 0 });
        assert!(progress.frame(&mut memory, 7, false).is_empty());
        caught(&mut memory, RawCapEntry { seq: 4, cap_type: CAP_TYPE_FLAG, a: 4, b: 0x219, c: 1, course: 5, stage: 2, caller_lr: 0 });
        caught(&mut memory, RawCapEntry { seq: 5, cap_type: CAP_TYPE_GRANT, a: 0x06, b: 0, c: 0, course: 5, stage: 2, caller_lr: 0 });
        caught(&mut memory, RawCapEntry { seq: 6, cap_type: CAP_TYPE_GRANT, a: 0x01, b: 0, c: 0, course: 5, stage: 2, caller_lr: 0 });
        assert!(progress.frame(&mut memory, 7, true).is_empty());
        assert!(commands(&mut memory).is_empty());

        // the other's chest, item and rental come back as commands, the
        // rental not over the item bought
        let theirs = |id: u32, change: ProgChange| ProgEvent { sender: 9, id, change };
        progress.apply(&theirs(1, ProgChange::Flag { course: 5, stage: 2, kind: 3, index: 30, value: true }), true);
        progress.apply(&theirs(2, ProgChange::GrantItem { item_id: 0x08, origin_course: 5, source: Some(SourceKey { flag_index: 30, ..source }) }), true);
        progress.apply(&theirs(3, ProgChange::GrantItem { item_id: 0x0D, origin_course: 0, source: None }), true);
        progress.apply(&theirs(4, ProgChange::GrantItem { item_id: 0x24, origin_course: 0, source: None }), true);
        progress.apply(&theirs(4, ProgChange::GrantItem { item_id: 0x24, origin_course: 0, source: None }), true);
        assert!(progress.frame(&mut memory, 7, true).is_empty());
        assert_eq!(commands(&mut memory), vec![
            ReplayOp::SetFlag { kind: 3, index: 30, value: true, course: 5, stage: 0 },
            ReplayOp::HeartAdd { kind: HEART_KIND_PIECE, max_health: 12, heart_pieces: 2, heal_if_alive: true },
            ReplayOp::SetSlot { slot: 0x08, level: 2, mode: SLOT_MODE_MONOTONE_MAX, refresh_hud: true },
        ]);

        // a heart waits for a fallen Link to stand
        progress.apply(&theirs(5, ProgChange::Heart { container: true, source: None }), false);
        progress.frame(&mut memory, 7, false);
        assert!(commands(&mut memory).is_empty());
        progress.frame(&mut memory, 7, true);
        assert_eq!(commands(&mut memory).len(), 1);

        // a state loaded takes the rings back: read from where they are
        assert!(write_u32(&mut memory, BLOCK + PRG_CAP_HEAD as u32, 1));
        assert!(progress.frame(&mut memory, 7, true).is_empty());
        caught(&mut memory, RawCapEntry { seq: 2, cap_type: CAP_TYPE_FLAG, a: 3, b: 40, c: 1, course: 5, stage: 2, caller_lr: 0 });
        assert_eq!(progress.frame(&mut memory, 7, true).len(), 1);
    }

    #[test]
    fn flag_noise_filter_mutes_rapid_toggles() {
        let mut filter = FlagNoiseFilter::default();
        for frame in 0..6 {
            assert!(filter.allow(0x100, frame * 10));
        }
        assert!(!filter.allow(0x100, 60));
        assert!(filter.is_muted(0x100));
        assert!(filter.allow(0x101, 60));
    }

    #[test]
    fn attach_and_reattach_preserve_durable_ops() {
        let mut memory = prog_memory();
        let mut progress = Progress::default();
        let chest = ProgEvent { sender: 9, id: 1, change: ProgChange::Flag { course: 5, stage: 2, kind: 3, index: 11, value: true } };
        let sword = ProgEvent { sender: 9, id: 2, change: ProgChange::GrantItem { item_id: 0x1B, origin_course: 5, source: None } };
        let room_sw = ProgEvent { sender: 9, id: 3, change: ProgChange::Flag { course: 5, stage: 2, kind: 1, index: 4, value: true } };

        progress.apply(&chest, true);
        progress.apply(&sword, true);
        progress.attach(&mut memory, BLOCK, true);
        progress.frame(&mut memory, 7, true);
        assert_eq!(commands(&mut memory), vec![
            ReplayOp::SetFlag { kind: 3, index: 11, value: true, course: 5, stage: 0 },
            ReplayOp::GrantItem { item_id: 0x1B, origin_course: 5, refresh_hud: true },
        ]);

        // Fill command ring completely, then queue an ephemeral and a durable op.
        for i in 0..PRG_CMD_CAP {
            progress.apply(&ProgEvent { sender: 9, id: 10 + i as u32, change: ProgChange::Flag { course: 5, stage: 2, kind: 1, index: (1 + (i % 30)) as u16, value: true } }, true);
        }
        progress.frame(&mut memory, 7, true);
        progress.apply(&room_sw, true);
        let chest2 = ProgEvent { sender: 9, id: 500, change: ProgChange::Flag { course: 5, stage: 2, kind: 3, index: 12, value: true } };
        progress.apply(&chest2, true);
        assert!(progress.queue.iter().any(|(op, _)| matches!(op, ReplayOp::SetFlag { kind: 1, .. })));
        assert!(progress.queue.iter().any(|(op, _)| matches!(op, ReplayOp::SetFlag { kind: 3, index: 12, .. })));

        // Re-attach drops ephemeral ops but keeps durable queued & unacked in-flight ops.
        progress.attach(&mut memory, BLOCK, true);
        assert!(progress.queue.iter().all(|(op, _)| is_durable_replay_op(op)));
        assert!(progress.queue.iter().any(|(op, _)| matches!(op, ReplayOp::SetFlag { kind: 3, index: 12, .. })));
    }

    #[test]
    fn ephemeral_events_never_evict_durable_log_or_queue_entries() {
        let mut memory = prog_memory();
        let mut progress = Progress::default();
        progress.attach(&mut memory, BLOCK, true);

        let chest = RawCapEntry { seq: 1, cap_type: CAP_TYPE_FLAG, a: 3, b: 25, c: 1, course: 4, stage: 1, caller_lr: LR_CHEST_OPEN_FLAG };
        caught(&mut memory, chest);
        assert_eq!(progress.frame(&mut memory, 7, true).len(), 1);
        assert_eq!(progress.told().len(), 1);

        let mut seq = 1u32;
        for batch in 0..(OWN_LOG_MOST / 128 + 2) {
            for i in 0..128u32 {
                seq += 1;
                let entry = if (batch + i as usize) % 3 == 0 {
                    RawCapEntry { seq, cap_type: CAP_TYPE_FLAG, a: 1, b: 1 + (i % 30), c: (batch % 2) as u32, course: 4, stage: 1, caller_lr: 0 }
                } else if (batch + i as usize) % 3 == 1 {
                    RawCapEntry { seq, cap_type: CAP_TYPE_FLAG, a: 2, b: 1 + (i % 200), c: (batch % 2) as u32, course: 4, stage: 1, caller_lr: 0 }
                } else {
                    RawCapEntry { seq, cap_type: CAP_TYPE_KEY, a: CAP_KEY_SMALL_SPEND, b: (3 << 16) | (1 + (i % 200)), c: 1, course: 4, stage: 1, caller_lr: LR_DOOR_KEY_SPEND }
                };
                caught(&mut memory, entry);
            }
            let _ = progress.frame(&mut memory, 7, true);
        }
        assert_eq!(progress.told().len(), 1);
        assert_eq!(progress.told()[0].change, ProgChange::Flag { course: 4, stage: 1, kind: 3, index: 25, value: true });

        // Flooding remote ephemeral kind 1 ops must not evict durable kind 3 replay ops.
        let durable = ProgEvent { sender: 8, id: 1, change: ProgChange::Flag { course: 3, stage: 0, kind: 3, index: 44, value: true } };
        progress.apply(&durable, true);
        for i in 0..(REPLAY_QUEUE_CAP + 200) {
            progress.apply(&ProgEvent { sender: 8, id: 2 + i as u32, change: ProgChange::Flag { course: 3, stage: 1, kind: 1, index: 1 + (i % 30) as u16, value: (i % 2) == 0 } }, true);
        }
        assert_eq!(progress.queue.len(), REPLAY_QUEUE_CAP);
        assert!(progress.queue.iter().any(|(op, _)| *op == ReplayOp::SetFlag { kind: 3, index: 44, value: true, course: 3, stage: 0 }));
    }

    #[test]
    fn refused_durable_and_heart_commands_retry_while_ephemeral_do_not() {
        let mut memory = prog_memory();
        let mut progress = Progress::default();
        progress.attach(&mut memory, BLOCK, true);

        progress.apply(&ProgEvent { sender: 9, id: 1, change: ProgChange::Flag { course: 6, stage: 0, kind: 3, index: 15, value: true } }, true);
        progress.apply(&ProgEvent { sender: 9, id: 2, change: ProgChange::Flag { course: 6, stage: 1, kind: 1, index: 3, value: true } }, true);
        progress.apply(&ProgEvent { sender: 9, id: 3, change: ProgChange::Heart { container: true, source: None } }, true);
        progress.frame(&mut memory, 7, true);
        assert_eq!(read_u32(&mut memory, BLOCK + PRG_CMD_WRITTEN as u32), Some(3));

        for seq in 1..=3usize {
            let at = BLOCK + (PRG_CMD_BASE + (seq % PRG_CMD_CAP) * PRG_CMD_SIZE) as u32;
            assert!(write_u32(&mut memory, at + CMD_RESULT as u32, CMD_NOT_NOW));
        }
        assert!(write_u32(&mut memory, BLOCK + PRG_CMD_DONE as u32, 3));

        // While fallen, heart waits in held even after cooldown; kind 3 retries; kind 1 does not.
        for _ in 0..RETRY_DELAY_FRAMES + 1 {
            progress.frame(&mut memory, 7, false);
        }
        let retried = commands(&mut memory);
        assert_eq!(retried, vec![ReplayOp::SetFlag { kind: 3, index: 15, value: true, course: 6, stage: 0 }]);
        assert_eq!(progress.held.len(), 1);

        // Once standing again, held heart flushes.
        progress.frame(&mut memory, 7, true);
        assert_eq!(commands(&mut memory), vec![ReplayOp::HeartAdd { kind: HEART_KIND_CONTAINER, max_health: 16, heart_pieces: 0, heal_if_alive: true }]);
        assert_eq!(progress.in_flight.get(&5).map(|(_, retries)| *retries), Some(1));

        // Succeeding clears in_flight and never retries again.
        let at5 = BLOCK + (PRG_CMD_BASE + (5 % PRG_CMD_CAP) * PRG_CMD_SIZE) as u32;
        assert!(write_u32(&mut memory, at5 + CMD_RESULT as u32, CMD_APPLIED));
        assert!(write_u32(&mut memory, BLOCK + PRG_CMD_DONE as u32, 5));
        for _ in 0..RETRY_DELAY_FRAMES + 2 {
            progress.frame(&mut memory, 7, true);
        }
        assert!(progress.in_flight.is_empty());
        assert!(progress.retry_wait.is_empty());
    }

    #[test]
    fn refused_command_retries_stop_at_max_attempts_and_preserve_phase0_defaults() {
        assert!(!events_shared());
        assert_eq!(KEY_ITEMS_LOCAL, [0x01, 0x02]);

        let mut memory = prog_memory();
        let mut progress = Progress::default();
        progress.attach(&mut memory, BLOCK, true);
        caught(&mut memory, RawCapEntry { seq: 1, cap_type: CAP_TYPE_FLAG, a: 4, b: 0x219, c: 1, course: 0, stage: 0, caller_lr: 0 });
        assert!(progress.frame(&mut memory, 7, true).is_empty());
        assert!(progress.told().is_empty());

        progress.apply(&ProgEvent { sender: 9, id: 1, change: ProgChange::Flag { course: 6, stage: 0, kind: 3, index: 16, value: true } }, true);
        let mut attempts = 0usize;
        for _ in 0..(RETRY_DELAY_FRAMES as usize * (MAX_CMD_RETRIES as usize + 3)) {
            progress.frame(&mut memory, 7, true);
            let done = read_u32(&mut memory, BLOCK + PRG_CMD_DONE as u32).unwrap();
            let written = read_u32(&mut memory, BLOCK + PRG_CMD_WRITTEN as u32).unwrap();
            for seq in (done + 1)..=written {
                let at = BLOCK + (PRG_CMD_BASE + (seq as usize % PRG_CMD_CAP) * PRG_CMD_SIZE) as u32;
                assert!(write_u32(&mut memory, at + CMD_RESULT as u32, CMD_NOT_NOW));
                attempts += 1;
            }
            assert!(write_u32(&mut memory, BLOCK + PRG_CMD_DONE as u32, written));
        }
        assert_eq!(attempts, MAX_CMD_RETRIES as usize + 1);
        assert!(progress.in_flight.is_empty());
        assert!(progress.retry_wait.is_empty());
    }

    #[test]
    fn cap_head_jump_and_cmd_done_rollback_resync_cleanly() {
        let mut memory = prog_memory();
        let mut progress = Progress::default();
        progress.attach(&mut memory, BLOCK, true);

        // Jump far forward past PRG_CAP_CAP * 4.
        let far = PRG_CAP_CAP as u32 * 5;
        assert!(write_u32(&mut memory, BLOCK + PRG_CAP_HEAD as u32, far));
        assert!(progress.frame(&mut memory, 7, true).is_empty());
        assert_eq!(progress.cap_seq, far);
        assert_eq!(read_u32(&mut memory, BLOCK + PRG_CAP_READ as u32), Some(far));

        // Capture right after resync still works.
        caught(&mut memory, RawCapEntry { seq: far + 1, cap_type: CAP_TYPE_FLAG, a: 3, b: 19, c: 1, course: 2, stage: 0, caller_lr: LR_CHEST_OPEN_FLAG });
        assert_eq!(progress.frame(&mut memory, 7, true).len(), 1);

        // Rollback of PRG_CMD_DONE past PRG_CMD_CAP clears stale in_flight and resets written.
        progress.written = 200;
        progress.in_flight.insert(199, (ReplayOp::SetFlag { kind: 3, index: 19, value: true, course: 2, stage: 0 }, 0));
        assert!(write_u32(&mut memory, BLOCK + PRG_CMD_DONE as u32, 1));
        progress.frame(&mut memory, 7, true);
        assert_eq!(progress.written, 1);
        assert!(progress.in_flight.is_empty());
    }

    #[test]
    fn cmd_codes_and_interrupted_retry_policy() {
        assert_eq!((CMD_PENDING, CMD_APPLIED, CMD_NOT_NOW, CMD_REFUSED, CMD_INTERRUPTED, CMD_IN_PROGRESS), (0, 1, 2, 3, 4, 5));

        let mut memory = prog_memory();
        let mut progress = Progress::default();
        progress.attach(&mut memory, BLOCK, true);
        for i in 0..PRG_COUNTER_COUNT {
            assert!(write_u32(&mut memory, BLOCK + (PRG_COUNTERS + i * 4) as u32, 10 + i as u32));
        }
        let c = read_counters(&mut memory, BLOCK);
        assert_eq!((c.done, c.not_now, c.refused, c.interrupted), (16, 17, 18, 19));

        progress.apply(&ProgEvent { sender: 9, id: 1, change: ProgChange::Flag { course: 6, stage: 0, kind: 3, index: 17, value: true } }, true);
        progress.apply(&ProgEvent { sender: 9, id: 2, change: ProgChange::GrantItem { item_id: 0x1B, origin_course: 0, source: None } }, true);
        progress.apply(&ProgEvent { sender: 9, id: 3, change: ProgChange::Heart { container: true, source: None } }, true);
        progress.apply(&ProgEvent { sender: 9, id: 4, change: ProgChange::Flag { course: 6, stage: 0, kind: 3, index: 18, value: true } }, true);
        progress.frame(&mut memory, 7, true);
        assert_eq!(read_u32(&mut memory, BLOCK + PRG_CMD_WRITTEN as u32), Some(4));

        for (seq, result) in [(1usize, CMD_INTERRUPTED), (2, CMD_INTERRUPTED), (3, CMD_INTERRUPTED), (4, CMD_REFUSED)] {
            let at = BLOCK + (PRG_CMD_BASE + (seq % PRG_CMD_CAP) * PRG_CMD_SIZE) as u32;
            assert!(write_u32(&mut memory, at + CMD_RESULT as u32, result));
        }
        assert!(write_u32(&mut memory, BLOCK + PRG_CMD_DONE as u32, 4));

        for _ in 0..RETRY_DELAY_FRAMES + 1 {
            progress.frame(&mut memory, 7, true);
        }
        assert_eq!(commands(&mut memory), vec![ReplayOp::SetFlag { kind: 3, index: 17, value: true, course: 6, stage: 0 }]);
        assert!(progress.held.is_empty());
        assert_eq!(progress.in_flight.get(&5).map(|(_, retries)| *retries), Some(1));
    }

    #[test]
    fn ravio_suppress_flag_and_team_wipe_reclaim_preserve_bought_and_nice() {
        let mut memory = prog_memory();
        let mut progress = Progress::default();
        progress.attach(&mut memory, BLOCK, true);
        assert_eq!(read_u32(&mut memory, BLOCK + PRG_SUPPRESS_RECLAIM as u32), Some(0));

        progress.set_suppress_reclaim(&mut memory, true);
        assert_eq!(read_u32(&mut memory, BLOCK + PRG_SUPPRESS_RECLAIM as u32), Some(1));
        progress.attach(&mut memory, BLOCK, true);
        assert_eq!(read_u32(&mut memory, BLOCK + PRG_SUPPRESS_RECLAIM as u32), Some(1));

        let rent_bomb = ProgEvent { sender: 9, id: 1, change: ProgChange::GrantItem { item_id: 0x24, origin_course: 0, source: None } };
        let buy_bow = ProgEvent { sender: 9, id: 2, change: ProgChange::GrantItem { item_id: 0x0C, origin_course: 0, source: None } };
        let nice_rod = ProgEvent { sender: 9, id: 3, change: ProgChange::GrantItem { item_id: 0x4D, origin_course: 0, source: None } };
        progress.apply(&rent_bomb, true);
        progress.apply(&buy_bow, true);
        progress.apply(&nice_rod, true);
        caught(&mut memory, RawCapEntry { seq: 1, cap_type: CAP_TYPE_GRANT, a: 0x24, b: 0, c: 0, course: 0, stage: 0, caller_lr: LR_OBJ_GET_ITEM_GRANT });
        let _ = progress.frame(&mut memory, 7, true);
        let _ = commands(&mut memory);

        // Suppressed: local LR_RAVIO_RECLAIM and remote Slot(0) do nothing while teammate lives.
        caught(&mut memory, RawCapEntry { seq: 2, cap_type: CAP_TYPE_SLOT, a: 0x08, b: 0, c: 1, course: 0, stage: 0, caller_lr: LR_RAVIO_RECLAIM });
        assert!(progress.frame(&mut memory, 7, false).is_empty());
        assert_eq!(progress.state.slot_level(0x08), 1);
        progress.apply(&ProgEvent { sender: 9, id: 10, change: ProgChange::Slot { slot: 0x08, level: 0, stamina_scroll: false } }, false);
        assert_eq!(progress.state.slot_level(0x08), 1);

        // Team wipe opens grace window; LR_RAVIO_RECLAIM emits Slot(0) even when fallen and prunes rented lv1 from told().
        progress.set_suppress_reclaim(&mut memory, false);
        assert_eq!(read_u32(&mut memory, BLOCK + PRG_SUPPRESS_RECLAIM as u32), Some(0));
        caught(&mut memory, RawCapEntry { seq: 3, cap_type: CAP_TYPE_SLOT, a: 0x08, b: 0, c: 1, course: 0, stage: 0, caller_lr: LR_RAVIO_RECLAIM });
        let emitted = progress.frame(&mut memory, 7, false);
        assert_eq!(emitted.len(), 1);
        assert_eq!(emitted[0].change, ProgChange::Slot { slot: 0x08, level: 0, stamina_scroll: false });
        assert_eq!(progress.state.slot_level(0x08), 0);
        assert!(progress.told().is_empty());

        // Remote team-wipe Slot(0) drops rented lv1 even after waiting >10s on Game Over and flipping back to Alive within grace window.
        let mut mate = Progress::default();
        mate.attach(&mut memory, BLOCK, true);
        mate.set_suppress_reclaim(&mut memory, true);
        mate.apply(&rent_bomb, true);
        mate.apply(&buy_bow, true);
        mate.apply(&nice_rod, true);
        mate.set_suppress_reclaim(&mut memory, false);
        for _ in 0..RECLAIM_WINDOW_FRAMES + 10 {
            mate.frame(&mut memory, 8, false);
        }
        mate.set_suppress_reclaim(&mut memory, true);
        mate.apply(&emitted[0], false);
        mate.apply(&ProgEvent { sender: 7, id: 90, change: ProgChange::Slot { slot: 0x02, level: 0, stamina_scroll: false } }, false);
        mate.apply(&ProgEvent { sender: 7, id: 91, change: ProgChange::Slot { slot: 0x09, level: 0, stamina_scroll: false } }, false);
        mate.frame(&mut memory, 8, false);
        assert_eq!(mate.state.slot_level(0x08), 0);
        assert_eq!(mate.state.slot_level(0x02), 2);
        assert_eq!(mate.state.slot_level(0x09), 3);
        let ops = commands(&mut memory);
        assert_eq!(ops, vec![
            ReplayOp::SetSlot { slot: 0x08, level: 1, mode: SLOT_MODE_MONOTONE_MAX, refresh_hud: true },
            ReplayOp::SetSlot { slot: 0x02, level: 2, mode: SLOT_MODE_MONOTONE_MAX, refresh_hud: true },
            ReplayOp::SetSlot { slot: 0x09, level: 3, mode: SLOT_MODE_MONOTONE_MAX, refresh_hud: true },
            ReplayOp::SetSlot { slot: 0x08, level: 0, mode: SLOT_MODE_RECLAIM_RENTED, refresh_hud: true },
        ]);

        // Once RECLAIM_WINDOW_FRAMES elapse while suppressed, late Slot(0) is ignored again.
        mate.apply(&ProgEvent { sender: 9, id: 4, change: ProgChange::GrantItem { item_id: 0x25, origin_course: 0, source: None } }, true);
        for _ in 0..RECLAIM_WINDOW_FRAMES {
            mate.frame(&mut memory, 8, true);
        }
        mate.apply(&ProgEvent { sender: 7, id: 92, change: ProgChange::Slot { slot: 0x0B, level: 0, stamina_scroll: false } }, false);
        assert_eq!(mate.state.slot_level(0x0B), 1);
    }

    #[test]
    fn drop_rented_on_team_wipe_clears_only_level_one_slots() {
        let mut state = ProgState::new();
        state.apply_remote(&evt(1, 1, ProgChange::GrantItem { item_id: 0x1B, origin_course: 0, source: None }));
        state.apply_remote(&evt(1, 2, ProgChange::GrantItem { item_id: 0x24, origin_course: 0, source: None }));
        state.apply_remote(&evt(1, 3, ProgChange::GrantItem { item_id: 0x0C, origin_course: 0, source: None }));
        state.apply_remote(&evt(1, 4, ProgChange::GrantItem { item_id: 0x4D, origin_course: 0, source: None }));
        let ops = state.drop_rented_on_team_wipe();
        assert_eq!(ops, vec![ReplayOp::SetSlot { slot: 0x08, level: 0, mode: SLOT_MODE_RECLAIM_RENTED, refresh_hud: true }]);
        assert_eq!(state.slot_level(0x08), 0);
        assert_eq!(state.slot_level(0x02), 2);
        assert_eq!(state.slot_level(0x09), 3);
        assert_eq!(state.slot_level(SLOT_SWORD), 2);
    }

    #[test]
    fn snapshot_consolidates_a_and_b_for_c_and_survives_log_eviction() {
        let mut a = Progress::default();
        let mut b = Progress::default();
        // Over 1200 persisted kind 3 chest/door flags from A and B (exceeds OWN_LOG_MOST = 1024).
        let mut memory = prog_memory();
        a.attach(&mut memory, BLOCK, true);
        let mut seq = 0u32;
        for c in 0..8u8 {
            for idx in 0..160u16 {
                seq += 1;
                caught(&mut memory, RawCapEntry { seq, cap_type: CAP_TYPE_FLAG, a: 3, b: idx as u32, c: 1, course: c as u32, stage: 0, caller_lr: 0 });
                if seq % 128 == 0 {
                    let _ = a.frame(&mut memory, 10, true);
                }
            }
        }
        let _ = a.frame(&mut memory, 10, true);
        assert_eq!(a.told().len(), OWN_LOG_MOST);

        // B adds Compass (index 0), Master Sword, Nice Bow, Heart Container, Heart Piece, Maiamai, Empty Bottle.
        for (id, change) in [
            (1u32, ProgChange::Flag { course: 12, stage: 0, kind: 3, index: 0, value: true }),
            (2, ProgChange::GrantItem { item_id: 0x1B, origin_course: 0, source: None }),
            (3, ProgChange::GrantItem { item_id: 0x1C, origin_course: 0, source: None }),
            (4, ProgChange::GrantItem { item_id: 0x4D, origin_course: 0, source: None }),
            (5, ProgChange::GrantItem { item_id: 0x04, origin_course: 12, source: None }),
            (6, ProgChange::GrantItem { item_id: 0x08, origin_course: 12, source: None }),
            (7, ProgChange::GrantItem { item_id: 0x32, origin_course: 0, source: None }),
            (8, ProgChange::GrantItem { item_id: 0x13, origin_course: 0, source: None }),
        ] {
            let ev = ProgEvent { sender: 20, id, change };
            b.state.apply_local(&ev);
            a.apply(&ev, true);
        }
        // B also had a rented item that was wiped during a team wipe before C joined.
        let rent = ProgEvent { sender: 20, id: 9, change: ProgChange::GrantItem { item_id: 0x24, origin_course: 0, source: None } };
        a.apply(&rent, true);
        a.set_suppress_reclaim(&mut memory, false);
        a.apply(&ProgEvent { sender: 20, id: 10, change: ProgChange::Slot { slot: 0x08, level: 0, stamina_scroll: false } }, false);
        assert_eq!(a.state.slot_level(0x08), 0);

        let snap_bytes = a.build_snapshot(7).unwrap();
        assert!(snap_bytes.len() <= SNAPSHOT_MAX_BYTES);
        assert_eq!(a.build_snapshot(7).unwrap(), snap_bytes);
        let mut bad = snap_bytes.clone();
        *bad.last_mut().unwrap() ^= 0xFF;
        assert!(ProgSnapshot::decode_checked(&bad).is_err());

        // C joins fresh and applies A's snapshot even though B is gone and >1024 flags were evicted from told().
        let mut c = Progress::default();
        c.attach(&mut memory, BLOCK, true);
        let cursors = c.apply_snapshot(&snap_bytes).unwrap();
        assert_eq!(cursors.get(&20), Some(&10));
        assert!(cursors.get(&10).copied().unwrap_or(0) >= 1280);
        assert!(c.has_pending_snapshot_ops());
        assert!(c.queue.len() < REPLAY_QUEUE_CAP);

        for _ in 0..32 {
            let _ = c.frame(&mut memory, 30, true);
            let _ = commands(&mut memory);
        }
        assert!(!c.has_pending_snapshot_ops());
        assert!(c.state.course_flag(0, 0));
        assert!(c.state.course_flag(7, 159));
        assert!(c.state.course_flag(12, 0));
        assert_eq!(c.state.slot_level(SLOT_SWORD), 3);
        assert_eq!(c.state.slot_level(0x09), 3);
        assert_eq!(c.state.slot_level(0x08), 0);
        assert_eq!((c.state.max_health(), c.state.heart_pieces()), (16, 1));
        assert_eq!(c.state.maiamai_total(), 1);
        assert_eq!(c.state.bottles(), 1);
    }

    #[test]
    fn snapshot_merge_is_idempotent_non_downgrading_and_emits_hook_compatible_ops() {
        let mut src = Progress::default();
        for (id, change) in [
            (1u32, ProgChange::GrantItem { item_id: 0x04, origin_course: 0, source: None }),
            (2, ProgChange::GrantItem { item_id: 0x08, origin_course: 0, source: None }),
            (3, ProgChange::GrantItem { item_id: 0x08, origin_course: 0, source: None }),
            (4, ProgChange::GrantItem { item_id: 0x32, origin_course: 0, source: None }),
            (5, ProgChange::GrantItem { item_id: 0x32, origin_course: 0, source: None }),
            (6, ProgChange::GrantItem { item_id: 0x13, origin_course: 0, source: None }),
            (7, ProgChange::GrantItem { item_id: 0x0C, origin_course: 0, source: None }),
        ] {
            src.apply(&ProgEvent { sender: 11, id, change }, true);
        }
        let snap_bytes = src.build_snapshot(3).unwrap();
        let snap = ProgSnapshot::decode(&snap_bytes).unwrap();

        let mut dst = Progress::default();
        // dst already has Nice Bow (lv3), must not downgrade to Bought Bow (lv2).
        dst.apply(&ProgEvent { sender: 12, id: 1, change: ProgChange::GrantItem { item_id: 0x50, origin_course: 0, source: None } }, true);
        let ops = dst.state.merge_snapshot(&snap);
        assert!(ops.contains(&ReplayOp::HeartAdd { kind: HEART_KIND_CONTAINER, max_health: 16, heart_pieces: 0, heal_if_alive: false }));
        assert!(ops.contains(&ReplayOp::HeartAdd { kind: HEART_KIND_PIECE, max_health: 16, heart_pieces: 1, heal_if_alive: false }));
        assert!(ops.contains(&ReplayOp::HeartAdd { kind: HEART_KIND_PIECE, max_health: 16, heart_pieces: 2, heal_if_alive: false }));
        assert!(ops.iter().all(|op| !matches!(op, ReplayOp::HeartAdd { kind: HEART_KIND_SET_ABS, .. } | ReplayOp::MaiamaiSync { set_abs: true, .. })));
        assert_eq!(ops.iter().filter(|op| matches!(op, ReplayOp::MaiamaiSync { set_abs: false, .. })).count(), 2);
        assert_eq!(ops.iter().filter(|op| matches!(op, ReplayOp::BottleQuest { action: BOTTLE_ACTION_EMPTY, .. })).count(), 1);
        assert_eq!(dst.state.slot_level(0x02), 3);

        // Merging again produces zero ops and zero double-add.
        assert!(dst.state.merge_snapshot(&snap).is_empty());
        assert_eq!(dst.state.max_health(), 16);
        assert_eq!(dst.state.heart_pieces(), 2);
        assert_eq!(dst.state.maiamai_total(), 2);
        assert_eq!(dst.state.bottles(), 1);

        // Covered event cursor skipped by apply(), newer event still applied.
        dst.apply_snapshot(&snap_bytes).unwrap();
        dst.apply(&ProgEvent { sender: 11, id: 5, change: ProgChange::GrantItem { item_id: 0x32, origin_course: 0, source: None } }, true);
        assert_eq!(dst.state.maiamai_total(), 2);
        dst.apply(&ProgEvent { sender: 11, id: 8, change: ProgChange::GrantItem { item_id: 0x32, origin_course: 0, source: None } }, true);
        assert_eq!(dst.state.maiamai_total(), 3);

        // Phase 0/4 invariants remain intact.
        assert!(!events_shared());
        assert_eq!(KEY_ITEMS_LOCAL, [0x01, 0x02]);
        let mut evt_snap = ProgSnapshot::default();
        evt_snap.event_flags.insert(0x219);
        assert!(dst.state.merge_snapshot(&evt_snap).is_empty());
        assert!(!dst.state.event_flag(0x219));
    }

    #[test]
    fn ram_baseline_reads_verified_fields_without_overwriting_higher_state_or_individual_fields() {
        use zakuro_core::memory::{MemoryRegion, MemoryState, Permission};
        const STATIC_BASE: u32 = 0x0070_9000;
        const GAME_PTR: u32 = 0x0850_0000;
        const SINGLETON_PTR: u32 = 0x0850_1000;
        const PLAYER_PTR: u32 = 0x0850_2000;
        const COURSE_MGR_PTR: u32 = 0x0850_4000;

        let mut memory = prog_memory();
        let statics = memory.phys.allocate(MemoryRegion::Application, 0x8000).unwrap();
        memory.map(STATIC_BASE, statics.addr, 0x8000, Permission::RW, MemoryState::Private);
        let heap = memory.phys.allocate(MemoryRegion::Application, 0x10000).unwrap();
        memory.map(GAME_PTR, heap.addr, 0x10000, Permission::RW, MemoryState::Private);

        assert!(write_u32(&mut memory, crate::albw_native::PTR_GAME_MGR, GAME_PTR));
        assert!(write_u32(&mut memory, crate::albw_native::PTR_PLAYER_SINGLETON, SINGLETON_PTR));
        assert!(write_u32(&mut memory, PTR_COURSE_MGR, COURSE_MGR_PTR));
        assert!(write_u32(&mut memory, SINGLETON_PTR + crate::albw_native::OFF_PLAYER_FROM_SINGLETON, PLAYER_PTR));
        assert!(crate::albw_native::write_u8(&mut memory, GAME_PTR + crate::albw_native::OFF_GAME_COURSE, 2));
        assert!(write_u32(&mut memory, COURSE_MGR_PTR + 0x40, COURSE_MGR_PTR + COURSE_BLOCKS + 2 * COURSE_BLOCK_SIZE));

        // Individual fields (HP, position) plus shared baseline fields.
        assert!(crate::albw_native::write_u8(&mut memory, PLAYER_PTR + crate::albw_native::OFF_PLAYER_HEALTH, 7));
        assert!(crate::albw_native::write_u8(&mut memory, PLAYER_PTR + crate::albw_native::OFF_PLAYER_MAX_HEALTH, 24));
        assert!(crate::albw_native::write_f32(&mut memory, PLAYER_PTR + crate::albw_native::OFF_ACTOR_POS_X, 123.5));
        let inv = PLAYER_PTR + OFF_INVENTORY;
        assert!(write_u32(&mut memory, inv + INV_SLOTS + SLOT_SWORD as u32 * 4, 3));
        assert!(write_u32(&mut memory, inv + INV_SLOTS + 0x08 * 4, 1));
        assert!(write_u32(&mut memory, inv + INV_SLOTS + 0x02 * 4, 2));
        assert!(crate::albw_native::write_u8(&mut memory, inv + INV_MAIAMAI_FOUND, 14));
        assert!(write_u32(&mut memory, inv + INV_BOTTLES, 2));
        assert!(write_u32(&mut memory, inv + INV_BOTTLES + 4, 2));
        assert!(write_u32(&mut memory, COURSE_MGR_PTR + COURSE_BLOCKS + 12 * COURSE_BLOCK_SIZE + COURSE_FLAG3_OFFSET, (1 << 0) | (1 << 9)));

        let mut p = Progress::default();
        // Remote already gave Nice Bow (lv3) on slot 0x02; RAM lv2 must not downgrade it.
        p.apply(&ProgEvent { sender: 2, id: 1, change: ProgChange::GrantItem { item_id: 0x50, origin_course: 0, source: None } }, true);
        p.attach(&mut memory, BLOCK, true);

        assert_eq!(p.state.max_health(), 24);
        assert_eq!(p.state.slot_level(SLOT_SWORD), 3);
        assert_eq!(p.state.slot_level(0x08), 1);
        assert_eq!(p.state.slot_level(0x02), 3);
        assert_eq!(p.state.maiamai_total(), 14);
        assert_eq!(p.state.bottles(), 2);
        assert!(p.state.course_flag(12, 0) && p.state.course_flag(12, 9));
        // Individual fields remain completely untouched in RAM.
        assert_eq!(crate::albw_native::read_u8(&mut memory, PLAYER_PTR + crate::albw_native::OFF_PLAYER_HEALTH), Some(7));
        assert_eq!(crate::albw_native::read_f32(&mut memory, PLAYER_PTR + crate::albw_native::OFF_ACTOR_POS_X), Some(123.5));
    }

    #[test]
    fn ravio_rental_never_resurrects_on_reattach_or_stale_v1_v2_snapshots() {
        use zakuro_core::memory::{MemoryRegion, MemoryState, Permission};
        const STATIC_BASE: u32 = 0x0070_9000;
        const SINGLETON_PTR: u32 = 0x0850_1000;
        const PLAYER_PTR: u32 = 0x0850_2000;

        let mut memory = prog_memory();
        let statics = memory.phys.allocate(MemoryRegion::Application, 0x8000).unwrap();
        memory.map(STATIC_BASE, statics.addr, 0x8000, Permission::RW, MemoryState::Private);
        let heap = memory.phys.allocate(MemoryRegion::Application, 0x8000).unwrap();
        memory.map(SINGLETON_PTR, heap.addr, 0x8000, Permission::RW, MemoryState::Private);
        assert!(write_u32(&mut memory, crate::albw_native::PTR_PLAYER_SINGLETON, SINGLETON_PTR));
        assert!(write_u32(&mut memory, SINGLETON_PTR + crate::albw_native::OFF_PLAYER_FROM_SINGLETON, PLAYER_PTR));
        let inv = PLAYER_PTR + OFF_INVENTORY;
        assert!(write_u32(&mut memory, inv + INV_SLOTS + 0x08 * 4, 1));
        assert!(write_u32(&mut memory, inv + INV_SLOTS + 0x02 * 4, 2));

        let mut p = Progress::default();
        p.attach(&mut memory, BLOCK, true);
        assert_eq!((p.state.slot_level(0x08), p.state.ravio_epoch(0x08)), (1, 1));
        let pre_wipe_v2 = p.build_snapshot(1).unwrap();

        // Build legacy PSN1 v1 bytes carrying the same rented slot 0x08.
        let mut v1_payload = Vec::new();
        let mut v1_slots = BTreeMap::new();
        v1_slots.insert(0x08u8, 1u32);
        #[derive(Serialize)]
        struct LegacyV1 {
            epoch: u64,
            included_cursors: BTreeMap<u32, u32>,
            course_flags: BTreeSet<(u8, u16)>,
            event_flags: BTreeSet<u16>,
            slots: BTreeMap<u8, u32>,
            sword_pkg: QuestStep,
            max_health: u8,
            heart_pieces: u8,
            maiamai_total: u8,
            maiamai_spent: u8,
            bottles: u8,
            bottle_quest: BottleQuestState,
            claimed_sources: BTreeMap<SourceKey, u32>,
        }
        let v1_data = postcard::to_allocvec(&LegacyV1 {
            epoch: 1,
            included_cursors: BTreeMap::new(),
            course_flags: BTreeSet::new(),
            event_flags: BTreeSet::new(),
            slots: v1_slots,
            sword_pkg: QuestStep::Unobtained,
            max_health: HEART_MIN,
            heart_pieces: 0,
            maiamai_total: 0,
            maiamai_spent: 0,
            bottles: 0,
            bottle_quest: BottleQuestState::None,
            claimed_sources: BTreeMap::new(),
        })
        .unwrap();
        v1_payload.extend_from_slice(SNAPSHOT_MAGIC);
        v1_payload.extend_from_slice(&SNAPSHOT_VERSION_V1.to_le_bytes());
        v1_payload.extend_from_slice(&(v1_data.len() as u32).to_le_bytes());
        v1_payload.extend_from_slice(&crc32(&v1_data).to_le_bytes());
        v1_payload.extend_from_slice(&v1_data);

        // Team wipe drops slot 0x08 -> (0, 2); RAM still has stale 1 while reclaim cmd is pending.
        p.drop_rented_on_team_wipe();
        assert_eq!((p.state.slot_level(0x08), p.state.ravio_epoch(0x08)), (0, 2));
        assert!(p.has_pending_reclaim_for(0x08));
        p.attach(&mut memory, BLOCK, true);
        assert_eq!(p.state.slot_level(0x08), 0);
        assert_eq!(p.state.slot_level(0x02), 2);

        // Drain reclaim cmd, then re-attach again with stale RAM lv1 -> still must not resurrect.
        p.frame(&mut memory, 1, false);
        let _ = commands(&mut memory);
        p.attach(&mut memory, BLOCK, true);
        assert_eq!(p.state.slot_level(0x08), 0);

        // Neither stale PSN1 v2 pre-wipe nor legacy PSN1 v1 resurrects slot 0x08.
        p.apply_snapshot(&pre_wipe_v2).unwrap();
        assert_eq!((p.state.slot_level(0x08), p.state.ravio_epoch(0x08)), (0, 2));
        p.apply_snapshot(&v1_payload).unwrap();
        assert_eq!((p.state.slot_level(0x08), p.state.ravio_epoch(0x08)), (0, 2));

        // Legitimate re-rent bumps epoch 2 -> 3 and applies cleanly.
        p.apply(&ProgEvent { sender: 9, id: 1, change: ProgChange::GrantItem { item_id: 0x24, origin_course: 0, source: None } }, true);
        assert_eq!((p.state.slot_level(0x08), p.state.ravio_epoch(0x08)), (1, 3));

        // Bought (2) and Nice (3) always win over newer wipe epoch.
        let mut wiped = ProgSnapshot::default();
        wiped.ravio_epochs.insert(0x02, 10);
        wiped.ravio_epochs.insert(0x09, 10);
        p.apply(&ProgEvent { sender: 9, id: 2, change: ProgChange::GrantItem { item_id: 0x4D, origin_course: 0, source: None } }, true);
        assert!(p.state.merge_snapshot(&wiped).is_empty());
        assert_eq!(p.state.slot_level(0x02), 2);
        assert_eq!(p.state.slot_level(0x09), 3);

        // Fresh peer merging PSN1 v1 initial rent accepts (1, 1).
        let mut fresh = Progress::default();
        fresh.apply_snapshot(&v1_payload).unwrap();
        assert_eq!((fresh.state.slot_level(0x08), fresh.state.ravio_epoch(0x08)), (1, 1));
    }

    #[test]
    fn snapshot_cursors_pin_active_tags_and_evict_lru_inactive() {
        let mut p = Progress::default();
        p.set_active_cursor_tags(&[100, 200]);

        let mut base = ProgSnapshot::default();
        base.included_cursors.insert(100, 10);
        base.included_cursors.insert(200, 20);
        p.apply_snapshot(&base.encode().unwrap()).unwrap();

        for tag in 1..=200u32 {
            let mut s = ProgSnapshot::default();
            s.included_cursors.insert(1000 + tag, tag);
            p.apply_snapshot(&s.encode().unwrap()).unwrap();
        }
        assert!(p.snapshot_cursors.len() <= MAX_SNAPSHOT_CURSORS);
        assert_eq!(p.snapshot_cursors.get(&100).map(|&(id, _)| id), Some(10));
        assert_eq!(p.snapshot_cursors.get(&200).map(|&(id, _)| id), Some(20));
        assert!(!p.snapshot_cursors.contains_key(&1001));
        assert!(p.snapshot_cursors.contains_key(&1200));

        // Active pinned sender's already-covered Heart event is still deduplicated (no double-add).
        p.apply(&ProgEvent { sender: 100, id: 10, change: ProgChange::Heart { container: true, source: None } }, true);
        assert_eq!(p.state.max_health(), HEART_MIN);
        p.apply(&ProgEvent { sender: 100, id: 11, change: ProgChange::Heart { container: true, source: None } }, true);
        assert_eq!(p.state.max_health(), HEART_MIN + 4);
    }

    #[test]
    fn snapshot_pending_coalesces_handles_5000_flags_and_saturated_held_without_loss() {
        let mut memory = prog_memory();
        let mut p = Progress::default();
        p.attach(&mut memory, BLOCK, true);

        let mut snap = ProgSnapshot::default();
        for c in 0..20u8 {
            for idx in 0..256u16 {
                snap.course_flags.insert((c, idx));
            }
        }
        snap.max_health = HEART_MIN + 8;
        snap.heart_pieces = 2;
        let bytes = snap.encode().unwrap();

        // Applying twice coalesces cleanly without duplicating flags or overflowing.
        p.apply_snapshot(&bytes).unwrap();
        p.apply_snapshot(&bytes).unwrap();
        assert_eq!(p.snapshot_pending.flags.len(), 5120);
        assert!(p.snapshot_pending.hearts.len() == 4);

        // Saturate held with HELD_QUEUE_CAP hearts while fallen: snapshot hearts stay buffered.
        for i in 0..HELD_QUEUE_CAP {
            p.push_held(ReplayOp::HeartAdd { kind: HEART_KIND_PIECE, max_health: 16, heart_pieces: (i % 4) as u8, heal_if_alive: true }, 0);
        }
        assert_eq!(p.held.len(), HELD_QUEUE_CAP);

        let mut emitted_flags = 0usize;
        let mut emitted_hearts = 0usize;
        for _ in 0..64 {
            p.frame(&mut memory, 1, false);
            for op in commands(&mut memory) {
                match op {
                    ReplayOp::SetFlag { kind: 3, .. } => emitted_flags += 1,
                    ReplayOp::HeartAdd { .. } => emitted_hearts += 1,
                    _ => {}
                }
            }
        }
        assert_eq!(emitted_flags, 5120);
        assert_eq!(emitted_hearts, 0);
        assert_eq!(p.snapshot_pending.hearts.len(), 4);

        // Once standing again, held + all 4 snapshot hearts drain cleanly with zero loss.
        for _ in 0..10 {
            p.frame(&mut memory, 1, true);
            for op in commands(&mut memory) {
                if matches!(op, ReplayOp::HeartAdd { .. }) {
                    emitted_hearts += 1;
                }
            }
        }
        assert_eq!(emitted_hearts, HELD_QUEUE_CAP + 4);
        assert!(!p.has_pending_snapshot_ops());
    }

    #[test]
    fn psn1_decode_rejects_trailing_bytes_corrupt_crc_and_bounds_violations() {
        let mut snap = ProgSnapshot::default();
        snap.max_health = HEART_MIN;
        let valid = snap.encode().unwrap();
        assert!(ProgSnapshot::decode_checked(&valid).is_ok());

        let mut payload_with_tail = valid[SNAPSHOT_HEADER_SIZE..].to_vec();
        payload_with_tail.push(0xAA);
        let mut with_tail = Vec::with_capacity(SNAPSHOT_HEADER_SIZE + payload_with_tail.len());
        with_tail.extend_from_slice(SNAPSHOT_MAGIC);
        with_tail.extend_from_slice(&SNAPSHOT_VERSION.to_le_bytes());
        with_tail.extend_from_slice(&(payload_with_tail.len() as u32).to_le_bytes());
        with_tail.extend_from_slice(&crc32(&payload_with_tail).to_le_bytes());
        with_tail.extend_from_slice(&payload_with_tail);
        assert_eq!(ProgSnapshot::decode_checked(&with_tail).unwrap_err(), "snapshot trailing bytes");

        let mut bad_crc = valid.clone();
        bad_crc[12] ^= 0xFF;
        assert_eq!(ProgSnapshot::decode_checked(&bad_crc).unwrap_err(), "snapshot crc mismatch");

        let mut bad_magic = valid.clone();
        bad_magic[0] = b'X';
        assert_eq!(ProgSnapshot::decode_checked(&bad_magic).unwrap_err(), "invalid snapshot magic");
    }
}
