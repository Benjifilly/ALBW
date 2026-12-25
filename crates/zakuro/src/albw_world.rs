//! The shared world of co-op in A Link Between Worlds (EUR): the grass,
//! shrubs, pots and rocks one player cuts, lifts or breaks go in the others'
//! games too, with the very drops the breaker's game drew for them, a drop
//! picked up in one game goes in all, and the grass and shrubs bend where the
//! other Links walk.
//!
//! The hook (overrides/albw_world.c) notes in rings the grass cuts, the
//! shrubs touched and the drops a break spawns, and runs what comes back as
//! commands with the game's own routines; pots and rocks are seen leaving
//! their state from here. A prop goes on the wire by its room, its batch's
//! type, placement and position, and its own index and position, never by an
//! address of the game's.

use std::collections::{HashMap, VecDeque};
use std::sync::Mutex;

#[path = "albw_wallet.rs"]
pub mod wallet;

static EXTERNAL_WALLET_DELTAS: Mutex<Vec<(u32, i32)>> = Mutex::new(Vec::new());

pub fn note_external_wallet_delta(player_ptr: u32, delta: i32) {
    if player_ptr == 0 || delta == 0 {
        return;
    }
    if let Ok(mut pending) = EXTERNAL_WALLET_DELTAS.lock() {
        if let Some((_, sum)) = pending.iter_mut().find(|(ptr, _)| *ptr == player_ptr) {
            *sum = sum.saturating_add(delta);
        } else {
            if pending.len() >= 16 {
                pending.remove(0);
            }
            pending.push((player_ptr, delta));
        }
    }
}

pub fn clear_external_wallet_delta(player_ptr: u32) {
    if player_ptr == 0 {
        return;
    }
    if let Ok(mut pending) = EXTERNAL_WALLET_DELTAS.lock() {
        pending.retain(|(ptr, _)| *ptr != player_ptr);
    }
}

pub(crate) fn take_external_wallet_delta(player_ptr: u32) -> i32 {
    if player_ptr == 0 {
        return 0;
    }
    let Ok(mut pending) = EXTERNAL_WALLET_DELTAS.lock() else {
        return 0;
    };
    if let Some(pos) = pending.iter().position(|(ptr, _)| *ptr == player_ptr) {
        pending.swap_remove(pos).1
    } else {
        0
    }
}

use serde::{Deserialize, Serialize};
use zakuro_core::room::Mac;

use crate::albw_native::{
    is_heap_ptr, read_f32, read_u16, read_u32, read_u8, write_f32, write_u32, write_u8, AlbwSnapshot,
    OFF_ACTOR_POS_X, OFF_ACTOR_YAW,
};
use crate::Memory;

/// the mailbox word the world's block is published at.
pub const COOP_WORLD_BLOCK: u32 = 0x007A_FF7C;
/// the hook version that has the world.
pub const HOOK_WORLD: u32 = 8;
pub(crate) const WORLD_SIZE: u32 = 0x1_0000;
pub(crate) const WORLD_WIPE: usize = 0x3600;
pub(crate) const WORLD_MAGIC: [u8; 8] = *b"FRESCWLD";
/// none: the hook keeps its counters where the heaps keep a name.
pub(crate) const WORLD_NAME: &[u8] = b"";

const WLD_COUNTERS: u32 = 0x0010;
const WLD_WALLET_IN_FLIGHT: u32 = 0x0060;
const WLD_WALLET_PLAYER: u32 = 0x0064;
const WLD_WALLET_BEFORE: u32 = 0x0068;
const WLD_WALLET_DELTA: u32 = 0x006C;
const WLD_CMD_ACTIVE: u32 = 0x0070;
const WLD_CMD_WRITTEN: u32 = 0x0080;
const WLD_CMD_DONE: u32 = 0x0084;
const WLD_CMD_NOT_NOW: u32 = 0x0088;
const WLD_CMD_REFUSED: u32 = 0x008C;
const WLD_CMD_INTERRUPTED: u32 = 0x0090;
const WLD_CMD_BASE: u32 = 0x0100;
const WLD_CMD_CAP: u32 = 16;
const WLD_CMD_SIZE: u32 = 0x80;
const WLD_CUTS_HEAD: u32 = 0x0B00;
const WLD_CUTS_BASE: u32 = 0x0C00;
const WLD_CUTS_CAP: u32 = 32;
const WLD_CUTS_SIZE: u32 = 0x20;
const WLD_DROPS_HEAD: u32 = 0x1000;
const WLD_DROPS_BASE: u32 = 0x1100;
const WLD_DROPS_CAP: u32 = 32;
const WLD_DROPS_SIZE: u32 = 0x80;
const WLD_BINDINGS: u32 = 0x2100;
const WLD_BINDINGS_CAP: u32 = 32;
const WLD_BINDING_SIZE: u32 = 0x20;
const WLD_PEERS: u32 = 0x3100;
const WLD_PEER_COUNT: u32 = WLD_PEERS;
const WLD_PEER_LEASE: u32 = WLD_PEERS + 0x04;
const WLD_PEER_BASE: u32 = WLD_PEERS + 0x10;
const WLD_PEER_CAP: usize = 8;
const WLD_PEER_STRIDE: u32 = 0x10;
const WLD_BLOCKS: u32 = 0x3200;
const WLD_BLOCK_COUNT: u32 = WLD_BLOCKS;
const WLD_BLOCK_LEASE: u32 = WLD_BLOCKS + 0x04;
const WLD_BLOCK_BASE: u32 = WLD_BLOCKS + 0x10;
const WLD_BLOCK_CAP: usize = 16;
const WLD_BLOCK_STRIDE: u32 = 0x28;
const WBLK_HANDLE: u32 = 0x00;
const WBLK_VTABLE: u32 = 0x04;
const WBLK_ACTIVE: u32 = 0x08;
const WBLK_LEASE: u32 = 0x0C;
const WBLK_POS: u32 = 0x10;
const WBLK_YAW: u32 = 0x1C;
const WBLK_SNAP: u32 = 0x20;
const WLD_LIFE_GUARD: u32 = 0x3500;
const LIFE_HAZARDS_BLOCKED: u32 = WLD_LIFE_GUARD;
const LIFE_PICKUPS_BLOCKED: u32 = WLD_LIFE_GUARD + 0x04;
const VTABLE_PUSH_STATUE: u32 = 0x006E_2258;
const VTABLE_WATER_STATUE: u32 = 0x006E_3EB8;
const PUSH_BLOCK_LEASE_FRAMES: u32 = 24;
const PUSH_BLOCK_LOCAL_LEASE: u32 = 25;
pub const MAX_PUSH_BLOCKS: usize = 8;
const _: () = assert!(WLD_WALLET_IN_FLIGHT + 4 == WLD_WALLET_PLAYER && WLD_WALLET_PLAYER + 4 == WLD_WALLET_BEFORE && WLD_WALLET_BEFORE + 4 == WLD_WALLET_DELTA && WLD_WALLET_DELTA + 4 == WLD_CMD_ACTIVE);
const _: () = assert!(WLD_CMD_ACTIVE + 4 <= WLD_CMD_WRITTEN);
const _: () = assert!(WLD_CMD_INTERRUPTED + 4 <= WLD_CMD_BASE);
const _: () = assert!(WLD_PEER_BASE + (WLD_PEER_CAP as u32) * WLD_PEER_STRIDE <= WLD_BLOCKS);
const _: () = assert!(WLD_BLOCK_BASE + (WLD_BLOCK_CAP as u32) * WLD_BLOCK_STRIDE <= WLD_LIFE_GUARD);
const _: () = assert!(WLD_LIFE_GUARD + 0x40 <= WORLD_WIPE as u32 && (WORLD_WIPE as u32) <= WORLD_SIZE);

const CMD_SEQ: u32 = 0x00;
const CMD_OP: u32 = 0x04;
const CMD_A: u32 = 0x08;
const CMD_B: u32 = 0x0C;
const CMD_C: u32 = 0x10;
const CMD_RESULT: u32 = 0x18;
const CMD_DATA: u32 = 0x20;

pub const CMD_RES_NONE: u32 = 0;
#[allow(dead_code)]
pub const CMD_RES_APPLIED: u32 = 1;
pub const CMD_RES_NOT_NOW: u32 = 2;
pub const CMD_RES_REFUSED: u32 = 3;
pub const CMD_RES_INTERRUPTED: u32 = 4;
#[allow(dead_code)]
pub const CMD_RES_IN_PROGRESS: u32 = 5;

const OP_GRASS: u32 = 1;
const OP_SHRUB: u32 = 2;
const OP_POT: u32 = 3;
const OP_ROCK: u32 = 4;
const OP_SPAWN: u32 = 5;
const OP_KILL: u32 = 6;
const OP_STATE: u32 = 7;
const OP_HEAL: u32 = 8;
const OP_GIVE: u32 = 9;
const OP_WALLET: u32 = 10;
const CMD_D: u32 = 0x14;
const WLD_WALLET_APPLIED: u32 = 0x58;
const CUT_HEAL: u32 = 3;
const CUT_ITEM: u32 = 4;

/// the items one player gets that the others get too: the monster parts
/// (tail, horn, guts) and the drop the game gives as item 0x5A. Rupees go
/// through the shared wallet; equipment and hearts through the shared
/// progression (albw_prog, on by default; FRESC_PROG=0 to disable); keys stay each player's own.
pub const SHARED_ITEMS: [u16; 4] = [0x3A, 0x3B, 0x3C, 0x5A];

/// a prop that is one whole actor with a state machine, in the order the
/// hook's table has them (overrides/albw_world.c, world_props).
struct PropKind {
    kinds: &'static [u16],
    vtable: u32,
    machine: u32,
    count: u32,
    states: &'static [u8],
    lasting: &'static [u8],
    retrigger: bool,
    reaction: u8,
    skip_momentary: bool,
    snapshot_state: bool,
}

const SWITCH_TILE_VTABLES: [u32; 7] = [
    0x006E_25B8, 0x006E_8D54, 0x006E_9788, 0x006E_9840, 0x006E_9CCC, 0x006E_A518, 0x006E_A5D0,
];

fn prop_matches_vtable(which: usize, vtable: u32) -> bool {
    vtable == ACTOR_PROPS[which].vtable || (which == 5 && SWITCH_TILE_VTABLES.contains(&vtable))
}

const ACTOR_PROPS: [PropKind; 13] = [
    PropKind { kinds: &[128], vtable: 0x006D_1830, machine: 0x414, count: 0x490, states: &[1, 2, 3], lasting: &[3], retrigger: true, reaction: 0, skip_momentary: false, snapshot_state: false },
    PropKind { kinds: &[277], vtable: 0x006C_FA74, machine: 0x788, count: 0, states: &[1, 2, 3], lasting: &[1, 2, 3], retrigger: false, reaction: 0, skip_momentary: false, snapshot_state: false },
    PropKind { kinds: &[230], vtable: 0x006D_C288, machine: 0x40C, count: 0, states: &[0, 1], lasting: &[], retrigger: false, reaction: 0, skip_momentary: false, snapshot_state: true },
    PropKind { kinds: &[222], vtable: 0x006C_FB70, machine: 0x408, count: 0, states: &[0, 1], lasting: &[], retrigger: false, reaction: 1, skip_momentary: false, snapshot_state: false },
    PropKind { kinds: &[229], vtable: 0x006D_4D24, machine: 0x428, count: 0, states: &[1], lasting: &[1], retrigger: false, reaction: 1, skip_momentary: true, snapshot_state: false },
    PropKind { kinds: &[223, 224, 225, 226, 227, 228], vtable: 0x006E_25B8, machine: 0x428, count: 0, states: &[1], lasting: &[1], retrigger: false, reaction: 1, skip_momentary: true, snapshot_state: false },
    PropKind { kinds: &[221], vtable: 0x006D_8010, machine: 0x414, count: 0, states: &[0, 1], lasting: &[], retrigger: false, reaction: 2, skip_momentary: false, snapshot_state: true },
    PropKind { kinds: &[38], vtable: 0x006D_80C8, machine: 0x4BC, count: 0, states: &[3, 4], lasting: &[], retrigger: false, reaction: 0, skip_momentary: false, snapshot_state: false },
    PropKind { kinds: &[289], vtable: 0x006D_4C50, machine: 0x4C0, count: 0, states: &[3], lasting: &[3], retrigger: false, reaction: 0, skip_momentary: false, snapshot_state: false },
    PropKind { kinds: &[305], vtable: 0x006D_C340, machine: 0x4B8, count: 0, states: &[3], lasting: &[3], retrigger: false, reaction: 0, skip_momentary: false, snapshot_state: false },
    PropKind { kinds: &[231], vtable: 0x006E_2500, machine: 0x414, count: 0, states: &[1, 2], lasting: &[2], retrigger: false, reaction: 0, skip_momentary: false, snapshot_state: false },
    PropKind { kinds: &[293], vtable: 0x006E_2670, machine: 0x40C, count: 0, states: &[1, 2], lasting: &[2], retrigger: false, reaction: 0, skip_momentary: false, snapshot_state: false },
    PropKind { kinds: &[285], vtable: 0x006C_6864, machine: 0x40C, count: 0, states: &[1, 2], lasting: &[2], retrigger: false, reaction: 0, skip_momentary: false, snapshot_state: false },
];

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct PushBlockPose {
    pub actor: ActorId,
    pub pos: [f32; 3],
    pub yaw: u32,
    pub moving: bool,
}

impl PushBlockPose {
    pub fn sane(&self) -> bool {
        matches!(self.actor.kind, 11 | 12 | 13)
            && self.actor.placement > 0
            && self.pos.iter().all(|v| v.is_finite() && v.abs() <= 1e6)
    }
}

#[derive(Debug, Clone)]
struct PushBlock {
    actor: u32,
    handle: u32,
    vtable: u32,
    id: ActorId,
    pos: [f32; 3],
    yaw: u32,
    local_lease: u32,
}

#[derive(Debug, Clone, Copy)]
struct RemotePushBlock {
    pos: [f32; 3],
    yaw: u32,
    lease: u32,
    snap: bool,
}

/// a whole-actor prop as every game knows it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ActorId {
    pub kind: u16,
    pub placement: i16,
    pub at: [i32; 3],
}

#[derive(Debug, Clone)]
struct Prop {
    actor: u32,
    handle: u32,
    which: usize,
    id: ActorId,
    state: i8,
    since: u32,
}

const CUT_GRASS: u32 = 1;
const CUT_SHRUB: u32 = 2;

/// what of a drop's descriptor goes to the others: +0x04..+0x2F (where,
/// its scale and turn, its parameters), then +0x50..+0x59.
pub const DROP_DATA: usize = 0x36;
/// the drops and the enemies a break may give that the others share, those
/// the game builds the same from these bytes.
pub const SHARED_DROPS: [u16; 17] = [36, 37, 45, 63, 64, 66, 93, 106, 107, 129, 130, 131, 526, 529, 531, 562, 585];
pub const SHARED_ENEMY_DROPS: [u16; 4] = [526, 529, 531, 585];
/// the tags of drops spawned from the others' have this bit, the hook's own
/// never do.
const REMOTE_TAG: u32 = 0x8000_0000;

const PTR_WORLD_MGR: u32 = 0x0070_6E20;
const OFF_ACTOR_TABLE: u32 = 0x0003_DBC0;
const OFF_HANDLE: u32 = 0x2CC;
const OFF_PROFILE: u32 = 0x2D0;
const OFF_HIDING: u32 = 0x2D7;
const OFF_PLACEMENT: u32 = 0x58;
const OFF_SPOTS_COUNT: u32 = 0x478;
const OFF_SPOTS: u32 = 0x480;

const SURVEY_EVERY: u32 = 20;
/// how long a break waits for its prop to be found, a room still loading.
const WAIT_FRAMES: u32 = 240;
const MAX_TRACKED: usize = 128;
/// how many frames a Link that stopped still bends what he stands in.
const MOVED_FRAMES: u32 = 8;

/// a family of props the game keeps many of in one actor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Family {
    Grass,
    Lawn,
    Shrub,
    Pot,
    Rock,
}

impl Family {
    fn of(vtable: u32) -> Option<Self> {
        match vtable {
            0x006E_E60C => Some(Self::Grass),
            0x006E_C2D8 => Some(Self::Lawn),
            0x006D_7C50 => Some(Self::Shrub),
            0x006E_B390 => Some(Self::Pot),
            0x006E_C3B4 => Some(Self::Rock),
            _ => None,
        }
    }

    fn types(self) -> &'static [u16] {
        match self {
            Self::Grass => &[316, 317],
            Self::Lawn => &[319, 320],
            Self::Shrub => &[321],
            Self::Pot => &[327, 328],
            Self::Rock => &[323, 324, 325, 326],
        }
    }

    fn count_at(self) -> u32 {
        match self {
            Self::Grass | Self::Lawn => 0x630,
            Self::Shrub => 0x62C,
            Self::Pot | Self::Rock => 0x620,
        }
    }

    fn size(self) -> u32 {
        match self {
            Self::Grass | Self::Lawn | Self::Pot => 0x104,
            Self::Shrub => 0xD8,
            Self::Rock => 0x118,
        }
    }

    /// whether a prop in this state still stands to be broken.
    fn standing(self, state: u8) -> bool {
        match self {
            Self::Grass | Self::Lawn => state != 2 && state != 5,
            Self::Shrub => state == 0,
            Self::Pot => state == 0 || state == 3,
            Self::Rock => state == 0 || state == 1,
        }
    }

    /// how to take one away without a sound, for a player who comes in late.
    fn silent(self) -> u8 {
        match self {
            Self::Grass | Self::Lawn => 5,
            Self::Shrub => 0,
            Self::Pot => 2,
            Self::Rock => 3,
        }
    }

    fn op(self) -> u32 {
        match self {
            Self::Grass | Self::Lawn => OP_GRASS,
            Self::Shrub => OP_SHRUB,
            Self::Pot => OP_POT,
            Self::Rock => OP_ROCK,
        }
    }

    fn most_how(self) -> u8 {
        match self {
            Self::Grass | Self::Lawn => 5,
            Self::Shrub | Self::Rock => 3,
            Self::Pot => 2,
        }
    }
}

/// a prop as every game knows it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct PropId {
    pub family: Family,
    pub kind: u16,
    pub placement: i16,
    pub batch: [i32; 3],
    pub index: u16,
    pub at: [i32; 3],
}

/// what changed in a player's world.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum WorldChange {
    /// a prop cut, lifted or broken, how as the hook's command takes it,
    /// silent for one gone before the others came.
    Break { prop: PropId, how: u8, silent: bool },
    /// a drop a break gave, named by the game that drew it and its number
    /// there.
    Drop { origin: (u32, u32), kind: u16, data: Vec<u8> },
    /// a drop picked up, or gone.
    Gone { origin: (u32, u32) },
    /// a whole-actor prop gone into a state, with the hits it took.
    Prop { actor: ActorId, from: i8, to: i8, count: u32, silent: bool },
    PushBlock { actor: ActorId, pos: [f32; 3], yaw: u32 },
    /// rupees gained or spent, anywhere: the wallet is the group's.
    Wallet { delta: i32 },
    /// a heart or a fairy picked up, the drop it was when the others have it
    /// too.
    Heal { amount: u8, origin: Option<(u32, u32)> },
    /// an item got that the others get too.
    Item { item: u16 },
    /// a step of the shared progression, see albw_prog.
    Progress(crate::albw_prog::ProgEvent),
    /// an enemy hit, death, or room-join damage snapshot, see albw_enemy.
    Enemy(crate::albw_enemy::EnemyEvent),
}

impl WorldChange {
    /// a change that is the player's, not the room's: it reaches the others
    /// wherever they are.
    pub fn personal(&self) -> bool {
        matches!(self, Self::Wallet { .. } | Self::Heal { .. } | Self::Item { .. } | Self::Progress(_))
    }
}

/// a change in a room, sent until each player has it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorldEvent {
    pub id: u32,
    pub course: u8,
    pub stage: u32,
    pub change: WorldChange,
}

impl WorldEvent {
    pub fn sane(&self) -> bool {
        self.id != 0
            && match &self.change {
                WorldChange::Break { prop, how, .. } => *how <= prop.family.most_how() && prop.family.types().contains(&prop.kind) && prop.placement > 0,
                WorldChange::Drop { origin, kind, data } => origin.1 != 0 && SHARED_DROPS.contains(kind) && data.len() == DROP_DATA && drop_place(data).is_some(),
                WorldChange::Gone { origin } => origin.1 != 0,
                WorldChange::Prop { actor, to, count, .. } => {
                    ACTOR_PROPS.iter().any(|kind| kind.kinds.contains(&actor.kind) && kind.states.contains(&(*to as u8))) && actor.placement > 0 && *to >= 0 && *count <= 1000
                }
                WorldChange::PushBlock { actor, pos, .. } => {
                    matches!(actor.kind, 11 | 12 | 13) && actor.placement > 0 && pos.iter().all(|v| v.is_finite() && v.abs() <= 1e6)
                }
                WorldChange::Wallet { delta } => *delta != 0 && delta.abs() <= 9999,
                WorldChange::Heal { amount, .. } => (1..=80).contains(amount),
                WorldChange::Item { item } => SHARED_ITEMS.contains(item),
                WorldChange::Progress(event) => event.sane(),
                WorldChange::Enemy(event) => event.sane(),
            }
    }
}

fn drop_place(data: &[u8]) -> Option<[f32; 3]> {
    let floats: Vec<f32> = data.get(..24)?.chunks_exact(4).map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect();
    let finite = floats.iter().all(|v| v.is_finite());
    (finite && floats[..3].iter().all(|v| v.abs() <= 1e6) && floats[3..6].iter().all(|v| v.abs() <= 64.0)).then(|| [floats[0], floats[1], floats[2]])
}

fn key(value: f32) -> i32 {
    (value * 1000.0).round() as i32
}

fn keys(at: [f32; 3]) -> [i32; 3] {
    [key(at[0]), key(at[1]), key(at[2])]
}

/// a batch of props in the room.
#[derive(Debug, Clone)]
struct Batch {
    actor: u32,
    handle: u32,
    family: Family,
    kind: u16,
    placement: i16,
    at: [i32; 3],
    records: u32,
    spots: Vec<[f32; 3]>,
}

impl Batch {
    fn prop(&self, index: usize) -> Option<PropId> {
        let spot = self.spots.get(index)?;
        Some(PropId { family: self.family, kind: self.kind, placement: self.placement, batch: self.at, index: index as u16, at: keys(*spot) })
    }

    fn record(&self, index: usize) -> u32 {
        self.records + index as u32 * self.family.size()
    }

    fn alive(&self, memory: &mut Memory) -> bool {
        read_u32(memory, self.actor + OFF_HANDLE) == Some(self.handle) && read_u8(memory, self.actor + OFF_HIDING) == Some(0) && read_u32(memory, self.actor).and_then(Family::of) == Some(self.family)
    }
}

/// a drop shared with the others, and the actor it is in this game.
#[derive(Debug, Clone)]
struct Tracked {
    tag: u32,
    kind: u16,
    data: Vec<u8>,
    handle: u32,
    /// told gone, or taken away here on the others' word.
    gone: bool,
    /// picked up in this game, which got what it gives.
    picked_here: bool,
    age: u32,
}

#[derive(Debug, Clone, Default)]
struct Command {
    op: u32,
    a: u32,
    b: u32,
    c: u32,
    d: u32,
    data: Option<Vec<u8>>,
}

/// what the hook counted, for the debug window.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, serde::Serialize)]
pub struct WorldCounters {
    pub cuts: u32,
    pub shrubs: u32,
    pub spawns: u32,
    pub built: u32,
    pub lotteries: u32,
    pub suppressed: u32,
    pub done: u32,
    pub failed: u32,
    pub deaths: u32,
    pub kills: u32,
    pub bound: u32,
    pub captured: u32,
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct WorldProbe {
    pub attached: bool,
    pub room: Option<(u8, u32)>,
    pub counters: WorldCounters,
    pub tracked_drops: usize,
    pub gone_props: usize,
    pub pending_queue: usize,
    pub waiting_replays: usize,
    pub switches: usize,
    pub push_blocks: usize,
    pub hazards_blocked: u32,
    pub pickups_blocked: u32,
    pub cmd_not_now: u32,
    pub cmd_refused: u32,
    pub cmd_interrupted: u32,
}

#[derive(Default)]
pub struct World {
    pub trace: bool,
    block: u32,
    room: Option<(u8, u32)>,
    batches: Vec<Batch>,
    props: Vec<Prop>,
    push_blocks: Vec<PushBlock>,
    remote_blocks: HashMap<ActorId, RemotePushBlock>,
    moved_blocks: HashMap<ActorId, ([f32; 3], u32)>,
    local_push_poses: Vec<PushBlockPose>,
    hazards_blocked: u32,
    pickups_blocked: u32,
    /// the state each prop is going into on the others' word, not to be told
    /// back.
    expected: HashMap<ActorId, i8>,
    since_survey: u32,
    /// the pots' and rocks' states last frame, by batch handle and index.
    states: HashMap<(u32, usize), u8>,
    /// the props gone in this visit of the room, and how.
    gone: HashMap<PropId, u8>,
    cuts_seq: u32,
    drops_seq: u32,
    written: u32,
    cmd_done_seen: u32,
    cmd_not_now: u32,
    cmd_refused: u32,
    cmd_interrupted: u32,
    queue: VecDeque<Command>,
    drops: HashMap<(u32, u32), Tracked>,
    next_tag: u32,
    waiting: Vec<(WorldChange, u32)>,
    /// where each other Link was last frame, and for how many frames he has
    /// still to be taken as moving.
    walkers: HashMap<Mac, ([f32; 3], u32)>,
    rustle_frames: u32,
    /// the wallet last frame, and the rupees the others' commands had moved.
    wallet_seen: Option<u16>,
    /// Balance for peer alignment, excluding local Essentials and playtest edits.
    wallet_shared: u16,
    wallet_applied: u32,
    wallet_player: u32,
    external_wallet_delta: i32,
    observed_external: i32,
    beats: u32,
    /// what the others picked up or spent, for this player wherever he is.
    rewards: VecDeque<Command>,
    pub counters: WorldCounters,
}

impl World {
    /// the block the hook reads, kept in place every frame.
    pub fn attach(&mut self, memory: &mut Memory, block: u32, reset: bool) {
        if reset || block != self.block {
            self.block = block;
            self.cuts_seq = read_u32(memory, block + WLD_CUTS_HEAD).unwrap_or(0);
            self.drops_seq = read_u32(memory, block + WLD_DROPS_HEAD).unwrap_or(0);
            let done = read_u32(memory, block + WLD_CMD_DONE).unwrap_or(0);
            self.written = done;
            self.cmd_done_seen = done;
            let _ = write_u32(memory, block + WLD_CMD_WRITTEN, self.written);
            self.queue.clear();
            self.drops.clear();
        }
    }

    pub fn attached(&self) -> bool {
        self.block != 0
    }

    pub fn block(&self) -> Option<u32> {
        (self.block != 0).then_some(self.block)
    }

    pub fn probe(&self) -> WorldProbe {
        WorldProbe {
            attached: self.block != 0,
            room: self.room,
            counters: self.counters,
            tracked_drops: self.drops.len(),
            gone_props: self.gone.len(),
            pending_queue: self.queue.len(),
            waiting_replays: self.waiting.len(),
            switches: self.props.len(),
            push_blocks: self.push_blocks.len(),
            hazards_blocked: self.hazards_blocked,
            pickups_blocked: self.pickups_blocked,
            cmd_not_now: self.cmd_not_now,
            cmd_refused: self.cmd_refused,
            cmd_interrupted: self.cmd_interrupted,
        }
    }

    pub fn local_push_blocks(&self) -> Vec<PushBlockPose> {
        self.local_push_poses.clone()
    }

    pub fn receive_push_blocks(&mut self, room: (u8, u32), blocks: &[PushBlockPose]) {
        if self.room != Some(room) {
            return;
        }
        for pose in blocks {
            if !pose.sane() {
                continue;
            }
            if self.push_blocks.iter().any(|b| b.id == pose.actor && b.local_lease > 0) {
                continue;
            }
            self.moved_blocks.insert(pose.actor, (pose.pos, pose.yaw));
            self.remote_blocks.insert(
                pose.actor,
                RemotePushBlock {
                    pos: pose.pos,
                    yaw: pose.yaw,
                    lease: if pose.moving { PUSH_BLOCK_LEASE_FRAMES } else { 10 },
                    snap: !pose.moving,
                },
            );
        }
    }

    #[allow(dead_code)]
    pub fn absorb_external_wallet_delta(&mut self, delta: i32) {
        self.external_wallet_delta = self.external_wallet_delta.saturating_add(delta);
    }

    pub fn reset_wallet_baseline(&mut self) {
        if self.wallet_player != 0 {
            clear_external_wallet_delta(self.wallet_player);
        }
        self.wallet_seen = None;
        self.wallet_shared = 0;
        self.wallet_applied = 0;
        self.wallet_player = 0;
        self.external_wallet_delta = 0;
        self.observed_external = 0;
        self.beats = 0;
    }

    fn take_external_for(&mut self, player_ptr: u32) -> i32 {
        let mut total = self.external_wallet_delta;
        self.external_wallet_delta = 0;
        total = total.saturating_add(take_external_wallet_delta(player_ptr));
        if self.wallet_player != 0 && self.wallet_player != player_ptr {
            total = total.saturating_add(take_external_wallet_delta(self.wallet_player));
        }
        total
    }

    /// a new game, or the room left: what was known of the world goes.
    pub fn forget(&mut self) {
        self.block = 0;
        self.cmd_done_seen = 0;
        self.cmd_not_now = 0;
        self.cmd_refused = 0;
        self.cmd_interrupted = 0;
        self.leave_room();
        self.walkers.clear();
        self.rewards.clear();
        self.reset_wallet_baseline();
    }

    /// the rupees gained or spent here since last frame, those the others'
    /// commands moved left out. A state loaded (the hook's heartbeat going
    /// back) or no Link is no spending.
    fn watch_wallet(&mut self, memory: &mut Memory, snap: &AlbwSnapshot, out: &mut Vec<WorldChange>) {
        let applied = read_u32(memory, self.block + WLD_WALLET_APPLIED).unwrap_or(0);
        let reloaded = snap.hook_beats < self.beats;
        self.beats = snap.hook_beats;
        let external = self.take_external_for(snap.player_ptr);
        self.observed_external = external;
        if let (Some(seen), false) = (self.wallet_seen, reloaded) {
            // Both native spending and peer rewards count towards the next
            // joiner's balance. Only the former needs broadcasting as a delta.
            let change = i64::from(snap.rupees) - i64::from(seen) - i64::from(external);
            self.wallet_shared = (i64::from(self.wallet_shared) + change).clamp(0, 9999) as u16;
            let local = change - i64::from(applied.wrapping_sub(self.wallet_applied) as i32);
            if local != 0 && local.abs() <= 9999 {
                if self.trace {
                    log::info!("world: wallet {seen} -> {}, {local:+} here", snap.rupees);
                }
                out.push(WorldChange::Wallet { delta: local as i32 });
            }
        } else {
            self.wallet_shared = snap.rupees;
        }
        self.wallet_seen = Some(snap.rupees);
        self.wallet_applied = applied;
        if snap.player_ptr != 0 {
            self.wallet_player = snap.player_ptr;
        }
    }

    /// what the others picked up or spent, given to this player wherever he
    /// is: their rupees, a heart or a fairy (not twice for a drop both
    /// picked up), a monster part.
    pub fn reward(&mut self, change: &WorldChange) {
        let command = match change {
            WorldChange::Wallet { delta } => Command { op: OP_WALLET, a: *delta as u32, ..Command::default() },
            WorldChange::Heal { amount, origin } => {
                if origin.and_then(|origin| self.drops.get(&origin)).is_some_and(|tracked| tracked.picked_here) {
                    return;
                }
                Command { op: OP_HEAL, a: *amount as u32, ..Command::default() }
            }
            WorldChange::Item { item } => Command { op: OP_GIVE, a: *item as u32, ..Command::default() },
            _ => return,
        };
        if self.trace {
            log::info!("world: given {change:?} the other got");
        }
        if command.op == OP_WALLET && self.rewards.len() >= 256 {
            let incoming = command.a as i32;
            if let Some(existing) = self.rewards.iter_mut().find(|c| {
                c.op == OP_WALLET
                    && (c.a as i32).signum() == incoming.signum()
                    && (c.a as i32).saturating_add(incoming).abs() <= 9999
            }) {
                existing.a = ((existing.a as i32) + incoming) as u32;
                return;
            }
        }
        self.rewards.push_back(command);
        while self.rewards.len() > 256 {
            if let Some(dropped) = self.rewards.pop_front() {
                log::warn!("world: rewards queue overflow, dropping op {}", dropped.op);
            }
        }
    }

    /// What a peer should align to, none without a Link in play.
    pub fn wallet(&self) -> Option<u16> {
        self.wallet_seen.map(|_| self.wallet_shared)
    }

    pub fn drop_origin(&self, handle: u32) -> Option<(u32, u32)> {
        if handle == 0 {
            return None;
        }
        self.drops.iter().find(|(_, t)| t.handle == handle && !t.gone).map(|(&origin, _)| origin)
    }

    pub fn drop_rupee_source(&self, origin: (u32, u32)) -> Option<wallet::RupeeSource> {
        self.drops.get(&origin)?;
        Some(wallet::RupeeSource::SharedDrop { sender_tag: origin.0, spawn: origin.1 })
    }

    /// The overlay and the test console share one accounting path.
    pub fn observed_external_delta(&self) -> i32 {
        self.observed_external
    }

    /// Recalculate against observed RAM only once the previous native
    /// correction has completed. Replace corrections still in the Rust queue.
    pub fn reconcile_wallet(&mut self, memory: &mut Memory, delta: i32) {
        self.rewards.retain(|cmd| cmd.op != OP_WALLET);
        if delta == 0 || !self.attached() {
            return;
        }
        let pending = self.written.wrapping_sub(self.cmd_done_seen).min(WLD_CMD_CAP);
        for i in 0..pending {
            let at = self.block + WLD_CMD_BASE + (self.written.wrapping_sub(i) % WLD_CMD_CAP) * WLD_CMD_SIZE;
            if read_u32(memory, at + CMD_OP) == Some(OP_WALLET) {
                return;
            }
        }
        self.reward(&WorldChange::Wallet { delta });
        self.flush(memory);
    }

    fn leave_room(&mut self) {
        self.room = None;
        self.batches.clear();
        self.props.clear();
        self.push_blocks.clear();
        self.remote_blocks.clear();
        self.moved_blocks.clear();
        self.local_push_poses.clear();
        self.expected.clear();
        self.states.clear();
        self.gone.clear();
        self.queue.clear();
        self.drops.clear();
        self.waiting.clear();
        self.since_survey = SURVEY_EVERY;
    }

    /// one frame of the world: what changed here, to send the others.
    /// walkers are the other Links in this room and where they stand.
    pub fn frame(&mut self, memory: &mut Memory, snap: &AlbwSnapshot, sender_tag: u32, walkers: &[(Mac, [f32; 3])]) -> Vec<WorldChange> {
        let mut out = Vec::new();
        if !snap.in_game {
            if snap.player_ptr != 0 {
                clear_external_wallet_delta(snap.player_ptr);
            }
            self.reset_wallet_baseline();
        }
        if self.block == 0 || !snap.in_game || snap.scene_pending {
            if snap.scene_pending || !snap.in_game {
                self.leave_room();
            }
            return out;
        }
        self.resync(memory);
        self.poll_cmd_results(memory);
        self.watch_wallet(memory, snap, &mut out);
        let here = (snap.course, snap.stage);
        if self.room != Some(here) {
            self.leave_room();
            self.room = Some(here);
        }
        self.since_survey += 1;
        let missing_remote_block = self
            .remote_blocks
            .keys()
            .any(|id| !self.push_blocks.iter().any(|blk| blk.id == *id));
        let stale_push_block = self
            .push_blocks
            .iter()
            .any(|blk| read_u32(memory, blk.actor + OFF_HANDLE) != Some(blk.handle));
        if self.since_survey >= SURVEY_EVERY
            || missing_remote_block
            || stale_push_block
            || self.batches.iter().any(|batch| !batch.alive(memory))
        {
            let before = self.batches.len();
            self.survey(memory);
            if self.trace && self.batches.len() != before {
                self.trace_room(snap);
            }
        }
        self.take_cuts(memory, &mut out);
        self.watch_states(memory, &mut out);
        self.watch_props(memory, &mut out);
        self.watch_push_blocks(memory, &mut out);
        self.take_drops(memory, sender_tag, &mut out);
        self.watch_drops(memory, &mut out);
        self.retry_waiting(memory);
        self.rustle(memory, walkers);
        self.write_peers(memory, walkers);
        self.write_push_blocks(memory);
        self.flush(memory);
        self.counters = read_counters(memory, self.block);
        self.hazards_blocked = read_u32(memory, self.block + LIFE_HAZARDS_BLOCKED).unwrap_or(0);
        self.pickups_blocked = read_u32(memory, self.block + LIFE_PICKUPS_BLOCKED).unwrap_or(0);
        self.cmd_not_now = read_u32(memory, self.block + WLD_CMD_NOT_NOW).unwrap_or(0);
        self.cmd_refused = read_u32(memory, self.block + WLD_CMD_REFUSED).unwrap_or(0);
        self.cmd_interrupted = read_u32(memory, self.block + WLD_CMD_INTERRUPTED).unwrap_or(0);
        out
    }

    /// a ring that went back, a state loaded, is read again from where it is.
    fn resync(&mut self, memory: &mut Memory) {
        let cuts = read_u32(memory, self.block + WLD_CUTS_HEAD).unwrap_or(0);
        if cuts < self.cuts_seq || cuts.wrapping_sub(self.cuts_seq) > WLD_CUTS_CAP * 4 {
            self.cuts_seq = cuts;
        }
        let drops = read_u32(memory, self.block + WLD_DROPS_HEAD).unwrap_or(0);
        if drops < self.drops_seq || drops.wrapping_sub(self.drops_seq) > WLD_DROPS_CAP * 4 {
            self.drops_seq = drops;
        }
        let done = read_u32(memory, self.block + WLD_CMD_DONE).unwrap_or(0);
        if self.written.wrapping_sub(done) > WLD_CMD_CAP {
            self.written = done;
            self.cmd_done_seen = done;
            let _ = write_u32(memory, self.block + WLD_CMD_WRITTEN, done);
            let _ = write_u32(memory, self.block + WLD_CMD_ACTIVE, 0);
        }
    }

    fn poll_cmd_results(&mut self, memory: &mut Memory) {
        let done = read_u32(memory, self.block + WLD_CMD_DONE).unwrap_or(0);
        let pending = done.wrapping_sub(self.cmd_done_seen);
        if pending == 0 {
            return;
        }
        if pending > WLD_CMD_CAP {
            self.cmd_done_seen = done.wrapping_sub(WLD_CMD_CAP);
        }
        while self.cmd_done_seen != done {
            let seq = self.cmd_done_seen.wrapping_add(1);
            self.cmd_done_seen = seq;
            let at = self.block + WLD_CMD_BASE + (seq % WLD_CMD_CAP) * WLD_CMD_SIZE;
            if read_u32(memory, at + CMD_SEQ) != Some(seq) {
                continue;
            }
            let result = read_u32(memory, at + CMD_RESULT).unwrap_or(CMD_RES_NONE);
            let op = read_u32(memory, at + CMD_OP).unwrap_or(0);
            match result {
                CMD_RES_NOT_NOW if self.trace => log::info!("world: cmd #{seq} op {op} deferred"),
                CMD_RES_REFUSED => log::warn!("world: cmd #{seq} op {op} refused"),
                CMD_RES_INTERRUPTED => log::warn!("world: cmd #{seq} op {op} interrupted"),
                _ => {}
            }
        }
    }

    /// the batches of props in the room, from the game's table of actors.
    fn survey(&mut self, memory: &mut Memory) {
        self.since_survey = 0;
        let mut found = Vec::new();
        let mut props: Vec<Prop> = Vec::new();
        let mut blocks: Vec<PushBlock> = Vec::new();
        let Some(owner) = read_u32(memory, PTR_WORLD_MGR).filter(|&o| is_heap_ptr(o)) else {
            self.batches.clear();
            self.push_blocks.clear();
            return;
        };
        let (Some(table), Some(end)) = (read_u32(memory, owner + OFF_ACTOR_TABLE), read_u32(memory, owner + OFF_ACTOR_TABLE + 8)) else { return };
        if !is_heap_ptr(table) || end < table || end - table > 4096 * 4 {
            return;
        }
        for slot in 0..(end - table) / 4 {
            let Some(actor) = read_u32(memory, table + slot * 4).filter(|&a| is_heap_ptr(a)) else { continue };
            let vtable = read_u32(memory, actor).unwrap_or(0);
            let Some(family) = Family::of(vtable) else {
                if let Some(prop) = read_prop(memory, actor, slot, vtable) {
                    props.push(prop);
                } else if let Some(blk) = read_push_block(memory, actor, slot, vtable) {
                    blocks.push(blk);
                }
                continue;
            };
            if read_u8(memory, actor + OFF_HIDING) != Some(0) {
                continue;
            }
            let Some(handle) = read_u32(memory, actor + OFF_HANDLE).filter(|&h| h != 0 && h >> 22 == slot) else { continue };
            let Some(kind) = read_u32(memory, actor + OFF_PROFILE).and_then(|p| read_u32(memory, p + 8)).map(|k| k as u16).filter(|k| family.types().contains(k)) else { continue };
            let placement = read_u16(memory, actor + OFF_PLACEMENT).unwrap_or(0) as i16;
            let at = [read_f32(memory, actor + 8), read_f32(memory, actor + 12), read_f32(memory, actor + 16)];
            let (Some(x), Some(y), Some(z)) = (at[0], at[1], at[2]) else { continue };
            if placement <= 0 || ![x, y, z].iter().all(|v| v.is_finite() && v.abs() <= 1e6) {
                continue;
            }
            let count = read_u32(memory, actor + family.count_at()).unwrap_or(0);
            let records = read_u32(memory, actor + family.count_at() + 4).unwrap_or(0);
            let spots_table = read_u32(memory, actor + OFF_SPOTS).unwrap_or(0);
            if count == 0 || count > 4096 || read_u32(memory, actor + OFF_SPOTS_COUNT) != Some(count) || !is_heap_ptr(records) || !is_heap_ptr(spots_table) {
                continue;
            }
            let mut spots = Vec::with_capacity(count as usize);
            for index in 0..count {
                let spot = read_u32(memory, spots_table + index * 4).filter(|&s| is_heap_ptr(s));
                let at = spot.and_then(|s| Some([read_f32(memory, s + 4)?, read_f32(memory, s + 8)?, read_f32(memory, s + 12)?]));
                spots.push(at.filter(|v| v.iter().all(|f| f.is_finite())).unwrap_or([f32::NAN; 3]));
            }
            found.push(Batch { actor, handle, family, kind, placement, at: keys([x, y, z]), records, spots });
        }
        // two batches the same could be told apart by no other game
        let mut seen: HashMap<(Family, u16, i16, [i32; 3]), usize> = HashMap::new();
        for batch in &found {
            *seen.entry((batch.family, batch.kind, batch.placement, batch.at)).or_default() += 1;
        }
        found.retain(|batch| seen[&(batch.family, batch.kind, batch.placement, batch.at)] == 1);
        for batch in &found {
            if matches!(batch.family, Family::Pot | Family::Rock) {
                for index in 0..batch.spots.len() {
                    if let Some(state) = read_u8(memory, batch.record(index)) {
                        self.states.entry((batch.handle, index)).or_insert(state);
                    }
                }
            }
        }
        self.batches = found;
        let mut ids: HashMap<ActorId, usize> = HashMap::new();
        for prop in &props {
            *ids.entry(prop.id).or_default() += 1;
        }
        props.retain(|prop| ids[&prop.id] == 1);
        // what was seen of each before, so that no change in between is lost
        for prop in props.iter_mut() {
            if let Some(old) = self.props.iter().find(|old| old.handle == prop.handle) {
                prop.state = old.state;
                prop.since = old.since;
            }
        }
        self.props = props;
        let mut block_ids: HashMap<ActorId, usize> = HashMap::new();
        for blk in &blocks {
            *block_ids.entry(blk.id).or_default() += 1;
        }
        blocks.retain(|blk| block_ids[&blk.id] == 1);
        for blk in blocks.iter_mut() {
            if let Some(old) = self.push_blocks.iter().find(|old| old.handle == blk.handle) {
                blk.pos = old.pos;
                blk.yaw = old.yaw;
                blk.local_lease = old.local_lease;
            }
        }
        self.push_blocks = blocks;
    }

    /// what the room holds, and the nearest of each family to Link.
    fn trace_room(&self, snap: &AlbwSnapshot) {
        let mut parts = Vec::new();
        for family in [Family::Grass, Family::Lawn, Family::Shrub, Family::Pot, Family::Rock] {
            let spots: Vec<[f32; 3]> = self.batches.iter().filter(|b| b.family == family).flat_map(|b| b.spots.iter().copied()).collect();
            let nearest = spots.iter().map(|s| (s[0] - snap.pos_x, s[2] - snap.pos_z)).min_by(|a, b| (a.0 * a.0 + a.1 * a.1).total_cmp(&(b.0 * b.0 + b.1 * b.1)));
            if let Some((dx, dz)) = nearest {
                parts.push(format!("{family:?} {} (nearest dx {dx:.1} dz {dz:.1})", spots.len()));
            }
        }
        for prop in &self.props {
            parts.push(format!("prop {} state {} (dx {:.1} dz {:.1})", prop.id.kind, prop.state, prop.id.at[0] as f32 / 1000.0 - snap.pos_x, prop.id.at[2] as f32 / 1000.0 - snap.pos_z));
        }
        for batch in self.batches.iter().filter(|b| matches!(b.family, Family::Pot | Family::Rock)) {
            let spots: Vec<String> = batch.spots.iter().map(|s| format!("({:.1} {:.1} {:.1})", s[0], s[1], s[2])).collect();
            parts.push(format!("{:?} batch {:08X} records {:08X} at {}", batch.family, batch.actor, batch.records, spots.join(" ")));
        }
        log::info!("world: room {}/{} at {:.1} {:.1} {:.1}: {}", snap.course, snap.stage, snap.pos_x, snap.pos_y, snap.pos_z, parts.join(", "));
    }

    fn batch(&self, handle: u32) -> Option<&Batch> {
        self.batches.iter().find(|batch| batch.handle == handle)
    }

    fn note(&mut self, prop: PropId, how: u8, out: &mut Vec<WorldChange>) {
        if self.gone.contains_key(&prop) {
            return;
        }
        self.gone.insert(prop, how);
        if self.trace {
            log::info!("world: broke {:?} #{} at {:?}, how {how}", prop.family, prop.index, prop.at);
        }
        out.push(WorldChange::Break { prop, how, silent: false });
    }

    /// the grass cuts and shrubs touched the hook saw.
    fn take_cuts(&mut self, memory: &mut Memory, out: &mut Vec<WorldChange>) {
        let head = read_u32(memory, self.block + WLD_CUTS_HEAD).unwrap_or(0);
        while self.cuts_seq != head {
            self.cuts_seq = self.cuts_seq.wrapping_add(1).max(1);
            let seq = self.cuts_seq;
            let entry = self.block + WLD_CUTS_BASE + (seq % WLD_CUTS_CAP) * WLD_CUTS_SIZE;
            if read_u32(memory, entry) != Some(seq) {
                continue;
            }
            let word = |memory: &mut Memory, at: u32| read_u32(memory, entry + at).unwrap_or(0);
            let (kind, source, index, how, after) = (word(memory, 0x04), word(memory, 0x08), word(memory, 0x0C), word(memory, 0x10), word(memory, 0x18));
            match kind {
                CUT_GRASS => {
                    if let Some(prop) = self.batch(source).and_then(|batch| batch.prop(index as usize)) {
                        if how <= 5 {
                            self.note(prop, how as u8, out);
                        }
                    }
                }
                CUT_SHRUB => {
                    let found = self.batches.iter().filter(|b| b.family == Family::Shrub).find_map(|batch| {
                        let offset = source.checked_sub(batch.records)?;
                        let index = offset / Family::Shrub.size();
                        (offset % Family::Shrub.size() == 0 && (index as usize) < batch.spots.len()).then(|| batch.prop(index as usize)).flatten()
                    });
                    if let Some(prop) = found {
                        self.note(prop, shrub_how(after as u8, how as i32), out);
                    }
                }
                CUT_HEAL => {
                    let origin = self.drops.iter_mut().find(|(_, t)| t.handle != 0 && t.handle == source).map(|(origin, tracked)| {
                        tracked.picked_here = true;
                        *origin
                    });
                    if (1..=80).contains(&how) {
                        if self.trace {
                            log::info!("world: healed {how} by a {} picked up here", if index == 1 { "fairy" } else { "heart" });
                        }
                        out.push(WorldChange::Heal { amount: how as u8, origin });
                    }
                }
                CUT_ITEM => {
                    let shared = how <= u16::MAX as u32 && SHARED_ITEMS.contains(&(how as u16));
                    if self.trace {
                        log::info!("world: got item 0x{how:X}{}", if shared { ", the others too" } else { "" });
                    }
                    if shared {
                        out.push(WorldChange::Item { item: how as u16 });
                    }
                }
                _ => {}
            }
        }
    }

    /// the pots and rocks that left standing since last frame.
    fn watch_states(&mut self, memory: &mut Memory, out: &mut Vec<WorldChange>) {
        let mut seen = Vec::new();
        for batch in self.batches.iter().filter(|b| matches!(b.family, Family::Pot | Family::Rock)) {
            for index in 0..batch.spots.len() {
                let Some(state) = read_u8(memory, batch.record(index)) else { continue };
                let before = self.states.insert((batch.handle, index), state);
                if self.trace && before.is_some_and(|before| before != state) {
                    log::info!("world: {:?} #{index} state {:?} -> {state}", batch.family, before);
                }
                if before.is_some_and(|before| batch.family.standing(before) && !batch.family.standing(state)) {
                    // a lifted one goes through 2 (pot) or 3 (rock) to gone, 4,
                    // within the frame
                    let how = match (batch.family, state) {
                        (Family::Pot, 1) => Some(1),
                        (Family::Pot, 2 | 4) => Some(2),
                        (Family::Rock, 2) => Some(2),
                        (Family::Rock, 3 | 4) => Some(3),
                        _ => None,
                    };
                    if let (Some(how), Some(prop)) = (how, batch.prop(index)) {
                        seen.push((prop, how));
                    }
                }
            }
        }
        for (prop, how) in seen {
            self.note(prop, how, out);
        }
    }

    /// the whole-actor props that went into a state since last frame.
    fn watch_props(&mut self, memory: &mut Memory, out: &mut Vec<WorldChange>) {
        let mut changes = Vec::new();
        for prop in self.props.iter_mut() {
            let kind = &ACTOR_PROPS[prop.which];
            if read_u32(memory, prop.actor + OFF_HANDLE) != Some(prop.handle)
                || !read_u32(memory, prop.actor).is_some_and(|vt| prop_matches_vtable(prop.which, vt))
            {
                continue;
            }
            let (Some(state), Some(since)) = (read_u8(memory, prop.actor + kind.machine + 4).map(|s| s as i8), read_u32(memory, prop.actor + kind.machine)) else { continue };
            let entered = state != prop.state || (kind.retrigger && since < prop.since);
            let from = prop.state;
            prop.state = state;
            prop.since = since;
            if !entered || state < 0 || !kind.states.contains(&(state as u8)) {
                continue;
            }
            if self.expected.get(&prop.id) == Some(&state) {
                self.expected.remove(&prop.id);
                continue;
            }
            let count = if kind.count != 0 { read_u32(memory, prop.actor + kind.count).unwrap_or(0) } else { 0 };
            changes.push(WorldChange::Prop { actor: prop.id, from, to: state, count, silent: false });
        }
        for change in changes {
            if self.trace {
                log::info!("world: {change:?}");
            }
            out.push(change);
        }
    }

    /// puts a whole-actor prop in the state the other's went into, true once
    /// done or not to be done.
    fn apply_prop(&mut self, memory: &mut Memory, change: &WorldChange) -> bool {
        let WorldChange::Prop { actor, from, to, count, silent } = change else { return true };
        let Some(prop) = self.props.iter().find(|p| p.id == *actor).cloned() else { return false };
        let kind = &ACTOR_PROPS[prop.which];
        let Some(local) = read_u8(memory, prop.actor + kind.machine + 4).map(|s| s as i8) else { return true };
        if local < 0 {
            return false;
        }
        if kind.lasting.contains(&(local as u8)) || (kind.reaction == 1 && local != *from) || (local == *to && (!kind.retrigger || *silent)) {
            return true;
        }
        self.expected.insert(*actor, *to);
        let lasting = kind.lasting.contains(&(*to as u8));
        if self.trace {
            log::info!("world: prop {} goes {local} -> {to} as the other's did", actor.kind);
        }
        self.queue.push_back(Command { op: OP_STATE, a: prop.handle, b: *to as u32, c: prop.which as u32 | (lasting as u32) << 8, d: *count, data: None });
        true
    }

    fn watch_push_blocks(&mut self, memory: &mut Memory, out: &mut Vec<WorldChange>) {
        self.local_push_poses.clear();
        for blk in self.push_blocks.iter_mut() {
            if read_u32(memory, blk.actor + OFF_HANDLE) != Some(blk.handle)
                || read_u32(memory, blk.actor) != Some(blk.vtable)
                || read_u8(memory, blk.actor + OFF_HIDING) != Some(0)
            {
                continue;
            }
            let (Some(px), Some(py), Some(pz), Some(yaw)) = (
                read_f32(memory, blk.actor + OFF_ACTOR_POS_X),
                read_f32(memory, blk.actor + OFF_ACTOR_POS_X + 4),
                read_f32(memory, blk.actor + OFF_ACTOR_POS_X + 8),
                read_u32(memory, blk.actor + OFF_ACTOR_YAW),
            ) else {
                continue;
            };
            let pos = [px, py, pz];
            if !pos.iter().all(|v| v.is_finite() && v.abs() <= 1e6) {
                continue;
            }
            let under_remote = self.remote_blocks.get(&blk.id).is_some_and(|r| r.lease > 0);
            if under_remote {
                blk.pos = pos;
                blk.yaw = yaw;
                blk.local_lease = 0;
                continue;
            }
            let dx = pos[0] - blk.pos[0];
            let dy = pos[1] - blk.pos[1];
            let dz = pos[2] - blk.pos[2];
            let moved = dx * dx + dy * dy + dz * dz > 0.000_004 || yaw != blk.yaw;
            blk.pos = pos;
            blk.yaw = yaw;
            if moved {
                blk.local_lease = PUSH_BLOCK_LOCAL_LEASE;
                self.moved_blocks.insert(blk.id, (pos, yaw));
                if self.local_push_poses.len() < MAX_PUSH_BLOCKS {
                    self.local_push_poses.push(PushBlockPose { actor: blk.id, pos, yaw, moving: true });
                }
            } else if blk.local_lease > 0 {
                blk.local_lease -= 1;
                if blk.local_lease == 0 {
                    self.moved_blocks.insert(blk.id, (pos, yaw));
                    if self.local_push_poses.len() < MAX_PUSH_BLOCKS {
                        self.local_push_poses.push(PushBlockPose { actor: blk.id, pos, yaw, moving: false });
                    }
                    out.push(WorldChange::PushBlock { actor: blk.id, pos, yaw });
                } else if self.local_push_poses.len() < MAX_PUSH_BLOCKS {
                    self.local_push_poses.push(PushBlockPose { actor: blk.id, pos, yaw, moving: true });
                }
            }
        }
    }

    fn write_peers(&self, memory: &mut Memory, walkers: &[(Mac, [f32; 3])]) {
        if self.block == 0 {
            return;
        }
        let mut written = 0usize;
        for &(_, at) in walkers {
            if written >= WLD_PEER_CAP || !at.iter().all(|v| v.is_finite() && v.abs() <= 1e6) {
                continue;
            }
            let entry = self.block + WLD_PEER_BASE + written as u32 * WLD_PEER_STRIDE;
            let _ = write_u32(memory, entry, 1)
                && write_f32(memory, entry + 4, at[0])
                && write_f32(memory, entry + 8, at[1])
                && write_f32(memory, entry + 12, at[2]);
            written += 1;
        }
        for i in written..WLD_PEER_CAP {
            let _ = write_u32(memory, self.block + WLD_PEER_BASE + i as u32 * WLD_PEER_STRIDE, 0);
        }
        let _ = write_u32(memory, self.block + WLD_PEER_COUNT, written as u32);
        let _ = write_u32(memory, self.block + WLD_PEER_LEASE, if written > 0 { 20 } else { 0 });
    }

    fn write_push_blocks(&mut self, memory: &mut Memory) {
        if self.block == 0 {
            return;
        }
        self.remote_blocks.retain(|_, r| r.lease > 0);
        let mut written = 0usize;
        for blk in &self.push_blocks {
            if written >= WLD_BLOCK_CAP {
                break;
            }
            let Some(remote) = self.remote_blocks.get_mut(&blk.id) else {
                continue;
            };
            if remote.lease == 0 {
                continue;
            }
            let sleeping = read_u8(memory, blk.actor + 0x2D6) != Some(0);
            if sleeping {
                if read_u32(memory, blk.actor + OFF_HANDLE) == Some(blk.handle)
                    && read_u32(memory, blk.actor) == Some(blk.vtable)
                {
                    for base in [0x368u32, OFF_ACTOR_POS_X, 0x478u32, 0x484u32] {
                        let _ = write_f32(memory, blk.actor + base, remote.pos[0])
                            && write_f32(memory, blk.actor + base + 4, remote.pos[1])
                            && write_f32(memory, blk.actor + base + 8, remote.pos[2]);
                    }
                    let _ = write_u32(memory, blk.actor + OFF_ACTOR_YAW, remote.yaw);
                }
                remote.snap = true;
            }
            if remote.lease > 2 {
                let entry = self.block + WLD_BLOCK_BASE + written as u32 * WLD_BLOCK_STRIDE;
                let _ = write_u32(memory, entry + WBLK_HANDLE, blk.handle)
                    && write_u32(memory, entry + WBLK_VTABLE, blk.vtable)
                    && write_u32(memory, entry + WBLK_ACTIVE, 1)
                    && write_u32(memory, entry + WBLK_LEASE, remote.lease - 2)
                    && write_f32(memory, entry + WBLK_POS, remote.pos[0])
                    && write_f32(memory, entry + WBLK_POS + 4, remote.pos[1])
                    && write_f32(memory, entry + WBLK_POS + 8, remote.pos[2])
                    && write_u32(memory, entry + WBLK_YAW, remote.yaw)
                    && write_u32(memory, entry + WBLK_SNAP, u32::from(remote.snap));
                if !sleeping {
                    remote.snap = false;
                }
                written += 1;
            }
            if !sleeping {
                remote.lease = remote.lease.saturating_sub(1);
            }
        }
        for i in written..WLD_BLOCK_CAP {
            let _ = write_u32(memory, self.block + WLD_BLOCK_BASE + i as u32 * WLD_BLOCK_STRIDE + WBLK_ACTIVE, 0);
        }
        let _ = write_u32(memory, self.block + WLD_BLOCK_COUNT, written as u32);
        let _ = write_u32(memory, self.block + WLD_BLOCK_LEASE, if written > 0 { 20 } else { 0 });
    }

    /// the drops the hook saw a break give.
    fn take_drops(&mut self, memory: &mut Memory, sender_tag: u32, out: &mut Vec<WorldChange>) {
        let head = read_u32(memory, self.block + WLD_DROPS_HEAD).unwrap_or(0);
        while self.drops_seq != head {
            self.drops_seq = self.drops_seq.wrapping_add(1).max(1);
            let seq = self.drops_seq;
            let entry = self.block + WLD_DROPS_BASE + (seq % WLD_DROPS_CAP) * WLD_DROPS_SIZE;
            if read_u32(memory, entry) != Some(seq) {
                continue;
            }
            let kind = read_u32(memory, entry + 0x0C).unwrap_or(u32::MAX);
            let shared = read_u32(memory, entry + 0x10) == Some(0);
            let mut data = vec![0u8; DROP_DATA];
            memory.read_bytes(entry + 0x20, &mut data);
            if !shared || !SHARED_DROPS.contains(&(kind as u16)) || kind > u16::MAX as u32 {
                if self.trace {
                    log::info!("world: a break spawned type {kind}, kept to this game");
                }
                continue;
            }
            let origin = (sender_tag, seq);
            if self.trace {
                log::info!("world: drop {kind} #{seq} at {:?}", drop_place(&data));
            }
            self.track(origin, Tracked { tag: seq, kind: kind as u16, data: data.clone(), handle: 0, gone: false, picked_here: false, age: 0 });
            out.push(WorldChange::Drop { origin, kind: kind as u16, data });
        }
    }

    fn track(&mut self, origin: (u32, u32), tracked: Tracked) {
        if self.drops.len() >= MAX_TRACKED {
            if let Some(oldest) = self.drops.iter().max_by_key(|(_, t)| t.age).map(|(k, _)| *k) {
                self.drops.remove(&oldest);
            }
        }
        self.drops.insert(origin, tracked);
    }

    /// the actors the shared drops became, and those picked up since.
    fn watch_drops(&mut self, memory: &mut Memory, out: &mut Vec<WorldChange>) {
        let mut built: HashMap<u32, u32> = HashMap::new();
        for i in 0..WLD_BINDINGS_CAP {
            let entry = self.block + WLD_BINDINGS + i * WLD_BINDING_SIZE;
            let Some(tag) = read_u32(memory, entry).filter(|&t| t != 0) else { continue };
            if read_u32(memory, entry + 0x18) == Some(2) {
                built.insert(tag, read_u32(memory, entry + 0x10).unwrap_or(0));
            }
        }
        let mut taken: Vec<u32> = self.drops.values().map(|t| t.handle).filter(|&h| h != 0).collect();
        let mut lost = Vec::new();
        for (origin, tracked) in self.drops.iter_mut() {
            tracked.age += 1;
            if tracked.gone {
                continue;
            }
            if tracked.handle == 0 {
                let found = built.get(&tracked.tag).copied().filter(|h| !taken.contains(h)).or_else(|| {
                    let place = drop_place(&tracked.data)?;
                    (tracked.age <= 180).then(|| find_drop_actor(memory, tracked.kind, place, &taken)).flatten()
                });
                if let Some(handle) = found {
                    tracked.handle = handle;
                    taken.push(handle);
                }
                continue;
            }
            if live_actor(memory, tracked.handle).is_none() {
                tracked.gone = true;
                if !(crate::albw_enemy::enabled() && SHARED_ENEMY_DROPS.contains(&tracked.kind)) {
                    lost.push(*origin);
                }
            }
        }
        for origin in lost {
            if self.trace {
                log::info!("world: drop {:?} picked up or gone", origin);
            }
            out.push(WorldChange::Gone { origin });
        }
        self.drops.retain(|_, tracked| !(tracked.gone && tracked.age > 3600) && !(tracked.handle == 0 && tracked.age > 1800));
    }

    /// what another player's game changed, in a room.
    pub fn apply(&mut self, memory: &mut Memory, snap: &AlbwSnapshot, event: &WorldEvent) {
        if event.change.personal() {
            self.reward(&event.change);
            return;
        }
        if self.block == 0 || !snap.in_game || snap.scene_pending || (event.course, event.stage) != (snap.course, snap.stage) || self.room != Some((snap.course, snap.stage)) {
            return;
        }
        match &event.change {
            WorldChange::Break { .. } | WorldChange::Prop { .. } => {
                if !self.apply_waiting(memory, &event.change) {
                    self.waiting.push((event.change.clone(), WAIT_FRAMES));
                }
            }
            WorldChange::PushBlock { actor, pos, yaw } => {
                if !self.push_blocks.iter().any(|b| b.id == *actor && b.local_lease > 0) {
                    self.moved_blocks.insert(*actor, (*pos, *yaw));
                    self.remote_blocks.insert(
                        *actor,
                        RemotePushBlock { pos: *pos, yaw: *yaw, lease: PUSH_BLOCK_LEASE_FRAMES, snap: true },
                    );
                }
            }
            WorldChange::Drop { origin, kind, data } => {
                if self.drops.contains_key(origin) {
                    return;
                }
                self.next_tag = self.next_tag.wrapping_add(1) & !REMOTE_TAG;
                let tag = self.next_tag.max(1) | REMOTE_TAG;
                self.track(*origin, Tracked { tag, kind: *kind, data: data.clone(), handle: 0, gone: false, picked_here: false, age: 0 });
                self.queue.push_back(Command { op: OP_SPAWN, a: tag, b: *kind as u32, c: 0, d: 0, data: Some(data.clone()) });
            }
            WorldChange::Gone { origin } => {
                if let Some(tracked) = self.drops.get_mut(origin) {
                    if !tracked.gone {
                        tracked.gone = true;
                        if tracked.handle != 0 {
                            self.queue.push_back(Command { op: OP_KILL, a: tracked.handle, b: 0, c: 0, d: 0, data: None });
                        }
                    }
                }
            }
            WorldChange::Wallet { .. } | WorldChange::Heal { .. } | WorldChange::Item { .. } | WorldChange::Progress(_) | WorldChange::Enemy(_) => {}
        }
    }

    /// breaks a prop as the other did, true once done or not to be done.
    fn apply_break(&mut self, memory: &mut Memory, change: &WorldChange) -> bool {
        let WorldChange::Break { prop, how, silent } = change else { return true };
        if self.gone.contains_key(prop) {
            return true;
        }
        let Some(batch) = self.batches.iter().find(|b| b.family == prop.family && b.kind == prop.kind && b.placement == prop.placement && b.at == prop.batch) else { return false };
        let index = if batch.prop(prop.index as usize).is_some_and(|p| p.at == prop.at) {
            prop.index as usize
        } else {
            match (0..batch.spots.len()).find(|&i| batch.prop(i).is_some_and(|p| p.at == prop.at)) {
                Some(index) => index,
                None => return true,
            }
        };
        if !read_u8(memory, batch.record(index)).is_some_and(|state| batch.family.standing(state)) {
            self.gone.insert(*prop, *how);
            return true;
        }
        let how = if *silent { batch.family.silent() } else { *how };
        let (op, handle) = (batch.family.op(), batch.handle);
        self.gone.insert(*prop, how);
        if self.trace {
            log::info!("world: breaking {:?} #{index} as the other did, how {how}", prop.family);
        }
        self.queue.push_back(Command { op, a: handle, b: index as u32, c: how as u32, d: 0, data: None });
        true
    }

    fn retry_waiting(&mut self, memory: &mut Memory) {
        if self.waiting.is_empty() {
            return;
        }
        let waiting = std::mem::take(&mut self.waiting);
        for (change, left) in waiting {
            if !self.apply_waiting(memory, &change) && left > 1 {
                self.waiting.push((change, left - 1));
            }
        }
    }

    fn apply_waiting(&mut self, memory: &mut Memory, change: &WorldChange) -> bool {
        match change {
            WorldChange::Prop { .. } => self.apply_prop(memory, change),
            _ => self.apply_break(memory, change),
        }
    }

    /// what a player who just came in has to be told: the props gone, the
    /// drops still lying.
    pub fn snapshot(&self) -> Vec<WorldChange> {
        let mut out: Vec<WorldChange> = self.gone.iter().map(|(prop, how)| WorldChange::Break { prop: *prop, how: *how, silent: true }).collect();
        for (origin, tracked) in &self.drops {
            if !tracked.gone {
                out.push(WorldChange::Drop { origin: *origin, kind: tracked.kind, data: tracked.data.clone() });
            }
        }
        for prop in &self.props {
            let kind = &ACTOR_PROPS[prop.which];
            if prop.state >= 0 && (kind.lasting.contains(&(prop.state as u8)) || (kind.snapshot_state && kind.states.contains(&(prop.state as u8)))) {
                out.push(WorldChange::Prop { actor: prop.id, from: prop.state, to: prop.state, count: 0, silent: true });
            }
        }
        for (&actor, &(pos, yaw)) in &self.moved_blocks {
            out.push(WorldChange::PushBlock { actor, pos, yaw });
        }
        out
    }

    /// the commands waiting, as many as the hook has room for.
    fn flush(&mut self, memory: &mut Memory) {
        let done = read_u32(memory, self.block + WLD_CMD_DONE).unwrap_or(0);
        while self.written.wrapping_sub(done) < WLD_CMD_CAP - 1 {
            let Some(command) = self.queue.pop_front().or_else(|| self.rewards.pop_front()) else { break };
            let seq = self.written.wrapping_add(1);
            let at = self.block + WLD_CMD_BASE + (seq % WLD_CMD_CAP) * WLD_CMD_SIZE;
            let _ = write_u32(memory, at + CMD_SEQ, 0)
                && write_u32(memory, at + CMD_OP, command.op)
                && write_u32(memory, at + CMD_A, command.a)
                && write_u32(memory, at + CMD_B, command.b)
                && write_u32(memory, at + CMD_C, command.c)
                && write_u32(memory, at + CMD_D, command.d)
                && write_u32(memory, at + CMD_RESULT, CMD_RES_NONE);
            if let Some(data) = &command.data {
                memory.write_bytes(at + CMD_DATA, data);
            }
            let _ = write_u32(memory, at + CMD_SEQ, seq);
            self.written = seq;
            let _ = write_u32(memory, self.block + WLD_CMD_WRITTEN, seq);
        }
    }

    /// bends the grass and shrubs another Link walks into, as the game does
    /// for the player's own: the same fields its contact sets, struck only
    /// once the last bend has almost settled.
    fn rustle(&mut self, memory: &mut Memory, walkers: &[(Mac, [f32; 3])]) {
        let mut moving = Vec::new();
        let mut kept = HashMap::new();
        for &(mac, at) in walkers {
            if !at.iter().all(|v| v.is_finite()) {
                continue;
            }
            let (frames, step) = match self.walkers.get(&mac) {
                Some((last, frames)) => {
                    let step = [at[0] - last[0], at[1] - last[1], at[2] - last[2]];
                    let moved = step.iter().map(|v| v * v).sum::<f32>() > 0.000_025;
                    if moved { (MOVED_FRAMES, step) } else { (frames.saturating_sub(1), [0.0; 3]) }
                }
                None => (0, [0.0; 3]),
            };
            kept.insert(mac, (at, frames));
            if frames > 0 {
                moving.push((at, step));
            }
        }
        self.walkers = kept;
        self.rustle_frames = self.rustle_frames.wrapping_add(1);
        if self.trace && self.rustle_frames % 60 == 0 {
            let nearest = |w: &[f32; 3]| {
                self.batches
                    .iter()
                    .filter(|b| matches!(b.family, Family::Grass | Family::Lawn | Family::Shrub))
                    .flat_map(|b| b.spots.iter())
                    .map(|s| ((w[0] - s[0]).powi(2) + (w[2] - s[2]).powi(2)).sqrt())
                    .fold(f32::INFINITY, f32::min)
            };
            let seen: Vec<String> = walkers.iter().map(|(_, w)| format!("{:.2} {:.2} {:.2} (nearest {:.2})", w[0], w[1], w[2], nearest(w))).collect();
            log::info!("world: {} other Links here, {} moving: {}", walkers.len(), moving.len(), seen.join("; "));
        }
        if moving.is_empty() {
            return;
        }
        for batch in &self.batches {
            // a shrub stops the other Link about a tile from its middle: it
            // rustles as he walks into it, not as he goes by
            let (radius, shrub) = match batch.family {
                Family::Grass => (1.0f32, false),
                Family::Lawn => (0.36, false),
                Family::Shrub => (0.81, true),
                _ => continue,
            };
            for (index, spot) in batch.spots.iter().enumerate() {
                let near = |(w, step): &&([f32; 3], [f32; 3])| {
                    let (dx, dz) = (spot[0] - w[0], spot[2] - w[2]);
                    (w[1] - spot[1]).abs() <= 1.0 && dx * dx + dz * dz <= radius && (!shrub || step[0] * dx + step[2] * dz > 0.0)
                };
                let Some((walker, _)) = moving.iter().find(near) else { continue };
                let record = batch.record(index);
                let towards = angle(walker[0] - spot[0], walker[2] - spot[2]);
                if shrub {
                    let still = read_u8(memory, record) == Some(0)
                        && read_u8(memory, record + 0xD5) == Some(0)
                        && read_u32(memory, record + 0x88) == Some(0)
                        && read_u16(memory, record + 0x98) == Some(0);
                    if still {
                        let _ = write_u32(memory, record + 0x70, towards) && write_u32(memory, record + 0x64, 0xF6C1_6C17) && write_u32(memory, record + 0x88, 0x14) && write_u8(memory, record + 0xD5, 1);
                        if self.trace {
                            log::info!("world: the other Link rustles Shrub #{index}");
                        }
                    }
                } else {
                    let settled = read_u8(memory, record) == Some(0)
                        && read_u16(memory, record + 0xCC) == Some(0)
                        && read_u32(memory, record + 0xE4).is_some_and(|speed| (speed as i32).unsigned_abs() < 0x00B6_0B61);
                    if settled {
                        let _ = write_u32(memory, record + 0xD0, towards) && write_u32(memory, record + 0xE4, 0xF1C7_1C72) && write_u8(memory, record + 0x100, 1);
                        if self.trace {
                            log::info!("world: the other Link bends {:?} #{index}", batch.family);
                        }
                    }
                }
            }
        }
    }
}

/// a whole-actor prop of the catalogue, with its state now.
fn read_prop(memory: &mut Memory, actor: u32, slot: u32, vtable: u32) -> Option<Prop> {
    let which = (0..ACTOR_PROPS.len()).find(|&i| prop_matches_vtable(i, vtable))?;
    let spec = &ACTOR_PROPS[which];
    if read_u8(memory, actor + OFF_HIDING) != Some(0) {
        return None;
    }
    let handle = read_u32(memory, actor + OFF_HANDLE).filter(|&h| h != 0 && h >> 22 == slot)?;
    let actor_kind = read_u32(memory, actor + OFF_PROFILE).and_then(|p| read_u32(memory, p + 8))? as u16;
    if !spec.kinds.contains(&actor_kind) {
        return None;
    }
    if spec.skip_momentary && read_u8(memory, actor + 0x5B8) != Some(0) {
        return None;
    }
    let placement = read_u16(memory, actor + OFF_PLACEMENT)? as i16;
    let at = [read_f32(memory, actor + 8)?, read_f32(memory, actor + 12)?, read_f32(memory, actor + 16)?];
    if placement <= 0 || !at.iter().all(|v| v.is_finite() && v.abs() <= 1e6) {
        return None;
    }
    let state = read_u8(memory, actor + spec.machine + 4)? as i8;
    let since = read_u32(memory, actor + spec.machine)?;
    Some(Prop { actor, handle, which, id: ActorId { kind: actor_kind, placement, at: keys(at) }, state, since })
}

fn read_push_block(memory: &mut Memory, actor: u32, slot: u32, vtable: u32) -> Option<PushBlock> {
    if vtable != VTABLE_PUSH_STATUE && vtable != VTABLE_WATER_STATUE {
        return None;
    }
    if read_u8(memory, actor + OFF_HIDING) != Some(0) {
        return None;
    }
    let handle = read_u32(memory, actor + OFF_HANDLE).filter(|&h| h != 0 && h >> 22 == slot)?;
    let kind = read_u32(memory, actor + OFF_PROFILE).and_then(|p| read_u32(memory, p + 8))? as u16;
    if !matches!(kind, 11 | 12 | 13) {
        return None;
    }
    let placement = read_u16(memory, actor + OFF_PLACEMENT)? as i16;
    let init = [read_f32(memory, actor + 8)?, read_f32(memory, actor + 12)?, read_f32(memory, actor + 16)?];
    let pos = [
        read_f32(memory, actor + OFF_ACTOR_POS_X)?,
        read_f32(memory, actor + OFF_ACTOR_POS_X + 4)?,
        read_f32(memory, actor + OFF_ACTOR_POS_X + 8)?,
    ];
    let yaw = read_u32(memory, actor + OFF_ACTOR_YAW)?;
    if placement <= 0
        || !init.iter().all(|v| v.is_finite() && v.abs() <= 1e6)
        || !pos.iter().all(|v| v.is_finite() && v.abs() <= 1e6)
    {
        return None;
    }
    Some(PushBlock {
        actor,
        handle,
        vtable,
        id: ActorId { kind, placement, at: keys(init) },
        pos,
        yaw,
        local_lease: 0,
    })
}

/// the game's angle of a direction on the ground, a full turn being 2^32,
/// as its routine 0x68C668 makes it: x over z.
fn angle(x: f32, z: f32) -> u32 {
    if x == 0.0 && z == 0.0 {
        return 0;
    }
    let turns = (x as f64).atan2(z as f64) / std::f64::consts::TAU;
    (turns * 4_294_967_296.0).round() as i64 as u32
}

/// how a shrub left standing, for the command that does it again: 3 burnt,
/// 1 broken, 2 cut, 0 taken away without a sound.
fn shrub_how(after: u8, attack: i32) -> u8 {
    match after {
        6 => 3,
        1 => 2,
        2 if attack == 1 || attack == 15 => 1,
        2 if attack == 5 || attack == 6 => 2,
        _ => 0,
    }
}

/// the actor the game built from a drop's descriptor: of its type, put
/// where the descriptor said, and none already followed.
fn find_drop_actor(memory: &mut Memory, kind: u16, place: [f32; 3], taken: &[u32]) -> Option<u32> {
    let owner = read_u32(memory, PTR_WORLD_MGR).filter(|&o| is_heap_ptr(o))?;
    let table = read_u32(memory, owner + OFF_ACTOR_TABLE).filter(|&t| is_heap_ptr(t))?;
    let end = read_u32(memory, owner + OFF_ACTOR_TABLE + 8).filter(|&e| e >= table && e - table <= 4096 * 4)?;
    for slot in 0..(end - table) / 4 {
        let Some(actor) = read_u32(memory, table + slot * 4).filter(|&a| is_heap_ptr(a)) else { continue };
        let Some(handle) = read_u32(memory, actor + OFF_HANDLE).filter(|&h| h != 0 && h >> 22 == slot && !taken.contains(&h)) else { continue };
        if read_u8(memory, actor + OFF_HIDING) != Some(0) || read_u32(memory, actor + OFF_PROFILE).and_then(|p| read_u32(memory, p + 8)) != Some(kind as u32) {
            continue;
        }
        let at = [read_f32(memory, actor + 8), read_f32(memory, actor + 12), read_f32(memory, actor + 16)];
        if at.iter().zip(place).all(|(v, p)| v.is_some_and(|v| (v - p).abs() < 0.01)) {
            return Some(handle);
        }
    }
    None
}

/// the actor a handle names, while it is still that one.
fn live_actor(memory: &mut Memory, handle: u32) -> Option<u32> {
    let owner = read_u32(memory, PTR_WORLD_MGR).filter(|&o| is_heap_ptr(o))?;
    let table = read_u32(memory, owner + OFF_ACTOR_TABLE).filter(|&t| is_heap_ptr(t))?;
    let end = read_u32(memory, owner + OFF_ACTOR_TABLE + 8)?;
    let at = table + (handle >> 22) * 4;
    if at >= end {
        return None;
    }
    let actor = read_u32(memory, at).filter(|&a| is_heap_ptr(a))?;
    (read_u32(memory, actor + OFF_HANDLE) == Some(handle) && read_u8(memory, actor + OFF_HIDING) == Some(0)).then_some(actor)
}

fn read_counters(memory: &mut Memory, block: u32) -> WorldCounters {
    let mut c = [0u32; 12];
    for (i, value) in c.iter_mut().enumerate() {
        *value = read_u32(memory, block + WLD_COUNTERS + i as u32 * 4).unwrap_or(0);
    }
    WorldCounters {
        cuts: c[0],
        shrubs: c[1],
        spawns: c[2],
        built: c[3],
        lotteries: c[4],
        suppressed: c[5],
        done: c[6],
        failed: c[7],
        deaths: c[8],
        kills: c[9],
        bound: c[10],
        captured: c[11],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::albw_native::write_f32;
    use zakuro_core::memory::{MemoryRegion, MemoryState, Permission};

    const OWNER: u32 = 0x0900_0000;
    const TABLE: u32 = 0x0900_1000;
    const POT: u32 = 0x0900_2000;
    const RECORDS: u32 = 0x0900_3000;
    const SPOTS: u32 = 0x0900_4000;
    const SPOT: u32 = 0x0900_4100;
    const PROFILE: u32 = 0x0900_5000;
    const BLOCK: u32 = 0x0901_0000;

    fn world_memory() -> Memory {
        let mut memory = Memory::new(false, 64 * 1024 * 1024);
        let globals = memory.phys.allocate(MemoryRegion::Base, 0x1000).unwrap();
        memory.map(0x0070_6000, globals.addr, 0x1000, Permission::RW, MemoryState::Private);
        let heap = memory.phys.allocate(MemoryRegion::Application, 0x4_0000).unwrap();
        memory.map(OWNER, heap.addr, 0x4_0000, Permission::RW, MemoryState::Private);
        assert!(write_u32(&mut memory, PTR_WORLD_MGR, OWNER));
        assert!(write_u32(&mut memory, OWNER + OFF_ACTOR_TABLE, TABLE));
        assert!(write_u32(&mut memory, OWNER + OFF_ACTOR_TABLE + 8, TABLE + 8));
        // one batch of two pots, in slot 1
        let handle = (1 << 22) | 7;
        assert!(write_u32(&mut memory, TABLE + 4, POT));
        assert!(write_u32(&mut memory, POT, 0x006E_B390));
        assert!(write_u32(&mut memory, POT + OFF_HANDLE, handle));
        assert!(write_u32(&mut memory, POT + OFF_PROFILE, PROFILE));
        assert!(write_u32(&mut memory, PROFILE + 8, 327));
        assert!(write_u16_at(&mut memory, POT + OFF_PLACEMENT, 12));
        for (i, v) in [10.0f32, 0.0, -4.0].iter().enumerate() {
            assert!(write_f32(&mut memory, POT + 8 + i as u32 * 4, *v));
        }
        assert!(write_u32(&mut memory, POT + 0x620, 2));
        assert!(write_u32(&mut memory, POT + 0x624, RECORDS));
        assert!(write_u32(&mut memory, POT + OFF_SPOTS_COUNT, 2));
        assert!(write_u32(&mut memory, POT + OFF_SPOTS, SPOTS));
        for i in 0..2u32 {
            let spot = SPOT + i * 0x20;
            assert!(write_u32(&mut memory, SPOTS + i * 4, spot));
            for (j, v) in [11.0f32 + i as f32, 0.0, -4.0].iter().enumerate() {
                assert!(write_f32(&mut memory, spot + 4 + j as u32 * 4, *v));
            }
        }
        memory
    }

    fn write_u16_at(memory: &mut Memory, at: u32, value: u16) -> bool {
        crate::albw_native::write_u16(memory, at, value)
    }

    fn snap() -> AlbwSnapshot {
        AlbwSnapshot { in_game: true, course: 1, stage: 3, ..AlbwSnapshot::default() }
    }

    #[test]
    fn a_pot_broken_here_is_broken_there_and_not_twice() {
        let mut here = world_memory();
        let mut world = World::default();
        world.attach(&mut here, BLOCK, true);
        assert!(world.frame(&mut here, &snap(), 1, &[]).is_empty());
        assert!(write_u8(&mut here, RECORDS + 0x104, 1));
        let out = world.frame(&mut here, &snap(), 1, &[]);
        let [WorldChange::Break { prop, how: 1, silent: false }] = out.as_slice() else { panic!("{out:?}") };
        assert_eq!((prop.family, prop.kind, prop.placement, prop.index, prop.at), (Family::Pot, 327, 12, 1, [12000, 0, -4000]));
        assert!(world.frame(&mut here, &snap(), 1, &[]).is_empty());

        let mut there = world_memory();
        let mut other = World::default();
        other.attach(&mut there, BLOCK, true);
        other.frame(&mut there, &snap(), 2, &[]);
        let event = WorldEvent { id: 1, course: 1, stage: 3, change: out[0].clone() };
        assert!(event.sane());
        other.apply(&mut there, &snap(), &event);
        other.frame(&mut there, &snap(), 2, &[]);
        assert_eq!(read_u32(&mut there, BLOCK + WLD_CMD_WRITTEN), Some(1));
        let cmd = BLOCK + WLD_CMD_BASE + WLD_CMD_SIZE;
        assert_eq!([CMD_SEQ, CMD_OP, CMD_A, CMD_B, CMD_C].map(|at| read_u32(&mut there, cmd + at).unwrap()), [1, OP_POT, (1 << 22) | 7, 1, 1]);
        // the hook breaks it: no echo back, and the same event again does nothing
        assert!(write_u8(&mut there, RECORDS + 0x104, 1));
        assert!(write_u32(&mut there, BLOCK + WLD_CMD_DONE, 1));
        assert!(other.frame(&mut there, &snap(), 2, &[]).is_empty());
        other.apply(&mut there, &snap(), &event);
        other.frame(&mut there, &snap(), 2, &[]);
        assert_eq!(read_u32(&mut there, BLOCK + WLD_CMD_WRITTEN), Some(1));
        // another room's breaks stay there
        let elsewhere = WorldEvent { id: 2, course: 1, stage: 4, change: out[0].clone() };
        other.apply(&mut there, &snap(), &elsewhere);
        assert!(other.queue.is_empty());
    }

    #[test]
    fn who_comes_in_late_finds_the_props_gone_without_a_sound() {
        let mut here = world_memory();
        let mut world = World::default();
        world.attach(&mut here, BLOCK, true);
        world.frame(&mut here, &snap(), 1, &[]);
        // lifted: 2 then gone, 4, before the frame ends
        assert!(write_u8(&mut here, RECORDS, 4));
        world.frame(&mut here, &snap(), 1, &[]);
        let snapshot = world.snapshot();
        let [WorldChange::Break { prop, how: 2, silent: true }] = snapshot.as_slice() else { panic!("{snapshot:?}") };
        assert_eq!(prop.index, 0);

        let mut there = world_memory();
        let mut other = World::default();
        other.attach(&mut there, BLOCK, true);
        other.frame(&mut there, &snap(), 2, &[]);
        other.apply(&mut there, &snap(), &WorldEvent { id: 1, course: 1, stage: 3, change: WorldChange::Break { prop: *prop, how: 1, silent: true } });
        other.frame(&mut there, &snap(), 2, &[]);
        let cmd = BLOCK + WLD_CMD_BASE + WLD_CMD_SIZE;
        assert_eq!(read_u32(&mut there, cmd + CMD_C), Some(Family::Pot.silent() as u32));
    }

    #[test]
    fn drops_go_with_their_bytes_and_go_away_everywhere_once_picked_up() {
        let mut here = world_memory();
        let mut world = World::default();
        world.attach(&mut here, BLOCK, true);
        world.frame(&mut here, &snap(), 9, &[]);
        // the hook saw a break give a green rupee and built it
        let entry = BLOCK + WLD_DROPS_BASE + WLD_DROPS_SIZE;
        let mut data = vec![0u8; DROP_DATA];
        data[..12].copy_from_slice(&[11.0f32, 0.5, -4.0].iter().flat_map(|v| v.to_le_bytes()).collect::<Vec<u8>>());
        data[12..24].copy_from_slice(&[1.0f32, 1.0, 1.0].iter().flat_map(|v| v.to_le_bytes()).collect::<Vec<u8>>());
        data[0x26] = 1;
        assert!(write_u32(&mut here, entry + 0x0C, 63) && write_u32(&mut here, entry + 0x10, 0));
        here.write_bytes(entry + 0x20, &data);
        assert!(write_u32(&mut here, entry, 1) && write_u32(&mut here, BLOCK + WLD_DROPS_HEAD, 1));
        let rupee_handle = (1 << 22) | 9;
        let out = world.frame(&mut here, &snap(), 9, &[]);
        let [WorldChange::Drop { origin: (9, 1), kind: 63, data: sent }] = out.as_slice() else { panic!("{out:?}") };
        assert_eq!(sent, &data);
        let binding = BLOCK + WLD_BINDINGS;
        assert!(write_u32(&mut here, binding, 1) && write_u32(&mut here, binding + 0x10, rupee_handle) && write_u32(&mut here, binding + 0x18, 2));
        // the rupee is an actor in slot 1 a while, then picked up
        let pot_handle = read_u32(&mut here, POT + OFF_HANDLE).unwrap();
        assert!(write_u32(&mut here, POT + OFF_HANDLE, rupee_handle));
        assert!(world.frame(&mut here, &snap(), 9, &[]).iter().all(|c| !matches!(c, WorldChange::Gone { .. })));
        assert!(write_u32(&mut here, POT + OFF_HANDLE, pot_handle));
        let out = world.frame(&mut here, &snap(), 9, &[]);
        assert!(out.contains(&WorldChange::Gone { origin: (9, 1) }), "{out:?}");

        let mut there = world_memory();
        let mut other = World::default();
        other.attach(&mut there, BLOCK, true);
        other.frame(&mut there, &snap(), 2, &[]);
        let drop = WorldEvent { id: 1, course: 1, stage: 3, change: WorldChange::Drop { origin: (9, 1), kind: 63, data: data.clone() } };
        assert!(drop.sane());
        other.apply(&mut there, &snap(), &drop);
        other.apply(&mut there, &snap(), &drop);
        other.frame(&mut there, &snap(), 2, &[]);
        assert_eq!(read_u32(&mut there, BLOCK + WLD_CMD_WRITTEN), Some(1));
        let cmd = BLOCK + WLD_CMD_BASE + WLD_CMD_SIZE;
        let tag = read_u32(&mut there, cmd + CMD_A).unwrap();
        assert_eq!((read_u32(&mut there, cmd + CMD_OP), tag & REMOTE_TAG, read_u32(&mut there, cmd + CMD_B)), (Some(OP_SPAWN), REMOTE_TAG, Some(63)));
        let mut written = vec![0u8; DROP_DATA];
        there.read_bytes(cmd + CMD_DATA, &mut written);
        assert_eq!(written, data);
        // built there, then the breaker picked it up: it is taken away there
        assert!(write_u32(&mut there, BLOCK + WLD_CMD_DONE, 1));
        let binding = BLOCK + WLD_BINDINGS;
        assert!(write_u32(&mut there, binding, tag) && write_u32(&mut there, binding + 0x10, rupee_handle) && write_u32(&mut there, binding + 0x18, 2));
        assert!(write_u32(&mut there, POT + OFF_HANDLE, rupee_handle));
        other.frame(&mut there, &snap(), 2, &[]);
        other.apply(&mut there, &snap(), &WorldEvent { id: 2, course: 1, stage: 3, change: WorldChange::Gone { origin: (9, 1) } });
        let out = other.frame(&mut there, &snap(), 2, &[]);
        assert!(out.is_empty(), "taking it away is not told back: {out:?}");
        let cmd = BLOCK + WLD_CMD_BASE + 2 * WLD_CMD_SIZE;
        assert_eq!((read_u32(&mut there, cmd + CMD_OP), read_u32(&mut there, cmd + CMD_A)), (Some(OP_KILL), Some(rupee_handle)));
        // nonsense is refused
        let mut bad = drop.clone();
        bad.change = WorldChange::Drop { origin: (9, 2), kind: 400, data: data.clone() };
        assert!(!bad.sane());
        bad.change = WorldChange::Drop { origin: (9, 2), kind: 63, data: vec![0xFF; DROP_DATA] };
        assert!(!bad.sane());
    }

    #[test]
    fn a_drop_is_found_where_the_game_built_it_and_lost_once_gone() {
        let mut memory = world_memory();
        let rupee = 0x0900_6000;
        let profile = 0x0900_6800;
        let handle = (2 << 22) | 3;
        assert!(write_u32(&mut memory, OWNER + OFF_ACTOR_TABLE + 8, TABLE + 12));
        assert!(write_u32(&mut memory, TABLE + 8, rupee) && write_u32(&mut memory, rupee + OFF_HANDLE, handle));
        assert!(write_u32(&mut memory, rupee + OFF_PROFILE, profile) && write_u32(&mut memory, profile + 8, 63));
        for (i, v) in [11.0f32, 0.5, -4.0].iter().enumerate() {
            assert!(write_f32(&mut memory, rupee + 8 + i as u32 * 4, *v));
        }
        let mut data = vec![0u8; DROP_DATA];
        data[..12].copy_from_slice(&[11.0f32, 0.5, -4.0].iter().flat_map(|v| v.to_le_bytes()).collect::<Vec<u8>>());
        data[12..24].copy_from_slice(&[1.0f32, 1.0, 1.0].iter().flat_map(|v| v.to_le_bytes()).collect::<Vec<u8>>());
        assert_eq!(find_drop_actor(&mut memory, 63, [11.0, 0.5, -4.0], &[]), Some(handle));
        assert_eq!(find_drop_actor(&mut memory, 63, [11.0, 0.5, -4.0], &[handle]), None);
        assert_eq!(find_drop_actor(&mut memory, 45, [11.0, 0.5, -4.0], &[]), None);
        assert_eq!(find_drop_actor(&mut memory, 63, [12.0, 0.5, -4.0], &[]), None);

        let mut world = World::default();
        world.attach(&mut memory, BLOCK, true);
        world.frame(&mut memory, &snap(), 2, &[]);
        world.apply(&mut memory, &snap(), &WorldEvent { id: 1, course: 1, stage: 3, change: WorldChange::Drop { origin: (9, 4), kind: 63, data } });
        assert!(world.frame(&mut memory, &snap(), 2, &[]).is_empty());
        assert_eq!(world.drops[&(9, 4)].handle, handle);
        // picked up here: the others are told
        assert!(write_u8(&mut memory, rupee + OFF_HIDING, 1));
        assert_eq!(world.frame(&mut memory, &snap(), 2, &[]), vec![WorldChange::Gone { origin: (9, 4) }]);
    }

    #[test]
    fn grass_bends_where_the_other_link_walks() {
        let mut memory = world_memory();
        assert!(write_u32(&mut memory, POT, 0x006E_C2D8) && write_u32(&mut memory, PROFILE + 8, 319));
        assert!(write_u32(&mut memory, POT + 0x630, 2) && write_u32(&mut memory, POT + 0x634, RECORDS));
        let mut world = World::default();
        world.attach(&mut memory, BLOCK, true);
        let mac: Mac = [1, 2, 3, 4, 5, 6];
        world.frame(&mut memory, &snap(), 1, &[(mac, [11.0, 0.0, -3.0])]);
        assert_eq!(world.batches.len(), 1);
        world.frame(&mut memory, &snap(), 1, &[(mac, [11.0, 0.0, -3.3])]);
        assert_eq!(read_u32(&mut memory, RECORDS + 0xE4), Some(0), "too far yet");
        world.frame(&mut memory, &snap(), 1, &[(mac, [11.0, 0.0, -3.8])]);
        assert_eq!(read_u32(&mut memory, RECORDS + 0xE4), Some(0xF1C7_1C72));
        assert_eq!(read_u32(&mut memory, RECORDS + 0xD0), Some(0), "towards +z, where he is");
        assert_eq!(read_u8(&mut memory, RECORDS + 0x100), Some(1));
        assert_eq!(read_u32(&mut memory, RECORDS + 0x104 + 0xE4), Some(0), "the next tuft is a tile away");
        // still bending: not struck again
        assert!(write_u32(&mut memory, RECORDS + 0xE4, 0x0200_0000));
        world.frame(&mut memory, &snap(), 1, &[(mac, [11.0, 0.0, -3.9])]);
        assert_eq!(read_u32(&mut memory, RECORDS + 0xE4), Some(0x0200_0000));
    }

    const CROW: u32 = 0x0900_6000;
    const CROW_HANDLE: u32 = (2 << 22) | 5;

    fn with_scarecrow(memory: &mut Memory) {
        let profile = 0x0900_6800;
        assert!(write_u32(memory, OWNER + OFF_ACTOR_TABLE + 8, TABLE + 12));
        assert!(write_u32(memory, TABLE + 8, CROW) && write_u32(memory, CROW, 0x006D_1830) && write_u32(memory, CROW + OFF_HANDLE, CROW_HANDLE));
        assert!(write_u32(memory, CROW + OFF_PROFILE, profile) && write_u32(memory, profile + 8, 128));
        assert!(write_u16_at(memory, CROW + OFF_PLACEMENT, 3));
        for (i, v) in [2.0f32, 0.0, 2.0].iter().enumerate() {
            assert!(write_f32(memory, CROW + 8 + i as u32 * 4, *v));
        }
    }

    fn hit(memory: &mut Memory, state: u8, hits: u32) {
        assert!(write_u8(memory, CROW + 0x418, state) && write_u32(memory, CROW + 0x414, 0) && write_u32(memory, CROW + 0x490, hits));
    }

    #[test]
    fn the_scarecrow_takes_each_hit_and_breaks_in_both_games() {
        let mut here = world_memory();
        with_scarecrow(&mut here);
        assert!(write_u32(&mut here, CROW + 0x414, 40));
        let mut world = World::default();
        world.attach(&mut here, BLOCK, true);
        world.frame(&mut here, &snap(), 1, &[]);
        assert_eq!(world.props.len(), 1);
        hit(&mut here, 1, 1);
        let out = world.frame(&mut here, &snap(), 1, &[]);
        let id = ActorId { kind: 128, placement: 3, at: [2000, 0, 2000] };
        assert_eq!(out, vec![WorldChange::Prop { actor: id, from: 0, to: 1, count: 1, silent: false }]);
        // hit again before it settled: the state is set again, its frames start over
        assert!(write_u32(&mut here, CROW + 0x414, 12));
        world.frame(&mut here, &snap(), 1, &[]);
        hit(&mut here, 1, 2);
        assert_eq!(world.frame(&mut here, &snap(), 1, &[]), vec![WorldChange::Prop { actor: id, from: 1, to: 1, count: 2, silent: false }]);
        hit(&mut here, 3, 3);
        let broken = world.frame(&mut here, &snap(), 1, &[]);
        assert_eq!(broken, vec![WorldChange::Prop { actor: id, from: 1, to: 3, count: 3, silent: false }]);
        assert_eq!(world.snapshot(), vec![WorldChange::Prop { actor: id, from: 3, to: 3, count: 0, silent: true }]);

        let mut there = world_memory();
        with_scarecrow(&mut there);
        let mut other = World::default();
        other.attach(&mut there, BLOCK, true);
        other.frame(&mut there, &snap(), 2, &[]);
        let event = |id, change: &WorldChange| WorldEvent { id, course: 1, stage: 3, change: change.clone() };
        let first = event(1, &out[0]);
        assert!(first.sane());
        other.apply(&mut there, &snap(), &first);
        other.frame(&mut there, &snap(), 2, &[]);
        let cmd = BLOCK + WLD_CMD_BASE + WLD_CMD_SIZE;
        assert_eq!([CMD_OP, CMD_A, CMD_B, CMD_C, CMD_D].map(|at| read_u32(&mut there, cmd + at).unwrap()), [OP_STATE, CROW_HANDLE, 1, 0, 1]);
        // the hook sets it: not told back
        hit(&mut there, 1, 1);
        assert!(write_u32(&mut there, BLOCK + WLD_CMD_DONE, 1));
        assert!(other.frame(&mut there, &snap(), 2, &[]).is_empty());
        // broken: its drops are left to the breaker's game
        other.apply(&mut there, &snap(), &event(2, &broken[0]));
        other.frame(&mut there, &snap(), 2, &[]);
        let cmd = BLOCK + WLD_CMD_BASE + 2 * WLD_CMD_SIZE;
        assert_eq!([CMD_OP, CMD_B, CMD_C, CMD_D].map(|at| read_u32(&mut there, cmd + at).unwrap()), [OP_STATE, 3, 0x100, 3]);
        // once broken, a late hit does nothing
        hit(&mut there, 3, 3);
        assert!(write_u32(&mut there, BLOCK + WLD_CMD_DONE, 2));
        other.frame(&mut there, &snap(), 2, &[]);
        other.apply(&mut there, &snap(), &first);
        other.frame(&mut there, &snap(), 2, &[]);
        assert_eq!(read_u32(&mut there, BLOCK + WLD_CMD_WRITTEN), Some(2));
    }

    fn ring_entry(memory: &mut Memory, seq: u32, kind: u32, source: u32, index: u32, how: u32) {
        let entry = BLOCK + WLD_CUTS_BASE + (seq % WLD_CUTS_CAP) * WLD_CUTS_SIZE;
        assert!(write_u32(memory, entry + 4, kind) && write_u32(memory, entry + 8, source) && write_u32(memory, entry + 12, index) && write_u32(memory, entry + 16, how));
        assert!(write_u32(memory, entry, seq) && write_u32(memory, BLOCK + WLD_CUTS_HEAD, seq));
    }

    fn command(memory: &mut Memory, seq: u32) -> [u32; 2] {
        let at = BLOCK + WLD_CMD_BASE + (seq % WLD_CMD_CAP) * WLD_CMD_SIZE;
        [read_u32(memory, at + CMD_OP).unwrap(), read_u32(memory, at + CMD_A).unwrap()]
    }

    #[test]
    fn the_wallet_goes_both_ways_and_what_came_from_the_others_is_not_told_back() {
        let mut memory = world_memory();
        let mut world = World::default();
        world.attach(&mut memory, BLOCK, true);
        let mut here = AlbwSnapshot { rupees: 100, hook_beats: 10, ..snap() };
        assert!(world.frame(&mut memory, &here, 1, &[]).is_empty());
        assert_eq!(world.wallet(), Some(100));
        here.rupees = 120;
        here.hook_beats = 11;
        assert_eq!(world.frame(&mut memory, &here, 1, &[]), vec![WorldChange::Wallet { delta: 20 }]);
        // the other spent 50: the hook takes it, the wallet moves, nothing goes back
        world.reward(&WorldChange::Wallet { delta: -50 });
        world.frame(&mut memory, &here, 1, &[]);
        assert_eq!(command(&mut memory, 1), [OP_WALLET, (-50i32) as u32]);
        assert!(write_u32(&mut memory, BLOCK + WLD_WALLET_APPLIED, (-50i32) as u32) && write_u32(&mut memory, BLOCK + WLD_CMD_DONE, 1));
        here.rupees = 70;
        here.hook_beats = 12;
        assert!(world.frame(&mut memory, &here, 1, &[]).is_empty());
        // spent here while the other's rupees came in: only the spending is told
        assert!(write_u32(&mut memory, BLOCK + WLD_WALLET_APPLIED, (-45i32) as u32));
        here.rupees = 65;
        here.hook_beats = 13;
        assert_eq!(world.frame(&mut memory, &here, 1, &[]), vec![WorldChange::Wallet { delta: -10 }]);
        // a state loaded brings the heartbeat back: no spending
        here.rupees = 300;
        here.hook_beats = 4;
        assert!(world.frame(&mut memory, &here, 1, &[]).is_empty());
        // gone to the title: forgotten until in play again
        world.frame(&mut memory, &AlbwSnapshot::default(), 1, &[]);
        assert_eq!(world.wallet(), None);
    }

    #[test]
    fn a_heart_heals_both_once_and_a_monster_part_goes_to_both() {
        let mut memory = world_memory();
        let mut world = World::default();
        world.attach(&mut memory, BLOCK, true);
        world.frame(&mut memory, &snap(), 1, &[]);
        let heart = (2 << 22) | 9;
        world.track((7, 1), Tracked { tag: 1, kind: 45, data: vec![0; DROP_DATA], handle: heart, gone: false, picked_here: false, age: 0 });
        // picked up here: healed, the others told which drop it was
        ring_entry(&mut memory, 1, CUT_HEAL, heart, 0, 4);
        ring_entry(&mut memory, 2, CUT_ITEM, 0, 0, 0x3B);
        ring_entry(&mut memory, 3, CUT_ITEM, 0, 0, 0x10);
        let out = world.frame(&mut memory, &snap(), 1, &[]);
        assert!(out.contains(&WorldChange::Heal { amount: 4, origin: Some((7, 1)) }), "{out:?}");
        assert!(out.contains(&WorldChange::Item { item: 0x3B }));
        assert!(!out.iter().any(|c| matches!(c, WorldChange::Item { item: 0x10 })));
        // the other picked up his copy of the same heart: no second heal here
        world.reward(&WorldChange::Heal { amount: 4, origin: Some((7, 1)) });
        // a heart only he had, and his monster part: given
        world.reward(&WorldChange::Heal { amount: 20, origin: None });
        world.reward(&WorldChange::Item { item: 0x3A });
        world.frame(&mut memory, &snap(), 1, &[]);
        assert_eq!(read_u32(&mut memory, BLOCK + WLD_CMD_WRITTEN), Some(2));
        assert_eq!([command(&mut memory, 1), command(&mut memory, 2)], [[OP_HEAL, 20], [OP_GIVE, 0x3A]]);
        // rewards wait for a room change, the room's own changes do not
        let personal = WorldEvent { id: 9, course: 9, stage: 9, change: WorldChange::Item { item: 0x3C } };
        assert!(personal.sane());
        world.apply(&mut memory, &snap(), &personal);
        world.frame(&mut memory, &AlbwSnapshot { scene_pending: true, ..snap() }, 1, &[]);
        world.frame(&mut memory, &snap(), 1, &[]);
        assert_eq!(command(&mut memory, 3), [OP_GIVE, 0x3C]);
        assert!(!WorldEvent { id: 1, course: 1, stage: 3, change: WorldChange::Item { item: 0x10 } }.sane());
        assert!(!WorldEvent { id: 1, course: 1, stage: 3, change: WorldChange::Wallet { delta: 0 } }.sane());
    }

    #[test]
    fn the_game_angle_runs_from_z_towards_x() {
        assert_eq!(angle(0.0, 1.0), 0);
        assert_eq!(angle(1.0, 0.0), 0x4000_0000);
        assert_eq!(angle(0.0, -1.0), 0x8000_0000);
        assert_eq!(angle(-1.0, 0.0), 0xC000_0000);
        assert_eq!(shrub_how(2, 1), 1);
        assert_eq!(shrub_how(2, 5), 2);
        assert_eq!(shrub_how(6, 0), 3);
        assert_eq!(shrub_how(2, 9), 0);
    }

    #[test]
    fn momentary_floor_switch_uses_peers_while_color_switch_and_push_statue_sync() {
        let mut memory = world_memory();
        let sw_mom = 0x0900_6000;
        let sw_col = 0x0900_7000;
        let statue = 0x0900_8000;
        let prof_mom = 0x0900_6800;
        let prof_col = 0x0900_7800;
        let prof_st = 0x0900_8800;
        let h_mom = (2 << 22) | 11;
        let h_col = (3 << 22) | 12;
        let h_st = (4 << 22) | 13;
        assert!(write_u32(&mut memory, OWNER + OFF_ACTOR_TABLE + 8, TABLE + 20));
        assert!(write_u32(&mut memory, TABLE + 8, sw_mom) && write_u32(&mut memory, sw_mom, 0x006D_4D24));
        assert!(write_u32(&mut memory, sw_mom + OFF_HANDLE, h_mom) && write_u32(&mut memory, sw_mom + OFF_PROFILE, prof_mom) && write_u32(&mut memory, prof_mom + 8, 229));
        assert!(write_u16_at(&mut memory, sw_mom + OFF_PLACEMENT, 5) && write_u8(&mut memory, sw_mom + 0x5B8, 1));
        assert!(write_u32(&mut memory, TABLE + 12, sw_col) && write_u32(&mut memory, sw_col, 0x006D_8010));
        assert!(write_u32(&mut memory, sw_col + OFF_HANDLE, h_col) && write_u32(&mut memory, sw_col + OFF_PROFILE, prof_col) && write_u32(&mut memory, prof_col + 8, 221));
        assert!(write_u16_at(&mut memory, sw_col + OFF_PLACEMENT, 6) && write_u8(&mut memory, sw_col + 0x418, 0));
        assert!(write_u32(&mut memory, TABLE + 16, statue) && write_u32(&mut memory, statue, VTABLE_PUSH_STATUE));
        assert!(write_u32(&mut memory, statue + OFF_HANDLE, h_st) && write_u32(&mut memory, statue + OFF_PROFILE, prof_st) && write_u32(&mut memory, prof_st + 8, 11));
        assert!(write_u16_at(&mut memory, statue + OFF_PLACEMENT, 7));
        for (i, v) in [4.0f32, 0.0, 6.0].iter().enumerate() {
            assert!(write_f32(&mut memory, statue + 8 + i as u32 * 4, *v));
            assert!(write_f32(&mut memory, statue + OFF_ACTOR_POS_X + i as u32 * 4, *v));
        }

        let mut world = World::default();
        world.attach(&mut memory, BLOCK, true);
        let mac: Mac = [1, 2, 3, 4, 5, 6];
        world.frame(&mut memory, &snap(), 1, &[(mac, [4.0, 0.0, 6.0])]);
        assert_eq!(world.props.len(), 1, "momentary switch skipped, color switch tracked");
        assert_eq!(world.props[0].id.kind, 221);
        assert_eq!(world.push_blocks.len(), 1);
        assert_eq!(read_u32(&mut memory, BLOCK + WLD_PEER_COUNT), Some(1));
        assert_eq!(read_f32(&mut memory, BLOCK + WLD_PEER_BASE + 4), Some(4.0));

        assert!(write_u8(&mut memory, sw_col + 0x418, 1));
        let out = world.frame(&mut memory, &snap(), 1, &[]);
        assert!(out.iter().any(|c| matches!(c, WorldChange::Prop { actor, to: 1, .. } if actor.kind == 221)));
        assert!(world.snapshot().iter().any(|c| matches!(c, WorldChange::Prop { actor, to: 1, silent: true, .. } if actor.kind == 221)));

        assert!(write_f32(&mut memory, statue + OFF_ACTOR_POS_X, 5.5));
        world.frame(&mut memory, &snap(), 1, &[]);
        let poses = world.local_push_blocks();
        assert_eq!(poses.len(), 1);
        assert!(poses[0].moving && (poses[0].pos[0] - 5.5).abs() < 1e-4);

        let mut other = World::default();
        other.attach(&mut memory, BLOCK, true);
        other.frame(&mut memory, &snap(), 2, &[]);
        other.receive_push_blocks((1, 3), &poses);
        other.frame(&mut memory, &snap(), 2, &[]);
        assert_eq!(read_u32(&mut memory, BLOCK + WLD_BLOCK_COUNT), Some(1));
        assert_eq!(read_f32(&mut memory, BLOCK + WLD_BLOCK_BASE + WBLK_POS), Some(5.5));
    }

    #[test]
    fn external_wallet_deltas_are_isolated_from_broadcast_even_when_mixed_or_clamped() {
        let mut memory = world_memory();
        let mut world = World::default();
        world.attach(&mut memory, BLOCK, true);
        let test_player = 0x0891_0001;
        let mut here = AlbwSnapshot { rupees: 500, hook_beats: 10, player_ptr: test_player, ..snap() };
        assert!(world.frame(&mut memory, &here, 1, &[]).is_empty());

        world.absorb_external_wallet_delta(100);
        here.rupees = 600;
        here.hook_beats = 11;
        assert!(world.frame(&mut memory, &here, 1, &[]).is_empty());
        assert_eq!(world.wallet(), Some(500));

        note_external_wallet_delta(test_player, 1000);
        here.rupees = 1620;
        here.hook_beats = 12;
        assert_eq!(world.frame(&mut memory, &here, 1, &[]), vec![WorldChange::Wallet { delta: 20 }]);
        assert_eq!(world.wallet(), Some(520));

        note_external_wallet_delta(test_player, 8379);
        here.rupees = 9999;
        here.hook_beats = 13;
        assert!(world.frame(&mut memory, &here, 1, &[]).is_empty());

        note_external_wallet_delta(test_player, -9999);
        here.rupees = 0;
        here.hook_beats = 14;
        assert!(world.frame(&mut memory, &here, 1, &[]).is_empty());
        assert_eq!(world.wallet(), Some(520));

        let moved_player = 0x0891_0002;
        note_external_wallet_delta(test_player, 250);
        here.player_ptr = moved_player;
        here.rupees = 200;
        here.hook_beats = 15;
        assert_eq!(world.frame(&mut memory, &here, 1, &[]), vec![WorldChange::Wallet { delta: -50 }]);
        assert_eq!(world.wallet(), Some(470));
        assert!(write_u32(&mut memory, BLOCK + WLD_WALLET_APPLIED, 25));
        here.rupees += 25;
        here.hook_beats += 1;
        assert!(world.frame(&mut memory, &here, 1, &[]).is_empty());
        assert_eq!(world.wallet(), Some(495));
        clear_external_wallet_delta(test_player);
        clear_external_wallet_delta(moved_player);
    }

    #[test]
    fn reset_wallet_baseline_suppresses_reload_with_higher_hook_beats() {
        let mut memory = world_memory();
        let mut world = World::default();
        world.attach(&mut memory, BLOCK, true);
        let test_player = 0x0891_0003;
        let mut here = AlbwSnapshot { rupees: 200, hook_beats: 100, player_ptr: test_player, ..snap() };
        assert!(world.frame(&mut memory, &here, 1, &[]).is_empty());

        note_external_wallet_delta(test_player, 100);
        world.reset_wallet_baseline();
        assert_eq!(world.wallet(), None);

        assert!(write_u32(&mut memory, BLOCK + WLD_WALLET_APPLIED, 40));
        here.rupees = 900;
        here.hook_beats = 500;
        assert!(world.frame(&mut memory, &here, 1, &[]).is_empty());
        assert_eq!(world.wallet(), Some(900));

        here.rupees = 910;
        here.hook_beats = 501;
        assert_eq!(world.frame(&mut memory, &here, 1, &[]), vec![WorldChange::Wallet { delta: 10 }]);
        clear_external_wallet_delta(test_player);
    }

    #[test]
    fn rewards_queue_coalesces_same_sign_wallet_deltas_at_capacity() {
        let mut world = World::default();
        for _ in 0..256 {
            world.reward(&WorldChange::Wallet { delta: 5 });
        }
        world.reward(&WorldChange::Wallet { delta: 20 });
        assert_eq!(world.rewards.len(), 256);
        let sum: i32 = world.rewards.iter().map(|c| c.a as i32).sum();
        assert_eq!(sum, 256 * 5 + 20);
    }

    #[test]
    fn flush_clears_stale_cmd_result_and_poll_tracks_harmonized_codes_without_requeue() {
        let mut memory = world_memory();
        let mut world = World::default();
        world.attach(&mut memory, BLOCK, true);
        let slot1 = BLOCK + WLD_CMD_BASE + WLD_CMD_SIZE;
        assert!(write_u32(&mut memory, slot1 + CMD_RESULT, CMD_RES_INTERRUPTED));

        world.reward(&WorldChange::Wallet { delta: 15 });
        let test_player = 0x0891_0010;
        let here = AlbwSnapshot { rupees: 100, hook_beats: 1, player_ptr: test_player, ..snap() };
        assert!(world.frame(&mut memory, &here, 1, &[]).is_empty());
        assert_eq!(read_u32(&mut memory, slot1 + CMD_SEQ), Some(1));
        assert_eq!(read_u32(&mut memory, slot1 + CMD_RESULT), Some(CMD_RES_NONE));

        let slot2 = BLOCK + WLD_CMD_BASE + 2 * WLD_CMD_SIZE;
        let slot3 = BLOCK + WLD_CMD_BASE + 3 * WLD_CMD_SIZE;
        assert!(write_u32(&mut memory, slot1 + CMD_RESULT, CMD_RES_INTERRUPTED));
        assert!(write_u32(&mut memory, slot2 + CMD_SEQ, 2) && write_u32(&mut memory, slot2 + CMD_RESULT, CMD_RES_NOT_NOW));
        assert!(write_u32(&mut memory, slot3 + CMD_SEQ, 3) && write_u32(&mut memory, slot3 + CMD_RESULT, CMD_RES_REFUSED));
        assert!(write_u32(&mut memory, BLOCK + WLD_CMD_DONE, 3));
        assert!(write_u32(&mut memory, BLOCK + WLD_CMD_NOT_NOW, 1));
        assert!(write_u32(&mut memory, BLOCK + WLD_CMD_REFUSED, 2));
        assert!(write_u32(&mut memory, BLOCK + WLD_CMD_INTERRUPTED, 3));

        let next = AlbwSnapshot { rupees: 100, hook_beats: 2, player_ptr: test_player, ..snap() };
        assert!(world.frame(&mut memory, &next, 1, &[]).is_empty());
        let probe = world.probe();
        assert_eq!((probe.cmd_not_now, probe.cmd_refused, probe.cmd_interrupted), (1, 2, 3));
        assert_eq!(world.cmd_done_seen, 3);
        assert!(world.queue.is_empty() && world.rewards.is_empty());
        clear_external_wallet_delta(test_player);
    }

    #[test]
    fn resync_rollback_clears_stale_cmd_active() {
        let mut memory = world_memory();
        let mut world = World::default();
        world.attach(&mut memory, BLOCK, true);
        world.written = 20;
        world.cmd_done_seen = 19;
        assert!(write_u32(&mut memory, BLOCK + WLD_CMD_WRITTEN, 20));
        assert!(write_u32(&mut memory, BLOCK + WLD_CMD_DONE, 0));
        assert!(write_u32(&mut memory, BLOCK + WLD_CMD_ACTIVE, 20));

        let test_player = 0x0891_0011;
        let here = AlbwSnapshot { rupees: 100, hook_beats: 5, player_ptr: test_player, ..snap() };
        assert!(world.frame(&mut memory, &here, 1, &[]).is_empty());
        assert_eq!(read_u32(&mut memory, BLOCK + WLD_CMD_ACTIVE), Some(0));
        assert_eq!(read_u32(&mut memory, BLOCK + WLD_CMD_WRITTEN), Some(0));
        assert_eq!(world.written, 0);
        assert_eq!(world.cmd_done_seen, 0);
        clear_external_wallet_delta(test_player);
    }

    #[test]
    fn reconciled_wallet_applied_clamps_preserve_shared_balance_without_echo() {
        let mut memory = world_memory();
        let mut world = World::default();
        world.attach(&mut memory, BLOCK, true);
        let test_player = 0x0891_0012;
        let mut here = AlbwSnapshot { rupees: 9980, hook_beats: 10, player_ptr: test_player, ..snap() };
        assert!(world.frame(&mut memory, &here, 1, &[]).is_empty());
        assert_eq!(world.wallet(), Some(9980));

        assert!(write_u32(&mut memory, BLOCK + WLD_WALLET_APPLIED, 19));
        here.rupees = 9999;
        here.hook_beats = 11;
        assert!(world.frame(&mut memory, &here, 1, &[]).is_empty());
        assert_eq!(world.wallet(), Some(9999));

        here.rupees = 20;
        here.hook_beats = 12;
        assert_eq!(world.frame(&mut memory, &here, 1, &[]), vec![WorldChange::Wallet { delta: -9979 }]);
        assert_eq!(world.wallet(), Some(20));

        assert!(write_u32(&mut memory, BLOCK + WLD_WALLET_APPLIED, 19u32.wrapping_add((-20i32) as u32)));
        here.rupees = 0;
        here.hook_beats = 13;
        assert!(world.frame(&mut memory, &here, 1, &[]).is_empty());
        assert_eq!(world.wallet(), Some(0));
        clear_external_wallet_delta(test_player);
    }
}
