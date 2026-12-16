//! Tunics of colours the game does not have, for co-op: dyed copies of
//! Link's own tunic texture, made at runtime from the player's game and
//! never stored anywhere else.
//!
//! Link's model takes its tunic from a texture-pattern animation over the
//! resource Link_Change, three textures for the green tunic and the blue and
//! red mails. ALBW compares the green and red ones, finds the blocks that
//! differ between them, which are the tunic and the cap, and gives those a
//! new colour, keeping their shading and leaving the rest as it was. Each
//! dye is a copy of the resource whose three frames all name the dyed
//! texture, in linear memory the 3DS's GPU reads, and the hook binds it to a
//! Link's model in place of the game's (see overrides/albw_coop.c).

use zakuro_core::memory::{MemoryRegion, MemoryState, Permission};

use crate::albw_native::{is_heap_ptr, read_u32, write_u32};
use crate::settings::LinkColour;
use crate::Memory;

pub(crate) const FCRAM_PADDR: u32 = 0x2000_0000;
pub(crate) const VRAM_PADDR: u32 = 0x1800_0000;
pub(crate) const VRAM_SIZE: u32 = 0x60_0000;

/// a 128 by 256 ETC1A4 texture and its four smaller sizes.
pub const TEXTURE_LENGTH: usize = 0xAA80;
const TEXTURE_SPAN: u32 = 0xAB00;
/// the block in linear memory: its header, a resource for each slot, then
/// their textures.
const MAGIC: &[u8; 8] = b"FRESCDYE";
const HEADER: u32 = 0x100;
const RESOURCE_SPAN: u32 = 0x100;
const TEXTURES_AT: u32 = 0x1000;
const BLOCK_SIZE: u32 = (TEXTURES_AT + DYES as u32 * TEXTURE_SPAN + 0xFFF) & !0xFFF;
/// the fingerprint of the resource the dyes were made from, in the header.
const FINGERPRINT_AT: u32 = 0x10;
const OUTFITS_AT: u32 = 0x40;
const WEARERS: usize = 1 + crate::albw_coop::SLOTS;
const _: () = assert!(WEARERS * 2 <= DYES);

/// the mailbox's words for the dyes, next to the co-op's, see albw_eur.h.
pub const DYE_BLOCK: u32 = 0x007A_FB08;
pub const DYE_SOURCE: u32 = 0x007A_FB0C;
pub const DYE_OWNER: u32 = 0x007A_FB10;
pub const DYE_COUNT: u32 = 0x007A_FB14;
pub const DYE_TABLE: u32 = 0x007A_FCD0;
pub const DYES: usize = 8;

/// the texture registers of the three texture units, in the order the
/// game's commands set them: size, level of detail, address, format.
pub(crate) const UNITS: [[u32; 4]; 3] = [[0x82, 0x84, 0x85, 0x8E], [0x92, 0x94, 0x95, 0x96], [0x9A, 0x9C, 0x9D, 0x9E]];
pub(crate) const ETC1A4: u32 = 13;

/// how a dye turns the green of the tunic: the hue it takes, and how much
/// its saturation and brightness are scaled, brightness then lifted towards
/// white by `lift`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Dye {
    pub hue: f32,
    pub saturation: f32,
    pub value: f32,
    pub lift: f32,
}

/// the green the tunic mostly is, which a swatch shows dyed.
pub(crate) const TUNIC_GREEN: [u8; 3] = [72, 142, 58];

/// what a colour shows in the menus, as near as one colour says it.
pub fn swatch(colour: LinkColour) -> [u8; 3] {
    match colour.look() {
        Look::Game(0) => TUNIC_GREEN,
        Look::Game(1) => [58, 96, 178],
        Look::Game(_) => [148, 58, 50],
        Look::Dye(index) => {
            let [r, g, b] = dyed([TUNIC_GREEN[0] as i32, TUNIC_GREEN[1] as i32, TUNIC_GREEN[2] as i32], DYE_LIST[index]);
            [r as u8, g as u8, b as u8]
        }
    }
}

/// the dyes, in the order of their resources.
pub const DYE_LIST: [Dye; DYES] = [
    Dye { hue: 0.0, saturation: 1.5, value: 1.3, lift: 0.0 },
    Dye { hue: 276.0, saturation: 1.15, value: 1.1, lift: 0.0 },
    Dye { hue: 44.0, saturation: 1.35, value: 1.45, lift: 0.0 },
    Dye { hue: 22.0, saturation: 1.5, value: 1.4, lift: 0.0 },
    Dye { hue: 330.0, saturation: 0.8, value: 1.5, lift: 0.1 },
    Dye { hue: 182.0, saturation: 1.2, value: 1.1, lift: 0.0 },
    Dye { hue: 220.0, saturation: 0.25, value: 0.42, lift: 0.0 },
    Dye { hue: 40.0, saturation: 0.1, value: 1.2, lift: 0.55 },
];

/// what a colour is made of: a frame of the game's tunic, or a dye.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Look {
    Game(u32),
    Dye(usize),
}

impl Look {
    /// the word the hook is given: the game's frame, or 3 and on for a dye.
    pub fn word(self) -> u32 {
        match self {
            Look::Game(frame) => frame,
            Look::Dye(index) => 3 + index as u32,
        }
    }

    #[cfg(test)]
    pub fn from_word(word: u32) -> Option<Look> {
        match word {
            0..=2 => Some(Look::Game(word)),
            _ => (word - 3 < DYES as u32).then_some(Look::Dye((word - 3) as usize)),
        }
    }
}

pub(crate) fn hsv([r, g, b]: [i32; 3]) -> (f32, f32, f32) {
    let (r, g, b) = (r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0);
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let delta = max - min;
    let hue = if delta <= 0.0 {
        0.0
    } else if max == r {
        60.0 * ((g - b) / delta).rem_euclid(6.0)
    } else if max == g {
        60.0 * ((b - r) / delta + 2.0)
    } else {
        60.0 * ((r - g) / delta + 4.0)
    };
    let saturation = if max <= 0.0 { 0.0 } else { delta / max };
    (hue, saturation, max)
}

fn from_hsv(hue: f32, saturation: f32, value: f32) -> [i32; 3] {
    let c = value * saturation;
    let h = hue.rem_euclid(360.0) / 60.0;
    let x = c * (1.0 - (h % 2.0 - 1.0).abs());
    let (r, g, b) = match h as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let m = value - c;
    [r, g, b].map(|v| ((v + m) * 255.0).round().clamp(0.0, 255.0) as i32)
}

/// a colour of the tunic, dyed.
pub(crate) fn dyed(rgb: [i32; 3], dye: Dye) -> [i32; 3] {
    let (_, saturation, value) = hsv(rgb);
    let value = (value * dye.value).min(1.0);
    let value = value + (1.0 - value) * dye.lift;
    from_hsv(dye.hue, (saturation * dye.saturation).clamp(0.0, 1.0), value.clamp(0.0, 1.0))
}

const MODIFIERS: [[i32; 2]; 8] = [[2, 8], [5, 17], [9, 29], [13, 42], [18, 60], [24, 80], [33, 106], [47, 183]];

fn signed3(value: u64) -> i32 {
    let value = value as i32;
    if value & 4 != 0 {
        value - 8
    } else {
        value
    }
}

/// the two base colours of an ETC1 block, its colour word read as the
/// 3DS stores it.
pub(crate) fn bases(word: u64) -> [[i32; 3]; 2] {
    if word & (1 << 33) != 0 {
        let first = [59, 51, 43].map(|shift| ((word >> shift) & 31) as i32);
        let second: [i32; 3] = std::array::from_fn(|c| (first[c] + signed3((word >> [56, 48, 40][c]) & 7)).clamp(0, 31));
        [first, second].map(|rgb| rgb.map(|v| (v << 3) | (v >> 2)))
    } else {
        [[60, 52, 44], [56, 48, 40]].map(|shifts| shifts.map(|shift| ((word >> shift) & 15) as i32 * 17))
    }
}

/// which of the block's halves pixel i, at x * 4 + y, is in.
fn half(word: u64, i: usize) -> usize {
    let (x, y) = (i / 4, i % 4);
    if word & (1 << 32) != 0 {
        (y >= 2) as usize
    } else {
        (x >= 2) as usize
    }
}

/// the sixteen pixels of an ETC1 block.
fn pixels(word: u64) -> [[i32; 3]; 16] {
    let base = bases(word);
    let tables = [((word >> 37) & 7) as usize, ((word >> 34) & 7) as usize];
    std::array::from_fn(|i| {
        let side = half(word, i);
        let modifier = MODIFIERS[tables[side]];
        let delta = match ((word >> (i + 16)) & 1, (word >> i) & 1) {
            (0, 0) => modifier[0],
            (0, _) => modifier[1],
            (_, 0) => -modifier[0],
            _ => -modifier[1],
        };
        base[side].map(|v| (v + delta).clamp(0, 255))
    })
}

/// the block's word with new base colours, kept differential when they
/// still fit, else each half on its own.
pub(crate) fn with_bases(mut word: u64, colours: [[i32; 3]; 2]) -> u64 {
    let q5 = colours.map(|rgb| rgb.map(|v| (v * 31 + 127) / 255));
    let deltas: [i32; 3] = std::array::from_fn(|c| q5[1][c] - q5[0][c]);
    word &= !(0xFF_FFFFu64 << 40);
    if word & (1 << 33) != 0 && deltas.iter().all(|delta| (-4..=3).contains(delta)) {
        for c in 0..3 {
            let shift = [56, 48, 40][c];
            word |= (((q5[0][c] as u64) << 3) | (deltas[c] as u64 & 7)) << shift;
        }
    } else {
        word &= !(1u64 << 33);
        for (rgb, shifts) in colours.iter().zip([[60, 52, 44], [56, 48, 40]]) {
            for (v, shift) in rgb.iter().zip(shifts) {
                word |= (((v + 8) / 17).clamp(0, 15) as u64) << shift;
            }
        }
    }
    word
}

pub(crate) fn colour_word(texture: &[u8], block: usize) -> u64 {
    u64::from_le_bytes(texture[block + 8..block + 16].try_into().expect("eight bytes"))
}

/// the halves of each block that are the tunic: those that differ between
/// the green tunic and the red mail and are green in the first.
pub fn tunic_mask(green: &[u8], red: &[u8]) -> Vec<[bool; 2]> {
    (0..green.len().min(red.len()) / 16)
        .map(|index| {
            let (g, r) = (colour_word(green, index * 16), colour_word(red, index * 16));
            if g == r {
                return [false; 2];
            }
            let (pg, pr) = (pixels(g), pixels(r));
            let base = bases(g);
            std::array::from_fn(|side| {
                let changed = (0..16).filter(|&i| half(g, i) == side && (0..3).map(|c| (pg[i][c] - pr[i][c]).abs()).sum::<i32>() > 30).count();
                let [red, green, blue] = base[side];
                changed >= 4 && green > red + 6 && green >= blue
            })
        })
        .collect()
}

/// the green texture with its tunic dyed.
pub fn dye_texture(green: &[u8], mask: &[[bool; 2]], dye: Dye) -> Vec<u8> {
    let mut out = green.to_vec();
    for (index, halves) in mask.iter().enumerate() {
        if !halves[0] && !halves[1] {
            continue;
        }
        let at = index * 16;
        let word = colour_word(green, at);
        let base = bases(word);
        let colours: [[i32; 3]; 2] = std::array::from_fn(|side| if halves[side] { dyed(base[side], dye) } else { base[side] });
        out[at + 8..at + 16].copy_from_slice(&with_bases(word, colours).to_le_bytes());
    }
    out
}

/// the game's tunic resource and what of it a dye copies.
#[derive(Debug, Clone, PartialEq)]
struct Source {
    resource: u32,
    header: [u32; 6],
    track: u32,
    /// the green tunic's descriptor, and its three texture units' commands.
    descriptor: u32,
    descriptor_words: [u32; 8],
    commands: [[u32; 12]; 3],
    /// Original texture addresses in VRAM.
    green: u32,
    blue: u32,
    red: u32,
}

impl Source {
    /// what the dyes were made from, for a header to say.
    fn fingerprint(&self) -> [u32; 11] {
        [self.resource, self.header[0], self.header[1], self.header[2], self.header[4], self.descriptor, self.descriptor_words[0], self.descriptor_words[2], self.green, self.red, self.blue]
    }
}

fn read_words<const N: usize>(memory: &mut Memory, at: u32) -> Option<[u32; N]> {
    let mut words = [0u32; N];
    for (i, word) in words.iter_mut().enumerate() {
        *word = read_u32(memory, at + i as u32 * 4)?;
    }
    Some(words)
}

/// the physical address a descriptor's three units read their texture from,
/// and their commands, none unless they are the ETC1A4 tunic's.
fn texture_of(memory: &mut Memory, descriptor: u32) -> Option<(u32, [u32; 8], [[u32; 12]; 3])> {
    let words = read_words::<8>(memory, descriptor)?;
    let mut commands = [[0u32; 12]; 3];
    let mut address = None;
    for (unit, registers) in UNITS.iter().enumerate() {
        let block = words[unit * 2];
        let command = read_words::<12>(memory, block)?;
        let expected = [0x80_0100, 0xF_0000 | registers[0], 0x4_0000, 0x4_0000 | registers[1], command[4], 0xF_0000 | registers[2], ETC1A4, 0xF_0000 | registers[3]];
        if command[..8] != expected || address.is_some_and(|address| address != command[4]) {
            return None;
        }
        address = Some(command[4]);
        commands[unit] = command;
    }
    let physical = address? << 3;
    (physical >= VRAM_PADDR && physical + TEXTURE_LENGTH as u32 <= VRAM_PADDR + VRAM_SIZE).then_some((physical, words, commands))
}

fn read_source(memory: &mut Memory, resource: u32) -> Option<Source> {
    if !is_heap_ptr(resource) {
        return None;
    }
    let header = read_words::<6>(memory, resource)?;
    let [raw, _, bindings, count, table, textures] = header;
    if count != 1 || textures != 3 || !is_heap_ptr(raw) || !is_heap_ptr(bindings) || !is_heap_ptr(table) {
        return None;
    }
    let name = read_u32(memory, raw).filter(|&name| is_heap_ptr(name))?;
    let mut text = [0u8; 12];
    memory.read_bytes(name, &mut text);
    if &text != b"Link_Change\0" {
        return None;
    }
    let [green, blue, red] = read_words::<3>(memory, table)?;
    let (green_texture, descriptor_words, commands) = texture_of(memory, green)?;
    let (blue_texture, _, _) = texture_of(memory, blue)?;
    let (red_texture, _, _) = texture_of(memory, red)?;
    Some(Source { resource, header, track: read_u32(memory, bindings)?, descriptor: green, descriptor_words, commands, green: green_texture, blue: blue_texture, red: red_texture })
}

/// the resource a model of Link's takes its tunic from, and where that is
/// kept.
pub fn tunic_resource(memory: &mut Memory, model: u32) -> Option<(u32, u32)> {
    let animation = read_u32(memory, model + 0x18).filter(|&animation| is_heap_ptr(animation))?;
    let state = read_u32(memory, animation + 0x14).filter(|&state| is_heap_ptr(state))?;
    Some((state, read_u32(memory, state + 4)?))
}

/// the dyes' block named by the mailbox, when it is one of ALBW's and
/// linear memory as the GPU expects it.
fn find_block(memory: &mut Memory, linear_base: u32) -> Option<u32> {
    let block = read_u32(memory, DYE_BLOCK)?;
    if block < linear_base || block % 0x1000 != 0 {
        return None;
    }
    let mapping = *memory.mapping_at(block)?;
    if mapping.state != MemoryState::Continuous || mapping.paddr + (block - mapping.base) != FCRAM_PADDR + (block - linear_base) || block + BLOCK_SIZE > mapping.base + mapping.size {
        return None;
    }
    let mut magic = [0u8; 8];
    memory.read_bytes(block, &mut magic);
    (&magic == MAGIC).then_some(block)
}

/// linear memory for the dyes, as the game would have it from the kernel.
fn allocate(memory: &mut Memory, linear_base: u32) -> Option<u32> {
    let block = memory.phys.allocate(MemoryRegion::Application, BLOCK_SIZE).or_else(|| memory.phys.allocate(MemoryRegion::System, BLOCK_SIZE))?;
    let vaddr = linear_base + (block.addr - FCRAM_PADDR);
    memory.map(vaddr, block.addr, block.size, Permission::RW, MemoryState::Continuous);
    let mut header = vec![0u8; HEADER as usize];
    header[..8].copy_from_slice(MAGIC);
    memory.write_bytes(vaddr, &header);
    Some(vaddr)
}

fn write_words(memory: &mut Memory, at: u32, words: &[u32]) {
    let bytes: Vec<u8> = words.iter().flat_map(|word| word.to_le_bytes()).collect();
    memory.write_bytes(at, &bytes);
}

/// Rebuild the descriptors once per resource. Fill their textures on demand.
fn build(memory: &mut Memory, linear_base: u32, block: u32, source: &Source) {
    write_words(memory, block + FINGERPRINT_AT, &[0; 11]);
    write_words(memory, block + OUTFITS_AT, &[0; WEARERS]);
    for index in 0..DYES {
        let texture = block + TEXTURES_AT + index as u32 * TEXTURE_SPAN;
        let physical = FCRAM_PADDR + (texture - linear_base);
        let resource = block + HEADER + index as u32 * RESOURCE_SPAN;
        let [raw, model, _, _, _, _] = source.header;
        write_words(memory, resource, &[raw, model, resource + 0x20, 1, resource + 0x30, 3]);
        write_words(memory, resource + 0x20, &[source.track]);
        let descriptor = resource + 0x50;
        write_words(memory, resource + 0x30, &[descriptor; 3]);
        let mut words = source.descriptor_words;
        for unit in 0..3 {
            let commands = resource + 0x70 + unit as u32 * 0x30;
            words[unit * 2] = commands;
            let mut command = source.commands[unit];
            command[4] = physical >> 3;
            write_words(memory, commands, &command);
        }
        write_words(memory, descriptor, &words);
    }
    write_words(memory, block + FINGERPRINT_AT, &source.fingerprint());
}

/// Keep two descriptors per player so a changed outfit always rebinds a
/// different texture. The cache travels with the block in save states.
fn dress(memory: &mut Memory, source: &Source, block: u32, wearer: usize, outfit: LinkColour) -> Option<Look> {
    let Look::Dye(dye) = outfit.look() else { return Some(outfit.look()) };
    let key = block + OUTFITS_AT + wearer as u32 * 4;
    let previous = read_u32(memory, key)?;
    let id = u32::from(outfit.id());
    let changed = previous >> 1 != id;
    let bank = (previous & 1) ^ u32::from(changed);
    let slot = 2 * wearer + bank as usize;
    if changed {
        let read = |memory: &mut Memory, address| {
            let mut bytes = vec![0u8; TEXTURE_LENGTH];
            memory.read_physical(address, &mut bytes).then_some(bytes)
        };
        let green = read(memory, source.green)?;
        let red = read(memory, source.red)?;
        let mut mask = tunic_mask(&green, &red);
        let base = match outfit.skin() {
            LinkColour::Green => green,
            mail => {
                let cloth = if mail == LinkColour::Blue { read(memory, source.blue)? } else { red };
                // ETC1 may split a blue or red block along the opposite axis.
                for (i, sides) in mask.iter_mut().enumerate() {
                    let g = colour_word(&green, i * 16);
                    let m = colour_word(&cloth, i * 16);
                    if sides[0] != sides[1] && half(g, 2) != half(m, 2) {
                        let colours = bases(m);
                        *sides = colours.map(|[r, g, b]| if mail == LinkColour::Blue { b > g && b > r } else { r > g && r > b });
                    }
                }
                cloth
            }
        };
        let texture = dye_texture(&base, &mask, DYE_LIST[dye]);
        memory.write_bytes(block + TEXTURES_AT + slot as u32 * TEXTURE_SPAN, &texture);
        if !write_u32(memory, key, (id << 1) | bank) {
            return None;
        }
    }
    Some(Look::Dye(slot))
}

pub fn refresh(memory: &mut Memory, linear_base: u32, body: u32, outfits: [LinkColour; WEARERS]) -> Option<[Look; WEARERS]> {
    let ready = prepare(memory, linear_base, body, outfits);
    if ready.is_none() {
        let _ = write_u32(memory, DYE_OWNER, 0);
    }
    ready
}

fn prepare(memory: &mut Memory, linear_base: u32, body: u32, outfits: [LinkColour; WEARERS]) -> Option<[Look; WEARERS]> {
    let (_, current) = tunic_resource(memory, body)?;
    let block = find_block(memory, linear_base);
    let ours = block.is_some_and(|block| (block..block + TEXTURES_AT).contains(&current));
    let resource = if ours { read_u32(memory, DYE_SOURCE).unwrap_or(0) } else { current };
    let source = read_source(memory, resource)?;
    let block = block.or_else(|| allocate(memory, linear_base))?;
    if read_words::<11>(memory, block + FINGERPRINT_AT) != Some(source.fingerprint()) {
        build(memory, linear_base, block, &source);
    }
    let mut looks = [Look::Game(0); WEARERS];
    for (i, colour) in outfits.into_iter().enumerate() {
        looks[i] = dress(memory, &source, block, i, colour)?;
    }
    let table: Vec<u32> = (0..DYES as u32).map(|index| block + HEADER + index * RESOURCE_SPAN).collect();
    write_words(memory, DYE_TABLE, &table);
    (write_u32(memory, DYE_BLOCK, block) && write_u32(memory, DYE_SOURCE, source.resource) && write_u32(memory, DYE_COUNT, DYES as u32) && write_u32(memory, DYE_OWNER, body)).then_some(looks)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// an ETC1A4 block whose colour word is word.
    fn block(word: u64) -> [u8; 16] {
        let mut bytes = [0xFFu8; 16];
        bytes[8..].copy_from_slice(&word.to_le_bytes());
        bytes
    }

    fn individual(first: [u64; 3], second: [u64; 3]) -> u64 {
        let mut word = 0u64;
        for (v, shift) in first.iter().zip([60, 52, 44]) {
            word |= v << shift;
        }
        for (v, shift) in second.iter().zip([56, 48, 40]) {
            word |= v << shift;
        }
        word | (3 << 37) | 0x1234_5678
    }

    #[test]
    fn base_colours_come_back_as_they_were_written() {
        let word = individual([4, 9, 3], [12, 2, 7]);
        assert_eq!(bases(word), [[68, 153, 51], [204, 34, 119]]);
        assert_eq!(with_bases(word, bases(word)), word, "the same colours, the same block");
        let differential = (1u64 << 33) | (10 << 59) | (20 << 51) | (5 << 43) | (1 << 56) | (7 << 48) | (2 << 40);
        let [first, second] = bases(differential);
        assert_eq!(first, [82, 165, 41]);
        assert_eq!(second, [90, 156, 57], "the second, the first moved by its three signed bits");
        assert_eq!(with_bases(differential, [first, second]), differential);
        let apart = with_bases(differential, [[0, 0, 0], [255, 255, 255]]);
        assert_eq!(apart & (1 << 33), 0, "too far apart for differential");
        assert_eq!(bases(apart), [[0, 0, 0], [255, 255, 255]]);
        assert_eq!(apart & 0xFFFF_FFFF, differential & 0xFFFF_FFFF, "the pixels keep their places");
    }

    #[test]
    fn only_the_tunic_takes_the_dye() {
        let tunic = individual([4, 9, 3], [4, 8, 3]);
        let mail = individual([9, 3, 3], [9, 3, 2]);
        let hair = individual([13, 11, 4], [12, 10, 4]);
        let mut green = Vec::new();
        let mut red = Vec::new();
        for (g, r) in [(tunic, mail), (hair, hair)] {
            green.extend_from_slice(&block(g));
            red.extend_from_slice(&block(r));
        }
        let mask = tunic_mask(&green, &red);
        assert_eq!(mask, vec![[true, true], [false, false]]);
        let crimson = dye_texture(&green, &mask, DYE_LIST[0]);
        assert_eq!(crimson[16..], green[16..], "the hair is left as it was");
        assert_eq!(crimson[..8], green[..8], "and the tunic's alpha");
        let [first, _] = bases(colour_word(&crimson, 0));
        assert!(first[0] > first[1] * 2 && first[0] > first[2] * 2, "red now, {first:?}");
        let (_, saturation, value) = hsv(bases(tunic)[0]);
        let (_, dyed_saturation, dyed_value) = hsv(first);
        assert!(dyed_saturation > saturation && dyed_value > value, "brighter than the game's red mail");
    }

    #[test]
    fn each_player_can_dye_and_restore_their_own_skin() {
        let mut memory = Memory::new(false, 64 * 1024 * 1024);
        let addr = allocate(&mut memory, 0x1400_0000).unwrap();
        let source = Source {
            resource: 0, header: [0; 6], track: 0, descriptor: 0,
            descriptor_words: [0; 8], commands: [[0; 12]; 3],
            green: VRAM_PADDR, blue: VRAM_PADDR + TEXTURE_SPAN, red: VRAM_PADDR + 2 * TEXTURE_SPAN,
        };
        for (ptr, rgb) in [(source.green, [4, 9, 3]), (source.blue, [3, 5, 13]), (source.red, [10, 4, 3])] {
            assert!(memory.write_physical(ptr, &block(individual(rgb, rgb))));
        }
        let mut samples = Vec::new();
        for (i, skin) in [LinkColour::Green, LinkColour::Blue, LinkColour::MailRed].into_iter().enumerate() {
            let purple = LinkColour::Purple.on_skin(skin);
            let first = dress(&mut memory, &source, addr, i, purple).unwrap();
            assert_eq!(first, Look::Dye(2 * i + 1));
            assert_eq!(dress(&mut memory, &source, addr, i, purple), Some(first));
            let original = addr + TEXTURES_AT + (2 * i + 1) as u32 * TEXTURE_SPAN;
            let sample = read_words::<4>(&mut memory, original).unwrap();
            samples.push(sample);
            assert_eq!(dress(&mut memory, &source, addr, i, LinkColour::Gold.on_skin(skin)), Some(Look::Dye(2 * i)));
            assert_eq!(dress(&mut memory, &source, addr, i, skin), Some(skin.look()));
        }
        assert_ne!(samples[0], samples[1]);
        assert_ne!(samples[1], samples[2]);
        for (i, sample) in samples.into_iter().enumerate() {
            assert_eq!(read_words::<4>(&mut memory, addr + TEXTURES_AT + (2 * i + 1) as u32 * TEXTURE_SPAN), Some(sample));
        }
    }

    #[test]
    fn looks_go_through_the_mailbox_and_back() {
        for colour in LinkColour::ALL {
            assert_eq!(Look::from_word(colour.look().word()), Some(colour.look()));
        }
        assert_eq!(Look::from_word(3 + DYES as u32), None);
        assert_eq!(Look::from_word(u32::MAX), None);
        assert!(BLOCK_SIZE >= TEXTURES_AT + DYES as u32 * TEXTURE_SPAN);
        assert!(HEADER + DYES as u32 * RESOURCE_SPAN <= TEXTURES_AT);
        assert!(DYE_TABLE + DYES as u32 * 4 <= 0x007A_FD00, "the table ends before the warp's scratch");
        let red = swatch(LinkColour::Red);
        assert!(red[0] > 150 && red[1] < 60, "a red that is red, {red:?}");
    }
}
