//! Native PS5 DualSense / DualSense Edge center touchpad reader via HID.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use gilrs::Button;

use crate::pro_controller::Report;
use crate::settings::TouchpadMode;

const SONY_VID: u16 = 0x054C;
const PID_DUALSENSE: u16 = 0x0CE6;
const PID_DUALSENSE_EDGE: u16 = 0x0DF2;
const PID_DUALSHOCK4_V1: u16 = 0x05C4;
const PID_DUALSHOCK4_V2: u16 = 0x09CC;

const DS_TOUCH_MAX_X: f32 = 1919.0;
const DS_TOUCH_MAX_Y: f32 = 1079.0;
const DS4_TOUCH_MAX_Y: f32 = 942.0;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TouchReport {
    pub active: bool,
    pub clicked: bool,
    pub x: u16,
    pub y: u16,
    pub max_x: u16,
    pub max_y: u16,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TouchStatus {
    pub connected: bool,
    pub report: TouchReport,
}

impl TouchReport {
    /// where a finger rests on the pad, 0 to 1 across and down, none without
    /// one.
    pub fn aim(self) -> Option<(f32, f32)> {
        self.active.then(|| ((self.x as f32 / self.max_x.max(1) as f32).clamp(0.0, 1.0), (self.y as f32 / self.max_y.max(1) as f32).clamp(0.0, 1.0)))
    }

    /// Maps a touchpad sample to 3DS bottom-screen coordinates (`0..320`, `0..240`).
    pub fn map_to_3ds(self, mode: TouchpadMode) -> Option<(u16, u16)> {
        let engage = match mode {
            TouchpadMode::Off => false,
            TouchpadMode::ClickToTouch => self.active && self.clicked,
            TouchpadMode::DirectTouch => self.active,
        };
        if !engage {
            return None;
        }
        let max_x = (self.max_x.max(1)) as f32;
        let max_y = (self.max_y.max(1)) as f32;
        let nx = (self.x as f32 / max_x).clamp(0.0, 1.0);
        let ny = (self.y as f32 / max_y).clamp(0.0, 1.0);
        let sx = (nx * 319.0).round() as u16;
        let sy = (ny * 239.0).round() as u16;
        Some((sx.min(319), sy.min(239)))
    }
}

/// Parses a DualSense or DualSense Edge HID input packet (`0x01` USB or `0x31` Bluetooth).
pub fn parse_dualsense_report(buf: &[u8]) -> Option<TouchReport> {
    let (click_byte, touch_off) = match buf.first().copied() {
        Some(0x01) if buf.len() >= 37 => (buf[10], 33),
        Some(0x31) if buf.len() >= 38 => (buf[11], 34),
        _ => return None,
    };
    let clicked = (click_byte & 0x02) != 0;
    let active = (buf[touch_off] & 0x80) == 0;
    let x = (buf[touch_off + 1] as u16) | (((buf[touch_off + 2] & 0x0F) as u16) << 8);
    let y = (((buf[touch_off + 2] & 0xF0) >> 4) as u16) | ((buf[touch_off + 3] as u16) << 4);
    Some(TouchReport {
        active,
        clicked,
        x: x.min(DS_TOUCH_MAX_X as u16),
        y: y.min(DS_TOUCH_MAX_Y as u16),
        max_x: DS_TOUCH_MAX_X as u16,
        max_y: DS_TOUCH_MAX_Y as u16,
    })
}

/// Parses the PlayStation / Home button state from a DualSense HID input packet.
pub fn parse_dualsense_home_button(buf: &[u8]) -> Option<bool> {
    match buf.first().copied() {
        Some(0x01) if buf.len() >= 37 => Some((buf[10] & 0x01) != 0),
        Some(0x31) if buf.len() >= 38 => Some((buf[11] & 0x01) != 0),
        _ => None,
    }
}

/// Parses a DualShock 4 HID input packet (`0x01` USB or `0x11` Bluetooth).
pub fn parse_dualshock4_report(buf: &[u8]) -> Option<TouchReport> {
    let (click_byte, touch_off) = match buf.first().copied() {
        Some(0x01) if buf.len() >= 39 => (buf[7], 35),
        Some(0x11) if buf.len() >= 41 => (buf[9], 37),
        _ => return None,
    };
    let clicked = (click_byte & 0x02) != 0;
    let active = (buf[touch_off] & 0x80) == 0;
    let x = (buf[touch_off + 1] as u16) | (((buf[touch_off + 2] & 0x0F) as u16) << 8);
    let y = (((buf[touch_off + 2] & 0xF0) >> 4) as u16) | ((buf[touch_off + 3] as u16) << 4);
    Some(TouchReport {
        active,
        clicked,
        x: x.min(DS_TOUCH_MAX_X as u16),
        y: y.min(DS4_TOUCH_MAX_Y as u16),
        max_x: DS_TOUCH_MAX_X as u16,
        max_y: DS4_TOUCH_MAX_Y as u16,
    })
}

/// Parses the PlayStation / Home button state from a DualShock 4 HID input packet.
pub fn parse_dualshock4_home_button(buf: &[u8]) -> Option<bool> {
    match buf.first().copied() {
        Some(0x01) if buf.len() >= 39 => Some((buf[7] & 0x01) != 0),
        Some(0x11) if buf.len() >= 41 => Some((buf[9] & 0x01) != 0),
        _ => None,
    }
}

/// a stick byte, 0 to 255 with 128 at rest, as -1 to 1.
fn stick(value: u8) -> f32 {
    ((value as f32 - 128.0) / 127.0).clamp(-1.0, 1.0)
}

/// the buttons and sticks of a full Bluetooth report, a DualSense's `0x31` or
/// a DualShock 4's `0x11`. Reading the touchpad moves a Bluetooth controller
/// to these, which Windows' own reading of it, and so gilrs, does not know: it
/// would see no button at all. USB reports stay gilrs's. The PS button goes
/// through `take_home_pressed`.
pub fn parse_bluetooth_pad(buf: &[u8]) -> Option<Report> {
    let at = match buf.first().copied() {
        Some(0x31) if buf.len() >= 12 => [2, 9, 10],
        Some(0x11) if buf.len() >= 10 => [3, 7, 8],
        _ => return None,
    };
    let sticks = &buf[at[0]..at[0] + 4];
    let (face, shoulders) = (buf[at[1]], buf[at[2]]);
    let mut buttons = Vec::new();
    let hat = face & 0x0F;
    let dpad = [
        (Button::DPadUp, matches!(hat, 7 | 0 | 1)),
        (Button::DPadRight, matches!(hat, 1..=3)),
        (Button::DPadDown, matches!(hat, 3..=5)),
        (Button::DPadLeft, matches!(hat, 5..=7)),
    ];
    let face_buttons = [(0x10, Button::West), (0x20, Button::South), (0x40, Button::East), (0x80, Button::North)];
    let shoulder_buttons = [
        (0x01, Button::LeftTrigger),
        (0x02, Button::RightTrigger),
        (0x04, Button::LeftTrigger2),
        (0x08, Button::RightTrigger2),
        (0x10, Button::Select),
        (0x20, Button::Start),
        (0x40, Button::LeftThumb),
        (0x80, Button::RightThumb),
    ];
    buttons.extend(dpad.into_iter().filter(|&(_, held)| held).map(|(button, _)| button));
    buttons.extend(face_buttons.into_iter().filter(|&(bit, _)| face & bit != 0).map(|(_, button)| button));
    buttons.extend(shoulder_buttons.into_iter().filter(|&(bit, _)| shoulders & bit != 0).map(|(_, button)| button));
    Some(Report { buttons, left: [stick(sticks[0]), -stick(sticks[1])], right: [stick(sticks[2]), -stick(sticks[3])] })
}

/// whether gilrs's controller is a DualSense or DualShock 4, whose reading
/// is left out while its Bluetooth reports are read here.
pub fn is_sony(vendor: Option<u16>, name: &str) -> bool {
    vendor == Some(SONY_VID) || ["PS5", "PS4", "DualSense", "DualShock", "Wireless Controller"].iter().any(|known| name.contains(known))
}

/// how long a Bluetooth report stands for the controller, after which gilrs
/// has it again.
const PAD_FRESH: Duration = Duration::from_millis(500);

pub struct DualSenseTouch {
    state: Arc<Mutex<TouchReport>>,
    connected: Arc<AtomicBool>,
    home_pressed: Arc<AtomicBool>,
    pad: Arc<Mutex<Option<(Report, Instant)>>>,
}

impl DualSenseTouch {
    pub fn start() -> Self {
        let state = Arc::new(Mutex::new(TouchReport::default()));
        let connected = Arc::new(AtomicBool::new(false));
        let home_pressed = Arc::new(AtomicBool::new(false));
        let pad = Arc::new(Mutex::new(None));
        let shared = Arc::clone(&state);
        let shared_connected = Arc::clone(&connected);
        let shared_home = Arc::clone(&home_pressed);
        let shared_pad = Arc::clone(&pad);
        let _ = std::thread::Builder::new()
            .name("dualsense-touch".into())
            .spawn(move || poll_loop(shared, shared_connected, shared_home, shared_pad));
        Self { state, connected, home_pressed, pad }
    }

    /// the buttons and sticks of a Bluetooth controller in full reports.
    pub fn pad(&self) -> Option<Report> {
        let guard = self.pad.lock().ok()?;
        guard.as_ref().filter(|(_, at)| at.elapsed() < PAD_FRESH).map(|(report, _)| report.clone())
    }

    pub fn touch(&self, mode: TouchpadMode) -> Option<(u16, u16)> {
        if mode == TouchpadMode::Off {
            return None;
        }
        let report = *self.state.lock().ok()?;
        report.map_to_3ds(mode)
    }

    pub fn status(&self) -> TouchStatus {
        let connected = self.connected.load(Ordering::Relaxed);
        let report = self.state.lock().map(|guard| *guard).unwrap_or_default();
        TouchStatus { connected, report }
    }

    /// Consumes a pending PlayStation / Home button rising edge from HID input.
    pub fn take_home_pressed(&self) -> bool {
        self.home_pressed.swap(false, Ordering::AcqRel)
    }
}

#[derive(Clone, Copy)]
enum Kind {
    DualSense,
    DualShock4,
}

fn classify(vid: u16, pid: u16) -> Option<Kind> {
    if vid != SONY_VID {
        return None;
    }
    match pid {
        PID_DUALSENSE | PID_DUALSENSE_EDGE => Some(Kind::DualSense),
        PID_DUALSHOCK4_V1 | PID_DUALSHOCK4_V2 => Some(Kind::DualShock4),
        _ => None,
    }
}

fn open_first(api: &mut hidapi::HidApi) -> Option<(hidapi::HidDevice, Kind)> {
    let _ = api.refresh_devices();
    for info in api.device_list() {
        if let Some(kind) = classify(info.vendor_id(), info.product_id()) {
            if let Ok(device) = info.open_device(api) {
                let _ = device.set_blocking_mode(false);
                if matches!(kind, Kind::DualSense) {
                    // Reading calibration report 0x05 switches Bluetooth DualSense into full 0x31 mode with touchpad data.
                    let mut feature = [0u8; 41];
                    feature[0] = 0x05;
                    let _ = device.get_feature_report(&mut feature);
                }
                log::info!(
                    "DualSense/DS4 touchpad connected (VID {:04X} PID {:04X})",
                    info.vendor_id(),
                    info.product_id()
                );
                return Some((device, kind));
            }
        }
    }
    None
}

fn poll_loop(shared: Arc<Mutex<TouchReport>>, connected: Arc<AtomicBool>, home_pressed: Arc<AtomicBool>, pad: Arc<Mutex<Option<(Report, Instant)>>>) {
    let Ok(mut api) = hidapi::HidApi::new() else {
        connected.store(false, Ordering::Relaxed);
        return;
    };
    let mut active: Option<(hidapi::HidDevice, Kind)> = None;
    let mut last_scan = Instant::now() - Duration::from_secs(5);
    let mut prev_home = false;
    let mut buf = [0u8; 96];

    loop {
        if active.is_none() {
            connected.store(false, Ordering::Relaxed);
            prev_home = false;
            if last_scan.elapsed() >= Duration::from_secs(2) {
                last_scan = Instant::now();
                active = open_first(&mut api);
                connected.store(active.is_some(), Ordering::Relaxed);
            }
            std::thread::sleep(Duration::from_millis(50));
            continue;
        }

        let (device, kind) = active.as_ref().unwrap();
        let mut latest: Option<TouchReport> = None;
        let mut latest_pad: Option<Option<Report>> = None;
        let mut disconnected = false;
        loop {
            match device.read(&mut buf) {
                Ok(n) if n > 0 => {
                    let slice = &buf[..n];
                    let (parsed, home) = match kind {
                        Kind::DualSense => (parse_dualsense_report(slice), parse_dualsense_home_button(slice)),
                        Kind::DualShock4 => (parse_dualshock4_report(slice), parse_dualshock4_home_button(slice)),
                    };
                    if parsed.is_some() {
                        latest = parsed;
                        latest_pad = Some(parse_bluetooth_pad(slice));
                    }
                    if let Some(down) = home {
                        if down && !prev_home {
                            home_pressed.store(true, Ordering::Release);
                        }
                        prev_home = down;
                    }
                }
                Ok(_) => break,
                Err(_) => {
                    disconnected = true;
                    break;
                }
            }
        }
        if let Some(report) = latest {
            if let Ok(mut guard) = shared.lock() {
                *guard = report;
            }
        }
        if let Some(report) = latest_pad {
            if let Ok(mut guard) = pad.lock() {
                if let (None, Some(first)) = (guard.as_ref(), report.as_ref()) {
                    log::info!("controller buttons read from its Bluetooth reports, which Windows does not read once the touchpad is on: {first:?}");
                }
                *guard = report.map(|report| (report, Instant::now()));
            }
        }
        if disconnected {
            connected.store(false, Ordering::Relaxed);
            prev_home = false;
            if let Ok(mut guard) = shared.lock() {
                *guard = TouchReport::default();
            }
            if let Ok(mut guard) = pad.lock() {
                *guard = None;
            }
            active = None;
        }
        std::thread::sleep(Duration::from_millis(4));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_dualsense_usb_touch_and_maps_to_3ds() {
        let mut pkt = [0u8; 64];
        pkt[0] = 0x01;
        pkt[10] = 0x02; // touchpad click
        pkt[33] = 0x01; // finger 0 down, tracking id 1
        // X = 960 (0x3C0), Y = 540 (0x21C)
        // byte 34 = 0xC0; byte 35 = (0xC << 4) | 0x3 = 0xC3; byte 36 = 0x21
        pkt[34] = 0xC0;
        pkt[35] = 0xC3;
        pkt[36] = 0x21;

        let report = parse_dualsense_report(&pkt).unwrap();
        assert!(report.active);
        assert!(report.clicked);
        assert_eq!((report.x, report.y), (960, 540));

        let (sx, sy) = report.map_to_3ds(TouchpadMode::ClickToTouch).unwrap();
        assert!((158..=161).contains(&sx));
        assert!((118..=121).contains(&sy));
        assert!(report.map_to_3ds(TouchpadMode::Off).is_none());

        pkt[10] = 0x00; // finger on pad, not clicked
        let unclicked = parse_dualsense_report(&pkt).unwrap();
        assert!(unclicked.map_to_3ds(TouchpadMode::ClickToTouch).is_none());
        assert!(unclicked.map_to_3ds(TouchpadMode::DirectTouch).is_some());
    }

    #[test]
    fn parses_dualsense_bluetooth_report() {
        let mut pkt = [0u8; 78];
        pkt[0] = 0x31;
        pkt[11] = 0x02;
        pkt[34] = 0x02; // finger 0 down
        pkt[35] = 0x7F; // X = 1919 = 0x77F
        pkt[36] = 0x77; // X hi = 7, Y lo = 7 (1079 = 0x437)
        pkt[37] = 0x43;

        let report = parse_dualsense_report(&pkt).unwrap();
        assert!(report.active && report.clicked);
        assert_eq!((report.x, report.y), (1919, 1079));
        assert_eq!(report.map_to_3ds(TouchpadMode::ClickToTouch), Some((319, 239)));
    }

    #[test]
    fn a_bluetooth_controller_in_full_reports_still_has_its_buttons_and_sticks() {
        // DualSense 0x31: sticks from byte 2, face and d-pad at 9, the rest at 10
        let mut ds = [0u8; 78];
        ds[0] = 0x31;
        ds[2..6].copy_from_slice(&[128, 0, 255, 128]);
        ds[9] = 0x20 | 0x06; // Cross, d-pad left
        ds[10] = 0x01 | 0x20; // L1, Options
        let report = parse_bluetooth_pad(&ds).unwrap();
        assert_eq!(report.buttons, vec![Button::DPadLeft, Button::South, Button::LeftTrigger, Button::Start]);
        assert_eq!(report.left, [0.0, 1.0], "pushed up is up");
        assert_eq!(report.right, [1.0, 0.0]);

        ds[9] = 0x08 | 0x40 | 0x80; // nothing on the d-pad, Circle, Triangle
        ds[10] = 0x02 | 0x04 | 0x08 | 0x10 | 0x40 | 0x80;
        let report = parse_bluetooth_pad(&ds).unwrap();
        assert_eq!(report.buttons, vec![
            Button::East,
            Button::North,
            Button::RightTrigger,
            Button::LeftTrigger2,
            Button::RightTrigger2,
            Button::Select,
            Button::LeftThumb,
            Button::RightThumb,
        ]);
        ds[9] = 0x01; // up and right
        ds[10] = 0;
        assert_eq!(parse_bluetooth_pad(&ds).unwrap().buttons, vec![Button::DPadUp, Button::DPadRight]);

        // DualShock 4 0x11: sticks from byte 3, buttons at 7 and 8
        let mut ds4 = [0u8; 78];
        ds4[0] = 0x11;
        ds4[3..7].copy_from_slice(&[0, 128, 128, 255]);
        ds4[7] = 0x10 | 0x04; // Square, d-pad down
        ds4[8] = 0x02;
        let report = parse_bluetooth_pad(&ds4).unwrap();
        assert_eq!(report.buttons, vec![Button::DPadDown, Button::West, Button::RightTrigger]);
        assert_eq!(report.left, [-1.0, 0.0]);
        assert_eq!(report.right, [0.0, -1.0]);

        // USB reports are gilrs's, they reach Windows as they are
        let mut usb = [0u8; 64];
        usb[0] = 0x01;
        assert!(parse_bluetooth_pad(&usb).is_none());
        assert!(parse_bluetooth_pad(&[0x31, 0, 0]).is_none());
    }

    #[test]
    fn a_resting_finger_aims_without_touching() {
        let resting = TouchReport { active: true, clicked: false, x: 480, y: 810, max_x: 1919, max_y: 1079 };
        let (u, v) = resting.aim().unwrap();
        assert!((u - 0.25).abs() < 0.01 && (v - 0.75).abs() < 0.01);
        assert!(resting.map_to_3ds(TouchpadMode::ClickToTouch).is_none(), "it aims, it does not touch");
        assert!(TouchReport { active: false, ..resting }.aim().is_none());
    }

    #[test]
    fn gilrs_knows_the_sony_controllers_by_vendor_or_name() {
        assert!(is_sony(Some(SONY_VID), "Controller"));
        assert!(is_sony(None, "PS5 Controller"));
        assert!(is_sony(None, "Wireless Controller"));
        assert!(!is_sony(Some(0x057E), "Pro Controller"));
        assert!(!is_sony(None, "Xbox Controller"));
    }

    #[test]
    fn touch_status_tracks_connection_and_report() {
        let touch = DualSenseTouch {
            state: Arc::new(Mutex::new(TouchReport {
                active: true,
                clicked: false,
                x: 640,
                y: 360,
                max_x: 1919,
                max_y: 1079,
            })),
            connected: Arc::new(AtomicBool::new(true)),
            home_pressed: Arc::new(AtomicBool::new(true)),
            pad: Arc::new(Mutex::new(None)),
        };
        let status = touch.status();
        assert!(status.connected);
        assert!(status.report.active);
        assert!(!status.report.clicked);
        assert_eq!((status.report.x, status.report.y), (640, 360));
        assert!(touch.take_home_pressed());
        assert!(!touch.take_home_pressed());

        touch.connected.store(false, Ordering::Relaxed);
        assert!(!touch.status().connected);
    }

    #[test]
    fn parses_dualsense_and_ds4_home_button() {
        let mut usb = [0u8; 64];
        usb[0] = 0x01;
        assert_eq!(parse_dualsense_home_button(&usb), Some(false));
        usb[10] = 0x01;
        assert_eq!(parse_dualsense_home_button(&usb), Some(true));

        let mut bt = [0u8; 78];
        bt[0] = 0x31;
        bt[11] = 0x01;
        assert_eq!(parse_dualsense_home_button(&bt), Some(true));

        let mut ds4 = [0u8; 64];
        ds4[0] = 0x01;
        ds4[7] = 0x01;
        assert_eq!(parse_dualshock4_home_button(&ds4), Some(true));
    }
}
