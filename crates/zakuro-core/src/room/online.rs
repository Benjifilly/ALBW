//! Host-side admission for Internet rooms. The transport must authenticate
//! peers and bind each connection to its own ticket, never to a display name.

mod session;
pub use session::{Control, Event, Session, View};

use std::fmt;
use std::str::FromStr;
use std::time::{Duration, Instant};

const SYMBOLS: &[u8; 32] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";
const GUESTS: usize = 2;
const REQUEST_TIME: Duration = Duration::from_secs(30);

/// A temporary locator. Knowledge of the code never grants access.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Code([u8; 8]);

impl Code {
    pub fn generate() -> Result<Self, getrandom::Error> {
        let mut bytes = [0; 8];
        getrandom::fill(&mut bytes)?;
        Ok(Self(bytes.map(|n| SYMBOLS[usize::from(n & 31)])))
    }

    pub fn as_str(&self) -> &str {
        std::str::from_utf8(&self.0).expect("ASCII room code")
    }
}

impl fmt::Display for Code {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (left, right) = self.as_str().split_at(4);
        write!(f, "{left}-{right}")
    }
}

#[derive(Debug, thiserror::Error)]
#[error("invalid room code")]
pub struct InvalidCode;

impl FromStr for Code {
    type Err = InvalidCode;

    fn from_str(input: &str) -> Result<Self, Self::Err> {
        if input.len() > 32 {
            return Err(InvalidCode);
        }
        let mut chars = input.bytes().filter(|c| !matches!(c, b' ' | b'-'));
        let mut code = [0; 8];
        for byte in &mut code {
            *byte = chars.next().ok_or(InvalidCode)?.to_ascii_uppercase();
            if !SYMBOLS.contains(byte) {
                return Err(InvalidCode);
            }
        }
        if chars.next().is_some() {
            return Err(InvalidCode);
        }
        Ok(Self(code))
    }
}

/// Local connection handle. A late approval or disconnect must not apply
/// to the same player joining again. Never deserialize this from a packet.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Ticket(u128);

#[derive(Debug, PartialEq, Eq)]
pub enum Rejection {
    InvalidInvitation,
    Incompatible,
    AlreadyPresent,
    Full,
    RandomnessUnavailable,
}

struct Guest<Peer> {
    peer: Peer,
    ticket: Ticket,
    pending_since: Option<Instant>,
}

/// Drop the lobby when the host leaves. Expiring or replacing the invitation
/// invalidates pending requests but leaves active connections alone.
pub struct HostLobby<Peer> {
    host: Peer,
    program: u64,
    protocol: u16,
    code: Code,
    expires: Instant,
    guests: Vec<Guest<Peer>>,
}

impl<Peer: Eq> HostLobby<Peer> {
    pub fn new(host: Peer, program: u64, protocol: u16, code: Code, expires: Instant) -> Self {
        Self {
            host,
            program,
            protocol,
            code,
            expires,
            guests: Vec::new(),
        }
    }

    pub fn replace_invitation(&mut self, code: Code, expires: Instant) {
        self.guests.retain(|g| g.pending_since.is_none());
        self.code = code;
        self.expires = expires;
    }

    fn prune(&mut self, now: Instant) {
        self.guests.retain(|g| {
            g.pending_since.is_none_or(|start| {
                now < self.expires && now.saturating_duration_since(start) < REQUEST_TIME
            })
        });
    }

    pub fn request(
        &mut self,
        peer: Peer,
        code: Code,
        program: u64,
        protocol: u16,
        now: Instant,
    ) -> Result<Ticket, Rejection> {
        self.prune(now);
        if code != self.code || now >= self.expires {
            return Err(Rejection::InvalidInvitation);
        }
        if (program, protocol) != (self.program, self.protocol) {
            return Err(Rejection::Incompatible);
        }
        if peer == self.host || self.guests.iter().any(|g| g.peer == peer) {
            return Err(Rejection::AlreadyPresent);
        }
        if self.guests.len() >= GUESTS {
            return Err(Rejection::Full);
        }
        let mut bytes = [0; 16];
        getrandom::fill(&mut bytes).map_err(|_| Rejection::RandomnessUnavailable)?;
        let ticket = Ticket(u128::from_ne_bytes(bytes));
        self.guests.push(Guest {
            peer,
            ticket,
            pending_since: Some(now),
        });
        Ok(ticket)
    }

    /// Only the local host's confirmation should call this.
    pub fn approve(&mut self, ticket: Ticket, now: Instant) -> bool {
        self.prune(now);
        self.guests
            .iter_mut()
            .any(|g| g.ticket == ticket && g.pending_since.take().is_some())
    }

    /// Refusal, cancellation or disconnect.
    pub fn remove(&mut self, ticket: Ticket) {
        self.guests.retain(|g| g.ticket != ticket);
    }

    pub fn admitted(&self, peer: &Peer, ticket: Ticket) -> bool {
        self.guests
            .iter()
            .any(|g| g.ticket == ticket && g.peer == *peer && g.pending_since.is_none())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn setup() -> (HostLobby<u32>, Code, Instant) {
        let start = Instant::now();
        let code = "K7PM-4QTX".parse().unwrap();
        (
            HostLobby::new(1, 42, 17, code, start + Duration::from_secs(60)),
            code,
            start,
        )
    }

    #[test]
    fn code_round_trips_and_rejects_ambiguous_or_malformed_input() {
        let code: Code = " k7pM - 4qtx ".parse().unwrap();
        assert_eq!(code.to_string(), "K7PM-4QTX");
        assert_eq!(code.as_str(), "K7PM4QTX");
        for bad in [
            "",
            "K7PM4QT",
            "K7PM4QTX3",
            "K7PM4QTI",
            "K7PM4QT0",
            "K7PM4QTO",
            "K7PM4QT1",
            "K7PM\n4QTX",
            "K7PM4QT\u{0425}",
            "                          K7PM4QTX",
        ] {
            assert!(bad.parse::<Code>().is_err());
        }
        let generated = Code::generate().unwrap();
        assert!(generated.to_string().parse::<Code>().unwrap() == generated);
    }

    #[test]
    fn admission_requires_the_host_and_the_same_transport_identity() {
        let (mut lobby, code, now) = setup();
        let first = lobby.request(2, code, 42, 17, now).unwrap();
        assert!(!lobby.admitted(&2, first));
        lobby.remove(first);
        let second = lobby.request(2, code, 42, 17, now).unwrap();
        assert!(!lobby.approve(first, now));
        assert!(lobby.approve(second, now));
        assert!(!lobby.approve(second, now));
        assert!(!lobby.admitted(&3, second));
        assert!(!lobby.admitted(&2, first));
        assert!(lobby.admitted(&2, second));
        lobby.remove(second);
        let rejoin = lobby.request(2, code, 42, 17, now).unwrap();
        assert!(!lobby.admitted(&2, second));
        assert!(!lobby.admitted(&2, rejoin));
        lobby.remove(second);
        assert!(lobby.approve(rejoin, now));
    }

    #[test]
    fn incompatible_and_duplicate_requests_do_not_take_a_seat() {
        let (mut lobby, code, now) = setup();
        assert_eq!(
            lobby.request(1, code, 42, 17, now).err(),
            Some(Rejection::AlreadyPresent)
        );
        assert_eq!(
            lobby.request(2, code, 43, 17, now).err(),
            Some(Rejection::Incompatible)
        );
        assert_eq!(
            lobby.request(2, code, 42, 18, now).err(),
            Some(Rejection::Incompatible)
        );
        let a = lobby.request(2, code, 42, 17, now).unwrap();
        assert_eq!(
            lobby.request(2, code, 42, 17, now).err(),
            Some(Rejection::AlreadyPresent)
        );
        let b = lobby.request(3, code, 42, 17, now).unwrap();
        assert!(lobby.approve(a, now));
        assert!(lobby.approve(b, now));
        assert_eq!(
            lobby.request(4, code, 42, 17, now).err(),
            Some(Rejection::Full)
        );
        lobby.remove(a);
        assert!(lobby.request(4, code, 42, 17, now).is_ok());
    }

    #[test]
    fn expired_invitations_and_requests_never_kick_accepted_players() {
        let (mut lobby, code, now) = setup();
        let a = lobby.request(2, code, 42, 17, now).unwrap();
        assert!(lobby.approve(a, now));
        let b = lobby.request(3, code, 42, 17, now).unwrap();
        assert!(!lobby.approve(b, now + REQUEST_TIME));
        let later = now + Duration::from_secs(50);
        let c = lobby.request(4, code, 42, 17, later).unwrap();
        let expired = now + Duration::from_secs(60);
        assert!(!lobby.approve(c, expired));
        assert_eq!(
            lobby.request(4, code, 42, 17, expired).err(),
            Some(Rejection::InvalidInvitation)
        );
        assert!(lobby.admitted(&2, a));
    }

    #[test]
    fn rotating_the_code_and_reopening_the_room_invalidate_old_requests() {
        let (mut lobby, code, now) = setup();
        let pending = lobby.request(2, code, 42, 17, now).unwrap();
        let fresh = "AAAA-2222".parse().unwrap();
        lobby.replace_invitation(fresh, now + REQUEST_TIME);
        assert_eq!(
            lobby.request(2, code, 42, 17, now).err(),
            Some(Rejection::InvalidInvitation)
        );
        assert!(!lobby.approve(pending, now));
        let ticket = lobby.request(2, fresh, 42, 17, now).unwrap();
        assert!(lobby.approve(ticket, now));
        let mut next = HostLobby::new(1, 42, 17, fresh, now + REQUEST_TIME);
        assert!(next.request(2, fresh, 42, 17, now).is_ok());
        assert!(!next.approve(ticket, now));
        assert!(!next.admitted(&2, ticket));
    }
}
