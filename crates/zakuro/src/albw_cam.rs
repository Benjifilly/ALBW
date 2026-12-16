use serde::Serialize;
use zakuro_core::room::Mac;

use crate::albw_native::{is_heap_ptr, read_f32, read_u32};
use crate::settings::LinkColour;
use crate::Memory;

const PTR_CAMERA_MGR: u32 = 0x0070_BB18;
const OFF_CAM_CTX: u32 = 0x0C;
const OFF_CAM_VIEW_OBJ: u32 = 0x50;
const OFF_CAM_VIEW_MAT: u32 = 0x34;
const OFF_CTX_PROJ: u32 = 0x54;
const OFF_PROJ_FOVY_TAN: u32 = 0xD4;
const OFF_PROJ_ASPECT: u32 = 0xD8;
const OFF_PROJ_OFF_X: u32 = 0xDC;
const OFF_PROJ_OFF_Y: u32 = 0xE0;

const NEAR_CLIP_Z: f32 = -0.05;
const HEAD_CAM_Y_STANDING: f32 = 1.88;
const HEAD_CAM_Y_MERGED: f32 = 1.55;
const BODY_CAM_Y: f32 = 0.65;
const ONSCREEN_MARGIN_U: f32 = 0.025;
const ONSCREEN_MARGIN_V: f32 = 0.035;
const EDGE_INSET_U: f32 = 0.068;
const EDGE_INSET_V: f32 = 0.115;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Camera3d {
    pub view: [f32; 12],
    pub fovy_tan: f32,
    pub aspect: f32,
    pub off_x: f32,
    pub off_y: f32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ScreenCompanion {
    pub mac: Mac,
    pub colour: LinkColour,
    pub pos: [f32; 3],
    pub merged: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum CompanionHudMarker {
    Nametag {
        name: String,
        colour: LinkColour,
        at: [f32; 2],
    },
    Offscreen {
        name: String,
        colour: LinkColour,
        at: [f32; 2],
        dir: [f32; 2],
    },
}

impl Camera3d {
    pub fn read(memory: &mut Memory) -> Option<Self> {
        let mgr = read_u32(memory, PTR_CAMERA_MGR).filter(|&p| is_heap_ptr(p))?;
        let ctx = read_u32(memory, mgr + OFF_CAM_CTX).filter(|&p| is_heap_ptr(p))?;
        let view_obj = read_u32(memory, mgr + OFF_CAM_VIEW_OBJ).filter(|&p| is_heap_ptr(p))?;
        let proj = read_u32(memory, ctx + OFF_CTX_PROJ).filter(|&p| is_heap_ptr(p))?;

        let mut view = [0.0f32; 12];
        for (i, slot) in view.iter_mut().enumerate() {
            let v = read_f32(memory, view_obj + OFF_CAM_VIEW_MAT + i as u32 * 4)?;
            if !v.is_finite() {
                return None;
            }
            *slot = v;
        }
        for row in 0..3 {
            let base = row * 4;
            let len_sq = view[base] * view[base] + view[base + 1] * view[base + 1] + view[base + 2] * view[base + 2];
            if !(0.25..=4.0).contains(&len_sq) {
                return None;
            }
        }

        let fovy_tan = read_f32(memory, proj + OFF_PROJ_FOVY_TAN)?;
        let aspect = read_f32(memory, proj + OFF_PROJ_ASPECT)?;
        let off_x = read_f32(memory, proj + OFF_PROJ_OFF_X)?;
        let off_y = read_f32(memory, proj + OFF_PROJ_OFF_Y)?;
        if !fovy_tan.is_finite()
            || !(0.02..=5.0).contains(&fovy_tan)
            || !aspect.is_finite()
            || !(0.5..=4.0).contains(&aspect)
            || !off_x.is_finite()
            || !(-2.0..=2.0).contains(&off_x)
            || !off_y.is_finite()
            || !(-2.0..=2.0).contains(&off_y)
        {
            return None;
        }

        Some(Self { view, fovy_tan, aspect, off_x, off_y })
    }

    pub fn world_to_cam(&self, pos: [f32; 3]) -> [f32; 3] {
        let [x, y, z] = pos;
        let v = &self.view;
        [
            v[0] * x + v[1] * y + v[2] * z + v[3],
            v[4] * x + v[5] * y + v[6] * z + v[7],
            v[8] * x + v[9] * y + v[10] * z + v[11],
        ]
    }

    pub fn project_cam(&self, cam: [f32; 3]) -> Option<[f32; 2]> {
        if cam[2] >= NEAR_CLIP_Z {
            return None;
        }
        let fy = 1.0 / self.fovy_tan;
        let fx = fy / self.aspect;
        let depth = -cam[2];
        let ndc_x = (cam[0] * fx) / depth + self.off_x;
        let ndc_y = (cam[1] * fy) / depth + self.off_y;
        let u = 0.5 * (ndc_x + 1.0);
        let v = 0.5 * (1.0 - ndc_y);
        (u.is_finite() && v.is_finite()).then_some([u, v])
    }

    pub fn project_companion(
        &self,
        pos: [f32; 3],
        merged: bool,
        colour: LinkColour,
        name: String,
        show_nametags: bool,
        show_offscreen_pointers: bool,
    ) -> Option<CompanionHudMarker> {
        let feet_cam = self.world_to_cam(pos);
        let body_cam = [feet_cam[0], feet_cam[1] + BODY_CAM_Y, feet_cam[2]];
        let body_uv = self.project_cam(body_cam);

        let on_screen = body_uv.is_some_and(|[u, v]| {
            (-ONSCREEN_MARGIN_U..=1.0 + ONSCREEN_MARGIN_U).contains(&u)
                && (-ONSCREEN_MARGIN_V..=1.0 + ONSCREEN_MARGIN_V).contains(&v)
        });

        if on_screen {
            if !show_nametags {
                return None;
            }
            let head_y = if merged { HEAD_CAM_Y_MERGED } else { HEAD_CAM_Y_STANDING };
            let head_cam = [feet_cam[0], feet_cam[1] + head_y, feet_cam[2]];
            let [u, v] = self.project_cam(head_cam).or(body_uv)?;
            return Some(CompanionHudMarker::Nametag {
                name,
                colour,
                at: [u.clamp(0.06, 0.94), v.clamp(0.055, 0.92)],
            });
        }

        if !show_offscreen_pointers {
            return None;
        }

        let (dx, dy) = match body_uv {
            Some([u, v]) => (u - 0.5, v - 0.5),
            None => (body_cam[0] / self.aspect, -body_cam[1]),
        };
        let (edge_uv, dir) = clamp_to_edge(dx, dy, EDGE_INSET_U, EDGE_INSET_V);
        Some(CompanionHudMarker::Offscreen { name, colour, at: edge_uv, dir })
    }
}

pub fn clamp_to_edge(dx: f32, dy: f32, inset_u: f32, inset_v: f32) -> ([f32; 2], [f32; 2]) {
    let (dx, dy) = if !dx.is_finite() || !dy.is_finite() || (dx.abs() < 1e-5 && dy.abs() < 1e-5) {
        (0.0, 1.0)
    } else {
        (dx, dy)
    };
    let half_u = (0.5 - inset_u).max(0.05);
    let half_v = (0.5 - inset_v).max(0.05);
    let tx = if dx.abs() > 1e-6 { half_u / dx.abs() } else { f32::INFINITY };
    let ty = if dy.abs() > 1e-6 { half_v / dy.abs() } else { f32::INFINITY };
    let t = tx.min(ty);
    let eu = (0.5 + dx * t).clamp(inset_u, 1.0 - inset_u);
    let ev = (0.5 + dy * t).clamp(inset_v, 1.0 - inset_v);
    let len = dx.hypot(dy).max(1e-6);
    ([eu, ev], [dx / len, dy / len])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn albw_overworld_cam() -> Camera3d {
        Camera3d {
            view: [
                1.0, 0.0, 0.0, -8.2953,
                0.0, 0.1305, -0.9914, 49.1247,
                0.0, 0.9914, 0.1305, -36.0045,
            ],
            fovy_tan: 0.17632696,
            aspect: 400.0 / 240.0,
            off_x: 0.0,
            off_y: 0.0,
        }
    }

    #[test]
    fn projects_overworld_companion_onscreen_nametag() {
        let cam = albw_overworld_cam();
        let m = cam.project_companion([6.15, 3.0, 49.4], false, LinkColour::Blue, "P2".into(), true, true);
        let Some(CompanionHudMarker::Nametag { name, colour, at }) = m else {
            panic!("expected on-screen nametag, got {m:?}");
        };
        assert_eq!(name, "P2");
        assert_eq!(colour, LinkColour::Blue);
        assert!((at[0] - 0.363).abs() < 0.02, "u={}", at[0]);
        assert!(at[1] > 0.20 && at[1] < 0.42, "v={}", at[1]);
    }

    #[test]
    fn respects_nametag_disabled_when_onscreen() {
        let cam = albw_overworld_cam();
        let m = cam.project_companion([6.15, 3.0, 49.4], false, LinkColour::Blue, "P2".into(), false, true);
        assert!(m.is_none());
    }

    #[test]
    fn projects_offscreen_east_companion_to_right_edge_pointer() {
        let cam = albw_overworld_cam();
        let m = cam.project_companion([35.0, 3.0, 50.0], false, LinkColour::Red, "P2".into(), true, true);
        let Some(CompanionHudMarker::Offscreen { name, colour, at, dir }) = m else {
            panic!("expected off-screen pointer, got {m:?}");
        };
        assert_eq!(name, "P2");
        assert_eq!(colour, LinkColour::Red);
        assert!((at[0] - (1.0 - EDGE_INSET_U)).abs() < 1e-4, "right edge expected, got {at:?}");
        assert!(dir[0] > 0.9, "pointing east expected, got {dir:?}");
    }

    #[test]
    fn respects_offscreen_pointers_disabled() {
        let cam = albw_overworld_cam();
        let m = cam.project_companion([35.0, 3.0, 50.0], false, LinkColour::Red, "P2".into(), true, false);
        assert!(m.is_none());
    }

    #[test]
    fn behind_camera_companion_still_produces_valid_edge_pointer() {
        let cam = albw_overworld_cam();
        let m = cam.project_companion([8.0, 50.0, 50.0], false, LinkColour::Purple, "P2".into(), true, true);
        let Some(CompanionHudMarker::Offscreen { at, dir, .. }) = m else {
            panic!("expected off-screen pointer for behind-camera point, got {m:?}");
        };
        assert!(at[0].is_finite() && at[1].is_finite());
        assert!((dir[0].hypot(dir[1]) - 1.0).abs() < 1e-4);
    }
}
