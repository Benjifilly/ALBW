//! Synchronizes enemies and dungeon bosses across rooms in co-op.
//! Each enemy is simulated unrestrained on its closest active owner while
//! other players in the room interpolate its pose, sync skeletal clips,
//! direct AI queries toward the nearest living Link, and converge HP through
//! an idempotent damage ledger.

use std::collections::{HashMap, HashSet, VecDeque};

use serde::{Deserialize, Serialize};

use crate::albw_native::{
    is_heap_ptr, read_f32, read_u16, read_u32, read_u8, write_f32, write_u32, AlbwSnapshot, OFF_ACTOR_POS_X,
    OFF_ACTOR_YAW,
};
use crate::albw_world::{World, SHARED_ENEMY_DROPS};
use crate::Memory;

pub const COOP_ENEMY_BLOCK: u32 = 0x007A_FF84;
pub const HOOK_ENEMY: u32 = 11;
pub const ENEMY_SIZE: u32 = 0x0001_0000;
pub const ENEMY_WIPE: usize = 0x7000;
pub const ENEMY_MAGIC: &[u8; 8] = b"FRESCENM";
pub const ENEMY_NAME: &[u8] = b"";
pub const ENEMY_VERSION_VAL: u32 = 1;
pub const MAX_ENEMY_POSES: usize = 32;
const MAX_SNAPSHOT_HITS: usize = 64;

const PTR_WORLD_MGR: u32 = 0x0070_6E20;
const OFF_ACTOR_TABLE: u32 = 0x0003_DBC0;
const OFF_ACTOR_PLACEMENT: u32 = 0x58;
const OFF_ACTOR_HANDLE: u32 = 0x2CC;
const OFF_ACTOR_PROFILE: u32 = 0x2D0;
const OFF_ACTOR_HIDING: u32 = 0x2D7;
const OFF_ACTOR_CALC_RADIUS: u32 = 0x3AC;
const OFF_ACTOR_CULLED: u32 = 0x3CD;
const OFF_ENEMY_BODY: u32 = 0x410;
const OFF_ENEMY_ANIM: u32 = 0x418;
const OFF_ENEMY_HP: u32 = 0x508;
const OFF_ENEMY_MAX_HP: u32 = 0x50A;

const ENM_VTABLE_SIG_4C: u32 = 0x004F_B130;
const ENM_VTABLE_SIG_6C: u32 = 0x004F_C13C;
const ENM_VTABLE_EXCL_0: u32 = 0x006D_BE00;
const ENM_VTABLE_EXCL_1: u32 = 0x006D_EDB0;

const ENM_ENABLED: u32 = 0x000C;
const ENM_COURSE: u32 = 0x0014;
const ENM_STAGE: u32 = 0x0018;
const ENM_LOCAL_ALIVE: u32 = 0x001C;
const ENM_COUNTERS: u32 = 0x0020;
const ENM_ACTIVE_SYNC_BUF: u32 = 0x0078;
const ENM_SYNC_SEQ: u32 = 0x007C;
const ENM_CAP_HEAD: u32 = 0x0080;
const ENM_PEER_COUNT: u32 = 0x00A0;
const ENM_LOCAL_POS_VALID: u32 = 0x00A4;
const ENM_LOCAL_POS: u32 = 0x00B0;

const ENM_PEERS_BASE: u32 = 0x0100;
const ENM_PEERS_CAP: u32 = 8;
const ENM_PEER_SIZE: u32 = 0x20;
const PEER_VALID: u32 = 0x00;
const PEER_POS: u32 = 0x04;
const PEER_TAG: u32 = 0x10;

const ENM_HIT_SCRATCH: u32 = 0x0200;
const ENM_HIT_DESC: u32 = 0x0248;

const ENM_SYNC_A: u32 = 0x0400;
const ENM_SYNC_B: u32 = 0x2480;
const ENM_SYNC_HDR: u32 = 0x0040;
const ENM_SYNC_CAP: u32 = 64;
const ENM_SYNC_SIZE: u32 = 0x80;
const SB_SEQ: u32 = 0x00;
const SB_COUNT: u32 = 0x04;
const SB_COURSE: u32 = 0x08;
const SB_STAGE: u32 = 0x0C;
const SB_WRITE_HB: u32 = 0x10;
const SB_DURATION: u32 = 0x14;
const SE_ACTOR: u32 = 0x00;
const SE_HANDLE: u32 = 0x04;
const SE_VTABLE: u32 = 0x08;
const SE_KIND: u32 = 0x0C;
const SE_PLACEMENT: u32 = 0x10;
const SE_MODE: u32 = 0x14;
const SE_FLAGS: u32 = 0x18;
const SE_ANIM: u32 = 0x1C;
const SE_INIT_POS: u32 = 0x20;
const SE_START_POS: u32 = 0x2C;
const SE_TARGET_POS: u32 = 0x38;
const SE_START_YAW: u32 = 0x44;
const SE_TARGET_YAW: u32 = 0x48;
const SE_TARGET_HP: u32 = 0x4C;
const SE_MAX_HP: u32 = 0x50;

const ENM_CAP_BASE: u32 = 0x4500;
const ENM_CAP_CAP: u32 = 64;
const ENM_CAP_SIZE: u32 = 0x40;
const ECAP_SEQ: u32 = 0x00;
const ECAP_HANDLE: u32 = 0x08;
const ECAP_VTABLE: u32 = 0x0C;
const ECAP_KIND: u32 = 0x10;
const ECAP_PLACEMENT: u32 = 0x14;
const ECAP_HP_BEFORE: u32 = 0x18;
const ECAP_HP_AFTER: u32 = 0x1C;
const ECAP_MAX_HP: u32 = 0x20;
const ECAP_PROFILE: u32 = 0x24;
const ECAP_FLAGS: u32 = 0x2C;
const ECAP_HIT_DIR: u32 = 0x30;

const ENM_CMD_BASE: u32 = 0x5500;
const ENM_CMD_CAP: u32 = 32;
const ENM_CMD_SIZE: u32 = 0x80;
const ECMD_SEQ: u32 = 0x00;
const ECMD_STATE: u32 = 0x04;
const ECMD_OP: u32 = 0x08;
const ECMD_LEASE: u32 = 0x0C;
const ECMD_ACTOR: u32 = 0x10;
const ECMD_HANDLE: u32 = 0x14;
const ECMD_VTABLE: u32 = 0x18;
const ECMD_KIND: u32 = 0x1C;
const ECMD_PLACEMENT: u32 = 0x20;
const ECMD_TARGET_HP: u32 = 0x24;
const ECMD_MAX_HP: u32 = 0x28;
const ECMD_PROFILE: u32 = 0x2C;
const ECMD_FLAGS: u32 = 0x30;
const ECMD_INIT_POS: u32 = 0x40;
const ECMD_HIT_DIR: u32 = 0x4C;

const ENM_MODE_OWNER: u32 = 0;
const ENM_MODE_FOLLOW: u32 = 1;
const ENM_MODE_DYING_FOLLOW: u32 = 2;
const ENM_MODE_KILL_SILENT: u32 = 3;

const ENM_FLAG_BOSS: u32 = 1;
const ENM_FLAG_HAS_ANIM: u32 = 2;
const ENM_FLAG_SUPPRESS_DROP: u32 = 4;
const ENM_FLAG_SNAP: u32 = 8;
const ENM_FLAG_REMOTE_ACTIVE: u32 = 16;

const ENM_CMD_FREE: u32 = 0;
const ENM_CMD_ARMED: u32 = 1;
#[allow(dead_code)]
const ENM_CMD_CLAIMED: u32 = 2;
const ENM_CMD_DONE: u32 = 3;
const ENM_CMD_REJECTED: u32 = 4;

const ENM_OP_REPLAY_HIT: u32 = 1;
const ENM_OP_SET_HP: u32 = 2;
const ENM_OP_KILL_SILENT: u32 = 3;

const POSE_DYING: u8 = 1;
const POSE_ACTIVE: u8 = 2;
const POSE_BOSS: u8 = 4;
const POSE_SNAP: u8 = 8;

const NO_ANIM: u16 = 0xFFFF;
// Local mailbox only. Older hooks ignore animation values above 511.
const SOLDIER_BODY: u16 = 0x8000;

fn soldier_pose(anim: u16) -> bool {
    anim & 0xF000 == SOLDIER_BODY
}

// Soldiers 526/527 have one material (index 0) and 15 skeletal clips. Use
// 256..511 for the frame and the spare flag nibble for the clip. Legacy
// clients skip out-of-range materials and keep reading movement and effects.
fn wire_animation(anim: u16, flags: u8) -> (u16, u8) {
    if soldier_pose(anim) {
        (0x100 | (anim & 0xFF), flags | ((anim >> 4) as u8 & 0xF0))
    } else {
        (anim, flags)
    }
}

fn local_animation(pose: &EnemyPose) -> u16 {
    let kind = match pose.key {
        EnemyKey::Static { kind, .. } | EnemyKey::Dynamic { kind, .. } | EnemyKey::Spawned { kind, .. } => kind,
    };
    if matches!(kind, 526 | 527) && (256..512).contains(&pose.anim) {
        let clip = pose.flags >> 4;
        if clip >= 15 {
            return NO_ANIM;
        }
        SOLDIER_BODY | (u16::from(clip) << 8) | (pose.anim & 0xFF)
    } else {
        pose.anim
    }
}
const MAX_HP_BOUND: i16 = 2048;
const CMD_LEASE_FRAMES: u32 = 120;
const KEEPALIVE_FRAMES: u32 = 15;
const CULLED_KEEPALIVE_FRAMES: u32 = 60;
const OWNER_MISSING_POSE_FRAMES: u32 = 20;
const HANDOVER_MARGIN: f32 = 3.0;
const HANDOVER_HOLD_FRAMES: u32 = 30;
const OWNER_STALE_FRAMES: u32 = 90;
const ACTIVE_DIST_SQ: f32 = 19.0 * 19.0;

const TARGET_DELAY_FRAMES: f64 = 6.0;
const MAX_EXTRAPOLATE_FRAMES: f64 = 4.0;
const CLOCK_DRIFT: f64 = 0.02;
const CLOCK_RESYNC_FRAMES: f64 = 60.0;
const SNAP_DIST_SQ: f32 = 16.0;

const _: () = assert!(ENM_LOCAL_POS + 12 <= ENM_PEERS_BASE);
const _: () = assert!(ENM_PEERS_BASE + ENM_PEERS_CAP * ENM_PEER_SIZE <= ENM_HIT_SCRATCH);
const _: () = assert!(ENM_HIT_DESC + 24 <= ENM_SYNC_A);
const _: () = assert!(ENM_SYNC_A + ENM_SYNC_HDR + ENM_SYNC_CAP * ENM_SYNC_SIZE <= ENM_SYNC_B);
const _: () = assert!(ENM_SYNC_B + ENM_SYNC_HDR + ENM_SYNC_CAP * ENM_SYNC_SIZE <= ENM_CAP_BASE);
const _: () = assert!(ENM_CAP_BASE + ENM_CAP_CAP * ENM_CAP_SIZE <= ENM_CMD_BASE);
const _: () = assert!(ENM_CMD_BASE + ENM_CMD_CAP * ENM_CMD_SIZE <= ENEMY_WIPE as u32);
const _: () = assert!(ENEMY_WIPE as u32 <= ENEMY_SIZE);
const _: () = assert!(crate::albw_wall::COOP_WALL_BLOCK + 4 <= COOP_ENEMY_BLOCK);
const _: () = assert!(COOP_ENEMY_BLOCK + 4 <= crate::albw_prog::COOP_PROG_BLOCK);

pub fn enabled() -> bool {
    std::env::var_os("FRESC_ENEMY").is_none_or(|v| v != "0" && !v.is_empty())
}

#[derive(Default, Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct EnemyCounters {
    pub poses_applied: u32,
    pub anims_applied: u32,
    pub hits_captured: u32,
    pub hits_native: u32,
    pub hits_fallback: u32,
    pub kills_silent: u32,
    pub nearest_picks: u32,
    pub unculls: u32,
    pub die_suppressed: u32,
    pub failed: u32,
}

#[derive(Debug, Clone, Serialize)]
pub struct EnemyActorProbe {
    pub key: String,
    pub kind: u16,
    pub placement: i16,
    pub pos: [f32; 3],
    pub init_pos: [f32; 3],
    pub yaw: u32,
    pub hp: i16,
    pub max_hp: i16,
    pub active: bool,
    pub is_boss: bool,
    pub calc_radius: f32,
    pub anim: u16,
    pub owner_tag: Option<u32>,
    pub is_owner: bool,
    pub mode: Option<u32>,
    pub flags: Option<u32>,
    pub dist_to_link: Option<f32>,
}

#[derive(Debug, Clone, Serialize)]
pub struct EnemyProbe {
    pub attached: bool,
    pub enabled: bool,
    pub room: Option<(u8, u32)>,
    pub local_tag: u32,
    pub counters: EnemyCounters,
    pub ledger_count: usize,
    pub silent_peers_count: usize,
    pub active_boss: Option<u16>,
    pub actors: Vec<EnemyActorProbe>,
}

pub fn is_boss_kind(kind: u16) -> bool {
    matches!(kind, 22 | 23 | 24 | 503 | 521 | 522 | 541 | 554 | 555 | 556 | 557 | 574 | 575 | 576 | 577 | 583 | 584 | 612)
}

pub fn is_primary_boss_kind(kind: u16) -> bool {
    matches!(kind, 24 | 503 | 521 | 522 | 541 | 554 | 556 | 557 | 574 | 576 | 583 | 584 | 612)
}

pub fn boss_name(kind: u16) -> Option<&'static str> {
    match kind {
        556 => Some("Yuga"),
        612 => Some("Margomill"),
        521 | 522 => Some("Moldorm"),
        583 => Some("Gemesaur King"),
        574 | 575 | 576 | 577 => Some("Arrghus"),
        541 => Some("Knucklemaster"),
        22 | 23 | 24 => Some("Stalblind"),
        503 => Some("Dharkstare"),
        554 | 555 => Some("Zaganaga"),
        584 => Some("Grinexx"),
        557 => Some("Yuga-Ganon"),
        _ => None,
    }
}

fn read_counters(memory: &mut Memory, block: u32) -> EnemyCounters {
    let word = |m: &mut Memory, i: u32| read_u32(m, block + ENM_COUNTERS + i * 4).unwrap_or(0);
    EnemyCounters {
        poses_applied: word(memory, 0),
        anims_applied: word(memory, 1),
        hits_captured: word(memory, 2),
        hits_native: word(memory, 3),
        hits_fallback: word(memory, 4),
        kills_silent: word(memory, 5),
        nearest_picks: word(memory, 6),
        unculls: word(memory, 7),
        die_suppressed: word(memory, 8),
        failed: word(memory, 9),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum EnemyKey {
    Static { kind: u16, placement: i16, spawn: [i32; 3] },
    Dynamic { kind: u16, origin: (u32, u32) },
    Spawned { kind: u16, ordinal: u16 },
}

impl EnemyKey {
    pub fn sane(&self) -> bool {
        match *self {
            Self::Static { kind, placement, .. } => (1..1200).contains(&kind) && placement >= 0,
            Self::Dynamic { kind, origin } => (1..1200).contains(&kind) && origin.1 != 0,
            Self::Spawned { kind, ordinal } => (1..1200).contains(&kind) && ordinal < 64,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EnemyPose {
    pub key: EnemyKey,
    pub owner_epoch: u16,
    pub pos: [f32; 3],
    pub yaw: u32,
    pub anim: u16,
    pub flags: u8,
}

impl EnemyPose {
    pub fn sane(&self) -> bool {
        self.key.sane()
            && self.pos.iter().all(|v| v.is_finite() && v.abs() <= 1e6)
            && (self.anim < 512 || self.anim == NO_ANIM)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum EnemyEvent {
    Hit {
        key: EnemyKey,
        hit_id: u32,
        sender_tag: u32,
        damage: u16,
        base_hp: u16,
        profile: u8,
        hit_dir: [f32; 3],
        is_boss: bool,
    },
    Dead {
        key: EnemyKey,
        killer_tag: u32,
        base_hp: u16,
        is_boss: bool,
        silent: bool,
    },
    Snapshot {
        key: EnemyKey,
        base_hp: u16,
        hits: Vec<(u32, u32, u16)>,
        floor_damage: u16,
        dead: bool,
        is_boss: bool,
    },
}

impl EnemyEvent {
    pub fn sane(&self) -> bool {
        match self {
            Self::Hit { key, hit_id, sender_tag, damage, base_hp, profile, hit_dir, .. } => {
                key.sane()
                    && *hit_id != 0
                    && *sender_tag != 0
                    && (1..=MAX_HP_BOUND as u16).contains(damage)
                    && (1..=MAX_HP_BOUND as u16).contains(base_hp)
                    && *profile < 5
                    && hit_dir.iter().all(|v| v.is_finite() && v.abs() <= 16.0)
            }
            Self::Dead { key, base_hp, .. } => key.sane() && (1..=MAX_HP_BOUND as u16).contains(base_hp),
            Self::Snapshot { key, base_hp, hits, floor_damage, .. } => {
                key.sane()
                    && (1..=MAX_HP_BOUND as u16).contains(base_hp)
                    && *floor_damage <= *base_hp
                    && hits.len() <= MAX_SNAPSHOT_HITS
                    && hits.iter().all(|&(tag, hid, dmg)| {
                        tag != 0 && hid != 0 && (1..=MAX_HP_BOUND as u16).contains(&dmg)
                    })
            }
        }
    }
}

#[derive(Debug, Clone)]
struct LedgerEntry {
    base_hp: u16,
    hits: HashMap<(u32, u32), u16>,
    snapshot_floor_damage: u16,
    dead: bool,
    silent_death: bool,
    killer_tag: Option<u32>,
    is_boss: bool,
    last_hit_profile: u8,
    last_hit_dir: [f32; 3],
    reconcile_hint_from_hit: bool,
}

impl LedgerEntry {
    fn new(base_hp: u16, is_boss: bool) -> Self {
        Self {
            base_hp,
            hits: HashMap::new(),
            snapshot_floor_damage: 0,
            dead: false,
            silent_death: false,
            killer_tag: None,
            is_boss,
            last_hit_profile: 0,
            last_hit_dir: [0.0, 0.0, -1.0],
            reconcile_hint_from_hit: false,
        }
    }

    fn total_damage(&self) -> u16 {
        let sum: u32 = self.hits.values().map(|&d| d as u32).sum();
        (self.snapshot_floor_damage as u32).saturating_add(sum).min(self.base_hp as u32) as u16
    }

    fn effective_hp(&self) -> u16 {
        if self.dead {
            0
        } else {
            self.base_hp.saturating_sub(self.total_damage())
        }
    }

    fn record_hit(&mut self, sender_tag: u32, hit_id: u32, damage: u16, base_hp: u16, profile: u8, hit_dir: [f32; 3], is_boss: bool) -> bool {
        self.base_hp = self.base_hp.max(base_hp);
        self.is_boss |= is_boss;
        if self.hits.insert((sender_tag, hit_id), damage).is_some() {
            return false;
        }
        self.last_hit_profile = profile;
        self.last_hit_dir = hit_dir;
        self.reconcile_hint_from_hit = true;
        self.recompute_death();
        true
    }

    fn recompute_death(&mut self) {
        if self.dead {
            return;
        }
        let mut acc = self.snapshot_floor_damage as u32;
        if acc >= self.base_hp as u32 {
            self.dead = true;
            return;
        }
        let mut ordered: Vec<((u32, u32), u16)> = self.hits.iter().map(|(&k, &d)| (k, d)).collect();
        ordered.sort_by_key(|&(k, _)| k);
        for ((sender_tag, _), dmg) in ordered {
            acc = acc.saturating_add(dmg as u32);
            if acc >= self.base_hp as u32 {
                self.dead = true;
                self.killer_tag = Some(sender_tag);
                return;
            }
        }
    }

    fn record_dead(&mut self, killer_tag: u32, base_hp: u16, is_boss: bool, silent: bool) {
        self.base_hp = self.base_hp.max(base_hp);
        self.is_boss |= is_boss;
        self.snapshot_floor_damage = self.base_hp;
        if !self.dead {
            self.dead = true;
            self.silent_death = silent;
            if killer_tag != 0 {
                self.killer_tag = Some(killer_tag);
            }
        }
    }

    fn apply_snapshot(&mut self, base_hp: u16, hits: &[(u32, u32, u16)], floor_damage: u16, dead: bool, is_boss: bool) {
        self.base_hp = self.base_hp.max(base_hp);
        self.is_boss |= is_boss;
        for &(sender_tag, hit_id, dmg) in hits {
            self.hits.entry((sender_tag, hit_id)).or_insert(dmg);
        }
        self.snapshot_floor_damage = self.snapshot_floor_damage.max(floor_damage).min(self.base_hp);
        if dead && !self.dead {
            self.dead = true;
            self.silent_death = true;
        } else {
            self.recompute_death();
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct MotionSample {
    frame: u32,
    pos: [f32; 3],
    yaw: u32,
    anim: u16,
    flags: u8,
}

#[derive(Debug, Clone)]
struct EnemyTrack {
    owner_tag: u32,
    owner_epoch: u16,
    samples: VecDeque<MotionSample>,
    last_received_local: u32,
}

#[derive(Debug, Clone, Copy)]
struct ClockOffset {
    offset: f64,
    last_sender_frame: u32,
}

#[derive(Default, Debug)]
struct EnemyMotionBuffer {
    tracks: HashMap<((u8, u32), EnemyKey), EnemyTrack>,
    clocks: HashMap<u32, ClockOffset>,
}

impl EnemyMotionBuffer {
    fn clear(&mut self) {
        self.tracks.clear();
        self.clocks.clear();
    }

    fn prune(&mut self, local_frame: u32) {
        self.tracks.retain(|_, t| local_frame.saturating_sub(t.last_received_local) <= 180);
    }

    fn push(&mut self, room: (u8, u32), sender_tag: u32, sender_frame: u32, local_frame: u32, pose: &EnemyPose) {
        let raw_offset = local_frame as f64 - sender_frame as f64;
        let clock = self.clocks.entry(sender_tag).or_insert(ClockOffset {
            offset: raw_offset,
            last_sender_frame: sender_frame,
        });
        if sender_frame < clock.last_sender_frame
            || (sender_frame as f64 - clock.last_sender_frame as f64) > CLOCK_RESYNC_FRAMES
            || (raw_offset - clock.offset).abs() > CLOCK_RESYNC_FRAMES
        {
            clock.offset = raw_offset;
        } else if raw_offset < clock.offset {
            clock.offset = raw_offset;
        } else {
            clock.offset += (raw_offset - clock.offset) * CLOCK_DRIFT;
        }
        clock.last_sender_frame = sender_frame;

        let tkey = (room, pose.key);
        let reset = self.tracks.get(&tkey).is_some_and(|t| {
            t.owner_tag != sender_tag
                || (pose.owner_epoch > t.owner_epoch)
                || t.samples.back().is_some_and(|b| sender_frame < b.frame)
        });
        let track = self.tracks.entry(tkey).or_insert_with(|| EnemyTrack {
            owner_tag: sender_tag,
            owner_epoch: pose.owner_epoch,
            samples: VecDeque::with_capacity(10),
            last_received_local: local_frame,
        });
        if reset {
            track.owner_tag = sender_tag;
            track.owner_epoch = pose.owner_epoch;
            track.samples.clear();
        }
        track.last_received_local = local_frame;
        if track.samples.back().is_some_and(|b| b.frame == sender_frame) {
            track.samples.pop_back();
        }
        track.samples.push_back(MotionSample {
            frame: sender_frame,
            pos: pose.pos,
            yaw: pose.yaw,
            anim: local_animation(pose),
            flags: pose.flags,
        });
        while track.samples.len() > 10 {
            track.samples.pop_front();
        }
    }

    fn sample(&self, room: (u8, u32), key: &EnemyKey, local_frame: u32) -> Option<(u32, [f32; 3], u32, u16, u8, bool)> {
        let track = self.tracks.get(&(room, *key))?;
        let latest = track.samples.back()?;
        let offset = self.clocks.get(&track.owner_tag).map_or(0.0, |c| c.offset);
        let target = local_frame as f64 - offset - TARGET_DELAY_FRAMES;

        // A missing packet must not pin the local controller in a parry
        // or a charge until the ownership timeout.
        let latest_anim = if soldier_pose(latest.anim) && target > latest.frame as f64 + MAX_EXTRAPOLATE_FRAMES {
            NO_ANIM
        } else {
            latest.anim
        };
        if track.samples.len() < 2 {
            return Some((track.owner_tag, latest.pos, latest.yaw, latest_anim, latest.flags, true));
        }
        let first = track.samples.front()?;
        if target <= first.frame as f64 {
            return Some((track.owner_tag, first.pos, first.yaw, first.anim, first.flags, (first.flags & POSE_SNAP) != 0));
        }
        for i in 1..track.samples.len() {
            let a = &track.samples[i - 1];
            let b = &track.samples[i];
            if target <= b.frame as f64 {
                let d2 = dist_sq(&a.pos, &b.pos);
                if (b.flags & POSE_SNAP) != 0 || d2 > SNAP_DIST_SQ {
                    return Some((track.owner_tag, b.pos, b.yaw, b.anim, b.flags, true));
                }
                let span = (b.frame.saturating_sub(a.frame)).max(1) as f64;
                let t = ((target - a.frame as f64) / span).clamp(0.0, 1.0) as f32;
                let pos = [
                    a.pos[0] + (b.pos[0] - a.pos[0]) * t,
                    a.pos[1] + (b.pos[1] - a.pos[1]) * t,
                    a.pos[2] + (b.pos[2] - a.pos[2]) * t,
                ];
                let yaw = lerp_yaw(a.yaw, b.yaw, t);
                let chosen = if t < 0.5 { a } else { b };
                // Hold a discrete action until its own timestamp. Never blend
                // through unrelated clips or run a looping walk backwards.
                let anim = if soldier_pose(a.anim) && soldier_pose(b.anim) && t < 1.0 {
                    if a.anim >> 8 == b.anim >> 8 && b.anim >= a.anim {
                        a.anim + ((b.anim - a.anim) as f32 * t).round() as u16
                    } else {
                        a.anim
                    }
                } else {
                    chosen.anim
                };
                return Some((track.owner_tag, pos, yaw, anim, chosen.flags, false));
            }
        }
        let prev = &track.samples[track.samples.len() - 2];
        let late = target - latest.frame as f64;
        let span = latest.frame.saturating_sub(prev.frame) as f64;
        let d2 = dist_sq(&prev.pos, &latest.pos);
        if span <= 0.0 || span > 12.0 || d2 > SNAP_DIST_SQ || (latest.flags & POSE_SNAP) != 0 {
            return Some((track.owner_tag, latest.pos, latest.yaw, latest_anim, latest.flags, (latest.flags & POSE_SNAP) != 0));
        }
        let ext = late.clamp(0.0, MAX_EXTRAPOLATE_FRAMES);
        let scale = (ext / span) as f32;
        let pos = [
            latest.pos[0] + (latest.pos[0] - prev.pos[0]) * scale,
            latest.pos[1] + (latest.pos[1] - prev.pos[1]) * scale,
            latest.pos[2] + (latest.pos[2] - prev.pos[2]) * scale,
        ];
        let dyaw = latest.yaw.wrapping_sub(prev.yaw) as i32;
        let yaw = latest.yaw.wrapping_add((dyaw as f32 * scale) as i32 as u32);
        Some((track.owner_tag, pos, yaw, latest_anim, latest.flags, false))
    }

    fn latest_info(&self, room: (u8, u32), key: &EnemyKey, local_frame: u32) -> Option<(u32, u32, u8)> {
        let track = self.tracks.get(&(room, *key))?;
        let latest = track.samples.back()?;
        Some((track.owner_tag, local_frame.saturating_sub(track.last_received_local), latest.flags))
    }
}

#[derive(Debug, Clone, Copy)]
pub struct RoomPeer {
    pub sender_tag: u32,
    pub pos: [f32; 3],
    pub guard_yaw: Option<u32>,
    pub alive: bool,
    pub merged: bool,
}

// Prefer native collision handling just before contact. Yaw zero faces +Z.
// Keep a small height tolerance for slopes without reaching across floors.
fn covers_with_shield(player: [f32; 3], yaw: u32, enemy: [f32; 3]) -> bool {
    let dx = enemy[0] - player[0];
    let dz = enemy[2] - player[2];
    let horizontal = dx * dx + dz * dz;
    if horizontal > 2.6 * 2.6 || (enemy[1] - player[1]).abs() > 1.35 {
        return false;
    }
    let (sin, cos) = crate::albw_native::yaw_bin_to_degrees(yaw).to_radians().sin_cos();
    dx * sin + dz * cos > 0.5 * horizontal.sqrt()
}

#[derive(Debug, Clone, Copy)]
struct ScannedActor {
    actor: u32,
    handle: u32,
    vtable: u32,
    kind: u16,
    placement: i16,
    init_pos: [f32; 3],
    pos: [f32; 3],
    yaw: u32,
    active: bool,
    is_boss: bool,
    calc_radius: f32,
    hp: i16,
    max_hp: i16,
    anim: u16,
}

#[derive(Debug, Clone, Copy)]
struct OwnerState {
    owner_tag: u32,
    epoch: u16,
    challenger_tag: Option<u32>,
    challenger_frames: u32,
    missing_pose_frames: u32,
}

#[derive(Debug, Clone, Copy)]
struct PendingCmd {
    slot: u32,
    seq: u32,
}

#[derive(Default)]
pub struct Enemies {
    block: u32,
    room: Option<(u8, u32)>,
    beats: u32,
    local_frame: u32,
    cap_seq: u32,
    next_hit_id: u32,
    sync_seq: u32,
    sync_flip: bool,
    cmd_cursor: u32,
    next_cmd_seq: u32,
    ledger: HashMap<EnemyKey, LedgerEntry>,
    owners: HashMap<EnemyKey, OwnerState>,
    silent_peers: HashSet<(EnemyKey, u32)>,
    motion: EnemyMotionBuffer,
    last_hps: HashMap<u32, i16>,
    dead_frames: HashMap<u32, u32>,
    spawned_ordinals: HashMap<u32, u16>,
    next_ordinal: HashMap<u16, u16>,
    pending_cmds: HashMap<EnemyKey, PendingCmd>,
    prev_target_pos: HashMap<EnemyKey, ([f32; 3], u32)>,
    prev_owned: HashMap<EnemyKey, (u32, u16, bool)>,
    last_sent: HashMap<EnemyKey, (u32, [f32; 3], u32, u16, u8)>,
    outgoing: Vec<EnemyPose>,
    active_boss: Option<u16>,
    pub counters: EnemyCounters,
    pub trace: bool,
}

impl Enemies {
    pub fn attach(&mut self, memory: &mut Memory, block: u32, reset: bool) {
        if reset || block != self.block {
            self.block = block;
            let _ = write_u32(memory, block + 0x0008, ENEMY_VERSION_VAL);
            let _ = write_u32(memory, block + ENM_ENABLED, u32::from(enabled()));
            self.cap_seq = read_u32(memory, block + ENM_CAP_HEAD).unwrap_or(0);
            self.pending_cmds.clear();
            self.cmd_cursor = 0;
            for i in 0..ENM_CMD_CAP {
                let _ = write_u32(memory, block + ENM_CMD_BASE + i * ENM_CMD_SIZE + ECMD_STATE, ENM_CMD_FREE);
            }
        }
    }

    pub fn sync_room(&mut self, snap: &AlbwSnapshot) {
        if !snap.in_game {
            self.leave_room();
            return;
        }
        let here = (snap.course, snap.stage);
        if here != (0, 0) && self.room != Some(here) {
            self.leave_room();
            self.room = Some(here);
        }
    }

    pub fn attached(&self) -> bool {
        self.block != 0
    }

    pub fn stop(&mut self, memory: &mut Memory) {
        if self.block != 0 {
            let _ = write_u32(memory, self.block + ENM_ENABLED, 0);
        }
        self.forget();
    }

    pub fn forget(&mut self) {
        self.block = 0;
        self.leave_room();
        self.motion.clear();
    }

    fn leave_room(&mut self) {
        self.room = None;
        self.ledger.clear();
        self.owners.clear();
        self.silent_peers.clear();
        self.last_hps.clear();
        self.dead_frames.clear();
        self.spawned_ordinals.clear();
        self.next_ordinal.clear();
        self.pending_cmds.clear();
        self.prev_target_pos.clear();
        self.prev_owned.clear();
        self.last_sent.clear();
        self.outgoing.clear();
        self.active_boss = None;
    }

    pub fn active_boss(&self) -> Option<u16> {
        self.active_boss
    }

    pub fn outgoing_poses(&self) -> &[EnemyPose] {
        &self.outgoing
    }

    pub fn receive_poses(&mut self, sender_tag: u32, sender_frame: u32, course: u8, stage: u32, poses: &[EnemyPose]) {
        if sender_tag == 0 || (course == 0 && stage == 0) {
            return;
        }
        let room = (course, stage);
        let in_room = self.room == Some(room);
        for pose in poses {
            if !pose.sane() {
                continue;
            }
            if in_room && (pose.flags & (POSE_ACTIVE | POSE_BOSS | POSE_DYING)) != 0 {
                self.silent_peers.remove(&(pose.key, sender_tag));
                if let Some(st) = self.owners.get_mut(&pose.key) {
                    if pose.owner_epoch > st.epoch
                        || (pose.owner_epoch == st.epoch && sender_tag < st.owner_tag)
                    {
                        st.owner_tag = sender_tag;
                        st.epoch = pose.owner_epoch.max(1);
                        st.challenger_tag = None;
                        st.challenger_frames = 0;
                        st.missing_pose_frames = 0;
                    }
                } else {
                    self.owners.insert(
                        pose.key,
                        OwnerState {
                            owner_tag: sender_tag,
                            epoch: pose.owner_epoch.max(1),
                            challenger_tag: None,
                            challenger_frames: 0,
                            missing_pose_frames: 0,
                        },
                    );
                }
            }
            self.motion.push(room, sender_tag, sender_frame, self.local_frame, pose);
        }
    }

    pub fn apply_event(&mut self, event: &EnemyEvent, course: u8, stage: u32) {
        if self.room != Some((course, stage)) || !event.sane() {
            return;
        }
        match event {
            EnemyEvent::Hit { key, hit_id, sender_tag, damage, base_hp, profile, hit_dir, is_boss } => {
                let entry = self.ledger.entry(*key).or_insert_with(|| LedgerEntry::new(*base_hp, *is_boss));
                let _ = entry.record_hit(*sender_tag, *hit_id, *damage, *base_hp, *profile, *hit_dir, *is_boss);
            }
            EnemyEvent::Dead { key, killer_tag, base_hp, is_boss, silent } => {
                let entry = self.ledger.entry(*key).or_insert_with(|| LedgerEntry::new(*base_hp, *is_boss));
                entry.record_dead(*killer_tag, *base_hp, *is_boss, *silent);
            }
            EnemyEvent::Snapshot { key, base_hp, hits, floor_damage, dead, is_boss } => {
                let entry = self.ledger.entry(*key).or_insert_with(|| LedgerEntry::new(*base_hp, *is_boss));
                entry.apply_snapshot(*base_hp, hits, *floor_damage, *dead, *is_boss);
            }
        }
    }

    pub fn snapshot(&self) -> Vec<EnemyEvent> {
        let mut out = Vec::new();
        let mut entries: Vec<_> = self.ledger.iter().collect();
        entries.sort_by_key(|(&k, _)| k);
        for (&key, entry) in entries {
            let total_damage = entry.total_damage();
            if entry.dead {
                out.push(EnemyEvent::Dead {
                    key,
                    killer_tag: entry.killer_tag.unwrap_or(0),
                    base_hp: entry.base_hp,
                    is_boss: entry.is_boss,
                    silent: true,
                });
            } else if total_damage > 0 {
                let mut ordered: Vec<(u32, u32, u16)> = entry
                    .hits
                    .iter()
                    .map(|(&(tag, hid), &dmg)| (tag, hid, dmg))
                    .collect();
                ordered.sort_by_key(|&(tag, hid, _)| (tag, hid));
                let mut floor_damage = entry.snapshot_floor_damage as u32;
                if ordered.len() > MAX_SNAPSHOT_HITS {
                    let drop_n = ordered.len() - MAX_SNAPSHOT_HITS;
                    for &(_, _, dmg) in &ordered[..drop_n] {
                        floor_damage = floor_damage.saturating_add(dmg as u32);
                    }
                    ordered.drain(..drop_n);
                }
                out.push(EnemyEvent::Snapshot {
                    key,
                    base_hp: entry.base_hp,
                    hits: ordered,
                    floor_damage: floor_damage.min(entry.base_hp as u32) as u16,
                    dead: false,
                    is_boss: entry.is_boss,
                });
            }
        }
        out
    }

    #[allow(clippy::too_many_arguments)]
    pub fn frame(
        &mut self,
        memory: &mut Memory,
        snap: &AlbwSnapshot,
        local_tag: u32,
        standing: bool,
        local_merged: bool,
        peers: &[RoomPeer],
        world: Option<&World>,
    ) -> Vec<EnemyEvent> {
        self.local_frame = self.local_frame.wrapping_add(1);
        self.motion.prune(self.local_frame);
        self.outgoing.clear();
        let mut events = Vec::new();
        if self.block == 0 || !enabled() || !snap.in_game {
            if self.block != 0 {
                let _ = write_u32(memory, self.block + ENM_ENABLED, 0);
            }
            if !snap.in_game {
                self.leave_room();
            }
            return events;
        }
        let here = (snap.course, snap.stage);
        if here != (0, 0) && self.room != Some(here) {
            self.leave_room();
            self.room = Some(here);
        }
        if snap.scene_pending {
            let _ = write_u32(memory, self.block + ENM_ENABLED, 1);
            let _ = write_u32(memory, self.block + ENM_COURSE, snap.course as u32);
            let _ = write_u32(memory, self.block + ENM_STAGE, snap.stage);
            let scanned = self.scan_actors(memory, world);
            let mut publish_rows = Vec::with_capacity(scanned.len());
            for (key, actor) in scanned {
                if let Some((_ow, pos, yaw, anim, sflags, _snap_move)) = self.motion.sample(here, &key, self.local_frame) {
                    if (sflags & POSE_ACTIVE) == 0 && !actor.is_boss {
                        continue;
                    }
                    let mut flags = ENM_FLAG_SNAP | ENM_FLAG_REMOTE_ACTIVE | if actor.is_boss { ENM_FLAG_BOSS } else { 0 };
                    if anim < 512 || soldier_pose(anim) {
                        flags |= ENM_FLAG_HAS_ANIM;
                    }
                    self.prev_target_pos.insert(key, (pos, yaw));
                    publish_rows.push((actor, ENM_MODE_FOLLOW, flags, anim, pos, pos, yaw, yaw, actor.hp));
                }
            }
            if publish_rows.len() > ENM_SYNC_CAP as usize {
                let local_pos = snap.position_finite().then_some([snap.pos_x, snap.pos_y, snap.pos_z]);
                publish_rows.sort_by(|a, b| {
                    b.0.is_boss
                        .cmp(&a.0.is_boss)
                        .then_with(|| b.0.active.cmp(&a.0.active))
                        .then_with(|| {
                            let da = local_pos.map_or(0.0, |lp| dist_sq(&lp, &a.0.pos));
                            let db = local_pos.map_or(0.0, |lp| dist_sq(&lp, &b.0.pos));
                            da.total_cmp(&db)
                        })
                });
            }
            self.publish_sync(memory, snap.hook_beats, snap.course, snap.stage, &publish_rows);
            return events;
        }

        let _ = write_u32(memory, self.block + ENM_ENABLED, 1);
        let _ = write_u32(memory, self.block + ENM_COURSE, snap.course as u32);
        let _ = write_u32(memory, self.block + ENM_STAGE, snap.stage);
        let local_alive = standing && !local_merged && snap.health > 0;
        let _ = write_u32(memory, self.block + ENM_LOCAL_ALIVE, u32::from(local_alive));
        let local_pos = [snap.pos_x, snap.pos_y, snap.pos_z];
        let local_pos_ok = snap.position_finite();
        let _ = write_u32(memory, self.block + ENM_LOCAL_POS_VALID, u32::from(local_pos_ok));
        if local_pos_ok {
            for (i, &v) in local_pos.iter().enumerate() {
                let _ = write_f32(memory, self.block + ENM_LOCAL_POS + i as u32 * 4, v);
            }
        }
        self.write_peer_targets(memory, peers);

        let prev_beats = self.beats;
        if snap.hook_beats < self.beats {
            self.cap_seq = read_u32(memory, self.block + ENM_CAP_HEAD).unwrap_or(0);
            self.pending_cmds.clear();
            self.prev_owned.clear();
        }
        self.beats = snap.hook_beats;

        let scanned = self.scan_actors(memory, world);
        self.poll_cmds(memory);

        let mut actor_by_key: HashMap<EnemyKey, ScannedActor> = HashMap::with_capacity(scanned.len());
        let mut key_by_handle: HashMap<u32, EnemyKey> = HashMap::with_capacity(scanned.len());
        for (key, actor) in &scanned {
            actor_by_key.insert(*key, *actor);
            key_by_handle.insert(actor.handle, *key);
        }

        if standing {
            self.capture_hits(memory, local_tag, &scanned, &key_by_handle, &mut events);
            self.capture_fallback_deltas(local_tag, &scanned, &mut events);
        } else {
            self.advance_cap_seq(memory);
            for (_, a) in &scanned {
                self.last_hps.insert(a.handle, a.hp.max(0));
            }
        }

        let mut publish_rows = Vec::with_capacity(actor_by_key.len());
        let mut send_candidates: Vec<(bool, bool, f32, EnemyPose)> = Vec::new();
        let mut next_owned: HashMap<EnemyKey, (u32, u16, bool)> = HashMap::new();
        let mut keys: Vec<EnemyKey> = actor_by_key.keys().copied().collect();
        keys.sort();
        let mut live_boss: Option<u16> = None;

        for key in keys {
            let actor = actor_by_key[&key];
            if !actor.active {
                self.silent_peers.retain(|(k, _)| *k != key);
            }
            let (base_hp, is_boss, dead, silent_death, killer_tag, effective_hp) = {
                let entry = self
                    .ledger
                    .entry(key)
                    .or_insert_with(|| LedgerEntry::new(actor.max_hp.max(1) as u16, actor.is_boss));
                entry.base_hp = entry.base_hp.max(actor.max_hp.max(1) as u16);
                entry.is_boss |= actor.is_boss;
                (
                    entry.base_hp,
                    entry.is_boss,
                    entry.dead,
                    entry.silent_death,
                    entry.killer_tag,
                    entry.effective_hp() as i16,
                )
            };
            if !dead && actor.hp > 0 && is_boss_kind(actor.kind) {
                match live_boss {
                    None => live_boss = Some(actor.kind),
                    Some(prev) if !is_primary_boss_kind(prev) && is_primary_boss_kind(actor.kind) => {
                        live_boss = Some(actor.kind);
                    }
                    _ => {}
                }
            }

            let stuck_dead = if dead && !actor.is_boss && actor.hp <= 0 {
                let f = self.dead_frames.entry(actor.handle).or_insert(0);
                *f = f.saturating_add(1);
                !actor.active || *f >= 90
            } else {
                self.dead_frames.remove(&actor.handle);
                false
            };
            let culled_dead = dead && !actor.is_boss && !actor.active;

            if (actor.hp > effective_hp || culled_dead || stuck_dead) && !self.pending_cmds.contains_key(&key) {
                self.queue_reconcile(memory, key, &actor, effective_hp, stuck_dead);
            }

            // The shield collision and its recoil only exist on the defending
            // machine. A follower would replace that recoil with a network pose.
            // EUR actions: raising the shield, guarding, and absorbing a block.
            let guard = (!dead && matches!(snap.action_state, 49 | 50 | 39)).then_some(snap.yaw_bin);
            let owner = self.update_owner(here, key, &actor, local_tag, (local_alive && local_pos_ok).then_some(local_pos), guard, peers);
            let mut mode = if dead {
                if !actor.is_boss && (silent_death || !actor.active || stuck_dead) {
                    ENM_MODE_KILL_SILENT
                } else if owner != local_tag && actor.hp <= 0 {
                    ENM_MODE_DYING_FOLLOW
                } else {
                    ENM_MODE_OWNER
                }
            } else if owner == local_tag {
                ENM_MODE_OWNER
            } else {
                ENM_MODE_FOLLOW
            };

            let mut flags = if actor.is_boss { ENM_FLAG_BOSS } else { 0 };
            if (dead && killer_tag != Some(local_tag)) || (owner != local_tag && effective_hp <= 0) {
                flags |= ENM_FLAG_SUPPRESS_DROP;
            }

            let (start_pos, target_pos, target_yaw, target_anim) = if matches!(mode, ENM_MODE_FOLLOW | ENM_MODE_DYING_FOLLOW) {
                let live_latest = self.motion.latest_info(here, &key, self.local_frame).filter(|&(ow, age, _)| ow == owner && age <= OWNER_STALE_FRAMES);
                let sampled = live_latest.and_then(|_| self.motion.sample(here, &key, self.local_frame)).filter(|&(ow, _, _, _, sflags, _)| {
                    ow == owner && (mode == ENM_MODE_DYING_FOLLOW || actor.is_boss || (sflags & POSE_ACTIVE) != 0 || !actor.active)
                });
                if let Some((_ow, pos, yaw, anim, sflags, snap_move)) = sampled {
                    if (sflags & POSE_ACTIVE) != 0 || actor.is_boss || mode == ENM_MODE_DYING_FOLLOW {
                        flags |= ENM_FLAG_REMOTE_ACTIVE;
                    }
                    let cur_pos = actor.pos;
                    let prev_tp = self.prev_target_pos.insert(key, (pos, yaw));
                    let start = prev_tp.map_or(cur_pos, |(p, _)| p);
                    let need_snap = snap_move || dist_sq(&cur_pos, &pos) > SNAP_DIST_SQ || (sflags & POSE_SNAP) != 0;
                    if need_snap {
                        flags |= ENM_FLAG_SNAP;
                    }
                    if anim < 512 || soldier_pose(anim) {
                        flags |= ENM_FLAG_HAS_ANIM;
                    }
                    (start, pos, yaw, anim)
                } else {
                    if mode == ENM_MODE_FOLLOW {
                        mode = ENM_MODE_OWNER;
                    }
                    self.prev_target_pos.remove(&key);
                    (actor.pos, actor.pos, actor.yaw, actor.anim)
                }
            } else {
                self.prev_target_pos.remove(&key);
                (actor.pos, actor.pos, actor.yaw, actor.anim)
            };

            publish_rows.push((actor, mode, flags, target_anim, start_pos, target_pos, actor.yaw, target_yaw, effective_hp));

            if owner == local_tag {
                if !dead && actor.hp > 0 {
                    next_owned.insert(key, (actor.handle, base_hp, is_boss));
                }
                let mut pflags = 0u8;
                if actor.hp <= 0 {
                    pflags |= POSE_DYING;
                }
                if actor.active {
                    pflags |= POSE_ACTIVE;
                }
                if actor.is_boss {
                    pflags |= POSE_BOSS;
                }
                if self.should_send_pose(&key, actor.init_pos, actor.pos, actor.yaw, actor.anim, pflags) {
                    let epoch = self.owners.get(&key).map_or(1, |s| s.epoch);
                    let snap_flag = self.last_sent.get(&key).is_some_and(|(_, lp, ..)| dist_sq(lp, &actor.pos) > SNAP_DIST_SQ);
                    if snap_flag {
                        pflags |= POSE_SNAP;
                    }
                    self.last_sent.insert(key, (self.local_frame, actor.pos, actor.yaw, actor.anim, pflags));
                    let d2 = if local_pos_ok { dist_sq(&local_pos, &actor.pos) } else { 0.0 };
                    let (anim, flags) = wire_animation(actor.anim, pflags);
                    send_candidates.push((
                        actor.is_boss,
                        actor.active,
                        d2,
                        EnemyPose {
                            key,
                            owner_epoch: epoch,
                            pos: actor.pos,
                            yaw: actor.yaw,
                            anim,
                            flags,
                        },
                    ));
                }
            }
        }

        if standing && prev_beats < snap.hook_beats {
            let mut vanished: Vec<_> = self
                .prev_owned
                .iter()
                .filter(|(k, _)| !actor_by_key.contains_key(k))
                .map(|(&k, &v)| (k, v))
                .collect();
            vanished.sort_by_key(|(k, _)| *k);
            for (key, (_handle, base_hp, is_boss)) in vanished {
                let entry = self.ledger.entry(key).or_insert_with(|| LedgerEntry::new(base_hp, is_boss));
                if !entry.dead {
                    entry.record_dead(local_tag, base_hp, is_boss, false);
                    events.push(EnemyEvent::Dead {
                        key,
                        killer_tag: local_tag,
                        base_hp: entry.base_hp,
                        is_boss: entry.is_boss,
                        silent: false,
                    });
                }
            }
        }
        self.prev_owned = next_owned;

        send_candidates.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| b.1.cmp(&a.1)).then_with(|| a.2.total_cmp(&b.2)));
        self.outgoing = send_candidates.into_iter().take(MAX_ENEMY_POSES).map(|(_, _, _, p)| p).collect();

        if publish_rows.len() > ENM_SYNC_CAP as usize {
            publish_rows.sort_by(|a, b| {
                b.0.is_boss
                    .cmp(&a.0.is_boss)
                    .then_with(|| b.0.active.cmp(&a.0.active))
                    .then_with(|| {
                        let da = local_pos_ok.then(|| dist_sq(&local_pos, &a.0.pos)).unwrap_or(0.0);
                        let db = local_pos_ok.then(|| dist_sq(&local_pos, &b.0.pos)).unwrap_or(0.0);
                        da.total_cmp(&db)
                    })
            });
        }
        self.active_boss = live_boss;
        self.publish_sync(memory, snap.hook_beats, snap.course, snap.stage, &publish_rows);
        self.counters = read_counters(memory, self.block);
        events
    }

    pub fn probe(&mut self, memory: &mut Memory, world: Option<&World>, local_tag: u32, local_pos: Option<[f32; 3]>) -> EnemyProbe {
        let mut sync_state: HashMap<u32, (u32, u32)> = HashMap::new();
        if self.block != 0 {
            if let Some(buf_off) = read_u32(memory, self.block + ENM_ACTIVE_SYNC_BUF).filter(|&b| b == ENM_SYNC_A || b == ENM_SYNC_B) {
                let hdr = self.block + buf_off;
                let seq = read_u32(memory, hdr + SB_SEQ).unwrap_or(0);
                let count = read_u32(memory, hdr + SB_COUNT).unwrap_or(0);
                if seq != 0 && (seq & 1) == 0 && count <= ENM_SYNC_CAP {
                    for i in 0..count {
                        let e = hdr + ENM_SYNC_HDR + i * ENM_SYNC_SIZE;
                        if let (Some(actor), Some(mode), Some(flags)) =
                            (read_u32(memory, e + SE_ACTOR), read_u32(memory, e + SE_MODE), read_u32(memory, e + SE_FLAGS))
                        {
                            sync_state.insert(actor, (mode, flags));
                        }
                    }
                }
            }
            self.counters = read_counters(memory, self.block);
        }
        let scanned = self.scan_actors(memory, world);
        let mut actors: Vec<EnemyActorProbe> = scanned
            .into_iter()
            .map(|(key, a)| {
                let key_str = match key {
                    EnemyKey::Static { kind, placement, .. } => format!("S:{kind}:{placement}"),
                    EnemyKey::Dynamic { kind, origin } => format!("D:{kind}:{}:{}", origin.0, origin.1),
                    EnemyKey::Spawned { kind, ordinal } => format!("N:{kind}:{ordinal}"),
                };
                let owner_tag = self.owners.get(&key).map(|o| o.owner_tag);
                let (mode, flags) = sync_state.get(&a.actor).copied().map_or((None, None), |(m, f)| (Some(m), Some(f)));
                EnemyActorProbe {
                    key: key_str,
                    kind: a.kind,
                    placement: a.placement,
                    pos: a.pos,
                    init_pos: a.init_pos,
                    yaw: a.yaw,
                    hp: a.hp,
                    max_hp: a.max_hp,
                    active: a.active,
                    is_boss: a.is_boss,
                    calc_radius: a.calc_radius,
                    anim: if soldier_pose(a.anim) { (a.anim >> 8) & 15 } else { a.anim },
                    owner_tag,
                    is_owner: owner_tag == Some(local_tag),
                    mode,
                    flags,
                    dist_to_link: local_pos.map(|lp| dist_sq(&lp, &a.pos).sqrt()),
                }
            })
            .collect();
        actors.sort_by(|a, b| a.key.cmp(&b.key));
        EnemyProbe {
            attached: self.block != 0,
            enabled: enabled(),
            room: self.room,
            local_tag,
            counters: self.counters,
            ledger_count: self.ledger.len(),
            silent_peers_count: self.silent_peers.len(),
            active_boss: self.active_boss,
            actors,
        }
    }

    fn write_peer_targets(&self, memory: &mut Memory, peers: &[RoomPeer]) {
        let mut count = 0u32;
        for peer in peers {
            if count >= ENM_PEERS_CAP {
                break;
            }
            if !peer.alive || peer.merged || !peer.pos.iter().all(|v| v.is_finite() && v.abs() <= 1e6) {
                continue;
            }
            let slot = self.block + ENM_PEERS_BASE + count * ENM_PEER_SIZE;
            let _ = write_u32(memory, slot + PEER_VALID, 1)
                && write_f32(memory, slot + PEER_POS, peer.pos[0])
                && write_f32(memory, slot + PEER_POS + 4, peer.pos[1])
                && write_f32(memory, slot + PEER_POS + 8, peer.pos[2])
                && write_u32(memory, slot + PEER_TAG, peer.sender_tag);
            count += 1;
        }
        let _ = write_u32(memory, self.block + ENM_PEER_COUNT, count);
    }

    fn scan_actors(&mut self, memory: &mut Memory, world: Option<&World>) -> Vec<(EnemyKey, ScannedActor)> {
        let Some(mgr) = read_u32(memory, PTR_WORLD_MGR).filter(|&p| is_heap_ptr(p)) else {
            return Vec::new();
        };
        let (Some(table), Some(end)) = (read_u32(memory, mgr + OFF_ACTOR_TABLE), read_u32(memory, mgr + OFF_ACTOR_TABLE + 8)) else {
            return Vec::new();
        };
        if !is_heap_ptr(table) || end < table || end - table > 4096 * 4 {
            return Vec::new();
        }

        let mut static_raw = Vec::new();
        let mut dynamic_raw = Vec::new();
        let mut spawned_raw = Vec::new();
        let mut alive_handles = Vec::new();

        for slot in 0..(end - table) / 4 {
            let Some(actor) = read_u32(memory, table + slot * 4).filter(|&a| is_heap_ptr(a)) else {
                continue;
            };
            let vtable = read_u32(memory, actor).unwrap_or(0);
            if !(0x006B_0000..0x0070_5000).contains(&vtable) || vtable % 4 != 0 || vtable == ENM_VTABLE_EXCL_0 || vtable == ENM_VTABLE_EXCL_1 {
                continue;
            }
            if read_u32(memory, vtable + 0x04) != Some(0) || read_u32(memory, vtable + 0x10) != Some(0) {
                continue;
            }
            if read_u32(memory, vtable + 0x4C) != Some(ENM_VTABLE_SIG_4C) && read_u32(memory, vtable + 0x6C) != Some(ENM_VTABLE_SIG_6C) {
                continue;
            }
            if read_u8(memory, actor + OFF_ACTOR_HIDING) != Some(0) {
                continue;
            }
            let Some(handle) = read_u32(memory, actor + OFF_ACTOR_HANDLE).filter(|&h| h != 0 && h >> 22 == slot) else {
                continue;
            };
            let Some(profile) = read_u32(memory, actor + OFF_ACTOR_PROFILE).filter(|&p| is_heap_ptr(p) || ((0x0010_0000..0x007B_0000).contains(&p) && p % 4 == 0)) else {
                continue;
            };
            let Some(kind_u32) = read_u32(memory, profile + 8).filter(|&k| (1..1200).contains(&k)) else {
                continue;
            };
            let kind = kind_u32 as u16;
            let Some(placement_u16) = read_u16(memory, actor + OFF_ACTOR_PLACEMENT) else {
                continue;
            };
            let placement = placement_u16 as i16;
            let (Some(ix), Some(iy), Some(iz)) = (read_f32(memory, actor + 8), read_f32(memory, actor + 12), read_f32(memory, actor + 16)) else {
                continue;
            };
            let init_pos = [ix, iy, iz];
            if !init_pos.iter().all(|v| v.is_finite() && v.abs() <= 1e6) {
                continue;
            }
            let (Some(px), Some(py), Some(pz)) = (read_f32(memory, actor + OFF_ACTOR_POS_X), read_f32(memory, actor + OFF_ACTOR_POS_X + 4), read_f32(memory, actor + OFF_ACTOR_POS_X + 8)) else {
                continue;
            };
            let pos = [px, py, pz];
            if !pos.iter().all(|v| v.is_finite() && v.abs() <= 1e6) {
                continue;
            }
            let Some(yaw) = read_u32(memory, actor + OFF_ACTOR_YAW) else {
                continue;
            };
            let Some(hp_u16) = read_u16(memory, actor + OFF_ENEMY_HP) else {
                continue;
            };
            let Some(max_hp_u16) = read_u16(memory, actor + OFF_ENEMY_MAX_HP) else {
                continue;
            };
            let hp = hp_u16 as i16;
            let max_hp = max_hp_u16 as i16;
            if !(1..=MAX_HP_BOUND).contains(&max_hp) || !(-64..=max_hp).contains(&hp) {
                continue;
            }
            let active = read_u8(memory, actor + OFF_ACTOR_CULLED) == Some(0);
            let calc_radius = read_f32(memory, actor + OFF_ACTOR_CALC_RADIUS).unwrap_or(0.0);
            let is_boss = (calc_radius.is_finite() && calc_radius < 0.0) || is_boss_kind(kind);
            let anim = read_enemy_anim(memory, actor, kind, active && hp > 0);

            let info = ScannedActor {
                actor,
                handle,
                vtable,
                kind,
                placement,
                init_pos,
                pos,
                yaw,
                active,
                is_boss,
                calc_radius,
                hp,
                max_hp,
                anim,
            };
            alive_handles.push(handle);

            if placement >= 0 {
                let key = EnemyKey::Static {
                    kind,
                    placement,
                    spawn: [pos_key(ix), pos_key(iy), pos_key(iz)],
                };
                static_raw.push((key, info));
            } else if SHARED_ENEMY_DROPS.contains(&kind) {
                if let Some(origin) = world.and_then(|w| w.drop_origin(handle)) {
                    dynamic_raw.push((EnemyKey::Dynamic { kind, origin }, info));
                }
            } else {
                spawned_raw.push((slot, info));
            }
        }

        self.spawned_ordinals.retain(|h, _| alive_handles.contains(h));
        self.last_hps.retain(|h, _| alive_handles.contains(h));
        self.dead_frames.retain(|h, _| alive_handles.contains(h));

        spawned_raw.sort_by_key(|&(slot, a)| (a.kind, slot, a.handle));
        let mut out = Vec::new();
        let mut static_counts: HashMap<EnemyKey, usize> = HashMap::new();
        for (k, _) in &static_raw {
            *static_counts.entry(*k).or_default() += 1;
        }
        for (k, a) in static_raw {
            if static_counts[&k] == 1 {
                out.push((k, a));
            }
        }
        out.extend(dynamic_raw);
        for (_, a) in spawned_raw {
            let ordinal = *self.spawned_ordinals.entry(a.handle).or_insert_with(|| {
                let nxt = self.next_ordinal.entry(a.kind).or_insert(0);
                let cur = *nxt;
                *nxt = nxt.saturating_add(1);
                cur
            });
            if ordinal < 64 {
                out.push((EnemyKey::Spawned { kind: a.kind, ordinal }, a));
            }
        }
        out
    }

    fn advance_cap_seq(&mut self, memory: &mut Memory) {
        let head = read_u32(memory, self.block + ENM_CAP_HEAD).unwrap_or(0);
        self.cap_seq = head;
    }

    fn capture_hits(
        &mut self,
        memory: &mut Memory,
        local_tag: u32,
        scanned: &[(EnemyKey, ScannedActor)],
        key_by_handle: &HashMap<u32, EnemyKey>,
        events: &mut Vec<EnemyEvent>,
    ) {
        let head = read_u32(memory, self.block + ENM_CAP_HEAD).unwrap_or(0);
        if head < self.cap_seq || head.wrapping_sub(self.cap_seq) > ENM_CAP_CAP * 4 {
            self.cap_seq = head;
            return;
        }
        let by_handle: HashMap<u32, &ScannedActor> = scanned.iter().map(|(_, a)| (a.handle, a)).collect();

        while self.cap_seq != head {
            self.cap_seq = self.cap_seq.wrapping_add(1).max(1);
            let seq = self.cap_seq;
            let entry_va = self.block + ENM_CAP_BASE + (seq % ENM_CAP_CAP) * ENM_CAP_SIZE;
            if read_u32(memory, entry_va + ECAP_SEQ) != Some(seq) {
                continue;
            }
            let handle = read_u32(memory, entry_va + ECAP_HANDLE).unwrap_or(0);
            let Some(&key) = key_by_handle.get(&handle) else {
                continue;
            };
            let Some(&actor) = by_handle.get(&handle) else {
                continue;
            };
            if read_u32(memory, entry_va + ECAP_VTABLE) != Some(actor.vtable)
                || read_u32(memory, entry_va + ECAP_KIND) != Some(actor.kind as u32)
                || read_u32(memory, entry_va + ECAP_PLACEMENT).map(|v| v as i32) != Some(actor.placement as i32)
            {
                continue;
            }
            let hp_before = read_u32(memory, entry_va + ECAP_HP_BEFORE).unwrap_or(0) as i32;
            let hp_after = read_u32(memory, entry_va + ECAP_HP_AFTER).unwrap_or(0) as i32;
            let max_hp = read_u32(memory, entry_va + ECAP_MAX_HP).unwrap_or(0) as i32;
            if hp_before <= hp_after || max_hp <= 0 || max_hp > MAX_HP_BOUND as i32 {
                continue;
            }
            let dmg = (hp_before - hp_after.max(0)).clamp(1, MAX_HP_BOUND as i32) as u16;
            let profile = (read_u32(memory, entry_va + ECAP_PROFILE).unwrap_or(0) as u8).min(4);
            let dir = [
                read_f32(memory, entry_va + ECAP_HIT_DIR).unwrap_or(0.0),
                read_f32(memory, entry_va + ECAP_HIT_DIR + 4).unwrap_or(0.0),
                read_f32(memory, entry_va + ECAP_HIT_DIR + 8).unwrap_or(-1.0),
            ];
            let hit_dir = if dir.iter().all(|v| v.is_finite() && v.abs() <= 16.0) { dir } else { [0.0, 0.0, -1.0] };
            let is_boss = actor.is_boss || (read_u32(memory, entry_va + ECAP_FLAGS).unwrap_or(0) & ENM_FLAG_BOSS) != 0;

            self.next_hit_id = self.next_hit_id.wrapping_add(1).max(1);
            let hit_id = self.next_hit_id;
            let ledger = self.ledger.entry(key).or_insert_with(|| LedgerEntry::new(max_hp as u16, is_boss));
            if ledger.record_hit(local_tag, hit_id, dmg, max_hp as u16, profile, hit_dir, is_boss) {
                let ev = EnemyEvent::Hit {
                    key,
                    hit_id,
                    sender_tag: local_tag,
                    damage: dmg,
                    base_hp: ledger.base_hp,
                    profile,
                    hit_dir,
                    is_boss: ledger.is_boss,
                };
                if self.trace {
                    log::info!("enemy: captured {ev:?}");
                }
                events.push(ev);
                if ledger.dead && ledger.killer_tag == Some(local_tag) {
                    events.push(EnemyEvent::Dead {
                        key,
                        killer_tag: local_tag,
                        base_hp: ledger.base_hp,
                        is_boss: ledger.is_boss,
                        silent: false,
                    });
                }
            }
            self.last_hps.insert(handle, hp_after.max(0) as i16);
        }
    }

    fn capture_fallback_deltas(&mut self, local_tag: u32, scanned: &[(EnemyKey, ScannedActor)], events: &mut Vec<EnemyEvent>) {
        for &(key, actor) in scanned {
            let cur_hp = actor.hp.max(0);
            let prev = self.last_hps.insert(actor.handle, cur_hp);
            let Some(prev_hp) = prev else {
                continue;
            };
            if cur_hp < prev_hp && !self.pending_cmds.contains_key(&key) {
                let effective = self.ledger.get(&key).map_or(actor.max_hp, |e| e.effective_hp() as i16);
                if cur_hp < effective {
                    let dmg = (effective - cur_hp).clamp(1, MAX_HP_BOUND) as u16;
                    self.next_hit_id = self.next_hit_id.wrapping_add(1).max(1);
                    let hit_id = self.next_hit_id;
                    let base = actor.max_hp.max(1) as u16;
                    let ledger = self.ledger.entry(key).or_insert_with(|| LedgerEntry::new(base, actor.is_boss));
                    if ledger.record_hit(local_tag, hit_id, dmg, base, 0, [0.0, 0.0, -1.0], actor.is_boss) {
                        events.push(EnemyEvent::Hit {
                            key,
                            hit_id,
                            sender_tag: local_tag,
                            damage: dmg,
                            base_hp: ledger.base_hp,
                            profile: 0,
                            hit_dir: [0.0, 0.0, -1.0],
                            is_boss: ledger.is_boss,
                        });
                        if ledger.dead && ledger.killer_tag == Some(local_tag) {
                            events.push(EnemyEvent::Dead {
                                key,
                                killer_tag: local_tag,
                                base_hp: ledger.base_hp,
                                is_boss: ledger.is_boss,
                                silent: false,
                            });
                        }
                    }
                }
            }
        }
    }

    fn poll_cmds(&mut self, memory: &mut Memory) {
        let mut finished = Vec::new();
        for (&key, cmd) in &self.pending_cmds {
            let va = self.block + ENM_CMD_BASE + cmd.slot * ENM_CMD_SIZE;
            if read_u32(memory, va + ECMD_SEQ) != Some(cmd.seq) {
                finished.push(key);
                continue;
            }
            let state = read_u32(memory, va + ECMD_STATE).unwrap_or(ENM_CMD_FREE);
            if matches!(state, ENM_CMD_FREE | ENM_CMD_DONE | ENM_CMD_REJECTED) {
                if state != ENM_CMD_FREE {
                    let _ = write_u32(memory, va + ECMD_STATE, ENM_CMD_FREE);
                }
                finished.push(key);
            }
        }
        for key in finished {
            self.pending_cmds.remove(&key);
        }
    }

    fn queue_reconcile(&mut self, memory: &mut Memory, key: EnemyKey, actor: &ScannedActor, target_hp: i16, force_kill: bool) {
        let mut chosen_slot = None;
        for step in 0..ENM_CMD_CAP {
            let slot = (self.cmd_cursor + step) % ENM_CMD_CAP;
            let va = self.block + ENM_CMD_BASE + slot * ENM_CMD_SIZE;
            if read_u32(memory, va + ECMD_STATE) == Some(ENM_CMD_FREE) {
                chosen_slot = Some(slot);
                self.cmd_cursor = (slot + 1) % ENM_CMD_CAP;
                break;
            }
        }
        let Some(slot) = chosen_slot else {
            return;
        };
        let Some(entry) = self.ledger.get_mut(&key) else {
            return;
        };

        let is_kill = entry.dead && !actor.is_boss && (entry.silent_death || !actor.active || force_kill);
        let op = if is_kill {
            ENM_OP_KILL_SILENT
        } else if entry.reconcile_hint_from_hit {
            ENM_OP_REPLAY_HIT
        } else {
            ENM_OP_SET_HP
        };
        entry.reconcile_hint_from_hit = false;
        let last_hit_profile = entry.last_hit_profile;
        let last_hit_dir = entry.last_hit_dir;

        self.next_cmd_seq = self.next_cmd_seq.wrapping_add(1).max(1);
        let seq = self.next_cmd_seq;
        let va = self.block + ENM_CMD_BASE + slot * ENM_CMD_SIZE;

        let ok = write_u32(memory, va + ECMD_STATE, ENM_CMD_FREE)
            && write_u32(memory, va + ECMD_SEQ, seq)
            && write_u32(memory, va + ECMD_OP, op)
            && write_u32(memory, va + ECMD_LEASE, CMD_LEASE_FRAMES)
            && write_u32(memory, va + ECMD_ACTOR, actor.actor)
            && write_u32(memory, va + ECMD_HANDLE, actor.handle)
            && write_u32(memory, va + ECMD_VTABLE, actor.vtable)
            && write_u32(memory, va + ECMD_KIND, actor.kind as u32)
            && write_u32(memory, va + ECMD_PLACEMENT, (actor.placement as i32) as u32)
            && write_u32(memory, va + ECMD_TARGET_HP, (target_hp.max(0) as i32) as u32)
            && write_u32(memory, va + ECMD_MAX_HP, (actor.max_hp as i32) as u32)
            && write_u32(memory, va + ECMD_PROFILE, last_hit_profile as u32)
            && write_u32(memory, va + ECMD_FLAGS, u32::from(actor.is_boss))
            && (0..3).all(|i| write_f32(memory, va + ECMD_INIT_POS + i as u32 * 4, actor.init_pos[i]))
            && (0..3).all(|i| write_f32(memory, va + ECMD_HIT_DIR + i as u32 * 4, last_hit_dir[i]));

        if ok && write_u32(memory, va + ECMD_STATE, ENM_CMD_ARMED) {
            self.pending_cmds.insert(key, PendingCmd { slot, seq });
            self.last_hps.insert(actor.handle, target_hp.max(0));
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn update_owner(
        &mut self,
        room: (u8, u32),
        key: EnemyKey,
        actor: &ScannedActor,
        local_tag: u32,
        local_pos: Option<[f32; 3]>,
        guard_yaw: Option<u32>,
        peers: &[RoomPeer],
    ) -> u32 {
        let latest = self.motion.latest_info(room, &key, self.local_frame);
        let mut cands: Vec<(u32, bool, f32)> = Vec::with_capacity(peers.len() + 1);
        if let Some(lp) = local_pos {
            cands.push((local_tag, actor.active, dist_sq(&lp, &actor.pos)));
        }
        for peer in peers {
            if !peer.alive || peer.merged || peer.sender_tag == 0 || peer.sender_tag == local_tag {
                continue;
            }
            let d2 = dist_sq(&peer.pos, &actor.pos);
            let peer_track = latest.filter(|&(ow, age, _)| ow == peer.sender_tag && age <= OWNER_STALE_FRAMES);
            let peer_active = if actor.is_boss {
                true
            } else if let Some((_, _, pflags)) = peer_track {
                (pflags & POSE_ACTIVE) != 0
            } else if self.silent_peers.contains(&(key, peer.sender_tag)) {
                false
            } else {
                let radius_sq = if actor.calc_radius.is_finite() && actor.calc_radius > 0.0 {
                    actor.calc_radius.min(ACTIVE_DIST_SQ)
                } else {
                    ACTIVE_DIST_SQ
                };
                d2 <= radius_sq
            };
            cands.push((peer.sender_tag, peer_active, d2));
        }
        if cands.is_empty() {
            return local_tag;
        }

        let pick_best = |slice: &[(u32, bool, f32)]| {
            slice
                .iter()
                .copied()
                .min_by(|a, b| b.1.cmp(&a.1).then_with(|| a.2.total_cmp(&b.2)).then_with(|| a.0.cmp(&b.0)))
                .unwrap_or((local_tag, actor.active, 0.0))
        };
        let best = pick_best(&cands);

        let cur = self.owners.entry(key).or_insert(OwnerState {
            owner_tag: best.0,
            epoch: 1,
            challenger_tag: None,
            challenger_frames: 0,
            missing_pose_frames: 0,
        });

        let cur_cand = cands.iter().copied().find(|c| c.0 == cur.owner_tag);
        let cur_has_live_remote = cur.owner_tag != local_tag
            && latest.is_some_and(|(ow, age, pflags)| ow == cur.owner_tag && age <= OWNER_STALE_FRAMES && ((pflags & POSE_ACTIVE) != 0 || actor.is_boss));
        if cur.owner_tag == local_tag || cur_has_live_remote {
            cur.missing_pose_frames = 0;
        } else if actor.active && local_pos.is_some() {
            cur.missing_pose_frames = cur.missing_pose_frames.saturating_add(1);
        } else {
            cur.missing_pose_frames = 0;
        }

        let stale_remote = cur.owner_tag != local_tag
            && cands.len() > 1
            && (latest.is_some_and(|(ow, age, _)| ow == cur.owner_tag && age > OWNER_STALE_FRAMES)
                || cur.missing_pose_frames >= OWNER_MISSING_POSE_FRAMES);

        // Only the defender claims the handover. The existing owner epoch
        // announces it to everyone else, even if a peer is running an older
        // client. Do not bounce ownership between two raised shields.
        if actor.active && !actor.is_boss && actor.hp > 0 && !stale_remote {
            if let Some((pos, yaw)) = local_pos.zip(guard_yaw) {
                let distance = dist_sq(&pos, &actor.pos).sqrt();
                if distance <= best.2.sqrt() + 0.3 && covers_with_shield(pos, yaw, actor.pos) {
                    let competing = peers.iter().any(|peer| {
                        peer.alive && !peer.merged && peer.sender_tag != 0 && peer.sender_tag != local_tag
                            && peer.guard_yaw.is_some_and(|angle| covers_with_shield(peer.pos, angle, actor.pos))
                            && dist_sq(&peer.pos, &actor.pos).sqrt() <= distance + 0.3
                            && (peer.sender_tag == cur.owner_tag || (cur.owner_tag != local_tag && peer.sender_tag < local_tag))
                    });
                    if !competing && cur.owner_tag != local_tag {
                        cur.owner_tag = local_tag;
                        cur.epoch = cur.epoch.wrapping_add(1).max(1);
                        cur.challenger_tag = None;
                        cur.challenger_frames = 0;
                        cur.missing_pose_frames = 0;
                        self.last_sent.remove(&key);
                        return local_tag;
                    }
                }
            }
        }

        let switch_now = match cur_cand {
            None => true,
            Some(_) if stale_remote => true,
            Some(c) if !c.1 && best.1 => true,
            _ => false,
        };
        if switch_now {
            let prev_owner = cur.owner_tag;
            let next_owner = if stale_remote && best.0 == prev_owner {
                cands
                    .iter()
                    .copied()
                    .filter(|c| c.0 != prev_owner)
                    .min_by(|a, b| b.1.cmp(&a.1).then_with(|| a.2.total_cmp(&b.2)).then_with(|| a.0.cmp(&b.0)))
                    .unwrap_or(best)
                    .0
            } else {
                best.0
            };
            if stale_remote && next_owner != prev_owner && prev_owner != local_tag {
                self.silent_peers.insert((key, prev_owner));
            }
            if next_owner != prev_owner {
                cur.owner_tag = next_owner;
                cur.epoch = cur.epoch.wrapping_add(1).max(1);
            }
            cur.challenger_tag = None;
            cur.challenger_frames = 0;
            cur.missing_pose_frames = 0;
            return cur.owner_tag;
        }

        if let Some(c) = cur_cand {
            if best.0 != c.0 && best.1 >= c.1 && best.2.sqrt() + HANDOVER_MARGIN < c.2.sqrt() {
                if cur.challenger_tag == Some(best.0) {
                    cur.challenger_frames = cur.challenger_frames.saturating_add(1);
                    if cur.challenger_frames >= HANDOVER_HOLD_FRAMES {
                        cur.owner_tag = best.0;
                        cur.epoch = cur.epoch.wrapping_add(1).max(1);
                        cur.challenger_tag = None;
                        cur.challenger_frames = 0;
                        cur.missing_pose_frames = 0;
                    }
                } else {
                    cur.challenger_tag = Some(best.0);
                    cur.challenger_frames = 1;
                }
            } else {
                cur.challenger_tag = None;
                cur.challenger_frames = 0;
            }
        }
        cur.owner_tag
    }

    fn should_send_pose(&self, key: &EnemyKey, init_pos: [f32; 3], pos: [f32; 3], yaw: u32, anim: u16, flags: u8) -> bool {
        let active_or_important = (flags & (POSE_ACTIVE | POSE_BOSS | POSE_DYING)) != 0;
        let Some(&(last_f, lpos, lyaw, lanim, lflags)) = self.last_sent.get(key) else {
            return active_or_important || dist_sq(&init_pos, &pos) > 0.0625;
        };
        if active_or_important {
            if self.local_frame.saturating_sub(last_f) >= KEEPALIVE_FRAMES {
                return true;
            }
            // Coalesce phase-only changes on stationary soldiers. Send a
            // new action, a loop restart or a movement change immediately.
            let phase_only = soldier_pose(anim) && anim >> 8 == lanim >> 8 && anim > lanim;
            let send_anim = anim != lanim && (!phase_only || self.local_frame.saturating_sub(last_f) >= 3);
            dist_sq(&lpos, &pos) > 0.0001 || yaw.abs_diff(lyaw) > 0x0100_0000 || send_anim || flags != lflags
        } else {
            if lflags != flags {
                return true;
            }
            dist_sq(&init_pos, &pos) > 0.0625 && self.local_frame.saturating_sub(last_f) >= CULLED_KEEPALIVE_FRAMES
        }
    }

    #[allow(clippy::type_complexity)]
    fn publish_sync(
        &mut self,
        memory: &mut Memory,
        hb: u32,
        course: u8,
        stage: u32,
        rows: &[(ScannedActor, u32, u32, u16, [f32; 3], [f32; 3], u32, u32, i16)],
    ) {
        self.sync_flip = !self.sync_flip;
        let buf_off = if self.sync_flip { ENM_SYNC_B } else { ENM_SYNC_A };
        let hdr = self.block + buf_off;
        self.sync_seq = self.sync_seq.wrapping_add(2);
        let count = rows.len().min(ENM_SYNC_CAP as usize);
        let _ = write_u32(memory, hdr + SB_SEQ, self.sync_seq | 1);
        let _ = write_u32(memory, hdr + SB_COUNT, count as u32);
        let _ = write_u32(memory, hdr + SB_COURSE, course as u32);
        let _ = write_u32(memory, hdr + SB_STAGE, stage);
        let _ = write_u32(memory, hdr + SB_WRITE_HB, hb);
        let _ = write_u32(memory, hdr + SB_DURATION, 1);

        for (i, &(actor, mode, flags, anim, start_pos, target_pos, start_yaw, target_yaw, target_hp)) in rows.iter().take(count).enumerate() {
            let e = hdr + ENM_SYNC_HDR + i as u32 * ENM_SYNC_SIZE;
            let _ = write_u32(memory, e + SE_ACTOR, actor.actor)
                && write_u32(memory, e + SE_HANDLE, actor.handle)
                && write_u32(memory, e + SE_VTABLE, actor.vtable)
                && write_u32(memory, e + SE_KIND, actor.kind as u32)
                && write_u32(memory, e + SE_PLACEMENT, (actor.placement as i32) as u32)
                && write_u32(memory, e + SE_MODE, mode)
                && write_u32(memory, e + SE_FLAGS, flags)
                && write_u32(memory, e + SE_ANIM, anim as u32)
                && (0..3).all(|k| write_f32(memory, e + SE_INIT_POS + k as u32 * 4, actor.init_pos[k]))
                && (0..3).all(|k| write_f32(memory, e + SE_START_POS + k as u32 * 4, start_pos[k]))
                && (0..3).all(|k| write_f32(memory, e + SE_TARGET_POS + k as u32 * 4, target_pos[k]))
                && write_u32(memory, e + SE_START_YAW, start_yaw)
                && write_u32(memory, e + SE_TARGET_YAW, target_yaw)
                && write_u32(memory, e + SE_TARGET_HP, (target_hp as i32) as u32)
                && write_u32(memory, e + SE_MAX_HP, (actor.max_hp as i32) as u32);
        }

        let _ = write_u32(memory, hdr + SB_SEQ, self.sync_seq);
        let _ = write_u32(memory, self.block + ENM_SYNC_SEQ, self.sync_seq);
        let _ = write_u32(memory, self.block + ENM_ACTIVE_SYNC_BUF, buf_off);
    }
}

fn read_soldier_pose(memory: &mut Memory, actor: u32) -> Option<u16> {
    let body = read_u32(memory, actor + OFF_ENEMY_BODY).filter(|&p| is_heap_ptr(p))?;
    if read_u32(memory, body)? != 0 || read_u32(memory, body + 4)? != 15 || read_u32(memory, body + 0x0C)? != 1 {
        return None;
    }
    let layer = read_u32(memory, body + 0x14).filter(|&p| is_heap_ptr(p))?;
    let clip = read_u32(memory, layer).filter(|&i| i < 15)?;
    let frame = read_f32(memory, layer + 8)?;
    let length = read_f32(memory, layer + 0x14)?;
    if !(0.0..=255.0).contains(&length) || !(0.0..=length).contains(&frame) {
        return None;
    }
    Some(SOLDIER_BODY | ((clip as u16) << 8) | frame.round() as u16)
}

fn read_enemy_anim(memory: &mut Memory, actor: u32, kind: u16, live: bool) -> u16 {
    if live && matches!(kind, 526 | 527) {
        if let Some(pose) = read_soldier_pose(memory, actor) {
            return pose;
        }
    }
    let Some(anim) = read_u32(memory, actor + OFF_ENEMY_ANIM).filter(|&p| is_heap_ptr(p)) else {
        return NO_ANIM;
    };
    if read_u32(memory, anim + 0x0C) == Some(0) {
        return NO_ANIM;
    }
    let Some(active) = read_u32(memory, anim + 0x14).filter(|&p| is_heap_ptr(p)) else {
        return NO_ANIM;
    };
    let Some(idx) = read_u32(memory, active).filter(|&i| i < 512) else {
        return NO_ANIM;
    };
    idx as u16
}

fn pos_key(value: f32) -> i32 {
    (value * 1000.0).round() as i32
}

fn dist_sq(a: &[f32; 3], b: &[f32; 3]) -> f32 {
    let dx = a[0] - b[0];
    let dy = a[1] - b[1];
    let dz = a[2] - b[2];
    dx * dx + dy * dy + dz * dz
}

fn lerp_yaw(a: u32, b: u32, t: f32) -> u32 {
    let diff = b.wrapping_sub(a) as i32;
    a.wrapping_add((diff as f32 * t) as i32 as u32)
}

#[cfg(test)]
mod tests {
    use super::*;
    use zakuro_core::memory::{MemoryRegion, MemoryState, Permission};

    fn enemy_memory() -> (Memory, u32) {
        let mut memory = Memory::new(false, 64 * 1024 * 1024);
        let globals = memory.phys.allocate(MemoryRegion::Base, 0x1_0000).unwrap();
        memory.map(0x0070_0000, globals.addr, 0x1_0000, Permission::RW, MemoryState::Private);
        let vtable_area = memory.phys.allocate(MemoryRegion::Base, 0x2000).unwrap();
        memory.map(0x006C_E000, vtable_area.addr, 0x2000, Permission::RW, MemoryState::Private);
        let app = memory.phys.allocate(MemoryRegion::Application, 0x20_0000).unwrap();
        let heap = 0x1400_0000u32;
        memory.map(heap, app.addr, 0x20_0000, Permission::RW, MemoryState::Continuous);

        let block = heap + 0x1_0000;
        let mut hdr = vec![0u8; ENEMY_WIPE];
        hdr[..8].copy_from_slice(ENEMY_MAGIC);
        memory.write_bytes(block, &hdr);
        let mgr = heap + 0x2000;
        let table = heap + 0x4_0000;
        assert!(write_u32(&mut memory, PTR_WORLD_MGR, mgr));
        assert!(write_u32(&mut memory, mgr + OFF_ACTOR_TABLE, table));
        assert!(write_u32(&mut memory, mgr + OFF_ACTOR_TABLE + 8, table + 16));
        (memory, block)
    }

    fn put_enemy(memory: &mut Memory, table: u32, slot: u32, actor: u32, kind: u16, placement: i16, pos: [f32; 3], hp: i16, max_hp: i16, calc_radius: f32) -> u32 {
        let handle = (slot << 22) | 7;
        let vtable = 0x006C_EBA4;
        let prof = actor + 0x900;
        assert!(write_u32(memory, table + slot * 4, actor));
        assert!(write_u32(memory, vtable + 0x4C, ENM_VTABLE_SIG_4C));
        assert!(write_u32(memory, actor, vtable));
        assert!(write_u32(memory, actor + OFF_ACTOR_HANDLE, handle));
        assert!(write_u32(memory, actor + OFF_ACTOR_PROFILE, prof));
        assert!(write_u32(memory, prof + 8, kind as u32));
        assert!(crate::albw_native::write_u8(memory, actor + OFF_ACTOR_HIDING, 0));
        assert!(crate::albw_native::write_u16(memory, actor + OFF_ACTOR_PLACEMENT, placement as u16));
        for (i, &v) in pos.iter().enumerate() {
            assert!(write_f32(memory, actor + 8 + i as u32 * 4, v));
            assert!(write_f32(memory, actor + OFF_ACTOR_POS_X + i as u32 * 4, v));
        }
        assert!(write_f32(memory, actor + OFF_ACTOR_CALC_RADIUS, calc_radius));
        assert!(crate::albw_native::write_u16(memory, actor + OFF_ENEMY_HP, hp as u16));
        assert!(crate::albw_native::write_u16(memory, actor + OFF_ENEMY_MAX_HP, max_hp as u16));
        handle
    }

    fn snap(course: u8, stage: u32, pos: [f32; 3]) -> AlbwSnapshot {
        AlbwSnapshot {
            in_game: true,
            hook_version: HOOK_ENEMY,
            hook_beats: 10,
            course,
            stage,
            health: 20,
            pos_x: pos[0],
            pos_y: pos[1],
            pos_z: pos[2],
            ..AlbwSnapshot::default()
        }
    }

    #[test]
    fn ledger_idempotency_order_independence_and_arbitration() {
        let mut a = LedgerEntry::new(74, true);
        let mut b = LedgerEntry::new(74, true);

        let h1 = (11, 1, 30u16);
        let h2 = (22, 1, 50u16);

        // Order A -> B with duplicate resend of A
        assert!(a.record_hit(h1.0, h1.1, h1.2, 74, 0, [0.0, 0.0, -1.0], true));
        assert!(!a.record_hit(h1.0, h1.1, h1.2, 74, 0, [0.0, 0.0, -1.0], true));
        assert!(a.record_hit(h2.0, h2.1, h2.2, 74, 1, [1.0, 0.0, 0.0], true));

        // Reverse arrival order B -> A -> duplicate B
        assert!(b.record_hit(h2.0, h2.1, h2.2, 74, 1, [1.0, 0.0, 0.0], true));
        assert!(!b.record_hit(h2.0, h2.1, h2.2, 74, 1, [1.0, 0.0, 0.0], true));
        assert!(b.record_hit(h1.0, h1.1, h1.2, 74, 0, [0.0, 0.0, -1.0], true));

        assert_eq!(a.effective_hp(), 0);
        assert_eq!(b.effective_hp(), 0);
        assert!(a.dead && b.dead);
        // Deterministic arbitration: lowest (sender_tag, hit_id) accumulated first -> h2 (tag 22) pushes over 74 after h1 (tag 11)
        assert_eq!(a.killer_tag, Some(22));
        assert_eq!(a.killer_tag, b.killer_tag);

        // Late-joiner snapshot preserves hit CRDT set (deduplicating late hits) and kills cleanly on follow-up hit
        let mut c = LedgerEntry::new(74, true);
        c.apply_snapshot(74, &[(11, 1, 30)], 0, false, true);
        assert_eq!(c.effective_hp(), 44);
        assert!(!c.record_hit(11, 1, 30, 74, 0, [0.0, 0.0, -1.0], true));
        assert_eq!(c.effective_hp(), 44);
        assert!(c.record_hit(33, 1, 50, 74, 0, [0.0, 0.0, -1.0], true));
        assert!(c.dead);
        assert_eq!(c.killer_tag, Some(33));
        assert_eq!(c.effective_hp(), 0);

        // Floor-only overflow snapshot accumulates with subsequent hits too
        let mut d = LedgerEntry::new(74, true);
        d.apply_snapshot(74, &[], 30, false, true);
        assert_eq!(d.effective_hp(), 44);
        assert!(d.record_hit(33, 1, 50, 74, 0, [0.0, 0.0, -1.0], true));
        assert!(d.dead);
        assert_eq!(d.killer_tag, Some(33));
        assert_eq!(d.effective_hp(), 0);
    }

    #[test]
    fn shield_contact_checks_facing_reach_and_height_on_the_ramp() {
        let player = [6.4, 3.0, 50.8];
        let soldier = [6.55, 2.16, 52.61];
        assert!(covers_with_shield(player, 0, soldier));
        assert!(!covers_with_shield(player, 0x8000_0000, soldier));
        assert!(!covers_with_shield(player, 0, [6.4, 0.0, 52.0]));
        assert!(!covers_with_shield(player, 0, [6.4, 3.0, 55.0]));
        assert!(covers_with_shield(player, 0x4000_0000, [8.0, 3.0, 50.8]));
    }

    #[test]
    fn defender_takes_over_before_impact_and_keeps_native_recoil() {
        let (mut memory, block) = enemy_memory();
        let pos = [6.5, 2.25, 52.5];
        let actor = 0x1400_5000;
        put_enemy(&mut memory, 0x1404_0000, 1, actor, 526, 156, pos, 8, 8, 400.0);
        assert!(write_u32(&mut memory, 0x006C_EBA4 + 0x4C, ENM_VTABLE_SIG_4C));
        let mut enm = Enemies::default();
        enm.attach(&mut memory, block, true);
        let mut s = snap(0, 26, [6.5, 3.0, 50.8]);
        enm.sync_room(&s);
        let key = EnemyKey::Static { kind: 526, placement: 156, spawn: [6500, 2250, 52500] };
        let old = EnemyPose { key, owner_epoch: 3, pos, yaw: 0, anim: 0, flags: POSE_ACTIVE };
        enm.receive_poses(10, 100, 0, 26, &[old.clone()]);
        let mut peer = RoomPeer { sender_tag: 10, pos: [6.6, 3.0, 50.7], guard_yaw: Some(0), alive: true, merged: false };
        s.action_state = 50;
        s.yaw_bin = 0;
        let mode = |memory: &mut Memory| {
            let buf = read_u32(memory, block + ENM_ACTIVE_SYNC_BUF).unwrap();
            read_u32(memory, block + buf + ENM_SYNC_HDR + SE_MODE).unwrap()
        };
        // Both players guarding: keep the current owner.
        enm.frame(&mut memory, &s, 20, true, false, &[peer], None);
        assert_eq!(mode(&mut memory), ENM_MODE_FOLLOW);
        peer.guard_yaw = None;
        s.hook_beats += 1;
        enm.frame(&mut memory, &s, 20, true, false, &[peer], None);
        assert_eq!(mode(&mut memory), ENM_MODE_OWNER);
        assert_eq!(enm.outgoing_poses()[0].owner_epoch, 4);
        // A late pre-block packet must not undo the game's displacement.
        enm.receive_poses(10, 101, 0, 26, &[old]);
        s.action_state = 39;
        s.hook_beats += 1;
        assert!(write_f32(&mut memory, actor + OFF_ACTOR_POS_X + 8, 53.75));
        enm.frame(&mut memory, &s, 20, true, false, &[peer], None);
        assert_eq!(mode(&mut memory), ENM_MODE_OWNER);
        assert_eq!(enm.outgoing_poses()[0].pos[2], 53.75);
        assert_eq!(enm.outgoing_poses()[0].owner_epoch, 4);
    }

    #[test]
    fn ownership_prefers_active_hysteresis_and_failover() {
        let mut enm = Enemies::default();
        let key = EnemyKey::Static { kind: 526, placement: 2, spawn: [10000, 0, 10000] };
        let actor = ScannedActor {
            actor: 0x1400_5000,
            handle: 0x0040_0001,
            vtable: 0x006C_EBA4,
            kind: 526,
            placement: 2,
            init_pos: [10.0, 0.0, 10.0],
            pos: [10.0, 0.0, 10.0],
            yaw: 0,
            active: true,
            is_boss: false,
            calc_radius: 100.0,
            hp: 8,
            max_hp: 8,
            anim: NO_ANIM,
        };
        let p_far = RoomPeer { sender_tag: 20, pos: [24.0, 0.0, 10.0], guard_yaw: None, alive: true, merged: false };
        // Local is closer (2u) and active -> local (tag 10) owns
        let owner = enm.update_owner((1, 1), key, &actor, 10, Some([12.0, 0.0, 10.0]), None, &[p_far]);
        assert_eq!(owner, 10);

        // Peer moves closer than margin (distance 4 vs local 6 -> diff 2 < HANDOVER_MARGIN 3) -> stays 10
        let p_mid = RoomPeer { sender_tag: 20, pos: [14.0, 0.0, 10.0], guard_yaw: None, alive: true, merged: false };
        for _ in 0..40 {
            enm.local_frame += 1;
            assert_eq!(enm.update_owner((1, 1), key, &actor, 10, Some([16.0, 0.0, 10.0]), None, &[p_mid]), 10);
        }

        // Peer clearly closer (> 3 units closer) held for 30 frames -> cleanly transfers to peer
        let p_near = RoomPeer { sender_tag: 20, pos: [10.5, 0.0, 10.0], guard_yaw: None, alive: true, merged: false };
        for _ in 0..29 {
            enm.local_frame += 1;
            assert_eq!(enm.update_owner((1, 1), key, &actor, 10, Some([18.0, 0.0, 10.0]), None, &[p_near]), 10);
        }
        enm.local_frame += 1;
        assert_eq!(enm.update_owner((1, 1), key, &actor, 10, Some([18.0, 0.0, 10.0]), None, &[p_near]), 20);

        // Remote dies/spectates -> instant failover back to local
        let p_dead = RoomPeer { sender_tag: 20, pos: [10.5, 0.0, 10.0], guard_yaw: None, alive: false, merged: false };
        assert_eq!(enm.update_owner((1, 1), key, &actor, 10, Some([18.0, 0.0, 10.0]), None, &[p_dead]), 10);
    }

    #[test]
    fn soldiers_send_skeleton_instead_of_single_material_and_fall_back_safely() {
        let (mut memory, _) = enemy_memory();
        let actor = 0x1400_5000;
        let body = 0x1400_7000;
        let layer = 0x1400_8000;
        assert!(write_u32(&mut memory, actor + OFF_ENEMY_BODY, body));
        assert!(write_u32(&mut memory, body + 4, 15));
        assert!(write_u32(&mut memory, body + 12, 1));
        assert!(write_u32(&mut memory, body + 20, layer));
        assert!(write_u32(&mut memory, layer, 13));
        assert!(write_f32(&mut memory, layer + 8, 4.0));
        assert!(write_f32(&mut memory, layer + 20, 12.0));
        assert_eq!(read_enemy_anim(&mut memory, actor, 527, true), SOLDIER_BODY | 0xD04);
        assert_eq!(read_enemy_anim(&mut memory, actor, 527, false), NO_ANIM);
        assert_eq!(read_enemy_anim(&mut memory, actor, 558, true), NO_ANIM);
        assert!(write_f32(&mut memory, layer + 8, 13.0));
        assert_eq!(read_enemy_anim(&mut memory, actor, 526, true), NO_ANIM);
        assert!(write_u32(&mut memory, body + 20, 0));
        assert_eq!(read_enemy_anim(&mut memory, actor, 527, true), NO_ANIM);
    }

    #[test]
    fn soldier_guard_follows_motion_clock_and_preserves_wire_flags() {
        let key = EnemyKey::Static { kind: 527, placement: 155, spawn: [0; 3] };
        let mut buf = EnemyMotionBuffer::default();
        for (tick, packed) in [(100, 0x102), (104, 0xD00), (108, 0xD04), (112, 0x201), (116, 0x100)] {
            let (anim, flags) = wire_animation(SOLDIER_BODY | packed, POSE_ACTIVE);
            let pose = EnemyPose { key, owner_epoch: 1, pos: [0.0; 3], yaw: 0, anim, flags };
            assert!(pose.sane() && (256..512).contains(&pose.anim));
            assert_eq!(flags & 15, POSE_ACTIVE);
            let decoded = postcard::from_bytes(&postcard::to_allocvec(&pose).unwrap()).unwrap();
            assert_eq!(local_animation(&decoded), SOLDIER_BODY | packed);
            buf.push((0, 26), 7, tick, tick, &decoded);
        }
        let at = |tick: u32| buf.sample((0, 26), &key, tick + 6).unwrap().3;
        assert_eq!(at(103), SOLDIER_BODY | 0x102);
        assert_eq!(at(104), SOLDIER_BODY | 0xD00);
        assert_eq!(at(106), SOLDIER_BODY | 0xD02);
        assert_eq!(at(112), SOLDIER_BODY | 0x201);
        assert_eq!(at(116), SOLDIER_BODY | 0x100);
        assert_eq!(at(121), NO_ANIM);
        assert_eq!(wire_animation(0, POSE_ACTIVE), (0, POSE_ACTIVE));
        assert_eq!(wire_animation(NO_ANIM, POSE_SNAP), (NO_ANIM, POSE_SNAP));
    }

    #[test]
    fn soldier_pose_rate_limit_only_coalesces_forward_playback() {
        let key = EnemyKey::Static { kind: 526, placement: 1, spawn: [0; 3] };
        let mut enm = Enemies::default();
        enm.last_sent.insert(key, (100, [0.0; 3], 0, SOLDIER_BODY | 0x105, POSE_ACTIVE));
        enm.local_frame = 101;
        let send = |enm: &Enemies, code: u16| {
            enm.should_send_pose(&key, [0.0; 3], [0.0; 3], 0, SOLDIER_BODY | code, POSE_ACTIVE)
        };
        assert!(!send(&enm, 0x106));
        assert!(send(&enm, 0x100));
        assert!(send(&enm, 0xD00));
        enm.local_frame = 103;
        assert!(send(&enm, 0x108));
    }

    #[test]
    fn motion_buffer_lerps_yaw_wraps_and_snaps_teleports() {
        let key = EnemyKey::Static { kind: 556, placement: 1, spawn: [0, 0, 0] };
        let mut buf = EnemyMotionBuffer::default();
        buf.push((9, 10), 7, 100, 100, &EnemyPose { key, owner_epoch: 1, pos: [0.0, 0.0, 0.0], yaw: 0xF000_0000, anim: 1, flags: POSE_ACTIVE });
        buf.push((9, 10), 7, 104, 104, &EnemyPose { key, owner_epoch: 1, pos: [2.0, 0.0, 0.0], yaw: 0x1000_0000, anim: 1, flags: POSE_ACTIVE });

        // At local frame 108, target = 108 - 0 - 6 = 102 (halfway between 100 and 104)
        let (_ow, pos, yaw, _anim, _flags, snap_move) = buf.sample((9, 10), &key, 108).unwrap();
        assert!(!snap_move);
        assert!((pos[0] - 1.0).abs() < 0.01);
        assert_eq!(yaw, 0, "shortest-angle interpolation wraps across 0 cleanly");

        // Teleport > 4 units snaps immediately
        buf.push((9, 10), 7, 108, 108, &EnemyPose { key, owner_epoch: 1, pos: [30.0, 0.0, 30.0], yaw: 0x4000_0000, anim: 3, flags: POSE_ACTIVE });
        let (_ow, pos2, _yaw2, _anim2, _flags2, snap2) = buf.sample((9, 10), &key, 112).unwrap();
        assert!(snap2 && (pos2[0] - 30.0).abs() < 0.01);
    }

    #[test]
    fn wire_validation_and_postcard_roundtrip() {
        let mut ev = EnemyEvent::Hit {
            key: EnemyKey::Dynamic { kind: 526, origin: (9, 4) },
            hit_id: 1,
            sender_tag: 7,
            damage: 4,
            base_hp: 12,
            profile: 0,
            hit_dir: [0.0, 0.0, -1.0],
            is_boss: false,
        };
        assert!(ev.sane());
        let bytes = postcard::to_allocvec(&ev).unwrap();
        assert_eq!(postcard::from_bytes::<EnemyEvent>(&bytes).unwrap(), ev);

        if let EnemyEvent::Hit { ref mut damage, .. } = ev {
            *damage = 0;
        }
        assert!(!ev.sane());

        let bad_pose = EnemyPose {
            key: EnemyKey::Static { kind: 526, placement: 1, spawn: [0, 0, 0] },
            owner_epoch: 1,
            pos: [f32::NAN, 0.0, 0.0],
            yaw: 0,
            anim: 0,
            flags: 0,
        };
        assert!(!bad_pose.sane());
    }

    #[test]
    fn frame_syncs_boss_room_captures_hits_and_clears_on_room_change() {
        let (mut memory, block) = enemy_memory();
        let table = 0x1404_0000;
        let boss_actor = 0x1400_5000;
        let handle = put_enemy(&mut memory, table, 1, boss_actor, 556, 3, [5.0, 0.0, 5.0], 74, 74, -1.0);
        assert!(write_u32(&mut memory, 0x006C_EBA4 + 0x4C, ENM_VTABLE_SIG_4C));
        assert!(write_u32(&mut memory, 0x006C_EBA4 + 0x6C, ENM_VTABLE_SIG_6C));

        let mut enm = Enemies::default();
        enm.attach(&mut memory, block, true);
        let peer = RoomPeer { sender_tag: 20, pos: [50.0, 0.0, 50.0], guard_yaw: None, alive: true, merged: false };
        let s = snap(9, 10, [6.0, 0.0, 5.0]);
        let ev0 = enm.frame(&mut memory, &s, 10, true, false, &[peer], None);
        assert!(ev0.is_empty());
        assert_eq!(enm.outgoing_poses().len(), 1);
        assert_eq!(enm.outgoing_poses()[0].flags & POSE_BOSS, POSE_BOSS);

        // Simulate capture ring entry from local sword hit on boss
        let cap_va = block + ENM_CAP_BASE + ENM_CAP_SIZE;
        assert!(write_u32(&mut memory, cap_va + ECAP_HANDLE, handle));
        assert!(write_u32(&mut memory, cap_va + ECAP_VTABLE, 0x006C_EBA4));
        assert!(write_u32(&mut memory, cap_va + ECAP_KIND, 556));
        assert!(write_u32(&mut memory, cap_va + ECAP_PLACEMENT, 3));
        assert!(write_u32(&mut memory, cap_va + ECAP_HP_BEFORE, 74));
        assert!(write_u32(&mut memory, cap_va + ECAP_HP_AFTER, 66));
        assert!(write_u32(&mut memory, cap_va + ECAP_MAX_HP, 74));
        assert!(write_u32(&mut memory, cap_va + ECAP_PROFILE, 0));
        assert!(write_u32(&mut memory, cap_va + ECAP_FLAGS, ENM_FLAG_BOSS));
        assert!(write_u32(&mut memory, cap_va + ECAP_SEQ, 1));
        assert!(write_u32(&mut memory, block + ENM_CAP_HEAD, 1));
        assert!(crate::albw_native::write_u16(&mut memory, boss_actor + OFF_ENEMY_HP, 66));

        let ev1 = enm.frame(&mut memory, &s, 10, true, false, &[peer], None);
        assert_eq!(ev1.len(), 1);
        assert!(matches!(ev1[0], EnemyEvent::Hit { damage: 8, is_boss: true, .. }));
        assert_eq!(enm.snapshot().len(), 1);

        // Changing room clears ledger and snapshot cleanly
        let ev2 = enm.frame(&mut memory, &snap(9, 11, [6.0, 0.0, 5.0]), 10, true, false, &[peer], None);
        assert!(ev2.is_empty());
        assert!(enm.snapshot().is_empty());
    }

    #[test]
    fn pitfall_vanish_emits_dead_only_when_standing_and_hook_ticks() {
        let (mut memory, block) = enemy_memory();
        let table = 0x1404_0000;
        let actor_va = 0x1400_5000;
        let _handle = put_enemy(&mut memory, table, 1, actor_va, 526, 2, [5.0, 0.0, 5.0], 8, 8, 10.0);
        assert!(write_u32(&mut memory, 0x006C_EBA4 + 0x4C, ENM_VTABLE_SIG_4C));

        // When spectator (!standing), vanishing actor must not emit Dead
        let mut spectating = Enemies::default();
        spectating.attach(&mut memory, block, true);
        let mut s = snap(9, 10, [6.0, 0.0, 5.0]);
        assert!(spectating.frame(&mut memory, &s, 10, true, false, &[], None).is_empty());
        assert!(write_u32(&mut memory, table + 4, 0));
        s.hook_beats = 11;
        assert!(spectating.frame(&mut memory, &s, 10, false, false, &[], None).is_empty());

        // Restore actor and verify standing + advancing beats emits non-silent Dead once on vanish
        let _handle = put_enemy(&mut memory, table, 1, actor_va, 526, 2, [5.0, 0.0, 5.0], 8, 8, 10.0);
        let mut paused = Enemies::default();
        paused.attach(&mut memory, block, true);
        let mut s2 = snap(9, 10, [6.0, 0.0, 5.0]);
        assert!(paused.frame(&mut memory, &s2, 10, true, false, &[], None).is_empty());
        assert!(write_u32(&mut memory, table + 4, 0));
        // Unchanged hook_beats (paused): no emission
        assert!(paused.frame(&mut memory, &s2, 10, true, false, &[], None).is_empty());

        let _handle = put_enemy(&mut memory, table, 1, actor_va, 526, 2, [5.0, 0.0, 5.0], 8, 8, 10.0);
        let mut enm = Enemies::default();
        enm.attach(&mut memory, block, true);
        s2.hook_beats = 10;
        assert!(enm.frame(&mut memory, &s2, 10, true, false, &[], None).is_empty());
        assert!(write_u32(&mut memory, table + 4, 0));
        s2.hook_beats = 11;
        let ev = enm.frame(&mut memory, &s2, 10, true, false, &[], None);
        assert_eq!(ev.len(), 1);
        assert!(matches!(ev[0], EnemyEvent::Dead { killer_tag: 10, base_hp: 8, is_boss: false, silent: false, .. }));
        s2.hook_beats = 12;
        assert!(enm.frame(&mut memory, &s2, 10, true, false, &[], None).is_empty());
    }

    #[test]
    fn dynamic_enemy_binds_to_world_drop_origin() {
        use crate::albw_world::{WorldChange, WorldEvent, DROP_DATA};

        let (mut memory, block) = enemy_memory();
        let table = 0x1404_0000;
        let actor_va = 0x1400_5000;
        let wld_block = 0x1403_0000;
        let _handle = put_enemy(&mut memory, table, 1, actor_va, 526, -1, [11.0, 0.5, -4.0], 8, 8, 10.0);
        assert!(write_u32(&mut memory, 0x006C_EBA4 + 0x4C, ENM_VTABLE_SIG_4C));

        let mut data = vec![0u8; DROP_DATA];
        data[..12].copy_from_slice(&[11.0f32, 0.5, -4.0].iter().flat_map(|v| v.to_le_bytes()).collect::<Vec<u8>>());
        data[12..24].copy_from_slice(&[1.0f32, 1.0, 1.0].iter().flat_map(|v| v.to_le_bytes()).collect::<Vec<u8>>());

        let s = snap(9, 10, [10.0, 0.5, -4.0]);
        let mut world = World::default();
        world.attach(&mut memory, wld_block, true);
        world.frame(&mut memory, &s, 2, &[]);
        world.apply(&mut memory, &s, &WorldEvent { id: 1, course: 9, stage: 10, change: WorldChange::Drop { origin: (9, 4), kind: 526, data } });
        world.frame(&mut memory, &s, 2, &[]);

        let mut enm = Enemies::default();
        enm.attach(&mut memory, block, true);
        assert!(enm.frame(&mut memory, &s, 10, true, false, &[], Some(&world)).is_empty());
        assert_eq!(enm.outgoing_poses().len(), 1);
        assert_eq!(enm.outgoing_poses()[0].key, EnemyKey::Dynamic { kind: 526, origin: (9, 4) });
    }

    #[test]
    fn motion_buffer_resets_cleanly_on_owner_or_epoch_change() {
        let key = EnemyKey::Static { kind: 526, placement: 2, spawn: [0, 0, 0] };
        let mut buf = EnemyMotionBuffer::default();
        buf.push((9, 10), 7, 100, 100, &EnemyPose { key, owner_epoch: 1, pos: [0.0, 0.0, 0.0], yaw: 0, anim: 1, flags: POSE_ACTIVE });
        buf.push((9, 10), 7, 104, 104, &EnemyPose { key, owner_epoch: 1, pos: [2.0, 0.0, 0.0], yaw: 0, anim: 1, flags: POSE_ACTIVE });
        let (ow0, _, _, _, _, snap0) = buf.sample((9, 10), &key, 108).unwrap();
        assert_eq!(ow0, 7);
        assert!(!snap0);

        // Handover to owner 9 at a distant coordinate resets sample queue instead of interpolating from old owner
        buf.push((9, 10), 9, 106, 108, &EnemyPose { key, owner_epoch: 2, pos: [50.0, 0.0, 50.0], yaw: 0x2000_0000, anim: 4, flags: POSE_ACTIVE });
        let (ow1, pos1, _, _, _, snap1) = buf.sample((9, 10), &key, 110).unwrap();
        assert_eq!(ow1, 9);
        assert!(snap1);
        assert!((pos1[0] - 50.0).abs() < 0.01);

        // Epoch bump from same owner also clears stale history and snaps cleanly
        buf.push((9, 10), 9, 110, 112, &EnemyPose { key, owner_epoch: 3, pos: [12.0, 0.0, 8.0], yaw: 0, anim: 2, flags: POSE_ACTIVE });
        let (ow2, pos2, _, _, _, snap2) = buf.sample((9, 10), &key, 114).unwrap();
        assert_eq!(ow2, 9);
        assert!(snap2);
        assert!((pos2[0] - 12.0).abs() < 0.01);
    }

    #[test]
    fn pre_positions_enemies_during_scene_transition_from_buffered_companion_poses() {
        let (mut memory, block) = enemy_memory();
        let table = 0x1404_0000;
        let actor_va = 0x1400_5000;
        let _handle = put_enemy(&mut memory, table, 1, actor_va, 526, 2, [5.0, 0.0, 5.0], 8, 8, 10.0);
        assert!(write_u32(&mut memory, 0x006C_EBA4 + 0x4C, ENM_VTABLE_SIG_4C));

        let mut enm = Enemies::default();
        enm.attach(&mut memory, block, true);

        let key = EnemyKey::Static { kind: 526, placement: 2, spawn: [5000, 0, 5000] };
        // Companion in room (9, 10) broadcasts enemy moved to (18.0, 0.0, -7.0) before local finishes entering
        enm.receive_poses(
            20,
            100,
            9,
            10,
            &[EnemyPose { key, owner_epoch: 1, pos: [18.0, 0.0, -7.0], yaw: 0x4000_0000, anim: 3, flags: POSE_ACTIVE }],
        );

        let mut transitioning = snap(9, 10, [6.0, 0.0, 5.0]);
        transitioning.scene_pending = true;
        assert!(enm.frame(&mut memory, &transitioning, 10, true, false, &[], None).is_empty());

        let buf_off = read_u32(&mut memory, block + ENM_ACTIVE_SYNC_BUF).unwrap();
        assert!(buf_off == ENM_SYNC_A || buf_off == ENM_SYNC_B);
        let hdr = block + buf_off;
        assert_eq!(read_u32(&mut memory, hdr + SB_COUNT), Some(1));
        let entry = hdr + ENM_SYNC_HDR;
        assert_eq!(read_u32(&mut memory, entry + SE_MODE), Some(ENM_MODE_FOLLOW));
        assert_ne!(read_u32(&mut memory, entry + SE_FLAGS).unwrap() & ENM_FLAG_SNAP, 0);
        assert_ne!(read_u32(&mut memory, entry + SE_FLAGS).unwrap() & ENM_FLAG_REMOTE_ACTIVE, 0);
        assert!((read_f32(&mut memory, entry + SE_TARGET_POS).unwrap() - 18.0).abs() < 0.01);
        assert!((read_f32(&mut memory, entry + SE_TARGET_POS + 8).unwrap() + 7.0).abs() < 0.01);
    }

    #[test]
    fn follow_without_sample_does_not_pin_in_place() {
        let (mut memory, block) = enemy_memory();
        let table = 0x1404_0000;
        let actor_va = 0x1400_5000;
        let _handle = put_enemy(&mut memory, table, 1, actor_va, 526, 2, [10.0, 0.0, 10.0], 8, 8, 225.0);
        assert!(write_u32(&mut memory, 0x006C_EBA4 + 0x4C, ENM_VTABLE_SIG_4C));

        let mut enm = Enemies::default();
        enm.attach(&mut memory, block, true);
        let peer_closer = RoomPeer { sender_tag: 20, pos: [11.0, 0.0, 10.0], guard_yaw: None, alive: true, merged: false };
        let s = snap(0, 10, [20.0, 0.0, 10.0]);
        assert!(enm.frame(&mut memory, &s, 10, true, false, &[peer_closer], None).is_empty());

        let buf_off = read_u32(&mut memory, block + ENM_ACTIVE_SYNC_BUF).unwrap();
        let entry = block + buf_off + ENM_SYNC_HDR;
        assert_eq!(read_u32(&mut memory, entry + SE_MODE), Some(ENM_MODE_OWNER));
        assert_eq!(read_u32(&mut memory, entry + SE_FLAGS).unwrap() & ENM_FLAG_REMOTE_ACTIVE, 0);
    }

    #[test]
    fn culled_peer_yields_to_active_local_and_never_steals_by_epoch() {
        let (mut memory, block) = enemy_memory();
        let table = 0x1404_0000;
        let actor_va = 0x1400_5000;
        let _handle = put_enemy(&mut memory, table, 1, actor_va, 526, 2, [10.0, 0.0, 10.0], 8, 8, 400.0);
        assert!(write_u32(&mut memory, 0x006C_EBA4 + 0x4C, ENM_VTABLE_SIG_4C));

        let mut enm = Enemies::default();
        enm.attach(&mut memory, block, true);
        let key = EnemyKey::Static { kind: 526, placement: 2, spawn: [10000, 0, 10000] };
        let peer_in_other_subroom = RoomPeer { sender_tag: 20, pos: [11.0, 0.0, 10.0], guard_yaw: None, alive: true, merged: false };
        let s = snap(9, 10, [18.0, 0.0, 10.0]);

        enm.receive_poses(20, 100, 9, 10, &[EnemyPose { key, owner_epoch: 1, pos: [10.0, 0.0, 10.0], yaw: 0, anim: 1, flags: 0 }]);
        assert!(enm.frame(&mut memory, &s, 10, true, false, &[peer_in_other_subroom], None).is_empty());

        let buf_off = read_u32(&mut memory, block + ENM_ACTIVE_SYNC_BUF).unwrap();
        let entry = block + buf_off + ENM_SYNC_HDR;
        assert_eq!(read_u32(&mut memory, entry + SE_MODE), Some(ENM_MODE_OWNER));

        enm.receive_poses(20, 101, 9, 10, &[EnemyPose { key, owner_epoch: 9, pos: [10.0, 0.0, 10.0], yaw: 0, anim: 1, flags: 0 }]);
        assert!(enm.frame(&mut memory, &s, 10, true, false, &[peer_in_other_subroom], None).is_empty());
        let buf_off2 = read_u32(&mut memory, block + ENM_ACTIVE_SYNC_BUF).unwrap();
        let entry2 = block + buf_off2 + ENM_SYNC_HDR;
        assert_eq!(read_u32(&mut memory, entry2 + SE_MODE), Some(ENM_MODE_OWNER));
    }

    #[test]
    fn silent_remote_owner_fails_over_to_active_local() {
        let (mut memory, block) = enemy_memory();
        let table = 0x1404_0000;
        let actor_va = 0x1400_5000;
        let _handle = put_enemy(&mut memory, table, 1, actor_va, 526, 2, [10.0, 0.0, 10.0], 8, 8, 400.0);
        assert!(write_u32(&mut memory, 0x006C_EBA4 + 0x4C, ENM_VTABLE_SIG_4C));

        let mut enm = Enemies::default();
        enm.attach(&mut memory, block, true);
        let peer_closer = RoomPeer { sender_tag: 20, pos: [11.0, 0.0, 10.0], guard_yaw: None, alive: true, merged: false };
        let s = snap(0, 10, [19.0, 0.0, 10.0]);

        let mut emitted_on_takeover = false;
        for _ in 0..(OWNER_MISSING_POSE_FRAMES + 2) {
            assert!(enm.frame(&mut memory, &s, 10, true, false, &[peer_closer], None).is_empty());
            if !enm.outgoing_poses().is_empty() {
                emitted_on_takeover = true;
            }
        }
        assert!(emitted_on_takeover, "active local should take ownership and emit poses when peer stays silent");

        for _ in 0..(HANDOVER_HOLD_FRAMES + 10) {
            assert!(enm.frame(&mut memory, &s, 10, true, false, &[peer_closer], None).is_empty());
            let buf_off = read_u32(&mut memory, block + ENM_ACTIVE_SYNC_BUF).unwrap();
            let entry = block + buf_off + ENM_SYNC_HDR;
            assert_eq!(read_u32(&mut memory, entry + SE_MODE), Some(ENM_MODE_OWNER));
        }
    }

    #[test]
    fn outgoing_poses_prioritize_active_enemies_over_culled() {
        let (mut memory, block) = enemy_memory();
        let table = 0x1404_0000;
        assert!(write_u32(&mut memory, 0x1400_2000 + OFF_ACTOR_TABLE + 8, table + 48 * 4));
        assert!(write_u32(&mut memory, 0x006C_EBA4 + 0x4C, ENM_VTABLE_SIG_4C));

        for idx in 1..=40u32 {
            let actor = 0x1401_0000 + idx * 0x1000;
            let active_flag = idx > 36;
            let pos = if active_flag { [25.0 + idx as f32, 0.0, 10.0] } else { [5.0, 0.0, 10.0] };
            let _ = put_enemy(&mut memory, table, idx, actor, 526, idx as i16, pos, 8, 8, 400.0);
            assert!(crate::albw_native::write_u8(&mut memory, actor + OFF_ACTOR_CULLED, u8::from(!active_flag)));
            assert!(write_f32(&mut memory, actor + OFF_ACTOR_POS_X, pos[0] + 1.0));
        }

        let mut enm = Enemies::default();
        enm.attach(&mut memory, block, true);
        let s = snap(0, 10, [10.0, 0.0, 10.0]);
        assert!(enm.frame(&mut memory, &s, 10, true, false, &[], None).is_empty());
        let active_count = enm.outgoing_poses().iter().filter(|p| (p.flags & POSE_ACTIVE) != 0).count();
        assert_eq!(active_count, 4);
    }

    #[test]
    fn culled_dead_enemy_queues_kill_silent_even_at_zero_hp() {
        let (mut memory, block) = enemy_memory();
        let table = 0x1404_0000;
        let actor_va = 0x1400_5000;
        let _handle = put_enemy(&mut memory, table, 1, actor_va, 527, 155, [40.0, 0.0, 40.0], 0, 2, 400.0);
        assert!(crate::albw_native::write_u8(&mut memory, actor_va + OFF_ACTOR_CULLED, 1));
        assert!(write_u32(&mut memory, 0x006C_EBA4 + 0x4C, ENM_VTABLE_SIG_4C));

        let mut enm = Enemies::default();
        enm.attach(&mut memory, block, true);
        let s = snap(0, 26, [10.0, 0.0, 10.0]);
        enm.sync_room(&s);
        let key = EnemyKey::Static { kind: 527, placement: 155, spawn: [40000, 0, 40000] };
        enm.apply_event(
            &EnemyEvent::Dead { key, killer_tag: 20, base_hp: 2, is_boss: false, silent: false },
            0,
            26,
        );

        let _ = enm.frame(&mut memory, &s, 10, true, false, &[], None);
        let cmd_va = block + ENM_CMD_BASE;
        assert_eq!(read_u32(&mut memory, cmd_va + ECMD_STATE), Some(ENM_CMD_ARMED));
        assert_eq!(read_u32(&mut memory, cmd_va + ECMD_OP), Some(ENM_OP_KILL_SILENT));
    }

    #[test]
    fn equal_epoch_split_brain_resolves_deterministically() {
        let (mut mem_hi, blk_hi) = enemy_memory();
        let (mut mem_lo, blk_lo) = enemy_memory();
        let table = 0x1404_0000;
        let actor_va = 0x1400_5000;
        let _ = put_enemy(&mut mem_hi, table, 1, actor_va, 526, 154, [19.0, 0.0, 38.0], 8, 8, 400.0);
        let _ = put_enemy(&mut mem_lo, table, 1, actor_va, 526, 154, [19.0, 0.0, 38.0], 8, 8, 400.0);
        assert!(write_u32(&mut mem_hi, 0x006C_EBA4 + 0x4C, ENM_VTABLE_SIG_4C));
        assert!(write_u32(&mut mem_lo, 0x006C_EBA4 + 0x4C, ENM_VTABLE_SIG_4C));

        let mut hi = Enemies::default();
        let mut lo = Enemies::default();
        hi.attach(&mut mem_hi, blk_hi, true);
        lo.attach(&mut mem_lo, blk_lo, true);
        let s = snap(0, 26, [12.0, 3.0, 50.5]);

        let _ = hi.frame(&mut mem_hi, &s, 200, true, false, &[], None);
        let _ = lo.frame(&mut mem_lo, &s, 100, true, false, &[], None);
        let hi_poses = hi.outgoing_poses().to_vec();
        let lo_poses = lo.outgoing_poses().to_vec();
        assert_eq!(hi_poses.len(), 1);
        assert_eq!(lo_poses.len(), 1);
        assert_eq!(hi_poses[0].owner_epoch, 1);
        assert_eq!(lo_poses[0].owner_epoch, 1);

        hi.receive_poses(100, 10, 0, 26, &lo_poses);
        lo.receive_poses(200, 10, 0, 26, &hi_poses);

        let peer_lo = RoomPeer { sender_tag: 100, pos: [12.0, 3.0, 50.5], guard_yaw: None, alive: true, merged: false };
        let peer_hi = RoomPeer { sender_tag: 200, pos: [12.0, 3.0, 50.5], guard_yaw: None, alive: true, merged: false };
        let _ = hi.frame(&mut mem_hi, &s, 200, true, false, &[peer_lo], None);
        let _ = lo.frame(&mut mem_lo, &s, 100, true, false, &[peer_hi], None);

        let key = hi_poses[0].key;
        assert_eq!(hi.owners.get(&key).map(|o| o.owner_tag), Some(100));
        assert_eq!(lo.owners.get(&key).map(|o| o.owner_tag), Some(100));
    }

    #[test]
    fn incoming_player_adopts_live_active_owner() {
        let (mut memory, block) = enemy_memory();
        let table = 0x1404_0000;
        let actor_va = 0x1400_5000;
        let _ = put_enemy(&mut memory, table, 1, actor_va, 526, 154, [19.0, 0.0, 38.0], 8, 8, 400.0);
        assert!(write_u32(&mut memory, 0x006C_EBA4 + 0x4C, ENM_VTABLE_SIG_4C));

        let mut enm = Enemies::default();
        enm.attach(&mut memory, block, true);
        let s = snap(0, 26, [12.0, 3.0, 50.5]);
        enm.sync_room(&s);

        let key = EnemyKey::Static { kind: 526, placement: 154, spawn: [19000, 0, 38000] };
        enm.receive_poses(
            200,
            50,
            0,
            26,
            &[EnemyPose { key, owner_epoch: 3, pos: [19.0, 0.0, 38.0], yaw: 0, anim: 1, flags: POSE_ACTIVE }],
        );
        let peer_hi = RoomPeer { sender_tag: 200, pos: [12.0, 3.0, 50.5], guard_yaw: None, alive: true, merged: false };
        let _ = enm.frame(&mut memory, &s, 100, true, false, &[peer_hi], None);
        assert_eq!(enm.owners.get(&key).map(|o| (o.owner_tag, o.epoch)), Some((200, 3)));
    }

    #[test]
    fn boss_kinds_and_active_boss_detection() {
        for (kind, name) in [(556, "Yuga"), (612, "Margomill"), (521, "Moldorm"), (583, "Gemesaur King"), (574, "Arrghus"), (541, "Knucklemaster"), (24, "Stalblind"), (503, "Dharkstare"), (554, "Zaganaga"), (584, "Grinexx"), (557, "Yuga-Ganon")] {
            assert!(is_boss_kind(kind));
            assert!(is_primary_boss_kind(kind));
            assert_eq!(boss_name(kind), Some(name));
        }
        assert!(is_boss_kind(22) && !is_primary_boss_kind(22) && boss_name(22) == Some("Stalblind"));
        assert!(!is_boss_kind(526) && boss_name(526).is_none());

        let (mut memory, block) = enemy_memory();
        let table = 0x1404_0000;
        let _ = put_enemy(&mut memory, table, 1, 0x1400_5000, 22, 1, [0.0, 0.0, 0.0], 10, 10, 400.0);
        let _ = put_enemy(&mut memory, table, 2, 0x1400_6000, 24, 2, [2.0, 0.0, 0.0], 20, 20, 400.0);
        assert!(write_u32(&mut memory, 0x006C_EBA4 + 0x4C, ENM_VTABLE_SIG_4C));
        let mut enm = Enemies::default();
        enm.attach(&mut memory, block, true);
        let _ = enm.frame(&mut memory, &snap(16, 4, [0.0, 0.0, 4.0]), 100, true, false, &[], None);
        assert_eq!(enm.active_boss(), Some(24));
    }
}
