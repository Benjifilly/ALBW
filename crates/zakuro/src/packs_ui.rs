//! the mods window's pages: a game's texture packs, which can be turned on
//! and off and put in the order they win in, and its game file mods.

use crate::i18n::{tf, tr};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, TryRecvError};
use std::time::{Duration, Instant};

use egui::{pos2, vec2, Align, Color32, CornerRadius, Id, Key, Layout, Margin, Painter, Rect, RichText, Sense, Stroke, StrokeKind, TextureOptions, Ui, UiBuilder, Vec2};
use zakuro_gpu::pack::{Hashing, Survey};

use crate::menus::Action;
use crate::packs::{self, Found, ROOT_PACK};
use crate::settings::{game_key, Renderer, Settings};
use crate::theme::{self, Tone};

enum Inspection {
    Pending(Receiver<packs::Inspected>),
    Done { survey: Survey, thumbnails: Vec<egui::TextureHandle> },
}

/// what a click on a pack's card asks for.
#[derive(Clone, Copy, PartialEq, Eq)]
enum CardAsk {
    Select,
    Toggle,
    Up,
    Down,
}

/// the mods window's state: the game whose packs show, the packs found,
/// what each holds once looked at, and the one picked.
#[derive(Default)]
pub struct PacksView {
    pub tab: u8,
    /// the running game's packs being read again.
    pub applying: bool,
    /// the pictures the GPU draws with right now.
    pub live_pictures: usize,
    /// how far copying a pack in has come, files done and in all.
    pub copying: Option<(usize, usize)>,
    /// the game's title id and its mods folder.
    game: Option<(u64, PathBuf)>,
    in_game: bool,
    found: Vec<Found>,
    looked: Option<Instant>,
    inspected: HashMap<PathBuf, Inspection>,
    selected: Option<PathBuf>,
    game_files: Option<packs::GameFiles>,
}

const CARD_HEIGHT: f32 = 76.0;

impl PacksView {
    /// the game whose packs show, and whether it runs.
    pub fn set_game(&mut self, game: Option<(u64, PathBuf)>, in_game: bool) {
        if self.game != game {
            self.game = game;
            self.found.clear();
            self.selected = None;
            self.rescan();
        }
        self.in_game = in_game;
    }

    /// looks at the folders again from scratch.
    pub fn rescan(&mut self) {
        self.looked = None;
        self.inspected.clear();
        self.game_files = None;
    }

    fn textures(&self) -> Option<PathBuf> {
        self.game.as_ref().map(|(_, mods)| mods.join("textures"))
    }

    /// looks at the textures folder again every second or two, and takes in
    /// what the packs were found to hold.
    pub fn refresh(&mut self, ctx: &egui::Context, settings: &Settings) {
        if self.looked.is_none_or(|at| at.elapsed() > Duration::from_millis(1500)) {
            self.looked = Some(Instant::now());
            let choices = self.game.as_ref().and_then(|(id, _)| settings.texture_pack_choices.get(&game_key(*id)).cloned()).unwrap_or_default();
            self.found = self.textures().map(|textures| packs::find(&textures, &choices)).unwrap_or_default();
            for pack in &self.found {
                self.inspected.entry(pack.path.clone()).or_insert_with(|| Inspection::Pending(packs::inspect(pack.path.clone())));
            }
            let found = &self.found;
            self.inspected.retain(|path, _| found.iter().any(|pack| &pack.path == path));
            if self.game_files.is_none() {
                self.game_files = self.game.as_ref().map(|(_, mods)| packs::game_files(mods));
            }
            if !self.selected.as_ref().is_some_and(|selected| self.found.iter().any(|pack| &pack.path == selected)) {
                self.selected = self.found.first().map(|pack| pack.path.clone());
            }
        }
        let mut waiting = false;
        for (path, inspection) in &mut self.inspected {
            if let Inspection::Pending(receive) = inspection {
                match receive.try_recv() {
                    Ok(done) => {
                        let thumbnails =
                            done.thumbnails.into_iter().enumerate().map(|(i, image)| ctx.load_texture(format!("pack {} {i}", path.display()), image, TextureOptions::LINEAR)).collect();
                        *inspection = Inspection::Done { survey: done.survey, thumbnails };
                    }
                    Err(TryRecvError::Empty) => waiting = true,
                    Err(TryRecvError::Disconnected) => *inspection = Inspection::Done { survey: Survey::default(), thumbnails: Vec::new() },
                }
            }
        }
        let soon = waiting || self.copying.is_some() || self.applying;
        ctx.request_repaint_after(Duration::from_millis(if soon { 120 } else { 1600 }));
    }

    /// what the window's header says of the packs, and its color.
    pub fn status(&self, settings: &Settings) -> (&'static str, Color32) {
        if !settings.texture_packs {
            ("Off", theme::TEXT_FAINT)
        } else if settings.renderer != Renderer::Vulkan || !settings.hardware_rasterizer {
            ("Needs Vulkan", theme::BAD)
        } else if self.applying {
            ("Applying", theme::OCHRE)
        } else if self.in_game {
            ("Live", theme::GOOD)
        } else {
            ("Applies at start", theme::TEXT_DIM)
        }
    }

    fn survey(&self, pack: &Found) -> Option<&Survey> {
        match self.inspected.get(&pack.path) {
            Some(Inspection::Done { survey, .. }) => Some(survey),
            _ => None,
        }
    }

    fn thumbnails(&self, pack: &Found) -> &[egui::TextureHandle] {
        match self.inspected.get(&pack.path) {
            Some(Inspection::Done { thumbnails, .. }) => thumbnails,
            _ => &[],
        }
    }

    fn name(&self, pack: &Found) -> String {
        match self.survey(pack).and_then(|survey| survey.name.clone()) {
            Some(name) => name,
            None if pack.folder == ROOT_PACK => "Textures folder".to_owned(),
            None => pack.folder.clone(),
        }
    }

    /// keeps the packs' order and which draw, and has the running game take them.
    fn changed(&mut self, settings: &mut Settings, actions: &mut Vec<Action>) {
        if let Some((id, _)) = &self.game {
            settings.texture_pack_choices.insert(game_key(*id), packs::choices(&self.found));
        }
        if self.in_game {
            actions.push(Action::ApplyTexturePacks);
        }
    }

    /// the texture packs page.
    pub fn texture_page(&mut self, ui: &mut Ui, settings: &mut Settings, actions: &mut Vec<Action>) {
        let body = ui.available_rect_before_wrap();
        ui.allocate_rect(body, Sense::hover());
        if self.in_game && body.width() < 600.0 {
            let mut column = ui.new_child(UiBuilder::new().max_rect(body).layout(Layout::top_down(Align::Min)));
            egui::ScrollArea::vertical().id_salt("packs preview").auto_shrink([false, false]).show(&mut column, |ui| {
                egui::Frame::new().inner_margin(14).show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 8.0;
                    self.list(ui, settings, actions);
                    if !self.found.is_empty() {
                        ui.separator();
                        self.detail(ui, actions);
                    }
                });
            });
            return;
        }
        let split = body.left() + (body.width() * 0.57).floor();
        let left = Rect::from_min_max(body.min, pos2(split, body.bottom()));
        let right = Rect::from_min_max(pos2(split, body.top()), body.max);
        ui.painter().line_segment([pos2(split, body.top() + 14.0), pos2(split, body.bottom() - 14.0)], Stroke::new(1.0, theme::LINE));

        let mut list = ui.new_child(UiBuilder::new().max_rect(left).layout(Layout::top_down(Align::Min)));
        egui::ScrollArea::vertical().id_salt("packs list").auto_shrink([false, false]).show(&mut list, |ui| {
            egui::Frame::new().inner_margin(Margin { left: 18, right: 16, top: 14, bottom: 16 }).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 8.0;
                self.list(ui, settings, actions);
            });
        });

        let mut detail = ui.new_child(UiBuilder::new().max_rect(right).layout(Layout::top_down(Align::Min)));
        egui::ScrollArea::vertical().id_salt("pack detail").auto_shrink([false, false]).show(&mut detail, |ui| {
            egui::Frame::new().inner_margin(Margin { left: 20, right: 20, top: 16, bottom: 16 }).show(ui, |ui| {
                self.detail(ui, actions);
            });
        });
    }

    fn list(&mut self, ui: &mut Ui, settings: &mut Settings, actions: &mut Vec<Action>) {
        let Some(&(program_id, _)) = self.game.as_ref() else {
            ui.add_space(20.0);
            ui.label(RichText::new(tr("Add a game to the library to give it texture packs.").as_ref()).color(theme::TEXT_DIM));
            return;
        };
        // The global switch is applied once by App::apply_settings.
        theme::toggle_row(ui, "Texture packs", &mut settings.texture_packs);
        if settings.renderer != Renderer::Vulkan || !settings.hardware_rasterizer {
            theme::card_frame().stroke(Stroke::new(1.0, theme::tint(226, 116, 98, 90))).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(RichText::new(tr("Packs draw on the GPU through Vulkan").as_ref()).font(theme::semibold(13.5)).color(theme::TEXT));
                ui.add(egui::Label::new(RichText::new(tr("They need the Vulkan graphics API and the hardware rasterizer, which apply the next time the game starts.").as_ref()).font(theme::regular(12.5)).color(theme::TEXT_DIM)).wrap());
                ui.add_space(6.0);
                if theme::button(ui, "Use Vulkan and the GPU", Tone::Primary).clicked() {
                    settings.renderer = Renderer::Vulkan;
                    settings.hardware_rasterizer = true;
                }
            });
        }

        ui.add_space(6.0);
        let total: usize = self.found.iter().filter(|pack| pack.enabled).filter_map(|pack| self.survey(pack)).map(|survey| survey.pictures).sum();
        ui.horizontal(|ui| {
            let heading = if self.found.is_empty() {
                tr("Installed").into_owned()
            } else {
                tf("Installed  ·  {}", &[&self.found.len()])
            };
            ui.label(theme::caps_text(&heading, 11.0, theme::TEXT_FAINT));
            theme::buttons_right(ui, |ui| {
                if theme::button_sized(ui, "Folder", Tone::Quiet, 26.0).clicked() {
                    actions.push(Action::OpenTexturesFolder(program_id));
                }
                if ui.add_enabled_ui(self.copying.is_none(), |ui| theme::button_sized(ui, "Add a pack", Tone::Secondary, 26.0)).inner.clicked() {
                    actions.push(Action::AddTexturePack(program_id));
                }
            });
        });
        if let Some((done, all)) = self.copying {
            theme::card_frame().show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(RichText::new(tf("Copying the pack in  ·  {} of {} files", &[&packs::count(done), &packs::count(all)])).color(theme::TEXT));
                theme::progress_bar(ui, done as f32 / all.max(1) as f32, ui.available_width());
            });
        }

        if self.found.is_empty() {
            self.empty(ui, program_id, actions);
            return;
        }

        let count = self.found.len();
        let mut asked = None;
        for index in 0..count {
            if let Some(ask) = self.card(ui, index, count) {
                asked = Some((index, ask));
            }
        }
        if let Some((index, ask)) = asked {
            match ask {
                CardAsk::Select => self.selected = Some(self.found[index].path.clone()),
                CardAsk::Toggle => {
                    self.found[index].enabled = !self.found[index].enabled;
                    self.selected = Some(self.found[index].path.clone());
                    self.changed(settings, actions);
                }
                CardAsk::Up if index > 0 => {
                    self.found.swap(index, index - 1);
                    self.changed(settings, actions);
                }
                CardAsk::Down if index + 1 < count => {
                    self.found.swap(index, index + 1);
                    self.changed(settings, actions);
                }
                _ => {}
            }
        }
        ui.add_space(4.0);
        let summary = if self.in_game && settings.texture_packs {
            tf("{} textures from the packs on  ·  {} on the GPU now", &[&packs::count(total), &packs::count(self.live_pictures)])
        } else {
            tf("{} textures from the packs on", &[&packs::count(total)])
        };
        ui.label(RichText::new(summary).font(theme::regular(12.0)).color(theme::TEXT_DIM));
        ui.add(egui::Label::new(RichText::new(tr("A pack higher in the list wins when two replace the same texture.").as_ref()).font(theme::regular(12.0)).color(theme::TEXT_FAINT)).wrap());
    }

    /// a pack's card: its pictures, name and size, the arrows that move it
    /// and the switch that turns it on.
    fn card(&self, ui: &mut Ui, index: usize, count: usize) -> Option<CardAsk> {
        let pack = &self.found[index];
        let id = Id::new(("pack card", &pack.path));
        let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), CARD_HEIGHT), Sense::click());
        if theme::take_focus_request(ui.ctx()) {
            response.request_focus();
        }
        let selected = self.selected.as_ref() == Some(&pack.path);
        let focused = response.has_focus();
        let hot = response.hovered() || focused;
        let (fill, stroke) = if selected {
            (theme::tint(217, 165, 82, 22), Stroke::new(1.0, if focused { theme::OCHRE } else { theme::OCHRE_LINE }))
        } else if hot {
            (theme::RAISED_HOVER, Stroke::new(1.0, if focused { theme::OCHRE } else { theme::LINE_STRONG }))
        } else {
            (theme::RAISED, Stroke::new(1.0, theme::LINE))
        };
        let painter = ui.painter();
        painter.rect(rect, CornerRadius::same(10), fill, stroke, StrokeKind::Inside);

        let thumb = Rect::from_min_size(rect.min + vec2(10.0, 10.0), Vec2::splat(CARD_HEIGHT - 20.0));
        paint_mosaic(ui, thumb, self.thumbnails(pack), pack.enabled, 6);

        let switch = Rect::from_center_size(pos2(rect.right() - 32.0, rect.center().y), vec2(34.0, 18.0));
        let up = Rect::from_center_size(pos2(rect.right() - 76.0, rect.center().y - 11.0), vec2(26.0, 20.0));
        let down = Rect::from_center_size(pos2(rect.right() - 76.0, rect.center().y + 11.0), vec2(26.0, 20.0));
        let text_left = thumb.right() + 14.0;
        let text_width = (up.left() - 12.0 - text_left).max(40.0);

        let name_color = if pack.enabled { theme::TEXT } else { theme::TEXT_DIM };
        let name = truncated(painter, &self.name(pack), theme::semibold(14.5), name_color, text_width);
        painter.galley(pos2(text_left, rect.top() + 14.0), name, name_color);
        let (line, line_color) = match (self.survey(pack), self.inspected.get(&pack.path)) {
            (Some(survey), _) if survey.pictures == 0 => (tr("No pictures ALBW reads").into_owned(), theme::BAD),
            (Some(survey), _) => (tf("{} textures  ·  {}", &[&packs::count(survey.pictures), &packs::size(survey.bytes)]), theme::TEXT_DIM),
            _ => (tr("Reading the pack…").into_owned(), theme::TEXT_FAINT),
        };
        let galley = truncated(painter, &line, theme::regular(12.5), line_color, text_width);
        painter.galley(pos2(text_left, rect.top() + 35.0), galley, line_color);
        let credit = self.survey(pack).map(|survey| match (&survey.author, &survey.version) {
            (Some(author), Some(version)) => format!("{author}  ·  v{}", version.trim_start_matches(['v', 'V'])),
            (Some(author), None) => author.clone(),
            (None, Some(version)) => format!("v{}", version.trim_start_matches(['v', 'V'])),
            (None, None) => if pack.folder == ROOT_PACK { tr("Laid straight in the textures folder").into_owned() } else { tf("Folder {}", &[&pack.folder]) },
        });
        if let Some(credit) = credit {
            let galley = truncated(painter, &credit, theme::regular(11.5), theme::TEXT_FAINT, text_width);
            painter.galley(pos2(text_left, rect.top() + 53.0), galley, theme::TEXT_FAINT);
        }

        let mut ask = None;
        let arrow = |ui: &mut Ui, area: Rect, which: &str, enabled: bool, pointing_up: bool| -> bool {
            let response = ui.interact(area, id.with(which), if enabled { Sense::CLICK } else { Sense::hover() });
            let color = if !enabled {
                theme::tint(255, 238, 214, 30)
            } else if response.hovered() {
                theme::OCHRE_BRIGHT
            } else {
                theme::TEXT_DIM
            };
            if response.hovered() && enabled {
                ui.painter().rect_filled(area, CornerRadius::same(5), theme::RAISED_HOVER);
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            }
            let c = area.center();
            let (tip, base) = if pointing_up { (c.y - 3.5, c.y + 2.5) } else { (c.y + 3.5, c.y - 2.5) };
            let stroke = Stroke::new(1.5, color);
            ui.painter().line_segment([pos2(c.x - 5.0, base), pos2(c.x, tip)], stroke);
            ui.painter().line_segment([pos2(c.x, tip), pos2(c.x + 5.0, base)], stroke);
            response.clicked()
        };
        if arrow(ui, up, "up", index > 0, true) {
            ask = Some(CardAsk::Up);
        }
        if arrow(ui, down, "down", index + 1 < count, false) {
            ask = Some(CardAsk::Down);
        }
        let toggle = ui.interact(switch.expand(6.0), id.with("switch"), Sense::CLICK);
        let t = ui.ctx().animate_bool_with_time(id.with("on"), pack.enabled, 0.12);
        theme::paint_switch(ui.painter(), switch, t);
        if toggle.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        if toggle.clicked() {
            ask = Some(CardAsk::Toggle);
        }
        if focused {
            ui.memory_mut(|memory| memory.set_focus_lock_filter(response.id, egui::EventFilter { horizontal_arrows: true, ..Default::default() }));
            let (enter, left, right) = ui.input(|input| (input.key_pressed(Key::Enter) || input.key_pressed(Key::Space), input.key_pressed(Key::ArrowLeft), input.key_pressed(Key::ArrowRight)));
            if enter {
                return Some(CardAsk::Toggle);
            }
            if left {
                return Some(CardAsk::Up);
            }
            if right {
                return Some(CardAsk::Down);
            }
        }
        if response.gained_focus() && !selected {
            response.scroll_to_me(None);
            return Some(CardAsk::Select);
        }
        if ask.is_none() && response.clicked() && !focused {
            ask = Some(CardAsk::Select);
        }
        if response.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        ask
    }

    /// what shows while there is no pack.
    fn empty(&self, ui: &mut Ui, program_id: u64, actions: &mut Vec<Action>) {
        theme::card_frame().inner_margin(Margin::same(20)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.vertical_centered(|ui| {
                let (rect, _) = ui.allocate_exact_size(vec2(64.0, 64.0), Sense::hover());
                paint_mosaic(ui, rect, &[], true, 10);
                ui.add_space(8.0);
                ui.label(RichText::new(tr("No texture pack yet").as_ref()).font(theme::semibold(16.0)).color(theme::TEXT));
                ui.add_space(2.0);
                ui.add(
                    egui::Label::new(
                        RichText::new(tr("Give each pack a folder of its own in the textures folder, or add one from anywhere. Packs made for Azahar or Citra work as they are.").as_ref())
                            .font(theme::regular(12.5))
                            .color(theme::TEXT_DIM),
                    )
                    .wrap(),
                );
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    let width = 260.0f32.min(ui.available_width());
                    ui.add_space(((ui.available_width() - width) / 2.0).max(0.0));
                    if theme::button(ui, "Add a pack", Tone::Primary).clicked() {
                        actions.push(Action::AddTexturePack(program_id));
                    }
                    if theme::button(ui, "Open the folder", Tone::Secondary).clicked() {
                        actions.push(Action::OpenTexturesFolder(program_id));
                    }
                });
            });
        });
    }

    /// what the pack picked holds, beside the list.
    fn detail(&self, ui: &mut Ui, actions: &mut Vec<Action>) {
        let picked = self.selected.as_ref().and_then(|selected| self.found.iter().position(|pack| &pack.path == selected));
        let Some(index) = picked else {
            ui.label(RichText::new(tr("Texture packs").as_ref()).font(theme::semibold(16.0)).color(theme::TEXT));
            ui.add_space(4.0);
            for (title, body) in [
                ("Where packs go", "Each pack in its own folder inside the game's textures folder. Add a pack copies one there for you."),
                ("Which wins", "When two packs replace the same texture, the one higher in the list wins. The arrows move a pack, the switch turns it off."),
                ("While playing", "Changes apply to the running game at once. Pictures load in the background as the game first draws with them."),
            ] {
                ui.add_space(10.0);
                ui.label(RichText::new(tr(title).as_ref()).font(theme::semibold(13.5)).color(theme::OCHRE_BRIGHT));
                ui.add(egui::Label::new(RichText::new(tr(body).as_ref()).font(theme::regular(12.5)).color(theme::TEXT_DIM)).wrap());
            }
            return;
        };
        let pack = &self.found[index];
        let survey = self.survey(pack);
        let width = ui.available_width().min(520.0);
        let (rect, _) = ui.allocate_exact_size(vec2(width, (width * 0.56).min(260.0)), Sense::hover());
        paint_strip(ui, rect, self.thumbnails(pack), pack.enabled);
        ui.add_space(12.0);
        ui.add(egui::Label::new(RichText::new(self.name(pack)).font(theme::display(21.0)).color(theme::TEXT)).wrap());
        if let Some(survey) = survey {
            let mut credit = Vec::new();
            if let Some(author) = &survey.author {
                credit.push(tf("by {}", &[author]));
            }
            if let Some(version) = &survey.version {
                credit.push(tf("version {}", &[&version.trim_start_matches(['v', 'V'])]));
            }
            if !credit.is_empty() {
                ui.label(RichText::new(credit.join("  ·  ")).font(theme::regular(12.5)).color(theme::TEXT_DIM));
            }
            if let Some(description) = &survey.description {
                ui.add_space(4.0);
                ui.add(egui::Label::new(RichText::new(description).font(theme::regular(12.5)).color(theme::TEXT_DIM)).wrap());
            }
        }
        theme::section(ui, "Contents");
        match survey {
            Some(survey) => {
                theme::info_row(ui, "Textures", &packs::count(survey.pictures), theme::TEXT);
                theme::info_row(ui, "Size on disk", &packs::size(survey.bytes), theme::TEXT);
                let hashing = match survey.hashing {
                    Some(Hashing::Bytes) => "Texture bytes",
                    Some(Hashing::Rows) => "Citra's older way",
                    None => "None",
                };
                theme::info_row(ui, "Hashes", hashing, theme::TEXT_DIM);
                if survey.other_formats > 0 {
                    theme::info_row(ui, "Skipped", &tf("{} DDS or KTX pictures", &[&packs::count(survey.other_formats)]), theme::OCHRE);
                }
            }
            None => {
                theme::info_row(ui, "Textures", "Counting…", theme::TEXT_FAINT);
            }
        }
        theme::section(ui, "In use");
        theme::info_row(ui, "Priority", &tf("{} of {}", &[&(index + 1), &self.found.len()]), theme::TEXT);
        theme::info_row(ui, "Draws", if pack.enabled { "Yes" } else { "No, turned off" }, if pack.enabled { theme::GOOD } else { theme::TEXT_FAINT });
        if theme::action_row(ui, "Show in folder", Some(&pack.folder.replace(ROOT_PACK, "textures"))).response.clicked() {
            actions.push(Action::ShowFolder(pack.path.clone()));
        }
    }

    /// the game file mods page.
    pub fn game_files_page(&mut self, ui: &mut Ui, actions: &mut Vec<Action>) {
        egui::ScrollArea::vertical().id_salt("game files").auto_shrink([false, false]).show(ui, |ui| {
            egui::Frame::new().inner_margin(Margin { left: 20, right: 20, top: 14, bottom: 16 }).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 6.0;
                ui.set_max_width(640.0);
                let Some(&(program_id, _)) = self.game.as_ref() else {
                    ui.label(RichText::new(tr("Add a game to the library to give it mods.").as_ref()).color(theme::TEXT_DIM));
                    return;
                };
                let files = self.game_files.clone().unwrap_or_default();
                theme::section(ui, "In the mods folder");
                if !files.any() {
                    ui.label(RichText::new(tr("No game file mod is installed for this game.").as_ref()).font(theme::regular(12.5)).color(theme::TEXT_DIM));
                }
                let romfs = if files.romfs == 0 { "None".to_owned() } else { tf("{} files", &[&packs::count(files.romfs)]) };
                theme::info_row(ui, "RomFS files", &romfs, if files.romfs > 0 { theme::TEXT } else { theme::TEXT_FAINT });
                let code = if files.code.is_empty() { "None".to_owned() } else { files.code.join(", ") };
                theme::info_row(ui, "Code patches", &code, if files.code.is_empty() { theme::TEXT_FAINT } else { theme::TEXT });
                theme::info_row(ui, "Extended header", if files.exheader { "exheader.bin" } else { "None" }, if files.exheader { theme::TEXT } else { theme::TEXT_FAINT });
                ui.add_space(4.0);
                if theme::action_row(ui, "Open the mods folder", None).response.clicked() {
                    actions.push(Action::Mods(program_id));
                }
                if theme::action_row(ui, "Look again", None).response.clicked() {
                    self.game_files = None;
                    self.looked = None;
                }
                theme::section(ui, "How they work");
                for line in [
                    "Files in romfs replace or add to the game's own, as LayeredFS mods do on a console.",
                    "code.bin replaces the game's code, and code.ips or code.bps patch it. Recompile the game after changing them, as native code is built from the code the mods give.",
                    "Mods load when the game starts.",
                ] {
                    ui.add(egui::Label::new(RichText::new(tr(line).as_ref()).font(theme::regular(12.5)).color(theme::TEXT_DIM)).wrap());
                }
            });
        });
    }
}

/// text cut to width with an ellipsis.
fn truncated(painter: &Painter, text: &str, font: egui::FontId, color: Color32, width: f32) -> std::sync::Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::simple_singleline(text.to_owned(), font, color);
    job.wrap = egui::text::TextWrapping::truncate_at_width(width);
    painter.layout_job(job)
}

/// a pack's pictures in a square, four in a grid, one alone, or an empty
/// tile with the emblem's diamond while there are none.
fn paint_mosaic(ui: &Ui, rect: Rect, thumbnails: &[egui::TextureHandle], enabled: bool, radius: u8) {
    let tint = if enabled { Color32::WHITE } else { Color32::from_gray(96) };
    let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
    match thumbnails.len() {
        0 => {
            ui.painter().rect(rect, CornerRadius::same(radius), theme::tint(0, 0, 0, 90), Stroke::new(1.0, theme::LINE), StrokeKind::Inside);
            theme::icon_image(ui.painter(), rect.center(), rect.width() * 0.22, theme::TEXT_FAINT);
        }
        1..=3 => {
            egui::Image::new(&thumbnails[0]).corner_radius(CornerRadius::same(radius)).tint(tint).uv(uv).paint_at(ui, rect);
        }
        _ => {
            let gap = 2.0;
            let half = (rect.width() - gap) / 2.0;
            for (i, texture) in thumbnails.iter().take(4).enumerate() {
                let at = rect.min + vec2((i % 2) as f32 * (half + gap), (i / 2) as f32 * (half + gap));
                let corner = match i {
                    0 => CornerRadius { nw: radius, ..CornerRadius::ZERO },
                    1 => CornerRadius { ne: radius, ..CornerRadius::ZERO },
                    2 => CornerRadius { sw: radius, ..CornerRadius::ZERO },
                    _ => CornerRadius { se: radius, ..CornerRadius::ZERO },
                };
                egui::Image::new(texture).corner_radius(corner).tint(tint).paint_at(ui, Rect::from_min_size(at, Vec2::splat(half)));
            }
        }
    }
}

/// a pack's pictures in a row, the largest ones it has.
fn paint_strip(ui: &Ui, rect: Rect, thumbnails: &[egui::TextureHandle], enabled: bool) {
    if thumbnails.is_empty() {
        ui.painter().rect(rect, CornerRadius::same(10), theme::tint(0, 0, 0, 90), Stroke::new(1.0, theme::LINE), StrokeKind::Inside);
        theme::icon_image(ui.painter(), rect.center(), 14.0, theme::TEXT_FAINT);
        return;
    }
    let tint = if enabled { Color32::WHITE } else { Color32::from_gray(96) };
    let shown = thumbnails.len().min(4);
    let columns = if shown >= 4 { 2 } else { shown };
    let rows = if shown >= 4 { 2 } else { 1 };
    let gap = 4.0;
    let cell = vec2((rect.width() - gap * (columns as f32 - 1.0)) / columns as f32, (rect.height() - gap * (rows as f32 - 1.0)) / rows as f32);
    for (i, texture) in thumbnails.iter().take(columns * rows).enumerate() {
        let at = rect.min + vec2((i % columns) as f32 * (cell.x + gap), (i / columns) as f32 * (cell.y + gap));
        let aspect = cell.x / cell.y;
        let uv = if aspect >= 1.0 {
            let h = 1.0 / aspect;
            Rect::from_min_max(pos2(0.0, (1.0 - h) / 2.0), pos2(1.0, (1.0 + h) / 2.0))
        } else {
            Rect::from_min_max(pos2((1.0 - aspect) / 2.0, 0.0), pos2((1.0 + aspect) / 2.0, 1.0))
        };
        egui::Image::new(texture).corner_radius(CornerRadius::same(8)).uv(uv).tint(tint).paint_at(ui, Rect::from_min_size(at, cell));
    }
}
