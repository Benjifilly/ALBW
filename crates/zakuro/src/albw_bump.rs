//! the Links of a room are solid to each other. each game moves only its own
//! Link, after the frame: it holds him where his step would take him into
//! another, passes a share of that step on to the other as a push, and gives
//! way to the pushes the others send.

use std::collections::HashSet;

use zakuro_core::room::Mac;

/// centre to centre, two Links touching.
pub const REACH: f32 = 0.85;
/// further apart in height, one passes over the other.
const TALL: f32 = 0.8;
/// the share of his step into another that a Link passes on as a push.
const PUSH_SHARE: f32 = 0.2;
/// the most a push moves a Link in a frame, under a fifth of a walk (0.115):
/// each sees the other late, so the faster the push, the further behind the
/// pushed one sees the pusher.
pub const PUSH_MOST: f32 = 0.02;
/// a Link left inside another moves out by this share of the overlap a
/// frame, at most SEPARATE_MOST.
const SEPARATE_SHARE: f32 = 0.2;
const SEPARATE_MOST: f32 = 0.02;
/// more than this in one frame is a warp, not a step.
const JUMP: f32 = 1.0;
/// a pair is solid once it stood this far apart.
const APART: f32 = REACH + 0.05;
/// how much higher a Link is put for each step he is moved: the ground where
/// he goes may stand that much higher on a slope of 45 degrees, and from under
/// it the game lets him fall through. above it, he lands within the frame, as
/// he does walking down a slope.
const LIFT: f32 = 1.0;
const LIFT_MORE: f32 = 0.01;

/// FRESC_BUMP_LIFT=0 leaves a moved Link's height alone, for tests.
pub fn lift_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("FRESC_BUMP_LIFT").map_or(true, |value| value.trim() != "0"))
}

/// the height a Link moved from `me` to `to` is put at.
pub fn lifted(me: [f32; 3], to: [f32; 2]) -> f32 {
    let (dx, dz) = (to[0] - me[0], to[1] - me[2]);
    let moved = (dx * dx + dz * dz).sqrt();
    if moved > 1e-5 {
        me[1] + moved * LIFT + LIFT_MORE
    } else {
        me[1]
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Other {
    pub id: Mac,
    pub at: [f32; 3],
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Bumped {
    /// where the player's Link goes, x and z.
    pub moved: Option<[f32; 2]>,
    /// the pushes for the others this frame, as a step on x and z.
    pub pushes: Vec<(Mac, [f32; 2])>,
    /// touching another this frame.
    pub touching: bool,
    /// the step the game made this frame.
    pub step: f32,
}

#[derive(Debug, Default)]
pub struct Bump {
    room: Option<(u8, u32)>,
    /// where the player's Link was left after the last frame.
    last: Option<[f32; 3]>,
    /// the others that stood apart from him since they came, the rest pass
    /// through until they do (a join, two Links through one door).
    solid: HashSet<Mac>,
}

fn flat(a: [f32; 2], b: [f32; 3]) -> ([f32; 2], f32) {
    let d = [a[0] - b[0], a[1] - b[2]];
    (d, (d[0] * d[0] + d[1] * d[1]).sqrt())
}

impl Bump {
    pub fn forget(&mut self) {
        self.room = None;
        self.last = None;
        self.solid.clear();
    }

    /// one frame, once the game moved the player's Link to `me`. `here` is
    /// none while he is not free to be moved (a scene, an event, the wall).
    pub fn frame(&mut self, here: Option<(u8, u32)>, me: [f32; 3], others: &[Other], pushed: [f32; 2]) -> Bumped {
        let mut out = Bumped::default();
        let Some(room) = here.filter(|_| me.iter().all(|v| v.is_finite())) else {
            self.forget();
            return out;
        };
        let warped = self.last.is_some_and(|last| {
            let (dx, dz) = (me[0] - last[0], me[2] - last[2]);
            dx * dx + dz * dz > JUMP * JUMP || (me[1] - last[1]).abs() > JUMP * 2.0
        });
        if self.room != Some(room) || warped {
            self.forget();
            self.room = Some(room);
        }
        let last = self.last.map_or([me[0], me[2]], |last| [last[0], last[2]]);
        let step = [me[0] - last[0], me[2] - last[1]];
        out.step = (step[0] * step[0] + step[1] * step[1]).sqrt();
        let mut at = [me[0], me[2]];
        // walking against a push holds it
        if pushed.iter().all(|v| v.is_finite()) && step[0] * pushed[0] + step[1] * pushed[1] >= 0.0 {
            at = [at[0] + pushed[0], at[1] + pushed[1]];
        }
        self.solid.retain(|id| others.iter().any(|other| other.id == *id));
        for other in others {
            if !other.at.iter().all(|v| v.is_finite()) {
                continue;
            }
            let high = (other.at[1] - me[1]).abs() > TALL;
            let (away, d) = flat(at, other.at);
            if !self.solid.contains(&other.id) {
                if high || d > APART {
                    self.solid.insert(other.id);
                }
                continue;
            }
            if high || d >= REACH {
                continue;
            }
            let (before, d0) = flat(last, other.at);
            let n = if d > 1e-4 {
                [away[0] / d, away[1] / d]
            } else if d0 > 1e-4 {
                [before[0] / d0, before[1] / d0]
            } else {
                continue;
            };
            out.touching = true;
            let mut want = d;
            if d0 > d {
                // his own step took him in: held, and the other pushed on
                want = d0.min(REACH);
                let push = ((d0 - d) * PUSH_SHARE).min(PUSH_MOST);
                out.pushes.push((other.id, [-n[0] * push, -n[1] * push]));
            }
            let left = REACH - want;
            if left > 0.0 {
                want += (left * SEPARATE_SHARE).min(SEPARATE_MOST);
            }
            at = [at[0] + n[0] * (want - d), at[1] + n[1] * (want - d)];
        }
        self.last = Some([at[0], me[1], at[1]]);
        if (at[0] - me[0]).abs() > 1e-6 || (at[1] - me[2]).abs() > 1e-6 {
            out.moved = Some(at);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;

    const ROOM: Option<(u8, u32)> = Some((0, 26));
    const A: Mac = [2, 0, 0, 0, 0, 1];
    const B: Mac = [2, 0, 0, 0, 0, 2];

    fn walk(bump: &mut Bump, me: &mut [f32; 3], step: [f32; 2], others: &[Other], pushed: [f32; 2]) -> Bumped {
        me[0] += step[0];
        me[2] += step[1];
        let out = bump.frame(ROOM, *me, others, pushed);
        if let Some([x, z]) = out.moved {
            me[0] = x;
            me[2] = z;
        }
        out
    }

    #[test]
    fn a_link_walking_into_another_stops_against_him_and_pushes() {
        let mut bump = Bump::default();
        let mut me = [0.0, 3.0, 0.0];
        let other = [Other { id: B, at: [2.0, 3.0, 0.0] }];
        let mut pushes = 0;
        for _ in 0..60 {
            let out = walk(&mut bump, &mut me, [0.06, 0.0], &other, [0.0; 2]);
            assert!(me[0] <= 2.0 - REACH + 1e-4, "{me:?}");
            if let Some((id, push)) = out.pushes.first() {
                assert_eq!(*id, B);
                assert!(push[0] > 0.0 && push[0] <= PUSH_MOST && push[1].abs() < 1e-6);
                pushes += 1;
            }
        }
        assert!((me[0] - (2.0 - REACH)).abs() < 1e-4);
        assert!(pushes > 30);
    }

    #[test]
    fn walking_past_slides_around_him() {
        let mut bump = Bump::default();
        let mut me = [0.0, 3.0, -0.3];
        let other = [Other { id: B, at: [1.5, 3.0, 0.0] }];
        for _ in 0..80 {
            walk(&mut bump, &mut me, [0.05, 0.0], &other, [0.0; 2]);
            let (_, d) = flat([me[0], me[2]], other[0].at);
            assert!(d >= REACH - 1e-3, "{me:?}");
        }
        assert!(me[0] > 2.5, "went round, {me:?}");
    }

    /// both games, each seeing the other six frames late and his pushes as
    /// late, as over the room.
    #[test]
    fn a_push_moves_the_other_steadily_and_nobody_passes_through() {
        const LATE: usize = 6;
        let (mut bump_a, mut bump_b) = (Bump::default(), Bump::default());
        let (mut a, mut b) = ([0.0f32, 3.0, 0.0], [1.5f32, 3.0, 0.0]);
        let mut sent_a: VecDeque<([f32; 3], [f32; 2])> = VecDeque::new();
        let mut sent_b: VecDeque<[f32; 3]> = VecDeque::new();
        for _ in 0..LATE {
            sent_a.push_back((a, [0.0; 2]));
            sent_b.push_back(b);
        }
        let mut last_b = b[0];
        for frame in 0..240 {
            let b_seen = sent_b[0];
            let (a_seen, push) = sent_a[0];
            a[0] += 0.06;
            let sent = a;
            let out_a = bump_a.frame(ROOM, a, &[Other { id: B, at: b_seen }], [0.0; 2]);
            if let Some([x, z]) = out_a.moved {
                a = [x, a[1], z];
            }
            let out_b = bump_b.frame(ROOM, b, &[Other { id: A, at: a_seen }], push);
            if let Some([x, z]) = out_b.moved {
                b = [x, b[1], z];
            }
            assert!(b[0] >= last_b - 1e-4, "the pushed Link never comes back, frame {frame}");
            last_b = b[0];
            assert!(flat([a[0], a[2]], b_seen).1 >= REACH - 1e-3, "frame {frame}");
            let push = out_a.pushes.first().map_or([0.0; 2], |(_, push)| *push);
            sent_a.pop_front();
            sent_a.push_back((sent, push));
            sent_b.pop_front();
            sent_b.push_back(b);
        }
        let gone = b[0] - 1.5;
        assert!(gone > 1.5 && gone < 0.06 * 240.0 * 0.6, "pushed {gone}");
        assert!(b[0] - a[0] < REACH + 0.5, "the pusher follows, {a:?} {b:?}");
    }

    #[test]
    fn walking_against_a_push_holds_it() {
        let mut bump = Bump::default();
        let mut me = [0.0, 3.0, 0.0];
        bump.frame(ROOM, me, &[], [0.0; 2]);
        let before = me[0];
        walk(&mut bump, &mut me, [-0.06, 0.0], &[], [0.03, 0.0]);
        assert!((me[0] - (before - 0.06)).abs() < 1e-6);
        walk(&mut bump, &mut me, [0.0, 0.0], &[], [0.03, 0.0]);
        assert!((me[0] - (before - 0.03)).abs() < 1e-6);
    }

    #[test]
    fn links_placed_together_pass_through_until_they_part() {
        let mut bump = Bump::default();
        let other = [Other { id: B, at: [0.0, 3.0, 0.0] }];
        let mut me = [0.1, 3.0, 0.0];
        assert_eq!(bump.frame(ROOM, me, &other, [0.0; 2]).moved, None);
        for _ in 0..5 {
            let out = walk(&mut bump, &mut me, [-0.05, 0.0], &other, [0.0; 2]);
            assert_eq!(out.moved, None);
        }
        for _ in 0..20 {
            walk(&mut bump, &mut me, [-0.06, 0.0], &other, [0.0; 2]);
        }
        assert!(me[0] < -APART);
        for _ in 0..40 {
            walk(&mut bump, &mut me, [0.06, 0.0], &other, [0.0; 2]);
        }
        assert!((me[0] + REACH).abs() < 1e-4, "solid once apart, {me:?}");
        // a warp onto him lets him pass again
        me = [0.4, 3.0, 0.0];
        assert_eq!(bump.frame(ROOM, me, &other, [0.0; 2]).moved, None);
    }

    #[test]
    fn a_link_left_inside_is_eased_out() {
        let mut bump = Bump::default();
        let mut me = [-2.0, 3.0, 0.0];
        bump.frame(ROOM, me, &[Other { id: B, at: [0.0, 3.0, 0.0] }], [0.0; 2]);
        // the other walked into him faster than his pushes came
        let other = [Other { id: B, at: [-1.6, 3.0, 0.0] }];
        let mut moves = Vec::new();
        for _ in 0..90 {
            let x = me[0];
            walk(&mut bump, &mut me, [0.0, 0.0], &other, [0.0; 2]);
            moves.push(x - me[0]);
        }
        assert!(moves.iter().all(|step| *step >= 0.0 && *step <= SEPARATE_MOST + 1e-6));
        assert!(-1.6 - me[0] > REACH - 0.02, "{me:?}");
    }

    #[test]
    fn a_moved_link_is_put_above_a_slope_s_ground() {
        let me = [1.0, 3.0, 1.0];
        assert_eq!(lifted(me, [1.0, 1.0]), 3.0, "not moved, not lifted");
        // a step of 0.02 up a slope of 45 degrees meets ground 0.02 higher
        let up = lifted(me, [1.02, 1.0]);
        assert!(up >= 3.02 && up < 3.04, "{up}");
        let held = lifted(me, [1.0, 1.0 - 0.115]);
        assert!(held >= 3.115 && held < 3.14, "{held}");
    }

    #[test]
    fn a_link_above_or_elsewhere_is_passed() {
        let mut bump = Bump::default();
        let mut me = [0.0, 3.0, 0.0];
        let above = [Other { id: B, at: [2.0, 5.0, 0.0] }];
        for _ in 0..60 {
            assert_eq!(walk(&mut bump, &mut me, [0.06, 0.0], &above, [0.0; 2]).moved, None);
        }
        assert!(bump.frame(None, me, &above, [0.0; 2]) == Bumped::default());
    }
}
