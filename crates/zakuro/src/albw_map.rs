//! The others on the bottom screen's field map, in their tunics' colours,
//! and the player's own icon there in his.
//!
//! The map's Link icon is the game's LinkChecker (vtable 0x6F1FB0), kept by
//! the bottom screen's manager at [0x7142C8]+0xB0. 0x454C90 puts it in the
//! bottom screen's layout, its centre at 0 and up positive, through the
//! map's view at +0x90. ALBW places the others the same way and draws them
//! over the picture. In a dungeon the map is [[0x7142C8]+0x80]+0x150 and
//! Link's icon its first; 0x466C18 puts him on the dungeon's plan, which a
//! tree at [0x70C8E0]+0x5B70 keeps by name, and the plan's picture places
//! the icon (0x46974C). Each player sends his floor, and the others show on
//! the floor the map shows. The icon is MapIcon16LinkG, a 16 by 16 RGBA4 texture
//! in the layout archives the game keeps in memory, next to the blue and red
//! mails' MapIcon16LinkB and MapIcon16LinkR: the texels the green and the
//! red differ in are the cap, which a dye recolours. The player's own icon
//! is the game's texture written over, put back once the room closes.

use std::collections::HashMap;

use zakuro_core::room::Mac;

use crate::albw_dye::{dyed, Look, DYE_LIST};
use crate::albw_native::{is_heap_ptr, read_f32, read_u16, read_u32, read_u8};
use crate::settings::LinkColour;
use crate::Memory;

const PTR_SCREEN: u32 = 0x0071_42C8;
const OFF_CHECKER: u32 = 0xB0;
const CHECKER_VTABLE: u32 = 0x006F_1FB0;
const OFF_STATE: u32 = 0x0D;
const OFF_GOING: u32 = 0x0E;
const SHOWN: u8 = 3;
const OFF_VIEW: u32 = 0x90;
const OFF_ICON: u32 = 0x80;
const VIEW_X: u32 = 0x1C;
const VIEW_Y: u32 = 0x20;
const VIEW_SCALE: u32 = 0x34;
const OFF_SCENE_UI: u32 = 0x80;
const OFF_DUNGEON_MAP: u32 = 0x150;
const DUNGEON_MAP_VTABLE: u32 = 0x006F_2618;
const OFF_FLOOR_SHOWN: u32 = 0x12B;
const OFF_ICON_COUNT: u32 = 0x148;
const OFF_ICON_LIST: u32 = 0x150;
const ICON_VTABLE: u32 = 0x006F_265C;
const ICON_KIND: u32 = 0x88;
const ICON_AT: u32 = 0x8C;
const ICON_ORIGIN: u32 = 0x94;
const ICON_SCALE: u32 = 0x9C;
/// the kind of the player's icon while the map shows another floor.
const ELSEWHERE: u8 = 3;
const PTR_MAP_DATA: u32 = 0x0070_C8E0;
/// the dungeons' plans, a tree by name.
const OFF_PLANS: u32 = 0x5B70;
const PLAN_DOUBT: u32 = 120;
/// the dungeon map's picture, 180 by 180 at 0, 11.
const PLAN: [[f32; 2]; 2] = [[-90.0, 90.0], [-79.0, 101.0]];
const UNIT: f32 = 1.90625;
const CENTRE: [f32; 2] = [-15.0, 16.0];
const INSIDE: [[f32; 2]; 2] = [[-107.0, 77.0], [-76.0, 108.0]];
const EDGE: [[f32; 2]; 2] = [[-83.0, 53.0], [-52.0, 84.0]];
/// the icon on the bottom screen: 16 texels, the layout's In taking it from
/// 0.6 to 1.
pub const ICON_SIZE: f32 = 16.0;

const FCRAM_PADDR: u32 = 0x2000_0000;
/// frames a new scene gets to load its layouts before they are looked for.
const SETTLE: u32 = 30;
const RECHECK: u32 = 120;

/// the map's view: where its middle is and how near.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct View {
    pub x: f32,
    pub y: f32,
    pub scale: f32,
}

impl View {
    /// a place of the field, x and z, in the bottom screen's layout.
    pub fn project(&self, [x, z]: [f32; 2]) -> [f32; 2] {
        [self.x + UNIT * self.scale * x + CENTRE[0], CENTRE[1] + self.y - UNIT * self.scale * z]
    }
}

/// where a place of the field shows on the bottom screen, 0 to 1 across and
/// down, and whether it is off the map and held at its edge.
pub fn spot(view: &View, at: [f32; 2]) -> ([f32; 2], bool) {
    let [x, y] = view.project(at);
    let inside = x > INSIDE[0][0] && x < INSIDE[0][1] && y > INSIDE[1][0] && y < INSIDE[1][1];
    let [x, y] = if inside { [x, y] } else { [x.clamp(EDGE[0][0], EDGE[0][1]), y.clamp(EDGE[1][0], EDGE[1][1])] };
    ([(160.0 + x) / 320.0, (120.0 - y) / 240.0], !inside)
}

/// Hyrule 0 or Lorule 1, for a course as the game numbers them (see
/// albw_native::course_name): its field, houses, caves, dungeons,
/// attractions and the Treacherous Tower.
pub fn world(course: u8) -> Option<u8> {
    match course {
        0 | 2 | 4 | 9..=12 | 22 => Some(0),
        1 | 3 | 5 | 13..=21 | 23..=26 => Some(1),
        _ => None,
    }
}

/// whether a course is a dungeon, with the dungeon map.
pub fn dungeon(course: u8) -> bool {
    (9..=21).contains(&course)
}

/// a companion the multiplayer knows of.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Companion {
    pub mac: Mac,
    pub colour: LinkColour,
    /// where his Link is, none between two scenes.
    pub place: Option<Place>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Place {
    pub course: u8,
    /// his floor in a dungeon.
    pub floor: Option<i16>,
    pub at: [f32; 3],
}

/// a companion's icon on the bottom screen, 0 to 1 across and down.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Mark {
    pub at: [f32; 2],
    pub colour: LinkColour,
    pub edge: bool,
}

/// what the game's LinkChecker holds, for the trace.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Probe {
    checker: u32,
    state: u8,
    going: u8,
    flags: u32,
    view: Option<View>,
    icon: [f32; 2],
    edge: u8,
}

impl Probe {
    fn read(memory: &mut Memory) -> Option<Probe> {
        let screen = read_u32(memory, PTR_SCREEN).filter(|&ptr| is_heap_ptr(ptr))?;
        let checker = read_u32(memory, screen + OFF_CHECKER).filter(|&ptr| is_heap_ptr(ptr))?;
        if read_u32(memory, checker)? != CHECKER_VTABLE {
            return None;
        }
        let view = read_u32(memory, checker + OFF_VIEW).filter(|&ptr| is_heap_ptr(ptr)).and_then(|view| {
            let view = View { x: read_f32(memory, view + VIEW_X)?, y: read_f32(memory, view + VIEW_Y)?, scale: read_f32(memory, view + VIEW_SCALE)? };
            (view.x.is_finite() && view.y.is_finite() && view.scale.is_finite() && view.scale > 0.0 && view.scale < 64.0).then_some(view)
        });
        Some(Probe {
            checker,
            state: read_u8(memory, checker + OFF_STATE)?,
            going: read_u8(memory, checker + OFF_GOING)?,
            flags: read_u32(memory, checker + 0x18)?,
            view,
            icon: [read_f32(memory, checker + OFF_ICON)?, read_f32(memory, checker + OFF_ICON + 4)?],
            edge: read_u8(memory, checker + 0xCC)?,
        })
    }

    /// the view while the map shows the player's icon, settled: the
    /// inventory and the quest status take it to 0, coming back is 1.
    fn shown(&self) -> Option<View> {
        self.view.filter(|_| self.state == SHOWN && self.going == SHOWN && self.flags & 4 == 0)
    }
}

/// a dungeon's map: how its places fall on its plan, 320 wide, and where
/// the plan's picture is on the bottom screen and at what size.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Plan {
    pub x: f32,
    pub y: f32,
    pub scale: f32,
    pub origin: [f32; 2],
    pub unit: f32,
}

impl Plan {
    /// a place of the dungeon, x and z, in the bottom screen's layout.
    pub fn project(&self, [x, z]: [f32; 2]) -> [f32; 2] {
        let (u, v) = (x * self.scale + self.x, z * self.scale + self.y);
        [self.origin[0] + u * self.unit, self.origin[1] - v * self.unit]
    }
}

/// where a place of a dungeon shows on the bottom screen, 0 to 1 across and
/// down, none off the plan's picture.
pub fn plan_spot(plan: &Plan, at: [f32; 2]) -> Option<[f32; 2]> {
    let [x, y] = plan.project(at);
    (x > PLAN[0][0] && x < PLAN[0][1] && y > PLAN[1][0] && y < PLAN[1][1]).then(|| [(160.0 + x) / 320.0, (120.0 - y) / 240.0])
}

/// what the game's dungeon map and its Link icon hold.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Dungeon {
    map: u32,
    state: u8,
    going: u8,
    flags: u32,
    floor: i8,
    icon: Option<DungeonIcon>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct DungeonIcon {
    state: u8,
    going: u8,
    kind: u8,
    at: [f32; 2],
    origin: [f32; 2],
    unit: f32,
}

impl Dungeon {
    fn read(memory: &mut Memory) -> Option<Dungeon> {
        let screen = read_u32(memory, PTR_SCREEN).filter(|&ptr| is_heap_ptr(ptr))?;
        let scene = read_u32(memory, screen + OFF_SCENE_UI).filter(|&ptr| is_heap_ptr(ptr))?;
        let map = read_u32(memory, scene + OFF_DUNGEON_MAP).filter(|&ptr| is_heap_ptr(ptr))?;
        if read_u32(memory, map)? != DUNGEON_MAP_VTABLE {
            return None;
        }
        let icon = (read_u32(memory, map + OFF_ICON_COUNT)? > 0)
            .then(|| read_u32(memory, map + OFF_ICON_LIST))
            .flatten()
            .filter(|&list| is_heap_ptr(list))
            .and_then(|list| read_u32(memory, list))
            .filter(|&icon| is_heap_ptr(icon) && read_u32(memory, icon) == Some(ICON_VTABLE))
            .and_then(|icon| {
                let float = |memory: &mut Memory, at: u32| read_f32(memory, icon + at).filter(|value| value.is_finite());
                Some(DungeonIcon {
                    state: read_u8(memory, icon + OFF_STATE)?,
                    going: read_u8(memory, icon + OFF_GOING)?,
                    kind: read_u8(memory, icon + ICON_KIND)?,
                    at: [float(memory, ICON_AT)?, float(memory, ICON_AT + 4)?],
                    origin: [float(memory, ICON_ORIGIN)?, float(memory, ICON_ORIGIN + 4)?],
                    unit: float(memory, ICON_SCALE)?,
                })
            });
        Some(Dungeon {
            map,
            state: read_u8(memory, map + OFF_STATE)?,
            going: read_u8(memory, map + OFF_GOING)?,
            flags: read_u32(memory, map + 0x18)?,
            floor: read_u8(memory, map + OFF_FLOOR_SHOWN)? as i8,
            icon,
        })
    }

    /// the player's icon while the map shows, his own floor or another.
    fn shown(&self) -> Option<DungeonIcon> {
        self.icon.filter(|icon| self.state == SHOWN && self.going == SHOWN && self.flags & 4 == 0 && icon.kind <= ELSEWHERE && icon.state == SHOWN)
    }
}

/// the plan of the dungeon the player is in: the one of the game's that
/// puts him where his icon is.
fn find_plan(memory: &mut Memory, [x, _, z]: [f32; 3], at: [f32; 2]) -> Option<[f32; 3]> {
    let data = read_u32(memory, PTR_MAP_DATA).filter(|&ptr| is_heap_ptr(ptr))?;
    let mut nodes = vec![read_u32(memory, data + OFF_PLANS).filter(|&ptr| is_heap_ptr(ptr))?];
    let mut seen = 0;
    while let Some(node) = nodes.pop() {
        seen += 1;
        if seen > 512 {
            break;
        }
        let value = [read_f32(memory, node + 0x18), read_f32(memory, node + 0x1C), read_f32(memory, node + 0x20)];
        if let [Some(ox), Some(oy), Some(scale)] = value {
            if [ox, oy, scale].iter().all(|value| value.is_finite()) && scale > 0.0 && scale < 64.0 && (x * scale + ox - at[0]).abs() < 0.05 && (z * scale + oy - at[1]).abs() < 0.05 {
                return Some([ox, oy, scale]);
            }
        }
        nodes.extend([node + 4, node + 8].into_iter().filter_map(|link| read_u32(memory, link)).filter(|&child| is_heap_ptr(child)));
    }
    None
}

/// the floor of the room the player is in, as the game's map data has it.
pub fn local_floor(memory: &mut Memory) -> Option<i16> {
    let data = read_u32(memory, PTR_MAP_DATA).filter(|&ptr| is_heap_ptr(ptr))?;
    let scene = read_u32(memory, data + 0x38).filter(|&ptr| is_heap_ptr(ptr))?;
    let room = read_u16(memory, scene + 0x15B40)? as i16;
    (room >= 0).then_some(())?;
    read_u16(memory, scene + 0x183C + room as u32 * 0x50C + 0x46).map(|floor| floor as i16)
}

type TraceKey = (u32, u8, u8, u32, u8, Option<[i32; 3]>, [i32; 2]);
type DungeonKey = (u32, u8, u8, u32, i8, Option<(u8, u8, u8, [i32; 2])>, bool, Option<i16>);

/// the others on the map, and the player's own icon.
#[derive(Default)]
pub struct Map {
    /// the last place in the field each companion was seen, by world.
    fields: HashMap<Mac, (u8, [f32; 2])>,
    marks: Vec<Mark>,
    /// an event runs, which dims the bottom screen.
    dim: bool,
    icons: Icons,
    /// the plan of the dungeon the player is in, by its course.
    plan: Option<(u8, [f32; 3])>,
    plan_doubt: u32,
    trace: bool,
    traced: Option<TraceKey>,
    trace_wait: u32,
    dungeon_traced: Option<DungeonKey>,
    dungeon_wait: u32,
}

impl Map {
    pub fn from_env() -> Self {
        Self { trace: std::env::var_os("FRESC_TRACE_MAP").is_some_and(|v| v != "0" && !v.is_empty()), ..Self::default() }
    }

    /// own is the player's colour while a room is open, scene his course
    /// and stage once the scene settled.
    pub fn frame(&mut self, memory: &mut Memory, scene: Option<(u8, u32)>, here: Option<[f32; 3]>, busy: bool, own: Option<LinkColour>, companions: &[Companion]) {
        self.dim = busy;
        for companion in companions {
            if let Some(Place { course, at: [x, _, z], .. }) = companion.place.filter(|place| place.course <= 1) {
                self.fields.insert(companion.mac, (course, [x, z]));
            }
        }
        self.fields.retain(|mac, _| companions.iter().any(|companion| companion.mac == *mac));
        let probe = scene.and_then(|_| Probe::read(memory));
        if self.trace {
            self.trace(probe, here);
        }
        self.marks.clear();
        let local = scene.and_then(|(course, _)| world(course));
        if let (Some(view), Some(local)) = (probe.and_then(|probe| probe.shown()), local) {
            for companion in companions {
                let Some(Place { course, at: [x, _, z], .. }) = companion.place else { continue };
                if world(course) != Some(local) {
                    continue;
                }
                let at = if course <= 1 { Some([x, z]) } else { self.fields.get(&companion.mac).filter(|(field, _)| *field == local).map(|(_, at)| *at) };
                if let Some(at) = at {
                    let (at, edge) = spot(&view, at);
                    self.marks.push(Mark { at, colour: companion.colour, edge });
                }
            }
        }
        let dungeon = scene.filter(|(course, _)| dungeon(*course)).and_then(|_| Dungeon::read(memory));
        let plan = self.dungeon_plan(memory, scene, here, dungeon);
        if self.trace {
            self.trace_dungeon(memory, dungeon, plan, here);
        }
        if let (Some(plan), Some(dungeon), Some((course, _))) = (plan, dungeon.filter(|dungeon| dungeon.shown().is_some()), scene) {
            for companion in companions {
                let Some(Place { course: there, floor: Some(floor), at: [x, _, z] }) = companion.place else { continue };
                if there == course && floor == dungeon.floor as i16 {
                    if let Some(at) = plan_spot(&plan, [x, z]) {
                        self.marks.push(Mark { at, colour: companion.colour, edge: false });
                    }
                }
            }
        }
        self.icons.frame(memory, own, scene.map(|(course, stage)| (probe.map_or(0, |probe| probe.checker), course, stage)));
    }

    pub fn marks(&self) -> &[Mark] {
        &self.marks
    }

    pub fn dim(&self) -> bool {
        self.dim
    }

    /// the map's icon in a colour, 16 by 16 RGBA, once the game's is found.
    pub fn icon(&self, colour: LinkColour) -> Option<Vec<u8>> {
        let (_, originals) = self.icons.sets.iter().find(|(size, _)| *size == FAMILIES[0].1)?;
        Some(upright_square(&version(originals, colour), 16))
    }

    /// the plan of the dungeon the player is in, kept for its course: the
    /// icon trails Link by a frame while he walks, so only two seconds of
    /// disagreeing have it looked for again.
    fn dungeon_plan(&mut self, memory: &mut Memory, scene: Option<(u8, u32)>, here: Option<[f32; 3]>, dungeon: Option<Dungeon>) -> Option<Plan> {
        let (course, _) = scene?;
        let icon = dungeon?.icon?;
        let here = here?;
        let agrees = |[ox, oy, scale]: [f32; 3]| (here[0] * scale + ox - icon.at[0]).abs() < 0.05 && (here[2] * scale + oy - icon.at[1]).abs() < 0.05;
        let kept = self.plan.filter(|&(kept, _)| kept == course).map(|(_, value)| value);
        let [x, y, scale] = match kept {
            Some(value) => {
                self.plan_doubt = if agrees(value) { 0 } else { self.plan_doubt + 1 };
                if self.plan_doubt > PLAN_DOUBT {
                    self.plan = None;
                    self.plan_doubt = 0;
                }
                value
            }
            None => {
                let found = find_plan(memory, here, icon.at)?;
                self.plan = Some((course, found));
                found
            }
        };
        Some(Plan { x, y, scale, origin: icon.origin, unit: icon.unit })
    }

    fn trace_dungeon(&mut self, memory: &mut Memory, dungeon: Option<Dungeon>, plan: Option<Plan>, here: Option<[f32; 3]>) {
        self.dungeon_wait = self.dungeon_wait.saturating_sub(1);
        let floor = dungeon.and_then(|_| local_floor(memory));
        let key = dungeon.map(|dungeon| {
            let icon = dungeon.icon.map(|icon| (icon.state, icon.going, icon.kind, icon.at.map(|value| value.round() as i32)));
            (dungeon.map, dungeon.state, dungeon.going, dungeon.flags, dungeon.floor, icon, plan.is_some(), floor)
        });
        if key == self.dungeon_traced {
            return;
        }
        let shift = |key: Option<DungeonKey>| key.map(|key| (key.0, key.1, key.2, key.4, key.5.map(|icon| (icon.0, icon.1, icon.2)), key.6, key.7));
        if shift(key) == shift(self.dungeon_traced) && self.dungeon_wait > 0 {
            return;
        }
        self.dungeon_traced = key;
        self.dungeon_wait = 15;
        match dungeon {
            None => log::info!("map: no dungeon map"),
            Some(dungeon) => {
                let guess = plan.zip(here).map(|(plan, [x, _, z])| plan.project([x, z]));
                let placed = dungeon.icon.map(|icon| [icon.origin[0] + icon.at[0] * icon.unit, icon.origin[1] - icon.at[1] * icon.unit]);
                log::info!(
                    "map: dungeon map {:08X} state {} going {} flags {:08X} floor shown {} room floor {:?} icon {:?} plan {:?} placed {:?} guess {:?} at {:?}",
                    dungeon.map,
                    dungeon.state,
                    dungeon.going,
                    dungeon.flags,
                    dungeon.floor,
                    floor,
                    dungeon.icon,
                    plan,
                    placed,
                    guess,
                    here
                );
            }
        }
    }

    fn trace(&mut self, probe: Option<Probe>, here: Option<[f32; 3]>) {
        self.trace_wait = self.trace_wait.saturating_sub(1);
        let key = probe.map(|probe| {
            let view = probe.view.map(|view| [view.x, view.y, view.scale * 100.0].map(|value| value.round() as i32));
            (probe.checker, probe.state, probe.going, probe.flags, probe.edge, view, probe.icon.map(|value| value.round() as i32))
        });
        if key == self.traced {
            return;
        }
        let shift = |key: Option<TraceKey>| key.map(|key| (key.0, key.1, key.2));
        if shift(key) == shift(self.traced) && self.trace_wait > 0 {
            return;
        }
        self.traced = key;
        self.trace_wait = 15;
        match probe {
            None => log::info!("map: no LinkChecker"),
            Some(probe) => {
                let guess = probe.view.zip(here).map(|(view, [x, _, z])| view.project([x, z]));
                log::info!(
                    "map: LinkChecker {:08X} state {} going {} flags {:08X} edge {} view {:?} icon {:.1} {:.1} guess {:?} at {:?}",
                    probe.checker,
                    probe.state,
                    probe.going,
                    probe.flags,
                    probe.edge,
                    probe.view,
                    probe.icon[0],
                    probe.icon[1],
                    guess,
                    here
                );
            }
        }
    }
}

/// the two icons of the game the player's colour goes on: MapIcon16 of the
/// field and dungeon maps, MapIcon32 of the others, their green, blue and
/// red, and the bytes of their texels.
const FAMILIES: [([&str; 3], usize); 2] = [
    (["timg/MapIcon16LinkG.bflim", "timg/MapIcon16LinkB.bflim", "timg/MapIcon16LinkR.bflim"], 0x200),
    (["timg/MapIcon32LinkG.bflim", "timg/MapIcon32LinkB.bflim", "timg/MapIcon32LinkR.bflim"], 0x800),
];

#[derive(Default)]
struct Icons {
    /// the game's own green, blue and red texels of each icon met, and
    /// their size.
    sets: Vec<(usize, [Vec<u8>; 3])>,
    /// the physical addresses of the game's green icons, by set.
    spots: Vec<(usize, u32)>,
    /// the colour written over them.
    worn: Option<LinkColour>,
    /// the LinkChecker and scene the last look was for.
    looked: Option<(u32, u8, u32)>,
    settle: u32,
    recheck: u32,
}

impl Icons {
    fn frame(&mut self, memory: &mut Memory, own: Option<LinkColour>, scene: Option<(u32, u8, u32)>) {
        let Some(own) = own else {
            self.put_back(memory);
            self.looked = None;
            return;
        };
        let Some(scene) = scene else { return };
        if self.looked != Some(scene) {
            let same_course = self.looked.is_some_and(|(_, course, _)| course == scene.1);
            self.looked = Some(scene);
            if !same_course || !self.still_there(memory) {
                self.settle = SETTLE;
            }
        }
        if self.settle > 0 {
            self.settle -= 1;
            if self.settle == 0 {
                self.look(memory);
                self.worn = None;
            }
            return;
        }
        self.recheck = self.recheck.saturating_sub(1);
        if self.worn != Some(own) || self.recheck == 0 {
            self.recheck = RECHECK;
            self.wear(memory, own);
        }
    }

    /// whether every icon found still holds one of its colours.
    fn still_there(&self, memory: &mut Memory) -> bool {
        !self.spots.is_empty()
            && self.spots.iter().all(|&(set, paddr)| {
                let Some((size, originals)) = self.sets.get(set) else { return false };
                let mut now = vec![0; *size];
                memory.read_physical(paddr, &mut now) && LinkColour::ALL.iter().any(|&colour| version(originals, colour) == now)
            })
    }

    /// finds the game's icons in the layout archives it holds.
    fn look(&mut self, memory: &mut Memory) {
        let started = std::time::Instant::now();
        let mut spots = Vec::new();
        let fcram = &memory.phys.fcram;
        for at in memchr::memmem::find_iter(fcram, b"SARC").filter(|at| at % 4 == 0) {
            let archive = &fcram[at..];
            for (names, size) in FAMILIES {
                let found = names.map(|name| sarc_file(archive, name).and_then(|(offset, file)| texels(file, size).map(|texels| (offset, texels))));
                let [Some((offset, green)), Some((_, blue)), Some((_, red))] = found else { continue };
                let known = self.sets.iter().position(|(_, originals)| LinkColour::ALL.iter().any(|&colour| version(originals, colour) == green));
                let set = known.unwrap_or_else(|| {
                    self.sets.push((size, [green.to_vec(), blue.to_vec(), red.to_vec()]));
                    self.sets.len() - 1
                });
                spots.push((set, FCRAM_PADDR + (at + offset) as u32));
            }
        }
        log::info!("map: found {} of the game's Link icons in {:.1} ms", spots.len(), started.elapsed().as_secs_f64() * 1000.0);
        self.spots = spots;
    }

    /// writes the colour over the icons that still hold one of theirs.
    fn wear(&mut self, memory: &mut Memory, colour: LinkColour) {
        self.worn = Some(colour);
        let spots = std::mem::take(&mut self.spots);
        for &(set, paddr) in &spots {
            let Some((_, originals)) = self.sets.get(set) else { continue };
            let wanted = version(originals, colour);
            let mut now = vec![0; wanted.len()];
            if !memory.read_physical(paddr, &mut now) || now == wanted {
                continue;
            }
            if LinkColour::ALL.iter().any(|&other| version(originals, other) == now) {
                memory.write_physical(paddr, &wanted);
            }
        }
        self.spots = spots;
    }

    fn put_back(&mut self, memory: &mut Memory) {
        if self.worn.take().is_some_and(|worn| worn != LinkColour::Green) {
            self.wear(memory, LinkColour::Green);
            self.worn = None;
        }
        self.spots.clear();
    }
}

/// a file of an archive in SARC and where it starts in it.
fn sarc_file<'a>(archive: &'a [u8], name: &str) -> Option<(usize, &'a [u8])> {
    let u16_at = |at: usize| archive.get(at..at + 2).map(|b| u16::from_le_bytes([b[0], b[1]]));
    let u32_at = |at: usize| archive.get(at..at + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
    if archive.get(..4)? != b"SARC" || u16_at(4)? != 0x14 || u16_at(6)? != 0xFEFF || archive.get(0x14..0x18)? != b"SFAT" {
        return None;
    }
    let size = u32_at(8)? as usize;
    let data = u32_at(0x0C)? as usize;
    let count = u16_at(0x1A)? as usize;
    let key = u32_at(0x1C)?;
    if size > 0x0100_0000 || data > size || count > 0x4000 {
        return None;
    }
    let hash = name.bytes().fold(0u32, |hash, byte| hash.wrapping_mul(key).wrapping_add(byte as i8 as i32 as u32));
    (0..count).find_map(|node| {
        let at = 0x20 + node * 16;
        if u32_at(at)? != hash {
            return None;
        }
        let (start, end) = (data + u32_at(at + 8)? as usize, data + u32_at(at + 12)? as usize);
        (start <= end && end <= size).then_some(())?;
        Some((start, archive.get(start..end)?))
    })
}

/// the texels of a BFLIM in RGBA4 that has size bytes of them.
fn texels(file: &[u8], size: usize) -> Option<&[u8]> {
    let foot = file.get(size..)?;
    (foot.len() == 0x28 && &foot[..4] == b"FLIM" && &foot[0x14..0x18] == b"imag" && foot[0x22] == 8).then(|| &file[..size])
}

/// the green icon's texels in a colour.
fn version(originals: &[Vec<u8>; 3], colour: LinkColour) -> Vec<u8> {
    let [green, blue, red] = originals;
    match colour.look() {
        Look::Game(1) => blue.clone(),
        Look::Game(2) => red.clone(),
        Look::Game(_) => green.clone(),
        Look::Dye(index) => green
            .chunks_exact(2)
            .zip(red.chunks_exact(2))
            .flat_map(|(g, r)| {
                let texel = u16::from_le_bytes([g[0], g[1]]);
                if g == r {
                    return texel.to_le_bytes();
                }
                let rgb = [(texel >> 12) & 15, (texel >> 8) & 15, (texel >> 4) & 15].map(|c| c as i32 * 17);
                let [r, g, b] = dyed(rgb, DYE_LIST[index]).map(|c| ((c + 8) / 17).clamp(0, 15) as u16);
                ((r << 12) | (g << 8) | (b << 4) | (texel & 15)).to_le_bytes()
            })
            .collect(),
    }
}

fn morton(x: usize, y: usize) -> usize {
    (x & 1) | ((y & 1) << 1) | ((x & 2) << 1) | ((y & 2) << 2) | ((x & 4) << 2) | ((y & 4) << 3)
}

fn upright_square(texels: &[u8], dim: usize) -> Vec<u8> {
    let tiles = dim / 8;
    let mut out = vec![0; dim * dim * 4];
    for y in 0..dim {
        for x in 0..dim {
            let (sx, sy) = (dim - 1 - y, x);
            let at = ((sy / 8 * tiles + sx / 8) * 64 + morton(sx % 8, sy % 8)) * 2;
            let (Some(&lo), Some(&hi)) = (texels.get(at), texels.get(at + 1)) else { continue };
            let texel = u16::from_le_bytes([lo, hi]);
            let pixel = [(texel >> 12) & 15, (texel >> 8) & 15, (texel >> 4) & 15, texel & 15].map(|c| (c * 17) as u8);
            out[(y * dim + x) * 4..][..4].copy_from_slice(&pixel);
        }
    }
    out
}

#[cfg(test)]
fn upright(texels: &[u8]) -> Vec<u8> {
    upright_square(texels, 16)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_view_places_an_icon_as_the_game_does() {
        let view = View { x: 10.0, y: -4.0, scale: 0.5 };
        let [x, y] = view.project([20.0, 8.0]);
        assert!((x - (10.0 + 1.90625 * 0.5 * 20.0 - 15.0)).abs() < 1e-4);
        assert!((y - (16.0 - 4.0 - 1.90625 * 0.5 * 8.0)).abs() < 1e-4);
        let (at, edge) = spot(&view, [20.0, 8.0]);
        assert!(!edge);
        assert!((at[0] - (160.0 + x) / 320.0).abs() < 1e-6 && (at[1] - (120.0 - y) / 240.0).abs() < 1e-6);
    }

    #[test]
    fn a_companion_off_the_map_is_held_at_its_edge() {
        let view = View { x: 0.0, y: 0.0, scale: 1.0 };
        let (at, edge) = spot(&view, [1000.0, -1000.0]);
        assert!(edge);
        assert_eq!(at, [(160.0 + 53.0) / 320.0, (120.0 - 84.0) / 240.0]);
    }

    #[test]
    fn a_dungeon_plan_places_as_the_game_does() {
        let plan = Plan { x: 40.0, y: 30.0, scale: 2.0, origin: [0.0, 11.0], unit: 0.5625 };
        let [x, y] = plan.project([10.0, 20.0]);
        assert!((x - (0.0 + (10.0 * 2.0 + 40.0) * 0.5625)).abs() < 1e-4);
        assert!((y - (11.0 - (20.0 * 2.0 + 30.0) * 0.5625)).abs() < 1e-4);
        assert!(plan_spot(&plan, [10.0, 20.0]).is_some());
        assert!(plan_spot(&plan, [500.0, 20.0]).is_none());
    }

    #[test]
    fn houses_caves_and_dungeons_belong_to_their_world() {
        assert_eq!([0, 2, 4, 9, 12].map(world), [Some(0); 5]);
        assert_eq!([1, 3, 5, 13, 21].map(world), [Some(1); 5]);
        assert_eq!([6, 7, 8, 27].map(world), [None; 4]);
        assert!(dungeon(9) && dungeon(21) && !dungeon(8) && !dungeon(22));
    }

    fn sarc(files: &[(&str, Vec<u8>)]) -> Vec<u8> {
        let key = 0x65u32;
        let hash = |name: &str| name.bytes().fold(0u32, |hash, byte| hash.wrapping_mul(key).wrapping_add(byte as u32));
        let mut nodes: Vec<_> = files.iter().map(|(name, data)| (hash(name), data.clone())).collect();
        nodes.sort_by_key(|(hash, _)| *hash);
        let data_at = 0x20 + nodes.len() * 16 + 8;
        let mut blob = Vec::new();
        let mut table = Vec::new();
        for (hash, data) in &nodes {
            let start = blob.len() as u32;
            blob.extend_from_slice(data);
            table.extend_from_slice(&hash.to_le_bytes());
            table.extend_from_slice(&0u32.to_le_bytes());
            table.extend_from_slice(&start.to_le_bytes());
            table.extend_from_slice(&(blob.len() as u32).to_le_bytes());
        }
        let size = data_at + blob.len();
        let mut out = Vec::new();
        out.extend_from_slice(b"SARC");
        out.extend_from_slice(&0x14u16.to_le_bytes());
        out.extend_from_slice(&0xFEFFu16.to_le_bytes());
        out.extend_from_slice(&(size as u32).to_le_bytes());
        out.extend_from_slice(&(data_at as u32).to_le_bytes());
        out.extend_from_slice(&[0; 4]);
        out.extend_from_slice(b"SFAT");
        out.extend_from_slice(&0x0Cu16.to_le_bytes());
        out.extend_from_slice(&(nodes.len() as u16).to_le_bytes());
        out.extend_from_slice(&key.to_le_bytes());
        out.extend_from_slice(&table);
        out.extend_from_slice(b"SFNT\x08\0\0\0");
        out.extend_from_slice(&blob);
        out
    }

    fn bflim(texels: &[u8]) -> Vec<u8> {
        let mut out = texels.to_vec();
        let mut foot = vec![0u8; 0x28];
        foot[..4].copy_from_slice(b"FLIM");
        foot[0x14..0x18].copy_from_slice(b"imag");
        foot[0x22] = 8;
        out.extend_from_slice(&foot);
        out
    }

    #[test]
    fn the_icons_are_read_out_of_the_archive_the_game_holds() {
        let green = vec![0x11; 0x200];
        let red = vec![0x22; 0x200];
        let archive = sarc(&[("timg/MapIcon16LinkG.bflim", bflim(&green)), ("timg/MapIcon16LinkR.bflim", bflim(&red)), ("timg/Other.bflim", vec![9; 40])]);
        let (offset, file) = sarc_file(&archive, "timg/MapIcon16LinkG.bflim").unwrap();
        assert_eq!(texels(file, 0x200), Some(&green[..]));
        assert_eq!(&archive[offset..offset + 0x200], &green[..]);
        assert_eq!(texels(sarc_file(&archive, "timg/MapIcon16LinkR.bflim").unwrap().1, 0x200), Some(&red[..]));
        assert!(sarc_file(&archive, "timg/MapIcon16LinkB.bflim").is_none());
        assert!(texels(sarc_file(&archive, "timg/Other.bflim").unwrap().1, 0x200).is_none());
    }

    #[test]
    fn a_dye_recolours_only_the_cap() {
        let texel = |r: u16, g: u16, b: u16, a: u16| ((r << 12) | (g << 8) | (b << 4) | a).to_le_bytes();
        let mut green = Vec::new();
        let mut red = Vec::new();
        green.extend_from_slice(&texel(4, 9, 3, 15));
        red.extend_from_slice(&texel(9, 3, 3, 15));
        green.extend_from_slice(&texel(15, 12, 8, 15));
        red.extend_from_slice(&texel(15, 12, 8, 15));
        let originals = [green.clone(), vec![0; 4], red.clone()];
        let purple = version(&originals, LinkColour::Purple);
        assert_eq!(&purple[2..], &green[2..]);
        let cap = u16::from_le_bytes([purple[0], purple[1]]);
        let (r, g, b, a) = ((cap >> 12) & 15, (cap >> 8) & 15, (cap >> 4) & 15, cap & 15);
        assert_eq!(a, 15);
        assert!(b > g && r > g, "{r} {g} {b}");
        assert_eq!(version(&originals, LinkColour::MailRed), red);
        assert_eq!(version(&originals, LinkColour::Green), green);
    }

    #[test]
    fn the_icon_is_turned_upright() {
        let mut texels = vec![0u8; 0x200];
        let (sx, sy) = (15 - 2, 5);
        let at = ((sy / 8 * 2 + sx / 8) * 64 + morton(sx % 8, sy % 8)) * 2;
        texels[at..at + 2].copy_from_slice(&0xF00Fu16.to_le_bytes());
        let image = upright(&texels);
        let pixel = &image[(2 * 16 + 5) * 4..][..4];
        assert_eq!(pixel, &[255, 0, 0, 255]);
        assert_eq!(image.chunks_exact(4).filter(|pixel| pixel[3] != 0).count(), 1);
    }
}
