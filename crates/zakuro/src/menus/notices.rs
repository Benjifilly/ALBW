//! In-game notices, frame rate and speed indicators.
use std::time::{Duration, Instant};

use egui::{pos2, vec2, Color32, Context, Id, LayerId, Order, Painter, Pos2, Rect, Shape, Stroke, StrokeKind};
use zakuro_core::room::Mac;

use crate::albw_life::{Life, Notice};
use crate::albw_native::AlbwSnapshot;
use crate::{i18n::Lang as Language, settings::SpeedUp, theme};

#[derive(PartialEq, Eq, Debug)]
enum Message {
    Down(Vec<String>),
    Watching(Option<String>, bool),
    RevivedBy(String),
    Back(Vec<String>),
    Vane,
    Alone,
}

impl Message {
    // Separate the name so it alone is highlighted and shortened if necessary.
    fn parts(&self, language: Language) -> (&'static str, String, &'static str) {
        let local = |key| crate::i18n::lookup(language, key);
        let names = |players: &[String]| players.join(local(" and "));
        let (key, name) = match self {
            Self::Down(players) => (if players.len() == 1 { "{} fell!" } else { "{} fell together!" }, names(players)),
            Self::Watching(player, _) => ("Watching {}", player.clone().unwrap_or_else(|| local("the party").into())),
            Self::RevivedBy(player) => ("{} revived you!", player.clone()),
            Self::Back(players) => (if players.len() == 1 { "{} is back!" } else { "{} are back!" }, names(players)),
            Self::Vane => return (local("Weathervane activated!"), String::new(), ""),
            Self::Alone => return (local("Continuing solo"), String::new(), ""),
        };
        let (prefix, suffix) = local(key).split_once("{}").expect("one player placeholder");
        (prefix, name, suffix)
    }
}

#[derive(Default, Debug)]
pub(crate) struct LifeHud {
    status: Option<Message>,
    flash: Option<(Message, Instant)>,
    entered: Option<Instant>,
    scene: Option<(u8, u32)>,
    beats: Option<u32>,
    settle: u32,
    hidden: bool,
}

const FLASH: Duration = Duration::from_millis(3400);

impl LifeHud {
    pub(crate) fn update(&mut self, view: (Life, Option<Mac>, Vec<Mac>, Vec<Mac>), events: Vec<Notice>, name: &impl Fn(Mac) -> String) {
        let (life, watching, living, fallen) = view;
        let status = match life {
            Life::Spectating => Some(Message::Watching(watching.map(name), living.len() > 1)),
            Life::Fallen => None, // The native button explains the action.
            Life::Alive if !fallen.is_empty() => Some(Message::Down(fallen.into_iter().map(name).collect())),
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
                Notice::RevivedBy(id) => flash = Some(Message::RevivedBy(name(id))),
                Notice::Back(id) if life == Life::Alive => back.push(name(id)),
                Notice::Back(_) => {}
                Notice::Vane => flash = Some(Message::Vane),
                Notice::Alone => flash = Some(Message::Alone),
                Notice::Fell(_) | Notice::YouFell { .. } | Notice::Watching(_) => self.flash = None,
            }
        }
        if flash.is_none() && !back.is_empty() {
            flash = Some(Message::Back(back));
        }
        if let Some(msg) = flash {
            self.flash = Some((msg, now));
        }
    }

    /// Room IDs change during the black screen. Count actual player updates
    /// after the load, so a slow load cannot reveal messages over black.
    pub(crate) fn observe_scene(&mut self, snap: &AlbwSnapshot, black: bool) {
        let scene = (snap.course, snap.stage);
        let changed = self.scene.replace(scene) != Some(scene);
        let delta = self.beats.replace(snap.hook_beats).map_or(0, |last| snap.hook_beats.wrapping_sub(last));
        let loading = black || !snap.in_game || snap.scene_pending || changed;
        let busy = snap.event_busy || matches!(snap.action_state, 144 | 145 | 152..=155);
        if loading {
            self.settle = 32;
        } else if busy {
            self.settle = self.settle.max(8);
        } else {
            let ticks = if snap.hook_active { delta.min(4) } else { 1 };
            self.settle = self.settle.saturating_sub(ticks);
        }
        let hidden = loading || busy || self.settle != 0;
        if self.hidden && !hidden {
            let now = Instant::now();
            self.entered = Some(now);
            if let Some((_, since)) = &mut self.flash {
                *since = now;
            }
        } else if !self.hidden && hidden {
            self.flash = None;
        }
        self.hidden = hidden;
    }

    pub(crate) fn hidden(&self) -> bool {
        self.hidden
    }

    pub(crate) fn active(&self) -> bool {
        !self.hidden && (self.status.is_some() || self.flash.as_ref().is_some_and(|(_, start)| start.elapsed() < FLASH))
    }

    fn visible(&mut self, now: Instant) -> Option<(&Message, f32, f32)> {
        if self.hidden { return None; }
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

    pub(crate) fn paint(&mut self, ctx: &Context, screen: Rect, language: Language, now: Instant) {
        let Some((msg, age, left)) = self.visible(now) else { return };
        if screen.width() < 64.0 || screen.height() < 40.0 {
            return;
        }
        let mut p = ctx
            .layer_painter(LayerId::new(Order::Foreground, Id::new("coop_life")))
            .with_clip_rect(screen);
        let t = transition(&mut p, age, left);
        let size = (screen.width() * 0.0305).clamp(14.0, 30.0).min(screen.height() * 0.07);
        let (before, name, after) = msg.parts(language);
        let after = if matches!(msg, Message::Watching(_, true)) { format!("{after}   L / R") } else { after.to_owned() };
        let cream = Color32::from_rgb(255, 248, 219);
        let probe = p.layout_no_wrap(format!("{before}{after}"), theme::hud(size), cream);
        let font = theme::hud(size * (screen.width() * 0.63 / probe.size().x.max(1.0)).clamp(0.65, 1.0));

        let gold = Color32::from_rgb(255, 219, 97);
        let radius = (size * 0.095).max(1.0);
        let width = screen.width() * 0.86;
        let line = |text: String, color, max: f32| {
            let mut job = egui::text::LayoutJob::simple_singleline(text, font.clone(), color);
            job.wrap = egui::text::TextWrapping::truncate_at_width(max.max(1.0));
            p.layout_job(job)
        };
        let prefix = line(before.into(), cream, width);
        let suffix = line(after, cream, width - prefix.size().x);
        let player = line(name, gold, width - prefix.size().x - suffix.size().x);
        // Use the top display's viewport, including letterboxing and DPI.
        let mut x = screen.left() + screen.width() * 0.101;
        let bottom = screen.bottom() - screen.height() * 0.11 + (1.0 - t) * size * 0.22;
        for text in [prefix, player, suffix] {
            if text.text().is_empty() {
                continue;
            }
            let at = pos2(x, bottom - text.size().y);
            x += text.size().x;
            outlined_text(&p, at, text, radius);
        }
    }
}

fn outlined_text(p: &Painter, at: Pos2, text: std::sync::Arc<egui::Galley>, radius: f32) {
    let outline = Color32::from_rgb(48, 28, 14);
    p.galley_with_override_text_color(at + vec2(0.0, radius * 1.65), text.clone(), outline);
    for i in 0..12 {
        let offset = egui::Vec2::angled(i as f32 * std::f32::consts::TAU / 12.0) * radius;
        p.galley_with_override_text_color(at + offset, text.clone(), outline);
    }
    p.galley(at, text, Color32::from_rgb(255, 248, 219));
}

fn speed_label(speed: SpeedUp, language: Language) -> String {
    use Language::*;
    match speed.factor() {
        None => crate::i18n::lookup(language, "Max").to_owned(),
        Some(factor) => {
            let label = format!("×{factor}");
            match language {
                French | Spanish | German | Italian | Portuguese | Dutch | Russian => label.replace('.', ","),
                _ => label,
            }
        }
    }
}

/// Keep both readings on one right edge. When FPS is hidden the multiplier
/// takes the first line, so it never leaves a gap or jumps with digit count.
pub(super) fn performance_hud(ctx: &Context, top: f32, fps: Option<f32>, speed: Option<SpeedUp>) {
    let fps = fps.filter(|rate| *rate > 0.0 && rate.is_finite());
    if fps.is_none() && speed.is_none() {
        return;
    }
    let screen = ctx.content_rect();
    let size = (screen.width() * 0.022).clamp(17.0, 23.0);
    let p = ctx.layer_painter(LayerId::new(Order::Foreground, Id::new("performance_hud")));
    let cream = Color32::from_rgb(255, 248, 219);
    let gold = Color32::from_rgb(255, 219, 97);
    let right = screen.right() - 15.0;
    let mut y = screen.top() + top;
    let radius = size * 0.075;
    if let Some(fps) = fps {
        let number = p.layout_no_wrap(format!("{fps:.0}"), theme::hud(size), cream);
        let unit = p.layout_no_wrap("FPS".into(), theme::hud(size * 0.62), gold);
        let height = number.size().y;
        let x = right - unit.size().x;
        outlined_text(&p, pos2(x - size * 0.23 - number.size().x, y), number, radius);
        outlined_text(&p, pos2(x, y + (height - unit.size().y) * 0.78), unit, radius * 0.84);
        // Account for the shadow below the digits and the next line's outline.
        y += height + radius * 2.65 + 2.0;
    }
    if let Some(speed) = speed {
        let text = p.layout_no_wrap(speed_label(speed, crate::i18n::current()), theme::hud(size), cream);
        let at = pos2(right - text.size().x, y);
        let center = at + vec2(-size * 0.58, text.size().y * 0.51);
        // Draw the fast-forward symbol without relying on a font's media glyphs.
        for offset in [-0.46, 0.0] {
            let c = center + vec2(size * offset, 0.0);
            let triangle = |r: f32| vec![c + vec2(-r, -1.32 * r), c + vec2(r, 0.0), c + vec2(-r, 1.32 * r)];
            p.add(Shape::convex_polygon(triangle(size * 0.31), DARK, Stroke::NONE));
            p.add(Shape::convex_polygon(triangle(size * 0.19), gold, Stroke::NONE));
        }
        outlined_text(&p, at, text, radius);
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

pub(super) fn sync_toast(ctx: &Context, text: &str, fraction: Option<f32>, top: Option<f32>) {
    let screen = ctx.content_rect();
    let p = ctx.layer_painter(LayerId::new(Order::Tooltip, Id::new("adventure_sync_notice")));
    let mut job = egui::text::LayoutJob::simple(
        text.to_owned(),
        theme::semibold(13.0),
        theme::TEXT,
        (screen.width() - 96.0).clamp(1.0, 420.0),
    );
    job.wrap.max_rows = 1;
    job.wrap.overflow_character = Some('…');
    job.halign = egui::Align::Center;
    let label = p.layout_job(job);
    let bar_h = if fraction.is_some() { 10.0 } else { 0.0 };
    let width = (label.size().x + 56.0).max(200.0).min((screen.width() - 32.0).max(120.0));
    let height = label.size().y + 16.0 + bar_h;
    let y = match top {
        Some(inset) => screen.top() + inset + height * 0.5,
        None => screen.bottom() - 24.0 - height * 0.5,
    };
    let rect = Rect::from_center_size(pos2(screen.center().x, y), vec2(width, height));
    p.rect_filled(rect.expand(1.8), 16, DARK);
    p.rect(rect, 14, theme::tint(52, 29, 17, 244), Stroke::new(1.2, GOLD), StrokeKind::Inside);
    for side in [-1.0, 1.0] {
        diamond(&p, rect.center() + vec2(side * (width * 0.5 - 14.0), 0.0), 2.5, 4.0, LIGHT);
    }
    let text_center_y = if fraction.is_some() { rect.top() + 8.0 + label.size().y * 0.5 } else { rect.center().y };
    p.galley(pos2(rect.center().x, text_center_y) - label.rect.center().to_vec2(), label, theme::TEXT);
    if let Some(frac) = fraction {
        let track = Rect::from_min_max(
            pos2(rect.left() + 26.0, rect.bottom() - 10.0),
            pos2(rect.right() - 26.0, rect.bottom() - 6.0),
        );
        p.rect_filled(track, 2.0, DARK);
        let filled = Rect::from_min_max(
            track.min,
            pos2(track.left() + track.width() * frac.clamp(0.0, 1.0), track.bottom()),
        );
        if filled.width() > 0.5 {
            p.rect_filled(filled, 2.0, LIGHT);
        }
    }
    ctx.request_repaint_after(Duration::from_millis(120));
}

#[cfg(test)]
mod tests {
    use super::*;
    const A: Mac = [2, 0, 0, 0, 0, 1];
    const B: Mac = [2, 0, 0, 0, 0, 2];

    #[test]
    fn fast_forward_labels_follow_the_selected_speed_and_language() {
        assert_eq!(SpeedUp::ALL.map(|s| speed_label(s, Language::French)), ["×1,5", "×2", "×3", "×4", "Max"]);
        assert_eq!(speed_label(SpeedUp::Times1_5, Language::English), "×1.5");
        assert_eq!(speed_label(SpeedUp::Unlimited, Language::Japanese), "最大");
    }

    #[test]
    fn fast_forward_uses_the_first_free_line() {
        let ctx = Context::default();
        theme::install(&ctx, Vec::new());
        for width in [320.0, 1920.0] {
            let screen = Rect::from_min_size(Pos2::ZERO, vec2(width, 240.0));
            let bounds = |fps, speed, label: &str| {
                let input = egui::RawInput { screen_rect: Some(screen), ..Default::default() };
                let frame = ctx.run_ui(input, |_| performance_hud(&ctx, 14.0, fps, speed));
                let mut area = Rect::NOTHING;
                for shape in &frame.shapes {
                    if let Shape::Text(text) = &shape.shape {
                        if text.galley.text() == label {
                            area = area.union(text.galley.rect.translate(text.pos.to_vec2()));
                        }
                    }
                }
                frame.drop_without_applying_deltas();
                area
            };
            let speed = Some(SpeedUp::Times3);
            let solo = bounds(None, speed, "×3");
            let stacked = bounds(Some(120.0), speed, "×3");
            let number = bounds(Some(120.0), speed, "120");
            assert!(solo.is_positive() && stacked.is_positive() && number.is_positive());
            assert!(screen.contains_rect(solo) && screen.contains_rect(stacked));
            assert_eq!(solo.right(), stacked.right());
            assert_eq!(solo.top(), number.top());
            assert!(stacked.top() > number.bottom(), "{stacked:?} overlaps {number:?}");
            assert_eq!(bounds(Some(0.0), speed, "×3"), solo);
            assert_eq!(bounds(Some(120.0), None, "×3"), Rect::NOTHING);
        }
    }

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
        assert_eq!(
            hud.visible(shown).unwrap().0.parts(Language::French),
            ("", "Benji".into(), " est tombé !")
        );
        hud.update((Life::Alive, None, vec![], vec![A]), vec![Notice::Vane], &name);
        assert_eq!(hud.visible(Instant::now()).unwrap().0, &Message::Vane);
        hud.update((Life::Alive, None, vec![], vec![]), vec![Notice::Back(A)], &name);
        let now = Instant::now();
        assert_eq!(
            hud.visible(now).unwrap().0.parts(Language::French),
            ("", "Benji".into(), " est de retour !")
        );
        assert!(hud.visible(now + FLASH).is_none());
    }

    #[test]
    fn spectating_switches_and_reviver_win_over_generic_messages() {
        let mut hud = LifeHud::default();
        hud.update((Life::Fallen, None, vec![A], vec![]), vec![Notice::YouFell { watched: true }], &name);
        assert!(hud.visible(Instant::now()).is_none());
        hud.update((Life::Spectating, Some(B), vec![A, B], vec![]), vec![Notice::Watching(B)], &name);
        let view = hud.visible(Instant::now()).unwrap().0;
        assert_eq!(view.parts(Language::French), ("Tu regardes ", "Luna".into(), ""));
        hud.update((Life::Spectating, Some(A), vec![A], vec![]), vec![Notice::Watching(A)], &name);
        assert_eq!(
            hud.visible(Instant::now()).unwrap().0.parts(Language::English),
            ("Watching ", "Benji".into(), "")
        );
        hud.update(
            (Life::Alive, None, vec![A, B], vec![]),
            vec![Notice::Back(B), Notice::RevivedBy(A)],
            &name,
        );
        assert_eq!(hud.visible(Instant::now()).unwrap().0, &Message::RevivedBy("Benji".into()));
        hud.update((Life::Alive, None, vec![A], vec![B]), vec![Notice::Fell(B)], &name);
        assert_eq!(hud.visible(Instant::now()).unwrap().0, &Message::Down(vec!["Luna".into()]));
    }

    #[test]
    fn two_players_share_one_line_and_keep_the_action() {
        let players = vec![name(A), name(B)];
        assert_eq!(Message::Down(players.clone()).parts(Language::French), ("", "Benji et Luna".into(), " sont tombés !"));
        assert_eq!(Message::Back(players).parts(Language::English), ("", "Benji and Luna".into(), " are back!"));
    }

    #[test]
    fn wait_for_the_new_scene_even_when_the_room_number_changes_early() {
        let mut hud = LifeHud::default();
        hud.update((Life::Spectating, Some(A), vec![A], vec![]), vec![], &name);
        let mut snap = AlbwSnapshot { in_game: true, hook_active: true, hook_beats: 500, stage: 26, ..Default::default() };
        snap.scene_pending = true;
        hud.observe_scene(&snap, false);
        assert!(hud.hidden() && !hud.active());
        snap.stage = 0;
        snap.scene_pending = false;
        for _ in 0..100 {
            hud.observe_scene(&snap, false);
            assert!(hud.visible(Instant::now()).is_none());
        }
        for i in 1..=32 {
            snap.hook_beats += 1;
            hud.observe_scene(&snap, false);
            assert_eq!(hud.active(), i == 32);
        }
        snap.event_busy = true;
        hud.observe_scene(&snap, false);
        assert!(!hud.active());
        snap.event_busy = false;
        hud.observe_scene(&snap, true);
        assert!(!hud.active());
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
                    hud.paint(&ctx, rect, Language::French, Instant::now() + Duration::from_secs(1));
                },
            );
            let mut labels = Vec::new();
            for shape in &out.shapes {
                if let Shape::Text(t) = &shape.shape {
                    labels.push(t.galley.text());
                    assert!(t.pos.x > w * 0.08 && t.pos.y > h * 0.7);
                    assert!(t.pos.y + t.galley.size().y < h * 0.92);
                }
                let bounds = shape.shape.visual_bounding_rect();
                assert!(!bounds.is_positive() || rect.expand(1.0).contains_rect(bounds), "{rect:?} {bounds:?}");
            }
            assert!(labels.contains(&"   L / R"));
            out.drop_without_applying_deltas();
        }
    }
}
