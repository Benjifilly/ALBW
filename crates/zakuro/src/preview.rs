//! One cached render per wardrobe or texture change, only while a menu is open.
//! The live game is restored before the application can process another event.
use crate::{albw_native::AlbwSnapshot, menus::SettingsTab, App, FrameOutcome, Screen, ALBW_EUR_PROGRAM_ID};

pub(crate) struct Picture {
    pub top: zakuro_core::Screen,
    pub bottom: zakuro_core::Screen,
    pub right: Option<zakuro_core::Screen>,
}

#[derive(Default)]
pub(crate) struct Preview {
    dirty: bool,
    trying_on: bool,
    pub picture: Option<Picture>,
    pub loading: Option<std::sync::Weak<zakuro_gpu::pack::Pack>>,
    pub next_poll: Option<std::time::Instant>,
}

impl Preview {
    pub fn outfit(&mut self, changed_colour: bool) {
        self.trying_on = changed_colour;
        self.dirty = true;
    }

    pub fn textures(&mut self) {
        self.dirty = true;
    }

    fn clear_poll(&mut self) {
        self.loading = None;
        self.next_poll = None;
    }

    fn request(&mut self, in_menu: bool, wardrobe: bool, equipped: bool) -> Option<bool> {
        if !in_menu {
            *self = Self::default();
            return None;
        }
        if self.trying_on && !wardrobe {
            self.trying_on = false;
            self.dirty |= !equipped;
        }
        std::mem::take(&mut self.dirty).then_some(equipped || self.trying_on)
    }
}

impl App {
    pub(crate) fn update_preview(&mut self) {
        if self.preview.next_poll.is_some_and(|t| std::time::Instant::now() >= t) {
            if self.preview.loading.as_ref().and_then(|p| p.upgrade()).is_some_and(|p| p.reading()) {
                self.preview.next_poll = Some(std::time::Instant::now() + std::time::Duration::from_millis(100));
            } else {
                self.preview.next_poll = None;
                self.preview.loading = None;
                self.preview.textures();
            }
        }
        let wardrobe = self.menus.settings_open && self.menus.settings_tab == SettingsTab::Link;
        let equipped = self.in_multiplayer() || self.settings.solo_tunic;
        let Some(wear) = self.preview.request(self.menus.over_game(), wardrobe, equipped) else { return };
        self.preview.picture = None;
        if self.program_id() != Some(ALBW_EUR_PROGRAM_ID) { return; }
        let Some(game) = self.game.as_mut() else { return };
        let system = &mut game.system;
        let snap = AlbwSnapshot::read(&mut system.memory);
        if !snap.in_game || snap.scene_pending || system.keyboard_request().is_some() { return; }

        let start = std::time::Instant::now();
        let checkpoint = match system.save_state() {
            Ok(bytes) => bytes,
            Err(e) => {
                log::warn!("Preview unavailable: {e}");
                return;
            }
        };
        let room = system.room.take();
        system.services.fs.preview = true;
        system.set_input(Default::default());
        let colour = wear.then_some(self.settings.link_colour);
        self.coop.preview_look(&mut system.memory, system.kernel.linear_base, &snap, colour);
        // Let the model update and the GPU's queued buffers reach the display.
        // Never call App::emulate here: it would record input and send game events.
        let complete = (0..5).all(|_| system.run_frame() == FrameOutcome::Completed);
        let picture = complete.then(|| {
            system.show_own();
            let grab = |system: &mut zakuro_core::System, screen| {
                system.upright_screen(screen, false).unwrap_or_else(|| system.read_screen_scaled(screen))
            };
            Picture {
                top: grab(system, Screen::Top),
                bottom: grab(system, Screen::Bottom),
                right: (self.active.stereo != crate::settings::Stereo3d::Off).then(|| system.read_right_eye_scaled()).flatten(),
            }
        });
        let restored = system.load_state(&checkpoint);
        system.services.fs.preview = false;
        system.room = room;
        if let Err(e) = restored {
            log::error!("Failed to restore preview: {e}");
            self.paused = true;
            self.coop.forget();
            self.preview.clear_poll();
            self.menus.message = Some("Preview could not be restored. The game has been paused.".into());
            return;
        }
        self.preview.picture = picture;
        if self.preview.loading.is_some() && self.preview.next_poll.is_none() {
            self.preview.next_poll = Some(std::time::Instant::now() + std::time::Duration::from_millis(100));
        }
        self.redraw_again = 2;
        self.next_frame = std::time::Instant::now();
        log::debug!("Paused preview took {:?}", start.elapsed());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn previews_are_one_shot_and_leave_no_solo_override() {
        let mut p = Preview::default();
        p.outfit(true);
        assert_eq!(p.request(true, true, false), Some(true));
        assert_eq!(p.request(true, true, false), None);
        p.textures();
        assert_eq!(p.request(true, true, false), Some(true));
        assert_eq!(p.request(true, false, false), Some(false));
        assert_eq!(p.request(true, false, false), None);
        p.outfit(true);
        assert_eq!(p.request(false, false, true), None);
        assert_eq!(p.request(true, true, true), None);
    }

    #[test]
    fn switching_solo_off_and_changing_packs_preserve_the_pause() {
        let mut p = Preview::default();
        p.outfit(false);
        assert_eq!(p.request(true, true, false), Some(false));
        p.textures();
        p.textures();
        assert_eq!(p.request(true, false, true), Some(true));
        assert_eq!(p.request(true, false, true), None);
    }

    #[test]
    fn clear_poll_stops_pending_preview_retries() {
        let mut p = Preview::default();
        p.next_poll = Some(std::time::Instant::now());
        p.clear_poll();
        assert!(p.loading.is_none());
        assert!(p.next_poll.is_none());
    }
}
