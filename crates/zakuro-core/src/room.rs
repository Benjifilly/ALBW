//! rooms, where consoles on different computers meet for local wireless
//! play. a room is a server each member keeps a TCP connection to. it gives
//! every member a MAC address and passes what one sends on to the member it
//! is for, or to all the others. what goes through is the members' own, the
//! room never looks inside.

pub mod online;

use std::collections::VecDeque;
use std::io::{Read, Write};
use std::net::{IpAddr, Ipv4Addr, Shutdown, SocketAddr, TcpListener, TcpStream, ToSocketAddrs, UdpSocket};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{sync_channel, SyncSender, TrySendError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

pub type Mac = [u8; 6];
/// every member of the room.
pub const BROADCAST: Mac = [0xFF; 6];
/// the port a room listens on unless it is told another.
pub const DEFAULT_PORT: u16 = 24873;
/// LAN v5 requires co-op v20 (shared adventure saves).
const VERSION: u32 = 5;
pub const COOP_PROTOCOL: u16 = 20;
const LAN_HOST: Mac = [2, 0x5A, 0x4B, 0, 0, 1];
/// the players' messages kept for the program to take, the oldest dropped.
const COOP_KEPT: usize = 256;
/// the largest message, a beacon or a packet with room to spare.
pub const LARGEST: usize = 64 * 1024;
/// how long joining waits for the room to answer.
const PATIENCE: Duration = Duration::from_secs(5);
const READ_TIMEOUT: Duration = Duration::from_secs(1);
const WRITE_TIMEOUT: Duration = Duration::from_secs(3);
const SERVER_OUTBOX_CAP: usize = 128;
const CLIENT_OUTBOX_CAP: usize = 512;
const KEEPALIVE_TIME_MS: u32 = 10_000;
const KEEPALIVE_INTERVAL_MS: u32 = 3_000;
#[cfg(target_os = "linux")]
const KEEPALIVE_PROBES: u32 = 3;

const MAX_NICKNAME_CHARS: usize = 32;
const MAX_GAME_NAME_CHARS: usize = 64;

fn sanitize_text(raw: &str, max_chars: usize) -> String {
    raw.trim()
        .chars()
        .filter(|c| !c.is_control() && !matches!(*c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}'))
        .take(max_chars)
        .collect::<String>()
        .trim()
        .to_owned()
}

/// what a room answers a program looking for rooms on its network, on the
/// UDP port of the same number as its own.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Beacon {
    pub name: String,
    pub port: u16,
    pub members: usize,
    pub most: usize,
    pub password: bool,
}

/// a room found on this computer or its network.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    /// where to join it, host:port.
    pub address: String,
    pub beacon: Beacon,
}

/// what a program looking for rooms sends, and the version it speaks.
const PROBE: &[u8; 8] = b"FRESC?\0\0";

/// the rooms answering on this computer and its network, on these ports,
/// within wait. this computer's own are found by asking it straight, the
/// network's by a broadcast.
pub fn find_rooms(ports: &[u16], wait: Duration) -> Vec<Found> {
    let Ok(socket) = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)) else { return Vec::new() };
    let _ = socket.set_broadcast(true);
    let mut probe = PROBE.to_vec();
    probe.extend_from_slice(&VERSION.to_le_bytes());
    let own = local_address();
    for &port in ports {
        let _ = socket.send_to(&probe, (Ipv4Addr::LOCALHOST, port));
        let _ = socket.send_to(&probe, (Ipv4Addr::BROADCAST, port));
    }
    let mut found: Vec<Found> = Vec::new();
    let until = Instant::now() + wait;
    let mut buffer = [0u8; 1024];
    while let Some(left) = until.checked_duration_since(Instant::now()).filter(|left| !left.is_zero()) {
        let _ = socket.set_read_timeout(Some(left));
        let Ok((length, from)) = socket.recv_from(&mut buffer) else { break };
        let Ok(mut beacon) = postcard::from_bytes::<Beacon>(&buffer[..length]) else { continue };
        if beacon.port == 0 {
            continue;
        }
        beacon.name = sanitize_text(&beacon.name, MAX_GAME_NAME_CHARS);
        // a room of this computer's answers twice, once as itself
        let host = if from.ip().is_loopback() || Some(from.ip()) == own { IpAddr::V4(Ipv4Addr::LOCALHOST) } else { from.ip() };
        let address = SocketAddr::new(host, beacon.port).to_string();
        if !found.iter().any(|room| room.address == address) {
            found.push(Found { address, beacon });
        }
    }
    found
}

/// this computer's address on its network, as the others there reach it.
/// nothing is sent: a UDP socket only picks the way out it would take.
pub fn local_address() -> Option<IpAddr> {
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).ok()?;
    socket.connect((Ipv4Addr::new(192, 0, 2, 1), 9)).ok()?;
    Some(socket.local_addr().ok()?.ip()).filter(|ip| !ip.is_unspecified() && !ip.is_loopback())
}

/// someone in a room, and the game they play.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Member {
    pub nickname: String,
    pub mac: Mac,
    pub game: String,
}

#[derive(Serialize, Deserialize)]
enum ToRoom {
    Hello { version: u32, nickname: String, password: String },
    /// the game the member plays now, none when it plays nothing.
    Playing(String),
    Packet { to: Mac, body: Vec<u8> },
    /// a message of the program's own for every other member, apart from
    /// what the consoles send each other.
    Coop(Vec<u8>),
}

#[derive(Serialize, Deserialize)]
enum FromRoom {
    Welcome { mac: Mac, name: String, host_mac: Option<Mac> },
    Refused(String),
    Members(Vec<Member>),
    Packet { from: Mac, body: Vec<u8> },
    Coop { from: Mac, body: Vec<u8> },
}

fn encode_frame<T: Serialize>(message: &T) -> std::io::Result<Vec<u8>> {
    let body = postcard::to_allocvec(message).map_err(std::io::Error::other)?;
    if body.len() > LARGEST {
        return Err(std::io::Error::new(std::io::ErrorKind::InvalidData, "a message too large for a room"));
    }
    let mut framed = Vec::with_capacity(4 + body.len());
    framed.extend_from_slice(&(body.len() as u32).to_le_bytes());
    framed.extend_from_slice(&body);
    Ok(framed)
}

fn write<T: Serialize>(stream: &mut impl Write, message: &T) -> std::io::Result<()> {
    let framed = encode_frame(message)?;
    stream.write_all(&framed)
}

fn read<T: DeserializeOwned>(stream: &mut impl Read) -> std::io::Result<T> {
    let mut length = [0u8; 4];
    stream.read_exact(&mut length)?;
    let length = u32::from_le_bytes(length) as usize;
    if length == 0 || length > LARGEST {
        return Err(std::io::Error::new(std::io::ErrorKind::InvalidData, "a message too large for a room"));
    }
    let mut body = vec![0; length];
    stream.read_exact(&mut body)?;
    postcard::from_bytes(&body).map_err(std::io::Error::other)
}

fn read_exact_while(
    stream: &mut impl Read,
    buf: &mut [u8],
    should_stop: impl Fn() -> bool,
    partial_timeout: bool,
) -> std::io::Result<bool> {
    let mut filled = 0;
    let mut last_progress = Instant::now();
    while filled < buf.len() {
        if should_stop() {
            return Ok(false);
        }
        match stream.read(&mut buf[filled..]) {
            Ok(0) => return Err(std::io::Error::from(std::io::ErrorKind::UnexpectedEof)),
            Ok(n) => {
                filled += n;
                last_progress = Instant::now();
            }
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(error) if matches!(error.kind(), std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock) => {
                if (filled > 0 || partial_timeout) && last_progress.elapsed() >= PATIENCE {
                    return Err(error);
                }
            }
            Err(error) => return Err(error),
        }
    }
    Ok(true)
}

fn read_while<T: DeserializeOwned>(stream: &mut impl Read, should_stop: impl Fn() -> bool) -> std::io::Result<Option<T>> {
    let mut length = [0u8; 4];
    if !read_exact_while(stream, &mut length, &should_stop, false)? {
        return Ok(None);
    }
    let length = u32::from_le_bytes(length) as usize;
    if length == 0 || length > LARGEST {
        return Err(std::io::Error::new(std::io::ErrorKind::InvalidData, "a message too large for a room"));
    }
    let mut body = vec![0; length];
    if !read_exact_while(stream, &mut body, &should_stop, true)? {
        return Ok(None);
    }
    postcard::from_bytes(&body).map(Some).map_err(std::io::Error::other)
}

#[cfg(windows)]
fn enable_keepalive(stream: &TcpStream) -> std::io::Result<()> {
    use std::ffi::{c_char, c_void};
    use std::os::windows::io::AsRawSocket;

    #[repr(C)]
    struct TcpKeepalive {
        onoff: u32,
        keepalivetime: u32,
        keepaliveinterval: u32,
    }

    const SOL_SOCKET: i32 = 0xFFFF;
    const SO_KEEPALIVE: i32 = 0x0008;
    const SIO_KEEPALIVE_VALS: u32 = 0x9800_0004;

    #[link(name = "ws2_32")]
    extern "system" {
        fn setsockopt(s: usize, level: i32, optname: i32, optval: *const c_char, optlen: i32) -> i32;
        fn WSAIoctl(
            s: usize,
            dw_io_control_code: u32,
            lpv_in_buffer: *const c_void,
            cb_in_buffer: u32,
            lpv_out_buffer: *mut c_void,
            cb_out_buffer: u32,
            lpcb_bytes_returned: *mut u32,
            lp_overlapped: *mut c_void,
            lp_completion_routine: *mut c_void,
        ) -> i32;
    }

    let socket = stream.as_raw_socket() as usize;
    let on: i32 = 1;
    let rc = unsafe { setsockopt(socket, SOL_SOCKET, SO_KEEPALIVE, (&on as *const i32).cast::<c_char>(), std::mem::size_of::<i32>() as i32) };
    if rc != 0 {
        return Err(std::io::Error::last_os_error());
    }
    let vals = TcpKeepalive {
        onoff: 1,
        keepalivetime: KEEPALIVE_TIME_MS,
        keepaliveinterval: KEEPALIVE_INTERVAL_MS,
    };
    let mut returned: u32 = 0;
    let rc = unsafe {
        WSAIoctl(
            socket,
            SIO_KEEPALIVE_VALS,
            (&vals as *const TcpKeepalive).cast::<c_void>(),
            std::mem::size_of::<TcpKeepalive>() as u32,
            std::ptr::null_mut(),
            0,
            &mut returned,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    };
    if rc != 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(())
}

#[cfg(unix)]
fn enable_keepalive(stream: &TcpStream) -> std::io::Result<()> {
    use std::ffi::c_void;
    use std::os::unix::io::AsRawFd;

    extern "C" {
        fn setsockopt(fd: i32, level: i32, optname: i32, optval: *const c_void, optlen: u32) -> i32;
    }

    #[cfg(target_os = "linux")]
    const SOL_SOCKET: i32 = 1;
    #[cfg(target_os = "linux")]
    const SO_KEEPALIVE: i32 = 9;
    #[cfg(not(target_os = "linux"))]
    const SOL_SOCKET: i32 = 0xFFFF;
    #[cfg(not(target_os = "linux"))]
    const SO_KEEPALIVE: i32 = 0x0008;

    let fd = stream.as_raw_fd();
    let on: i32 = 1;
    let rc = unsafe { setsockopt(fd, SOL_SOCKET, SO_KEEPALIVE, (&on as *const i32).cast::<c_void>(), std::mem::size_of::<i32>() as u32) };
    if rc != 0 {
        return Err(std::io::Error::last_os_error());
    }
    #[cfg(target_os = "linux")]
    {
        const IPPROTO_TCP: i32 = 6;
        const TCP_KEEPIDLE: i32 = 4;
        const TCP_KEEPINTVL: i32 = 5;
        const TCP_KEEPCNT: i32 = 6;
        let idle = (KEEPALIVE_TIME_MS / 1000) as i32;
        let intvl = (KEEPALIVE_INTERVAL_MS / 1000) as i32;
        let cnt = KEEPALIVE_PROBES as i32;
        for (opt, val) in [(TCP_KEEPIDLE, idle), (TCP_KEEPINTVL, intvl), (TCP_KEEPCNT, cnt)] {
            let _ = unsafe { setsockopt(fd, IPPROTO_TCP, opt, (&val as *const i32).cast::<c_void>(), std::mem::size_of::<i32>() as u32) };
        }
    }
    Ok(())
}

#[cfg(not(any(windows, unix)))]
fn enable_keepalive(_stream: &TcpStream) -> std::io::Result<()> {
    Ok(())
}

enum OutMsg {
    Frame(Arc<[u8]>),
    Farewell(Arc<[u8]>),
}

struct Outgoing {
    sender: SyncSender<OutMsg>,
    closed: Arc<AtomicBool>,
    stream: TcpStream,
}

impl Outgoing {
    fn spawn(mut writer: TcpStream) -> std::io::Result<Self> {
        let _ = writer.set_write_timeout(Some(WRITE_TIMEOUT));
        let stream = writer.try_clone()?;
        let closed = Arc::new(AtomicBool::new(false));
        let writer_closed = closed.clone();
        let (sender, receiver) = sync_channel::<OutMsg>(SERVER_OUTBOX_CAP);
        std::thread::Builder::new().name("room writer".into()).spawn(move || {
            for message in receiver {
                match message {
                    OutMsg::Frame(frame) => {
                        if writer_closed.load(Ordering::Relaxed) || writer.write_all(&frame).is_err() {
                            break;
                        }
                    }
                    OutMsg::Farewell(frame) => {
                        let _ = writer.write_all(&frame);
                        break;
                    }
                }
            }
            writer_closed.store(true, Ordering::Relaxed);
            let _ = writer.shutdown(Shutdown::Both);
        })?;
        Ok(Self { sender, closed, stream })
    }

    fn send(&self, frame: Arc<[u8]>) -> bool {
        if self.closed.load(Ordering::Relaxed) {
            return false;
        }
        matches!(self.sender.try_send(OutMsg::Frame(frame)), Ok(()))
    }

    fn send_farewell(&self, frame: Arc<[u8]>) -> bool {
        matches!(self.sender.try_send(OutMsg::Farewell(frame)), Ok(()))
    }

    fn close(&self) {
        self.closed.store(true, Ordering::Relaxed);
        let _ = self.stream.shutdown(Shutdown::Both);
    }
}

fn close_all(dropped: Vec<Outgoing>) {
    for out in dropped {
        out.close();
    }
}

/// a room this program holds open for others to join.
pub struct Server {
    port: u16,
    stop: Arc<AtomicBool>,
    seats: Arc<Mutex<Seats>>,
}

struct Seats {
    name: String,
    password: String,
    most: usize,
    /// the members, and the bounded outgoing queue for each.
    taken: Vec<(Member, Outgoing)>,
    /// the last part of the next MAC address handed out.
    next: u32,
    host_mac: Option<Mac>,
    reserved: Option<SocketAddr>,
}

impl Seats {
    fn members(&self) -> Vec<Member> {
        self.taken.iter().map(|(member, _)| member.clone()).collect()
    }

    fn drain_stalled(&mut self, stalled: &[Mac], dropped: &mut Vec<Outgoing>) -> bool {
        let mut removed = false;
        let taken = std::mem::take(&mut self.taken);
        for (member, out) in taken {
            if stalled.contains(&member.mac) {
                log::info!("{} was dropped because its connection stalled", member.nickname);
                dropped.push(out);
                removed = true;
            } else {
                self.taken.push((member, out));
            }
        }
        removed
    }

    fn queue_frame(&mut self, frame: Arc<[u8]>, to: Option<Mac>, skip: Option<Mac>, dropped: &mut Vec<Outgoing>) {
        let mut stalled = Vec::new();
        for (member, out) in &self.taken {
            if Some(member.mac) == skip {
                continue;
            }
            if to.is_some_and(|target| target != BROADCAST && target != member.mac) {
                continue;
            }
            if !out.send(Arc::clone(&frame)) {
                stalled.push(member.mac);
            }
        }
        if !stalled.is_empty() && self.drain_stalled(&stalled, dropped) {
            self.announce_into(dropped);
        }
    }

    fn announce_into(&mut self, dropped: &mut Vec<Outgoing>) {
        loop {
            let Ok(body) = encode_frame(&FromRoom::Members(self.members())) else { return };
            let frame: Arc<[u8]> = body.into();
            let mut stalled = Vec::new();
            for (member, out) in &self.taken {
                if !out.send(Arc::clone(&frame)) {
                    stalled.push(member.mac);
                }
            }
            if stalled.is_empty() || !self.drain_stalled(&stalled, dropped) {
                return;
            }
        }
    }
}

impl Server {
    /// opens a room on port, 0 for any free one, for up to most members.
    pub fn start(port: u16, name: &str, password: &str, most: usize) -> std::io::Result<Server> {
        Self::bind(port, name, password, most, false).map(|(server, _)| server)
    }

    /// The creator's stream is opened before accepting any peers. Only that
    /// exact connection can claim the reserved address, even on localhost.
    pub fn host(port: u16, name: &str, password: &str, most: usize, nickname: &str) -> std::io::Result<(Server, Connection)> {
        let (server, creator) = Self::bind(port, name, password, most, true)?;
        let room = Connection::greet(creator.unwrap(), nickname, password).map_err(std::io::Error::other)?;
        Ok((server, room))
    }

    fn bind(port: u16, name: &str, password: &str, most: usize, hosted: bool) -> std::io::Result<(Server, Option<TcpStream>)> {
        let listener = TcpListener::bind(("0.0.0.0", port))?;
        let port = listener.local_addr()?.port();
        let creator = hosted.then(|| TcpStream::connect((Ipv4Addr::LOCALHOST, port))).transpose()?;
        listener.set_nonblocking(true)?;
        let stop = Arc::new(AtomicBool::new(false));
        let seats = Arc::new(Mutex::new(Seats {
            name: name.to_owned(),
            password: password.to_owned(),
            most: most.max(2),
            taken: Vec::new(),
            next: if hosted { 2 } else { 1 },
            host_mac: hosted.then_some(LAN_HOST),
            reserved: creator.as_ref().map(TcpStream::local_addr).transpose()?,
        }));
        // programs looking for rooms on the network are answered on the UDP
        // port of the same number; without it the room is only found by its
        // address
        match UdpSocket::bind((Ipv4Addr::UNSPECIFIED, port)) {
            Ok(socket) => {
                let (stopping, room) = (stop.clone(), seats.clone());
                let _ = socket.set_read_timeout(Some(Duration::from_millis(200)));
                std::thread::Builder::new().name("room beacon".into()).spawn(move || answer_probes(&socket, port, &room, &stopping))?;
            }
            Err(error) => log::warn!("the room cannot be found on the network, port {port} for UDP is taken, {error}"),
        }
        let (stopping, room) = (stop.clone(), seats.clone());
        std::thread::Builder::new().name("room".into()).spawn(move || {
            while !stopping.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((stream, address)) => {
                        let (stopping, room) = (stopping.clone(), room.clone());
                        let _ = std::thread::Builder::new()
                            .name("room member".into())
                            .spawn(move || seat(stream, address.to_string(), &room, &stopping));
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => std::thread::sleep(Duration::from_millis(50)),
                    Err(error) => {
                        log::warn!("the room stopped taking members, {error}");
                        break;
                    }
                }
            }
        })?;
        log::info!("room {name} open on port {port}");
        Ok((Server { port, stop, seats }, creator))
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    pub fn members(&self) -> Vec<Member> {
        self.seats.lock().map(|seats| seats.members()).unwrap_or_default()
    }

    /// shows a member out of the room: its connection closes, and the room
    /// tells the others it left. says whether there was such a member.
    pub fn remove(&self, mac: Mac) -> bool {
        let (removed, dropped) = {
            let Ok(mut seats) = self.seats.lock() else { return false };
            let Some(index) = seats.taken.iter().position(|(member, _)| member.mac == mac) else { return false };
            let (member, out) = seats.taken.remove(index);
            log::info!("{} was shown out of the room", member.nickname);
            let mut dropped = Vec::new();
            seats.announce_into(&mut dropped);
            (out, dropped)
        };
        if let Ok(body) = encode_frame(&FromRoom::Refused("the host showed you out".into())) {
            if !removed.send_farewell(body.into()) {
                removed.close();
            }
        } else {
            removed.close();
        }
        close_all(dropped);
        true
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        let dropped = self
            .seats
            .lock()
            .map(|mut seats| seats.taken.drain(..).map(|(_, out)| out).collect::<Vec<_>>())
            .unwrap_or_default();
        close_all(dropped);
    }
}

/// tells each program looking for rooms what this one is, until the room
/// closes.
fn answer_probes(socket: &UdpSocket, port: u16, seats: &Mutex<Seats>, stop: &AtomicBool) {
    let mut buffer = [0u8; 64];
    while !stop.load(Ordering::Relaxed) {
        let Ok((length, from)) = socket.recv_from(&mut buffer) else { continue };
        let asked = &buffer[..length];
        if asked.len() != PROBE.len() + 4 || &asked[..PROBE.len()] != PROBE || asked[PROBE.len()..] != VERSION.to_le_bytes() {
            continue;
        }
        let beacon = {
            let Ok(room) = seats.lock() else { break };
            Beacon { name: room.name.clone(), port, members: room.taken.len(), most: room.most, password: !room.password.is_empty() }
        };
        if let Ok(body) = postcard::to_allocvec(&beacon) {
            let _ = socket.send_to(&body, from);
        }
    }
}

/// the nickname a newcomer goes by: its own, or with a number after it when
/// someone in the room has it already.
fn free_nickname(taken: &[(Member, Outgoing)], wanted: &str) -> String {
    let cleaned = sanitize_text(wanted, MAX_NICKNAME_CHARS);
    let wanted = if cleaned.is_empty() { "Player" } else { cleaned.as_str() };
    let used = |name: &str| taken.iter().any(|(member, _)| member.nickname == name);
    if !used(wanted) {
        return wanted.to_owned();
    }
    (2..)
        .map(|n| {
            let suffix = format!(" {n}");
            // Reserve room for the ASCII suffix without splitting a UTF-8 character.
            let prefix: String = wanted.chars().take(MAX_NICKNAME_CHARS - suffix.len()).collect();
            format!("{}{suffix}", prefix.trim_end())
        })
        .find(|name| !used(name))
        .unwrap_or_default()
}

/// a member's time in the room, from its hello to its leaving.
fn seat(mut stream: TcpStream, address: String, seats: &Mutex<Seats>, stop: &AtomicBool) {
    // on Windows a stream takes the listener's not blocking, and the member
    // would be gone at the first read with nothing to read yet
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_nodelay(true);
    let _ = enable_keepalive(&stream);
    let _ = stream.set_write_timeout(Some(WRITE_TIMEOUT));
    let _ = stream.set_read_timeout(Some(PATIENCE));
    let Ok(ToRoom::Hello { version, nickname, password }) = read(&mut stream) else { return };
    let _ = stream.set_read_timeout(Some(READ_TIMEOUT));
    let refusal = {
        let Ok(room) = seats.lock() else { return };
        if version != VERSION {
            Some("Incompatible version (room v5 / co-op 20). Please update ALBW to join.".to_owned())
        } else if !room.password.is_empty() && password != room.password {
            Some("the password is wrong".to_owned())
        } else if room.taken.len() >= room.most {
            Some("the room is full".to_owned())
        } else {
            None
        }
    };
    if let Some(reason) = refusal {
        let _ = write(&mut stream, &FromRoom::Refused(reason));
        return;
    }
    let Ok(writer) = stream.try_clone() else { return };
    let Ok(out) = Outgoing::spawn(writer) else { return };
    let (mac, nickname, dropped) = {
        let Ok(mut room) = seats.lock() else {
            out.close();
            return;
        };
        if room.taken.len() >= room.most {
            drop(room);
            out.close();
            let _ = write(&mut stream, &FromRoom::Refused("the room is full".to_owned()));
            return;
        }
        let mac = if room.reserved.is_some() && room.reserved == stream.peer_addr().ok() {
            room.reserved = None;
            LAN_HOST
        } else {
            if room.taken.len() + usize::from(room.reserved.is_some()) >= room.most || room.next > 0xFF_FFFF {
                out.close();
                return;
            }
            let number = room.next;
            room.next += 1;
            [0x02, 0x5A, 0x4B, (number >> 16) as u8, (number >> 8) as u8, number as u8]
        };
        let Ok(welcome) = encode_frame(&FromRoom::Welcome { mac, name: room.name.clone(), host_mac: room.host_mac }) else {
            drop(room);
            out.close();
            return;
        };
        if !out.send(welcome.into()) {
            drop(room);
            out.close();
            return;
        }
        let nickname = free_nickname(&room.taken, &nickname);
        room.taken.push((Member { nickname: nickname.clone(), mac, game: String::new() }, out));
        let mut dropped = Vec::new();
        room.announce_into(&mut dropped);
        (mac, nickname, dropped)
    };
    close_all(dropped);
    log::info!("{nickname} joined the room from {address}");
    while !stop.load(Ordering::Relaxed) {
        let Ok(Some(message)) = read_while::<ToRoom>(&mut stream, || stop.load(Ordering::Relaxed)) else { break };
        let encoded = match &message {
            ToRoom::Packet { body, .. } => encode_frame(&FromRoom::Packet { from: mac, body: body.clone() }),
            ToRoom::Coop(body) => encode_frame(&FromRoom::Coop { from: mac, body: body.clone() }),
            ToRoom::Playing(_) | ToRoom::Hello { .. } => Ok(Vec::new()),
        };
        let frame = match encoded {
            Ok(bytes) => Arc::<[u8]>::from(bytes),
            Err(error) => {
                log::warn!("dropping oversized message from {nickname}: {error}");
                continue;
            }
        };
        let (alive, dropped) = {
            let Ok(mut room) = seats.lock() else { break };
            if !room.taken.iter().any(|(member, _)| member.mac == mac) {
                (false, Vec::new())
            } else {
                let mut dropped = Vec::new();
                match message {
                    ToRoom::Packet { to, .. } => room.queue_frame(frame, Some(to), Some(mac), &mut dropped),
                    ToRoom::Coop(_) => room.queue_frame(frame, None, Some(mac), &mut dropped),
                    ToRoom::Playing(game) => {
                        let clean_game = sanitize_text(&game, MAX_GAME_NAME_CHARS);
                        if let Some((member, _)) = room.taken.iter_mut().find(|(member, _)| member.mac == mac) {
                            member.game = clean_game;
                        }
                        room.announce_into(&mut dropped);
                    }
                    ToRoom::Hello { .. } => {}
                }
                (true, dropped)
            }
        };
        close_all(dropped);
        if !alive {
            break;
        }
    }
    let dropped = if let Ok(mut room) = seats.lock() {
        let mut dropped = Vec::new();
        if room.drain_stalled(&[mac], &mut dropped) {
            room.announce_into(&mut dropped);
        }
        dropped
    } else {
        Vec::new()
    };
    close_all(dropped);
    log::info!("{nickname} left the room");
}

/// what the connection to a room and the console's side of it share.
struct Shared {
    mac: Mac,
    host_mac: Option<Mac>,
    room: String,
    open: AtomicBool,
    members: Mutex<Vec<Member>>,
    /// what came for the console, from whom, oldest first.
    inbox: Mutex<VecDeque<(Mac, Vec<u8>)>>,
    /// the other members' own messages, from whom, oldest first.
    coop: Mutex<VecDeque<(Mac, Vec<u8>)>>,
    /// why the room let this member go, when it said.
    farewell: Mutex<Option<String>>,
}

/// this program in a room.
pub struct Connection {
    stream: Option<TcpStream>,
    outbox: SyncSender<ToRoom>,
    shared: Arc<Shared>,
    lan: bool,
}

fn is_lan_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => v4.is_loopback() || v4.is_private() || v4.is_link_local(),
        IpAddr::V6(v6) => {
            if let [0, 0, 0, 0, 0, 0xffff, hi, lo] = v6.segments() {
                let v4 = Ipv4Addr::new((hi >> 8) as u8, hi as u8, (lo >> 8) as u8, lo as u8);
                return v4.is_loopback() || v4.is_private() || v4.is_link_local();
            }
            let seg0 = v6.segments()[0];
            v6.is_loopback() || (seg0 & 0xfe00) == 0xfc00 || (seg0 & 0xffc0) == 0xfe80
        }
    }
}

impl Connection {
    /// joins the room at address, host:port, under nickname.
    pub fn join(address: &str, nickname: &str, password: &str) -> Result<Connection, String> {
        let target = address
            .to_socket_addrs()
            .map_err(|error| format!("{address} is not an address, {error}"))?
            .next()
            .ok_or_else(|| format!("{address} is not an address"))?;
        let stream = TcpStream::connect_timeout(&target, PATIENCE).map_err(|error| format!("could not reach {address}, {error}"))?;
        Self::greet(stream, nickname, password)
    }

    fn greet(mut stream: TcpStream, nickname: &str, password: &str) -> Result<Connection, String> {
        let _ = stream.set_nodelay(true);
        let _ = enable_keepalive(&stream);
        let _ = stream.set_write_timeout(Some(WRITE_TIMEOUT));
        let hello = ToRoom::Hello { version: VERSION, nickname: nickname.to_owned(), password: password.to_owned() };
        write(&mut stream, &hello).map_err(|error| format!("could not greet the room, {error}"))?;
        stream.set_read_timeout(Some(PATIENCE)).map_err(|error| error.to_string())?;
        let (mac, room, host_mac) = match read::<FromRoom>(&mut stream) {
            Ok(FromRoom::Welcome { mac, name, host_mac }) => (mac, name, host_mac),
            Ok(FromRoom::Refused(reason)) => return Err(format!("the room turned you away, {reason}")),
            Ok(_) => return Err("the room answered something else".into()),
            Err(error) => return Err(format!("the room did not answer, {error}")),
        };
        stream.set_read_timeout(Some(READ_TIMEOUT)).map_err(|error| error.to_string())?;
        let shared = Arc::new(Shared {
            mac,
            host_mac,
            room,
            open: AtomicBool::new(true),
            members: Mutex::new(Vec::new()),
            inbox: Mutex::new(VecDeque::new()),
            coop: Mutex::new(VecDeque::new()),
            farewell: Mutex::new(None),
        });

        let (outbox, outgoing) = sync_channel::<ToRoom>(CLIENT_OUTBOX_CAP);
        let mut writer = stream.try_clone().map_err(|error| error.to_string())?;
        let _ = writer.set_write_timeout(Some(WRITE_TIMEOUT));
        let sending = shared.clone();
        std::thread::Builder::new()
            .name("room sending".into())
            .spawn(move || {
                for message in outgoing {
                    match encode_frame(&message) {
                        Ok(framed) => {
                            if writer.write_all(&framed).is_err() {
                                sending.open.store(false, Ordering::Relaxed);
                                break;
                            }
                        }
                        Err(error) => log::warn!("dropping oversized room message: {error}"),
                    }
                }
            })
            .map_err(|error| error.to_string())?;
        let mut reader = stream.try_clone().map_err(|error| error.to_string())?;
        let receiving = shared.clone();
        std::thread::Builder::new()
            .name("room receiving".into())
            .spawn(move || {
                while let Ok(Some(message)) = read_while::<FromRoom>(&mut reader, || !receiving.open.load(Ordering::Relaxed)) {
                    match message {
                        FromRoom::Members(members) => {
                            if let Ok(mut known) = receiving.members.lock() {
                                *known = members;
                            }
                        }
                        FromRoom::Packet { from, body } => {
                            if let Ok(mut inbox) = receiving.inbox.lock() {
                                // a console that stopped taking them does not
                                // pile them up for good
                                if inbox.len() >= 4096 {
                                    inbox.pop_front();
                                }
                                inbox.push_back((from, body));
                            }
                        }
                        FromRoom::Coop { from, body } => {
                            if let Ok(mut coop) = receiving.coop.lock() {
                                if coop.len() >= COOP_KEPT {
                                    coop.pop_front();
                                }
                                coop.push_back((from, body));
                            }
                        }
                        FromRoom::Refused(reason) => {
                            if let Ok(mut farewell) = receiving.farewell.lock() {
                                *farewell = Some(reason);
                            }
                        }
                        FromRoom::Welcome { .. } => {}
                    }
                }
                receiving.open.store(false, Ordering::Relaxed);
                log::info!("left the room");
            })
            .map_err(|error| error.to_string())?;
        let lan = stream.peer_addr().ok().is_some_and(|addr| is_lan_ip(addr.ip()));
        log::info!("joined the room {} as {nickname}", shared.room);
        Ok(Connection { stream: Some(stream), outbox, shared, lan })
    }

    pub fn host_mac(&self) -> Option<Mac> {
        self.shared.host_mac
    }

    pub fn is_host(&self) -> bool {
        self.host_mac() == Some(self.mac())
    }

    pub fn is_lan(&self) -> bool {
        self.lan
    }

    /// the room's name.
    pub fn room(&self) -> &str {
        &self.shared.room
    }

    pub fn mac(&self) -> Mac {
        self.shared.mac
    }

    pub fn open(&self) -> bool {
        self.shared.open.load(Ordering::Relaxed)
    }

    /// why the room let this member go, when it said.
    pub fn farewell(&self) -> Option<String> {
        self.shared.farewell.lock().ok().and_then(|farewell| farewell.clone())
    }

    pub fn members(&self) -> Vec<Member> {
        self.shared.members.lock().map(|members| members.clone()).unwrap_or_default()
    }

    /// tells the room the game this member plays, none for none.
    pub fn playing(&self, game: &str) {
        let _ = self.outbox.try_send(ToRoom::Playing(game.to_owned()));
    }

    /// sends a message of the program's own to every other member.
    pub fn send_coop(&self, body: Vec<u8>) -> bool {
        match self.outbox.try_send(ToRoom::Coop(body)) {
            Ok(()) => true,
            Err(TrySendError::Full(_)) => {
                log::warn!("room outbox full, dropping coop message");
                false
            }
            Err(TrySendError::Disconnected(_)) => false,
        }
    }

    /// the other members' own messages since the last call, and from whom.
    pub fn take_coop(&self) -> Vec<(Mac, Vec<u8>)> {
        self.shared.coop.lock().map(|mut coop| coop.drain(..).collect()).unwrap_or_default()
    }

    /// the console's way into the room, which leaves what came before it.
    pub fn link(&self) -> Link {
        if let Ok(mut inbox) = self.shared.inbox.lock() {
            inbox.clear();
        }
        Link { outbox: self.outbox.clone(), shared: self.shared.clone() }
    }
}

impl Drop for Connection {
    fn drop(&mut self) {
        self.shared.open.store(false, Ordering::Relaxed);
        if let Some(stream) = &self.stream {
            let _ = stream.shutdown(Shutdown::Both);
        }
    }
}

/// what the console sends into a room and takes out of it.
#[derive(Clone)]
pub struct Link {
    outbox: SyncSender<ToRoom>,
    shared: Arc<Shared>,
}

impl Link {
    pub fn mac(&self) -> Mac {
        self.shared.mac
    }

    /// whether the room is still there.
    pub fn open(&self) -> bool {
        self.shared.open.load(Ordering::Relaxed)
    }

    /// sends body to the member with the address, or to everyone.
    pub fn send(&self, to: Mac, body: Vec<u8>) {
        if let Err(TrySendError::Full(_)) = self.outbox.try_send(ToRoom::Packet { to, body }) {
            log::warn!("room outbox full, dropping console packet");
        }
    }

    /// what came since the last call, and from whom.
    pub fn receive(&self) -> Vec<(Mac, Vec<u8>)> {
        self.shared.inbox.lock().map(|mut inbox| inbox.drain(..).collect()).unwrap_or_default()
    }

    /// a link no room is behind, which hands what is sent to the other end
    /// of the pair, for two consoles in one program.
    pub fn pair() -> (Link, Link) {
        let make = |mac: Mac| {
            Arc::new(Shared {
                mac,
                host_mac: None,
                room: "pair".into(),
                open: AtomicBool::new(true),
                members: Mutex::new(Vec::new()),
                inbox: Mutex::new(VecDeque::new()),
                coop: Mutex::new(VecDeque::new()),
                farewell: Mutex::new(None),
            })
        };
        let (first, second) = (make([0x02, 0x5A, 0x4B, 0, 0, 1]), make([0x02, 0x5A, 0x4B, 0, 0, 2]));
        let carry = |from: Arc<Shared>, to: Arc<Shared>| {
            let (outbox, outgoing) = sync_channel::<ToRoom>(CLIENT_OUTBOX_CAP);
            std::thread::spawn(move || {
                for message in outgoing {
                    if let ToRoom::Packet { to: address, body } = message {
                        if address == BROADCAST || address == to.mac {
                            if let Ok(mut inbox) = to.inbox.lock() {
                                inbox.push_back((from.mac, body));
                            }
                        }
                    }
                }
            });
            outbox
        };
        let first_link = Link { outbox: carry(first.clone(), second.clone()), shared: first.clone() };
        let second_link = Link { outbox: carry(second.clone(), first.clone()), shared: second };
        (first_link, second_link)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// two members of a room get their own addresses, see each other, and
    /// what one sends to the other or to everyone reaches the other only.
    #[test]
    fn guest_before_creator_cannot_take_the_host_slot() {
        let (server, creator) = Server::bind(0, "test", "", 2, true).unwrap();
        let address = format!("127.0.0.1:{}", server.port());
        let guest = Connection::join(&address, "early", "").unwrap();
        assert!(!guest.is_host());
        let host = Connection::greet(creator.unwrap(), "creator", "").unwrap();
        assert!(host.is_host());
        assert_eq!(guest.host_mac(), Some(host.mac()));
        assert_ne!(guest.mac(), host.mac());
    }

    #[test]
    fn a_room_passes_packets_between_members() {
        let server = Server::start(0, "test", "", 4).unwrap();
        let address = format!("127.0.0.1:{}", server.port());
        let first = Connection::join(&address, "first", "").unwrap();
        let second = Connection::join(&address, "second", "").unwrap();
        assert_ne!(first.mac(), second.mac());

        let (to_first, to_second) = (first.link(), second.link());
        to_first.send(second.mac(), b"hello".to_vec());
        to_second.send(BROADCAST, b"all".to_vec());
        let wait = |link: &Link| {
            for _ in 0..200 {
                let got = link.receive();
                if !got.is_empty() {
                    return got;
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            Vec::new()
        };
        assert_eq!(wait(&to_second), vec![(first.mac(), b"hello".to_vec())]);
        assert_eq!(wait(&to_first), vec![(second.mac(), b"all".to_vec())]);
        for _ in 0..200 {
            if first.members().len() == 2 {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(first.members().len(), 2);
        drop(second);
        for _ in 0..200 {
            if first.members().len() == 1 {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(server.members().len(), 1);
    }

    /// the players' own messages reach every other member, apart from the
    /// consoles' packets.
    #[test]
    fn players_messages_go_apart_from_the_consoles() {
        let server = Server::start(0, "coop", "", 4).unwrap();
        let address = format!("127.0.0.1:{}", server.port());
        let first = Connection::join(&address, "first", "").unwrap();
        let second = Connection::join(&address, "second", "").unwrap();
        let console = second.link();
        first.send_coop(b"pose".to_vec());
        let mut got = Vec::new();
        for _ in 0..200 {
            got = second.take_coop();
            if !got.is_empty() {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(got, vec![(first.mac(), b"pose".to_vec())]);
        assert!(console.receive().is_empty(), "the console never sees them");
        assert!(first.take_coop().is_empty(), "nor does the sender");

        assert!(server.remove(second.mac()), "the host shows the second out");
        assert!(!server.remove([0; 6]), "nobody has that address");
        let mut gone = false;
        for _ in 0..200 {
            gone = !second.open() && server.members().len() == 1 && first.members().len() == 1;
            if gone {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(gone, "it left, and the others are told");
        assert_eq!(second.farewell().as_deref(), Some("the host showed you out"));
        assert_eq!(first.farewell(), None);
        drop(server);
    }

    #[test]
    fn duplicate_names_stay_within_the_character_limit() {
        let server = Server::start(0, "twins", "", 4).unwrap();
        let address = format!("127.0.0.1:{}", server.port());
        let long = "É".repeat(MAX_NICKNAME_CHARS);
        let short = "É".repeat(MAX_NICKNAME_CHARS - 2);
        let _first = Connection::join(&address, &long, "").unwrap();
        let _second = Connection::join(&address, &long, "").unwrap();
        let _third = Connection::join(&address, &long, "").unwrap();
        let names: Vec<_> = server.members().into_iter().map(|member| member.nickname).collect();
        assert_eq!(names, [long, format!("{short} 2"), format!("{short} 3")]);
    }

    #[test]
    fn two_of_one_name_both_come_in_and_the_room_is_found() {
        let server = Server::start(0, "twins", "", 4).unwrap();
        let address = format!("127.0.0.1:{}", server.port());
        let _first = Connection::join(&address, "player", "").unwrap();
        let _second = Connection::join(&address, "player", "").unwrap();
        let mut names = Vec::new();
        for _ in 0..200 {
            names = server.members().into_iter().map(|member| member.nickname).collect::<Vec<_>>();
            if names.len() == 2 {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(names, vec!["player".to_owned(), "player 2".to_owned()], "the second takes a number");
        let found = find_rooms(&[server.port()], Duration::from_millis(400));
        let room = found.iter().find(|room| room.beacon.name == "twins").expect("the room answers on this computer");
        assert_eq!(room.address, address);
        assert_eq!((room.beacon.members, room.beacon.most, room.beacon.password), (2, 4, false));
        drop(server);
    }

    fn raw_join(address: &str, name: &str) -> (TcpStream, Mac) {
        let mut stream = TcpStream::connect(address).unwrap();
        let _ = stream.set_nodelay(true);
        let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
        write(
            &mut stream,
            &ToRoom::Hello {
                version: VERSION,
                nickname: name.to_owned(),
                password: String::new(),
            },
        )
        .unwrap();
        match read::<FromRoom>(&mut stream).unwrap() {
            FromRoom::Welcome { mac, .. } => (stream, mac),
            _ => panic!("expected welcome"),
        }
    }

    fn wait_coop_payload(conn: &Connection, expected: &[u8]) -> bool {
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline {
            if conn.take_coop().into_iter().any(|(_, body)| body == expected) {
                return true;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        false
    }

    #[test]
    fn stalled_client_is_evicted_without_blocking_other_members_or_beacon() {
        let server = Server::start(0, "stalled", "", 4).unwrap();
        let address = format!("127.0.0.1:{}", server.port());
        let first = Connection::join(&address, "alpha", "").unwrap();
        let second = Connection::join(&address, "beta", "").unwrap();
        let (stalled, stalled_mac) = raw_join(&address, "frozen");
        #[cfg(windows)]
        {
            use std::ffi::c_char;
            use std::os::windows::io::AsRawSocket;
            #[link(name = "ws2_32")]
            extern "system" {
                fn setsockopt(s: usize, level: i32, optname: i32, optval: *const c_char, optlen: i32) -> i32;
            }
            let sz: i32 = 4096;
            unsafe {
                setsockopt(stalled.as_raw_socket() as usize, 0xFFFF, 0x1002, (&sz as *const i32).cast::<c_char>(), 4);
            }
        }
        for _ in 0..200 {
            if server.members().len() == 3 {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(server.members().len(), 3);

        let chunk = vec![0xABu8; 60_000];
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut sent = 0usize;
        let mut beacon_seen = false;
        while Instant::now() < deadline && server.members().iter().any(|m| m.mac == stalled_mac) {
            first.send_coop(chunk.clone());
            let _ = second.take_coop();
            sent += 1;
            if sent % 16 == 0 {
                if !beacon_seen {
                    let found = find_rooms(&[server.port()], Duration::from_millis(250));
                    beacon_seen = found.iter().any(|r| r.beacon.name == "stalled");
                }
                std::thread::sleep(Duration::from_millis(1));
            }
        }
        assert!(beacon_seen, "UDP beacon must keep responding while a client is blocked");
        assert!(!server.members().iter().any(|m| m.mac == stalled_mac), "stalled client must be evicted");
        assert_eq!(server.members().len(), 2);

        let _ = second.take_coop();
        let deadline = Instant::now() + Duration::from_secs(3);
        let (mut got_alpha, mut got_beta) = (false, false);
        while Instant::now() < deadline && !(got_alpha && got_beta) {
            if !got_alpha {
                first.send_coop(b"alpha-ok".to_vec());
                got_alpha = second.take_coop().into_iter().any(|(_, body)| body == b"alpha-ok");
            }
            if !got_beta {
                second.send_coop(b"beta-ok".to_vec());
                got_beta = first.take_coop().into_iter().any(|(_, body)| body == b"beta-ok");
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(got_alpha && got_beta);
        assert!(first.open() && second.open());
        drop(stalled);
        drop(server);
    }

    #[test]
    fn oversized_and_zero_frames_are_rejected_without_affecting_healthy_peers() {
        let oversized = encode_frame(&ToRoom::Coop(vec![0u8; LARGEST + 1]));
        assert_eq!(oversized.err().map(|e| e.kind()), Some(std::io::ErrorKind::InvalidData));
        let mut zero_cursor = std::io::Cursor::new(0u32.to_le_bytes());
        assert_eq!(read::<ToRoom>(&mut zero_cursor).err().map(|e| e.kind()), Some(std::io::ErrorKind::InvalidData));
        let mut big_cursor = std::io::Cursor::new(((LARGEST as u32) + 1).to_le_bytes());
        assert_eq!(read::<ToRoom>(&mut big_cursor).err().map(|e| e.kind()), Some(std::io::ErrorKind::InvalidData));

        let server = Server::start(0, "bounds", "", 5).unwrap();
        let address = format!("127.0.0.1:{}", server.port());
        let first = Connection::join(&address, "first", "").unwrap();
        let second = Connection::join(&address, "second", "").unwrap();
        first.send_coop(vec![1u8; LARGEST + 1]);
        first.send_coop(b"still-here".to_vec());
        assert!(wait_coop_payload(&second, b"still-here"));

        let (mut bad, bad_mac) = raw_join(&address, "bad");
        bad.write_all(&((LARGEST as u32) + 1).to_le_bytes()).unwrap();
        let (mut zero, zero_mac) = raw_join(&address, "zero");
        zero.write_all(&0u32.to_le_bytes()).unwrap();
        let deadline = Instant::now() + Duration::from_secs(2);
        while Instant::now() < deadline {
            let members = server.members();
            if !members.iter().any(|m| m.mac == bad_mac || m.mac == zero_mac) {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        let members = server.members();
        assert!(!members.iter().any(|m| m.mac == bad_mac || m.mac == zero_mac));
        assert_eq!(members.len(), 2);

        second.send_coop(b"healthy".to_vec());
        assert!(wait_coop_payload(&first, b"healthy"));
        drop(server);
    }

    #[test]
    fn keepalive_and_online_module_compat() {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let addr = listener.local_addr().unwrap();
        let client = TcpStream::connect(addr).unwrap();
        let (server, _) = listener.accept().unwrap();
        assert!(enable_keepalive(&client).is_ok());
        assert!(enable_keepalive(&server).is_ok());
        assert_eq!(VERSION, 5);
        assert_eq!(COOP_PROTOCOL, 20);
        assert!(online::Code::generate().is_ok());
    }

    #[test]
    fn incompatible_version_receives_explicit_refusal() {
        let server = Server::start(0, "test", "", 4).unwrap();
        let addr = format!("127.0.0.1:{}", server.port());
        let mut stream = TcpStream::connect(&addr).unwrap();
        stream.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        write(&mut stream, &ToRoom::Hello { version: 4, nickname: "Old".into(), password: String::new() }).unwrap();
        match read::<FromRoom>(&mut stream).unwrap() {
            FromRoom::Refused(reason) => {
                assert!(reason.contains("v5") && reason.contains("20"), "unexpected refusal: {reason}");
            }
            _ => panic!("expected incompatible version refusal"),
        }
    }

    #[test]
    fn lan_room_sanitizes_control_and_bidi_text_and_ignores_post_join_hello() {
        let (server, host) = Server::host(0, "test", "pw", 4, "Host").unwrap();
        let addr = format!("127.0.0.1:{}", server.port());
        let guest = Connection::join(&addr, "  Li\u{202e}nk\n\t".repeat(10).as_str(), "pw").unwrap();
        let long_game = format!("\u{202e}ALBW\r\n{}", "x".repeat(200));
        guest.playing(&long_game);

        let deadline = Instant::now() + Duration::from_secs(2);
        let guest_member = loop {
            if let Some(m) = host.members().into_iter().find(|m| m.mac == guest.mac() && !m.game.is_empty()) {
                break m;
            }
            assert!(Instant::now() < deadline, "timed out waiting for sanitized member update");
            std::thread::sleep(Duration::from_millis(5));
        };
        assert!(!guest_member.nickname.chars().any(|c| c.is_control() || matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')));
        assert!(guest_member.nickname.chars().count() <= MAX_NICKNAME_CHARS);
        assert!(!guest_member.game.chars().any(|c| c.is_control() || matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')));
        assert!(guest_member.game.chars().count() <= MAX_GAME_NAME_CHARS);
        assert_eq!(guest.host_mac(), Some(host.mac()));
        assert!(!guest.is_host());
        drop(guest);
        drop(host);
        drop(server);
    }
}
