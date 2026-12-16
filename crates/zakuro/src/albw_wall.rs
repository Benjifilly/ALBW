//! a Link merged into a wall is a painting: the game draws a flat Link (a
//! G3D of vtable 0x6EBEF0, one per variant) into a texture and lays that on
//! the wall's surface (FrescoBase, vtable 0x6DBB00). Player+0x604 holds the
//! controller, whose +0x28 is the wall object: +0 the Player, +8 the
//! FrescoBase, +0x24 the variant drawn, +0x28 + variant * 0x28 the flat
//! Link and its three animation controllers. ported from the old co-op mod
//! (ALBW-Online-Coop, wall_state.py and fresco_geometry.py).

use serde::{Deserialize, Serialize};

use crate::albw_coop::{mesh_visible, read_f32s};
use crate::albw_native::{is_heap_ptr, read_f32, read_u32, read_u8, write_f32, write_u32};
use crate::Memory;

const OFF_CONTROLLER: u32 = 0x604;
const OFF_WALL: u32 = 0x28;
const WALL_VARIANT: u32 = 0x24;
const WALL_FRESCO: u32 = 0x08;
const WALL_SLOTS: u32 = 0x28;
const SLOT_SIZE: u32 = 0x28;
pub const FLAT_VTABLE: u32 = 0x006E_BEF0;
pub const FRESCO_VTABLE: u32 = 0x006D_BB00;
pub const MAX_TRIANGLES: u32 = 90;
const MAX_MESHES: u32 = 64;

/// where an animation of the flat Link stands.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Phase {
    pub index: u32,
    pub frame: f32,
    pub previous: f32,
    pub rate: f32,
    pub length: f32,
}

/// the wall's surface the painting is laid on, as the game built it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Surface {
    pub triangles: u32,
    /// three corners of each triangle, x y z.
    pub positions: Vec<f32>,
    /// their normals.
    pub vectors: Vec<f32>,
    /// their texture coordinates, u v.
    pub uv: Vec<f32>,
    pub matrix: [f32; 12],
    pub projection: [f32; 12],
    /// the texture mirrored, as (scale, offset) of u.
    pub uv_transform: Option<[f32; 2]>,
}

/// a painting as the others need it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WallState {
    pub variant: u8,
    pub scale: [f32; 3],
    pub matrix: [f32; 12],
    pub meshes: Vec<bool>,
    pub phases: [Option<Phase>; 3],
    pub surface: Option<Surface>,
}

/// what of the painting this game has loaded.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Loaded {
    pub wall: bool,
    /// a bit for each variant whose flat Link is built.
    pub flats: u8,
    pub fresco: bool,
}

fn wall_of(memory: &mut Memory, player: u32) -> Option<u32> {
    let controller = read_u32(memory, player + OFF_CONTROLLER).filter(|&c| is_heap_ptr(c))?;
    let wall = read_u32(memory, controller + OFF_WALL).filter(|&w| is_heap_ptr(w))?;
    (read_u32(memory, wall) == Some(player)).then_some(wall)
}

fn flat_of(memory: &mut Memory, wall: u32, variant: u32) -> Option<u32> {
    read_u32(memory, wall + WALL_SLOTS + variant * SLOT_SIZE).filter(|&root| is_heap_ptr(root) && read_u32(memory, root) == Some(FLAT_VTABLE))
}

pub fn loaded(memory: &mut Memory, player: u32) -> Loaded {
    let Some(wall) = wall_of(memory, player) else { return Loaded::default() };
    let flats = (0..4).filter(|&v| flat_of(memory, wall, v).is_some()).fold(0u8, |mask, v| mask | 1 << v);
    let fresco = read_u32(memory, wall + WALL_FRESCO).is_some_and(|f| is_heap_ptr(f) && read_u32(memory, f) == Some(FRESCO_VTABLE));
    Loaded { wall: true, flats, fresco }
}

fn finite(values: &[f32], bound: f32) -> bool {
    values.iter().all(|v| v.is_finite() && v.abs() <= bound)
}

fn matrix_sane(m: &[f32; 12]) -> bool {
    m.iter().enumerate().all(|(i, v)| v.is_finite() && v.abs() <= if i % 4 == 3 { 1e6 } else { 8.0 })
}

fn phase(memory: &mut Memory, animation: u32) -> Option<Phase> {
    if !is_heap_ptr(animation) || read_u32(memory, animation + 0xC)? != 1 {
        return None;
    }
    let active = read_u32(memory, animation + 0x14).filter(|&a| is_heap_ptr(a))?;
    let index = read_u32(memory, active)?;
    let [frame, previous, rate, length] = read_f32s::<4>(memory, active + 8)?;
    let fine = index <= 175 && finite(&[frame, previous, length], 10000.0) && frame >= -1.0 && previous >= -1.0 && length >= -1.0 && rate.is_finite() && rate.abs() <= 32.0 && frame.max(previous) <= length.max(1.0) + 1.0;
    fine.then_some(Phase { index, frame, previous, rate, length })
}

fn floats(memory: &mut Memory, at: u32, count: u32) -> Option<Vec<f32>> {
    (0..count).map(|i| read_f32(memory, at + i * 4)).collect()
}

/// the surface the game laid this painting on.
pub fn surface(memory: &mut Memory, wall: u32) -> Option<Surface> {
    let model = read_u32(memory, wall + WALL_FRESCO).filter(|&m| is_heap_ptr(m) && read_u32(memory, m) == Some(FRESCO_VTABLE))?;
    let mut uv_transform = None;
    let materials = read_u32(memory, model + 0x20)?;
    if is_heap_ptr(materials) {
        let table = read_u32(memory, materials)?;
        let count = read_u32(memory, materials + 4)?;
        if !is_heap_ptr(table) || !(1..=8).contains(&count) {
            return None;
        }
        if read_u32(memory, table + 0x140)? != 0 {
            let mirror = [read_f32(memory, table + 0xEC)?, read_f32(memory, table + 0xF8)?];
            if mirror != [1.0, 0.0] && mirror != [-1.0, 1.0] {
                return None;
            }
            uv_transform = Some(mirror);
        }
    }
    let state = model + 0x178;
    let wrapper = read_u32(memory, state).filter(|&w| is_heap_ptr(w))?;
    let slot_index = read_u32(memory, state + 0x54).filter(|&s| s <= 1)?;
    let words: Vec<u32> = (0..9).map(|i| read_u32(memory, wrapper + i * 4)).collect::<Option<_>>()?;
    let count = words[0];
    if words[3] != count || words[6] != count || count == 0 || count > MAX_TRIANGLES || [words[1], words[4], words[7]] != [MAX_TRIANGLES; 3] {
        return None;
    }
    let slot: Vec<u32> = (0..10).map(|i| read_u32(memory, state + 4 + slot_index * 0x28 + i * 4)).collect::<Option<_>>()?;
    if [slot[0], slot[2], slot[4]] != [MAX_TRIANGLES; 3] || (words[2], words[5], words[8]) != (slot[1], slot[5], slot[3]) {
        return None;
    }
    let matrix = read_f32s::<12>(memory, model + 0x80)?;
    let projection = read_f32s::<12>(memory, state + 0x78)?;
    if !matrix_sane(&matrix) || !matrix_sane(&projection) {
        return None;
    }
    let positions = floats(memory, words[2], count * 9)?;
    let vectors = floats(memory, words[5], count * 9)?;
    let uv = floats(memory, words[8], count * 6)?;
    if !finite(&positions, 1e6) || !finite(&vectors, 1.01) || !finite(&uv, 4.0) {
        return None;
    }
    Some(Surface { triangles: count, positions, vectors, uv, matrix, projection, uv_transform })
}

/// the painting this game's Link is, if he is one.
pub fn read(memory: &mut Memory, player: u32) -> Option<WallState> {
    let wall = wall_of(memory, player)?;
    let variant = read_u8(memory, wall + WALL_VARIANT).filter(|&v| v < 4)?;
    let root = flat_of(memory, wall, variant as u32)?;
    let scale = read_f32s::<3>(memory, root + 0x74)?;
    let matrix = read_f32s::<12>(memory, root + 0x80)?;
    if !matrix_sane(&matrix) || !finite(&scale, 8.0) {
        return None;
    }
    let count = read_u32(memory, root + 0x5C).filter(|&c| (1..=MAX_MESHES).contains(&c))?;
    let meshes: Vec<bool> = (0..count).map(|mesh| mesh_visible(memory, root, mesh)).collect::<Option<_>>()?;
    let slot = wall + WALL_SLOTS + variant as u32 * SLOT_SIZE;
    let mut phases = [None; 3];
    for (i, value) in phases.iter_mut().enumerate() {
        let animation = read_u32(memory, slot + 4 + i as u32 * 4)?;
        *value = phase(memory, animation);
    }
    Some(WallState { variant, scale, matrix, meshes, phases, surface: surface(memory, wall) })
}

/// the most triangles of a surface the others are sent and the hook draws.
pub const SENT_TRIANGLES: u32 = 32;

impl Phase {
    fn sane(&self) -> bool {
        self.index <= 175 && [self.frame, self.previous, self.length].iter().all(|v| v.is_finite() && (-1.0..=10000.0).contains(v)) && self.rate.is_finite() && self.rate.abs() <= 32.0
    }
}

impl Surface {
    fn sane(&self) -> bool {
        let n = self.triangles as usize;
        (1..=SENT_TRIANGLES).contains(&self.triangles)
            && self.positions.len() == n * 9
            && self.vectors.len() == n * 9
            && self.uv.len() == n * 6
            && finite(&self.positions, 1e6)
            && finite(&self.vectors, 1.01)
            && finite(&self.uv, 4.0)
            && matrix_sane(&self.matrix)
            && matrix_sane(&self.projection)
            && self.uv_transform.is_none_or(|t| t == [1.0, 0.0] || t == [-1.0, 1.0])
    }
}

impl WallState {
    /// a painting from the network the hook may draw.
    pub fn sane(&self) -> bool {
        self.variant < 4
            && matrix_sane(&self.matrix)
            && finite(&self.scale, 8.0)
            && (1..=MAX_MESHES as usize).contains(&self.meshes.len())
            && self.phases.iter().flatten().all(Phase::sane)
            && self.surface.as_ref().is_none_or(Surface::sane)
    }

    /// the painting as sent: a surface the hook cannot hold is left out.
    pub fn for_sending(mut self) -> Self {
        if self.surface.as_ref().is_some_and(|s| s.triangles > SENT_TRIANGLES) {
            self.surface = None;
        }
        self
    }
}

/// the FRESCWAL block, see overrides/albw_wall.c.
pub const COOP_WALL_BLOCK: u32 = 0x007A_FF80;
pub const WALL_SIZE: u32 = 0x0030_0000;
pub const WALL_MAGIC: [u8; 8] = *b"FRESCWAL";
pub const WALL_NAME: &[u8] = b"fresc_wall\0";
/// what a fresh block clears: the hook's state and the control.
pub const WALL_WIPE: usize = 0x4000;
const WALL_ENABLED: u32 = 0x0008;
const WALL_HEARTBEAT: u32 = 0x000C;
const WALL_STATE_BASE: u32 = 0x0100;
const WALL_STATE_SIZE: u32 = 0x0100;
const WALL_CTRL_BASE: u32 = 0x1000;
const WALL_CTRL_SIZE: u32 = 0x1000;
const WALL_CTRL_MAGIC: u32 = u32::from_le_bytes(*b"PNTG");
/// frames the hook keeps drawing a painting ALBW stopped telling it about.
const LEASE: u32 = 8;
const WC_LEASE: u32 = 0x004;
const WC_COURSE: u32 = 0x008;
const WC_STAGE: u32 = 0x00C;
const WC_VARIANT: u32 = 0x010;
const WC_PHASE_SEQ: u32 = 0x014;
const WC_MESH_MASK: u32 = 0x018;
const WC_MESH_COUNT: u32 = 0x020;
const WC_MATRIX: u32 = 0x024;
const WC_SCALE: u32 = 0x054;
const WC_PHASES: u32 = 0x060;
const WC_PHASE_SIZE: u32 = 0x014;
const WC_SURFACE_SEQ: u32 = 0x0A0;
const WC_TRIANGLES: u32 = 0x0A4;
const WC_UV_TRANSFORM: u32 = 0x0A8;
const WC_SURFACE_MATRIX: u32 = 0x0B0;
const WC_PROJECTION: u32 = 0x0E0;
const WC_POSITIONS: u32 = 0x120;
const WC_VECTORS: u32 = 0x5A0;
const WC_UV: u32 = 0xA20;
const WS_STATUS: u32 = 0x0C;
const WS_SHOWN: u32 = 0x08;

fn write_floats(memory: &mut Memory, at: u32, values: &[f32]) -> bool {
    values.iter().enumerate().all(|(i, v)| write_f32(memory, at + i as u32 * 4, *v))
}

/// tells the hook, or stops telling it, what a remote slot's painting shows.
#[derive(Default)]
pub struct WallWriter {
    phase_seq: u32,
    surface_seq: u32,
    #[allow(dead_code)]
    sound_seq: u32,
    phases: Option<[Option<Phase>; 3]>,
    surface: Option<Surface>,
}

impl WallWriter {
    /// the other Link heard going into the wall (1) or out of it (2), where
    /// his painting was last put.
    #[allow(dead_code)]
    pub fn sound(&mut self, memory: &mut Memory, block: u32, slot: u32, which: u32) {
        let at = block + WALL_CTRL_BASE + slot * WALL_CTRL_SIZE;
        self.sound_seq = self.sound_seq.wrapping_add(1).max(1);
        let _ = write_u32(memory, at + WC_SOUND, which) && write_u32(memory, at + WC_SOUND_SEQ, self.sound_seq);
    }

    pub fn write(&mut self, memory: &mut Memory, block: u32, slot: u32, painting: Option<(&WallState, u8, u32)>) {
        let at = block + WALL_CTRL_BASE + slot * WALL_CTRL_SIZE;
        let Some((state, course, stage)) = painting.filter(|(state, _, _)| state.sane()) else {
            let _ = write_u32(memory, at + WC_LEASE, 0);
            self.phases = None;
            self.surface = None;
            return;
        };
        let _ = write_u32(memory, at, WALL_CTRL_MAGIC)
            && write_u32(memory, at + WC_COURSE, course as u32)
            && write_u32(memory, at + WC_STAGE, stage)
            && write_u32(memory, at + WC_VARIANT, state.variant as u32)
            && write_floats(memory, at + WC_MATRIX, &state.matrix)
            && write_floats(memory, at + WC_SCALE, &state.scale);
        let mask = state.meshes.iter().enumerate().filter(|(_, shown)| **shown).fold(0u64, |mask, (i, _)| mask | 1 << i);
        let _ = write_u32(memory, at + WC_MESH_MASK, mask as u32) && write_u32(memory, at + WC_MESH_MASK + 4, (mask >> 32) as u32) && write_u32(memory, at + WC_MESH_COUNT, state.meshes.len() as u32);
        if self.phases != Some(state.phases) {
            self.phases = Some(state.phases);
            for (i, phase) in state.phases.iter().enumerate() {
                let p = at + WC_PHASES + i as u32 * WC_PHASE_SIZE;
                match phase {
                    Some(phase) => {
                        let _ = write_u32(memory, p, phase.index) && write_floats(memory, p + 4, &[phase.frame, phase.previous, phase.rate, phase.length]);
                    }
                    None => {
                        let _ = write_u32(memory, p, u32::MAX);
                    }
                }
            }
            self.phase_seq = self.phase_seq.wrapping_add(1).max(1);
            let _ = write_u32(memory, at + WC_PHASE_SEQ, self.phase_seq);
        }
        if let Some(surface) = state.surface.as_ref().filter(|s| self.surface.as_ref() != Some(*s)) {
            let written = write_floats(memory, at + WC_POSITIONS, &surface.positions)
                && write_floats(memory, at + WC_VECTORS, &surface.vectors)
                && write_floats(memory, at + WC_UV, &surface.uv)
                && write_floats(memory, at + WC_UV_TRANSFORM, &surface.uv_transform.unwrap_or([1.0, 0.0]))
                && write_floats(memory, at + WC_SURFACE_MATRIX, &surface.matrix)
                && write_floats(memory, at + WC_PROJECTION, &surface.projection)
                && write_u32(memory, at + WC_TRIANGLES, surface.triangles);
            if written {
                self.surface = Some(surface.clone());
                self.surface_seq = self.surface_seq.wrapping_add(1).max(1);
                let _ = write_u32(memory, at + WC_SURFACE_SEQ, self.surface_seq);
            }
        }
        let _ = write_u32(memory, at + WC_LEASE, LEASE);
    }
}

/// the dyed copies of the paintings' tunic textures, between the hook's
/// state and its heap.
const PALETTE_START: u32 = 0x4000;
const PALETTE_END: u32 = 0x0008_0000;
#[allow(dead_code)]
const WC_SOUND_SEQ: u32 = 0x110;
#[allow(dead_code)]
const WC_SOUND: u32 = 0x114;
const WC_BINDING_COUNT: u32 = 0xD20;
#[allow(dead_code)]
const WC_BINDINGS: u32 = 0xD24;
const BINDINGS_MOST: usize = 64;
const WALL_LOCAL_BINDINGS: u32 = 0x3B00;
const LOCAL_MOST: usize = 96;
const _: () = assert!(WALL_EFX_BASE + WALL_EFX_CAP * 32 <= WALL_LOCAL_BINDINGS);
const _: () = assert!(WALL_LOCAL_BINDINGS + 4 + LOCAL_MOST as u32 * 8 <= PALETTE_START);
const WS_READY: u32 = 0x04;
const WS_FLAT: u32 = 0x20;
const TEXTURE_BYTES: usize = 128 * 128;
/// a texture shows the tunic when this many halves of its blocks are green.
const GREEN_HALVES: usize = 48;

/// a material texture unit of a flat Link that shows the tunic: where the
/// material names its commands, the game's commands, and its texture.
#[derive(Debug, Clone)]
struct Clothing {
    commands: u32,
    words: Vec<u32>,
    texture: u32,
}

fn green_half([r, g, b]: [i32; 3]) -> bool {
    g > r + 6 && g >= b && g >= 40
}

/// the halves of each block of an ETC1A4 texture that are green.
fn green_mask(texture: &[u8]) -> Vec<[bool; 2]> {
    (0..texture.len() / 16).map(|block| crate::albw_dye::bases(crate::albw_dye::colour_word(texture, block * 16)).map(green_half)).collect()
}

/// how a colour turns the painting's green: the dyes as they are, the
/// game's mails by the swatch they show.
fn painting_dye(colour: crate::settings::LinkColour) -> Option<crate::albw_dye::Dye> {
    use crate::albw_dye::{hsv, swatch, Dye, Look, DYE_LIST, TUNIC_GREEN};
    match colour.look() {
        Look::Game(0) => None,
        Look::Game(_) => {
            let rgb = |c: [u8; 3]| c.map(|v| v as i32);
            let (hue, saturation, value) = hsv(rgb(swatch(colour)));
            let (_, green_saturation, green_value) = hsv(rgb(TUNIC_GREEN));
            Some(Dye { hue, saturation: saturation / green_saturation, value: value / green_value, lift: 0.0 })
        }
        Look::Dye(index) => Some(DYE_LIST[index]),
    }
}

fn dye_painting_texture(texture: &[u8], dye: crate::albw_dye::Dye) -> Vec<u8> {
    use crate::albw_dye::{bases, colour_word, dyed, with_bases};
    let mut out = texture.to_vec();
    for (index, halves) in green_mask(texture).iter().enumerate() {
        if !halves[0] && !halves[1] {
            continue;
        }
        let at = index * 16;
        let word = colour_word(texture, at);
        let base = bases(word);
        let colours: [[i32; 3]; 2] = std::array::from_fn(|side| if halves[side] { dyed(base[side], dye) } else { base[side] });
        out[at + 8..at + 16].copy_from_slice(&with_bases(word, colours).to_le_bytes());
    }
    out
}

/// the paintings in the colours their players wear: dyed copies of the
/// flat Links' tunic textures in the FRESCWAL block, and which material
/// commands to bind to them.
#[derive(Default)]
pub struct Palette {
    block: u32,
    next: u32,
    /// a field's own commands, the game's, by the field.
    originals: std::collections::HashMap<u32, Clothing>,
    /// dyed commands, by the game's commands and the colour.
    dyed: std::collections::HashMap<(u32, u32), u32>,
    /// the bindings last given each remote slot, and for which models and colour.
    remote: [Option<([u32; 2], u32)>; 2],
    local: Option<([u32; 4], u32)>,
    local_fields: Vec<u32>,
    local_pairs: Vec<(u32, u32)>,
    /// times the game put its own commands back on the player's painting.
    rewritten: u32,
}

impl Palette {
    fn reset(&mut self, block: u32) {
        *self = Palette { block, next: block + PALETTE_START, ..Palette::default() };
    }

    fn mine(&self, address: u32) -> bool {
        address >= self.block + PALETTE_START && address < self.block + PALETTE_END
    }

    fn alloc(&mut self, size: u32, alignment: u32) -> Option<u32> {
        let at = (self.next + alignment - 1) & !(alignment - 1);
        (at + size <= self.block + PALETTE_END).then(|| {
            self.next = at + size;
            at
        })
    }

    /// the material texture units of a model that show the tunic.
    fn clothing(&mut self, memory: &mut Memory, model: u32) -> Vec<(u32, Clothing)> {
        let mut found = Vec::new();
        let Some(wrapper) = read_u32(memory, model + 0x20).filter(|&w| is_heap_ptr(w)) else { return found };
        let (Some(table), Some(count)) = (read_u32(memory, wrapper), read_u32(memory, wrapper + 4)) else { return found };
        if !is_heap_ptr(table) || !(1..=16).contains(&count) {
            return found;
        }
        for material in 0..count {
            for (unit, registers) in crate::albw_dye::UNITS.iter().enumerate() {
                let field = table + material * 0x154 + 0x13C + unit as u32 * 8;
                let Some(current) = read_u32(memory, field).filter(|&c| is_heap_ptr(c)) else { continue };
                if self.mine(current) {
                    if let Some(original) = self.originals.get(&field) {
                        found.push((field, original.clone()));
                    }
                    continue;
                }
                let Some(n) = read_u32(memory, field + 4).filter(|n| (8..=64).contains(n)) else { continue };
                let Some(words) = (0..n).map(|i| read_u32(memory, current + i * 4)).collect::<Option<Vec<u32>>>() else { continue };
                let expected = [0x0080_0080, 0xF_0000 | registers[0], 0, 0x4_0000 | registers[1], words[4], 0xF_0000 | registers[2], crate::albw_dye::ETC1A4, 0xF_0000 | registers[3]];
                if words[..8] != expected {
                    continue;
                }
                let texture = words[4] << 3;
                let mut bytes = vec![0u8; TEXTURE_BYTES];
                memory.read_physical(texture, &mut bytes);
                if green_mask(&bytes).iter().flatten().filter(|green| **green).count() < GREEN_HALVES {
                    continue;
                }
                let clothing = Clothing { commands: current, words, texture };
                self.originals.insert(field, clothing.clone());
                found.push((field, clothing));
            }
        }
        found
    }

    /// commands like the game's for this unit, reading its texture dyed.
    fn dyed_commands(&mut self, memory: &mut Memory, linear_base: u32, clothing: &Clothing, colour: crate::settings::LinkColour, dye: crate::albw_dye::Dye) -> Option<u32> {
        let key = (clothing.commands, colour.look().word());
        if let Some(&commands) = self.dyed.get(&key) {
            return Some(commands);
        }
        let mut texture = vec![0u8; TEXTURE_BYTES];
        memory.read_physical(clothing.texture, &mut texture);
        let dyed = dye_painting_texture(&texture, dye);
        let at = self.alloc(TEXTURE_BYTES as u32, 128)?;
        memory.write_bytes(at, &dyed);
        let physical = crate::albw_dye::FCRAM_PADDR + (at - linear_base);
        let commands = self.alloc(clothing.words.len() as u32 * 4, 16)?;
        for (i, word) in clothing.words.iter().enumerate() {
            let _ = write_u32(memory, commands + i as u32 * 4, if i == 4 { physical >> 3 } else { *word });
        }
        self.dyed.insert(key, commands);
        Some(commands)
    }

    /// the bindings that show these models in a colour.
    fn bindings(&mut self, memory: &mut Memory, linear_base: u32, models: &[u32], colour: crate::settings::LinkColour) -> Vec<(u32, u32)> {
        let dye = painting_dye(colour);
        let mut out = Vec::new();
        for &model in models.iter().filter(|&&m| is_heap_ptr(m)) {
            for (field, clothing) in self.clothing(memory, model) {
                let commands = match dye {
                    None => Some(clothing.commands),
                    Some(dye) => self.dyed_commands(memory, linear_base, &clothing, colour, dye),
                };
                if let Some(commands) = commands {
                    out.push((field, commands));
                }
            }
        }
        out
    }

    fn write_list(memory: &mut Memory, at: u32, pairs: &[(u32, u32)], most: usize) {
        let pairs = &pairs[..pairs.len().min(most)];
        for (i, (field, commands)) in pairs.iter().enumerate() {
            let _ = write_u32(memory, at + 4 + i as u32 * 8, *field) && write_u32(memory, at + 8 + i as u32 * 8, *commands);
        }
        let _ = write_u32(memory, at, pairs.len() as u32);
    }

    /// keeps the bindings of each remote slot's painting and of the player's
    /// own up to date.
    pub fn frame(&mut self, memory: &mut Memory, linear_base: u32, block: u32, player: u32, local: crate::settings::LinkColour, remote: [Option<crate::settings::LinkColour>; 2]) {
        if self.block != block {
            self.reset(block);
        }
        for (slot, colour) in remote.iter().enumerate() {
            let state = block + WALL_STATE_BASE + slot as u32 * WALL_STATE_SIZE;
            let models = [read_u32(memory, state + WS_FLAT).unwrap_or(0), read_u32(memory, state + WS_FLAT + 4).unwrap_or(0)];
            let ready = read_u32(memory, state + WS_READY) == Some(1);
            let want = colour.filter(|_| ready).map(|colour| (models, colour.look().word()));
            if want == self.remote[slot] {
                continue;
            }
            self.remote[slot] = want;
            let pairs = match colour.filter(|_| ready) {
                Some(colour) => self.bindings(memory, linear_base, &models, colour),
                None => Vec::new(),
            };
            if tracing() {
                log::info!("wall: slot {slot} painting in {:?}, {} tunic textures bound, models {:08X?}", colour.filter(|_| ready), pairs.len(), models);
            }
            Self::write_list(memory, block + WALL_CTRL_BASE + slot as u32 * WALL_CTRL_SIZE + WC_BINDING_COUNT, &pairs, BINDINGS_MOST);
        }
        let wall = is_heap_ptr(player).then(|| wall_of(memory, player)).flatten();
        let models: [u32; 4] = std::array::from_fn(|variant| wall.and_then(|wall| flat_of(memory, wall, variant as u32)).unwrap_or(0));
        let want = Some((models, local.look().word()));
        if want != self.local && models != [0; 4] {
            self.local = want;
            let pairs = self.bindings(memory, linear_base, &models, local);
            self.local_fields = pairs.iter().map(|(field, _)| *field).collect();
            self.local_pairs = pairs.clone();
            if tracing() {
                log::info!("wall: own painting in {local:?}, {} tunic textures bound, models {models:08X?}", pairs.len());
            }
            for (field, commands) in &pairs {
                let _ = write_u32(memory, *field, *commands);
            }
            Self::write_list(memory, block + WALL_LOCAL_BINDINGS, &pairs, LOCAL_MOST);
        }
        let listed = self.local_pairs.len().min(LOCAL_MOST) as u32;
        if listed != 0 && read_u32(memory, block + WALL_LOCAL_BINDINGS) != Some(listed) {
            log::warn!("wall: own painting's bindings were overwritten, written again");
            let pairs = self.local_pairs.clone();
            Self::write_list(memory, block + WALL_LOCAL_BINDINGS, &pairs, LOCAL_MOST);
        }
        // the game's materials bring its green back as it evaluates them
        for (field, commands) in &self.local_pairs {
            let current = read_u32(memory, *field).unwrap_or(0);
            if current != *commands {
                self.rewritten = self.rewritten.wrapping_add(1);
                if tracing() && (self.rewritten <= 8 || self.rewritten % 600 == 0) {
                    let back = self.originals.get(field).is_some_and(|original| original.commands == current);
                    log::info!("wall: own painting's colour undone ({} times), field {field:08X} back to {}", self.rewritten, if back { "the game's" } else { "something else" });
                }
                let _ = write_u32(memory, *field, *commands);
            }
        }
    }

    /// the player's own painting back in the game's colours.
    pub fn restore(&mut self, memory: &mut Memory) {
        for field in std::mem::take(&mut self.local_fields) {
            if let Some(original) = self.originals.get(&field) {
                if read_u32(memory, field).is_some_and(|current| self.mine(current)) {
                    let _ = write_u32(memory, field, original.commands);
                }
            }
        }
        if self.block != 0 {
            let _ = write_u32(memory, self.block + WALL_LOCAL_BINDINGS, 0);
        }
        self.local = None;
        self.local_pairs.clear();
    }
}

/// whether ALBW wants paintings drawn: FRESC_WALL=0 turns them off.
pub fn enabled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("FRESC_WALL").map_or(true, |value| value.trim() != "0"))
}

fn tracing() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("FRESC_TRACE_WALL").is_ok_and(|value| value == "1"))
}

/// whether the block is kept at all: for the paintings, or for the traces.
pub fn wanted() -> bool {
    enabled() || tracing()
}

pub fn set_enabled(memory: &mut Memory, block: u32, on: bool) {
    let _ = write_u32(memory, block + WALL_ENABLED, on as u32);
}

/// what the hook did with a slot's painting, for the traces.
pub fn hook_state(memory: &mut Memory, block: u32, slot: u32) -> (u32, bool, u32) {
    let state = block + WALL_STATE_BASE + slot * WALL_STATE_SIZE;
    (read_u32(memory, state + WS_STATUS).unwrap_or(0), read_u32(memory, state + WS_SHOWN) == Some(1), read_u32(memory, block + WALL_HEARTBEAT).unwrap_or(0))
}

/// FRESC_TRACE_WALL=1: what of the painting this game has, and the painting
/// its Link is, whenever that changes and each second while he is one.
#[derive(Default)]
pub struct WallProbe {
    last: Option<(Loaded, bool, Option<u8>, u32, u16)>,
    frames: u32,
    effects: u32,
    hook: Option<[(u32, bool); 2]>,
}

const WALL_EFX_HEAD: u32 = 0x3800;
const WALL_EFX_BASE: u32 = 0x3840;
const WALL_EFX_CAP: u32 = 16;

impl WallProbe {
    /// the effects this game's Link asked for since, by name, and what the
    /// hook did with each slot's painting.
    fn hook_trace(&mut self, memory: &mut Memory) {
        let block = read_u32(memory, COOP_WALL_BLOCK).unwrap_or(0);
        let mut magic = [0u8; 8];
        if !is_heap_ptr(block) || read_u32(memory, block).is_none() {
            return;
        }
        memory.read_bytes(block, &mut magic);
        if magic != WALL_MAGIC {
            return;
        }
        let head = read_u32(memory, block + WALL_EFX_HEAD).unwrap_or(0);
        if head.wrapping_sub(self.effects) > WALL_EFX_CAP {
            self.effects = head.wrapping_sub(WALL_EFX_CAP);
        }
        while self.effects != head {
            self.effects = self.effects.wrapping_add(1);
            let entry = block + WALL_EFX_BASE + (self.effects % WALL_EFX_CAP) * 32;
            let mut name = [0u8; 32];
            memory.read_bytes(entry, &mut name);
            let end = name.iter().position(|b| *b == 0).unwrap_or(32);
            log::info!("wall: effect {}", String::from_utf8_lossy(&name[..end]));
        }
        let hook = [hook_state(memory, block, 0), hook_state(memory, block, 1)].map(|(status, shown, _)| (status, shown));
        if self.hook != Some(hook) {
            self.hook = Some(hook);
            log::info!("wall: hook slots {hook:?} (status, shown), heartbeat {}", hook_state(memory, block, 0).2);
        }
    }

    pub fn frame(&mut self, memory: &mut Memory, player: u32, merged: bool, action: u16) {
        self.hook_trace(memory);
        if !is_heap_ptr(player) {
            return;
        }
        let have = loaded(memory, player);
        let state = read(memory, player);
        let triangles = state.as_ref().and_then(|s| s.surface.as_ref()).map_or(0, |s| s.triangles);
        let now = (have, merged, state.as_ref().map(|s| s.variant), triangles, action);
        self.frames = self.frames.wrapping_add(1);
        if self.last != Some(now) || (merged && self.frames % 60 == 0) {
            self.last = Some(now);
            let surface = state.as_ref().and_then(|s| s.surface.as_ref());
            let bytes = surface.map_or(0, |s| (s.positions.len() + s.vectors.len() + s.uv.len() + 24) * 4);
            log::info!(
                "wall: loaded {:?}, merged {merged}, action {action}, variant {:?}, meshes {:?}, phases {:?}, triangles {triangles} ({bytes} bytes), mirror {:?}, at {:?}",
                have,
                state.as_ref().map(|s| s.variant),
                state.as_ref().map(|s| s.meshes.iter().filter(|m| **m).count()),
                state.as_ref().map(|s| s.phases.map(|p| p.map(|p| (p.index, p.frame)))),
                surface.and_then(|s| s.uv_transform),
                state.as_ref().map(|s| [s.matrix[3], s.matrix[7], s.matrix[11]]),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::albw_native::write_u32;
    use zakuro_core::memory::{MemoryRegion, MemoryState, Permission};

    fn memory() -> Memory {
        let mut memory = Memory::new(false, 64 * 1024 * 1024);
        let block = memory.phys.allocate(MemoryRegion::Base, 0x10000).unwrap();
        memory.map(0x0810_0000, block.addr, 0x10000, Permission::RW, MemoryState::Private);
        memory
    }

    fn painting(frame: f32, triangles: u32) -> WallState {
        let n = triangles as usize;
        WallState {
            variant: 0,
            scale: [1.0; 3],
            matrix: [1.0, 0.0, 0.0, 5.0, 0.0, 1.0, 0.0, 0.05, 0.0, 0.0, 1.0, 58.5],
            meshes: vec![true, false, true],
            phases: [Some(Phase { index: 0, frame, previous: frame - 1.0, rate: 1.0, length: 30.0 }), None, None],
            surface: Some(Surface { triangles, positions: vec![1.0; n * 9], vectors: vec![0.0, 0.0, 1.0].repeat(n * 3), uv: vec![0.5; n * 6], matrix: [0.0; 12], projection: [0.0; 12], uv_transform: Some([-1.0, 1.0]) }),
        }
    }

    #[test]
    fn the_hook_is_told_a_new_phase_or_surface_only_when_it_changes() {
        let mut memory = memory();
        let block = 0x0810_0000;
        let at = block + WALL_CTRL_BASE + WALL_CTRL_SIZE;
        let mut writer = WallWriter::default();
        let first = painting(3.0, 8);
        writer.write(&mut memory, block, 1, Some((&first, 0, 26)));
        assert_eq!(read_u32(&mut memory, at), Some(WALL_CTRL_MAGIC));
        assert_eq!(read_u32(&mut memory, at + WC_LEASE), Some(LEASE));
        assert_eq!(read_u32(&mut memory, at + WC_MESH_MASK), Some(0b101));
        assert_eq!(read_u32(&mut memory, at + WC_TRIANGLES), Some(8));
        let (phase_seq, surface_seq) = (read_u32(&mut memory, at + WC_PHASE_SEQ), read_u32(&mut memory, at + WC_SURFACE_SEQ));
        assert!(phase_seq.is_some_and(|s| s != 0) && surface_seq.is_some_and(|s| s != 0));
        writer.write(&mut memory, block, 1, Some((&first, 0, 26)));
        assert_eq!(read_u32(&mut memory, at + WC_PHASE_SEQ), phase_seq, "the same phases are not told again");
        assert_eq!(read_u32(&mut memory, at + WC_SURFACE_SEQ), surface_seq);
        writer.write(&mut memory, block, 1, Some((&painting(4.0, 8), 0, 26)));
        assert_ne!(read_u32(&mut memory, at + WC_PHASE_SEQ), phase_seq);
        assert_eq!(read_u32(&mut memory, at + WC_SURFACE_SEQ), surface_seq);
        writer.write(&mut memory, block, 1, None);
        assert_eq!(read_u32(&mut memory, at + WC_LEASE), Some(0));
    }

    /// an ETC1A4 block: alpha, then a colour word in individual mode with
    /// both halves in one 4-bit colour.
    fn block(alpha: u8, [r, g, b]: [u64; 3]) -> [u8; 16] {
        let mut out = [alpha; 16];
        let word = (r << 60) | (g << 52) | (b << 44) | (r << 56) | (g << 48) | (b << 40);
        out[8..].copy_from_slice(&word.to_le_bytes());
        out
    }

    #[test]
    fn only_the_green_of_a_painting_is_dyed() {
        use crate::settings::LinkColour;
        let texture: Vec<u8> = [block(0x3C, [4, 9, 3]), block(0xF0, [8, 8, 8])].concat();
        assert_eq!(green_mask(&texture), vec![[true, true], [false, false]]);
        assert!(painting_dye(LinkColour::Green).is_none(), "green is the game's own");
        let dyed = dye_painting_texture(&texture, painting_dye(LinkColour::Blue).unwrap());
        assert_eq!(dyed[..8], texture[..8], "alpha kept");
        assert_ne!(dyed[8..16], texture[8..16], "the green block dyed");
        assert_eq!(dyed[16..], texture[16..], "the grey one kept");
        let [r, g, b] = crate::albw_dye::bases(crate::albw_dye::colour_word(&dyed, 0))[0];
        assert!(b > r && b > g, "blue now, {r} {g} {b}");
    }

    #[test]
    fn a_surface_too_large_for_the_hook_is_not_sent() {
        assert!(painting(1.0, 8).sane());
        let large = painting(1.0, SENT_TRIANGLES + 1);
        assert!(!large.sane());
        let sent = large.for_sending();
        assert!(sent.surface.is_none() && sent.sane());
    }

    #[test]
    fn a_link_without_his_wall_resources_has_none() {
        let mut memory = memory();
        let player = 0x0810_0000;
        assert_eq!(loaded(&mut memory, player), Loaded::default());
        assert!(read(&mut memory, player).is_none());
    }

    #[test]
    fn the_wall_object_must_name_its_player() {
        let mut memory = memory();
        let (player, controller, wall, flat) = (0x0810_0000, 0x0810_1000, 0x0810_2000, 0x0810_3000);
        assert!(write_u32(&mut memory, player + OFF_CONTROLLER, controller));
        assert!(write_u32(&mut memory, controller + OFF_WALL, wall));
        assert!(write_u32(&mut memory, wall, player + 4));
        assert!(write_u32(&mut memory, wall + WALL_SLOTS + SLOT_SIZE, flat));
        assert!(write_u32(&mut memory, flat, FLAT_VTABLE));
        assert_eq!(loaded(&mut memory, player), Loaded::default(), "someone else's wall");
        assert!(write_u32(&mut memory, wall, player));
        assert_eq!(loaded(&mut memory, player), Loaded { wall: true, flats: 0b10, fresco: false });
    }
}
