use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::thread;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use zakuro_common::Screen;
use zakuro_core::services::hid::{InputState, PadState};
use zakuro_core::System;

use crate::albw_native::AlbwSnapshot;
use crate::settings::{LinkColour, NametagSize};

const MAX_LINE_BYTES: u64 = 64 * 1024;
const MAX_INPUT_FRAMES: u32 = 3600;
const MAX_SEQ_STEPS: usize = 64;
const MAX_SEQ_TOTAL_FRAMES: u32 = 7200;
const MAX_READ_MEM_BYTES: u32 = 1024;
const STUCK_FRAMES: u32 = 35;
const STUCK_EPSILON: f32 = 0.05;

pub type ReplyTx = mpsc::SyncSender<Value>;

pub struct Incoming {
    pub command: Command,
    pub reply: ReplyTx,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "cmd", rename_all = "snake_case")]
pub enum Command {
    Ping,
    State,
    Probe {
        #[serde(default)]
        include: Option<Vec<String>>,
    },
    ReadMem {
        addr: u32,
        len: u32,
    },
    Input {
        #[serde(default)]
        buttons: Vec<String>,
        #[serde(default)]
        circle: Option<[f32; 2]>,
        #[serde(default)]
        c_stick: Option<[f32; 2]>,
        #[serde(default)]
        touch: Option<[u16; 2]>,
        #[serde(default)]
        frames: Option<u32>,
        #[serde(default)]
        wait: Option<bool>,
    },
    InputSeq {
        steps: Vec<InputStep>,
        #[serde(default)]
        wait: Option<bool>,
    },
    ClearInput,
    WalkTo {
        x: f32,
        z: f32,
        #[serde(default)]
        tolerance: Option<f32>,
        #[serde(default)]
        max_frames: Option<u32>,
        #[serde(default)]
        buttons: Option<Vec<String>>,
    },
    WaitFrames {
        frames: u32,
    },
    WaitUntil {
        condition: WaitCondition,
        #[serde(default)]
        course: Option<u8>,
        #[serde(default)]
        stage: Option<u32>,
        #[serde(default)]
        min_peers: Option<usize>,
        #[serde(default)]
        timeout_frames: Option<u32>,
    },
    Play {
        rom: String,
    },
    Warp {
        course: u8,
        stage: u32,
        #[serde(default)]
        entrance: u16,
        #[serde(default)]
        pos: Option<[f32; 3]>,
        #[serde(default)]
        wait: Option<bool>,
        #[serde(default)]
        timeout_frames: Option<u32>,
    },
    SetHealth {
        quarters: u8,
    },
    SetItemSlot {
        slot: u8,
        level: u32,
    },
    SetRupees {
        rupees: u16,
    },
    Room {
        action: RoomAction,
        #[serde(default)]
        address: Option<String>,
        #[serde(default)]
        port: Option<u16>,
        #[serde(default)]
        name: Option<String>,
        #[serde(default)]
        password: Option<String>,
    },
    Adventure {
        action: AdventureAction,
        #[serde(default)]
        id: Option<String>,
        #[serde(default)]
        name: Option<String>,
        #[serde(default)]
        slot: Option<u8>,
    },
    LoadState {
        slot: u8,
    },
    SaveState {
        slot: u8,
    },
    LoadStateFile {
        path: String,
    },
    SetTextures { enabled: bool },
    SetColour {
        colour: String,
        #[serde(default)]
        solo_tunic: Option<bool>,
    },
    SetCoopOptions {
        #[serde(default)]
        show_nametags: Option<bool>,
        #[serde(default)]
        nametag_size: Option<String>,
        #[serde(default)]
        show_offscreen_pointers: Option<bool>,
        #[serde(default)]
        bomb_friendly_fire: Option<bool>,
    },
    SetMenu {
        #[serde(default)]
        pause: Option<bool>,
        #[serde(default)]
        settings: Option<bool>,
        #[serde(default)]
        settings_tab: Option<String>,
        #[serde(default)]
        multiplayer: Option<bool>,
        #[serde(default)]
        coop_debug: Option<bool>,
        #[serde(default)]
        close_all: Option<bool>,
    },
    SetDebug {
        #[serde(default)]
        trace_enemy: Option<bool>,
        #[serde(default)]
        trace_world: Option<bool>,
        #[serde(default)]
        trace_prog: Option<bool>,
        #[serde(default)]
        trace_anim: Option<bool>,
        #[serde(default)]
        trace_efx: Option<bool>,
        #[serde(default)]
        no_held: Option<bool>,
    },
    Screenshot {
        path: String,
        #[serde(default)]
        screen: Option<ScreenshotTarget>,
    },
    Quit,
}

#[derive(Debug, Clone, Deserialize)]
pub struct InputStep {
    #[serde(default)]
    pub buttons: Vec<String>,
    #[serde(default)]
    pub circle: Option<[f32; 2]>,
    #[serde(default)]
    pub c_stick: Option<[f32; 2]>,
    #[serde(default)]
    pub touch: Option<[u16; 2]>,
    #[serde(default = "default_one")]
    pub frames: u32,
}

fn default_one() -> u32 {
    1
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum WaitCondition {
    InGame,
    SceneReady,
    Idle,
    Room,
    RoomPeers,
    WarpDone,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RoomAction {
    OnlineHost,
    OnlineJoin,
    OnlineStatus,
    OnlineAccept,
    OnlineRefuse,
    Host,
    Join,
    Leave,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AdventureAction {
    List,
    Create,
    Import,
    Select,
    Rename,
    Duplicate,
    Delete,
    ContinueSolo,
    PlaySoloExport,
    ReturnToPersonal,
    Status,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ScreenshotTarget {
    Top,
    Bottom,
    #[default]
    Both,
}

#[derive(Debug, Clone, Copy)]
struct ActiveInput {
    state: InputState,
    remaining: u32,
}

struct ActiveWalk {
    target_x: f32,
    target_z: f32,
    tolerance: f32,
    max_frames: u32,
    buttons: PadState,
    elapsed: u32,
    start_room: Option<(u8, u32)>,
    anchor_pos: Option<[f32; 2]>,
    still_frames: u32,
    reply: Option<ReplyTx>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WalkOutcome {
    Arrived,
    Stuck,
    RoomChanged,
    NotInGame,
    TimedOut,
}

impl WalkOutcome {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Arrived => "arrived",
            Self::Stuck => "stuck",
            Self::RoomChanged => "room_changed",
            Self::NotInGame => "not_in_game",
            Self::TimedOut => "timed_out",
        }
    }
}

enum Deferred {
    WaitFrames {
        remaining: u32,
        reply: ReplyTx,
    },
    WaitUntil {
        condition: WaitCondition,
        course: Option<u8>,
        stage: Option<u32>,
        min_peers: usize,
        remaining: u32,
        elapsed: u32,
        reply: ReplyTx,
    },
    InputDone {
        reply: ReplyTx,
    },
    WarpDone {
        remaining: u32,
        elapsed: u32,
        reply: ReplyTx,
    },
}

pub struct PlaytestBridge {
    port: u16,
    port_file: Option<PathBuf>,
    shutdown: Arc<AtomicBool>,
    rx: mpsc::Receiver<Incoming>,
    input_steps: VecDeque<ActiveInput>,
    walk: Option<ActiveWalk>,
    deferred: Vec<Deferred>,
}

impl Drop for PlaytestBridge {
    fn drop(&mut self) {
        self.shutdown.store(true, Ordering::SeqCst);
        let _ = TcpStream::connect(("127.0.0.1", self.port));
        if let Some(path) = &self.port_file {
            let _ = std::fs::remove_file(path);
        }
    }
}

impl PlaytestBridge {
    pub fn start(port: u16, data_dir: Option<&Path>) -> Result<Self, String> {
        let listener = TcpListener::bind(("127.0.0.1", port)).map_err(|e| format!("bind 127.0.0.1:{port} failed: {e}"))?;
        let bound_port = listener.local_addr().map_err(|e| e.to_string())?.port();
        let port_file = data_dir.map(|d| d.join("playtest_port.txt"));
        if let Some(path) = &port_file {
            if let Some(parent) = path.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            let _ = std::fs::write(path, format!("{bound_port}\n"));
        }
        let shutdown = Arc::new(AtomicBool::new(false));
        let (tx, rx) = mpsc::channel::<Incoming>();
        let accept_stop = Arc::clone(&shutdown);
        let _ = thread::Builder::new().name("fresc-playtest".into()).spawn(move || {
            for stream in listener.incoming() {
                if accept_stop.load(Ordering::SeqCst) {
                    break;
                }
                let Ok(stream) = stream else { continue };
                let client_tx = tx.clone();
                let client_stop = Arc::clone(&accept_stop);
                let _ = thread::Builder::new().name("fresc-playtest-client".into()).spawn(move || {
                    serve_client(stream, client_tx, client_stop);
                });
            }
        });
        log::info!("playtest: listening on 127.0.0.1:{bound_port}");
        Ok(Self {
            port: bound_port,
            port_file,
            shutdown,
            rx,
            input_steps: VecDeque::new(),
            walk: None,
            deferred: Vec::new(),
        })
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    pub fn is_active(&self) -> bool {
        !self.input_steps.is_empty() || self.walk.is_some() || !self.deferred.is_empty()
    }

    pub fn try_recv(&self) -> Option<Incoming> {
        self.rx.try_recv().ok()
    }

    pub fn queue_input(&mut self, steps: Vec<InputStep>, wait_reply: Option<ReplyTx>) -> Result<(), String> {
        if steps.is_empty() {
            return Err("steps cannot be empty".to_owned());
        }
        if steps.len() > MAX_SEQ_STEPS {
            return Err(format!("too many steps (max {MAX_SEQ_STEPS})"));
        }
        let mut parsed = Vec::with_capacity(steps.len());
        let mut total = 0u32;
        for step in steps {
            let frames = step.frames.min(MAX_INPUT_FRAMES);
            if frames == 0 {
                continue;
            }
            total = total.saturating_add(frames);
            if total > MAX_SEQ_TOTAL_FRAMES {
                return Err(format!("total input frames exceeds {MAX_SEQ_TOTAL_FRAMES}"));
            }
            let state = build_input_state(&step.buttons, step.circle, step.c_stick, step.touch)?;
            parsed.push(ActiveInput { state, remaining: frames });
        }
        self.cancel_motion("superseded");
        if parsed.is_empty() {
            if let Some(reply) = wait_reply {
                let _ = reply.send(json!({ "ok": true, "frames": 0 }));
            }
            return Ok(());
        }
        self.input_steps.extend(parsed);
        if let Some(reply) = wait_reply {
            self.deferred.push(Deferred::InputDone { reply });
        }
        Ok(())
    }

    pub fn start_walk(
        &mut self,
        x: f32,
        z: f32,
        tolerance: Option<f32>,
        max_frames: Option<u32>,
        buttons: Option<Vec<String>>,
        reply: ReplyTx,
    ) -> Result<(), String> {
        if !x.is_finite() || !z.is_finite() {
            return Err("walk_to target must be finite".to_owned());
        }
        let tol = tolerance.unwrap_or(0.6);
        if !tol.is_finite() || tol <= 0.0 {
            return Err("tolerance must be positive".to_owned());
        }
        let pad = match buttons {
            Some(list) => parse_pad_buttons(&list)?,
            None => PadState::empty(),
        };
        self.cancel_motion("superseded");
        self.walk = Some(ActiveWalk {
            target_x: x,
            target_z: z,
            tolerance: tol.clamp(0.15, 10.0),
            max_frames: max_frames.unwrap_or(240).clamp(1, MAX_INPUT_FRAMES),
            buttons: pad,
            elapsed: 0,
            start_room: None,
            anchor_pos: None,
            still_frames: 0,
            reply: Some(reply),
        });
        Ok(())
    }

    pub fn clear_input(&mut self) {
        self.cancel_motion("cancelled");
    }

    fn cancel_motion(&mut self, reason: &str) {
        self.input_steps.clear();
        if let Some(mut walk) = self.walk.take() {
            if let Some(reply) = walk.reply.take() {
                let _ = reply.send(json!({ "ok": true, "outcome": reason, "frames": walk.elapsed }));
            }
        }
        let mut i = 0;
        while i < self.deferred.len() {
            if matches!(self.deferred[i], Deferred::InputDone { .. }) {
                if let Deferred::InputDone { reply } = self.deferred.remove(i) {
                    let _ = reply.send(json!({ "ok": true, "outcome": reason }));
                }
            } else {
                i += 1;
            }
        }
    }

    pub fn push_wait_frames(&mut self, frames: u32, reply: ReplyTx) -> Result<(), String> {
        if frames > MAX_INPUT_FRAMES {
            return Err(format!("frames exceeds max {MAX_INPUT_FRAMES}"));
        }
        self.deferred.push(Deferred::WaitFrames { remaining: frames, reply });
        Ok(())
    }

    pub fn push_wait_until(
        &mut self,
        condition: WaitCondition,
        course: Option<u8>,
        stage: Option<u32>,
        min_peers: usize,
        timeout_frames: u32,
        reply: ReplyTx,
    ) {
        self.deferred.push(Deferred::WaitUntil {
            condition,
            course,
            stage,
            min_peers,
            remaining: timeout_frames.clamp(1, MAX_INPUT_FRAMES),
            elapsed: 0,
            reply,
        });
    }

    pub fn push_warp_wait(&mut self, timeout_frames: u32, reply: ReplyTx) {
        self.deferred.push(Deferred::WarpDone {
            remaining: timeout_frames.clamp(1, MAX_INPUT_FRAMES),
            elapsed: 0,
            reply,
        });
    }

    pub fn next_input(&mut self, snap: Option<&AlbwSnapshot>) -> Option<InputState> {
        if let Some(walk) = &self.walk {
            if let Some(s) = snap.filter(|s| s.in_game && s.position_finite()) {
                let (cx, cy) = steer_towards(s.pos_x, s.pos_z, walk.target_x, walk.target_z);
                return Some(InputState {
                    buttons: walk.buttons,
                    circle_x: cx,
                    circle_y: cy,
                    ..InputState::default()
                });
            }
            return Some(InputState { buttons: walk.buttons, ..InputState::default() });
        }
        let front = self.input_steps.front_mut()?;
        let state = front.state;
        front.remaining = front.remaining.saturating_sub(1);
        if front.remaining == 0 {
            self.input_steps.pop_front();
        }
        Some(state)
    }

    pub fn after_frame(
        &mut self,
        snap: Option<&AlbwSnapshot>,
        peer_count: usize,
        warp_in_progress: bool,
        mut make_state: impl FnMut() -> Value,
    ) {
        if let Some(walk) = self.walk.as_mut() {
            walk.elapsed += 1;
            let outcome = match snap {
                Some(s) if s.in_game && s.position_finite() => {
                    let room = (s.course, s.stage);
                    let start = *walk.start_room.get_or_insert(room);
                    if room != start {
                        Some(WalkOutcome::RoomChanged)
                    } else {
                        let dist = (walk.target_x - s.pos_x).hypot(walk.target_z - s.pos_z);
                        if dist <= walk.tolerance {
                            Some(WalkOutcome::Arrived)
                        } else {
                            let cur = [s.pos_x, s.pos_z];
                            match walk.anchor_pos {
                                Some(prev) if (cur[0] - prev[0]).hypot(cur[1] - prev[1]) >= STUCK_EPSILON => {
                                    walk.anchor_pos = Some(cur);
                                    walk.still_frames = 0;
                                }
                                Some(_) => {
                                    walk.still_frames += 1;
                                }
                                None => {
                                    walk.anchor_pos = Some(cur);
                                }
                            }
                            if walk.still_frames >= STUCK_FRAMES {
                                Some(WalkOutcome::Stuck)
                            } else if walk.elapsed >= walk.max_frames {
                                Some(WalkOutcome::TimedOut)
                            } else {
                                None
                            }
                        }
                    }
                }
                _ => Some(WalkOutcome::NotInGame),
            };
            if let Some(outcome) = outcome {
                let mut done = self.walk.take().expect("active walk");
                if let Some(reply) = done.reply.take() {
                    let dist = snap.filter(|s| s.position_finite()).map(|s| (done.target_x - s.pos_x).hypot(done.target_z - s.pos_z));
                    let _ = reply.send(json!({
                        "ok": true,
                        "outcome": outcome.as_str(),
                        "frames": done.elapsed,
                        "dist": dist,
                        "state": make_state(),
                    }));
                }
            }
        }

        let input_finished = self.input_steps.is_empty();
        let mut i = 0;
        while i < self.deferred.len() {
            let resolve = match &mut self.deferred[i] {
                Deferred::WaitFrames { remaining, .. } => {
                    *remaining = remaining.saturating_sub(1);
                    (*remaining == 0).then(|| json!({ "ok": true, "state": make_state() }))
                }
                Deferred::InputDone { .. } => input_finished.then(|| json!({ "ok": true, "state": make_state() })),
                Deferred::WarpDone { remaining, elapsed, .. } => {
                    *elapsed += 1;
                    *remaining = remaining.saturating_sub(1);
                    let settled = !warp_in_progress && snap.is_some_and(|s| s.in_game && !s.scene_pending && !s.event_busy);
                    if settled {
                        Some(json!({ "ok": true, "outcome": "arrived", "frames": *elapsed, "state": make_state() }))
                    } else if *remaining == 0 {
                        Some(json!({ "ok": true, "outcome": "timed_out", "frames": *elapsed, "state": make_state() }))
                    } else {
                        None
                    }
                }
                Deferred::WaitUntil { condition, course, stage, min_peers, remaining, elapsed, .. } => {
                    *elapsed += 1;
                    *remaining = remaining.saturating_sub(1);
                    let met = match *condition {
                        WaitCondition::InGame => snap.is_some_and(|s| s.in_game),
                        WaitCondition::SceneReady => snap.is_some_and(|s| s.in_game && !s.scene_pending),
                        WaitCondition::Idle => snap.is_some_and(|s| s.idle()),
                        WaitCondition::Room => snap.is_some_and(|s| {
                            s.in_game
                                && !s.scene_pending
                                && course.is_none_or(|c| s.course == c)
                                && stage.is_none_or(|st| s.stage == st)
                        }),
                        WaitCondition::RoomPeers => peer_count >= *min_peers,
                        WaitCondition::WarpDone => !warp_in_progress && snap.is_some_and(|s| s.in_game && !s.scene_pending),
                    };
                    if met {
                        Some(json!({ "ok": true, "matched": true, "frames": *elapsed, "state": make_state() }))
                    } else if *remaining == 0 {
                        Some(json!({ "ok": true, "matched": false, "timed_out": true, "frames": *elapsed, "state": make_state() }))
                    } else {
                        None
                    }
                }
            };
            if let Some(payload) = resolve {
                let item = self.deferred.remove(i);
                let reply = match item {
                    Deferred::WaitFrames { reply, .. }
                    | Deferred::WaitUntil { reply, .. }
                    | Deferred::InputDone { reply }
                    | Deferred::WarpDone { reply, .. } => reply,
                };
                let _ = reply.send(payload);
            } else {
                i += 1;
            }
        }
    }

    pub fn poll_non_emulated(&mut self, peer_count: usize, mut make_state: impl FnMut() -> Value) {
        let mut i = 0;
        while i < self.deferred.len() {
            let resolve = match &mut self.deferred[i] {
                Deferred::WaitUntil { condition: WaitCondition::RoomPeers, min_peers, remaining, elapsed, .. } => {
                    *elapsed += 1;
                    *remaining = remaining.saturating_sub(1);
                    if peer_count >= *min_peers {
                        Some(json!({ "ok": true, "matched": true, "frames": *elapsed, "state": make_state() }))
                    } else if *remaining == 0 {
                        Some(json!({ "ok": true, "matched": false, "timed_out": true, "frames": *elapsed, "state": make_state() }))
                    } else {
                        None
                    }
                }
                _ => None,
            };
            if let Some(payload) = resolve {
                if let Deferred::WaitUntil { reply, .. } = self.deferred.remove(i) {
                    let _ = reply.send(payload);
                }
            } else {
                i += 1;
            }
        }
    }
}

fn serve_client(stream: TcpStream, tx: mpsc::Sender<Incoming>, shutdown: Arc<AtomicBool>) {
    let _ = stream.set_nodelay(true);
    let _ = stream.set_read_timeout(Some(Duration::from_secs(30)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(10)));
    let Ok(mut writer) = stream.try_clone() else { return };
    let mut reader = BufReader::new(stream);
    let mut buf = String::new();
    loop {
        if shutdown.load(Ordering::SeqCst) {
            break;
        }
        buf.clear();
        let n = match (&mut reader).take(MAX_LINE_BYTES).read_line(&mut buf) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => continue,
            Err(_) => break,
        };
        if n as u64 >= MAX_LINE_BYTES && !buf.ends_with('\n') {
            let _ = write_json_line(&mut writer, &err_json("request line exceeds 64 KiB"));
            break;
        }
        let line = buf.trim();
        if line.is_empty() {
            continue;
        }
        let response = match serde_json::from_str::<Command>(line) {
            Ok(command) => {
                let (reply_tx, reply_rx) = mpsc::sync_channel(1);
                if tx.send(Incoming { command, reply: reply_tx }).is_err() {
                    break;
                }
                match reply_rx.recv_timeout(Duration::from_secs(120)) {
                    Ok(value) => value,
                    Err(_) => err_json("playtest command timed out waiting for main loop"),
                }
            }
            Err(error) => err_json(format!("invalid command JSON: {error}")),
        };
        if write_json_line(&mut writer, &response).is_err() {
            break;
        }
    }
}

fn write_json_line(writer: &mut impl Write, value: &Value) -> std::io::Result<()> {
    serde_json::to_writer(&mut *writer, value).map_err(|e| std::io::Error::other(e.to_string()))?;
    writer.write_all(b"\n")?;
    writer.flush()
}

pub fn ok_json(mut fields: Map<String, Value>) -> Value {
    fields.insert("ok".to_owned(), Value::Bool(true));
    Value::Object(fields)
}

pub fn err_json(msg: impl Into<String>) -> Value {
    json!({ "ok": false, "error": msg.into() })
}

pub fn validate_read_mem_len(len: u32) -> Result<usize, String> {
    if len == 0 || len > MAX_READ_MEM_BYTES {
        return Err(format!("len must be between 1 and {MAX_READ_MEM_BYTES}"));
    }
    Ok(len as usize)
}

pub fn parse_pad_buttons(names: &[String]) -> Result<PadState, String> {
    let mut state = PadState::empty();
    for raw in names {
        let bit = match raw.trim().to_ascii_lowercase().as_str() {
            "a" => PadState::A,
            "b" => PadState::B,
            "x" => PadState::X,
            "y" => PadState::Y,
            "l" => PadState::L,
            "r" => PadState::R,
            "zl" => PadState::ZL,
            "zr" => PadState::ZR,
            "up" | "dpad_up" => PadState::UP,
            "down" | "dpad_down" => PadState::DOWN,
            "left" | "dpad_left" => PadState::LEFT,
            "right" | "dpad_right" => PadState::RIGHT,
            "start" => PadState::START,
            "select" => PadState::SELECT,
            other => return Err(format!("unknown button '{other}'")),
        };
        state |= bit;
    }
    Ok(state)
}

pub fn build_input_state(
    buttons: &[String],
    circle: Option<[f32; 2]>,
    c_stick: Option<[f32; 2]>,
    touch: Option<[u16; 2]>,
) -> Result<InputState, String> {
    let pad = parse_pad_buttons(buttons)?;
    let (circle_x, circle_y) = match circle {
        Some([x, y]) if x.is_finite() && y.is_finite() => (x.clamp(-1.0, 1.0), y.clamp(-1.0, 1.0)),
        Some(_) => return Err("circle values must be finite".to_owned()),
        None => (0.0, 0.0),
    };
    let (c_stick_x, c_stick_y) = match c_stick {
        Some([x, y]) if x.is_finite() && y.is_finite() => (x.clamp(-1.0, 1.0), y.clamp(-1.0, 1.0)),
        Some(_) => return Err("c_stick values must be finite".to_owned()),
        None => (0.0, 0.0),
    };
    let touch = touch.map(|[x, y]| (x.min(319), y.min(239)));
    Ok(InputState {
        buttons: pad,
        circle_x,
        circle_y,
        c_stick_x,
        c_stick_y,
        touch,
        tilt: [0.0, 0.0],
    })
}

/// ALBW world axes: +X is east (+circle_x), -Z is north (+circle_y).
pub fn steer_towards(pos_x: f32, pos_z: f32, target_x: f32, target_z: f32) -> (f32, f32) {
    let dx = target_x - pos_x;
    let dz = target_z - pos_z;
    let dist = dx.hypot(dz);
    if !dist.is_finite() || dist < 1e-4 {
        return (0.0, 0.0);
    }
    let speed = (dist / 1.2).clamp(0.45, 1.0);
    ((dx / dist) * speed, (-dz / dist) * speed)
}

pub fn parse_link_colour(name: &str) -> Option<LinkColour> {
    match name.trim().to_ascii_lowercase().as_str() {
        "green" => Some(LinkColour::Green),
        "blue" => Some(LinkColour::Blue),
        "red" => Some(LinkColour::Red),
        "purple" => Some(LinkColour::Purple),
        "gold" => Some(LinkColour::Gold),
        "orange" => Some(LinkColour::Orange),
        "pink" => Some(LinkColour::Pink),
        "teal" => Some(LinkColour::Teal),
        "black" | "shadow" => Some(LinkColour::Black),
        "white" => Some(LinkColour::White),
        "mail_red" | "red_mail" | "red mail" => Some(LinkColour::MailRed),
        other => serde_json::from_value(serde_json::Value::String(other.to_owned())).ok(),
    }
}

pub fn parse_nametag_size(name: &str) -> Option<NametagSize> {
    match name.trim().to_ascii_lowercase().as_str() {
        "compact" | "small" => Some(NametagSize::Compact),
        "medium" | "normal" => Some(NametagSize::Medium),
        "large" | "big" => Some(NametagSize::Large),
        _ => None,
    }
}

pub fn capture_screenshot_png(system: &mut System, target: ScreenshotTarget, path: &Path) -> Result<(u32, u32), String> {
    if path.as_os_str().is_empty() {
        return Err("screenshot path cannot be empty".to_owned());
    }
    let grab = |sys: &mut System, screen: Screen| {
        sys.upright_screen(screen, false).unwrap_or_else(|| sys.read_screen_scaled(screen))
    };
    let empty = (std::sync::Arc::new(Vec::new()), 0, 0);
    let top = if matches!(target, ScreenshotTarget::Bottom) { empty.clone() } else { grab(system, Screen::Top) };
    let bottom = if matches!(target, ScreenshotTarget::Top) { empty } else { grab(system, Screen::Bottom) };
    save_screens(&top, &bottom, target, path)
}

pub fn save_screens(top: &zakuro_core::Screen, bottom: &zakuro_core::Screen, target: ScreenshotTarget, path: &Path) -> Result<(u32, u32), String> {
    let (rgba, width, height) = match target {
        ScreenshotTarget::Top => (top.0.as_ref().clone(), top.1, top.2),
        ScreenshotTarget::Bottom => (bottom.0.as_ref().clone(), bottom.1, bottom.2),
        ScreenshotTarget::Both => compose_both_screens((&top.0, top.1, top.2), (&bottom.0, bottom.1, bottom.2))?,
    };
    save_rgba_png(&rgba, width, height, path)?;
    Ok((width, height))
}

pub fn compose_both_screens(top: (&[u8], u32, u32), bottom: (&[u8], u32, u32)) -> Result<(Vec<u8>, u32, u32), String> {
    let (top_px, tw, th) = top;
    let (bot_px, bw, bh) = bottom;
    if top_px.len() < (tw as usize) * (th as usize) * 4 || bot_px.len() < (bw as usize) * (bh as usize) * 4 {
        return Err("incomplete framebuffer pixels".to_owned());
    }
    let width = tw.max(bw).max(1);
    let height = th.saturating_add(bh).max(1);
    let mut out = vec![0u8; (width as usize) * (height as usize) * 4];
    for px in out.chunks_exact_mut(4) {
        px.copy_from_slice(&[12, 10, 9, 255]);
    }
    let blit = |dst: &mut [u8], src: &[u8], sw: u32, sh: u32, y_off: u32| {
        let x_off = (width - sw) / 2;
        for y in 0..sh {
            let s_start = (y as usize) * (sw as usize) * 4;
            let d_start = (((y + y_off) as usize) * (width as usize) + (x_off as usize)) * 4;
            dst[d_start..d_start + (sw as usize) * 4].copy_from_slice(&src[s_start..s_start + (sw as usize) * 4]);
        }
    };
    blit(&mut out, top_px, tw, th, 0);
    blit(&mut out, bot_px, bw, bh, th);
    Ok((out, width, height))
}

fn save_rgba_png(rgba: &[u8], width: u32, height: u32, path: &Path) -> Result<(), String> {
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent).map_err(|e| format!("create screenshot dir: {e}"))?;
    }
    let img = image::RgbaImage::from_raw(width, height, rgba.to_vec())
        .ok_or_else(|| format!("invalid image buffer {width}x{height} ({} bytes)", rgba.len()))?;
    img.save(path).map_err(|e| format!("save PNG {}: {e}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_snap(course: u8, stage: u32, x: f32, z: f32) -> AlbwSnapshot {
        AlbwSnapshot {
            in_game: true,
            course,
            stage,
            pos_x: x,
            pos_y: 0.0,
            pos_z: z,
            health: 12,
            max_health: 12,
            action_state: 0,
            ..AlbwSnapshot::default()
        }
    }

    #[test]
    fn pad_button_parsing_and_clamping() {
        let input = build_input_state(&["a".into(), "R".into(), "dpad_left".into()], Some([2.5, -2.0]), None, Some([400, 300])).unwrap();
        assert_eq!(input.buttons, PadState::A | PadState::R | PadState::LEFT);
        assert_eq!((input.circle_x, input.circle_y), (1.0, -1.0));
        assert_eq!(input.touch, Some((319, 239)));
        assert!(build_input_state(&["nonexistent".into()], None, None, None).is_err());
        assert!(build_input_state(&[], Some([f32::NAN, 0.0]), None, None).is_err());
    }

    #[test]
    fn walk_to_steers_east_north_and_detects_arrival_stuck_and_room_change() {
        let (cx, cy) = steer_towards(0.0, 0.0, 5.0, 0.0);
        assert!(cx > 0.99 && cy.abs() < 1e-4, "east should push +circle_x");
        let (cx, cy) = steer_towards(0.0, 0.0, 0.0, -5.0);
        assert!(cx.abs() < 1e-4 && cy > 0.99, "north (-Z) should push +circle_y");

        let mut bridge = PlaytestBridge::start(0, None).unwrap();
        let (tx, rx) = mpsc::sync_channel(1);
        bridge.start_walk(2.0, 0.0, Some(0.5), Some(30), None, tx).unwrap();
        let s0 = test_snap(0, 26, 0.0, 0.0);
        let inp = bridge.next_input(Some(&s0)).unwrap();
        assert!(inp.circle_x > 0.9);
        bridge.after_frame(Some(&s0), 0, false, || json!({}));
        assert!(rx.try_recv().is_err());
        let s1 = test_snap(0, 26, 1.8, 0.0);
        bridge.after_frame(Some(&s1), 0, false, || json!({}));
        let res = rx.recv().unwrap();
        assert_eq!(res["outcome"], "arrived");

        let (tx2, rx2) = mpsc::sync_channel(1);
        bridge.start_walk(10.0, 0.0, Some(0.5), Some(100), None, tx2).unwrap();
        let stuck_snap = test_snap(0, 26, 0.0, 0.0);
        for _ in 0..=STUCK_FRAMES {
            let _ = bridge.next_input(Some(&stuck_snap));
            bridge.after_frame(Some(&stuck_snap), 0, false, || json!({}));
        }
        assert_eq!(rx2.recv().unwrap()["outcome"], "stuck");

        let (tx3, rx3) = mpsc::sync_channel(1);
        bridge.start_walk(10.0, 0.0, Some(0.5), Some(100), None, tx3).unwrap();
        bridge.after_frame(Some(&test_snap(0, 26, 0.0, 0.0)), 0, false, || json!({}));
        bridge.after_frame(Some(&test_snap(2, 0, 0.0, 0.0)), 0, false, || json!({}));
        assert_eq!(rx3.recv().unwrap()["outcome"], "room_changed");
    }

    #[test]
    fn input_seq_runs_exact_frame_counts_and_clears() {
        let mut bridge = PlaytestBridge::start(0, None).unwrap();
        let (tx, rx) = mpsc::sync_channel(1);
        bridge
            .queue_input(
                vec![
                    InputStep { buttons: vec!["B".into()], circle: None, c_stick: None, touch: None, frames: 2 },
                    InputStep { buttons: vec!["A".into()], circle: Some([1.0, 0.0]), c_stick: None, touch: None, frames: 1 },
                ],
                Some(tx),
            )
            .unwrap();
        assert_eq!(bridge.next_input(None).unwrap().buttons, PadState::B);
        bridge.after_frame(None, 0, false, || json!({}));
        assert!(rx.try_recv().is_err());
        assert_eq!(bridge.next_input(None).unwrap().buttons, PadState::B);
        bridge.after_frame(None, 0, false, || json!({}));
        assert!(rx.try_recv().is_err());
        let last = bridge.next_input(None).unwrap();
        assert_eq!(last.buttons, PadState::A);
        assert_eq!(last.circle_x, 1.0);
        bridge.after_frame(None, 0, false, || json!({}));
        assert_eq!(rx.recv().unwrap()["ok"], true);
        assert!(bridge.next_input(None).is_none());
    }

    #[test]
    fn compose_both_screens_and_save_png_roundtrip() {
        let top = vec![255u8; 4 * 2 * 4];
        let bot = vec![128u8; 2 * 2 * 4];
        let (rgba, w, h) = compose_both_screens((&top, 4, 2), (&bot, 2, 2)).unwrap();
        assert_eq!((w, h), (4, 4));
        assert_eq!(&rgba[0..4], &[255, 255, 255, 255]);
        assert_eq!(&rgba[(2 * 4) * 4..(2 * 4) * 4 + 4], &[12, 10, 9, 255]);
        assert_eq!(&rgba[(2 * 4 + 1) * 4..(2 * 4 + 1) * 4 + 4], &[128, 128, 128, 128]);

        let tmp = std::env::temp_dir().join(format!("fresc_playtest_img_{}.png", std::process::id()));
        save_rgba_png(&rgba, w, h, &tmp).unwrap();
        let decoded = image::open(&tmp).unwrap().to_rgba8();
        assert_eq!(decoded.dimensions(), (4, 4));
        let _ = std::fs::remove_file(&tmp);
    }

    #[test]
    fn loopback_tcp_json_roundtrip_and_invalid_json_recovery() {
        let bridge = PlaytestBridge::start(0, None).unwrap();
        let port = bridge.port();
        let mut client = TcpStream::connect(("127.0.0.1", port)).unwrap();
        client.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        let mut reader = BufReader::new(client.try_clone().unwrap());

        client.write_all(b"not json\n").unwrap();
        let mut line = String::new();
        reader.read_line(&mut line).unwrap();
        let err: Value = serde_json::from_str(&line).unwrap();
        assert_eq!(err["ok"], false);

        client.write_all(b"{\"cmd\":\"ping\"}\n").unwrap();
        let incoming = bridge.rx.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(matches!(incoming.command, Command::Ping));
        incoming.reply.send(json!({ "ok": true, "port": port })).unwrap();

        line.clear();
        reader.read_line(&mut line).unwrap();
        let ok: Value = serde_json::from_str(&line).unwrap();
        assert_eq!(ok["ok"], true);
        assert_eq!(ok["port"], port);
    }
}
