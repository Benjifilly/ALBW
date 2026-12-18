//! Co-op life changes share one slot so the same fall never appears twice.
use std::time::{Duration, Instant};

use egui::{pos2, vec2, Color32, Context, Id, LayerId, Order, Painter, Pos2, Rect, Shape, Stroke, StrokeKind};
use zakuro_core::room::Mac;

use crate::albw_life::{Life, Notice};
use crate::theme;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Emblem {
    Fallen,
    Watching,
    Restored,
    Vane,
}

#[derive(PartialEq, Eq, Debug)]
struct Message {
    emblem: Emblem,
    title: String,
    hint: String,
    switch: bool,
}

impl Message {
    fn new(emblem: Emblem, title: impl Into<String>, hint: impl Into<String>) -> Self {
        Self {
            emblem,
            title: title.into(),
            hint: hint.into(),
            switch: false,
        }
    }
}

#[derive(Default, Debug)]
pub(crate) struct LifeHud {
    status: Option<Message>,
    flash: Option<(Message, Instant)>,
    entered: Option<Instant>,
}

const FLASH: Duration = Duration::from_millis(3400);

impl LifeHud {
    pub(crate) fn update(&mut self, view: (Life, Option<Mac>, Vec<Mac>, Vec<Mac>), events: Vec<Notice>, name: &impl Fn(Mac) -> String) {
        let (life, watching, living, fallen) = view;
        let status = match life {
            Life::Spectating => {
                let who = watching.map(name).unwrap_or_else(|| "the party".into());
                let mut msg = Message::new(Emblem::Watching, format!("Watching {who}"), "A friend can revive you at a weathervane");
                msg.switch = living.len() > 1;
                Some(msg)
            }
            Life::Fallen if !living.is_empty() => Some(Message::new(Emblem::Fallen, "You fell", "Choose Continue to watch your friends")),
            Life::Alive if !fallen.is_empty() => {
                let title = fallen.iter().map(|&id| name(id)).collect::<Vec<_>>().join(" & ");
                Some(Message::new(
                    Emblem::Fallen,
                    format!("{title} fell"),
                    "Activate a weathervane to revive them",
                ))
            }
            _ => None,
        };
        let now = Instant::now();
        if self.status != status {
            self.entered = Some(now);
            self.status = status;
        }
        let mut back = Vec::new();
        let mut flash = None;
        for event in events {
            match event {
                Notice::RevivedBy(id) => flash = Some(Message::new(Emblem::Restored, "Back on your feet", format!("Revived by {}", name(id)))),
                Notice::Back(id) if life == Life::Alive => back.push(name(id)),
                Notice::Back(_) => {}
                Notice::Vane => flash = Some(Message::new(Emblem::Vane, "Weathervane activated", "Calling your friends back")),
                Notice::Alone => flash = Some(Message::new(Emblem::Vane, "No one left standing", "Continue on your own")),
                // The persistent status already explains these transitions.
                Notice::Fell(_) | Notice::YouFell { .. } | Notice::Watching(_) => self.flash = None,
            }
        }
        if flash.is_none() && !back.is_empty() {
            let verb = if back.len() == 1 { "is" } else { "are" };
            flash = Some(Message::new(Emblem::Restored, format!("{} {verb} back", back.join(" & ")), ""));
        }
        if let Some(msg) = flash {
            self.flash = Some((msg, now));
        }
    }

    fn visible(&mut self, now: Instant) -> Option<(&Message, f32, f32)> {
        if self.flash.as_ref().is_some_and(|(_, start)| now.duration_since(*start) >= FLASH) {
            self.flash = None;
            self.entered = Some(now);
        }
        if let Some((msg, start)) = &self.flash {
            let age = now.duration_since(*start).as_secs_f32();
            return Some((msg, age, FLASH.as_secs_f32() - age));
        }
        let age = now.duration_since(self.entered?).as_secs_f32();
        Some((self.status.as_ref()?, age, f32::INFINITY))
    }

    pub(super) fn paint(&mut self, ctx: &Context, top: f32, reserve: f32, now: Instant) -> f32 {
        let Some((msg, age, left)) = self.visible(now) else { return 0.0 };
        let mut p = ctx.layer_painter(LayerId::new(Order::Foreground, Id::new("coop_life")));
        let t = transition(&mut p, age, left);
        let screen = ctx.content_rect();
        let width = (screen.width() - 32.0 - reserve).max(1.0);
        let scale = (screen.height() / 760.0).clamp(0.90, 1.28).min(width / 310.0);
        let origin = screen.min + vec2(16.0, top - (1.0 - t) * 14.0);
        let card = ribbon(&p, msg, origin, width, scale);
        card.height() + 10.0
    }
}

fn transition(p: &mut Painter, age: f32, left: f32) -> f32 {
    let t = 1.0 - (1.0 - (age / 0.22).clamp(0.0, 1.0)).powi(3);
    let alpha = t.min((left / 0.28).clamp(0.0, 1.0));
    p.set_opacity(alpha);
    if alpha < 1.0 || left.is_finite() {
        p.ctx().request_repaint();
    }
    alpha
}

const DARK: Color32 = Color32::from_rgb(39, 19, 13);
const GOLD: Color32 = Color32::from_rgb(210, 149, 71);
const LIGHT: Color32 = Color32::from_rgb(255, 227, 155);

fn diamond(p: &Painter, c: Pos2, w: f32, h: f32, colour: Color32) {
    let x = vec2(w, 0.0);
    let y = vec2(0.0, h);
    p.add(Shape::convex_polygon(vec![c - y, c + x, c + y, c - x], colour, Stroke::NONE));
}

fn seal(p: &Painter, c: Pos2, s: f32, emblem: Emblem) {
    let at = |x, y| c + vec2(x, y) * s;
    let (base, gem) = match emblem {
        Emblem::Fallen => (Color32::from_rgb(84, 23, 24), Color32::from_rgb(255, 87, 77)),
        Emblem::Restored => (Color32::from_rgb(20, 72, 55), Color32::from_rgb(129, 238, 159)),
        Emblem::Watching => (Color32::from_rgb(60, 39, 90), theme::VIOLET_BRIGHT),
        Emblem::Vane => (Color32::from_rgb(32, 63, 76), LIGHT),
    };
    for (r, colour) in [(28.0, DARK), (26.4, GOLD), (24.5, LIGHT), (23.3, DARK), (21.5, base)] {
        p.circle_filled(c, r * s, colour);
    }
    for x in [-1.0, 1.0] {
        diamond(p, at(x * 24.9, 0.0), 2.4 * s, 3.8 * s, LIGHT);
    }
    match emblem {
        Emblem::Watching => {
            let points = [
                (15.0, 0.0),
                (8.0, 6.0),
                (0.0, 8.0),
                (-8.0, 6.0),
                (-15.0, 0.0),
                (-8.0, -6.0),
                (0.0, -8.0),
                (8.0, -6.0),
            ];
            p.add(Shape::convex_polygon(points.map(|(x, y)| at(x, y)).to_vec(), gem, Stroke::NONE));
            p.circle_filled(c, 6.0 * s, base);
            p.circle_filled(at(1.5, -2.0), 2.5 * s, theme::TEXT);
        }
        Emblem::Vane => {
            p.line_segment([at(0.0, -12.0), at(0.0, 12.0)], Stroke::new(2.4 * s, gem));
            p.line_segment([at(-11.0, -2.0), at(8.0, -2.0)], Stroke::new(2.6 * s, gem));
            p.add(Shape::convex_polygon(
                vec![at(14.0, -2.0), at(5.0, -8.0), at(5.0, 4.0)],
                gem,
                Stroke::NONE,
            ));
            diamond(p, at(-10.0, -2.0), 4.0 * s, 6.0 * s, gem);
            diamond(p, at(0.0, -12.0), 3.0 * s, 4.0 * s, gem);
        }
        Emblem::Fallen | Emblem::Restored => {
            for (r, color) in [(1.12, LIGHT), (1.0, gem)] {
                for x in [-5.8, 5.8] {
                    p.circle_filled(at(x * r, -4.0 * r), 7.0 * s * r, color);
                }
                let points = [at(-11.4 * r, 0.0), at(0.0, -5.0 * r), at(11.4 * r, 0.0), at(0.0, 12.5 * r)];
                p.add(Shape::convex_polygon(points.to_vec(), color, Stroke::NONE));
            }
            p.circle_filled(at(-7.0, -6.0), 2.2 * s, theme::TEXT);
            if emblem == Emblem::Fallen {
                let crack = [at(1.0, -10.0), at(-2.0, -1.0), at(2.0, 1.0), at(-1.0, 13.0)];
                p.add(Shape::line(crack.to_vec(), Stroke::new(2.6 * s, base)));
            } else {
                diamond(p, at(10.0, -9.0), 3.8 * s, 6.0 * s, Color32::WHITE);
                diamond(p, at(-11.0, 8.0), 2.0 * s, 3.5 * s, LIGHT);
            }
        }
    }
}

fn ribbon(p: &Painter, msg: &Message, origin: Pos2, width: f32, s: f32) -> Rect {
    let controls = if msg.switch { 52.0 * s } else { 0.0 };
    let limit = (width - 99.0 * s).max(1.0);
    let line = |text: &str, font, color, max: f32| {
        let mut job = egui::text::LayoutJob::simple_singleline(text.to_owned(), font, color);
        job.wrap = egui::text::TextWrapping::truncate_at_width(max.max(1.0));
        p.layout_job(job)
    };
    let title = line(&msg.title, theme::display(19.0 * s), theme::TEXT, limit - controls);
    let hint = line(&msg.hint, theme::semibold(12.5 * s), theme::TEXT_DIM, limit);
    let w = (title.size().x + controls).max(hint.size().x) + 99.0 * s;
    let rect = Rect::from_min_size(origin, vec2(w.min(width), 56.0 * s));
    let c = rect.left_center() + vec2(28.0 * s, 0.0);
    // Folded, notched tail with a single gold stitch inside the outline.
    let x = rect.right();
    let y = c.y;
    for (inset, colour) in [(0.0, DARK), (1.5, GOLD), (2.6, theme::tint(48, 25, 16, 246))] {
        let h = (25.0 - inset) * s;
        let edge = x - inset * 1.5 * s;
        let notch = edge - 10.0 * s;
        p.rect_filled(Rect::from_min_max(pos2(c.x, y - h), pos2(notch, y + h)), 0, colour);
        for sign in [-1.0, 1.0] {
            p.add(Shape::convex_polygon(
                vec![pos2(notch - s, y), pos2(edge, y + sign * h), pos2(notch - s, y + sign * h)],
                colour,
                Stroke::NONE,
            ));
        }
    }
    diamond(p, pos2(x - 20.0 * s, y), 2.8 * s, 4.4 * s, GOLD);
    seal(p, c, s, msg.emblem);
    let start = origin.x + 64.0 * s;
    let mid = if msg.hint.is_empty() { y } else { y - 8.0 * s };
    let text_y = mid - title.size().y * 0.5 + theme::serif_nudge(19.0 * s) * 0.58;
    p.galley(pos2(start, text_y), title, theme::TEXT);
    if !msg.hint.is_empty() {
        p.galley(pos2(start, y + 10.5 * s - hint.size().y * 0.5), hint, theme::TEXT_DIM);
    }
    if msg.switch {
        for (offset, key) in [(68.0, "L"), (46.0, "R")] {
            let at = pos2(x - offset * s, mid);
            let keycap = Rect::from_center_size(at, vec2(19.0, 15.0) * s);
            p.rect(keycap, 4, theme::OCHRE_WASH, Stroke::new(1.0, GOLD), StrokeKind::Inside);
            p.text(at, egui::Align2::CENTER_CENTER, key, theme::semibold(11.0 * s), LIGHT);
        }
    }
    rect
}

pub(super) fn toast(ctx: &Context, text: &str, top: Option<f32>, age: f32, left: f32) {
    let screen = ctx.content_rect();
    let mut p = ctx.layer_painter(LayerId::new(Order::Tooltip, Id::new("notice")));
    let t = transition(&mut p, age, left);
    let mut job = egui::text::LayoutJob::simple(
        text.to_owned(),
        theme::semibold(13.5),
        theme::TEXT,
        (screen.width() - 96.0).clamp(1.0, 520.0),
    );
    job.wrap.max_rows = 2;
    job.wrap.overflow_character = Some('…');
    job.halign = egui::Align::Center;
    let label = p.layout_job(job);
    let size = label.size() + vec2(54.0, 16.0);
    let y = match top {
        Some(inset) => screen.top() + inset + size.y * 0.5 - (1.0 - t) * 8.0,
        None => screen.bottom() - 24.0 - size.y * 0.5 + (1.0 - t) * 8.0,
    };
    let rect = Rect::from_center_size(pos2(screen.center().x, y), size);
    p.rect_filled(rect.expand(1.8), 18, DARK);
    p.rect(rect, 16, theme::tint(52, 29, 17, 244), Stroke::new(1.2, GOLD), StrokeKind::Inside);
    for side in [-1.0, 1.0] {
        diamond(&p, rect.center() + vec2(side * (size.x * 0.5 - 14.0), 0.0), 2.5, 4.0, LIGHT);
    }
    p.galley(rect.center() - label.rect.center().to_vec2(), label, theme::TEXT);
}

#[cfg(test)]
mod tests {
    use super::*;
    const A: Mac = [2, 0, 0, 0, 0, 1];
    const B: Mac = [2, 0, 0, 0, 0, 2];

    fn name(id: Mac) -> String {
        if id == A { "Benji" } else { "Luna" }.into()
    }

    #[test]
    fn one_status_for_a_fall_and_one_confirmation_on_return() {
        let mut hud = LifeHud::default();
        hud.update((Life::Alive, None, vec![], vec![A]), vec![Notice::Fell(A)], &name);
        assert!(hud.flash.is_none());
        let shown = hud.entered.unwrap();
        hud.update((Life::Alive, None, vec![], vec![A]), vec![], &name);
        assert_eq!(hud.entered, Some(shown));
        assert_eq!(hud.visible(shown).unwrap().0.title, "Benji fell");
        hud.update((Life::Alive, None, vec![], vec![A]), vec![Notice::Vane], &name);
        assert_eq!(hud.visible(Instant::now()).unwrap().0.emblem, Emblem::Vane);
        hud.update((Life::Alive, None, vec![], vec![]), vec![Notice::Back(A)], &name);
        let now = Instant::now();
        assert_eq!(hud.visible(now).unwrap().0.title, "Benji is back");
        assert!(hud.visible(now + FLASH).is_none());
    }

    #[test]
    fn spectating_switches_and_reviver_win_over_generic_messages() {
        let mut hud = LifeHud::default();
        hud.update((Life::Fallen, None, vec![A], vec![]), vec![Notice::YouFell { watched: true }], &name);
        assert!(hud.visible(Instant::now()).unwrap().0.hint.contains("Continue"));
        hud.update((Life::Spectating, Some(B), vec![A, B], vec![]), vec![Notice::Watching(B)], &name);
        let view = hud.visible(Instant::now()).unwrap().0;
        assert!(view.switch && view.title.contains("Luna"));
        hud.update((Life::Spectating, Some(A), vec![A], vec![]), vec![Notice::Watching(A)], &name);
        assert!(!hud.visible(Instant::now()).unwrap().0.switch);
        hud.update(
            (Life::Alive, None, vec![A, B], vec![]),
            vec![Notice::Back(B), Notice::RevivedBy(A)],
            &name,
        );
        assert_eq!(hud.visible(Instant::now()).unwrap().0.hint, "Revived by Benji");
        hud.update((Life::Alive, None, vec![A], vec![B]), vec![Notice::Fell(B)], &name);
        assert_eq!(hud.visible(Instant::now()).unwrap().0.title, "Luna fell");
    }

    #[test]
    fn notices_fit_narrow_and_wide_windows() {
        let ctx = Context::default();
        theme::install(&ctx, vec![]);
        for (w, h) in [(400.0, 240.0), (800.0, 480.0), (1280.0, 720.0), (2560.0, 1080.0)] {
            let rect = Rect::from_min_size(Pos2::ZERO, vec2(w, h));
            let out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(rect),
                    ..Default::default()
                },
                |_| {
                    let mut hud = LifeHud::default();
                    hud.update((Life::Spectating, Some(B), vec![A, B], vec![]), vec![], &|_| "Long name ".repeat(20));
                    let height = hud.paint(&ctx, 14.0, 104.0, Instant::now() + Duration::from_secs(1));
                    assert!(height > 0.0 && height < h / 3.0);
                    toast(&ctx, &"A long path ".repeat(40), None, 1.0, 2.0);
                },
            );
            for shape in &out.shapes {
                let bounds = shape.shape.visual_bounding_rect();
                assert!(!bounds.is_positive() || rect.expand(1.0).contains_rect(bounds), "{rect:?} {bounds:?}");
            }
            out.drop_without_applying_deltas();
        }
    }
}
