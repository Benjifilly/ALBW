//! game controllers, any the system knows, read through gilrs, and the
//! Switch's Pro Controller on macOS read from its reports, see
//! pro_controller.

use std::time::{Duration, Instant};

use gilrs::{Axis, Button, EventType, Gamepad, Gilrs};
use zakuro_core::services::hid::{InputState, PadState};

use crate::dualsense::{is_sony, DualSenseTouch};
use crate::pro_controller::{is_pro_controller, Controllers, Report};
use crate::settings::{PadButtons, TouchpadMode};

/// how far a stick has to lean before it counts, some rest a little off
/// center.
const DEADZONE: f32 = 0.15;
const MODE_DEBOUNCE: Duration = Duration::from_millis(120);

pub struct Gamepads {
    /// none when the system could not be asked for controllers.
    gilrs: Option<Gilrs>,
    buttons: PadButtons,
    /// Pro Controllers read from their own reports, on macOS.
    pro: Controllers,
    /// the buttons they held at the last poll, to tell the ones pressed
    /// since.
    pro_held: Vec<Button>,
    dualsense: DualSenseTouch,
    touchpad_mode: TouchpadMode,
    last_mode_at: Option<Instant>,
    /// which way the left stick leans, up, down, left and right, for the menus.
    stick_held: [bool; 4],
}

/// the controllers read from their own reports: Pro Controllers on macOS,
/// a Bluetooth DualSense or DualShock 4 once moved to its full reports.
struct Reports {
    all: Vec<Report>,
    pro: bool,
    sony: bool,
}

/// whether gilrs's reading of a controller is left out, one that is read from
/// its reports.
fn left_out(pad: &Gamepad, reports: &Reports) -> bool {
    (reports.pro && is_pro_controller(pad.vendor_id(), pad.product_id(), pad.name())) || (reports.sony && is_sony(pad.vendor_id(), pad.name()))
}

impl Gamepads {
    pub fn new(buttons: PadButtons) -> Gamepads {
        let gilrs = Gilrs::new()
            .inspect_err(|error| log::warn!("controllers are not available, {error}"))
            .ok();
        Gamepads {
            gilrs,
            buttons,
            pro: Controllers::new(),
            pro_held: Vec::new(),
            dualsense: DualSenseTouch::start(),
            touchpad_mode: TouchpadMode::default(),
            last_mode_at: None,
            stick_held: [false; 4],
        }
    }

    pub fn set_buttons(&mut self, buttons: PadButtons) {
        self.buttons = buttons;
    }

    pub fn set_touchpad_mode(&mut self, mode: TouchpadMode) {
        self.touchpad_mode = mode;
    }

    pub fn touch_status(&self) -> crate::dualsense::TouchStatus {
        self.dualsense.status()
    }

    fn reports(&self) -> Reports {
        let mut all = self.pro.reports();
        let pro = !all.is_empty();
        let sony = self.dualsense.pad().map(|report| all.push(report)).is_some();
        Reports { all, pro, sony }
    }

    /// the directions the left stick was pushed to since the last call, as
    /// d-pad buttons, to move around the menus with it.
    pub fn stick_directions(&mut self) -> Vec<Button> {
        let reports = self.reports();
        let mut leans: Vec<[f32; 2]> = reports.all.iter().map(|report| report.left).collect();
        if let Some(gilrs) = &self.gilrs {
            leans.extend(gilrs.gamepads().filter(|(_, pad)| !left_out(pad, &reports)).map(|(_, pad)| [pad.value(Axis::LeftStickX), pad.value(Axis::LeftStickY)]));
        }
        let (mut x, mut y) = (0.0f32, 0.0f32);
        for [px, py] in leans {
            if px.abs() > x.abs() {
                x = px;
            }
            if py.abs() > y.abs() {
                y = py;
            }
        }
        let pushed = [y > 0.6, y < -0.6, x < -0.6, x > 0.6];
        let let_go = [y < 0.3, y > -0.3, x > -0.3, x < 0.3];
        let buttons = [Button::DPadUp, Button::DPadDown, Button::DPadLeft, Button::DPadRight];
        let mut directions = Vec::new();
        for i in 0..4 {
            if pushed[i] && !self.stick_held[i] {
                self.stick_held[i] = true;
                directions.push(buttons[i]);
            } else if let_go[i] {
                self.stick_held[i] = false;
            }
        }
        directions
    }

    /// takes in what the controllers did since the last call, and returns the
    /// buttons pressed meanwhile.
    pub fn poll(&mut self) -> Vec<Button> {
        let mut pressed = Vec::new();
        let now = Instant::now();
        let reports = self.reports();
        if let Some(gilrs) = &mut self.gilrs {
            while let Some(event) = gilrs.next_event() {
                match event.event {
                    EventType::ButtonPressed(button, _) if !left_out(&gilrs.gamepad(event.id), &reports) => {
                        if button != Button::Mode || debounce_mode_press(&mut self.last_mode_at, now) {
                            pressed.push(button);
                        }
                    }
                    EventType::Connected => {
                        log::info!("controller connected, {}", gilrs.gamepad(event.id).name());
                    }
                    EventType::Disconnected => log::info!("controller disconnected"),
                    _ => {}
                }
            }
        }
        let held: Vec<Button> = reports.all.iter().flat_map(|report| report.buttons.iter().copied()).collect();
        for button in held.iter().copied().filter(|button| !self.pro_held.contains(button)) {
            if button != Button::Mode || debounce_mode_press(&mut self.last_mode_at, now) {
                pressed.push(button);
            }
        }
        self.pro_held = held;
        if self.dualsense.take_home_pressed() && debounce_mode_press(&mut self.last_mode_at, now) {
            pressed.push(Button::Mode);
        }
        pressed
    }

    /// whether a controller holds button down.
    pub fn holding(&self, button: Button) -> bool {
        let reports = self.reports();
        reports.all.iter().any(|report| report.buttons.contains(&button))
            || self.gilrs.as_ref().is_some_and(|gilrs| {
                gilrs.gamepads().any(|(_, pad)| !left_out(&pad, &reports) && pad.is_pressed(button))
            })
    }

    /// what the controllers hold down, over what the keyboard does.
    pub fn apply(&self, mut state: InputState) -> InputState {
        let reports = self.reports();
        for report in &reports.all {
            for (button, bound) in self.buttons.map() {
                if report.buttons.contains(&bound) {
                    state.buttons.set(button, true);
                }
            }
            sticks(&mut state, report.left, report.right);
        }
        if let Some(gilrs) = &self.gilrs {
            for (_, pad) in gilrs.gamepads() {
                if left_out(&pad, &reports) {
                    continue;
                }
                for (button, bound) in self.buttons.map() {
                    if pad.is_pressed(bound) {
                        state.buttons.set(button, true);
                    }
                }
                // the d-pad of some controllers is a pair of axes
                let dpad = [
                    (PadState::RIGHT, pad.value(Axis::DPadX) > 0.5),
                    (PadState::LEFT, pad.value(Axis::DPadX) < -0.5),
                    (PadState::UP, pad.value(Axis::DPadY) > 0.5),
                    (PadState::DOWN, pad.value(Axis::DPadY) < -0.5),
                ];
                for (button, held) in dpad {
                    if held {
                        state.buttons.set(button, true);
                    }
                }
                let left = [pad.value(Axis::LeftStickX), pad.value(Axis::LeftStickY)];
                let right = [pad.value(Axis::RightStickX), pad.value(Axis::RightStickY)];
                sticks(&mut state, left, right);
            }
        }
        if state.touch.is_none() {
            state.touch = self.dualsense.touch(self.touchpad_mode);
        }
        state
    }
}

/// the left stick is the circle pad and the right one the C-stick, up
/// positive as the console has it, each once it leans past the deadzone.
fn sticks(state: &mut InputState, [x, y]: [f32; 2], [cx, cy]: [f32; 2]) {
    if x.hypot(y) > DEADZONE {
        state.circle_x = x.clamp(-1.0, 1.0);
        state.circle_y = y.clamp(-1.0, 1.0);
    }
    if cx.hypot(cy) > DEADZONE {
        state.c_stick_x = cx.clamp(-1.0, 1.0);
        state.c_stick_y = cy.clamp(-1.0, 1.0);
    }
}

/// a controller button as a person would call it.
pub fn button_name(button: Button) -> &'static str {
    match button {
        Button::South => "Cross / A",
        Button::East => "Circle / B",
        Button::North => "Triangle / Y",
        Button::West => "Square / X",
        Button::LeftTrigger => "L1 / LB",
        Button::RightTrigger => "R1 / RB",
        Button::LeftTrigger2 => "L2 / LT",
        Button::RightTrigger2 => "R2 / RT",
        Button::Select => "Create / Back",
        Button::Start => "Options / Start",
        Button::Mode => "PS / Home",
        Button::LeftThumb => "L3",
        Button::RightThumb => "R3",
        Button::DPadUp => "D-pad up",
        Button::DPadDown => "D-pad down",
        Button::DPadLeft => "D-pad left",
        Button::DPadRight => "D-pad right",
        Button::C => "C",
        Button::Z => "Z",
        Button::Unknown => "unknown",
    }
}

fn debounce_mode_press(last_mode_at: &mut Option<Instant>, now: Instant) -> bool {
    if last_mode_at.is_some_and(|last| now.duration_since(last) < MODE_DEBOUNCE) {
        return false;
    }
    *last_mode_at = Some(now);
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    /// with no controller, or no way to ask for one, the keyboard's input
    /// goes through as it was.
    #[test]
    fn no_controller_leaves_the_keyboard_alone() {
        let gamepads = Gamepads::new(PadButtons::default());
        if gamepads.gilrs.as_ref().is_some_and(|gilrs| gilrs.gamepads().next().is_some()) {
            return;
        }
        let state = InputState { buttons: PadState::A, circle_x: 1.0, circle_y: 0.0, touch: Some((1, 2)), ..InputState::default() };
        let applied = gamepads.apply(state);
        assert_eq!(applied.buttons, PadState::A);
        assert_eq!((applied.circle_x, applied.circle_y, applied.touch), (1.0, 0.0, Some((1, 2))));
    }

    #[test]
    fn mode_button_debounces_duplicate_backends() {
        let mut last = None;
        let t0 = Instant::now();
        assert!(debounce_mode_press(&mut last, t0));
        assert!(!debounce_mode_press(&mut last, t0 + Duration::from_millis(20)));
        assert!(debounce_mode_press(&mut last, t0 + MODE_DEBOUNCE));
    }
}
