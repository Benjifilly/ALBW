//! rooms, where consoles on different computers meet for local wireless
//! play. a room is a server each member keeps a TCP connection to. it gives
//! every member a MAC address and passes what one sends on to the member it
//! is for, or to all the others. what goes through is the members' own, the
//! room never looks inside.

use std::collections::VecDeque;
use std::io::{Read, Write};
use std::net::{IpAddr, Ipv4Addr, Shutdown, SocketAddr, TcpListener, TcpStream, ToSocketAddrs, UdpSocket};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

pub type Mac = [u8; 6];
/// every member of the room.
pub const BROADCAST: Mac = [0xFF; 6];
/// the port a room listens on unless it is told another.
pub const DEFAULT_PORT: u16 = 24873;
/// rooms and members speaking another version do not meet. 2 carries the
/// players' own messages too, beside the consoles' packets.
const VERSION: u32 = 2;
/// the players' messages kept for the program to take, the oldest dropped.
const COOP_KEPT: usize = 256;
/// the largest message, a beacon or a packet with room to spare.
const LARGEST: usize = 64 * 1024;
/// how long joining waits for the room to answer.
const PATIENCE: Duration = Duration::from_secs(5);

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
        let Ok(beacon) = postcard::from_bytes::<Beacon>(&buffer[..length]) else { continue };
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
    Welcome { mac: Mac, name: String },
    Refused(String),
    Members(Vec<Member>),
    Packet { from: Mac, body: Vec<u8> },
    Coop { from: Mac, body: Vec<u8> },
}

fn write<T: Serialize>(stream: &mut impl Write, message: &T) -> std::io::Result<()> {
    let body = postcard::to_allocvec(message).map_err(std::io::Error::other)?;
    let mut framed = Vec::with_capacity(4 + body.len());
    framed.extend_from_slice(&(body.len() as u32).to_le_bytes());
    framed.extend_from_slice(&body);
    stream.write_all(&framed)
}

fn read<T: DeserializeOwned>(stream: &mut impl Read) -> std::io::Result<T> {
    let mut length = [0u8; 4];
    stream.read_exact(&mut length)?;
    let length = u32::from_le_bytes(length) as usize;
    if length > LARGEST {
        return Err(std::io::Error::other("a message too large for a room"));
    }
    let mut body = vec![0; length];
    stream.read_exact(&mut body)?;
    postcard::from_bytes(&body).map_err(std::io::Error::other)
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
    /// the members, and the stream each is written to through.
    taken: Vec<(Member, Arc<Mutex<TcpStream>>)>,
    /// the last part of the next MAC address handed out.
    next: u32,
}

impl Seats {
    fn members(&self) -> Vec<Member> {
        self.taken.iter().map(|(member, _)| member.clone()).collect()
    }

    /// tells everyone who is in the room.
    fn announce(&self) {
        let members = FromRoom::Members(self.members());
        for (_, stream) in &self.taken {
            if let Ok(mut stream) = stream.lock() {
                let _ = write(&mut *stream, &members);
            }
        }
    }
}

impl Server {
    /// opens a room on port, 0 for any free one, for up to most members.
    pub fn start(port: u16, name: &str, password: &str, most: usize) -> std::io::Result<Server> {
        let listener = TcpListener::bind(("0.0.0.0", port))?;
        let port = listener.local_addr()?.port();
        listener.set_nonblocking(true)?;
        let stop = Arc::new(AtomicBool::new(false));
        let seats = Arc::new(Mutex::new(Seats {
            name: name.to_owned(),
            password: password.to_owned(),
            most: most.max(2),
            taken: Vec::new(),
            next: 1,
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
        Ok(Server { port, stop, seats })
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
        let Ok(mut seats) = self.seats.lock() else { return false };
        let Some(index) = seats.taken.iter().position(|(member, _)| member.mac == mac) else { return false };
        // out of the room at once: on Windows a read waiting on the stream
        // may not end with the stream shut down
        let (member, stream) = seats.taken.remove(index);
        log::info!("{} was shown out of the room", member.nickname);
        if let Ok(stream) = stream.lock() {
            let _ = write(&mut &*stream, &FromRoom::Refused("the host showed you out".into()));
            let _ = stream.shutdown(Shutdown::Both);
        }
        seats.announce();
        true
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Ok(seats) = self.seats.lock() {
            for (_, stream) in &seats.taken {
                if let Ok(stream) = stream.lock() {
                    let _ = stream.shutdown(Shutdown::Both);
                }
            }
        }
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
fn free_nickname(taken: &[(Member, Arc<Mutex<TcpStream>>)], wanted: &str) -> String {
    let wanted = if wanted.trim().is_empty() { "Player" } else { wanted.trim() };
    let used = |name: &str| taken.iter().any(|(member, _)| member.nickname == name);
    if !used(wanted) {
        return wanted.to_owned();
    }
    (2..).map(|n| format!("{wanted} {n}")).find(|name| !used(name)).unwrap_or_default()
}

/// a member's time in the room, from its hello to its leaving.
fn seat(mut stream: TcpStream, address: String, seats: &Mutex<Seats>, stop: &AtomicBool) {
    // on Windows a stream takes the listener's not blocking, and the member
    // would be gone at the first read with nothing to read yet
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_nodelay(true);
    let _ = stream.set_read_timeout(Some(PATIENCE));
    let Ok(ToRoom::Hello { version, nickname, password }) = read(&mut stream) else { return };
    let _ = stream.set_read_timeout(None);
    let Ok(writer) = stream.try_clone() else { return };
    let writer = Arc::new(Mutex::new(writer));
    let (mac, nickname) = {
        let Ok(mut room) = seats.lock() else { return };
        let refusal = if version != VERSION {
            Some("the room is for another version of Zakuro".to_owned())
        } else if !room.password.is_empty() && password != room.password {
            Some("the password is wrong".to_owned())
        } else if room.taken.len() >= room.most {
            Some("the room is full".to_owned())
        } else {
            None
        };
        if let Some(reason) = refusal {
            let _ = write(&mut stream, &FromRoom::Refused(reason));
            return;
        }
        // locally administered addresses, Z and K, then the member's number
        let number = room.next;
        room.next += 1;
        let mac = [0x02, 0x5A, 0x4B, (number >> 16) as u8, (number >> 8) as u8, number as u8];
        let welcome = FromRoom::Welcome { mac, name: room.name.clone() };
        if write(&mut stream, &welcome).is_err() {
            return;
        }
        let nickname = free_nickname(&room.taken, &nickname);
        room.taken.push((Member { nickname: nickname.clone(), mac, game: String::new() }, writer));
        room.announce();
        (mac, nickname)
    };
    log::info!("{nickname} joined the room from {address}");
    while !stop.load(Ordering::Relaxed) {
        let Ok(message) = read::<ToRoom>(&mut stream) else { break };
        let Ok(mut room) = seats.lock() else { break };
        // a member shown out speaks to nobody
        if !room.taken.iter().any(|(member, _)| member.mac == mac) {
            break;
        }
        match message {
            ToRoom::Packet { to, body } => {
                let packet = FromRoom::Packet { from: mac, body };
                for (member, stream) in &room.taken {
                    if member.mac != mac && (to == BROADCAST || member.mac == to) {
                        if let Ok(mut stream) = stream.lock() {
                            let _ = write(&mut *stream, &packet);
                        }
                    }
                }
            }
            ToRoom::Coop(body) => {
                let message = FromRoom::Coop { from: mac, body };
                for (member, stream) in &room.taken {
                    if member.mac != mac {
                        if let Ok(mut stream) = stream.lock() {
                            let _ = write(&mut *stream, &message);
                        }
                    }
                }
            }
            ToRoom::Playing(game) => {
                if let Some((member, _)) = room.taken.iter_mut().find(|(member, _)| member.mac == mac) {
                    member.game = game;
                }
                room.announce();
            }
            ToRoom::Hello { .. } => {}
        }
    }
    if let Ok(mut room) = seats.lock() {
        room.taken.retain(|(member, _)| member.mac != mac);
        room.announce();
    }
    log::info!("{nickname} left the room");
}

/// what the connection to a room and the console's side of it share.
struct Shared {
    mac: Mac,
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
    stream: TcpStream,
    outbox: Sender<ToRoom>,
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
        let mut stream = TcpStream::connect_timeout(&target, PATIENCE).map_err(|error| format!("could not reach {address}, {error}"))?;
        let _ = stream.set_nodelay(true);
        let hello = ToRoom::Hello { version: VERSION, nickname: nickname.to_owned(), password: password.to_owned() };
        write(&mut stream, &hello).map_err(|error| format!("could not greet the room, {error}"))?;
        stream.set_read_timeout(Some(PATIENCE)).map_err(|error| error.to_string())?;
        let (mac, room) = match read::<FromRoom>(&mut stream) {
            Ok(FromRoom::Welcome { mac, name }) => (mac, name),
            Ok(FromRoom::Refused(reason)) => return Err(format!("the room turned you away, {reason}")),
            Ok(_) => return Err("the room answered something else".into()),
            Err(error) => return Err(format!("the room did not answer, {error}")),
        };
        stream.set_read_timeout(None).map_err(|error| error.to_string())?;
        let shared = Arc::new(Shared {
            mac,
            room,
            open: AtomicBool::new(true),
            members: Mutex::new(Vec::new()),
            inbox: Mutex::new(VecDeque::new()),
            coop: Mutex::new(VecDeque::new()),
            farewell: Mutex::new(None),
        });

        // what this side sends goes through a thread of its own, the
        // console never waits on the network
        let (outbox, outgoing) = channel::<ToRoom>();
        let mut writer = stream.try_clone().map_err(|error| error.to_string())?;
        let sending = shared.clone();
        std::thread::Builder::new()
            .name("room sending".into())
            .spawn(move || {
                for message in outgoing {
                    if write(&mut writer, &message).is_err() {
                        sending.open.store(false, Ordering::Relaxed);
                        break;
                    }
                }
            })
            .map_err(|error| error.to_string())?;
        let mut reader = stream.try_clone().map_err(|error| error.to_string())?;
        let receiving = shared.clone();
        std::thread::Builder::new()
            .name("room receiving".into())
            .spawn(move || {
                while let Ok(message) = read::<FromRoom>(&mut reader) {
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
        Ok(Connection { stream, outbox, shared, lan })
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
        let _ = self.outbox.send(ToRoom::Playing(game.to_owned()));
    }

    /// sends a message of the program's own to every other member.
    pub fn send_coop(&self, body: Vec<u8>) {
        let _ = self.outbox.send(ToRoom::Coop(body));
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
        let _ = self.stream.shutdown(Shutdown::Both);
    }
}

/// what the console sends into a room and takes out of it.
#[derive(Clone)]
pub struct Link {
    outbox: Sender<ToRoom>,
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
        let _ = self.outbox.send(ToRoom::Packet { to, body });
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
            let (outbox, outgoing) = channel::<ToRoom>();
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
}
