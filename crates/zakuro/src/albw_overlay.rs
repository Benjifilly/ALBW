//! The Essentials, the quality of life tools for The Legend of Zelda: A Link
//! Between Worlds (EUR, 00040000000EC400): Link's vitals, assists, and
//! anchors to warp back to from anywhere. In the menu's own window, or in a
//! small floating one (F4) while playing.

use std::path::Path;
use std::time::{Duration, Instant};

use egui::{pos2, vec2, Align, Color32, CornerRadius, Layout, Margin, Pos2, Rect, RichText, Sense, Shape, Stroke, StrokeKind, Ui, UiBuilder, Vec2};

use crate::albw_native::{self, AlbwEnhancements, AlbwSnapshot, WarpOutcome, ANCHOR_SLOTS, MAX_MAIAMAI, MAX_RUPEES};
use crate::theme::{self, Tone};
use crate::{GameOverlay, Memory, OverlayText};

const FEEDBACK_TTL: Duration = Duration::from_millis(2500);

#[derive(Clone)]
struct Feedback {
    text: String,
    since: Instant,
}

fn feedback_id() -> egui::Id {
    egui::Id::new("albw_essentials_feedback")
}

fn set_feedback(ctx: &egui::Context, text: impl Into<String>) {
    let entry = Feedback { text: text.into(), since: Instant::now() };
    ctx.data_mut(|data| data.insert_temp(feedback_id(), entry));
}

fn active_feedback(ctx: &egui::Context) -> Option<String> {
    let current = ctx.data_mut(|data| data.get_temp::<Feedback>(feedback_id()));
    match current {
        Some(entry) if entry.since.elapsed() < FEEDBACK_TTL => Some(entry.text),
        Some(_) => {
            ctx.data_mut(|data| data.remove::<Feedback>(feedback_id()));
            None
        }
        None => None,
    }
}

/// what a warp's end tells the player, joining the player named.
fn outcome_text(outcome: &WarpOutcome, joining: &str) -> String {
    match outcome {
        WarpOutcome::Arrived(Some(slot)) => format!("Warped to anchor {}", slot + 1),
        WarpOutcome::Arrived(None) => "Room reloaded".to_owned(),
        WarpOutcome::Joined => format!("Joined {joining}"),
        WarpOutcome::Refused => "The game refused the warp. Try again standing still".to_owned(),
        WarpOutcome::TimedOut => "The warp did not go through".to_owned(),
    }
}

#[derive(Default)]
pub struct AlbwNativeOverlay {
    announced_hook: bool,
    enhancements: AlbwEnhancements,
    /// the player a warp under way goes to.
    joining: String,
    /// FRESC_TEST_HEALTH: Link's quarters of a heart, set once two seconds
    /// into a game, for tests.
    test_health: Option<u8>,
    in_game_frames: u32,
    /// user/fresc_test_health.txt, with FRESC_TEST_HEALTH set: its number
    /// becomes Link's health once, and the file goes.
    test_file: Option<std::path::PathBuf>,
    /// FRESC_TRACE_LIFE: every change of Link's action, health or scene.
    trace_life: bool,
    traced: Option<(u16, u8, bool, bool, bool)>,
    /// the warp under way follows a watched Link, its end not told.
    quiet_warp: bool,
    /// FRESC_TRACE_WALL: the painting this Link is, and what of it is loaded.
    wall_probe: Option<crate::albw_wall::WallProbe>,
}

impl AlbwNativeOverlay {
    /// the overlay with its anchors kept in the data directory.
    pub fn with_data_dir(data: Option<&Path>) -> Self {
        Self {
            enhancements: AlbwEnhancements::with_data_dir(data),
            test_health: std::env::var("FRESC_TEST_HEALTH").ok().and_then(|value| value.trim().parse().ok()),
            test_file: std::env::var_os("FRESC_TEST_HEALTH").and(data.map(|data| data.join("user").join("fresc_test_health.txt"))),
            trace_life: std::env::var("FRESC_TRACE_LIFE").is_ok_and(|value| value == "1"),
            wall_probe: std::env::var("FRESC_TRACE_WALL").is_ok_and(|value| value == "1").then(crate::albw_wall::WallProbe::default),
            ..Self::default()
        }
    }

    fn test_and_trace(&mut self, memory: &mut Memory, snap: &AlbwSnapshot) {
        self.in_game_frames = if snap.in_game { self.in_game_frames.saturating_add(1) } else { 0 };
        if self.in_game_frames == 120 {
            if let Some(health) = self.test_health.take() {
                log::info!("test: Link's health set to {health} quarters");
                albw_native::write_u8(memory, snap.player_ptr + albw_native::OFF_PLAYER_HEALTH, health);
            }
        }
        if snap.in_game && self.in_game_frames % 30 == 0 {
            if let Some(file) = &self.test_file {
                if let Some(health) = std::fs::read_to_string(file).ok().and_then(|text| text.trim().parse::<u8>().ok()) {
                    let _ = std::fs::remove_file(file);
                    log::info!("test: Link's health set to {health} quarters");
                    albw_native::write_u8(memory, snap.player_ptr + albw_native::OFF_PLAYER_HEALTH, health);
                }
            }
        }
        if let Some(probe) = self.wall_probe.as_mut().filter(|_| snap.in_game) {
            let merged = crate::albw_coop::link_merged(memory, snap.player_ptr);
            probe.frame(memory, snap.player_ptr, merged, snap.action_state);
        }
        if self.trace_life {
            let now = (snap.action_state, snap.health, snap.in_game, snap.event_busy, snap.scene_pending);
            if self.traced != Some(now) {
                self.traced = Some(now);
                log::info!("life: action {} health {} in_game {} event {} scene {} at {:.2} {:.2} {:.2} room {}/{}", now.0, now.1, now.2, now.3, now.4, snap.pos_x, snap.pos_y, snap.pos_z, snap.course, snap.stage);
            }
        }
    }

    /// co-op moved Link after this frame's tools ran.
    pub fn link_moved(&mut self, moved: (u8, u32, f32, f32)) {
        self.enhancements.link_moved(moved);
    }

    /// a co-op spectator goes after the Link he watches, without a word.
    pub fn follow_player(&mut self, memory: &mut Memory, target: albw_native::PositionAnchor) {
        let snap = AlbwSnapshot::read(memory);
        let under_way = self.enhancements.warp.map(|warp| warp.stage);
        let started = under_way.is_none() && self.enhancements.warp_to_player(memory, target, &snap);
        if started {
            self.quiet_warp = self.enhancements.warp.is_some();
        }
        if self.trace_life {
            log::info!(
                "life: follow to {}/{} entrance {} from {}/{}: started {started}, under way {under_way:?}, idle {}",
                target.course,
                target.stage,
                target.entrance,
                snap.course,
                snap.stage,
                snap.idle()
            );
        }
    }

    /// sends Link to another player's, named name, in co-op. says why not
    /// when it cannot.
    pub fn join_player(&mut self, memory: &mut Memory, target: albw_native::PositionAnchor, name: &str) -> Result<(), &'static str> {
        let snap = AlbwSnapshot::read(memory);
        if !snap.in_game {
            return Err("Start playing first");
        }
        if self.enhancements.warp.is_some() {
            return Err("A warp is already under way");
        }
        if !snap.idle() {
            return Err("Stand still to warp");
        }
        if !target.matches_location(&snap) && !snap.warps_between_areas() {
            return Err("Recompile the game to warp between areas");
        }
        if !self.enhancements.warp_to_player(memory, target, &snap) {
            return Err("The warp could not start");
        }
        self.joining = name.to_owned();
        Ok(())
    }

    pub fn warp_to(&mut self, memory: &mut Memory, course: u8, stage: u32, entrance: u16, pos: Option<[f32; 3]>) -> Result<(), &'static str> {
        let snap = AlbwSnapshot::read(memory);
        self.enhancements.warp_to_coords(memory, course, stage, entrance, pos, &snap)
    }

    pub fn warp_in_progress(&self) -> bool {
        self.enhancements.warp.is_some()
    }

    /// The Essentials inside the menu's own window.
    pub fn essentials_ui_in_modal(&mut self, ui: &mut Ui, mut memory: Option<&mut Memory>) {
        let snap = memory.as_deref_mut().map(AlbwSnapshot::read);
        draw_essentials_ui(ui, memory, &mut self.enhancements, snap.as_ref(), true);
    }

    fn draw_enhancements_window(&mut self, ctx: &egui::Context, memory: &mut Memory, snap: &AlbwSnapshot, panel_open: &mut bool) {
        let mut close = false;
        let width = 400.0;
        egui::Window::new("ALBW Essentials")
            .id(egui::Id::new("albw_enhancements_window"))
            .title_bar(false)
            .frame(theme::dialog_frame())
            .resizable(false)
            .default_pos(Pos2::new(ctx.content_rect().right() - width - 30.0, 70.0))
            .default_width(width)
            .max_height((ctx.content_rect().height() - 40.0).max(200.0))
            .show(ctx, |ui| {
                ui.set_width(width);
                egui::Frame::new().inner_margin(Margin { left: 16, right: 8, top: 6, bottom: 0 }).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(theme::caps_text("ALBW Essentials", 12.0, theme::OCHRE));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if theme::close_button(ui).clicked() {
                                close = true;
                            }
                            ui.label(RichText::new("F4").font(theme::regular(12.0)).color(theme::TEXT_FAINT));
                        });
                    });
                });
                egui::Frame::new().inner_margin(Margin { left: 16, right: 12, top: 2, bottom: 14 }).show(ui, |ui| {
                    draw_essentials_ui(ui, Some(memory), &mut self.enhancements, Some(snap), false);
                });
            });
        if close {
            *panel_open = false;
        }
    }
}

/// The Essentials, in two columns in the menu's window (`embedded`), in one
/// in the floating window.
pub fn draw_essentials_ui(ui: &mut Ui, mut memory: Option<&mut Memory>, tools: &mut AlbwEnhancements, snapshot: Option<&AlbwSnapshot>, embedded: bool) {
    let snap = match (snapshot, memory.as_deref_mut()) {
        (Some(s), _) => *s,
        (None, Some(mem)) => AlbwSnapshot::read(mem),
        (None, None) => AlbwSnapshot::default(),
    };
    let id_salt = if embedded { "albw_essentials_modal" } else { "albw_essentials_window" };
    ui.push_id(id_salt, |ui| {
        egui::ScrollArea::vertical().auto_shrink([false, !embedded]).show(ui, |ui| {
            egui::Frame::new().inner_margin(Margin { right: 12, ..Margin::ZERO }).show(ui, |ui| essentials_contents(ui, memory, tools, &snap, embedded));
        });
    });
}

/// what the Essentials show, kept clear of the scroll bar.
fn essentials_contents(ui: &mut Ui, mut memory: Option<&mut Memory>, tools: &mut AlbwEnhancements, snap: &AlbwSnapshot, embedded: bool) {
    ui.spacing_mut().item_spacing.y = 6.0;
    header(ui, snap, memory.is_some(), embedded);
    let two_columns = embedded && ui.available_width() >= 640.0;
    if two_columns {
        let gap = 20.0;
        let width = ((ui.available_width() - gap) / 2.0).floor();
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            ui.allocate_ui_with_layout(vec2(width, 0.0), Layout::top_down(Align::Min), |ui| {
                ui.set_width(width);
                link_column(ui, memory.as_deref_mut(), tools, snap);
            });
            ui.allocate_ui_with_layout(vec2(width, 0.0), Layout::top_down(Align::Min), |ui| {
                ui.set_width(width);
                anchors_column(ui, memory.as_deref_mut(), tools, snap);
            });
        });
    } else {
        link_column(ui, memory.as_deref_mut(), tools, snap);
        anchors_column(ui, memory.as_deref_mut(), tools, snap);
    }
    theme::section(ui, "Live details");
    details(ui, tools, snap, embedded);
}

/// where Link is, and how the native hook stands.
fn header(ui: &mut Ui, snap: &AlbwSnapshot, running: bool, embedded: bool) {
    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            let (title, sub) = if snap.in_game {
                (albw_native::course_name(snap.course).to_owned(), format!("Room {}  ·  entrance {}", snap.stage, snap.entrance))
            } else if running {
                ("Title screen".to_owned(), "Load your save to use the live tools.".to_owned())
            } else {
                ("No game running".to_owned(), "Assists set now apply once the game starts.".to_owned())
            };
            ui.label(RichText::new(title).font(theme::display(if embedded { 22.0 } else { 19.0 })).color(theme::TEXT));
            ui.label(RichText::new(sub).font(theme::regular(12.0)).color(theme::TEXT_FAINT));
        });
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if let Some(message) = active_feedback(ui.ctx()) {
                theme::chip(ui, &message, theme::GOOD);
                ui.ctx().request_repaint_after(Duration::from_millis(200));
            } else if snap.warps_between_areas() {
                theme::chip(ui, "Native hook", theme::GOOD);
            } else if snap.hook_active {
                theme::chip(ui, "Old hook", theme::OCHRE).on_hover_text("Recompile the game to warp between areas.");
            } else if running {
                theme::chip(ui, "Interpreter", theme::TEXT_DIM);
            }
        });
    });
}

/// Link's vitals, quick fixes and assists.
fn link_column(ui: &mut Ui, mut memory: Option<&mut Memory>, tools: &mut AlbwEnhancements, snap: &AlbwSnapshot) {
    theme::section(ui, "Link");
    let gap = 6.0;
    let width = ((ui.available_width() - gap * 2.0) / 3.0).floor().max(80.0);
    let live = snap.in_game;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = gap;
        let hearts = if live { albw_native::format_hearts(snap.health, snap.max_health) } else { "—".to_owned() };
        let ratio = if live && snap.max_health > 0 { snap.health as f32 / snap.max_health as f32 } else { 0.0 };
        let heart = if tools.auto_heal { theme::GOOD } else { theme::BAD };
        stat_tile(ui, width, "Hearts", &hearts, Some((ratio, heart)), |p, r| paint_heart(p, r, heart));
        let rupees = if live { snap.rupees.to_string() } else { "—".to_owned() };
        let share = if live { snap.rupees as f32 / MAX_RUPEES as f32 } else { 0.0 };
        stat_tile(ui, width, "Rupees", &rupees, Some((share, theme::GOOD)), paint_rupee);
        let maiamai = if live { format!("{} / {}", snap.maiamai, MAX_MAIAMAI) } else { "—".to_owned() };
        let found = if live { snap.maiamai as f32 / MAX_MAIAMAI as f32 } else { 0.0 };
        stat_tile(ui, width, "Maiamai", &maiamai, Some((found, theme::VIOLET_BRIGHT)), paint_maiamai);
    });
    ui.add_space(2.0);
    ui.add_enabled_ui(live && memory.is_some(), |ui| {
        theme::custom_row(ui, "Hearts", |ui| {
            if theme::button_sized(ui, "Refill", Tone::Primary, 24.0).clicked() {
                if let Some(mem) = memory.as_deref_mut() {
                    if tools.refill_hearts(mem, snap) {
                        set_feedback(ui.ctx(), "Hearts refilled");
                    }
                }
            }
        });
        theme::custom_row(ui, "Rupees", |ui| {
            if theme::button_sized(ui, "Max", Tone::Secondary, 24.0).on_hover_text("9999 rupees").clicked() {
                if let Some(mem) = memory.as_deref_mut() {
                    if tools.set_rupees(mem, snap, MAX_RUPEES) {
                        set_feedback(ui.ctx(), "Rupees set to 9999");
                    }
                }
            }
            for amount in [1000u16, 100] {
                if theme::button_sized(ui, &format!("+{amount}"), Tone::Secondary, 24.0).clicked() {
                    if let Some(mem) = memory.as_deref_mut() {
                        if tools.add_rupees(mem, snap, amount) {
                            set_feedback(ui.ctx(), format!("{amount} rupees added"));
                        }
                    }
                }
            }
        });
    });

    theme::section(ui, "Assists");
    let before = (tools.auto_heal, tools.speed_mult);
    theme::toggle_row(ui, "Auto-heal", &mut tools.auto_heal).response.on_hover_text("Keeps Link's hearts full. Falling into a pit or water still sends him back.");
    theme::slider_row(ui, "Move speed", &mut tools.speed_mult, 1.0..=2.0, 0.05, |v| format!("{v:.2}x")).response.on_hover_text("Speeds Link up while he walks, never during jumps, falls or events.");
    if (tools.auto_heal, tools.speed_mult) != before {
        tools.keep();
    }
}

/// the anchors, and the room reload.
fn anchors_column(ui: &mut Ui, mut memory: Option<&mut Memory>, tools: &mut AlbwEnhancements, snap: &AlbwSnapshot) {
    theme::section(ui, "Anchors");
    let across = snap.warps_between_areas();
    let note = if across {
        "Save a spot, then warp back to it from anywhere. Warps wait until Link stands or walks."
    } else {
        "Save a spot, then warp back to it in the same room. Recompile the game to warp from anywhere."
    };
    ui.add(egui::Label::new(RichText::new(note).font(theme::regular(12.0)).color(theme::TEXT_DIM)).wrap());
    let warping = tools.warp.map(|warp| warp.slot);
    for slot in 0..ANCHOR_SLOTS {
        let anchor = tools.anchors[slot];
        let mut asked = None;
        anchor_card(ui, slot, anchor, snap, tools.can_warp(slot, snap), warping == Some(Some(slot)), &mut asked);
        match asked {
            Some(AnchorAsk::Save) if tools.save_anchor(slot, snap) => set_feedback(ui.ctx(), format!("Anchor {} saved", slot + 1)),
            Some(AnchorAsk::Clear) if tools.clear_anchor(slot) => set_feedback(ui.ctx(), format!("Anchor {} cleared", slot + 1)),
            Some(AnchorAsk::Warp) => {
                if let Some(mem) = memory.as_deref_mut() {
                    let same_room = anchor.is_some_and(|anchor| anchor.matches_location(snap));
                    if tools.warp_to_anchor(mem, slot, snap) {
                        set_feedback(ui.ctx(), if same_room { format!("Warped to anchor {}", slot + 1) } else { "Warping…".to_owned() });
                    }
                }
            }
            _ => {}
        }
    }
    ui.add_space(2.0);
    let reload = ui.add_enabled_ui(across && snap.idle() && tools.warp.is_none(), |ui| theme::action_row(ui, "Reload this room", Some("Get unstuck"))).inner;
    if reload.response.clicked() {
        if let Some(mem) = memory.as_deref_mut() {
            if tools.reload_room(mem, snap) {
                set_feedback(ui.ctx(), "Reloading the room…");
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum AnchorAsk {
    Save,
    Warp,
    Clear,
}

/// one anchor: where it is, and what can be done with it.
fn anchor_card(ui: &mut Ui, slot: usize, anchor: Option<albw_native::PositionAnchor>, snap: &AlbwSnapshot, can_warp: bool, warping: bool, asked: &mut Option<AnchorAsk>) {
    let height = 58.0;
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    let painter = ui.painter();
    let set = anchor.is_some();
    let stroke = if warping { theme::OCHRE } else if set { theme::LINE_STRONG } else { theme::LINE };
    painter.rect(rect, CornerRadius::same(theme::RADIUS), if set { theme::RAISED } else { theme::tint(0, 0, 0, 40) }, Stroke::new(1.0, stroke), StrokeKind::Inside);
    let badge = Rect::from_center_size(pos2(rect.left() + 24.0, rect.center().y), Vec2::splat(28.0));
    painter.circle(badge.center(), 14.0, if set { theme::OCHRE_WASH } else { theme::RAISED }, Stroke::new(1.0, if set { theme::OCHRE_LINE } else { theme::LINE_STRONG }));
    let number = painter.layout_no_wrap((slot + 1).to_string(), theme::semibold(13.0), if set { theme::OCHRE_BRIGHT } else { theme::TEXT_FAINT });
    painter.galley(badge.center() - number.size() / 2.0, number, theme::TEXT);

    let mut buttons = ui.new_child(UiBuilder::new().max_rect(rect.shrink2(vec2(12.0, 0.0))).layout(Layout::right_to_left(Align::Center)));
    buttons.spacing_mut().item_spacing.x = 6.0;
    if set {
        let warp = buttons.add_enabled_ui(can_warp, |ui| theme::button_sized(ui, if warping { "Warping" } else { "Warp" }, Tone::Primary, 26.0)).inner;
        let warp = warp.on_disabled_hover_text(if snap.in_game { "Link has to stand or walk, with no event running." } else { "Load your save first." });
        if warp.clicked() {
            *asked = Some(AnchorAsk::Warp);
        }
        if buttons.add_enabled_ui(snap.in_game, |ui| theme::button_sized(ui, "Save here", Tone::Secondary, 26.0)).inner.clicked() {
            *asked = Some(AnchorAsk::Save);
        }
        if theme::close_button(&mut buttons).on_hover_text("Clear this anchor").clicked() {
            *asked = Some(AnchorAsk::Clear);
        }
    } else if buttons.add_enabled_ui(snap.in_game, |ui| theme::button_sized(ui, "Save here", Tone::Secondary, 26.0)).inner.clicked() {
        *asked = Some(AnchorAsk::Save);
    }
    let text_left = badge.right() + 12.0;
    let text_right = buttons.min_rect().left() - 10.0;
    let width = (text_right - text_left).max(40.0);
    let painter = ui.painter();
    let (title, sub) = match anchor {
        Some(anchor) => {
            let title = albw_native::course_name(anchor.course).to_owned();
            let sub = if warping {
                "Warping…".to_owned()
            } else if anchor.matches_location(snap) {
                format!("Room {}  ·  here", anchor.stage)
            } else {
                format!("Room {}", anchor.stage)
            };
            (title, sub)
        }
        None => ("Empty".to_owned(), "Save Link's spot to come back to it".to_owned()),
    };
    let title_color = if set { theme::TEXT } else { theme::TEXT_FAINT };
    let galley = clipped(painter, &title, theme::semibold(13.5), title_color, width);
    painter.galley(pos2(text_left, rect.top() + 11.0), galley, title_color);
    let galley = clipped(painter, &sub, theme::regular(11.5), theme::TEXT_FAINT, width);
    painter.galley(pos2(text_left, rect.top() + 31.0), galley, theme::TEXT_FAINT);
}

fn clipped(painter: &egui::Painter, text: &str, font: egui::FontId, color: Color32, width: f32) -> std::sync::Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::simple_singleline(text.to_owned(), font, color);
    job.wrap = egui::text::TextWrapping::truncate_at_width(width);
    painter.layout_job(job)
}

/// the pointers and numbers behind the tools, folded away.
fn details(ui: &mut Ui, tools: &AlbwEnhancements, snap: &AlbwSnapshot, embedded: bool) {
    egui::CollapsingHeader::new(RichText::new("Player, room and hook").font(theme::semibold(12.5)).color(theme::TEXT_DIM))
        .id_salt(if embedded { "albw_diag_modal" } else { "albw_diag_win" })
        .default_open(false)
        .show(ui, |ui| {
            egui::Grid::new(if embedded { "albw_diag_grid_modal" } else { "albw_diag_grid_win" }).num_columns(2).spacing([16.0, 4.0]).show(ui, |ui| {
                let pointer = |ptr: u32| if ptr == 0 { "—".to_owned() } else { format!("0x{ptr:08X}") };
                diag_row(ui, "Player", &pointer(snap.player_ptr));
                diag_row(ui, "GameMgr", &pointer(snap.game_ptr));
                diag_row(ui, "Area", &format!("{} ({})", snap.course, albw_native::course_name(snap.course)));
                diag_row(ui, "Room / entrance", &format!("{} / {}", snap.stage, snap.entrance));
                let position = if snap.in_game { format!("{:.2}, {:.2}, {:.2}", snap.pos_x, snap.pos_y, snap.pos_z) } else { "—".to_owned() };
                diag_row(ui, "Position", &position);
                diag_row(ui, "Facing", &if snap.in_game { format!("{:.1}°", snap.yaw_deg) } else { "—".to_owned() });
                let action = match snap.action_state {
                    0 => "Standing".to_owned(),
                    1 => "Walking".to_owned(),
                    u16::MAX => "—".to_owned(),
                    other => format!("Busy ({other})"),
                };
                diag_row(ui, "Action", &action);
                diag_row(ui, "Event", if snap.event_busy { "Running" } else { "None" });
                diag_row(ui, "Hook", &format!("version {}, {} calls", snap.hook_version, snap.hook_beats));
                diag_row(ui, "Speed", &format!("{:.2}x", tools.clamped_speed()));
            });
        });
}

impl GameOverlay for AlbwNativeOverlay {
    fn frame(&mut self, memory: &mut Memory) -> OverlayText {
        let snap = AlbwSnapshot::read(memory);
        self.test_and_trace(memory, &snap);
        let outcome = self.enhancements.after_frame(memory, &snap);
        if self.trace_life {
            if let Some(outcome) = &outcome {
                log::info!("life: warp ended {outcome:?}");
            }
        }
        let notice = match outcome {
            Some(_) if std::mem::take(&mut self.quiet_warp) => None,
            Some(outcome) => Some(outcome_text(&outcome, &self.joining)),
            None if snap.hook_active && !self.announced_hook => {
                self.announced_hook = true;
                Some(if snap.warps_between_areas() { "Native hook running".to_owned() } else { "Native hook running, an old one: recompile the game for every Essential".to_owned() })
            }
            None => None,
        };
        OverlayText { corner: None, notice }
    }

    fn ui(&mut self, ctx: &egui::Context, memory: &mut Memory, panel_open: &mut bool) {
        if *panel_open {
            let snap = AlbwSnapshot::read(memory);
            self.draw_enhancements_window(ctx, memory, &snap, panel_open);
        }
    }
}

/// a number with its icon, what it counts, and a thin bar of how full it is.
fn stat_tile(ui: &mut Ui, width: f32, label: &str, value: &str, bar: Option<(f32, Color32)>, icon: impl FnOnce(&egui::Painter, Rect)) {
    let (rect, _) = ui.allocate_exact_size(vec2(width, 64.0), Sense::hover());
    let painter = ui.painter();
    painter.rect(rect, CornerRadius::same(theme::RADIUS), theme::RAISED, Stroke::new(1.0, theme::LINE), StrokeKind::Inside);
    icon(painter, Rect::from_min_size(rect.min + vec2(12.0, 12.0), Vec2::splat(18.0)));
    let value_galley = clipped(painter, value, theme::semibold(16.0), theme::TEXT, rect.width() - 46.0);
    painter.galley(pos2(rect.left() + 38.0, rect.top() + 10.0), value_galley, theme::TEXT);
    let label_galley = theme::caps(painter, label, 10.0, theme::TEXT_FAINT);
    painter.galley(pos2(rect.left() + 12.0, rect.top() + 36.0), label_galley, theme::TEXT_FAINT);
    if let Some((ratio, color)) = bar {
        let track = Rect::from_min_max(pos2(rect.left() + 12.0, rect.bottom() - 10.0), pos2(rect.right() - 12.0, rect.bottom() - 7.0));
        painter.rect_filled(track, CornerRadius::same(2), theme::tint(255, 238, 214, 22));
        let filled = Rect::from_min_max(track.min, pos2(track.left() + track.width() * ratio.clamp(0.0, 1.0), track.bottom()));
        painter.rect_filled(filled, CornerRadius::same(2), color);
    }
}

fn diag_row(ui: &mut Ui, label: &str, value: &str) {
    ui.label(RichText::new(label).font(theme::regular(12.0)).color(theme::TEXT_DIM));
    ui.label(RichText::new(value).font(theme::mono(11.5)).color(theme::TEXT));
    ui.end_row();
}

fn paint_heart(painter: &egui::Painter, rect: Rect, color: Color32) {
    let size = rect.width();
    let cx = rect.center().x;
    let top_y = rect.top() + size * 0.34;
    let lobe_r = size * 0.23;
    let dx = size * 0.19;
    painter.circle_filled(Pos2::new(cx - dx, top_y), lobe_r, color);
    painter.circle_filled(Pos2::new(cx + dx, top_y), lobe_r, color);
    let body = vec![
        Pos2::new(cx - size * 0.41, top_y + size * 0.06),
        Pos2::new(cx, top_y - size * 0.08),
        Pos2::new(cx + size * 0.41, top_y + size * 0.06),
        Pos2::new(cx, rect.bottom() - size * 0.08),
    ];
    painter.add(Shape::convex_polygon(body, color, Stroke::NONE));
}

fn paint_rupee(painter: &egui::Painter, rect: Rect) {
    let size = rect.width();
    let (cx, cy) = (rect.center().x, rect.center().y);
    let (w, h, m) = (size * 0.30, size * 0.46, size * 0.20);
    let pts = vec![Pos2::new(cx, cy - h), Pos2::new(cx + w, cy - m), Pos2::new(cx + w, cy + m), Pos2::new(cx, cy + h), Pos2::new(cx - w, cy + m), Pos2::new(cx - w, cy - m)];
    painter.add(Shape::convex_polygon(pts, theme::GOOD, Stroke::NONE));
}

fn paint_maiamai(painter: &egui::Painter, rect: Rect) {
    let size = rect.width();
    let c = rect.center();
    painter.circle_stroke(c, size * 0.36, Stroke::new(size * 0.12, theme::VIOLET_BRIGHT));
    painter.circle_filled(c, size * 0.12, theme::VIOLET_BRIGHT);
}

#[cfg(test)]
mod tests {
    use super::*;
    use zakuro_core::memory::{MemoryRegion, MemoryState, Permission};

    const TEST_PLAYER_PTR: u32 = 0x0820_2000;

    fn mapped_in_game_memory() -> Memory {
        let mut memory = Memory::new(false, 64 * 1024 * 1024);
        let bss = memory.phys.allocate(MemoryRegion::Base, 0x20000).unwrap();
        memory.map(0x0070_0000, bss.addr, 0x20000, Permission::RW, MemoryState::Static);
        let scratch = memory.phys.allocate(MemoryRegion::Base, 0x2000).unwrap();
        memory.map(0x007A_F000, scratch.addr, 0x2000, Permission::RW, MemoryState::Private);
        let heap = memory.phys.allocate(MemoryRegion::Base, 0x8000).unwrap();
        let base = 0x0820_0000;
        memory.map(base, heap.addr, 0x8000, Permission::RW, MemoryState::Private);

        let (game_ptr, singleton_ptr, player_ptr, task) = (base, base + 0x1000, TEST_PLAYER_PTR, base + 0x4000);
        albw_native::write_u32(&mut memory, albw_native::PTR_GAME_MGR, game_ptr);
        albw_native::write_u32(&mut memory, albw_native::PTR_PLAYER_SINGLETON, singleton_ptr);
        albw_native::write_u32(&mut memory, singleton_ptr + albw_native::OFF_PLAYER_FROM_SINGLETON, player_ptr);
        albw_native::write_u32(&mut memory, albw_native::PTR_TASK_MGR, task);
        albw_native::write_u32(&mut memory, task, albw_native::TASK_MGR_VTABLE);
        albw_native::write_u8(&mut memory, game_ptr + albw_native::OFF_GAME_COURSE, 0);
        albw_native::write_u32(&mut memory, game_ptr + albw_native::OFF_GAME_STAGE, 1);
        albw_native::write_u8(&mut memory, player_ptr + albw_native::OFF_PLAYER_HEALTH, 8);
        albw_native::write_u8(&mut memory, player_ptr + albw_native::OFF_PLAYER_MAX_HEALTH, 12);
        albw_native::write_u16(&mut memory, player_ptr + albw_native::OFF_PLAYER_RUPEES, 50);
        albw_native::write_u8(&mut memory, player_ptr + albw_native::OFF_PLAYER_MAIAMAI, 3);
        albw_native::write_u32(&mut memory, albw_native::SCRATCH_HEARTBEAT, 7);
        albw_native::write_u32(&mut memory, albw_native::SCRATCH_PLAYER_PTR, player_ptr);
        memory
    }

    #[test]
    fn the_overlay_announces_the_hook_once_heals_and_draws_the_panel() {
        let mut memory = mapped_in_game_memory();
        let mut overlay = AlbwNativeOverlay::default();
        overlay.enhancements.auto_heal = true;
        assert!(overlay.frame(&mut memory).notice.as_deref().is_some_and(|notice| notice.starts_with("Native hook running")));
        assert_eq!(overlay.frame(&mut memory), OverlayText::default());
        assert_eq!(albw_native::read_u8(&mut memory, TEST_PLAYER_PTR + albw_native::OFF_PLAYER_HEALTH), Some(12));

        let ctx = egui::Context::default();
        theme::install(&ctx, Vec::new());
        let screen = egui::Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 720.0));
        let mut panel_open = true;
        ctx.run_ui(egui::RawInput { screen_rect: Some(screen), ..Default::default() }, |ui| {
            overlay.ui(ui.ctx(), &mut memory, &mut panel_open);
        })
        .drop_without_applying_deltas();
        assert!(panel_open);
        assert!(ctx.memory(|m| m.area_rect(egui::Id::new("albw_enhancements_window"))).is_some());
    }

    #[test]
    fn draw_essentials_ui_renders_both_embedded_and_standalone_modes() {
        let mut memory = mapped_in_game_memory();
        let mut enhancements = AlbwEnhancements::default();
        let snap = AlbwSnapshot::read(&mut memory);
        assert!(enhancements.save_anchor(0, &snap));
        let ctx = egui::Context::default();
        theme::install(&ctx, Vec::new());
        for size in [Vec2::new(1280.0, 720.0), Vec2::new(800.0, 360.0)] {
            ctx.run_ui(egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(Pos2::ZERO, size)), ..Default::default() }, |ui| {
                draw_essentials_ui(ui, Some(&mut memory), &mut enhancements, Some(&snap), true);
                draw_essentials_ui(ui, Some(&mut memory), &mut enhancements, None, false);
                ui.push_id("preview_none", |ui| {
                    draw_essentials_ui(ui, None, &mut enhancements, None, true);
                });
            })
            .drop_without_applying_deltas();
        }
    }
}
