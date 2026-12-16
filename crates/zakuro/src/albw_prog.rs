//! Shared progression logic and FRESCPRG layout for A Link Between Worlds (EUR).
#![allow(dead_code)]

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use serde::{Deserialize, Serialize};

use crate::albw_native::{read_u32, write_u32};
use crate::Memory;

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

// Keys stay with whoever picks them up; only door spends are told, for the race refund.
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
pub const CMD_REFUSED: u32 = 2;
pub const CMD_NOT_NOW: u32 = 3;

pub const SLOT_MODE_EXACT: u8 = 0;
pub const SLOT_MODE_MONOTONE_MAX: u8 = 1;
pub const SLOT_MODE_STAMINA_SCROLL: u8 = 2;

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
const _: () = assert!(PRG_LAST_FLAG_LR + 4 <= PRG_HEADS_END);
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
        self.seq != 0 && self.result <= CMD_NOT_NOW && self.to_replay_op().is_some()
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

/// Aggregated persisted progression snapshot for join-in-progress synchronization.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProgSnapshot {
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
}

impl Default for ProgSnapshot {
    fn default() -> Self {
        Self {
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
        }
    }
}

impl ProgSnapshot {
    pub fn encode(&self) -> Option<Vec<u8>> {
        self.sane().then(|| postcard::to_allocvec(self).ok()).flatten()
    }

    pub fn decode(bytes: &[u8]) -> Option<Self> {
        let snap: Self = postcard::from_bytes(bytes).ok()?;
        snap.sane().then_some(snap)
    }

    pub fn sane(&self) -> bool {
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
    room_flags: BTreeMap<(u8, u32, u16), bool>,
    temp_course_flags: BTreeMap<(u8, u16), bool>,
    course_flags: BTreeMap<(u8, u16), bool>,
    event_flags: BTreeMap<u16, bool>,
    slots: [u32; INVENTORY_SLOTS as usize],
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
            room_flags: BTreeMap::new(),
            temp_course_flags: BTreeMap::new(),
            course_flags: BTreeMap::new(),
            event_flags: BTreeMap::new(),
            slots: [0; INVENTORY_SLOTS as usize],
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
        let course_flags = self.course_flags.iter().filter_map(|(&k, &v)| v.then_some(k)).collect();
        let event_flags = self.event_flags.iter().filter_map(|(&k, &v)| v.then_some(k)).collect();
        let slots = self
            .slots
            .iter()
            .enumerate()
            .filter_map(|(s, &lvl)| (lvl > 0).then_some((s as u8, lvl)))
            .collect();
        ProgSnapshot {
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
        }
    }

    pub fn merge_snapshot(&mut self, snap: &ProgSnapshot) -> Vec<ReplayOp> {
        let mut ops = Vec::new();
        if !snap.sane() {
            return ops;
        }
        for &(course, index) in &snap.course_flags {
            self.apply_flag(course, 0, 3, index, true, false, &mut ops);
        }
        for &flag in &snap.event_flags {
            self.apply_flag(0, 0, 4, flag, true, false, &mut ops);
        }
        for (&src, &owner) in &snap.claimed_sources {
            self.claimed_sources
                .entry(src)
                .and_modify(|cur| *cur = (*cur).min(owner))
                .or_insert(owner);
        }
        for (&slot, &level) in &snap.slots {
            if slot == SLOT_SWORD_PKG {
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
        self.advance_sword_pkg(snap.sword_pkg, &mut ops);

        let old_quarters = self.total_heart_quarters();
        let remote_quarters = (snap.max_health + snap.heart_pieces).min(HEART_MAX);
        if remote_quarters > old_quarters {
            self.max_health = (remote_quarters & !3).clamp(HEART_MIN, HEART_MAX);
            self.heart_pieces = if self.max_health == HEART_MAX { 0 } else { remote_quarters & 3 };
            ops.push(ReplayOp::HeartAdd {
                kind: HEART_KIND_SET_ABS,
                max_health: self.max_health,
                heart_pieces: self.heart_pieces,
                heal_if_alive: false,
            });
        }

        let old_total = self.maiamai_total;
        let old_unspent = self.maiamai_unspent();
        self.maiamai_total = self.maiamai_total.max(snap.maiamai_total).min(MAIAMAI_MAX);
        self.maiamai_spent = self.maiamai_total.min(self.maiamai_spent.max(snap.maiamai_spent));
        let new_unspent = self.maiamai_unspent();
        if self.maiamai_total != old_total || new_unspent != old_unspent {
            ops.push(ReplayOp::MaiamaiSync { set_abs: true, total: self.maiamai_total, unspent: new_unspent });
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
    pub refused: u32,
    pub failed: u32,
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

/// the shared progression's side of a frame: the hook's captures read and
/// turned into events for the others, theirs turned into commands for the hook.
#[derive(Default)]
pub struct Progress {
    pub trace: bool,
    block: u32,
    cap_seq: u32,
    written: u32,
    queue: VecDeque<ReplayOp>,
    /// hearts for a fallen Link, given once he stands again.
    held: VecDeque<ReplayOp>,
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
            self.block = block;
            self.cap_seq = read_u32(memory, block + PRG_CAP_HEAD as u32).unwrap_or(0);
            self.written = read_u32(memory, block + PRG_CMD_DONE as u32).unwrap_or(0);
            let _ = write_u32(memory, block + PRG_CMD_WRITTEN as u32, self.written);
            self.queue.clear();
        }
        let _ = write_u32(memory, block + PRG_VERSION as u32, PROG_VERSION) && write_u32(memory, block + PRG_ENABLED as u32, 1);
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
        let head = read_u32(memory, self.block + PRG_CAP_HEAD as u32).unwrap_or(0);
        if head < self.cap_seq || head.wrapping_sub(self.cap_seq) > PRG_CAP_CAP as u32 * 4 {
            self.cap_seq = head;
        }
        while self.cap_seq != head {
            self.cap_seq = self.cap_seq.wrapping_add(1).max(1);
            let seq = self.cap_seq;
            let mut bytes = [0u8; PRG_CAP_SIZE];
            memory.read_bytes(self.block + (PRG_CAP_BASE + (seq as usize % PRG_CAP_CAP) * PRG_CAP_SIZE) as u32, &mut bytes);
            let Some(entry) = RawCapEntry::decode(&bytes).filter(|entry| entry.seq == seq) else { continue };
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
                self.log.push_back(event);
                while self.log.len() > OWN_LOG_MOST {
                    self.log.pop_front();
                }
            }
            self.queue.extend(applied.replay);
        }
        let _ = write_u32(memory, self.block + PRG_CAP_READ as u32, self.cap_seq);
        if standing {
            self.queue.extend(self.held.drain(..));
        }
        self.flush(memory);
        self.counters = read_counters(memory, self.block);
        out
    }

    /// what another player's game progressed.
    pub fn apply(&mut self, event: &ProgEvent, standing: bool) {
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
                self.held.push_back(op);
            } else {
                self.queue.push_back(op);
            }
        }
        while self.queue.len() > 1024 {
            self.queue.pop_front();
        }
    }

    /// the commands waiting, as many as the hook has room for.
    fn flush(&mut self, memory: &mut Memory) {
        let done = read_u32(memory, self.block + PRG_CMD_DONE as u32).unwrap_or(0);
        if self.written.wrapping_sub(done) > PRG_CMD_CAP as u32 {
            self.written = done;
        }
        while self.written.wrapping_sub(done) < PRG_CMD_CAP as u32 - 1 {
            let Some(op) = self.queue.pop_front() else { break };
            let seq = self.written.wrapping_add(1).max(1);
            let at = self.block + (PRG_CMD_BASE + (seq as usize % PRG_CMD_CAP) * PRG_CMD_SIZE) as u32;
            let mut bytes = op.to_raw_cmd(seq).encode();
            bytes[CMD_SEQ..CMD_SEQ + 4].fill(0);
            memory.write_bytes(at, &bytes);
            let _ = write_u32(memory, at + CMD_SEQ as u32, seq);
            self.written = seq;
            let _ = write_u32(memory, self.block + PRG_CMD_WRITTEN as u32, seq);
        }
    }
}

fn read_counters(memory: &mut Memory, block: u32) -> ProgCounters {
    let mut c = [0u32; 9];
    for (i, value) in c.iter_mut().enumerate() {
        *value = read_u32(memory, block + (PRG_COUNTERS + i * 4) as u32).unwrap_or(0);
    }
    ProgCounters { flags: c[0], events: c[1], grants: c[2], slots: c[3], keys: c[4], skipped: c[5], done: c[6], refused: c[7], failed: c[8] }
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
        assert!(ab.event_flag(0x219) && ab.event_flag(0x22D));

        // Postcard roundtrip on ProgSnapshot & ProgEvent.
        let encoded_snap = postcard::to_allocvec(&snap_h).unwrap();
        let decoded_snap: ProgSnapshot = postcard::from_bytes(&encoded_snap).unwrap();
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
}
