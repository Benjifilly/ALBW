//! Remote held tools (all 23 non-sword/non-shield wrappers) and cosmetic
//! remote projectiles (bombs, arrows, hookshot + chain, boomerang, rod pillars,
//! tornado) rendered in the dedicated FRESCITM linear block.

use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};

use crate::albw_coop::{mesh_visible, read_f32s};
use crate::albw_native::{
    is_heap_ptr, read_f32, read_u32, read_u8, write_f32, write_u32, AlbwSnapshot,
};
use crate::Memory;

pub const COOP_ITEM_BLOCK: u32 = 0x007A_FF8C;
pub const HOOK_ITEM: u32 = 12;
pub const ITM_SIZE: u32 = 0x0010_0000;
pub const ITM_WIPE: usize = 0x3600;
pub const ITM_HEAP_OFF: u32 = 0x8000;
pub const ITM_MAGIC: [u8; 8] = *b"FRESCITM";
pub const ITM_NAME: &[u8] = b"fresc_item\0";
pub const ITM_VERSION_VAL: u32 = 1;

const ITM_VERSION: u32 = 0x0008;
const ITM_ENABLED: u32 = 0x000C;
const ITM_HOOK_HB: u32 = 0x0010;
const ITM_COURSE: u32 = 0x0014;
const ITM_STAGE: u32 = 0x0018;
const ITM_ACTIVE_COUNT: u32 = 0x0030;
const ITM_COUNTERS: u32 = 0x0040;
const ITM_EXP_HEAD: u32 = 0x0140;

const ITM_EXP_RING: u32 = 0x0200;
const ITM_EXP_CAP: u32 = 16;
const ITM_EXP_SIZE: u32 = 0x20;
const IEXP_SEQ: u32 = 0x00;
const IEXP_LV2: u32 = 0x0C;
const IEXP_POS: u32 = 0x10;

const ITM_ROWS_BASE: u32 = 0x0600;
pub const ITM_ROW_CAP: usize = 48;
const ITM_ROW_SIZE: u32 = 0x100;

const IR_WANTED: u32 = 0x00;
const IR_KEY: u32 = 0x04;
const IR_RESOURCE: u32 = 0x08;
const IR_ANIM_WRAPPER: u32 = 0x0C;
const IR_MESH_COUNT: u32 = 0x10;
const IR_MESH_MASK: u32 = 0x14;
const IR_MATRIX: u32 = 0x18;
const IR_SCALE: u32 = 0x48;
const IR_LEAN: u32 = 0x54;
const IR_BLINK_VALID: u32 = 0x58;
const IR_BLINK_INDEX: u32 = 0x5C;
const IR_BLINK_FRAME: u32 = 0x60;
const IR_BLINK_PREV: u32 = 0x64;
const IR_BLINK_RATE: u32 = 0x68;
const IR_BLINK_LEN: u32 = 0x6C;
const IR_LEASE: u32 = 0x70;
const IR_FLAME_WRAPPERS: u32 = 0x74;
const IR_FLAME_FRAMES: u32 = 0x80;

const ROW_LEASE: u32 = 30;
pub const MAX_HELD_TOOLS: usize = 4;
pub const MAX_PROJECTILES: usize = 12;
pub const MAX_CHAIN_LINKS: usize = 9;
const OFF_PLAYER_CARRY: u32 = 0x620;
const OWNED_HANDLE_GRACE: u32 = 15;

const PTR_WORLD_MGR: u32 = 0x0070_6E20;
const OFF_ACTOR_TABLE: u32 = 0x0003_DBC0;
const OFF_ACTOR_HANDLE: u32 = 0x2CC;
const OFF_ACTOR_PROFILE: u32 = 0x2D0;
const OFF_ACTOR_HIDING: u32 = 0x2D7;
const PROFILE_TABLE: u32 = 0x0072_7C28;

const G3D_VTABLE_A: u32 = 0x006E_BEF0;
const G3D_VTABLE_B: u32 = 0x006D_BB44;
const G3D_VTABLE_C: u32 = 0x006F_7DF0;
const VTABLE_BOMB_S: u32 = 0x006E_D19C;
const VTABLE_ARROW: u32 = 0x006E_D014;
const VTABLE_HOOK: u32 = 0x006C_D7E4;

pub const KIND_SAND_PILLAR: u16 = 25;
pub const KIND_ICE_ROD: u16 = 26;
pub const KIND_ICE_FLOOR: u16 = 27;
pub const KIND_ICICLE: u16 = 28;
pub const KIND_ICE_FLOATING: u16 = 29;
pub const KIND_ARROW: u16 = 35;
pub const KIND_HOOK: u16 = 39;
pub const KIND_POT_MINIGAME: u16 = 42;
pub const KIND_POT_LIGHT: u16 = 43;
pub const KIND_POT_SKULL: u16 = 44;
pub const KIND_FIRE_PILLAR: u16 = 46;
pub const KIND_FIRE_BALL: u16 = 47;
pub const KIND_SHOCK_WAVE: u16 = 48;
pub const KIND_TORNADO: u16 = 49;
pub const KIND_SAND_ROD: u16 = 50;
pub const KIND_SAND_NEEDLE: u16 = 51;
pub const KIND_SWORD_BEAM: u16 = 52;
pub const KIND_BOOMERANG_A: u16 = 53;
pub const KIND_BOOMERANG_B: u16 = 54;
pub const KIND_BOOMERANG_C: u16 = 55;
pub const KIND_ICE_BLOCK: u16 = 56;
pub const KIND_GRASS_LIFT: u16 = 57;
pub const KIND_GRASS_LIFT_DARK: u16 = 58;
pub const KIND_ROCK_S: u16 = 59;
pub const KIND_ROCK_L: u16 = 60;
pub const KIND_ROCK_S_DARK: u16 = 61;
pub const KIND_ROCK_L_DARK: u16 = 62;
pub const KIND_POT_SHOP: u16 = 86;
pub const KIND_POT_MAGIC: u16 = 95;
pub const KIND_POT_MAGIC_S: u16 = 96;
pub const KIND_BOMB_S: u16 = 110;
pub const KIND_BOMB_ICE: u16 = 111;
pub const KIND_BOMB_L: u16 = 112;
pub const KIND_KOKKO: u16 = 113;
pub const KIND_HONEKKO: u16 = 114;
pub const KIND_FLAT_LIGHT_ARROW: u16 = 143;
const KIND_LAWN: u16 = 319;

pub fn is_carryable_kind(kind: u16) -> bool {
    matches!(
        kind,
        KIND_POT_MINIGAME
            | KIND_POT_LIGHT
            | KIND_POT_SKULL
            | KIND_GRASS_LIFT
            | KIND_GRASS_LIFT_DARK
            | KIND_ROCK_S
            | KIND_ROCK_L
            | KIND_ROCK_S_DARK
            | KIND_ROCK_L_DARK
            | KIND_POT_SHOP
            | KIND_POT_MAGIC
            | KIND_POT_MAGIC_S
            | KIND_KOKKO
            | KIND_HONEKKO
    )
}

fn is_eflk_only_projectile(kind: u16) -> bool {
    matches!(
        kind,
        KIND_ICE_ROD | KIND_FIRE_BALL | KIND_SHOCK_WAVE | KIND_SAND_ROD | KIND_SAND_NEEDLE | KIND_SWORD_BEAM
    )
}

fn is_projectile_kind(kind: u16) -> bool {
    matches!(
        kind,
        KIND_SAND_PILLAR
            | KIND_ICE_FLOOR
            | KIND_ICICLE
            | KIND_ICE_FLOATING
            | KIND_ARROW
            | KIND_HOOK
            | KIND_FIRE_PILLAR
            | KIND_TORNADO
            | KIND_BOOMERANG_A
            | KIND_BOOMERANG_B
            | KIND_BOOMERANG_C
            | KIND_ICE_BLOCK
            | KIND_BOMB_S
            | KIND_BOMB_ICE
            | KIND_BOMB_L
            | KIND_FLAT_LIGHT_ARROW
    )
}

const _: () = assert!(crate::albw_prog::COOP_PROG_BLOCK + 4 <= COOP_ITEM_BLOCK);
const _: () = assert!(COOP_ITEM_BLOCK + 4 <= 0x007A_FF90);
const _: () = assert!(ITM_EXP_RING + ITM_EXP_CAP * ITM_EXP_SIZE <= ITM_ROWS_BASE);
const _: () = assert!(ITM_ROWS_BASE + (ITM_ROW_CAP as u32) * ITM_ROW_SIZE <= ITM_WIPE as u32);
const _: () = assert!(ITM_WIPE as u32 <= ITM_HEAP_OFF && ITM_HEAP_OFF < ITM_SIZE);

pub fn enabled() -> bool {
    std::env::var_os("FRESC_ITEM").is_none_or(|v| v != "0" && !v.is_empty())
}

#[derive(Clone, Copy)]
struct ToolSpec {
    slot: u8,
    vtable: u32,
    name: &'static str,
    meshes: u8,
}

const TOOL_SPECS: &[ToolSpec] = &[
    ToolSpec { slot: 1, vtable: 0x006E_88C4, name: "RodFire", meshes: 1 },
    ToolSpec { slot: 2, vtable: 0x006E_8914, name: "RodSand", meshes: 2 },
    ToolSpec { slot: 3, vtable: 0x006E_7FC0, name: "RodIce", meshes: 2 },
    ToolSpec { slot: 4, vtable: 0x006E_495C, name: "Bow", meshes: 1 },
    ToolSpec { slot: 5, vtable: 0x006E_6CA0, name: "Arrow", meshes: 1 },
    ToolSpec { slot: 6, vtable: 0x006E_7F98, name: "Hammer", meshes: 1 },
    ToolSpec { slot: 7, vtable: 0x006E_893C, name: "Tornado", meshes: 1 },
    ToolSpec { slot: 8, vtable: 0x006E_8F7C, name: "Shooter", meshes: 2 },
    ToolSpec { slot: 9, vtable: 0x006E_9904, name: "Boomerang", meshes: 1 },
    ToolSpec { slot: 11, vtable: 0x006E_9954, name: "Kandelaar", meshes: 1 },
    ToolSpec { slot: 12, vtable: 0x006E_992C, name: "Net", meshes: 2 },
    ToolSpec { slot: 13, vtable: 0x006E_7F48, name: "Bottle", meshes: 2 },
    ToolSpec { slot: 14, vtable: 0x006E_58B8, name: "Bell", meshes: 1 },
    ToolSpec { slot: 15, vtable: 0x006E_A6D8, name: "HintGlasses", meshes: 1 },
    ToolSpec { slot: 16, vtable: 0x006E_9DD4, name: "FruitEscape", meshes: 1 },
    ToolSpec { slot: 17, vtable: 0x006E_AA68, name: "FruitStop", meshes: 1 },
    ToolSpec { slot: 18, vtable: 0x006E_A700, name: "FinR", meshes: 1 },
    ToolSpec { slot: 19, vtable: 0x006E_A700, name: "FinL", meshes: 1 },
    ToolSpec { slot: 20, vtable: 0x006E_88EC, name: "Package", meshes: 1 },
    ToolSpec { slot: 21, vtable: 0x006E_6C78, name: "AppleRed", meshes: 1 },
    ToolSpec { slot: 22, vtable: 0x006E_6C78, name: "AppleGreen", meshes: 1 },
    ToolSpec { slot: 23, vtable: 0x006E_6CC8, name: "Paper", meshes: 1 },
    ToolSpec { slot: 24, vtable: 0x006E_7F70, name: "Branch", meshes: 1 },
];

fn tool_spec(slot: u8) -> Option<&'static ToolSpec> {
    TOOL_SPECS.iter().find(|s| s.slot == slot)
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct HeldTool {
    pub slot: u8,
    pub mesh_mask: u8,
    pub matrix: [f32; 12],
    pub scale: [f32; 3],
}

impl HeldTool {
    pub fn sane(&self) -> bool {
        let Some(spec) = tool_spec(self.slot) else {
            return false;
        };
        let valid_bits = (1u8 << spec.meshes) - 1;
        (self.mesh_mask & !valid_bits) == 0 && transform_sane(&self.matrix, &self.scale, 16.0)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct BlinkPhase {
    pub index: u8,
    pub frame: f32,
    pub previous: f32,
    pub rate: f32,
    pub length: f32,
}

impl BlinkPhase {
    pub fn sane(&self) -> bool {
        self.index <= 15
            && [self.frame, self.previous, self.length].iter().all(|v| v.is_finite() && (-1.0..=10_000.0).contains(v))
            && self.rate.is_finite()
            && (-32.0..=32.0).contains(&self.rate)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ChainLink {
    pub matrix: [f32; 12],
    pub scale: [f32; 3],
}

impl ChainLink {
    pub fn sane(&self) -> bool {
        transform_sane(&self.matrix, &self.scale, 64.0)
    }
}

/// Independent clocks on the fire pillar actor. A fade at frame zero is
/// opaque, which also resets a pooled model after an earlier cast.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct FlamePhase {
    pub spin: f32,
    pub scroll: f32,
    pub fade: f32,
}

impl FlamePhase {
    fn sane(self) -> bool {
        (0.0..=60.0).contains(&self.spin)
            && (0.0..=600.0).contains(&self.scroll)
            && (0.0..=60.0).contains(&self.fade)
    }

    fn interpolate(self, next: Self, t: f32) -> Self {
        let cycle = |a: f32, b: f32, period: f32| {
            let delta = if a - b > period * 0.5 { b + period - a } else { b - a };
            (a + delta * t).rem_euclid(period)
        };
        Self {
            spin: cycle(self.spin, next.spin, 60.0),
            scroll: cycle(self.scroll, next.scroll, 600.0),
            fade: self.fade + (next.fade - self.fade) * t,
        }
    }
}

fn read_flame(memory: &mut Memory, actor: u32) -> Option<FlamePhase> {
    let mut track = |offset| {
        let anim = read_u32(memory, actor + offset)?;
        read_blink(memory, anim).map(|phase| phase.frame)
    };
    let phase = FlamePhase { spin: track(0x440)?, scroll: track(0x438)?, fade: track(0x43C).unwrap_or(0.0) };
    phase.sane().then_some(phase)
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProjectilePose {
    pub serial: u32,
    pub kind: u16,
    pub variant: u8,
    pub mesh_mask: u8,
    pub lean: f32,
    pub matrix: [f32; 12],
    pub scale: [f32; 3],
    pub blink: Option<BlinkPhase>,
    #[serde(skip)] // optional packet trailer, see Packet::encode
    pub flame: Option<FlamePhase>,
    pub chain: Vec<ChainLink>,
}

impl ProjectilePose {
    pub fn sane(&self) -> bool {
        self.serial != 0
            && projectile_variant_name(self.kind, self.variant).is_some()
            && self.lean.is_finite()
            && (0.0..=2.0).contains(&self.lean)
            && transform_sane(&self.matrix, &self.scale, 64.0)
            && self.flame.is_none_or(|f| self.kind == KIND_FIRE_PILLAR && f.sane())
            && self.blink.is_none_or(|b| self.kind == KIND_BOMB_S && b.sane())
            && (self.chain.is_empty() || (self.kind == KIND_HOOK && self.chain.len() <= MAX_CHAIN_LINKS && self.chain.iter().all(ChainLink::sane)))
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BombExplosion {
    pub pos: [f32; 3],
    pub lv2: bool,
}

#[derive(Default, Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct ItemCounters {
    pub built: u32,
    pub drawn: u32,
    pub hidden: u32,
    pub destroyed: u32,
    pub explosions_cap: u32,
    pub heap_resets: u32,
    pub failed: u32,
    pub renderer_full: u32,
}

#[derive(Clone, Debug, Serialize)]
pub struct ItemProbe {
    pub attached: bool,
    pub enabled: bool,
    pub hook_hb: u32,
    pub active_rows: u32,
    pub local_tools: Vec<u8>,
    pub local_projectiles: Vec<u16>,
    pub local_carried: Option<(u16, String)>,
    pub counters: ItemCounters,
}

fn transform_sane(matrix: &[f32; 12], scale: &[f32; 3], rot_bound: f32) -> bool {
    matrix.iter().enumerate().all(|(i, v)| v.is_finite() && v.abs() <= if i % 4 == 3 { 1e6 } else { rot_bound })
        && scale.iter().all(|v| v.is_finite() && (0.0..=16.0).contains(v))
}

fn projectile_variant_name(kind: u16, variant: u8) -> Option<&'static str> {
    match (kind, variant) {
        (KIND_BOMB_S, 0) => Some("BombS"),
        (KIND_BOMB_S, 1) => Some("BombR"),
        (KIND_BOMB_S, 3) => Some("BombM"),
        (KIND_BOMB_ICE, 0) => Some("IceS"),
        (KIND_BOMB_ICE, 1) => Some("BombIce"),
        (KIND_BOMB_L, 0) => Some("BombL"),
        (KIND_ARROW, 0) => Some("Arrow"),
        (KIND_FLAT_LIGHT_ARROW, 0) => Some("Arrow"),
        (KIND_FLAT_LIGHT_ARROW, 1) => Some("LightArrow"),
        (KIND_HOOK, 0) => Some("Hook"),
        (KIND_BOOMERANG_A | KIND_BOOMERANG_B | KIND_BOOMERANG_C, 0) => Some("Boomerang"),
        (KIND_SAND_PILLAR, 0) => Some("SandPillar"),
        (KIND_SAND_PILLAR, 1) => Some("SandPillarHalf"),
        (KIND_ICE_FLOOR, 0) => Some("LaveGround"),
        (KIND_ICICLE | KIND_ICE_FLOATING, 0) => Some("Icicle"),
        (KIND_ICE_BLOCK, 0) => Some("IceS"),
        (KIND_FIRE_PILLAR, 0) => Some("EfFlamePillar"),
        (KIND_FIRE_PILLAR, 1) => Some("EfFlamePillarLv1"),
        (KIND_FIRE_PILLAR, 2) => Some("EfFlamePillarLv2"),
        (KIND_TORNADO, 0) => Some("Ef_Tornado"),
        (KIND_POT_LIGHT | KIND_POT_MINIGAME | KIND_POT_SHOP | KIND_POT_MAGIC | KIND_POT_MAGIC_S, 0) => Some("PotLight"),
        (KIND_POT_LIGHT | KIND_POT_MINIGAME, 1) => Some("PotDark"),
        (KIND_POT_SKULL, 0) | (KIND_POT_MINIGAME, 2) => Some("PotSkull"),
        (KIND_POT_SHOP, 1) => Some("PotShop"),
        (KIND_POT_MAGIC, 1) => Some("PotMagic"),
        (KIND_POT_MAGIC_S, 1) => Some("PotMagicS"),
        (KIND_GRASS_LIFT, 0) => Some("GrassLight"),
        (KIND_GRASS_LIFT, 1) => Some("LawnLight"),
        (KIND_GRASS_LIFT_DARK, 0) => Some("GrassDark"),
        (KIND_GRASS_LIFT_DARK, 1) => Some("LawnDark"),
        (KIND_ROCK_S, 0) => Some("RockSLight"),
        (KIND_ROCK_L, 0) => Some("RockLLight"),
        (KIND_ROCK_S_DARK, 0) => Some("RockSDark"),
        (KIND_ROCK_L_DARK, 0) => Some("RockLDark"),
        (KIND_KOKKO, 0) => Some("Kokko"),
        (KIND_KOKKO, 1) => Some("KokkoWhite"),
        (KIND_KOKKO, 2) => Some("KokkoBlack"),
        (KIND_HONEKKO, 0) => Some("Honekko"),
        _ => None,
    }
}

fn variant_from_name(kind: u16, name: &str) -> Option<u8> {
    match (kind, name) {
        (KIND_BOMB_S, "BombS") => Some(0),
        (KIND_BOMB_S, "BombR") => Some(1),
        (KIND_BOMB_S, "BombM") => Some(3),
        (KIND_BOMB_ICE, "IceS") => Some(0),
        (KIND_BOMB_ICE, "BombIce") => Some(1),
        (KIND_BOMB_L, "BombL") => Some(0),
        (KIND_ARROW, "Arrow") => Some(0),
        (KIND_FLAT_LIGHT_ARROW, "Arrow") => Some(0),
        (KIND_FLAT_LIGHT_ARROW, "LightArrow") => Some(1),
        (KIND_HOOK, "Hook") => Some(0),
        (KIND_BOOMERANG_A | KIND_BOOMERANG_B | KIND_BOOMERANG_C, "Boomerang") => Some(0),
        (KIND_SAND_PILLAR, "SandPillar") => Some(0),
        (KIND_SAND_PILLAR, "SandPillarHalf") => Some(1),
        (KIND_ICE_FLOOR, "LaveGround") => Some(0),
        (KIND_ICICLE | KIND_ICE_FLOATING, "Icicle") => Some(0),
        (KIND_ICE_BLOCK, "IceS") => Some(0),
        (KIND_FIRE_PILLAR, "EfFlamePillar") => Some(0),
        (KIND_FIRE_PILLAR, "EfFlamePillarLv1") => Some(1),
        (KIND_FIRE_PILLAR, "EfFlamePillarLv2") => Some(2),
        (KIND_TORNADO, "Ef_Tornado") => Some(0),
        (KIND_POT_LIGHT | KIND_POT_MINIGAME | KIND_POT_SHOP | KIND_POT_MAGIC | KIND_POT_MAGIC_S, "PotLight") => Some(0),
        (KIND_POT_LIGHT | KIND_POT_MINIGAME, "PotDark") => Some(1),
        (KIND_POT_SKULL, "PotSkull") => Some(0),
        (KIND_POT_MINIGAME, "PotSkull") => Some(2),
        (KIND_POT_SHOP, "PotShop") => Some(1),
        (KIND_POT_MAGIC, "PotMagic") => Some(1),
        (KIND_POT_MAGIC_S, "PotMagicS") => Some(1),
        (KIND_GRASS_LIFT, "GrassLight") => Some(0),
        (KIND_GRASS_LIFT, "LawnLight") => Some(1),
        (KIND_GRASS_LIFT_DARK, "GrassDark") => Some(0),
        (KIND_GRASS_LIFT_DARK, "LawnDark") => Some(1),
        (KIND_ROCK_S, "RockSLight") => Some(0),
        (KIND_ROCK_L, "RockLLight") => Some(0),
        (KIND_ROCK_S_DARK, "RockSDark") => Some(0),
        (KIND_ROCK_L_DARK, "RockLDark") => Some(0),
        (KIND_KOKKO, "Kokko") => Some(0),
        (KIND_KOKKO, "KokkoWhite") => Some(1),
        (KIND_KOKKO, "KokkoBlack") => Some(2),
        (KIND_HONEKKO, "Honekko") => Some(0),
        _ => None,
    }
}

fn bch_resource_name(memory: &mut Memory, resource: u32) -> Option<String> {
    if !is_heap_ptr(resource) {
        return None;
    }
    let raw = read_u32(memory, resource + 8).filter(|&p| is_heap_ptr(p))?;
    let name_ptr = read_u32(memory, raw + 0x84)?;
    if !(0x0800_0000..0x1F00_0000 - 24).contains(&name_ptr) {
        return None;
    }
    let mut text = [0u8; 24];
    memory.read_bytes(name_ptr, &mut text);
    let end = text.iter().position(|&b| b == 0).unwrap_or(text.len());
    std::str::from_utf8(&text[..end]).ok().map(str::to_owned)
}

fn valid_g3d_resource(memory: &mut Memory, resource: u32, expected: &str) -> bool {
    if !is_heap_ptr(resource) || bch_resource_name(memory, resource).as_deref() != Some(expected) {
        return false;
    }
    let Some(raw) = read_u32(memory, resource + 8).filter(|&p| is_heap_ptr(p)) else {
        return false;
    };
    if !matches!(read_u8(memory, raw), Some(0 | 2)) {
        return false;
    }
    (0..4u32).all(|i| read_u32(memory, resource + 0x4C + i * 4).is_some_and(|sz| sz <= 0x20000))
}

fn read_blink(memory: &mut Memory, anim: u32) -> Option<BlinkPhase> {
    if !is_heap_ptr(anim) || read_u32(memory, anim + 0x0C)? != 1 {
        return None;
    }
    let active = read_u32(memory, anim + 0x14).filter(|&p| is_heap_ptr(p))?;
    let index = read_u32(memory, active)?;
    if index > 15 {
        return None;
    }
    let vals = read_f32s::<4>(memory, active + 8)?;
    let blink = BlinkPhase {
        index: index as u8,
        frame: vals[0],
        previous: vals[1],
        rate: vals[2],
        length: vals[3],
    };
    (blink.sane() && blink.frame.max(blink.previous) <= blink.length.max(1.0) + 1.0).then_some(blink)
}

fn read_hook_chain(memory: &mut Memory, actor: u32) -> Vec<ChainLink> {
    let Some(arr) = read_u32(memory, actor + 0x52C).filter(|&p| is_heap_ptr(p)) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for i in 0..MAX_CHAIN_LINKS {
        let Some(link) = read_u32(memory, arr + i as u32 * 4).filter(|&p| is_heap_ptr(p)) else {
            continue;
        };
        if !matches!(read_u32(memory, link), Some(G3D_VTABLE_A | G3D_VTABLE_B)) {
            continue;
        }
        if read_u8(memory, link + 0x30) != Some(1) {
            continue;
        }
        let Some(res) = read_u32(memory, link + 0x50) else {
            continue;
        };
        if bch_resource_name(memory, res).as_deref() != Some("Chain") {
            continue;
        }
        let (Some(scale), Some(matrix)) = (read_f32s::<3>(memory, link + 0x74), read_f32s::<12>(memory, link + 0x80)) else {
            continue;
        };
        let cl = ChainLink { matrix, scale };
        if cl.sane() {
            out.push(cl);
        }
    }
    out
}

pub fn read_held_tools(memory: &mut Memory, player: u32) -> Vec<HeldTool> {
    if !is_heap_ptr(player) {
        return Vec::new();
    }
    let mut out = Vec::new();
    for spec in TOOL_SPECS {
        if out.len() >= MAX_HELD_TOOLS {
            break;
        }
        let Some(wrapper) = read_u32(memory, player + 0x630 + spec.slot as u32 * 4).filter(|&p| is_heap_ptr(p)) else {
            continue;
        };
        if read_u32(memory, wrapper) != Some(spec.vtable) {
            continue;
        }
        let Some(root) = read_u32(memory, wrapper + 4).filter(|&p| is_heap_ptr(p)) else {
            continue;
        };
        if read_u32(memory, root) != Some(G3D_VTABLE_A) || read_u8(memory, root + 0x30) != Some(1) {
            continue;
        }
        let Some(resource) = read_u32(memory, root + 0x50) else {
            continue;
        };
        if bch_resource_name(memory, resource).as_deref() != Some(spec.name) {
            continue;
        }
        let (Some(scale), Some(matrix)) = (read_f32s::<3>(memory, root + 0x74), read_f32s::<12>(memory, root + 0x80)) else {
            continue;
        };
        let mut mask = 0u8;
        for m in 0..spec.meshes {
            if mesh_visible(memory, root, m as u32).unwrap_or(true) {
                mask |= 1 << m;
            }
        }
        if mask == 0 {
            continue;
        }
        let tool = HeldTool { slot: spec.slot, mesh_mask: mask, matrix, scale };
        if tool.sane() {
            out.push(tool);
        }
    }
    out
}

fn resolve_local_tool(memory: &mut Memory, player: u32, slot: u8) -> Option<(u32, u8)> {
    let spec = tool_spec(slot)?;
    let wrapper = read_u32(memory, player + 0x630 + slot as u32 * 4).filter(|&p| is_heap_ptr(p))?;
    if read_u32(memory, wrapper) != Some(spec.vtable) {
        return None;
    }
    let root = read_u32(memory, wrapper + 4).filter(|&p| is_heap_ptr(p))?;
    if read_u32(memory, root) != Some(G3D_VTABLE_A) {
        return None;
    }
    let resource = read_u32(memory, root + 0x50)?;
    valid_g3d_resource(memory, resource, spec.name).then_some((resource, spec.meshes))
}

fn resolve_profile_resource(memory: &mut Memory, kind: u16, group_idx: u32, table_idx: u32, expected: &str, want_anim: bool) -> Option<(u32, u32)> {
    let profile = read_u32(memory, PROFILE_TABLE + kind as u32 * 4)?;
    if !(0x0010_0000..0x007B_0000).contains(&profile) || (profile & 3) != 0 || read_u32(memory, profile + 8) != Some(kind as u32) {
        return None;
    }
    let group = read_u32(memory, profile + 0x1C8 + group_idx * 4).filter(|&p| is_heap_ptr(p))?;
    let count = read_u32(memory, group + 0xC8)?;
    let table = read_u32(memory, group + 0xD0).filter(|&p| is_heap_ptr(p))?;
    if table_idx >= count || count > 8 {
        return None;
    }
    let resource = read_u32(memory, table + table_idx * 4)?;
    if !valid_g3d_resource(memory, resource, expected) {
        return None;
    }
    let mut anim_wrap = 0u32;
    if want_anim {
        let acnt = read_u32(memory, group + 0xD4).unwrap_or(0);
        let atbl = read_u32(memory, group + 0xDC).unwrap_or(0);
        if (1..=4).contains(&acnt) && is_heap_ptr(atbl) {
            if let Some(w) = read_u32(memory, atbl).filter(|&p| is_heap_ptr(p)) {
                let raw = read_u32(memory, w).unwrap_or(0);
                let bound = read_u32(memory, w + 4).unwrap_or(0);
                if is_heap_ptr(raw) && bound == resource {
                    anim_wrap = w;
                }
            }
        }
    }
    Some((resource, anim_wrap))
}

fn resolve_hook_archive_resource(memory: &mut Memory, player: u32, expected: &str) -> Option<u32> {
    let (shooter_res, _) = resolve_local_tool(memory, player, 8)?;
    if shooter_res < 0x0800_0040 {
        return None;
    }
    let mut words = [0u32; 16];
    for (i, w) in words.iter_mut().enumerate() {
        *w = read_u32(memory, shooter_res - 0x40 + i as u32 * 4)?;
    }
    let pos = words.iter().position(|&w| w == shooter_res)?;
    for &cand in &words[pos + 1..(pos + 4).min(words.len())] {
        if valid_g3d_resource(memory, cand, expected) {
            return Some(cand);
        }
    }
    None
}

fn resolve_profile_resource_any(memory: &mut Memory, kind: u16, expected: &str, want_anim: bool) -> Option<(u32, u32)> {
    let profile = read_u32(memory, PROFILE_TABLE + kind as u32 * 4)?;
    if !(0x0010_0000..0x007B_0000).contains(&profile) || (profile & 3) != 0 || read_u32(memory, profile + 8) != Some(kind as u32) {
        return None;
    }
    for group_idx in 0..8u32 {
        let Some(group) = read_u32(memory, profile + 0x1C8 + group_idx * 4).filter(|&p| is_heap_ptr(p)) else {
            continue;
        };
        let Some(count) = read_u32(memory, group + 0xC8).filter(|&c| (1..=8).contains(&c)) else {
            continue;
        };
        for table_idx in 0..count {
            if let Some(res) = resolve_profile_resource(memory, kind, group_idx, table_idx, expected, want_anim) {
                return Some(res);
            }
        }
    }
    None
}

fn resolve_live_actor_resource(memory: &mut Memory, kind: u16, expected: &str) -> Option<u32> {
    let wm = read_u32(memory, PTR_WORLD_MGR).filter(|&p| is_heap_ptr(p))?;
    let (table, end) = (read_u32(memory, wm + OFF_ACTOR_TABLE)?, read_u32(memory, wm + OFF_ACTOR_TABLE + 8)?);
    if !is_heap_ptr(table) || end <= table || end - table > 4096 * 4 {
        return None;
    }
    let count = ((end - table) / 4) as usize;
    for idx in 0..count {
        let Some(actor) = read_u32(memory, table + idx as u32 * 4).filter(|&p| is_heap_ptr(p)) else {
            continue;
        };
        let Some(profile) = read_u32(memory, actor + OFF_ACTOR_PROFILE) else {
            continue;
        };
        if !((0x0010_0000..0x007B_0000).contains(&profile) || is_heap_ptr(profile)) {
            continue;
        }
        if read_u32(memory, profile + 8) != Some(kind as u32) {
            continue;
        }
        for off in (0x400..=0x640u32).step_by(4) {
            let Some(cand) = read_u32(memory, actor + off).filter(|&p| is_heap_ptr(p) && (p & 3) == 0) else {
                continue;
            };
            if !matches!(read_u32(memory, cand), Some(G3D_VTABLE_A | G3D_VTABLE_B | G3D_VTABLE_C)) {
                continue;
            }
            if let Some(res) = read_u32(memory, cand + 0x50).filter(|&r| valid_g3d_resource(memory, r, expected)) {
                return Some(res);
            }
        }
    }
    None
}

/// The archive initially binds all tracks to the base resource. The native
/// binder retargets the skeleton to its variant on first use (including a
/// local cast). Never take resource pointers from peers.
fn flame_wrappers(memory: &mut Memory, variant: u8, resource: u32) -> Option<[u32; 3]> {
    if variant > 2 {
        return None;
    }
    let profile = read_u32(memory, PROFILE_TABLE + KIND_FIRE_PILLAR as u32 * 4)?;
    let group = read_u32(memory, profile + 0x1C8).filter(|&p| is_heap_ptr(p))?;
    let models = read_u32(memory, group + 0xD0).filter(|&p| is_heap_ptr(p))?;
    let base = read_u32(memory, models)?;
    if read_u32(memory, group + 0xC8)? != 3 || read_u32(memory, group + 0xD4)? != 7
        || read_u32(memory, models + variant as u32 * 4)? != resource
        || !valid_g3d_resource(memory, base, "EfFlamePillar")
    {
        return None;
    }
    let table = read_u32(memory, group + 0xDC).filter(|&p| is_heap_ptr(p))?;
    let mut wrappers = [0; 3];
    for (out, (index, length)) in wrappers.iter_mut().zip([(variant, 60.0), (3 + variant, 600.0), (6, 60.0)]) {
        let wrapper = read_u32(memory, table + index as u32 * 4).filter(|&p| is_heap_ptr(p))?;
        let raw = read_u32(memory, wrapper).filter(|&p| is_heap_ptr(p))?;
        let bound = read_u32(memory, wrapper + 4)?;
        if (bound != base && bound != resource) || read_f32(memory, raw + 8)? != length {
            return None;
        }
        *out = wrapper;
    }
    Some(wrappers)
}

fn resolve_projectile_resource(memory: &mut Memory, player: u32, kind: u16, variant: u8) -> Option<(u32, u32)> {
    let name = projectile_variant_name(kind, variant)?;
    match kind {
        KIND_BOMB_S => resolve_profile_resource(memory, kind, variant as u32, 0, name, true),
        KIND_BOMB_ICE => resolve_profile_resource_any(memory, kind, name, false)
            .or_else(|| resolve_profile_resource_any(memory, KIND_ICE_BLOCK, "IceS", false)),
        KIND_BOMB_L => resolve_profile_resource(memory, kind, 0, 0, name, false),
        KIND_ARROW => resolve_local_tool(memory, player, 5).map(|(r, _)| (r, 0)),
        KIND_FLAT_LIGHT_ARROW => resolve_profile_resource_any(memory, kind, name, false)
            .or_else(|| resolve_local_tool(memory, player, 5).map(|(r, _)| (r, 0))),
        KIND_HOOK => resolve_hook_archive_resource(memory, player, "Hook").map(|r| (r, 0)),
        KIND_BOOMERANG_A | KIND_BOOMERANG_B | KIND_BOOMERANG_C => resolve_local_tool(memory, player, 9).map(|(r, _)| (r, 0)),
        KIND_SAND_PILLAR => resolve_profile_resource(memory, kind, variant as u32, 0, name, false),
        KIND_ICE_FLOOR | KIND_ICICLE | KIND_ICE_FLOATING | KIND_ICE_BLOCK | KIND_TORNADO => {
            resolve_profile_resource_any(memory, kind, name, false)
        }
        KIND_FIRE_PILLAR => resolve_profile_resource(memory, kind, 0, variant as u32, name, false),
        KIND_GRASS_LIFT => resolve_profile_resource_any(memory, kind, name, false)
            .or_else(|| (variant == 1).then(|| resolve_profile_resource_any(memory, KIND_LAWN, "LawnLight", false)).flatten())
            .or_else(|| resolve_live_actor_resource(memory, kind, name).map(|r| (r, 0))),
        KIND_GRASS_LIFT_DARK => resolve_profile_resource_any(memory, kind, name, false)
            .or_else(|| resolve_live_actor_resource(memory, kind, name).map(|r| (r, 0))),
        KIND_POT_LIGHT | KIND_POT_SKULL | KIND_POT_MINIGAME | KIND_POT_SHOP | KIND_POT_MAGIC | KIND_POT_MAGIC_S => {
            resolve_profile_resource_any(memory, kind, name, false)
                .or_else(|| resolve_profile_resource_any(memory, KIND_POT_LIGHT, name, false))
                .or_else(|| resolve_profile_resource_any(memory, KIND_POT_SKULL, name, false))
                .or_else(|| resolve_live_actor_resource(memory, kind, name).map(|r| (r, 0)))
        }
        KIND_ROCK_S | KIND_ROCK_L | KIND_ROCK_S_DARK | KIND_ROCK_L_DARK | KIND_KOKKO | KIND_HONEKKO => {
            resolve_profile_resource_any(memory, kind, name, false)
                .or_else(|| resolve_live_actor_resource(memory, kind, name).map(|r| (r, 0)))
        }
        _ => None,
    }
}

fn find_actor_any_g3d(memory: &mut Memory, actor: u32) -> Option<(u32, String)> {
    for off in (0x400..=0x640u32).step_by(4) {
        let Some(cand) = read_u32(memory, actor + off).filter(|&p| is_heap_ptr(p) && (p & 3) == 0) else {
            continue;
        };
        if !matches!(read_u32(memory, cand), Some(G3D_VTABLE_A | G3D_VTABLE_B | G3D_VTABLE_C)) {
            continue;
        }
        let Some(res) = read_u32(memory, cand + 0x50) else {
            continue;
        };
        if let Some(name) = bch_resource_name(memory, res) {
            return Some((cand, name));
        }
    }
    None
}

fn find_actor_g3d(memory: &mut Memory, actor: u32, kind: u16) -> Option<(u32, u8)> {
    match kind {
        KIND_BOMB_S => {
            if read_u32(memory, actor) != Some(VTABLE_BOMB_S) {
                return None;
            }
            let root = read_u32(memory, actor + 0x4F4).filter(|&p| is_heap_ptr(p))?;
            if read_u32(memory, root) != Some(G3D_VTABLE_B) {
                return None;
            }
            let res = read_u32(memory, root + 0x50)?;
            let name = bch_resource_name(memory, res)?;
            Some((root, variant_from_name(kind, &name)?))
        }
        KIND_ARROW => {
            if read_u32(memory, actor) != Some(VTABLE_ARROW) {
                return None;
            }
            let root = read_u32(memory, actor + 0x454).filter(|&p| is_heap_ptr(p))?;
            if read_u32(memory, root) != Some(G3D_VTABLE_B) {
                return None;
            }
            let res = read_u32(memory, root + 0x50)?;
            let name = bch_resource_name(memory, res)?;
            Some((root, variant_from_name(kind, &name)?))
        }
        KIND_HOOK => {
            if read_u32(memory, actor) != Some(VTABLE_HOOK) {
                return None;
            }
            let root = read_u32(memory, actor + 0x528).filter(|&p| is_heap_ptr(p))?;
            if read_u32(memory, root) != Some(G3D_VTABLE_A) {
                return None;
            }
            let res = read_u32(memory, root + 0x50)?;
            let name = bch_resource_name(memory, res)?;
            Some((root, variant_from_name(kind, &name)?))
        }
        _ if is_projectile_kind(kind) || is_carryable_kind(kind) => {
            for off in (0x400..=0x640u32).step_by(4) {
                let Some(cand) = read_u32(memory, actor + off).filter(|&p| is_heap_ptr(p) && (p & 3) == 0) else {
                    continue;
                };
                if !matches!(read_u32(memory, cand), Some(G3D_VTABLE_A | G3D_VTABLE_B | G3D_VTABLE_C)) {
                    continue;
                }
                let Some(res) = read_u32(memory, cand + 0x50) else {
                    continue;
                };
                let Some(name) = bch_resource_name(memory, res) else {
                    continue;
                };
                if let Some(variant) = variant_from_name(kind, &name) {
                    return Some((cand, variant));
                }
            }
            None
        }
        _ => None,
    }
}

struct RowReq {
    logical_key: (u32, u32),
    row_key: u32,
    resource: u32,
    anim_wrapper: u32,
    mesh_count: u32,
    mesh_mask: u32,
    matrix: [f32; 12],
    scale: [f32; 3],
    lean: f32,
    blink: Option<BlinkPhase>,
    flame: Option<([u32; 3], FlamePhase)>,
}

#[derive(Default)]
pub struct Items {
    block: u32,
    room: Option<(u8, u32)>,
    exp_seq: u32,
    next_serial: u32,
    frame_tick: u32,
    actor_serials: HashMap<(u32, u32), u32>,
    owned_actors: HashMap<(u32, u32), bool>,
    carried_handles: HashSet<u32>,
    recent_owned_handles: HashMap<u32, u32>,
    slot_for_key: HashMap<(u32, u32), usize>,
    pub local_tools: Vec<HeldTool>,
    pub local_projectiles: Vec<ProjectilePose>,
    pub local_carried: Option<(u16, String)>,
    pub counters: ItemCounters,
}

impl Items {
    pub fn attach(&mut self, memory: &mut Memory, block: u32, reset: bool) {
        if reset || self.block != block {
            self.block = block;
            let _ = write_u32(memory, block + ITM_VERSION, ITM_VERSION_VAL);
            let _ = write_u32(memory, block + ITM_ENABLED, u32::from(enabled()));
            self.exp_seq = read_u32(memory, block + ITM_EXP_HEAD).unwrap_or(0);
            self.slot_for_key.clear();
        }
    }

    pub fn attached(&self) -> bool {
        self.block != 0
    }

    pub fn stop(&mut self, memory: &mut Memory) {
        if self.block != 0 {
            let _ = write_u32(memory, self.block + ITM_ENABLED, 0);
            for i in 0..ITM_ROW_CAP {
                let _ = write_u32(memory, self.block + ITM_ROWS_BASE + i as u32 * ITM_ROW_SIZE + IR_WANTED, 0);
            }
        }
        self.forget();
    }

    pub fn clear_remote(&mut self, memory: &mut Memory) {
        if self.block != 0 {
            for i in 0..ITM_ROW_CAP {
                let _ = write_u32(memory, self.block + ITM_ROWS_BASE + i as u32 * ITM_ROW_SIZE + IR_WANTED, 0);
            }
        }
        self.slot_for_key.clear();
    }

    pub fn is_local_owned(&self, handle: u32) -> bool {
        handle != 0 && self.recent_owned_handles.contains_key(&handle)
    }

    pub fn forget(&mut self) {
        self.block = 0;
        self.room = None;
        self.exp_seq = 0;
        self.actor_serials.clear();
        self.owned_actors.clear();
        self.carried_handles.clear();
        self.recent_owned_handles.clear();
        self.slot_for_key.clear();
        self.local_tools.clear();
        self.local_projectiles.clear();
        self.local_carried = None;
    }

    pub fn sync_room(&mut self, snap: &AlbwSnapshot) {
        if !snap.in_game {
            self.room = None;
            self.actor_serials.clear();
            self.owned_actors.clear();
            self.carried_handles.clear();
            self.recent_owned_handles.clear();
            self.slot_for_key.clear();
            self.local_tools.clear();
            self.local_projectiles.clear();
            self.local_carried = None;
            return;
        }
        let here = (snap.course, snap.stage);
        if here != (0, 0) && self.room != Some(here) {
            self.room = Some(here);
            self.actor_serials.clear();
            self.owned_actors.clear();
            self.carried_handles.clear();
            self.recent_owned_handles.clear();
            self.slot_for_key.clear();
            self.local_carried = None;
        }
    }

    pub fn record_local(&mut self, memory: &mut Memory, snap: &AlbwSnapshot, standing: bool) -> Vec<BombExplosion> {
        self.sync_room(snap);
        self.frame_tick = self.frame_tick.wrapping_add(1);
        if !snap.in_game || snap.scene_pending || !standing || !is_heap_ptr(snap.player_ptr) {
            self.local_tools.clear();
            self.local_projectiles.clear();
            self.local_carried = None;
            return Vec::new();
        }
        self.local_tools = read_held_tools(memory, snap.player_ptr);
        self.local_projectiles = self.scan_local_projectiles(memory, snap);
        self.poll_explosions(memory)
    }

    fn poll_explosions(&mut self, memory: &mut Memory) -> Vec<BombExplosion> {
        if self.block == 0 {
            return Vec::new();
        }
        let head = read_u32(memory, self.block + ITM_EXP_HEAD).unwrap_or(0);
        if head < self.exp_seq || head.wrapping_sub(self.exp_seq) > ITM_EXP_CAP * 4 {
            self.exp_seq = head;
            return Vec::new();
        }
        let mut out = Vec::new();
        while self.exp_seq != head {
            self.exp_seq = self.exp_seq.wrapping_add(1).max(1);
            let seq = self.exp_seq;
            let slot = self.block + ITM_EXP_RING + (seq % ITM_EXP_CAP) * ITM_EXP_SIZE;
            if read_u32(memory, slot + IEXP_SEQ) != Some(seq) {
                continue;
            }
            let Some(pos) = read_f32s::<3>(memory, slot + IEXP_POS) else {
                continue;
            };
            if !pos.iter().all(|v| v.is_finite() && v.abs() <= 1e6) {
                continue;
            }
            let lv2 = read_u32(memory, slot + IEXP_LV2).unwrap_or(0) != 0;
            out.push(BombExplosion { pos, lv2 });
        }
        out
    }

    fn scan_local_projectiles(&mut self, memory: &mut Memory, snap: &AlbwSnapshot) -> Vec<ProjectilePose> {
        self.local_carried = None;
        let carry_handle = read_u32(memory, snap.player_ptr + OFF_PLAYER_CARRY).unwrap_or(0);
        if carry_handle != 0 {
            self.carried_handles.insert(carry_handle);
            self.recent_owned_handles.insert(carry_handle, self.frame_tick);
        }
        let Some(wm) = read_u32(memory, PTR_WORLD_MGR).filter(|&p| is_heap_ptr(p)) else {
            return Vec::new();
        };
        let (Some(table), Some(end)) = (read_u32(memory, wm + OFF_ACTOR_TABLE), read_u32(memory, wm + OFF_ACTOR_TABLE + 8)) else {
            return Vec::new();
        };
        if !is_heap_ptr(table) || end <= table || end - table > 4096 * 4 {
            return Vec::new();
        }
        let count = ((end - table) / 4) as usize;
        let mut out = Vec::new();
        let mut live_keys = Vec::new();
        let mut live_handles = HashSet::new();
        let tick = self.frame_tick;
        for idx in 0..count {
            let Some(actor) = read_u32(memory, table + idx as u32 * 4).filter(|&p| is_heap_ptr(p)) else {
                continue;
            };
            let Some(handle) = read_u32(memory, actor + OFF_ACTOR_HANDLE).filter(|&h| h != 0) else {
                continue;
            };
            let hiding = read_u8(memory, actor + OFF_ACTOR_HIDING) != Some(0);
            if !hiding {
                live_handles.insert(handle);
            }
            let Some(profile) = read_u32(memory, actor + OFF_ACTOR_PROFILE) else {
                continue;
            };
            if !(0x0010_0000..0x007B_0000).contains(&profile) && !is_heap_ptr(profile) {
                continue;
            }
            let Some(kind_u32) = read_u32(memory, profile + 8) else {
                continue;
            };
            let kind = kind_u32 as u16;
            let is_carried_now = carry_handle != 0 && handle == carry_handle;
            let was_carried = self.carried_handles.contains(&handle);
            if is_carried_now {
                let g3d_name = find_actor_any_g3d(memory, actor).map(|(_, n)| n).unwrap_or_default();
                self.local_carried = Some((kind, g3d_name));
            }
            if hiding {
                continue;
            }

            let key = (actor, handle);
            if is_eflk_only_projectile(kind) {
                let owned = *self.owned_actors.entry(key).or_insert_with(|| {
                    let Some(init) = read_f32s::<3>(memory, actor + 8) else {
                        return false;
                    };
                    let dx = init[0] - snap.pos_x;
                    let dz = init[2] - snap.pos_z;
                    dx * dx + dz * dz <= 16.0 * 16.0
                });
                if owned {
                    live_keys.push(key);
                    self.recent_owned_handles.insert(handle, tick);
                }
                continue;
            }

            if !is_projectile_kind(kind) && !is_carryable_kind(kind) {
                continue;
            }

            if is_carryable_kind(kind) {
                if !was_carried {
                    continue;
                }
            } else if kind == KIND_BOMB_S {
                if read_u8(memory, actor + 0x6B4) != Some(0) {
                    continue;
                }
                let phase = read_u8(memory, actor + 0x500).map(|b| b as i8).unwrap_or(-1);
                if !(0..=5).contains(&phase) {
                    continue;
                }
            } else if !was_carried {
                let owned = *self.owned_actors.entry(key).or_insert_with(|| {
                    let Some(init) = read_f32s::<3>(memory, actor + 8) else {
                        return false;
                    };
                    let dx = init[0] - snap.pos_x;
                    let dz = init[2] - snap.pos_z;
                    let reach = match kind {
                        KIND_ARROW | KIND_FLAT_LIGHT_ARROW | KIND_HOOK | KIND_BOOMERANG_A | KIND_BOOMERANG_B | KIND_BOOMERANG_C => 3.5,
                        _ => 14.0,
                    };
                    dx * dx + dz * dz <= reach * reach
                });
                if !owned {
                    continue;
                }
            }

            self.recent_owned_handles.insert(handle, tick);
            let Some((root, variant)) = find_actor_g3d(memory, actor, kind) else {
                continue;
            };
            if read_u8(memory, root + 0x30) != Some(1) {
                continue;
            }
            let actual_meshes = read_u32(memory, root + 0x5C).unwrap_or(1).clamp(1, 8) as u8;
            let full_mask: u8 = if actual_meshes >= 8 { 0xFF } else { (1u8 << actual_meshes) - 1 };
            let mut vis_mask = 0u8;
            for m in 0..actual_meshes {
                if mesh_visible(memory, root, m as u32).unwrap_or(true) {
                    vis_mask |= 1 << m;
                }
            }
            if vis_mask == 0 {
                continue;
            }
            let mesh_mask = if vis_mask == full_mask { 0 } else { vis_mask };
            let (Some(scale), Some(matrix)) = (read_f32s::<3>(memory, root + 0x74), read_f32s::<12>(memory, root + 0x80)) else {
                continue;
            };
            let lean = read_f32(memory, root + 0x134).filter(|v| v.is_finite() && (0.0..=2.0).contains(v)).unwrap_or(1.0);
            let blink = if kind == KIND_BOMB_S {
                read_u32(memory, actor + 0x4F8).and_then(|anim| read_blink(memory, anim))
            } else {
                None
            };
            let chain = if kind == KIND_HOOK {
                read_hook_chain(memory, actor)
            } else {
                Vec::new()
            };

            live_keys.push(key);
            let serial = *self.actor_serials.entry(key).or_insert_with(|| {
                self.next_serial = self.next_serial.wrapping_add(1).max(1);
                self.next_serial
            });
            let flame = if kind == KIND_FIRE_PILLAR { read_flame(memory, actor) } else { None };
            let pose = ProjectilePose { serial, kind, variant, mesh_mask, lean, matrix, scale, blink, flame, chain };
            if pose.sane() {
                out.push(pose);
            }
        }
        self.carried_handles.retain(|h| live_handles.contains(h));
        self.recent_owned_handles.retain(|_, last| tick.wrapping_sub(*last) <= OWNED_HANDLE_GRACE);
        self.owned_actors.retain(|k, _| live_keys.contains(k));
        if self.actor_serials.len() > 512 {
            self.actor_serials.retain(|k, _| live_keys.contains(k));
        }
        out.sort_by(|a, b| (a.kind != KIND_BOMB_S).cmp(&(b.kind != KIND_BOMB_S)).then_with(|| b.serial.cmp(&a.serial)));
        out.truncate(MAX_PROJECTILES);
        out
    }

    pub fn publish_remote(
        &mut self,
        memory: &mut Memory,
        snap: &AlbwSnapshot,
        remote_peers: &[(u32, &[HeldTool], &[ProjectilePose])],
    ) {
        if self.block == 0 {
            return;
        }
        self.read_counters(memory);
        if !enabled() || !snap.in_game || snap.scene_pending || !is_heap_ptr(snap.player_ptr) {
            let _ = write_u32(memory, self.block + ITM_ENABLED, 0);
            self.clear_remote(memory);
            return;
        }

        let mut reqs: Vec<RowReq> = Vec::new();
        for &(peer_tag, tools, projectiles) in remote_peers {
            for tool in tools {
                if reqs.len() >= ITM_ROW_CAP {
                    break;
                }
                let Some((resource, meshes)) = resolve_local_tool(memory, snap.player_ptr, tool.slot) else {
                    continue;
                };
                let row_key = 0x1000_0000 | (tool.slot as u32);
                reqs.push(RowReq {
                    logical_key: (peer_tag, row_key),
                    row_key,
                    resource,
                    anim_wrapper: 0,
                    mesh_count: meshes as u32,
                    mesh_mask: tool.mesh_mask as u32,
                    matrix: tool.matrix,
                    scale: tool.scale,
                    lean: 1.0,
                    blink: None,
                    flame: None,
                });
            }
            for proj in projectiles {
                if reqs.len() >= ITM_ROW_CAP {
                    break;
                }
                let Some((resource, anim_wrapper)) = resolve_projectile_resource(memory, snap.player_ptr, proj.kind, proj.variant) else {
                    continue;
                };
                let row_key = 0x2000_0000 | ((proj.kind as u32) << 8) | (proj.variant as u32);
                reqs.push(RowReq {
                    logical_key: (peer_tag, (proj.serial & 0x0FFF_FFFF) | 0x2000_0000),
                    row_key,
                    resource,
                    anim_wrapper,
                    mesh_count: if proj.mesh_mask != 0 { 8 } else { 0 },
                    mesh_mask: if proj.mesh_mask != 0 { proj.mesh_mask as u32 } else { 0xFF },
                    matrix: proj.matrix,
                    scale: proj.scale,
                    lean: proj.lean,
                    blink: proj.blink,
                    flame: proj.flame.and_then(|phase| flame_wrappers(memory, proj.variant, resource).map(|w| (w, phase))),
                });
                if proj.kind == KIND_HOOK && !proj.chain.is_empty() {
                    if let Some(chain_res) = resolve_hook_archive_resource(memory, snap.player_ptr, "Chain") {
                        for (ci, link) in proj.chain.iter().enumerate() {
                            if reqs.len() >= ITM_ROW_CAP {
                                break;
                            }
                            let c_row_key = 0x3000_0000 | (ci as u32);
                            reqs.push(RowReq {
                                logical_key: (peer_tag, ((proj.serial.wrapping_mul(16) + ci as u32) & 0x0FFF_FFFF) | 0x3000_0000),
                                row_key: c_row_key,
                                resource: chain_res,
                                anim_wrapper: 0,
                                mesh_count: 0,
                                mesh_mask: 0xFF,
                                matrix: link.matrix,
                                scale: link.scale,
                                lean: 1.0,
                                blink: None,
                                flame: None,
                            });
                        }
                    }
                }
            }
        }

        let active_keys: Vec<(u32, u32)> = reqs.iter().map(|r| r.logical_key).collect();
        self.slot_for_key.retain(|k, _| active_keys.contains(k));

        let mut used = [false; ITM_ROW_CAP];
        for &slot in self.slot_for_key.values() {
            if slot < ITM_ROW_CAP {
                used[slot] = true;
            }
        }
        for req in &reqs {
            if !self.slot_for_key.contains_key(&req.logical_key) {
                if let Some(free) = used.iter().position(|&u| !u) {
                    used[free] = true;
                    self.slot_for_key.insert(req.logical_key, free);
                }
            }
        }

        let mut written_slots = [false; ITM_ROW_CAP];
        for req in &reqs {
            let Some(&slot) = self.slot_for_key.get(&req.logical_key) else {
                continue;
            };
            written_slots[slot] = true;
            let row = self.block + ITM_ROWS_BASE + slot as u32 * ITM_ROW_SIZE;
            let mut ok = write_u32(memory, row + IR_KEY, req.row_key)
                && write_u32(memory, row + IR_RESOURCE, req.resource)
                && write_u32(memory, row + IR_ANIM_WRAPPER, req.anim_wrapper)
                && write_u32(memory, row + IR_MESH_COUNT, req.mesh_count)
                && write_u32(memory, row + IR_MESH_MASK, req.mesh_mask)
                && (0..12).all(|i| write_f32(memory, row + IR_MATRIX + i as u32 * 4, req.matrix[i]))
                && (0..3).all(|i| write_f32(memory, row + IR_SCALE + i as u32 * 4, req.scale[i]))
                && write_f32(memory, row + IR_LEAN, req.lean)
                && write_u32(memory, row + IR_LEASE, ROW_LEASE);
            let wrappers = req.flame.map_or([0; 3], |(w, _)| w);
            for (i, wrapper) in wrappers.into_iter().enumerate() {
                ok &= write_u32(memory, row + IR_FLAME_WRAPPERS + i as u32 * 4, wrapper);
            }
            if let Some((_, phase)) = req.flame {
                ok &= write_f32(memory, row + IR_FLAME_FRAMES, phase.spin)
                    && write_f32(memory, row + IR_FLAME_FRAMES + 4, phase.scroll)
                    && write_f32(memory, row + IR_FLAME_FRAMES + 8, phase.fade);
            }
            if let Some(b) = req.blink {
                ok &= write_u32(memory, row + IR_BLINK_INDEX, b.index as u32)
                    && write_f32(memory, row + IR_BLINK_FRAME, b.frame)
                    && write_f32(memory, row + IR_BLINK_PREV, b.previous)
                    && write_f32(memory, row + IR_BLINK_RATE, b.rate)
                    && write_f32(memory, row + IR_BLINK_LEN, b.length)
                    && write_u32(memory, row + IR_BLINK_VALID, 1);
            } else {
                ok &= write_u32(memory, row + IR_BLINK_VALID, 0);
            }
            if ok {
                let _ = write_u32(memory, row + IR_WANTED, 1);
            }
        }

        for (slot, &w) in written_slots.iter().enumerate() {
            if !w {
                let _ = write_u32(memory, self.block + ITM_ROWS_BASE + slot as u32 * ITM_ROW_SIZE + IR_WANTED, 0);
            }
        }
        let _ = write_u32(memory, self.block + ITM_COURSE, snap.course as u32)
            && write_u32(memory, self.block + ITM_STAGE, snap.stage)
            && write_u32(memory, self.block + ITM_ENABLED, 1);
    }

    fn read_counters(&mut self, memory: &mut Memory) {
        let b = self.block;
        self.counters = ItemCounters {
            built: read_u32(memory, b + ITM_COUNTERS).unwrap_or(0),
            drawn: read_u32(memory, b + ITM_COUNTERS + 4).unwrap_or(0),
            hidden: read_u32(memory, b + ITM_COUNTERS + 8).unwrap_or(0),
            destroyed: read_u32(memory, b + ITM_COUNTERS + 12).unwrap_or(0),
            explosions_cap: read_u32(memory, b + ITM_COUNTERS + 16).unwrap_or(0),
            heap_resets: read_u32(memory, b + ITM_COUNTERS + 20).unwrap_or(0),
            failed: read_u32(memory, b + ITM_COUNTERS + 24).unwrap_or(0),
            renderer_full: read_u32(memory, b + ITM_COUNTERS + 28).unwrap_or(0),
        };
    }

    pub fn probe(&mut self, memory: &mut Memory) -> ItemProbe {
        let (hook_hb, active_rows) = if self.block != 0 {
            self.read_counters(memory);
            (
                read_u32(memory, self.block + ITM_HOOK_HB).unwrap_or(0),
                read_u32(memory, self.block + ITM_ACTIVE_COUNT).unwrap_or(0),
            )
        } else {
            (0, 0)
        };
        ItemProbe {
            attached: self.attached(),
            enabled: enabled(),
            hook_hb,
            active_rows,
            local_tools: self.local_tools.iter().map(|t| t.slot).collect(),
            local_projectiles: self.local_projectiles.iter().map(|p| p.kind).collect(),
            local_carried: self.local_carried.clone(),
            counters: self.counters,
        }
    }
}

fn lerp_mat12(a: &[f32; 12], b: &[f32; 12], t: f32) -> [f32; 12] {
    let dx = b[3] - a[3];
    let dy = b[7] - a[7];
    let dz = b[11] - a[11];
    if dx * dx + dy * dy + dz * dz > 16.0 {
        return *b;
    }
    let dot_x = a[0] * b[0] + a[4] * b[4] + a[8] * b[8];
    let dot_z = a[2] * b[2] + a[6] * b[6] + a[10] * b[10];
    if dot_x < 0.0 || dot_z < 0.0 {
        let mut out = *b;
        out[3] = a[3] + dx * t;
        out[7] = a[7] + dy * t;
        out[11] = a[11] + dz * t;
        return out;
    }
    let mut out = [0.0f32; 12];
    for i in 0..12 {
        out[i] = a[i] + (b[i] - a[i]) * t;
    }
    out
}

fn lerp_vec3(a: &[f32; 3], b: &[f32; 3], t: f32) -> [f32; 3] {
    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t]
}

pub fn interpolate_tools(a: &[HeldTool], b: &[HeldTool], t: f32) -> Vec<HeldTool> {
    b.iter()
        .map(|tb| {
            if let Some(ta) = a.iter().find(|ta| ta.slot == tb.slot) {
                HeldTool {
                    slot: tb.slot,
                    mesh_mask: tb.mesh_mask,
                    matrix: lerp_mat12(&ta.matrix, &tb.matrix, t),
                    scale: lerp_vec3(&ta.scale, &tb.scale, t),
                }
            } else {
                *tb
            }
        })
        .collect()
}

pub fn interpolate_projectiles(a: &[ProjectilePose], b: &[ProjectilePose], t: f32) -> Vec<ProjectilePose> {
    b.iter()
        .map(|pb| {
            if let Some(pa) = a.iter().find(|pa| pa.serial == pb.serial && pa.kind == pb.kind) {
                let chain = if pa.chain.len() == pb.chain.len() {
                    pa.chain
                        .iter()
                        .zip(&pb.chain)
                        .map(|(ca, cb)| ChainLink {
                            matrix: lerp_mat12(&ca.matrix, &cb.matrix, t),
                            scale: lerp_vec3(&ca.scale, &cb.scale, t),
                        })
                        .collect()
                } else {
                    pb.chain.clone()
                };
                let blink = match (pa.blink, pb.blink) {
                    (Some(ba), Some(bb)) if ba.index == bb.index && (bb.frame - ba.frame).abs() < bb.length.max(1.0) * 0.5 => Some(BlinkPhase {
                        frame: ba.frame + (bb.frame - ba.frame) * t,
                        previous: ba.frame + (bb.frame - ba.frame) * t,
                        ..bb
                    }),
                    (_, bb) => bb,
                };
                ProjectilePose {
                    serial: pb.serial,
                    kind: pb.kind,
                    variant: pb.variant,
                    mesh_mask: pb.mesh_mask,
                    lean: pa.lean + (pb.lean - pa.lean) * t,
                    matrix: lerp_mat12(&pa.matrix, &pb.matrix, t),
                    scale: lerp_vec3(&pa.scale, &pb.scale, t),
                    blink,
                    flame: match (pa.flame, pb.flame) {
                        (Some(a), Some(b)) if pa.variant == pb.variant => Some(a.interpolate(b, t)),
                        (_, b) => b,
                    },
                    chain,
                }
            } else {
                pb.clone()
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::albw_native::write_u8;
    use zakuro_common::memory_map::FCRAM_PADDR;
    use zakuro_core::memory::{MemoryRegion, MemoryState, Permission};

    #[test]
    fn fire_pillar_wraps_forward_while_material_and_fade_keep_running() {
        let a = FlamePhase { spin: 59.0, scroll: 58.0, fade: 22.0 };
        let b = FlamePhase { spin: 1.0, scroll: 60.0, fade: 24.0 };
        assert_eq!(a.interpolate(b, 0.5), FlamePhase { spin: 0.0, scroll: 59.0, fade: 23.0 });
        assert!(!FlamePhase { fade: 61.0, ..a }.sane());
    }

    fn test_memory() -> (Memory, u32) {
        let mut memory = Memory::new(false, 64 * 1024 * 1024);
        let phys = memory.phys.allocate(MemoryRegion::Application, ITM_SIZE).unwrap();
        let block = 0x1400_0000;
        memory.map(block, phys.addr, phys.size, Permission::RW, MemoryState::Continuous);
        let p2 = memory.phys.allocate(MemoryRegion::Application, 0x0010_0000).unwrap();
        memory.map(0x1420_0000, p2.addr, p2.size, Permission::RW, MemoryState::Continuous);
        let p3 = memory.phys.allocate(MemoryRegion::Application, 0x0002_0000).unwrap();
        memory.map(0x0070_0000, p3.addr, p3.size, Permission::RW, MemoryState::Static);
        let p4 = memory.phys.allocate(MemoryRegion::Application, 0x0002_0000).unwrap();
        memory.map(0x0072_0000, p4.addr, p4.size, Permission::RW, MemoryState::Static);
        let _ = FCRAM_PADDR;
        memory.write_bytes(block, &ITM_MAGIC);
        (memory, block)
    }

    #[test]
    fn held_tool_and_projectile_validation_and_roundtrip() {
        let id_mat = [1.0, 0.0, 0.0, 5.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, -3.0];
        let tool = HeldTool { slot: 4, mesh_mask: 1, matrix: id_mat, scale: [1.0, 1.0, 1.0] };
        assert!(tool.sane());
        let bad_slot = HeldTool { slot: 0, ..tool };
        assert!(!bad_slot.sane());
        let bad_mask = HeldTool { slot: 4, mesh_mask: 3, ..tool };
        assert!(!bad_mask.sane());

        let proj = ProjectilePose {
            serial: 7,
            kind: KIND_BOMB_S,
            variant: 0,
            mesh_mask: 0,
            lean: 1.0,
            matrix: id_mat,
            scale: [1.0, 1.0, 1.0],
            flame: None,
            blink: Some(BlinkPhase { index: 0, frame: 12.0, previous: 11.0, rate: 1.0, length: 30.0 }),
            chain: Vec::new(),
        };
        assert!(proj.sane());
        let encoded = postcard::to_allocvec(&proj).unwrap();
        let decoded: ProjectilePose = postcard::from_bytes(&encoded).unwrap();
        assert_eq!(decoded, proj);

        let bad_enemy_bomb = ProjectilePose { variant: 2, ..proj.clone() };
        assert!(!bad_enemy_bomb.sane());
    }

    #[test]
    fn bomb_explosion_ring_decoding_and_bounds() {
        let (mut memory, block) = test_memory();
        let mut items = Items::default();
        items.attach(&mut memory, block, true);

        let slot = block + ITM_EXP_RING + ITM_EXP_SIZE;
        assert!(write_u32(&mut memory, slot + IEXP_LV2, 1));
        assert!(write_f32(&mut memory, slot + IEXP_POS, 12.5));
        assert!(write_f32(&mut memory, slot + IEXP_POS + 4, 0.0));
        assert!(write_f32(&mut memory, slot + IEXP_POS + 8, -4.25));
        assert!(write_u32(&mut memory, slot + IEXP_SEQ, 1));
        assert!(write_u32(&mut memory, block + ITM_EXP_HEAD, 1));

        let exps = items.poll_explosions(&mut memory);
        assert_eq!(exps.len(), 1);
        assert_eq!(exps[0].pos, [12.5, 0.0, -4.25]);
        assert!(exps[0].lv2);
        assert!(items.poll_explosions(&mut memory).is_empty());
    }

    #[test]
    fn read_and_publish_held_tool_keeps_stable_slot() {
        let (mut memory, block) = test_memory();
        let player = 0x1420_1000;
        let wrapper = 0x1420_2000;
        let root = 0x1420_3000;
        let res = 0x1420_4000;
        let raw = 0x1420_5000;
        let name_addr = 0x1420_5200;

        assert!(write_u32(&mut memory, player + 0x630 + 4 * 4, wrapper));
        assert!(write_u32(&mut memory, wrapper, 0x006E_495C));
        assert!(write_u32(&mut memory, wrapper + 4, root));
        assert!(write_u32(&mut memory, root, G3D_VTABLE_A));
        assert!(write_u8(&mut memory, root + 0x30, 1));
        assert!(write_u32(&mut memory, root + 0x50, res));
        assert!(write_u32(&mut memory, res + 8, raw));
        assert!(write_u8(&mut memory, raw, 2));
        assert!(write_u32(&mut memory, raw + 0x84, name_addr));
        memory.write_bytes(name_addr, b"Bow\0");
        for i in 0..3u32 {
            assert!(write_f32(&mut memory, root + 0x74 + i * 4, 1.0));
        }
        let mat = [1.0, 0.0, 0.0, 3.0, 0.0, 1.0, 0.0, 0.5, 0.0, 0.0, 1.0, -2.0];
        for (i, &v) in mat.iter().enumerate() {
            assert!(write_f32(&mut memory, root + 0x80 + i as u32 * 4, v));
        }

        let tools = read_held_tools(&mut memory, player);
        assert_eq!(tools.len(), 1);
        assert_eq!(tools[0].slot, 4);
        assert_eq!(tools[0].mesh_mask, 1);

        let mut items = Items::default();
        items.attach(&mut memory, block, true);
        let mut snap = AlbwSnapshot::default();
        snap.in_game = true;
        snap.player_ptr = player;
        snap.course = 9;
        snap.stage = 1;
        items.publish_remote(&mut memory, &snap, &[(42, &tools, &[])]);

        let row0 = block + ITM_ROWS_BASE;
        assert_eq!(read_u32(&mut memory, row0 + IR_WANTED), Some(1));
        assert_eq!(read_u32(&mut memory, row0 + IR_RESOURCE), Some(res));
        assert_eq!(read_u32(&mut memory, row0 + IR_MESH_MASK), Some(1));

        items.publish_remote(&mut memory, &snap, &[]);
        assert_eq!(read_u32(&mut memory, row0 + IR_WANTED), Some(0));
    }

    #[test]
    fn bomb_origin_checks_single_byte_and_icicle_validates() {
        let (mut memory, block) = test_memory();
        let wm = 0x1420_0000;
        let table = 0x1424_0000;
        let actor = 0x1425_0000;
        let prof = 0x0072_8000;
        let g3d = 0x1426_0000;
        let res = 0x1426_1000;
        let raw = 0x1426_2000;
        let name_addr = 0x1426_2200;

        assert!(write_u32(&mut memory, PTR_WORLD_MGR, wm));
        assert!(write_u32(&mut memory, wm + OFF_ACTOR_TABLE, table));
        assert!(write_u32(&mut memory, wm + OFF_ACTOR_TABLE + 8, table + 4));
        assert!(write_u32(&mut memory, table, actor));
        assert!(write_u32(&mut memory, actor, VTABLE_BOMB_S));
        assert!(write_u32(&mut memory, actor + OFF_ACTOR_HANDLE, 1));
        assert!(write_u32(&mut memory, actor + OFF_ACTOR_PROFILE, prof));
        assert!(write_u8(&mut memory, actor + OFF_ACTOR_HIDING, 0));
        assert!(write_u32(&mut memory, prof + 8, KIND_BOMB_S as u32));
        assert!(write_u32(&mut memory, actor + 0x6B4, 0x1600_0000));
        assert!(write_u32(&mut memory, actor + 0x500, 0x000C_FF00));
        assert!(write_u32(&mut memory, actor + 0x4F4, g3d));
        assert!(write_u32(&mut memory, g3d, G3D_VTABLE_B));
        assert!(write_u8(&mut memory, g3d + 0x30, 1));
        assert!(write_u32(&mut memory, g3d + 0x50, res));
        assert!(write_u32(&mut memory, res + 8, raw));
        assert!(write_u32(&mut memory, raw + 0x84, name_addr));
        memory.write_bytes(name_addr, b"BombS\0");
        for i in 0..3u32 {
            assert!(write_f32(&mut memory, g3d + 0x74 + i * 4, 1.0));
        }
        let mat = [1.0, 0.0, 0.0, 1.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 2.0];
        for (i, &v) in mat.iter().enumerate() {
            assert!(write_f32(&mut memory, g3d + 0x80 + i as u32 * 4, v));
        }
        assert!(write_f32(&mut memory, g3d + 0x134, 1.0));

        let mut items = Items::default();
        items.attach(&mut memory, block, true);
        let mut snap = AlbwSnapshot::default();
        snap.in_game = true;
        snap.player_ptr = 0x1420_1000;
        snap.course = 9;
        snap.stage = 1;
        let _ = items.record_local(&mut memory, &snap, true);
        assert_eq!(items.local_projectiles.len(), 1);
        assert_eq!(items.local_projectiles[0].kind, KIND_BOMB_S);

        assert!(write_u8(&mut memory, actor + 0x6B4, 2));
        let _ = items.record_local(&mut memory, &snap, true);
        assert!(items.local_projectiles.is_empty());

        let icicle = ProjectilePose {
            serial: 9,
            kind: KIND_ICICLE,
            variant: 0,
            mesh_mask: 0,
            lean: 1.0,
            matrix: mat,
            scale: [1.0, 1.0, 1.0],
            blink: None,
            flame: None,
            chain: Vec::new(),
        };
        assert!(icicle.sane());
    }

    #[test]
    fn carried_bush_tracks_across_throw_and_preserves_mesh_mask() {
        let (mut memory, block) = test_memory();
        let wm = 0x1420_0000;
        let player = 0x1420_1000;
        let table = 0x1424_0000;
        let actor = 0x1425_0000;
        let prof = 0x0072_8100;
        let g3d = 0x1426_0000;
        let res = 0x1426_1000;
        let raw = 0x1426_2000;
        let name_addr = 0x1426_2200;
        let flags_va = 0x1426_3000;
        let mtable_va = 0x1426_3100;
        let mobj0 = 0x1426_3200;
        let mobj1 = 0x1426_3300;
        let mdesc0 = 0x1426_3400;
        let mdesc1 = 0x1426_3500;
        let handle = 0x0040_0007u32;

        assert!(write_u32(&mut memory, PTR_WORLD_MGR, wm));
        assert!(write_u32(&mut memory, wm + OFF_ACTOR_TABLE, table));
        assert!(write_u32(&mut memory, wm + OFF_ACTOR_TABLE + 8, table + 4));
        assert!(write_u32(&mut memory, table, actor));
        assert!(write_u32(&mut memory, actor + OFF_ACTOR_HANDLE, handle));
        assert!(write_u32(&mut memory, actor + OFF_ACTOR_PROFILE, prof));
        assert!(write_u8(&mut memory, actor + OFF_ACTOR_HIDING, 0));
        assert!(write_u32(&mut memory, prof + 8, KIND_GRASS_LIFT as u32));
        assert!(write_u32(&mut memory, actor + 0x4F4, g3d));
        assert!(write_u32(&mut memory, g3d, G3D_VTABLE_B));
        assert!(write_u8(&mut memory, g3d + 0x30, 1));
        assert!(write_u32(&mut memory, g3d + 0x50, res));
        assert!(write_u32(&mut memory, g3d + 0x28, flags_va));
        assert!(write_u32(&mut memory, g3d + 0x5C, 2));
        assert!(write_u32(&mut memory, g3d + 0x64, mtable_va));
        assert!(write_u8(&mut memory, flags_va, 0b10));
        assert!(write_u32(&mut memory, mtable_va, mobj0));
        assert!(write_u32(&mut memory, mtable_va + 4, mobj1));
        assert!(write_u32(&mut memory, mobj0 + 0x90, mdesc0));
        assert!(write_u32(&mut memory, mobj1 + 0x90, mdesc1));
        assert!(crate::albw_native::write_u16(&mut memory, mdesc0 + 4, 0));
        assert!(crate::albw_native::write_u16(&mut memory, mdesc1 + 4, 1));
        assert!(write_u32(&mut memory, res + 8, raw));
        assert!(write_u32(&mut memory, raw + 0x84, name_addr));
        memory.write_bytes(name_addr, b"GrassLight\0");
        for i in 0..3u32 {
            assert!(write_f32(&mut memory, g3d + 0x74 + i * 4, 1.0));
        }
        let mat = [1.0, 0.0, 0.0, 4.0, 0.0, 1.0, 0.0, 2.5, 0.0, 0.0, 1.0, -1.0];
        for (i, &v) in mat.iter().enumerate() {
            assert!(write_f32(&mut memory, g3d + 0x80 + i as u32 * 4, v));
        }
        assert!(write_f32(&mut memory, g3d + 0x134, 1.0));

        let mut items = Items::default();
        items.attach(&mut memory, block, true);
        let mut snap = AlbwSnapshot::default();
        snap.in_game = true;
        snap.player_ptr = player;
        snap.course = 0;
        snap.stage = 26;

        // uncarried bush is ignored
        let _ = items.record_local(&mut memory, &snap, true);
        assert!(items.local_projectiles.is_empty());

        // picked up via Player + 0x620 -> synced with mesh_mask = 0b10
        assert!(write_u32(&mut memory, player + OFF_PLAYER_CARRY, handle));
        let _ = items.record_local(&mut memory, &snap, true);
        assert_eq!(items.local_projectiles.len(), 1);
        assert_eq!(items.local_projectiles[0].kind, KIND_GRASS_LIFT);
        assert_eq!(items.local_projectiles[0].mesh_mask, 0b10);
        assert_eq!(items.local_carried, Some((KIND_GRASS_LIFT, "GrassLight".to_owned())));
        assert!(items.is_local_owned(handle));

        // thrown (Player + 0x620 cleared) -> still tracked through flight
        assert!(write_u32(&mut memory, player + OFF_PLAYER_CARRY, 0));
        let _ = items.record_local(&mut memory, &snap, true);
        assert_eq!(items.local_projectiles.len(), 1);
        assert!(items.is_local_owned(handle));

        // shattered (actor hidden) -> projectile gone, handle still owned during grace window for break VFX/SFX
        assert!(write_u8(&mut memory, actor + OFF_ACTOR_HIDING, 1));
        let _ = items.record_local(&mut memory, &snap, true);
        assert!(items.local_projectiles.is_empty());
        assert!(items.is_local_owned(handle));
    }
}
