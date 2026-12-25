//! co-op lives, as the old co-op mod had them: a fallen Link chooses Continue,
//! then spectates the living, hidden and riding the one he watches, until one
//! of them activates a weathervane. with nobody left standing, each carries
//! on alone.

use std::collections::HashMap;

use zakuro_core::room::Mac;

use crate::albw_native::{is_heap_ptr, read_f32, read_u16, read_u32, read_u8, write_f32, write_u16, write_u32, write_u8, AlbwSnapshot, PositionAnchor};
use crate::Memory;

/// Link's actions: falling with no heart left, then the game over.
pub const DYING: [u16; 2] = [152, 153];
/// a fairy from a bottle brings him back.
pub const FAIRY: u16 = 154;
/// Continue chosen on the game over, not always seen.
pub const CONTINUE: u16 = 155;
/// examining what stands in front of him, a weathervane's save dialog.
const EXAMINE: u16 = 149;
/// Hyrule's and Lorule's weathervanes, one class.
const VANE_VTABLE: u32 = 0x006C_FC28;
const VANE_STATE: u32 = 0x78C;
const VANE_SAVE: u8 = 2;
const VANE_REACH: f32 = 2.5;
const VANE_SURVEY: u32 = 120;
/// frames the hook keeps him a spectator without a word from ALBW.
const LEASE: u32 = 120;
/// the most the spectator moves a frame, so the camera glides after a warp.
const GLIDE: f32 = 0.8;
/// farther than this from the one he watches for STUCK frames, walls
/// between them: he is put by him.
const FAR: f32 = 4.0;
const STUCK: u32 = 90;
const WARP_EVERY: u32 = 60;

const PTR_WORLD_MGR: u32 = 0x0070_6E20;
const OFF_ACTOR_TABLE: u32 = 0x0003_DBC0;
const OFF_HIDING: u32 = 0x2D7;
const OFF_POS: u32 = 0x3D0;

/// FRESCWLD + 0x3000, see overrides/albw_eur.h.
const WLD_LIFE: u32 = 0x3000;
/// where the spectator's words end in the world block, which a new or
/// recovered block is wiped up to.
pub const LIFE_END: u32 = WLD_LIFE + 0x100;
const LIFE_GHOST: u32 = WLD_LIFE;
const LIFE_LEASE: u32 = WLD_LIFE + 0x04;
const LIFE_FOLLOW: u32 = WLD_LIFE + 0x08;
const LIFE_TARGET: u32 = WLD_LIFE + 0x0C;
const LIFE_GLIDE: u32 = WLD_LIFE + 0x18;
const LIFE_MODE: u32 = WLD_LIFE + 0x28;
const LIFE_FAR: u32 = WLD_LIFE + 0x2C;
pub const LIFE_SNAPS: u32 = WLD_LIFE + 0x3C;
/// farther than this from the one he watches, walls or a ledge between them,
/// the hook puts him there at once.
const SNAP_FAR: f32 = 1.0;
/// where the world sees a spectator, from where he is: far below, out of
/// every enemy's reach and every trigger.
const BLIND: [f32; 3] = [0.0, -100.0, 0.0];
const LIFE_BLIND: u32 = WLD_LIFE + 0x50;
const _: () = assert!(LIFE_BLIND + 12 <= LIFE_END);
/// the hooks that keep a spectator.
pub const HOOK_LIFE: u32 = 9;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Life {
    #[default]
    Alive,
    /// fallen, his game over on screen.
    Fallen,
    /// hidden, watching the living.
    Spectating,
}

impl Life {
    pub fn wire(self) -> u8 {
        match self {
            Life::Alive => 0,
            Life::Fallen => 1,
            Life::Spectating => 2,
        }
    }

    pub fn from_wire(value: u8) -> Option<Self> {
        match value {
            0 => Some(Life::Alive),
            1 => Some(Life::Fallen),
            2 => Some(Life::Spectating),
            _ => None,
        }
    }
}

/// another player, as his packets tell.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mate {
    pub id: Mac,
    pub life: Life,
    /// the weathervanes he activated.
    pub revive: u32,
    /// where his Link stands, last heard.
    pub at: Option<PositionAnchor>,
    /// where his Link is drawn now.
    pub shown: Option<[f32; 3]>,
}

impl Mate {
    /// by his life alone: between two scenes his packets carry no place.
    fn standing(&self) -> bool {
        self.life == Life::Alive
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Notice {
    Fell(Mac),
    Back(Mac),
    /// the player fell, with someone left to watch or not.
    YouFell { watched: bool },
    Watching(Mac),
    RevivedBy(Mac),
    /// a weathervane brings the fallen back.
    Vane,
    /// nobody left standing: back on his own.
    Alone,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Step {
    /// spectating: where to ride, none while the one he watches is elsewhere.
    pub spectate: Option<Option<[f32; 3]>>,
    /// a warp to the one he watches.
    pub warp: Option<PositionAnchor>,
}

/// True while Ravio must not reclaim rented items on local death or Continue:
/// false in solo (no peers) or once local and every connected peer are Fallen/Spectating.
pub fn suppress_reclaim(local: Life, mates: &[Mate]) -> bool {
    if mates.is_empty() {
        return false;
    }
    local == Life::Alive || mates.iter().any(Mate::standing)
}

pub fn suppress_reclaim_with_grace(local: Life, mates: &[Mate], living_peer_in_grace: bool) -> bool {
    living_peer_in_grace || suppress_reclaim(local, mates)
}

#[derive(Debug, Default)]
pub struct Lives {
    pub life: Life,
    continued: bool,
    /// the weathervanes this player activated.
    pub revive: u32,
    vane_using: bool,
    vanes: Vec<u32>,
    vane_room: Option<(u8, u32)>,
    since_survey: u32,
    /// each one's activations, as last seen while this player stood.
    seen: HashMap<Mac, u32>,
    known: HashMap<Mac, Life>,
    pub watching: Option<Mac>,
    far: u32,
    warp_wait: u32,
    pub notices: Vec<Notice>,
}

fn flat(a: [f32; 3], b: [f32; 3]) -> f32 {
    ((a[0] - b[0]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
}

impl Lives {
    pub fn forget(&mut self) {
        *self = Self { revive: self.revive, ..Self::default() };
    }

    pub fn standing(&self) -> bool {
        self.life == Life::Alive
    }

    /// the living he can watch, in a steady order.
    pub fn watchable(mates: &[Mate]) -> Vec<Mac> {
        let mut ids: Vec<Mac> = mates.iter().filter(|mate| mate.standing()).map(|mate| mate.id).collect();
        ids.sort();
        ids
    }

    /// watches the next or the previous of the living.
    pub fn switch(&mut self, mates: &[Mate], by: i32) {
        let ids = Self::watchable(mates);
        if self.life != Life::Spectating || ids.len() < 2 {
            return;
        }
        let at = self.watching.and_then(|id| ids.iter().position(|other| *other == id)).unwrap_or(0) as i32;
        let next = ids[(at + by).rem_euclid(ids.len() as i32) as usize];
        if Some(next) != self.watching {
            self.watching = Some(next);
            self.notices.push(Notice::Watching(next));
            self.far = 0;
            self.warp_wait = 0;
        }
    }

    /// one frame. `vane` says the player just activated a weathervane,
    /// `hook` that his game keeps a spectator.
    pub fn step(&mut self, snap: &AlbwSnapshot, mates: &[Mate], vane: bool, hook: bool) -> Step {
        let mut out = Step::default();
        for mate in mates {
            let before = self.known.insert(mate.id, mate.life).unwrap_or(Life::Alive);
            match (before, mate.life) {
                (Life::Alive, Life::Fallen) => self.notices.push(Notice::Fell(mate.id)),
                (Life::Fallen | Life::Spectating, Life::Alive) => self.notices.push(Notice::Back(mate.id)),
                _ => {}
            }
            if self.life == Life::Alive || !self.seen.contains_key(&mate.id) {
                self.seen.insert(mate.id, mate.revive);
            }
        }
        self.known.retain(|id, _| mates.iter().any(|mate| mate.id == *id));
        let living: Vec<&Mate> = mates.iter().filter(|mate| mate.standing()).collect();
        let action = snap.action_state;
        match self.life {
            Life::Alive => {
                if !snap.in_game {
                    return out;
                }
                if DYING.contains(&action) && snap.health == 0 {
                    self.life = Life::Fallen;
                    self.continued = false;
                    self.notices.push(Notice::YouFell { watched: !living.is_empty() && hook });
                } else if vane {
                    self.revive = self.revive.wrapping_add(1);
                    if mates.iter().any(|mate| mate.life != Life::Alive) {
                        self.notices.push(Notice::Vane);
                    }
                }
            }
            Life::Fallen => {
                if !snap.in_game {
                    return out;
                }
                if action == FAIRY && !self.continued {
                    self.life = Life::Alive;
                    return out;
                }
                // Continue is not always seen: any heart back outside a fairy
                // is the restart point loading
                if action == CONTINUE || (snap.health > 0 && !DYING.contains(&action) && action != FAIRY) {
                    self.continued = true;
                }
                if self.continued && action <= 1 && !snap.event_busy && !snap.scene_pending {
                    self.continued = false;
                    match living.first() {
                        Some(first) if hook => {
                            self.life = Life::Spectating;
                            self.watching = Some(first.id);
                            self.far = 0;
                            self.warp_wait = 0;
                            self.notices.push(Notice::Watching(first.id));
                        }
                        _ => self.life = Life::Alive,
                    }
                }
            }
            Life::Spectating => {
                // one who fell may still come back, by a fairy or by Continue,
                // and the spectators then watch him until he finds a weathervane
                let falling: Vec<&Mate> = mates.iter().filter(|mate| mate.life == Life::Fallen).collect();
                let candidates = if living.is_empty() { falling } else { living.clone() };
                if candidates.is_empty() || !hook {
                    self.life = Life::Alive;
                    self.watching = None;
                    self.notices.push(Notice::Alone);
                    return out;
                }
                // a weathervane counts even if the one who activated it fell since
                let reviver = mates.iter().find(|mate| mate.revive != *self.seen.get(&mate.id).unwrap_or(&mate.revive)).map(|mate| mate.id);
                let follow = reviver
                    .and_then(|id| candidates.iter().find(|mate| mate.id == id))
                    .or_else(|| self.watching.and_then(|id| candidates.iter().find(|mate| mate.id == id)))
                    .unwrap_or(&candidates[0]);
                if self.watching != Some(follow.id) {
                    self.watching = Some(follow.id);
                    self.notices.push(Notice::Watching(follow.id));
                }
                // between two scenes: hidden where he is until the other lands
                let Some(at) = follow.at else {
                    out.spectate = Some(None);
                    return out;
                };
                let here = snap.in_game && (at.course, at.stage) == (snap.course, snap.stage);
                let shown = follow.shown.filter(|_| here).unwrap_or([at.x, at.y, at.z]);
                let free = snap.in_game && action <= 1 && !snap.event_busy && !snap.scene_pending;
                self.warp_wait = self.warp_wait.saturating_sub(1);
                if !here {
                    self.far = 0;
                    if free && self.warp_wait == 0 {
                        out.warp = Some(at);
                        self.warp_wait = WARP_EVERY;
                    }
                } else if flat([snap.pos_x, snap.pos_y, snap.pos_z], shown) > FAR {
                    self.far += 1;
                    if self.far > STUCK && free && self.warp_wait == 0 {
                        out.warp = Some(PositionAnchor { x: shown[0], y: shown[1], z: shown[2], ..at });
                        self.warp_wait = WARP_EVERY;
                        self.far = 0;
                    }
                } else {
                    self.far = 0;
                    if let Some(id) = reviver {
                        for mate in mates {
                            self.seen.insert(mate.id, mate.revive);
                        }
                        self.life = Life::Alive;
                        self.watching = None;
                        self.notices.push(Notice::RevivedBy(id));
                        return out;
                    }
                }
                out.spectate = Some(here.then_some(shown));
            }
        }
        out
    }

    /// whether the player just activated a weathervane by him: it entered
    /// its save, or he examines one. once an activation.
    pub fn vane_activated(&mut self, memory: &mut Memory, snap: &AlbwSnapshot) -> bool {
        let using = self.vane_in_use(memory, snap);
        let started = using && !self.vane_using;
        self.vane_using = using;
        started
    }

    fn vane_in_use(&mut self, memory: &mut Memory, snap: &AlbwSnapshot) -> bool {
        if !snap.in_game || snap.scene_pending {
            self.vane_room = None;
            return false;
        }
        let room = (snap.course, snap.stage);
        self.since_survey += 1;
        if self.vane_room != Some(room) || self.since_survey >= VANE_SURVEY {
            self.since_survey = 0;
            self.vane_room = Some(room);
            self.vanes = survey_vanes(memory);
        }
        let examining = snap.action_state == EXAMINE;
        self.vanes.iter().any(|&vane| {
            if read_u32(memory, vane) != Some(VANE_VTABLE) || read_u8(memory, vane + OFF_HIDING) != Some(0) {
                return false;
            }
            let at = [read_f32(memory, vane + OFF_POS).unwrap_or(f32::NAN), 0.0, read_f32(memory, vane + OFF_POS + 8).unwrap_or(f32::NAN)];
            let near = flat(at, [snap.pos_x, 0.0, snap.pos_z]) <= VANE_REACH;
            near && (read_u8(memory, vane + VANE_STATE) == Some(VANE_SAVE) || examining)
        })
    }
}

fn survey_vanes(memory: &mut Memory) -> Vec<u32> {
    let Some(owner) = read_u32(memory, PTR_WORLD_MGR).filter(|&owner| is_heap_ptr(owner)) else { return Vec::new() };
    let (Some(table), Some(end)) = (read_u32(memory, owner + OFF_ACTOR_TABLE), read_u32(memory, owner + OFF_ACTOR_TABLE + 8)) else { return Vec::new() };
    if !is_heap_ptr(table) || end < table || end - table > 4096 * 4 {
        return Vec::new();
    }
    (0..(end - table) / 4).filter_map(|slot| read_u32(memory, table + slot * 4).filter(|&actor| is_heap_ptr(actor) && read_u32(memory, actor) == Some(VANE_VTABLE))).collect()
}

/// how the hook makes him ride, overrides/albw_eur.h: 1 out of play (his calc
/// skipped, the camera then stays put), 2 put by the watched Link at once when
/// farther than SNAP_FAR, otherwise gliding before his calc, 4 the world (enemies,
/// NPCs, triggers) sees him put off by BLIND, 8 (on trial, not yet seen to
/// work) his hit volumes are kept down after his calc, against an enemy
/// walking into him. FRESC_LIFE_MODE picks another for tests.
fn ride_mode() -> u32 {
    static MODE: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    *MODE.get_or_init(|| std::env::var("FRESC_LIFE_MODE").ok().and_then(|value| value.trim().parse().ok()).unwrap_or(6))
}

/// the buttons ALBW presses, as (B, A), at `frame` for a spectator whose own
/// game has run an event for `held` frames: B four frames out of twenty, which
/// moves texts on and a question's choice to "No"; past ten seconds A as well,
/// ten frames after B, so that a question already stands on "No" when A comes.
pub fn event_nudge(frame: u64, held: u32) -> (bool, bool) {
    let beat = frame % 20;
    (beat < 4, held > 600 && (10..14).contains(&beat))
}

/// how far off the world sees a spectator, FRESC_LIFE_BLIND as x,y,z.
fn blind_offset() -> [f32; 3] {
    static OFFSET: std::sync::OnceLock<[f32; 3]> = std::sync::OnceLock::new();
    *OFFSET.get_or_init(|| {
        let parsed: Option<Vec<f32>> = std::env::var("FRESC_LIFE_BLIND").ok().map(|value| value.split(',').filter_map(|part| part.trim().parse().ok()).collect());
        match parsed.as_deref() {
            Some([x, y, z]) => [*x, *y, *z],
            _ => BLIND,
        }
    })
}

/// hands the hook what it keeps the spectator by, or lets him go.
pub fn write_control(memory: &mut Memory, block: u32, spectate: Option<Option<[f32; 3]>>) {
    match spectate {
        Some(follow) => {
            // the one watched between scenes has no position: the last one stays
            if let Some(target) = follow {
                for (i, value) in target.iter().enumerate() {
                    let _ = write_f32(memory, block + LIFE_TARGET + i as u32 * 4, *value);
                }
            }
            let _ = write_f32(memory, block + LIFE_GLIDE, GLIDE);
            let _ = write_u32(memory, block + LIFE_MODE, ride_mode());
            let _ = write_f32(memory, block + LIFE_FAR, SNAP_FAR);
            for (i, value) in blind_offset().iter().enumerate() {
                let _ = write_f32(memory, block + LIFE_BLIND + i as u32 * 4, *value);
            }
            let _ = write_u32(memory, block + LIFE_FOLLOW, u32::from(follow.is_some()));
            let _ = write_u32(memory, block + LIFE_LEASE, LEASE);
            let _ = write_u32(memory, block + LIFE_GHOST, 1);
        }
        None => {
            if read_u32(memory, block + LIFE_GHOST).is_some_and(|ghost| ghost != 0) {
                let _ = write_u32(memory, block + LIFE_GHOST, 0);
            }
        }
    }
}

// The EUR game-over layout owns its own text buffer. Never change the
// message catalogue or the shared "Continue" used by other menus.
const GAME_OVER_UI: u32 = 0x0071_42C8;
const CONTINUE_PATH: [(u32, u32); 4] = [
    (0x006E_F588, 0xF0),
    (0x006F_2728, 0xC0),
    (0x006F_26E4, 0x1AC),
    (0x006F_0230, 0x11C),
];

pub(crate) fn sync_continue_label(memory: &mut Memory, snap: &AlbwSnapshot, watch: bool) {
    if !snap.in_game || snap.action_state != DYING[1] || snap.health != 0 || snap.scene_pending {
        return;
    }
    let mut pane = GAME_OVER_UI;
    for (vtable, offset) in CONTINUE_PATH {
        let Some(node) = read_u32(memory, pane).filter(|&p| is_heap_ptr(p)) else { return };
        if read_u32(memory, node) != Some(vtable) {
            return;
        }
        pane = node + offset;
    }
    let text = pane + 0x1F4;
    if read_u32(memory, pane) != Some(0x006C_6380)
        || read_u32(memory, pane + 0xA4) != Some(text)
        || read_u16(memory, pane + 0xCC) != Some(41)
        || !memory.is_readable(pane + 0x80, 11)
    {
        return;
    }
    let mut id = [0; 11];
    memory.read_bytes(pane + 0x80, &mut id);
    if &id != b"T_GmOvr_00\0" {
        return;
    }
    // The length and capacity are in UTF-16 units including the terminator.
    let Some(len @ 9..=10) = read_u16(memory, pane + 0xCE) else { return };
    let mut current = [0u16; 10];
    for i in 0..len as usize {
        let Some(unit) = read_u16(memory, text + i as u32 * 2) else { return };
        current[i] = unit;
    }
    let matches = |s: &str| current[..len as usize].iter().copied().eq(s.encode_utf16().chain([0]));
    let replacement = match watch {
        true if matches("Continuer") => "Regarder",
        true if matches("Continue") => "Spectate",
        false if matches("Regarder") => "Continuer",
        false if matches("Spectate") => "Continue",
        _ => return,
    };
    let Some(flags) = read_u8(memory, pane + 0xF4) else { return };
    if !memory.is_writable(text, 20) || !memory.is_writable(text + 19, 1)
        || !memory.is_writable(pane + 0xCE, 2) || !memory.is_writable(pane + 0xF4, 1)
    {
        return;
    }
    for (i, unit) in replacement.encode_utf16().chain([0]).enumerate() {
        write_u16(memory, text + 2 * i as u32, unit);
    }
    write_u16(memory, pane + 0xCE, replacement.encode_utf16().count() as u16 + 1);
    // Invalidate only the cached glyphs. Native focus and actions stay intact.
    write_u8(memory, pane + 0xF4, flags | 4);
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: Mac = [2, 0, 0, 0, 0, 1];
    const B: Mac = [2, 0, 0, 0, 0, 2];

    #[test]
    fn only_the_native_continue_label_changes_and_it_is_reversible() {
        use zakuro_core::memory::{MemoryRegion, MemoryState, Permission};
        let mut memory = Memory::new(false, 64 * 1024 * 1024);
        for (addr, size) in [(0x0071_4000, 0x1000), (0x1400_0000, 0x5000)] {
            let backing = memory.phys.allocate(MemoryRegion::Base, size).unwrap();
            memory.map(addr, backing.addr, size, Permission::RW, MemoryState::Private);
        }
        let mut pane = GAME_OVER_UI;
        for (i, (vtable, offset)) in CONTINUE_PATH.into_iter().enumerate() {
            let object = 0x1400_0000 + 0x1000 * i as u32;
            assert!(write_u32(&mut memory, pane, object));
            assert!(write_u32(&mut memory, object, vtable));
            pane = object + offset;
        }
        let text = pane + 0x1F4;
        write_u32(&mut memory, pane, 0x006C_6380);
        write_u32(&mut memory, pane + 0xA4, text);
        write_u16(&mut memory, pane + 0xCC, 41);
        memory.write_bytes(pane + 0x80, b"T_GmOvr_00\0");
        let label = |m: &mut Memory| {
            let n = read_u16(m, pane + 0xCE).unwrap();
            let units: Vec<_> = (0..n).map(|i| read_u16(m, text + u32::from(i) * 2).unwrap()).collect();
            assert_eq!(units.last(), Some(&0));
            String::from_utf16(&units[..units.len() - 1]).unwrap()
        };
        for (original, watch) in [("Continuer", "Regarder"), ("Continue", "Spectate"), ("Quit game", "Quit game")] {
            for (i, unit) in original.encode_utf16().chain([0]).enumerate() {
                write_u16(&mut memory, text + 2 * i as u32, unit);
            }
            write_u16(&mut memory, pane + 0xCE, original.len() as u16 + 1);
            write_u8(&mut memory, pane + 0xF4, 0xC8);
            sync_continue_label(&mut memory, &snap(FAIRY, 20), true);
            assert_eq!(label(&mut memory), original);
            sync_continue_label(&mut memory, &snap(153, 0), true);
            assert_eq!(label(&mut memory), watch);
            assert_eq!(read_u8(&mut memory, pane + 0xF4), Some(if watch == original { 0xC8 } else { 0xCC }));
            sync_continue_label(&mut memory, &snap(153, 0), false);
            assert_eq!(label(&mut memory), original);
        }
    }

    #[test]
    fn a_spectator_watching_one_between_scenes_is_still_kept() {
        use zakuro_core::memory::{MemoryRegion, MemoryState, Permission};
        let mut memory = Memory::new(false, 64 * 1024 * 1024);
        let block = 0x1400_0000;
        let backing = memory.phys.allocate(MemoryRegion::Base, 0x4000).unwrap();
        memory.map(block, backing.addr, 0x4000, Permission::RW, MemoryState::Private);
        write_control(&mut memory, block, Some(Some([1.0, 2.0, 3.0])));
        let _ = write_u32(&mut memory, block + LIFE_GHOST, 0);
        let _ = write_u32(&mut memory, block + LIFE_LEASE, 0);
        write_control(&mut memory, block, Some(None));
        assert_eq!(read_u32(&mut memory, block + LIFE_GHOST), Some(1));
        assert_eq!(read_u32(&mut memory, block + LIFE_LEASE), Some(LEASE));
        assert_eq!(read_u32(&mut memory, block + LIFE_FOLLOW), Some(0));
        assert_eq!(read_u32(&mut memory, block + LIFE_TARGET + 8).map(f32::from_bits), Some(3.0), "the last place stays");
    }

    fn snap(action: u16, health: u8) -> AlbwSnapshot {
        AlbwSnapshot { in_game: true, action_state: action, health, max_health: 20, course: 0, stage: 26, pos_x: 6.0, pos_y: 3.0, pos_z: 50.0, ..AlbwSnapshot::default() }
    }

    fn mate(id: Mac, life: Life, revive: u32, room: (u8, u32), x: f32) -> Mate {
        let at = PositionAnchor { course: room.0, stage: room.1, entrance: 3, x, y: 3.0, z: 50.0, yaw_bin: 0 };
        Mate { id, life, revive, at: (life != Life::Spectating).then_some(at), shown: Some([x, 3.0, 50.0]) }
    }

    fn fall_and_continue(lives: &mut Lives, mates: &[Mate]) {
        lives.step(&snap(152, 0), mates, false, true);
        assert_eq!(lives.life, Life::Fallen);
        lives.step(&snap(153, 0), mates, false, true);
        lives.step(&AlbwSnapshot { in_game: false, ..snap(153, 0) }, mates, false, true);
        assert_eq!(lives.life, Life::Fallen, "the game over keeps him fallen");
        lives.step(&AlbwSnapshot { event_busy: true, ..snap(0, 12) }, mates, false, true);
        assert_eq!(lives.life, Life::Fallen, "not before the restart is done");
        lives.step(&snap(0, 12), mates, false, true);
    }

    #[test]
    fn a_fallen_link_spectates_until_a_weathervane() {
        let mut lives = Lives::default();
        let mut mates = vec![mate(A, Life::Alive, 0, (0, 26), 9.0)];
        fall_and_continue(&mut lives, &mates);
        assert_eq!(lives.life, Life::Spectating);
        assert_eq!(lives.watching, Some(A));
        let step = lives.step(&snap(0, 12), &mates, false, true);
        assert_eq!(step.spectate, Some(Some([9.0, 3.0, 50.0])));
        mates[0].revive = 1;
        let step = lives.step(&snap(0, 12), &mates, false, true);
        assert_eq!(lives.life, Life::Alive, "{step:?}");
        assert!(lives.notices.contains(&Notice::RevivedBy(A)));
        // and an activation he saw standing does not count again
        lives.step(&snap(0, 12), &mates, false, true);
        assert_eq!(lives.life, Life::Alive);
    }

    #[test]
    fn a_spectator_warps_after_the_one_he_watches_and_comes_back_by_him() {
        let mut lives = Lives::default();
        let mut mates = vec![mate(A, Life::Alive, 0, (1, 4), 2.0)];
        fall_and_continue(&mut lives, &mates);
        let step = lives.step(&snap(0, 12), &mates, false, true);
        assert_eq!(step.spectate, Some(None), "elsewhere: hidden, not riding");
        assert_eq!(step.warp.map(|at| (at.course, at.stage)), Some((1, 4)));
        assert_eq!(lives.step(&snap(0, 12), &mates, false, true).warp, None, "once in a while");
        mates[0].revive = 3;
        lives.step(&snap(0, 12), &mates, false, true);
        assert_eq!(lives.life, Life::Spectating, "a weathervane elsewhere waits for him to be there");
        let there = AlbwSnapshot { course: 1, stage: 4, pos_x: 2.5, ..snap(0, 12) };
        lives.step(&there, &mates, false, true);
        assert_eq!(lives.life, Life::Alive);
    }

    #[test]
    fn a_fairy_or_nobody_left_means_no_spectating() {
        let mut lives = Lives::default();
        let mates = vec![mate(A, Life::Alive, 0, (0, 26), 9.0)];
        lives.step(&snap(152, 0), &mates, false, true);
        lives.step(&snap(154, 20), &mates, false, true);
        assert_eq!(lives.life, Life::Alive, "the fairy");
        let alone = vec![mate(A, Life::Spectating, 0, (0, 26), 9.0)];
        fall_and_continue(&mut lives, &alone);
        assert_eq!(lives.life, Life::Alive, "nobody to watch");
        // the last one standing falls: the spectator watches him while he
        // may come back, a fairy say, and carries on alone once nobody can
        let mut lives = Lives::default();
        fall_and_continue(&mut lives, &mates);
        assert_eq!(lives.life, Life::Spectating);
        lives.step(&snap(0, 12), &[mate(A, Life::Fallen, 0, (0, 26), 9.0)], false, true);
        assert_eq!(lives.life, Life::Spectating, "he may still come back");
        assert_eq!(lives.watching, Some(A));
        lives.step(&snap(0, 12), &mates, false, true);
        assert_eq!(lives.life, Life::Spectating, "back by a fairy, still watched");
        lives.step(&snap(0, 12), &[mate(A, Life::Spectating, 0, (0, 26), 9.0)], false, true);
        assert_eq!(lives.life, Life::Alive);
        assert!(lives.notices.contains(&Notice::Alone));
    }

    #[test]
    fn the_spectator_switches_between_the_living_and_others_are_told() {
        let mut lives = Lives::default();
        let mut mates = vec![mate(B, Life::Alive, 0, (0, 26), 12.0), mate(A, Life::Alive, 0, (0, 26), 9.0)];
        fall_and_continue(&mut lives, &mates);
        assert_eq!(lives.watching, Some(B), "the first one heard");
        lives.switch(&mates, 1);
        assert_eq!(lives.watching, Some(A));
        lives.step(&snap(0, 12), &mates, false, true);
        assert_eq!(lives.watching, Some(A), "kept");
        lives.switch(&mates, 1);
        assert_eq!(lives.watching, Some(B));
        lives.notices.clear();
        mates[1].life = Life::Fallen;
        lives.step(&snap(0, 12), &mates, false, true);
        assert!(lives.notices.contains(&Notice::Fell(A)));
        mates[1].life = Life::Alive;
        lives.step(&snap(0, 12), &mates, false, true);
        assert!(lives.notices.contains(&Notice::Back(A)));
    }

    #[test]
    fn an_event_is_nudged_by_b_and_late_by_a_on_other_frames() {
        let presses: Vec<(bool, bool)> = (0..40).map(|frame| event_nudge(frame, 10)).collect();
        assert_eq!(presses.iter().filter(|(b, _)| *b).count(), 8);
        assert!(presses.iter().all(|(_, a)| !a), "no A in the first ten seconds");
        let late: Vec<(bool, bool)> = (0..40).map(|frame| event_nudge(frame, 601)).collect();
        assert!(late.iter().all(|(b, a)| !(*b && *a)), "A and B never together");
        let first_a = late.iter().position(|(_, a)| *a).unwrap();
        let first_b = late.iter().position(|(b, _)| *b).unwrap();
        assert!(first_b < first_a && first_a - first_b >= 6, "B leads A");
    }

    #[test]
    fn the_watched_one_changing_scene_keeps_the_spectator_hidden() {
        let mut lives = Lives::default();
        let mut mates = vec![mate(A, Life::Alive, 0, (0, 26), 9.0)];
        fall_and_continue(&mut lives, &mates);
        assert_eq!(lives.life, Life::Spectating);
        mates[0].at = None;
        mates[0].shown = None;
        let step = lives.step(&snap(0, 12), &mates, false, true);
        assert_eq!(lives.life, Life::Spectating, "no place for a while is no fall");
        assert_eq!(step.spectate, Some(None), "still hidden");
        // the same while the one who fell reloads his restart point
        mates[0].life = Life::Fallen;
        let step = lives.step(&snap(0, 12), &mates, false, true);
        assert_eq!((lives.life, step.spectate), (Life::Spectating, Some(None)));
    }

    #[test]
    fn a_vane_counts_once_an_activation() {
        let mut lives = Lives::default();
        let mates = vec![mate(A, Life::Spectating, 0, (0, 26), 9.0)];
        lives.step(&snap(0, 20), &mates, true, true);
        assert_eq!(lives.revive, 1);
        assert!(lives.notices.contains(&Notice::Vane));
        lives.step(&snap(0, 20), &mates, false, true);
        assert_eq!(lives.revive, 1);
    }

    #[test]
    fn suppress_reclaim_allows_solo_and_team_wipe_only() {
        let c: Mac = [2, 0, 0, 0, 0, 3];
        assert!(!suppress_reclaim(Life::Alive, &[]));
        assert!(!suppress_reclaim(Life::Fallen, &[]));

        let b_alive = [mate(B, Life::Alive, 0, (0, 26), 4.0)];
        let b_fallen = [mate(B, Life::Fallen, 0, (0, 26), 4.0)];
        let b_spec = [mate(B, Life::Spectating, 0, (0, 26), 4.0)];
        assert!(suppress_reclaim(Life::Fallen, &b_alive));
        assert!(suppress_reclaim(Life::Spectating, &b_alive));
        assert!(suppress_reclaim(Life::Alive, &b_fallen));
        assert!(suppress_reclaim(Life::Alive, &b_spec));
        assert!(!suppress_reclaim(Life::Fallen, &b_fallen));
        assert!(!suppress_reclaim(Life::Spectating, &b_fallen));
        assert!(!suppress_reclaim(Life::Fallen, &b_spec));
        assert!(!suppress_reclaim(Life::Spectating, &b_spec));

        let mut three = [
            mate(A, Life::Fallen, 0, (0, 26), 1.0),
            mate(B, Life::Spectating, 0, (0, 26), 2.0),
            mate(c, Life::Alive, 0, (0, 26), 3.0),
        ];
        assert!(suppress_reclaim(Life::Fallen, &three));
        three[2].life = Life::Fallen;
        assert!(!suppress_reclaim(Life::Spectating, &three));

        let loading_peer = [Mate { id: B, life: Life::Alive, revive: 0, at: None, shown: None }];
        assert!(suppress_reclaim(Life::Fallen, &loading_peer));

        assert!(!suppress_reclaim_with_grace(Life::Fallen, &[], false));
        assert!(suppress_reclaim_with_grace(Life::Fallen, &[], true));
        assert!(suppress_reclaim_with_grace(Life::Spectating, &[], true));
        assert!(suppress_reclaim_with_grace(Life::Alive, &[], true));
        assert!(!suppress_reclaim_with_grace(Life::Fallen, &b_fallen, false));
        assert!(suppress_reclaim_with_grace(Life::Fallen, &b_fallen, true));
    }
}
