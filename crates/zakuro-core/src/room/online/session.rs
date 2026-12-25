//! Internet rooms only carry ALBW co-op messages. A dedicated thread owns
//! the optional EOS worker, so game / menu frames never wait on the network.
use std::collections::{BTreeMap, VecDeque};
use std::io::{Read, Write};
use std::process::{Command, Stdio};
use std::sync::mpsc::{channel, sync_channel, Receiver, Sender, TryRecvError};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Mutex,
};
use std::time::{Duration, Instant};

use super::{Code, HostLobby, Ticket};
use crate::room::{Connection, Mac, Member, Shared, ToRoom, CLIENT_OUTBOX_CAP, COOP_KEPT, LARGEST};

const PROGRAM: u64 = 0x0004_0000_000E_C400;
use crate::room::COOP_PROTOCOL as PROTOCOL;
const HOST: u8 = 0;
const WAIT: Duration = Duration::from_secs(30);
const STALL: Duration = Duration::from_secs(15);
const BOOT: Duration = Duration::from_secs(65);
const MTU: usize = 1170;
const PART: usize = MTU - 4;
const READY: u8 = 1;
const DATA: u8 = 2;
const CLOSE: u8 = 3;
const STOP: u8 = 4;
const FAILED: u8 = 5;
const ATTACHED: u8 = 6;
const HELLO: u8 = 10;
const WELCOME: u8 = 11;
const ROSTER: u8 = 12;
const COOP: u8 = 13;
const PING: u8 = 14;
const PONG: u8 = 15;
const BYE: u8 = 16;
const REFUSED: u8 = 17;
const FULL: u8 = 18;
const INCOMPATIBLE: u8 = 19;

const LOST: &str = "The room closed, or the connection to it was lost.";
const UNAVAILABLE: &str = "Internet play is unavailable.";
const ERROR: &str = "Could not connect to Epic Online Services.";
const INVALID: &str = "Invalid room code.";
const NOT_FOUND: &str = "Room not found.";
const REFUSAL: &str = "Request declined.";
const NO_SPACE: &str = "Room full.";
const INCOMPATIBLE_MSG: &str = "Incompatible version — please update ALBW to join.";

#[derive(Clone, Default, PartialEq, Eq)]
pub struct View {
    pub hosting: bool,
    pub code: String,
    pub pending: Vec<(u8, String)>,
    pub ping: Vec<(Mac, u32)>,
    pub reconnecting: bool,
    pub waiting: bool,
}
pub enum Event {
    Connected(Connection),
    Status(View),
    Error(&'static str),
}
pub enum Control {
    Decide(u8, bool),
    Kick(Mac),
    Leave,
}
pub struct Session {
    control: Sender<Control>,
    events: Receiver<Event>,
}
impl Session {
    pub fn start(nickname: &str, join: Option<&str>) -> Result<Self, &'static str> {
        let path = std::env::current_exe()
            .map_err(|_| UNAVAILABLE)?
            .with_file_name("online")
            .join("ALBW-Online.exe");
        if !cfg!(windows)
            || !path.is_file()
            || !path.with_file_name("EOSSDK-Win64-Shipping.dll").is_file()
        {
            return Err(UNAVAILABLE);
        }
        let host = join.is_none();
        let code = match join {
            None => Code::generate().map_err(|_| ERROR)?,
            Some(input) => input.parse().map_err(|_| INVALID)?,
        };
        let nick = clean(nickname);
        let (control, rx) = channel();
        let (tx, events) = channel();
        std::thread::Builder::new()
            .name("ALBW online".into())
            .spawn(move || {
                let mut command = Command::new(&path);
                command
                    .current_dir(path.parent().unwrap())
                    .arg(if host { "--game-host" } else { "--game-join" })
                    .stdin(Stdio::piped())
                    .stdout(Stdio::piped())
                    .stderr(Stdio::null());
                #[cfg(windows)]
                {
                    use std::os::windows::process::CommandExt;
                    command.creation_flags(0x08000000);
                }
                if let Err(why) = run(command, host, code, nick, rx, &tx) {
                    let _ = tx.send(Event::Error(why));
                }
            })
            .map_err(|_| UNAVAILABLE)?;
        Ok(Self { control, events })
    }
    pub fn send(&self, action: Control) {
        let _ = self.control.send(action);
    }
    pub fn poll(&self) -> Option<Event> {
        match self.events.try_recv() {
            Ok(event) => Some(event),
            Err(TryRecvError::Disconnected) => Some(Event::Error(LOST)),
            Err(TryRecvError::Empty) => None,
        }
    }
}
impl Drop for Session {
    fn drop(&mut self) {
        self.send(Control::Leave);
    }
}

fn clean(s: &str) -> String {
    let name: String = s
        .trim()
        .chars()
        .filter(|c| {
            !c.is_control() && !matches!(*c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
        })
        .take(10)
        .collect();
    if name.is_empty() {
        "Player".into()
    } else {
        name
    }
}
fn mac(id: u8) -> Mac {
    [2, 0x41, 0x4c, 0, 0, id.wrapping_add(1)]
}
fn member(id: u8, name: String) -> Member {
    Member {
        nickname: name,
        mac: mac(id),
        game: String::new(),
    }
}

struct Pipe {
    op: u8,
    id: u8,
    data: Vec<u8>,
}
impl Pipe {
    fn read(input: &mut impl Read) -> Option<Self> {
        let mut h = [0; 4];
        input.read_exact(&mut h).ok()?;
        let n = u16::from_le_bytes([h[2], h[3]]) as usize;
        if n > MTU {
            return None;
        }
        let mut data = vec![0; n];
        input.read_exact(&mut data).ok()?;
        Some(Self {
            op: h[0],
            id: h[1],
            data,
        })
    }
    fn write(op: u8, id: u8, data: &[u8], out: &mut impl Write) -> Result<(), &'static str> {
        let n = data.len();
        if n > MTU {
            return Err(ERROR);
        }
        let mut buf = [0; MTU + 4];
        buf[..4].copy_from_slice(&[op, id, n as u8, (n >> 8) as u8]);
        buf[4..4 + n].copy_from_slice(data);
        out.write_all(&buf[..4 + n]).map_err(|_| LOST)
    }
}

// One bounded reassembly buffer per authenticated EOS endpoint. The SDK
// delivers a single reliable ordered channel, including across interruptions.
#[derive(Default)]
struct Frames {
    next: u16,
    incoming: u16,
    bytes: Vec<u8>,
}
impl Frames {
    fn send(&mut self, out: &mut impl Write, peer: u8, bytes: &[u8]) -> Result<(), &'static str> {
        if bytes.is_empty() || bytes.len() > LARGEST + 2 {
            return Err(ERROR);
        }
        let mut frame = [0; MTU];
        frame[..2].copy_from_slice(&self.next.to_le_bytes());
        for (i, chunk) in bytes.chunks(PART).enumerate() {
            frame[2] = i as u8;
            frame[3] = u8::from((i + 1) * PART >= bytes.len());
            frame[4..4 + chunk.len()].copy_from_slice(chunk);
            Pipe::write(DATA, peer, &frame[..4 + chunk.len()], out)?;
        }
        self.next = self.next.wrapping_add(1);
        Ok(())
    }
    fn take(&mut self, data: &[u8]) -> Result<Option<Vec<u8>>, ()> {
        if !(5..=MTU).contains(&data.len())
            || data[..2] != self.incoming.to_le_bytes()
            || data[2] as usize != self.bytes.len() / PART
            || data[3] > 1
            || (data[3] == 0 && data.len() != MTU)
            || self.bytes.len() + data.len() - 4 > LARGEST + 2
        {
            return Err(());
        }
        self.bytes.extend_from_slice(&data[4..]);
        if data[3] == 0 {
            return Ok(None);
        }
        self.incoming = self.incoming.wrapping_add(1);
        Ok(Some(std::mem::take(&mut self.bytes)))
    }
}

struct Peer {
    frames: Frames,
    name: String,
    ticket: Option<Ticket>,
    since: Instant,
    heard: Instant,
    ping: Option<u32>,
    sent: Option<u32>,
}
impl Peer {
    fn new(now: Instant) -> Self {
        Self {
            frames: Frames::default(),
            name: String::new(),
            ticket: None,
            since: now,
            heard: now,
            ping: None,
            sent: None,
        }
    }
}
fn encode_roster(members: &[Member]) -> Vec<u8> {
    let mut result = vec![ROSTER];
    for member in members {
        result.push(member.mac[5].wrapping_sub(1));
        result.push(member.nickname.len() as u8);
        result.extend_from_slice(member.nickname.as_bytes());
    }
    result
}
fn decode_roster(mut bytes: &[u8], me: u8) -> Option<Vec<Member>> {
    let mut list = Vec::<Member>::new();
    while !bytes.is_empty() {
        let [id, n, rest @ ..] = bytes else {
            return None;
        };
        if !(1..=40).contains(n) || list.len() >= 3 || list.iter().any(|m| m.mac == mac(*id)) {
            return None;
        }
        let (nick, next) = rest.split_at_checked(*n as usize)?;
        list.push(member(*id, clean(std::str::from_utf8(nick).ok()?)));
        bytes = next;
    }
    (list.first()?.mac == mac(HOST) && list.iter().any(|m| m.mac == mac(me))).then_some(list)
}

struct Room<'a, W> {
    out: W,
    events: &'a Sender<Event>,
    nick: String,
    code: Code,
    host: bool,
    lobby: HostLobby<u8>,
    peers: BTreeMap<u8, Peer>,
    ready: bool,
    me: Option<u8>,
    joined: Option<(Arc<Shared>, Receiver<ToRoom>)>,
    last_view: Option<View>,
    last_ping: Instant,
    start: Instant,
    closing: VecDeque<(u8, Instant)>,
}
impl<W: Write> Room<'_, W> {
    fn active(&self, id: u8) -> bool {
        if self.host {
            self.peers
                .get(&id)
                .and_then(|p| p.ticket)
                .is_some_and(|t| self.lobby.admitted(&id, t))
        } else {
            id == 1 && self.joined.is_some()
        }
    }
    fn send(&mut self, id: u8, bytes: &[u8]) -> Result<(), &'static str> {
        self.peers
            .get_mut(&id)
            .ok_or(LOST)?
            .frames
            .send(&mut self.out, id, bytes)
    }
    fn broadcast(&mut self, except: u8, bytes: &[u8]) -> Result<(), &'static str> {
        for (&id, p) in &mut self.peers {
            if id != except && (!self.host || p.ticket.is_some_and(|t| self.lobby.admitted(&id, t)))
            {
                p.frames.send(&mut self.out, id, bytes)?;
            }
        }
        Ok(())
    }
    fn members(&mut self, list: Vec<Member>) -> Result<(), &'static str> {
        if let Some((shared, _)) = &self.joined {
            *shared.members.lock().unwrap() = list;
        } else {
            let shared = Arc::new(Shared {
                mac: mac(self.me.ok_or(ERROR)?),
                host_mac: Some(mac(HOST)),
                room: "ALBW".to_owned(),
                open: AtomicBool::new(true),
                members: Mutex::new(list),
                inbox: Mutex::new(VecDeque::new()),
                coop: Mutex::new(VecDeque::new()),
                farewell: Mutex::new(None),
            });
            let (outbox, outgoing) = sync_channel(CLIENT_OUTBOX_CAP);
            self.joined = Some((shared.clone(), outgoing));
            let conn = Connection {
                stream: None,
                outbox,
                shared,
                lan: false,
            };
            self.events.send(Event::Connected(conn)).map_err(|_| LOST)?;
        }
        Ok(())
    }
    fn announce(&mut self) -> Result<(), &'static str> {
        let mut list = vec![member(HOST, self.nick.clone())];
        for (&id, p) in &self.peers {
            if self.active(id) {
                list.push(member(id, p.name.clone()));
            }
        }
        self.broadcast(HOST, &encode_roster(&list))?;
        self.members(list)
    }
    fn drop_peer(&mut self, id: u8, reason: u8) -> Result<(), &'static str> {
        if !self.host {
            return Err(match reason {
                REFUSED => REFUSAL,
                FULL => NO_SPACE,
                INCOMPATIBLE => INCOMPATIBLE_MSG,
                _ => LOST,
            });
        }
        let admitted = self.active(id);
        if reason != BYE && self.peers.contains_key(&id) {
            self.send(id, &[reason])?;
        }
        if let Some(p) = self.peers.remove(&id) {
            if let Some(t) = p.ticket {
                self.lobby.remove(t);
            }
            // Let the final message reach the relay before tearing down the socket.
            self.closing.push_back((id, Instant::now()));
        }
        if admitted {
            self.announce()?;
        }
        Ok(())
    }
    fn decide(&mut self, id: u8, accept: bool, now: Instant) -> Result<(), &'static str> {
        if !self.host || self.active(id) {
            return Ok(());
        }
        if let Some(t) = self.peers.get(&id).and_then(|p| p.ticket) {
            if accept && self.lobby.approve(t, now) {
                self.send(id, &[WELCOME, id])?;
                return self.announce();
            }
            return self.drop_peer(id, REFUSED);
        }
        Ok(())
    }
    fn receive(&mut self, packet: Pipe, now: Instant) -> Result<(), &'static str> {
        let id = packet.id;
        match packet.op {
            FAILED => return Err(if id == 1 { UNAVAILABLE } else { NOT_FOUND }),
            READY if !self.ready && packet.data == self.code.as_str().as_bytes() => {
                self.ready = true;
                if self.host {
                    self.me = Some(HOST);
                    return self.announce();
                }
                self.peers.insert(1, Peer::new(now));
                let mut hello = vec![HELLO];
                hello.extend_from_slice(&PROGRAM.to_le_bytes());
                hello.extend_from_slice(&PROTOCOL.to_le_bytes());
                hello.extend_from_slice(self.nick.as_bytes());
                return self.send(1, &hello);
            }
            ATTACHED if self.host && id != HOST => {
                self.peers.entry(id).or_insert_with(|| Peer::new(now));
                return Ok(());
            }
            CLOSE => return self.drop_peer(id, BYE),
            DATA => (),
            _ => return Err(ERROR),
        }
        let Some(peer) = self.peers.get_mut(&id) else {
            return Ok(());
        };
        let msg = match peer.frames.take(&packet.data) {
            Ok(Some(msg)) => msg,
            Ok(None) => return Ok(()),
            Err(()) => return self.drop_peer(id, REFUSED),
        };
        peer.heard = now;
        if msg == [BYE] || msg == [REFUSED] || msg == [FULL] || msg == [INCOMPATIBLE] {
            return self.drop_peer(id, if self.host { BYE } else { msg[0] });
        }
        if !self.active(id) {
            if self.host {
                if msg[0] != HELLO
                    || !(12..=51).contains(&msg.len())
                    || self.peers[&id].ticket.is_some()
                {
                    return self.drop_peer(id, REFUSED);
                }
                let Ok(nick) = std::str::from_utf8(&msg[11..]) else {
                    return self.drop_peer(id, REFUSED);
                };
                let program = u64::from_le_bytes(msg[1..9].try_into().unwrap());
                let protocol = u16::from_le_bytes(msg[9..11].try_into().unwrap());
                match self.lobby.request(id, self.code, program, protocol, now) {
                    Ok(t) => {
                        let p = self.peers.get_mut(&id).unwrap();
                        p.ticket = Some(t);
                        p.name = clean(nick);
                        p.since = now;
                        return Ok(());
                    }
                    Err(super::Rejection::Full) => return self.drop_peer(id, FULL),
                    Err(super::Rejection::Incompatible) => return self.drop_peer(id, INCOMPATIBLE),
                    Err(_) => return self.drop_peer(id, REFUSED),
                }
            }
            if msg[0] == WELCOME && msg.len() == 2 && msg[1] != HOST && self.me.is_none() {
                self.me = Some(msg[1]);
                return Ok(());
            }
            if msg[0] != ROSTER || self.me.is_none() {
                return Err(LOST);
            }
        }
        match msg[0] {
            ROSTER if !self.host => {
                let roster = decode_roster(&msg[1..], self.me.ok_or(LOST)?).ok_or(LOST)?;
                self.members(roster)
            }
            PING if msg.len() == 5 => {
                let mut pong = msg;
                pong[0] = PONG;
                self.send(id, &pong)
            }
            PONG if msg.len() == 5 => {
                let sent = u32::from_le_bytes(msg[1..].try_into().unwrap());
                let p = self.peers.get_mut(&id).unwrap();
                if p.sent == Some(sent) {
                    p.ping = Some(
                        (now.duration_since(self.start).as_millis() as u32).wrapping_sub(sent),
                    );
                    p.sent = None;
                }
                Ok(())
            }
            COOP if msg.len() > 2 => {
                // A guest cannot name another sender. Only the host forwards.
                let mut msg = msg;
                if self.host {
                    msg[1] = id;
                    self.broadcast(id, &msg)?;
                }
                let shared = &self.joined.as_ref().ok_or(LOST)?.0;
                let sender = mac(msg[1]);
                if sender == shared.mac
                    || !shared
                        .members
                        .lock()
                        .unwrap()
                        .iter()
                        .any(|m| m.mac == sender)
                {
                    return Ok(());
                }
                let mut queue = shared.coop.lock().unwrap();
                if queue.len() >= COOP_KEPT {
                    queue.pop_front();
                }
                queue.push_back((sender, msg[2..].to_vec()));
                Ok(())
            }
            _ => self.drop_peer(id, REFUSED),
        }
    }

    fn tick(&mut self, now: Instant) -> Result<(), &'static str> {
        if !self.ready && now.duration_since(self.start) > BOOT {
            return Err(ERROR);
        }
        while self
            .closing
            .front()
            .is_some_and(|(_, time)| now.duration_since(*time) > Duration::from_secs(1))
        {
            let (id, _) = self.closing.pop_front().unwrap();
            Pipe::write(CLOSE, id, &[], &mut self.out)?;
        }
        let ping = now.duration_since(self.last_ping) >= Duration::from_secs(1);
        let stamp = now.duration_since(self.start).as_millis() as u32;
        let mut view = View {
            hosting: self.host,
            waiting: self.ready && self.joined.is_none(),
            ..View::default()
        };
        if self.ready {
            view.code = self.code.to_string();
        }
        let mut expired = Vec::new();
        for (&id, p) in &mut self.peers {
            let active = if self.host {
                p.ticket.is_some_and(|t| self.lobby.admitted(&id, t))
            } else {
                self.joined.is_some()
            };
            if !active {
                if now.duration_since(p.since)
                    >= WAIT
                        + if self.host {
                            Duration::ZERO
                        } else {
                            Duration::from_secs(12)
                        }
                {
                    expired.push(id);
                } else if self.host && p.ticket.is_some() {
                    view.pending.push((id, p.name.clone()));
                }
                continue;
            }
            let silence = now.duration_since(p.heard);
            if silence > STALL {
                expired.push(id);
                continue;
            }
            if silence > Duration::from_secs(3) {
                view.reconnecting = true;
            }
            if let Some(ms) = p.ping {
                view.ping.push((mac(if self.host { id } else { HOST }), ms));
            }
            if ping {
                let mut msg = [PING; 5];
                msg[1..].copy_from_slice(&stamp.to_le_bytes());
                p.sent = Some(stamp);
                p.frames.send(&mut self.out, id, &msg)?;
            }
        }
        if ping {
            self.last_ping = now;
        }
        for id in expired {
            let reason = if self.active(id) { BYE } else { REFUSED };
            self.drop_peer(id, reason)?;
        }
        if self.last_view.as_ref() != Some(&view) {
            self.events
                .send(Event::Status(view.clone()))
                .map_err(|_| LOST)?;
            self.last_view = Some(view);
        }
        if let Some((shared, outgoing)) = &self.joined {
            if !shared.open.load(Ordering::Relaxed) {
                let _ = self.broadcast(HOST, &[BYE]);
                return Err(LOST);
            }
            let messages: Vec<_> = outgoing.try_iter().take(64).collect();
            for message in messages {
                if let ToRoom::Coop(body) = message {
                    if body.is_empty() || body.len() > LARGEST {
                        continue;
                    }
                    let mut msg = Vec::with_capacity(body.len() + 2);
                    msg.extend_from_slice(&[COOP, HOST]);
                    msg.extend_from_slice(&body);
                    self.broadcast(HOST, &msg)?;
                }
            }
        }
        Ok(())
    }
}

fn run(
    mut command: Command,
    host: bool,
    code: Code,
    nick: String,
    control: Receiver<Control>,
    events: &Sender<Event>,
) -> Result<(), &'static str> {
    let mut child = command.spawn().map_err(|_| UNAVAILABLE)?;
    let mut input = child.stdin.take().ok_or(ERROR)?;
    let mut output = child.stdout.take().ok_or(ERROR)?;
    let (tx, rx) = sync_channel(256);
    let start = Instant::now();
    let result = (|| {
        input
            .write_all(code.as_str().as_bytes())
            .map_err(|_| UNAVAILABLE)?;
        std::thread::Builder::new()
            .name("EOS reader".into())
            .spawn(move || {
                while let Some(packet) = Pipe::read(&mut output) {
                    // Blocking both directions can deadlock the worker on a burst.
                    // End the session on overflow rather than lose reliable packets.
                    if tx.try_send(packet).is_err() {
                        break;
                    }
                }
            })
            .map_err(|_| ERROR)?;
        let mut room = Room {
            out: &mut input,
            events,
            nick,
            code,
            host,
            lobby: HostLobby::new(
                HOST,
                PROGRAM,
                PROTOCOL,
                code,
                start + Duration::from_secs(86400),
            ),
            peers: BTreeMap::new(),
            ready: false,
            me: None,
            joined: None,
            last_view: None,
            start,
            last_ping: start,
            closing: VecDeque::new(),
        };
        loop {
            let now = Instant::now();
            match control.try_recv() {
                Ok(Control::Leave) | Err(TryRecvError::Disconnected) => {
                    let _ = room.broadcast(HOST, &[BYE]);
                    break Ok(());
                }
                Ok(Control::Decide(id, yes)) => room.decide(id, yes, now)?,
                Ok(Control::Kick(mac)) if host => {
                    room.drop_peer(mac[5].wrapping_sub(1), REFUSED)?
                }
                _ => (),
            }
            for _ in 0..128 {
                match rx.try_recv() {
                    Ok(packet) => room.receive(packet, now)?,
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => {
                        return Err(if room.ready { LOST } else { ERROR })
                    }
                }
            }
            room.tick(now)?;
            std::thread::sleep(Duration::from_millis(4));
        }
    })();
    let _ = Pipe::write(STOP, 0, &[], &mut input);
    drop(input);
    drop(rx);
    if let Err(why) = result {
        let _ = events.send(Event::Error(why));
    }
    let end = Instant::now() + Duration::from_secs(35);
    while matches!(child.try_wait(), Ok(None)) {
        if Instant::now() >= end {
            let _ = child.kill();
            let _ = child.wait();
            break;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn deliver(
        room: &mut Room<'_, Vec<u8>>,
        encoder: &mut Frames,
        id: u8,
        data: &[u8],
        now: Instant,
    ) {
        let mut bytes = vec![];
        encoder.send(&mut bytes, id, data).unwrap();
        let mut input = bytes.as_slice();
        while let Some(packet) = Pipe::read(&mut input) {
            room.receive(packet, now).unwrap();
        }
    }

    #[test]
    fn only_approved_peers_play_and_the_host_assigns_the_sender() {
        let start = Instant::now();
        let code: Code = "K7PM-4QTX".parse().unwrap();
        let (events, rx) = channel();
        let mut room = Room {
            out: vec![],
            events: &events,
            nick: "Host".into(),
            code,
            host: true,
            lobby: HostLobby::new(
                HOST,
                PROGRAM,
                PROTOCOL,
                code,
                start + Duration::from_secs(90),
            ),
            peers: BTreeMap::new(),
            ready: false,
            me: None,
            joined: None,
            last_view: None,
            last_ping: start,
            start,
            closing: VecDeque::new(),
        };
        room.receive(
            Pipe {
                op: READY,
                id: 0,
                data: code.as_str().as_bytes().to_vec(),
            },
            start,
        )
        .unwrap();
        let Event::Connected(conn) = rx.try_recv().unwrap() else {
            panic!("missing connection")
        };
        let mut hello = vec![HELLO];
        hello.extend_from_slice(&PROGRAM.to_le_bytes());
        hello.extend_from_slice(&PROTOCOL.to_le_bytes());
        hello.extend_from_slice(b"Guest");
        let mut guests: [Frames; 4] = Default::default();
        for (i, guest) in guests.iter_mut().enumerate() {
            let id = (i + 1) as u8;
            room.receive(
                Pipe {
                    op: ATTACHED,
                    id,
                    data: vec![],
                },
                start,
            )
            .unwrap();
            deliver(&mut room, guest, id, &hello, start);
            if id == 1 {
                deliver(&mut room, guest, id, &[COOP, 0, 99], start);
                assert!(conn.take_coop().is_empty());
                assert!(!room.peers.contains_key(&id));
            } else {
                room.decide(id, true, start).unwrap();
            }
        }
        assert!(conn.is_host());
        assert_eq!(conn.host_mac(), Some(mac(HOST)));
        assert_eq!(conn.members().len(), 3);
        assert!(room.active(2) && room.active(3) && !room.active(4));
        room.out.clear();
        deliver(&mut room, &mut guests[1], 2, &[COOP, 3, 42], start);
        assert_eq!(conn.take_coop(), vec![(mac(2), vec![42])]);
        let mut input = room.out.as_slice();
        let forwarded = Pipe::read(&mut input).unwrap();
        assert_eq!(forwarded.id, 3);
        assert_eq!(&forwarded.data[4..], &[COOP, 2, 42]);
        assert!(input.is_empty());

        let pause = start + Duration::from_secs(4);
        room.tick(pause).unwrap();
        assert!(room.last_view.as_ref().unwrap().reconnecting);
        for id in [2, 3] {
            deliver(
                &mut room,
                &mut guests[id - 1],
                id as u8,
                &[COOP, 0, 43],
                pause,
            );
        }
        room.tick(pause).unwrap();
        assert!(!room.last_view.as_ref().unwrap().reconnecting);
        room.tick(pause + STALL + Duration::from_millis(1)).unwrap();
        assert_eq!(conn.members().len(), 1);
    }

    #[test]
    fn internet_frames_survive_full_coop_messages() {
        let (mut encoder, mut decoder) = (Frames::default(), Frames::default());
        for len in [1, PART - 1, PART, PART + 1, 8192, LARGEST + 2] {
            let original: Vec<u8> = (0..len).map(|i| (i % 251) as u8).collect();
            let mut pipe = vec![];
            encoder.send(&mut pipe, 2, &original).unwrap();
            let mut bytes = pipe.as_slice();
            let mut complete = None;
            while let Some(msg) = Pipe::read(&mut bytes) {
                assert_eq!(msg.id, 2);
                assert!(complete.is_none());
                complete = decoder.take(&msg.data).unwrap();
            }
            assert_eq!(complete.unwrap(), original);
        }
        assert!(encoder.send(&mut vec![], 1, &vec![0; LARGEST + 3]).is_err());
    }
    #[test]
    fn invalid_fragments_and_rosters_are_rejected() {
        let mut f = Frames::default();
        for bad in [
            &[][..],
            &[0, 0, 1, 1, 0],
            &[1, 0, 0, 1, 0],
            &[0, 0, 0, 0, 0],
            &[0, 0, 0, 2, 0],
        ] {
            assert!(f.take(bad).is_err());
        }
        assert!(decode_roster(&[0, 1, b'A', 0, 1, b'B'], 0).is_none());
        assert!(decode_roster(&[0, 1, b'A', 1, 21, b'B'], 1).is_none());
        let list = vec![member(0, "Host".into()), member(2, "Benji".into())];
        assert_eq!(decode_roster(&encode_roster(&list)[1..], 2), Some(list));
    }

    #[test]
    fn incompatible_protocol_receives_explicit_refusal() {
        let start = Instant::now();
        let code: Code = "K7PM-4QTX".parse().unwrap();
        let (events, _rx) = channel();
        let mut host = Room {
            out: vec![],
            events: &events,
            nick: "Host".into(),
            code,
            host: true,
            lobby: HostLobby::new(HOST, PROGRAM, PROTOCOL, code, start + Duration::from_secs(90)),
            peers: BTreeMap::new(),
            ready: true,
            me: Some(HOST),
            joined: None,
            last_view: None,
            last_ping: start,
            start,
            closing: VecDeque::new(),
        };
        host.receive(Pipe { op: ATTACHED, id: 1, data: vec![] }, start).unwrap();
        let mut old_hello = vec![HELLO];
        old_hello.extend_from_slice(&PROGRAM.to_le_bytes());
        old_hello.extend_from_slice(&(PROTOCOL - 1).to_le_bytes());
        old_hello.extend_from_slice(b"Old");
        let mut enc = Frames::default();
        deliver(&mut host, &mut enc, 1, &old_hello, start);

        let (g_events, _g_rx) = channel();
        let mut guest = Room {
            out: vec![],
            events: &g_events,
            nick: "Old".into(),
            code,
            host: false,
            lobby: HostLobby::new(HOST, PROGRAM, PROTOCOL - 1, code, start + Duration::from_secs(90)),
            peers: BTreeMap::new(),
            ready: true,
            me: None,
            joined: None,
            last_view: None,
            last_ping: start,
            start,
            closing: VecDeque::new(),
        };
        guest.peers.insert(1, Peer::new(start));
        let mut input = host.out.as_slice();
        let mut err = None;
        while let Some(pkt) = Pipe::read(&mut input) {
            if let Err(why) = guest.receive(pkt, start) {
                err = Some(why);
                break;
            }
        }
        assert_eq!(err, Some(INCOMPATIBLE_MSG));
    }
}
