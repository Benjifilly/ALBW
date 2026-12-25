use std::collections::{BTreeMap, VecDeque};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use zakuro_core::room::Mac;

pub const RAVIO_SLOTS: [u8; 9] = [2, 3, 4, 6, 7, 8, 9, 10, 11];
pub const MAX_RUPEES: u16 = 9999;
pub const MAX_SEEN_TX: usize = 1024;
pub const MAX_LAST_TX: usize = 128;
pub const MAX_PENDING_LOCAL: usize = 256;
pub const MAX_TX_RETRIES: u8 = 16;
pub const TX_RETRANSMIT_AFTER: Duration = Duration::from_millis(750);
pub const RESERVATION_TTL: Duration = Duration::from_secs(10);
pub const SNAPSHOT_MAGIC: &[u8; 4] = b"RSN1";
pub const SNAPSHOT_VERSION: u32 = 1;
pub const SNAPSHOT_HEADER_SIZE: usize = 16;
pub const SNAPSHOT_MAX_BYTES: usize = 16 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum RavioItem {
    Slot02,
    Slot03,
    Slot04,
    Slot06,
    Slot07,
    Slot08,
    Slot09,
    Slot0A,
    Slot0B,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RavioGrantInfo {
    pub item: RavioItem,
    pub tier: RavioTier,
    pub paid_shop_grant: bool,
    pub refresh_hud: bool,
}

impl RavioItem {
    pub const ALL: [Self; 9] = [
        Self::Slot02,
        Self::Slot03,
        Self::Slot04,
        Self::Slot06,
        Self::Slot07,
        Self::Slot08,
        Self::Slot09,
        Self::Slot0A,
        Self::Slot0B,
    ];

    pub const fn slot(self) -> u8 {
        match self {
            Self::Slot02 => 0x02,
            Self::Slot03 => 0x03,
            Self::Slot04 => 0x04,
            Self::Slot06 => 0x06,
            Self::Slot07 => 0x07,
            Self::Slot08 => 0x08,
            Self::Slot09 => 0x09,
            Self::Slot0A => 0x0A,
            Self::Slot0B => 0x0B,
        }
    }

    pub const fn index(self) -> usize {
        match self {
            Self::Slot02 => 0,
            Self::Slot03 => 1,
            Self::Slot04 => 2,
            Self::Slot06 => 3,
            Self::Slot07 => 4,
            Self::Slot08 => 5,
            Self::Slot09 => 6,
            Self::Slot0A => 7,
            Self::Slot0B => 8,
        }
    }

    pub const fn from_slot(slot: u8) -> Option<Self> {
        match slot {
            0x02 => Some(Self::Slot02),
            0x03 => Some(Self::Slot03),
            0x04 => Some(Self::Slot04),
            0x06 => Some(Self::Slot06),
            0x07 => Some(Self::Slot07),
            0x08 => Some(Self::Slot08),
            0x09 => Some(Self::Slot09),
            0x0A => Some(Self::Slot0A),
            0x0B => Some(Self::Slot0B),
            _ => None,
        }
    }

    #[allow(dead_code)]
    pub const fn from_index(idx: usize) -> Option<Self> {
        match idx {
            0 => Some(Self::Slot02),
            1 => Some(Self::Slot03),
            2 => Some(Self::Slot04),
            3 => Some(Self::Slot06),
            4 => Some(Self::Slot07),
            5 => Some(Self::Slot08),
            6 => Some(Self::Slot09),
            7 => Some(Self::Slot0A),
            8 => Some(Self::Slot0B),
            _ => None,
        }
    }

    pub const fn rented_grant_id(self) -> u16 {
        match self {
            Self::Slot02 => 0x23,
            Self::Slot03 => 0x26,
            Self::Slot04 => 0x28,
            Self::Slot06 => 0x27,
            Self::Slot07 => 0x21,
            Self::Slot08 => 0x24,
            Self::Slot09 => 0x20,
            Self::Slot0A => 0x22,
            Self::Slot0B => 0x25,
        }
    }

    pub const fn bought_grant_id(self) -> u16 {
        match self {
            Self::Slot02 => 0x0C,
            Self::Slot03 => 0x0F,
            Self::Slot04 => 0x11,
            Self::Slot06 => 0x10,
            Self::Slot07 => 0x0A,
            Self::Slot08 => 0x0D,
            Self::Slot09 => 0x09,
            Self::Slot0A => 0x0B,
            Self::Slot0B => 0x0E,
        }
    }

    pub const fn nice_grant_id(self) -> u16 {
        match self {
            Self::Slot02 => 0x50,
            Self::Slot03 => 0x53,
            Self::Slot04 => 0x55,
            Self::Slot06 => 0x54,
            Self::Slot07 => 0x4E,
            Self::Slot08 => 0x51,
            Self::Slot09 => 0x4D,
            Self::Slot0A => 0x4F,
            Self::Slot0B => 0x52,
        }
    }

    pub const fn from_grant_id(item_id: u16) -> Option<RavioGrantInfo> {
        match item_id {
            0x20 => Some(RavioGrantInfo { item: Self::Slot09, tier: RavioTier::Rented, paid_shop_grant: true, refresh_hud: true }),
            0x21 => Some(RavioGrantInfo { item: Self::Slot07, tier: RavioTier::Rented, paid_shop_grant: true, refresh_hud: true }),
            0x22 => Some(RavioGrantInfo { item: Self::Slot0A, tier: RavioTier::Rented, paid_shop_grant: true, refresh_hud: true }),
            0x23 => Some(RavioGrantInfo { item: Self::Slot02, tier: RavioTier::Rented, paid_shop_grant: true, refresh_hud: true }),
            0x24 => Some(RavioGrantInfo { item: Self::Slot08, tier: RavioTier::Rented, paid_shop_grant: true, refresh_hud: true }),
            0x25 => Some(RavioGrantInfo { item: Self::Slot0B, tier: RavioTier::Rented, paid_shop_grant: true, refresh_hud: true }),
            0x26 => Some(RavioGrantInfo { item: Self::Slot03, tier: RavioTier::Rented, paid_shop_grant: true, refresh_hud: true }),
            0x27 => Some(RavioGrantInfo { item: Self::Slot06, tier: RavioTier::Rented, paid_shop_grant: true, refresh_hud: true }),
            0x28 => Some(RavioGrantInfo { item: Self::Slot04, tier: RavioTier::Rented, paid_shop_grant: true, refresh_hud: true }),
            0x5F => Some(RavioGrantInfo { item: Self::Slot07, tier: RavioTier::Rented, paid_shop_grant: false, refresh_hud: false }),
            0x09 => Some(RavioGrantInfo { item: Self::Slot09, tier: RavioTier::Bought, paid_shop_grant: true, refresh_hud: true }),
            0x0A => Some(RavioGrantInfo { item: Self::Slot07, tier: RavioTier::Bought, paid_shop_grant: true, refresh_hud: true }),
            0x0B => Some(RavioGrantInfo { item: Self::Slot0A, tier: RavioTier::Bought, paid_shop_grant: true, refresh_hud: true }),
            0x0C => Some(RavioGrantInfo { item: Self::Slot02, tier: RavioTier::Bought, paid_shop_grant: true, refresh_hud: true }),
            0x0D => Some(RavioGrantInfo { item: Self::Slot08, tier: RavioTier::Bought, paid_shop_grant: true, refresh_hud: true }),
            0x0E => Some(RavioGrantInfo { item: Self::Slot0B, tier: RavioTier::Bought, paid_shop_grant: true, refresh_hud: true }),
            0x0F => Some(RavioGrantInfo { item: Self::Slot03, tier: RavioTier::Bought, paid_shop_grant: true, refresh_hud: true }),
            0x10 => Some(RavioGrantInfo { item: Self::Slot06, tier: RavioTier::Bought, paid_shop_grant: true, refresh_hud: true }),
            0x11 => Some(RavioGrantInfo { item: Self::Slot04, tier: RavioTier::Bought, paid_shop_grant: true, refresh_hud: true }),
            0x4D => Some(RavioGrantInfo { item: Self::Slot09, tier: RavioTier::Nice, paid_shop_grant: false, refresh_hud: true }),
            0x4E => Some(RavioGrantInfo { item: Self::Slot07, tier: RavioTier::Nice, paid_shop_grant: false, refresh_hud: true }),
            0x4F => Some(RavioGrantInfo { item: Self::Slot0A, tier: RavioTier::Nice, paid_shop_grant: false, refresh_hud: true }),
            0x50 => Some(RavioGrantInfo { item: Self::Slot02, tier: RavioTier::Nice, paid_shop_grant: false, refresh_hud: true }),
            0x51 => Some(RavioGrantInfo { item: Self::Slot08, tier: RavioTier::Nice, paid_shop_grant: false, refresh_hud: true }),
            0x52 => Some(RavioGrantInfo { item: Self::Slot0B, tier: RavioTier::Nice, paid_shop_grant: false, refresh_hud: true }),
            0x53 => Some(RavioGrantInfo { item: Self::Slot03, tier: RavioTier::Nice, paid_shop_grant: false, refresh_hud: true }),
            0x54 => Some(RavioGrantInfo { item: Self::Slot06, tier: RavioTier::Nice, paid_shop_grant: false, refresh_hud: true }),
            0x55 => Some(RavioGrantInfo { item: Self::Slot04, tier: RavioTier::Nice, paid_shop_grant: false, refresh_hud: true }),
            _ => None,
        }
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[repr(u8)]
pub enum RavioTier {
    #[default]
    None = 0,
    Rented = 1,
    Bought = 2,
    Nice = 3,
}

impl RavioTier {
    /// Shared by the standalone reservation ledger and the live room wallet.
    /// The caller checks funds atomically against its single authoritative balance.
    pub fn check_purchase(self, target: Self, price: u16) -> Result<(), RavioRejectReason> {
        if !(1..=MAX_RUPEES).contains(&price) {
            return Err(RavioRejectReason::InvalidAmount);
        }
        if !matches!(target, Self::Rented | Self::Bought) {
            return Err(RavioRejectReason::InvalidTransition { current_tier: self, requested_tier: target });
        }
        if self >= target {
            return Err(RavioRejectReason::AlreadyOwned { current_tier: self });
        }
        Ok(())
    }

    pub const fn as_u8(self) -> u8 {
        self as u8
    }

    pub const fn from_u8(value: u8) -> Option<Self> {
        match value {
            0 => Some(Self::None),
            1 => Some(Self::Rented),
            2 => Some(Self::Bought),
            3 => Some(Self::Nice),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RavioMode {
    Solo,
    Coop,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum RavioAuthority {
    #[default]
    None,
    Host { self_mac: Mac },
    Client { self_mac: Mac, host_mac: Mac },
}

impl RavioAuthority {
    pub const fn mode(self) -> RavioMode {
        match self {
            Self::None => RavioMode::Solo,
            Self::Host { .. } | Self::Client { .. } => RavioMode::Coop,
        }
    }

    pub const fn is_solo(self) -> bool {
        matches!(self, Self::None)
    }

    pub const fn is_host(self) -> bool {
        matches!(self, Self::Host { .. })
    }

    pub const fn host_mac(self) -> Option<Mac> {
        match self {
            Self::Host { self_mac } => Some(self_mac),
            Self::Client { host_mac, .. } => Some(host_mac),
            Self::None => None,
        }
    }

    pub const fn self_mac(self) -> Option<Mac> {
        match self {
            Self::Host { self_mac } | Self::Client { self_mac, .. } => Some(self_mac),
            Self::None => None,
        }
    }
}

pub const fn suppress_reclaim(
    local_alive: bool,
    any_mate_alive: bool,
    living_peer_in_grace: bool,
    in_multiplayer: bool,
) -> bool {
    if !in_multiplayer {
        return false;
    }
    local_alive || any_mate_alive || living_peer_in_grace
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RavioError {
    NotHost,
    SpoofedAuthority { expected: Option<Mac>, got: Mac },
    InvalidRequest,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RavioReservation {
    pub reservation_id: u32,
    pub holder_mac: Mac,
    pub sender_tag: u32,
    pub tx_id: u32,
    pub target_tier: RavioTier,
    pub price: u16,
    pub expires_at: Instant,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct RavioSlotState {
    pub tier: RavioTier,
    pub slot_epoch: u32,
    pub reservation: Option<RavioReservation>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct RavioSlotSnap {
    pub item: RavioItem,
    pub tier: RavioTier,
    pub slot_epoch: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RavioTx {
    Reserve {
        item: RavioItem,
        target_tier: RavioTier,
        price: u16,
    },
    CancelReserve {
        item: RavioItem,
        reservation_id: u32,
    },
    Purchase {
        item: RavioItem,
        target_tier: RavioTier,
        price: u16,
        reservation_id: Option<u32>,
    },
    NiceUpgrade {
        item: RavioItem,
    },
}

impl RavioTx {
    pub const fn item(self) -> RavioItem {
        match self {
            Self::Reserve { item, .. }
            | Self::CancelReserve { item, .. }
            | Self::Purchase { item, .. }
            | Self::NiceUpgrade { item } => item,
        }
    }

    pub const fn sane(self) -> bool {
        match self {
            Self::Reserve { target_tier, price, .. } | Self::Purchase { target_tier, price, .. } => {
                matches!(target_tier, RavioTier::Rented | RavioTier::Bought)
                    && price >= 1
                    && price <= MAX_RUPEES
            }
            Self::CancelReserve { reservation_id, .. } => reservation_id >= 1,
            Self::NiceUpgrade { .. } => true,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct RavioTxEnvelope {
    pub tx_id: u32,
    pub sender_tag: u32,
    pub epoch: u64,
    pub tx: RavioTx,
}

impl RavioTxEnvelope {
    pub const fn sane(&self) -> bool {
        self.tx_id >= 1 && self.sender_tag != 0 && self.epoch >= 1 && self.tx.sane()
    }
}

#[allow(dead_code)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RavioRejectReason {
    InsufficientFunds { available: u16 },
    AlreadyOwned { current_tier: RavioTier },
    ReservedByOther { item: RavioItem },
    ReservationInvalid,
    InvalidTransition { current_tier: RavioTier, requested_tier: RavioTier },
    StaleEpoch,
    InvalidAmount,
    DuplicateTx,
    NotAuthorized,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RavioResyncReason {
    Initial,
    Reconnect,
    HostSavestate,
    StaleEpoch,
    TeamWipe,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RavioMsg {
    Request(RavioTxEnvelope),
    ResyncRequest {
        sender_tag: u32,
        last_seen_epoch: u64,
        last_seen_seq: u64,
    },
    Reserved {
        from_host_epoch: u64,
        seq: u64,
        req_mac: Mac,
        req_sender_tag: u32,
        req_tx_id: u32,
        item: RavioItem,
        target_tier: RavioTier,
        price: u16,
        reservation_id: u32,
        available_balance: u16,
    },
    ReserveCancelled {
        from_host_epoch: u64,
        seq: u64,
        req_mac: Mac,
        req_sender_tag: u32,
        req_tx_id: u32,
        item: RavioItem,
        reservation_id: u32,
        available_balance: u16,
    },
    Commit {
        from_host_epoch: u64,
        seq: u64,
        req_mac: Mac,
        req_sender_tag: u32,
        req_tx_id: u32,
        item: RavioItem,
        new_tier: RavioTier,
        slot_epoch: u32,
        price_paid: u16,
        balance: u16,
    },
    Reject {
        from_host_epoch: u64,
        seq: u64,
        req_mac: Mac,
        req_sender_tag: u32,
        req_tx_id: u32,
        item: RavioItem,
        current_tier: RavioTier,
        slot_epoch: u32,
        reason: RavioRejectReason,
        revoke_item: bool,
        balance: u16,
    },
    TeamWipeReclaim {
        from_host_epoch: u64,
        seq: u64,
        slots: [RavioSlotSnap; 9],
        balance: u16,
    },
    Resync {
        epoch: u64,
        seq: u64,
        balance: u16,
        slots: [RavioSlotSnap; 9],
        reason: RavioResyncReason,
    },
}

fn slots_snap_sane(slots: &[RavioSlotSnap; 9]) -> bool {
    slots.iter().enumerate().all(|(i, s)| s.item == RavioItem::ALL[i])
}

impl RavioMsg {
    pub fn sane(&self, sender: u32) -> bool {
        match *self {
            Self::Request(req) => req.sender_tag == sender && req.sane(),
            Self::ResyncRequest { sender_tag, .. } => sender_tag != 0 && sender_tag == sender,
            Self::Reserved { from_host_epoch, req_sender_tag, req_tx_id, target_tier, price, reservation_id, available_balance, .. } => {
                from_host_epoch != 0
                    && req_sender_tag != 0
                    && req_tx_id != 0
                    && reservation_id != 0
                    && matches!(target_tier, RavioTier::Rented | RavioTier::Bought)
                    && (1..=MAX_RUPEES).contains(&price)
                    && available_balance <= MAX_RUPEES
            }
            Self::ReserveCancelled { from_host_epoch, req_sender_tag, req_tx_id, reservation_id, available_balance, .. } => {
                from_host_epoch != 0
                    && req_sender_tag != 0
                    && req_tx_id != 0
                    && reservation_id != 0
                    && available_balance <= MAX_RUPEES
            }
            Self::Commit { from_host_epoch, req_sender_tag, req_tx_id, new_tier, price_paid, balance, .. } => {
                from_host_epoch != 0
                    && req_sender_tag != 0
                    && req_tx_id != 0
                    && new_tier != RavioTier::None
                    && price_paid <= MAX_RUPEES
                    && balance <= MAX_RUPEES
            }
            Self::Reject { from_host_epoch, req_sender_tag, req_tx_id, balance, reason, .. } => {
                from_host_epoch != 0
                    && req_sender_tag != 0
                    && req_tx_id != 0
                    && balance <= MAX_RUPEES
                    && !matches!(reason, RavioRejectReason::InsufficientFunds { available } if available > MAX_RUPEES)
            }
            Self::TeamWipeReclaim { from_host_epoch, ref slots, balance, .. } => {
                from_host_epoch != 0 && balance <= MAX_RUPEES && slots_snap_sane(slots)
            }
            Self::Resync { epoch, balance, ref slots, .. } => {
                epoch != 0 && balance <= MAX_RUPEES && slots_snap_sane(slots)
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RavioSlotOp {
    SetMonotone { item: RavioItem, tier: RavioTier },
    ReclaimRented { item: RavioItem },
    RevertUnpaid { item: RavioItem, prev_tier: RavioTier },
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct RavioRamReconcilePlan {
    pub op_wallet_delta: i32,
    pub slot_ops: Vec<RavioSlotOp>,
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct RavioApplyPlan {
    pub op_wallet_delta: i32,
    pub slot_ops: Vec<RavioSlotOp>,
    pub outbound: Vec<RavioMsg>,
    pub dropped_stale_pending: usize,
    pub resync_requested: bool,
    pub granted_reservation: Option<(RavioItem, u32)>,
    pub rejected: Option<(u32, RavioRejectReason, bool)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct RavioSnapshot {
    pub epoch: u64,
    pub seq: u64,
    pub balance: u16,
    pub slots: [RavioSlotSnap; 9],
}

pub fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = !0u32;
    for &byte in bytes {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
        }
    }
    !crc
}

impl RavioSnapshot {
    pub fn sane(&self) -> bool {
        self.epoch >= 1 && self.balance <= MAX_RUPEES && slots_snap_sane(&self.slots)
    }

    pub fn encode(&self) -> Option<Vec<u8>> {
        if !self.sane() {
            return None;
        }
        let payload = postcard::to_allocvec(self).ok()?;
        let total = SNAPSHOT_HEADER_SIZE.checked_add(payload.len())?;
        if total > SNAPSHOT_MAX_BYTES {
            return None;
        }
        let mut out = Vec::with_capacity(total);
        out.extend_from_slice(SNAPSHOT_MAGIC);
        out.extend_from_slice(&SNAPSHOT_VERSION.to_le_bytes());
        out.extend_from_slice(&(payload.len() as u32).to_le_bytes());
        out.extend_from_slice(&crc32(&payload).to_le_bytes());
        out.extend_from_slice(&payload);
        Some(out)
    }

    pub fn decode_checked(bytes: &[u8]) -> Result<Self, &'static str> {
        if bytes.len() < SNAPSHOT_HEADER_SIZE || bytes.len() > SNAPSHOT_MAX_BYTES {
            return Err("invalid snapshot length");
        }
        if &bytes[..4] != SNAPSHOT_MAGIC {
            return Err("invalid snapshot magic");
        }
        let version = u32::from_le_bytes(bytes[4..8].try_into().unwrap());
        if version != SNAPSHOT_VERSION {
            return Err("unsupported snapshot version");
        }
        let payload_len = u32::from_le_bytes(bytes[8..12].try_into().unwrap()) as usize;
        let expected_crc = u32::from_le_bytes(bytes[12..16].try_into().unwrap());
        let payload = bytes.get(SNAPSHOT_HEADER_SIZE..).ok_or("missing payload")?;
        if payload.len() != payload_len {
            return Err("payload length mismatch");
        }
        if crc32(payload) != expected_crc {
            return Err("snapshot crc mismatch");
        }
        let snap: Self = postcard::from_bytes(payload).map_err(|_| "snapshot decode failed")?;
        if !snap.sane() {
            return Err("snapshot out of bounds");
        }
        Ok(snap)
    }
}

pub const fn next_rent_epoch(cur: u32) -> u32 {
    if cur % 2 == 0 { cur.saturating_add(1) } else { cur.saturating_add(2) }
}

pub const fn next_wipe_epoch(cur: u32) -> u32 {
    if cur % 2 == 0 { cur.saturating_add(2) } else { cur.saturating_add(1) }
}

pub fn merge_ravio_slot(
    item: RavioItem,
    local_tier: RavioTier,
    local_epoch: u32,
    remote_tier: RavioTier,
    remote_epoch: u32,
) -> (RavioTier, u32, Option<RavioSlotOp>) {
    if remote_tier >= RavioTier::Bought || local_tier >= RavioTier::Bought {
        let next_tier = local_tier.max(remote_tier);
        let next_epoch = local_epoch.max(remote_epoch);
        let op = (next_tier > local_tier).then_some(RavioSlotOp::SetMonotone { item, tier: next_tier });
        return (next_tier, next_epoch, op);
    }
    if remote_epoch > local_epoch {
        let op = match (local_tier, remote_tier) {
            (RavioTier::None, RavioTier::Rented) => Some(RavioSlotOp::SetMonotone { item, tier: RavioTier::Rented }),
            (RavioTier::Rented, RavioTier::None) => Some(RavioSlotOp::ReclaimRented { item }),
            _ => None,
        };
        return (remote_tier, remote_epoch, op);
    }
    if remote_epoch == 0 && local_epoch == 0 && remote_tier == RavioTier::Rented && local_tier == RavioTier::None {
        return (
            RavioTier::Rented,
            1,
            Some(RavioSlotOp::SetMonotone { item, tier: RavioTier::Rented }),
        );
    }
    (local_tier, local_epoch, None)
}

struct LruMap<K: Ord + Clone, V> {
    entries: BTreeMap<K, (V, u64)>,
    tick: u64,
}

impl<K: Ord + Clone, V> Default for LruMap<K, V> {
    fn default() -> Self {
        Self { entries: BTreeMap::new(), tick: 0 }
    }
}

impl<K: Ord + Clone, V> LruMap<K, V> {
    fn next_tick(&mut self) -> u64 {
        self.tick = self.tick.wrapping_add(1);
        self.tick
    }

    fn get_cloned(&mut self, key: &K) -> Option<V>
    where
        V: Clone,
    {
        let tick = self.next_tick();
        let entry = self.entries.get_mut(key)?;
        entry.1 = tick;
        Some(entry.0.clone())
    }

    fn insert(&mut self, key: K, value: V, cap: usize) {
        let tick = self.next_tick();
        self.entries.insert(key, (value, tick));
        while self.entries.len() > cap {
            let Some(oldest) = self
                .entries
                .iter()
                .min_by(|(ka, (_, ta)), (kb, (_, tb))| ta.cmp(tb).then_with(|| ka.cmp(kb)))
                .map(|(k, _)| k.clone())
            else {
                break;
            };
            self.entries.remove(&oldest);
        }
    }

    fn clear(&mut self) {
        self.entries.clear();
    }

    fn len(&self) -> usize {
        self.entries.len()
    }
}

pub struct RavioLedger {
    pub epoch: u64,
    pub seq: u64,
    pub balance: u16,
    pub slots: [RavioSlotState; 9],
    next_reservation_id: u32,
    seen_tx: LruMap<(Mac, u32, u32), RavioMsg>,
    last_tx: LruMap<(Mac, u32), u32>,
}

impl RavioLedger {
    pub fn new(initial_balance: u16) -> Self {
        Self {
            epoch: 1,
            seq: 0,
            balance: initial_balance.min(MAX_RUPEES),
            slots: [RavioSlotState::default(); 9],
            next_reservation_id: 1,
            seen_tx: LruMap::default(),
            last_tx: LruMap::default(),
        }
    }

    pub fn slot(&self, item: RavioItem) -> RavioSlotState {
        self.slots[item.index()]
    }

    pub fn seen_tx_len(&self) -> usize {
        self.seen_tx.len()
    }

    pub fn last_tx_len(&self) -> usize {
        self.last_tx.len()
    }

    pub fn expire_reservations(&mut self, now: Instant) -> usize {
        let mut expired = 0;
        for slot in &mut self.slots {
            if slot.reservation.is_some_and(|r| now >= r.expires_at) {
                slot.reservation = None;
                expired += 1;
            }
        }
        expired
    }

    pub fn on_peer_disconnected(&mut self, mac: Mac) -> usize {
        let mut released = 0;
        for slot in &mut self.slots {
            if slot.reservation.is_some_and(|r| r.holder_mac == mac) {
                slot.reservation = None;
                released += 1;
            }
        }
        released
    }

    pub fn reserved_total(&self) -> u16 {
        self.slots
            .iter()
            .filter_map(|s| s.reservation.map(|r| r.price))
            .fold(0u16, u16::saturating_add)
    }

    pub fn available_balance(&self) -> u16 {
        self.balance.saturating_sub(self.reserved_total())
    }

    fn available_excluding(&self, item: RavioItem) -> u16 {
        let held = self.slots[item.index()].reservation.map_or(0, |r| r.price);
        self.balance.saturating_sub(self.reserved_total().saturating_sub(held))
    }

    pub fn slots_snapshot(&self) -> [RavioSlotSnap; 9] {
        std::array::from_fn(|i| RavioSlotSnap {
            item: RavioItem::ALL[i],
            tier: self.slots[i].tier,
            slot_epoch: self.slots[i].slot_epoch,
        })
    }

    pub fn to_snapshot(&self) -> RavioSnapshot {
        RavioSnapshot {
            epoch: self.epoch,
            seq: self.seq,
            balance: self.balance,
            slots: self.slots_snapshot(),
        }
    }

    pub fn build_resync(&self, reason: RavioResyncReason) -> RavioMsg {
        RavioMsg::Resync {
            epoch: self.epoch,
            seq: self.seq,
            balance: self.balance,
            slots: self.slots_snapshot(),
            reason,
        }
    }

    pub fn handle_resync_request(&self, last_seen_epoch: u64, _last_seen_seq: u64) -> RavioMsg {
        let reason = if last_seen_epoch == 0 {
            RavioResyncReason::Initial
        } else if last_seen_epoch != self.epoch {
            RavioResyncReason::StaleEpoch
        } else {
            RavioResyncReason::Reconnect
        };
        self.build_resync(reason)
    }

    pub fn on_host_savestate_loaded(&mut self) -> RavioMsg {
        self.epoch = self.epoch.saturating_add(1).max(1);
        self.seq = self.seq.saturating_add(1);
        self.seen_tx.clear();
        self.last_tx.clear();
        for slot in &mut self.slots {
            slot.reservation = None;
        }
        self.build_resync(RavioResyncReason::HostSavestate)
    }

    pub fn on_team_wipe(&mut self) -> RavioMsg {
        for slot in &mut self.slots {
            slot.reservation = None;
            if slot.tier == RavioTier::Rented {
                slot.tier = RavioTier::None;
                slot.slot_epoch = next_wipe_epoch(slot.slot_epoch);
            } else if slot.tier == RavioTier::None && slot.slot_epoch % 2 == 1 {
                slot.slot_epoch = next_wipe_epoch(slot.slot_epoch);
            }
        }
        self.seq = self.seq.saturating_add(1);
        RavioMsg::TeamWipeReclaim {
            from_host_epoch: self.epoch,
            seq: self.seq,
            slots: self.slots_snapshot(),
            balance: self.balance,
        }
    }

    pub fn arbitrate(&mut self, from_mac: Mac, req: RavioTxEnvelope, now: Instant) -> Vec<RavioMsg> {
        self.expire_reservations(now);
        let item = req.tx.item();
        let slot_state = self.slots[item.index()];
        if req.tx_id == 0 || req.sender_tag == 0 {
            return vec![RavioMsg::Reject {
                from_host_epoch: self.epoch,
                seq: self.seq,
                req_mac: from_mac,
                req_sender_tag: req.sender_tag,
                req_tx_id: req.tx_id,
                item,
                current_tier: slot_state.tier,
                slot_epoch: slot_state.slot_epoch,
                reason: RavioRejectReason::InvalidAmount,
                revoke_item: matches!(req.tx, RavioTx::Purchase { .. }),
                balance: self.balance,
            }];
        }
        if req.epoch != self.epoch {
            return vec![
                RavioMsg::Reject {
                    from_host_epoch: self.epoch,
                    seq: self.seq,
                    req_mac: from_mac,
                    req_sender_tag: req.sender_tag,
                    req_tx_id: req.tx_id,
                    item,
                    current_tier: slot_state.tier,
                    slot_epoch: slot_state.slot_epoch,
                    reason: RavioRejectReason::StaleEpoch,
                    revoke_item: matches!(req.tx, RavioTx::Purchase { .. }),
                    balance: self.balance,
                },
                self.build_resync(RavioResyncReason::StaleEpoch),
            ];
        }
        let tx_key = (from_mac, req.sender_tag, req.tx_id);
        if let Some(cached) = self.seen_tx.get_cloned(&tx_key) {
            return vec![cached];
        }
        let sender_key = (from_mac, req.sender_tag);
        if self.last_tx.get_cloned(&sender_key).is_some_and(|last| req.tx_id <= last) {
            return vec![RavioMsg::Reject {
                from_host_epoch: self.epoch,
                seq: self.seq,
                req_mac: from_mac,
                req_sender_tag: req.sender_tag,
                req_tx_id: req.tx_id,
                item,
                current_tier: slot_state.tier,
                slot_epoch: slot_state.slot_epoch,
                reason: RavioRejectReason::DuplicateTx,
                revoke_item: false,
                balance: self.balance,
            }];
        }
        self.last_tx.insert(sender_key, req.tx_id, MAX_LAST_TX);
        let outcome = match req.tx {
            RavioTx::Reserve { item, target_tier, price } => {
                self.arbitrate_reserve(from_mac, req, item, target_tier, price, now)
            }
            RavioTx::CancelReserve { item, reservation_id } => {
                self.arbitrate_cancel(from_mac, req, item, reservation_id)
            }
            RavioTx::Purchase { item, target_tier, price, reservation_id } => {
                self.arbitrate_purchase(from_mac, req, item, target_tier, price, reservation_id)
            }
            RavioTx::NiceUpgrade { item } => self.arbitrate_nice_upgrade(from_mac, req, item),
        };
        self.seen_tx.insert(tx_key, outcome, MAX_SEEN_TX);
        vec![outcome]
    }

    fn reject_msg(
        &self,
        from_mac: Mac,
        req: RavioTxEnvelope,
        item: RavioItem,
        reason: RavioRejectReason,
        revoke_item: bool,
    ) -> RavioMsg {
        let slot = self.slots[item.index()];
        RavioMsg::Reject {
            from_host_epoch: self.epoch,
            seq: self.seq,
            req_mac: from_mac,
            req_sender_tag: req.sender_tag,
            req_tx_id: req.tx_id,
            item,
            current_tier: slot.tier,
            slot_epoch: slot.slot_epoch,
            reason,
            revoke_item,
            balance: self.balance,
        }
    }

    fn arbitrate_reserve(
        &mut self,
        from_mac: Mac,
        req: RavioTxEnvelope,
        item: RavioItem,
        target_tier: RavioTier,
        price: u16,
        now: Instant,
    ) -> RavioMsg {
        if price == 0 || price > MAX_RUPEES {
            return self.reject_msg(from_mac, req, item, RavioRejectReason::InvalidAmount, false);
        }
        if !matches!(target_tier, RavioTier::Rented | RavioTier::Bought) {
            let cur = self.slots[item.index()].tier;
            return self.reject_msg(
                from_mac,
                req,
                item,
                RavioRejectReason::InvalidTransition { current_tier: cur, requested_tier: target_tier },
                false,
            );
        }
        let slot = self.slots[item.index()];
        if slot.tier >= target_tier {
            return self.reject_msg(
                from_mac,
                req,
                item,
                RavioRejectReason::AlreadyOwned { current_tier: slot.tier },
                false,
            );
        }
        if let Some(existing) = slot.reservation {
            if existing.holder_mac != from_mac || existing.sender_tag != req.sender_tag {
                return self.reject_msg(from_mac, req, item, RavioRejectReason::ReservedByOther { item }, false);
            }
            let available = self.available_excluding(item);
            if available < price {
                return self.reject_msg(
                    from_mac,
                    req,
                    item,
                    RavioRejectReason::InsufficientFunds { available },
                    false,
                );
            }
            let updated = RavioReservation {
                reservation_id: existing.reservation_id,
                holder_mac: from_mac,
                sender_tag: req.sender_tag,
                tx_id: req.tx_id,
                target_tier,
                price,
                expires_at: now + RESERVATION_TTL,
            };
            self.slots[item.index()].reservation = Some(updated);
            return RavioMsg::Reserved {
                from_host_epoch: self.epoch,
                seq: self.seq,
                req_mac: from_mac,
                req_sender_tag: req.sender_tag,
                req_tx_id: req.tx_id,
                item,
                target_tier,
                price,
                reservation_id: updated.reservation_id,
                available_balance: self.available_balance(),
            };
        }
        let available = self.available_balance();
        if available < price {
            return self.reject_msg(
                from_mac,
                req,
                item,
                RavioRejectReason::InsufficientFunds { available },
                false,
            );
        }
        let reservation_id = self.next_reservation_id;
        self.next_reservation_id = self.next_reservation_id.wrapping_add(1).max(1);
        self.slots[item.index()].reservation = Some(RavioReservation {
            reservation_id,
            holder_mac: from_mac,
            sender_tag: req.sender_tag,
            tx_id: req.tx_id,
            target_tier,
            price,
            expires_at: now + RESERVATION_TTL,
        });
        RavioMsg::Reserved {
            from_host_epoch: self.epoch,
            seq: self.seq,
            req_mac: from_mac,
            req_sender_tag: req.sender_tag,
            req_tx_id: req.tx_id,
            item,
            target_tier,
            price,
            reservation_id,
            available_balance: self.available_balance(),
        }
    }

    fn arbitrate_cancel(
        &mut self,
        from_mac: Mac,
        req: RavioTxEnvelope,
        item: RavioItem,
        reservation_id: u32,
    ) -> RavioMsg {
        let Some(existing) = self.slots[item.index()].reservation else {
            return self.reject_msg(from_mac, req, item, RavioRejectReason::ReservationInvalid, false);
        };
        if existing.reservation_id != reservation_id
            || existing.holder_mac != from_mac
            || existing.sender_tag != req.sender_tag
        {
            return self.reject_msg(from_mac, req, item, RavioRejectReason::ReservationInvalid, false);
        }
        self.slots[item.index()].reservation = None;
        RavioMsg::ReserveCancelled {
            from_host_epoch: self.epoch,
            seq: self.seq,
            req_mac: from_mac,
            req_sender_tag: req.sender_tag,
            req_tx_id: req.tx_id,
            item,
            reservation_id,
            available_balance: self.available_balance(),
        }
    }

    fn arbitrate_purchase(
        &mut self,
        from_mac: Mac,
        req: RavioTxEnvelope,
        item: RavioItem,
        target_tier: RavioTier,
        price: u16,
        reservation_id: Option<u32>,
    ) -> RavioMsg {
        let slot = self.slots[item.index()];
        if let Err(reason) = slot.tier.check_purchase(target_tier, price) {
            let revoke = !matches!(reason, RavioRejectReason::AlreadyOwned { .. });
            return self.reject_msg(from_mac, req, item, reason, revoke);
        }
        let using_own_reservation = match (reservation_id, slot.reservation) {
            (Some(want_id), Some(existing)) => {
                if existing.reservation_id != want_id
                    || existing.holder_mac != from_mac
                    || existing.sender_tag != req.sender_tag
                    || existing.target_tier != target_tier
                    || existing.price != price
                {
                    return self.reject_msg(from_mac, req, item, RavioRejectReason::ReservationInvalid, true);
                }
                true
            }
            (Some(_), None) => {
                return self.reject_msg(from_mac, req, item, RavioRejectReason::ReservationInvalid, true);
            }
            (None, Some(existing)) => {
                if existing.holder_mac != from_mac || existing.sender_tag != req.sender_tag {
                    return self.reject_msg(from_mac, req, item, RavioRejectReason::ReservedByOther { item }, true);
                }
                true
            }
            (None, None) => false,
        };
        let available = if using_own_reservation {
            self.available_excluding(item)
        } else {
            self.available_balance()
        };
        if available < price {
            return self.reject_msg(
                from_mac,
                req,
                item,
                RavioRejectReason::InsufficientFunds { available },
                true,
            );
        }
        self.balance -= price;
        let slot_mut = &mut self.slots[item.index()];
        slot_mut.reservation = None;
        slot_mut.tier = target_tier;
        if target_tier == RavioTier::Rented {
            slot_mut.slot_epoch = next_rent_epoch(slot_mut.slot_epoch);
        }
        let slot_epoch = slot_mut.slot_epoch;
        self.seq = self.seq.saturating_add(1);
        RavioMsg::Commit {
            from_host_epoch: self.epoch,
            seq: self.seq,
            req_mac: from_mac,
            req_sender_tag: req.sender_tag,
            req_tx_id: req.tx_id,
            item,
            new_tier: target_tier,
            slot_epoch,
            price_paid: price,
            balance: self.balance,
        }
    }

    fn arbitrate_nice_upgrade(
        &mut self,
        from_mac: Mac,
        req: RavioTxEnvelope,
        item: RavioItem,
    ) -> RavioMsg {
        let slot = self.slots[item.index()];
        if slot.tier >= RavioTier::Nice {
            return self.reject_msg(
                from_mac,
                req,
                item,
                RavioRejectReason::AlreadyOwned { current_tier: slot.tier },
                false,
            );
        }
        if slot.tier < RavioTier::Bought {
            return self.reject_msg(
                from_mac,
                req,
                item,
                RavioRejectReason::InvalidTransition { current_tier: slot.tier, requested_tier: RavioTier::Nice },
                false,
            );
        }
        let slot_mut = &mut self.slots[item.index()];
        slot_mut.reservation = None;
        slot_mut.tier = RavioTier::Nice;
        let slot_epoch = slot_mut.slot_epoch;
        self.seq = self.seq.saturating_add(1);
        RavioMsg::Commit {
            from_host_epoch: self.epoch,
            seq: self.seq,
            req_mac: from_mac,
            req_sender_tag: req.sender_tag,
            req_tx_id: req.tx_id,
            item,
            new_tier: RavioTier::Nice,
            slot_epoch,
            price_paid: 0,
            balance: self.balance,
        }
    }
}

pub struct RavioHost {
    binding: RavioAuthority,
    pub ledger: RavioLedger,
    host_sender_tag: u32,
    host_next_tx_id: u32,
    pub local_cheat_offset: i32,
    pub pending_host_ram_reconcile: bool,
    pub spoofed_count: u64,
}

impl RavioHost {
    pub fn new(binding: RavioAuthority, initial_balance: u16, host_sender_tag: u32) -> Self {
        Self {
            binding,
            ledger: RavioLedger::new(initial_balance),
            host_sender_tag,
            host_next_tx_id: 1,
            local_cheat_offset: 0,
            pending_host_ram_reconcile: false,
            spoofed_count: 0,
        }
    }

    pub fn binding(&self) -> RavioAuthority {
        self.binding
    }

    #[allow(dead_code)]
    pub fn set_binding(&mut self, binding: RavioAuthority) {
        self.binding = binding;
    }

    pub fn expire_reservations(&mut self, now: Instant) -> usize {
        self.ledger.expire_reservations(now)
    }

    pub fn on_peer_disconnected(&mut self, mac: Mac) -> usize {
        self.ledger.on_peer_disconnected(mac)
    }

    pub fn arbitrate(&mut self, from_mac: Mac, req: RavioTxEnvelope, now: Instant) -> Result<Vec<RavioMsg>, RavioError> {
        if !self.binding.is_host() {
            self.spoofed_count = self.spoofed_count.saturating_add(1);
            log::warn!("ravio: rejected arbitration while not host from {from_mac:02X?}");
            return Err(RavioError::NotHost);
        }
        let msgs = self.ledger.arbitrate(from_mac, req, now);
        if msgs.iter().any(|m| matches!(m, RavioMsg::Commit { .. })) {
            self.pending_host_ram_reconcile = true;
        }
        Ok(msgs)
    }

    pub fn handle_msg(&mut self, from_mac: Mac, msg: RavioMsg, now: Instant) -> Result<Vec<RavioMsg>, RavioError> {
        if !self.binding.is_host() {
            self.spoofed_count = self.spoofed_count.saturating_add(1);
            return Err(RavioError::NotHost);
        }
        match msg {
            RavioMsg::Request(env) => self.arbitrate(from_mac, env, now),
            RavioMsg::ResyncRequest { sender_tag, last_seen_epoch, last_seen_seq } => {
                if sender_tag == 0 {
                    return Err(RavioError::InvalidRequest);
                }
                Ok(vec![self.ledger.handle_resync_request(last_seen_epoch, last_seen_seq)])
            }
            RavioMsg::Reserved { .. }
            | RavioMsg::ReserveCancelled { .. }
            | RavioMsg::Commit { .. }
            | RavioMsg::Reject { .. }
            | RavioMsg::TeamWipeReclaim { .. }
            | RavioMsg::Resync { .. } => {
                self.spoofed_count = self.spoofed_count.saturating_add(1);
                log::warn!("ravio: rejected spoofed authoritative msg sent to host from {from_mac:02X?}");
                Err(RavioError::SpoofedAuthority { expected: self.binding.self_mac(), got: from_mac })
            }
        }
    }

    pub fn build_resync(&self, reason: RavioResyncReason) -> Result<RavioMsg, RavioError> {
        if !self.binding.is_host() {
            return Err(RavioError::NotHost);
        }
        Ok(self.ledger.build_resync(reason))
    }

    pub fn build_snapshot(&self) -> Result<RavioSnapshot, RavioError> {
        if !self.binding.is_host() {
            return Err(RavioError::NotHost);
        }
        Ok(self.ledger.to_snapshot())
    }

    pub fn on_host_savestate_loaded(&mut self) -> Result<RavioMsg, RavioError> {
        if !self.binding.is_host() {
            return Err(RavioError::NotHost);
        }
        self.local_cheat_offset = 0;
        self.pending_host_ram_reconcile = true;
        Ok(self.ledger.on_host_savestate_loaded())
    }

    pub fn on_team_wipe(&mut self) -> Result<RavioMsg, RavioError> {
        if !self.binding.is_host() {
            return Err(RavioError::NotHost);
        }
        self.pending_host_ram_reconcile = true;
        Ok(self.ledger.on_team_wipe())
    }

    pub fn record_local_cheat_delta(&mut self, delta: i32) {
        self.local_cheat_offset = self.local_cheat_offset.saturating_add(delta);
    }

    pub fn on_local_host_tx(&mut self, tx: RavioTx, now: Instant) -> Option<RavioMsg> {
        let RavioAuthority::Host { self_mac } = self.binding else {
            return None;
        };
        if self.host_sender_tag == 0 || !tx.sane() {
            return None;
        }
        let tx_id = self.host_next_tx_id;
        self.host_next_tx_id = self.host_next_tx_id.wrapping_add(1).max(1);
        let env = RavioTxEnvelope {
            tx_id,
            sender_tag: self.host_sender_tag,
            epoch: self.ledger.epoch,
            tx,
        };
        let msg = self.ledger.arbitrate(self_mac, env, now).into_iter().next()?;
        if matches!(msg, RavioMsg::Commit { .. } | RavioMsg::Reject { .. }) {
            self.pending_host_ram_reconcile = true;
        }
        Some(msg)
    }

    pub fn record_nice_upgrade(&mut self, item: RavioItem, now: Instant) -> Option<RavioMsg> {
        self.on_local_host_tx(RavioTx::NiceUpgrade { item }, now)
    }

    pub fn plan_host_ram_reconcile(
        &mut self,
        cur_ram_rupees: u16,
        cur_ram_slots: [RavioTier; 9],
    ) -> RavioRamReconcilePlan {
        let target_rupees = i32::from(self.ledger.balance)
            .saturating_add(self.local_cheat_offset)
            .clamp(0, i32::from(MAX_RUPEES));
        let op_wallet_delta = target_rupees - i32::from(cur_ram_rupees.min(MAX_RUPEES));
        let mut slot_ops = Vec::new();
        for item in RavioItem::ALL {
            let cur = cur_ram_slots[item.index()];
            let want = self.ledger.slots[item.index()].tier;
            if want > cur {
                slot_ops.push(RavioSlotOp::SetMonotone { item, tier: want });
            } else if want < cur {
                if cur == RavioTier::Rented && want == RavioTier::None && self.ledger.slots[item.index()].slot_epoch % 2 == 0 {
                    slot_ops.push(RavioSlotOp::ReclaimRented { item });
                } else {
                    slot_ops.push(RavioSlotOp::RevertUnpaid { item, prev_tier: want });
                }
            }
        }
        self.pending_host_ram_reconcile = false;
        RavioRamReconcilePlan { op_wallet_delta, slot_ops }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PendingRavioTx {
    pub tx_id: u32,
    pub epoch: u64,
    pub tx: RavioTx,
    pub optimistic_delta: i32,
    pub optimistic_tier: Option<RavioTier>,
    pub sent_at: Instant,
    pub retries: u8,
    pub resolved: bool,
}

pub struct RavioClient {
    binding: RavioAuthority,
    sender_tag: u32,
    pub epoch: u64,
    pub last_seq: u64,
    pub committed_balance: u16,
    pub local_cheat_offset: i32,
    pub slots: [RavioSlotState; 9],
    next_tx_id: u32,
    pub pending_local: VecDeque<PendingRavioTx>,
    pub active_reservations: BTreeMap<RavioItem, u32>,
    pub spoofed_count: u64,
}

impl RavioClient {
    pub fn new(binding: RavioAuthority, sender_tag: u32, initial_balance: u16) -> Self {
        Self {
            binding,
            sender_tag,
            epoch: 1,
            last_seq: 0,
            committed_balance: initial_balance.min(MAX_RUPEES),
            local_cheat_offset: 0,
            slots: [RavioSlotState::default(); 9],
            next_tx_id: 1,
            pending_local: VecDeque::new(),
            active_reservations: BTreeMap::new(),
            spoofed_count: 0,
        }
    }

    pub fn new_solo(initial_balance: u16) -> Self {
        Self::new(RavioAuthority::None, 0, initial_balance)
    }

    pub fn binding(&self) -> RavioAuthority {
        self.binding
    }

    #[allow(dead_code)]
    pub fn set_binding(&mut self, binding: RavioAuthority) {
        self.binding = binding;
    }

    pub fn slot(&self, item: RavioItem) -> RavioSlotState {
        self.slots[item.index()]
    }

    pub fn record_local_cheat_delta(&mut self, delta: i32) {
        self.local_cheat_offset = self.local_cheat_offset.saturating_add(delta);
    }

    pub fn target_ram_balance(&self) -> u16 {
        let pending_sum: i32 = self
            .pending_local
            .iter()
            .filter(|tx| tx.epoch == self.epoch && !tx.resolved)
            .fold(0i32, |acc, tx| acc.saturating_add(tx.optimistic_delta));
        i32::from(self.committed_balance)
            .saturating_add(pending_sum)
            .saturating_add(self.local_cheat_offset)
            .clamp(0, i32::from(MAX_RUPEES)) as u16
    }

    pub fn effective_slot_tier(&self, item: RavioItem) -> RavioTier {
        let mut tier = self.slots[item.index()].tier;
        for tx in &self.pending_local {
            if !tx.resolved && tx.epoch == self.epoch && tx.tx.item() == item {
                if let Some(opt) = tx.optimistic_tier {
                    tier = tier.max(opt);
                }
            }
        }
        tier
    }

    fn effective_tiers(&self) -> [RavioTier; 9] {
        std::array::from_fn(|i| self.effective_slot_tier(RavioItem::ALL[i]))
    }

    pub fn request_reserve(
        &mut self,
        item: RavioItem,
        target_tier: RavioTier,
        price: u16,
        now: Instant,
    ) -> Option<RavioMsg> {
        let tx = RavioTx::Reserve { item, target_tier, price };
        self.enqueue_tx(tx, 0, None, now)
    }

    pub fn request_cancel_reserve(
        &mut self,
        item: RavioItem,
        reservation_id: u32,
        now: Instant,
    ) -> Option<RavioMsg> {
        let tx = RavioTx::CancelReserve { item, reservation_id };
        self.enqueue_tx(tx, 0, None, now)
    }

    pub fn request_purchase(
        &mut self,
        item: RavioItem,
        target_tier: RavioTier,
        price: u16,
        reservation_id: Option<u32>,
        optimistic_local: bool,
        now: Instant,
    ) -> Option<RavioMsg> {
        let tx = RavioTx::Purchase { item, target_tier, price, reservation_id };
        let (delta, opt_tier) = if optimistic_local {
            (-i32::from(price), Some(target_tier))
        } else {
            (0, None)
        };
        self.enqueue_tx(tx, delta, opt_tier, now)
    }

    pub fn request_nice_upgrade(&mut self, item: RavioItem, now: Instant) -> Option<RavioMsg> {
        self.enqueue_tx(RavioTx::NiceUpgrade { item }, 0, Some(RavioTier::Nice), now)
    }

    fn enqueue_tx(
        &mut self,
        tx: RavioTx,
        optimistic_delta: i32,
        optimistic_tier: Option<RavioTier>,
        now: Instant,
    ) -> Option<RavioMsg> {
        if !matches!(self.binding, RavioAuthority::Client { .. })
            || self.sender_tag == 0
            || !tx.sane()
            || self.pending_local.len() >= MAX_PENDING_LOCAL
        {
            return None;
        }
        let tx_id = self.next_tx_id;
        self.next_tx_id = self.next_tx_id.wrapping_add(1).max(1);
        let env = RavioTxEnvelope {
            tx_id,
            sender_tag: self.sender_tag,
            epoch: self.epoch,
            tx,
        };
        self.pending_local.push_back(PendingRavioTx {
            tx_id,
            epoch: self.epoch,
            tx,
            optimistic_delta,
            optimistic_tier,
            sent_at: now,
            retries: 0,
            resolved: false,
        });
        Some(RavioMsg::Request(env))
    }

    pub fn on_authoritative_msg(&mut self, from_mac: Mac, msg: RavioMsg) -> Result<RavioApplyPlan, RavioError> {
        let RavioAuthority::Client { self_mac, host_mac } = self.binding else {
            self.spoofed_count = self.spoofed_count.saturating_add(1);
            return Err(RavioError::SpoofedAuthority { expected: self.binding.host_mac(), got: from_mac });
        };
        if from_mac != host_mac {
            self.spoofed_count = self.spoofed_count.saturating_add(1);
            log::warn!("ravio: rejected spoofed authoritative msg from {from_mac:02X?}, expected {host_mac:02X?}");
            return Err(RavioError::SpoofedAuthority { expected: Some(host_mac), got: from_mac });
        }
        let mut plan = RavioApplyPlan::default();
        let prev_target = self.target_ram_balance();
        let prev_tiers = self.effective_tiers();
        let mut reclaimed = [false; 9];

        match msg {
            RavioMsg::Reserved { from_host_epoch, req_mac, req_sender_tag, req_tx_id, item, reservation_id, .. } => {
                if from_host_epoch < self.epoch {
                    return Ok(plan);
                }
                if from_host_epoch > self.epoch {
                    plan.dropped_stale_pending = self.drop_pending_before(from_host_epoch);
                    plan.outbound.push(self.resync_request());
                    plan.resync_requested = true;
                } else if req_mac == self_mac && req_sender_tag == self.sender_tag {
                    self.remove_pending(from_host_epoch, req_tx_id);
                    self.active_reservations.insert(item, reservation_id);
                    plan.granted_reservation = Some((item, reservation_id));
                }
            }
            RavioMsg::ReserveCancelled { from_host_epoch, req_mac, req_sender_tag, req_tx_id, item, reservation_id, .. } => {
                if from_host_epoch < self.epoch {
                    return Ok(plan);
                }
                if from_host_epoch > self.epoch {
                    plan.dropped_stale_pending = self.drop_pending_before(from_host_epoch);
                    plan.outbound.push(self.resync_request());
                    plan.resync_requested = true;
                } else if req_mac == self_mac && req_sender_tag == self.sender_tag {
                    self.remove_pending(from_host_epoch, req_tx_id);
                    if self.active_reservations.get(&item) == Some(&reservation_id) {
                        self.active_reservations.remove(&item);
                    }
                }
            }
            RavioMsg::Commit {
                from_host_epoch,
                seq,
                req_mac,
                req_sender_tag,
                req_tx_id,
                item,
                new_tier,
                slot_epoch,
                price_paid: _,
                balance,
            } => {
                if from_host_epoch < self.epoch || balance > MAX_RUPEES {
                    return Ok(plan);
                }
                if from_host_epoch > self.epoch {
                    plan.dropped_stale_pending = self.drop_pending_before(from_host_epoch);
                    plan.outbound.push(self.resync_request());
                    plan.resync_requested = true;
                } else {
                    let is_own = req_mac == self_mac && req_sender_tag == self.sender_tag;
                    if is_own {
                        self.remove_pending(from_host_epoch, req_tx_id);
                        self.active_reservations.remove(&item);
                    }
                    if self.last_seq != 0 && seq > self.last_seq.saturating_add(1) {
                        plan.outbound.push(self.resync_request());
                        plan.resync_requested = true;
                    } else if seq > self.last_seq {
                        self.committed_balance = balance;
                        self.last_seq = seq;
                        let slot = &mut self.slots[item.index()];
                        let (next_tier, next_epoch, _) = merge_ravio_slot(item, slot.tier, slot.slot_epoch, new_tier, slot_epoch);
                        slot.tier = next_tier;
                        slot.slot_epoch = next_epoch;
                    }
                }
            }
            RavioMsg::Reject {
                from_host_epoch,
                seq,
                req_mac,
                req_sender_tag,
                req_tx_id,
                item,
                current_tier,
                slot_epoch,
                reason,
                revoke_item,
                balance,
            } => {
                if from_host_epoch < self.epoch || balance > MAX_RUPEES {
                    return Ok(plan);
                }
                if from_host_epoch > self.epoch {
                    if req_mac == self_mac && req_sender_tag == self.sender_tag {
                        plan.rejected = Some((req_tx_id, reason, revoke_item));
                    }
                    plan.dropped_stale_pending = self.drop_pending_before(from_host_epoch);
                    plan.outbound.push(self.resync_request());
                    plan.resync_requested = true;
                } else if req_mac == self_mac && req_sender_tag == self.sender_tag {
                    plan.rejected = Some((req_tx_id, reason, revoke_item));
                    if reason == RavioRejectReason::StaleEpoch {
                        plan.dropped_stale_pending = self.drop_pending_before(from_host_epoch);
                        self.remove_pending(from_host_epoch, req_tx_id);
                        plan.outbound.push(self.resync_request());
                        plan.resync_requested = true;
                    } else if self.last_seq != 0 && seq > self.last_seq.saturating_add(1) {
                        self.remove_pending(from_host_epoch, req_tx_id);
                        plan.outbound.push(self.resync_request());
                        plan.resync_requested = true;
                    } else {
                        self.remove_pending(from_host_epoch, req_tx_id);
                        if seq >= self.last_seq {
                            self.committed_balance = balance;
                            self.last_seq = seq;
                            let slot = &mut self.slots[item.index()];
                            let (next_tier, next_epoch, _) = merge_ravio_slot(item, slot.tier, slot.slot_epoch, current_tier, slot_epoch);
                            slot.tier = next_tier;
                            slot.slot_epoch = next_epoch;
                        }
                    }
                }
            }
            RavioMsg::TeamWipeReclaim { from_host_epoch, seq, slots, balance } => {
                if from_host_epoch < self.epoch || balance > MAX_RUPEES || !slots_snap_sane(&slots) {
                    return Ok(plan);
                }
                if from_host_epoch > self.epoch {
                    plan.dropped_stale_pending = self.drop_pending_before(from_host_epoch);
                    plan.outbound.push(self.resync_request());
                    plan.resync_requested = true;
                } else if self.last_seq != 0 && seq > self.last_seq.saturating_add(1) {
                    plan.outbound.push(self.resync_request());
                    plan.resync_requested = true;
                } else if seq > self.last_seq {
                    self.committed_balance = balance;
                    self.last_seq = seq;
                    self.active_reservations.clear();
                    for s in slots {
                        let idx = s.item.index();
                        let slot = &mut self.slots[idx];
                        let (next_tier, next_epoch, op) = merge_ravio_slot(s.item, slot.tier, slot.slot_epoch, s.tier, s.slot_epoch);
                        if matches!(op, Some(RavioSlotOp::ReclaimRented { .. })) {
                            reclaimed[idx] = true;
                        }
                        slot.tier = next_tier;
                        slot.slot_epoch = next_epoch;
                    }
                }
            }
            RavioMsg::Resync { epoch, seq, balance, slots, reason: _ } => {
                if epoch < self.epoch || balance > MAX_RUPEES || !slots_snap_sane(&slots) {
                    return Ok(plan);
                }
                if epoch == self.epoch && seq < self.last_seq {
                    return Ok(plan);
                }
                if epoch > self.epoch {
                    self.active_reservations.clear();
                }
                plan.dropped_stale_pending = self.drop_pending_before(epoch);
                self.epoch = epoch;
                self.last_seq = seq;
                self.committed_balance = balance;
                for s in slots {
                    let idx = s.item.index();
                    let slot = &mut self.slots[idx];
                    let (next_tier, next_epoch, op) = merge_ravio_slot(s.item, slot.tier, slot.slot_epoch, s.tier, s.slot_epoch);
                    if matches!(op, Some(RavioSlotOp::ReclaimRented { .. })) {
                        reclaimed[idx] = true;
                    }
                    slot.tier = next_tier;
                    slot.slot_epoch = next_epoch;
                }
            }
            RavioMsg::Request(_) | RavioMsg::ResyncRequest { .. } => {
                return Err(RavioError::InvalidRequest);
            }
        }

        self.finalize_plan(prev_target, prev_tiers, reclaimed, &mut plan);
        Ok(plan)
    }

    pub fn merge_snapshot(&mut self, bytes: &[u8]) -> Result<RavioApplyPlan, &'static str> {
        let snap = RavioSnapshot::decode_checked(bytes)?;
        let mut plan = RavioApplyPlan::default();
        if snap.epoch < self.epoch || (snap.epoch == self.epoch && snap.seq < self.last_seq) {
            return Ok(plan);
        }
        let prev_target = self.target_ram_balance();
        let prev_tiers = self.effective_tiers();
        if snap.epoch > self.epoch {
            self.active_reservations.clear();
        }
        plan.dropped_stale_pending = self.drop_pending_before(snap.epoch);
        self.epoch = snap.epoch;
        self.last_seq = snap.seq;
        self.committed_balance = snap.balance;
        let mut reclaimed = [false; 9];
        for s in snap.slots {
            let idx = s.item.index();
            let slot = &mut self.slots[idx];
            let (next_tier, next_epoch, op) = merge_ravio_slot(s.item, slot.tier, slot.slot_epoch, s.tier, s.slot_epoch);
            if matches!(op, Some(RavioSlotOp::ReclaimRented { .. })) {
                reclaimed[idx] = true;
            }
            slot.tier = next_tier;
            slot.slot_epoch = next_epoch;
        }
        self.finalize_plan(prev_target, prev_tiers, reclaimed, &mut plan);
        Ok(plan)
    }

    fn finalize_plan(
        &self,
        prev_target: u16,
        prev_tiers: [RavioTier; 9],
        reclaimed: [bool; 9],
        plan: &mut RavioApplyPlan,
    ) {
        plan.op_wallet_delta = i32::from(self.target_ram_balance()) - i32::from(prev_target);
        let next_tiers = self.effective_tiers();
        for item in RavioItem::ALL {
            let i = item.index();
            let prev = prev_tiers[i];
            let next = next_tiers[i];
            if next > prev {
                plan.slot_ops.push(RavioSlotOp::SetMonotone { item, tier: next });
            } else if next < prev {
                if reclaimed[i] && prev == RavioTier::Rented && next == RavioTier::None {
                    plan.slot_ops.push(RavioSlotOp::ReclaimRented { item });
                } else {
                    plan.slot_ops.push(RavioSlotOp::RevertUnpaid { item, prev_tier: next });
                }
            }
        }
    }

    pub fn poll_retransmits(&mut self, now: Instant) -> Vec<RavioMsg> {
        let mut out = Vec::new();
        let before = self.pending_local.len();
        self.pending_local.retain(|tx| {
            tx.retries < MAX_TX_RETRIES || now.saturating_duration_since(tx.sent_at) < TX_RETRANSMIT_AFTER
        });
        if before != self.pending_local.len() {
            out.push(self.resync_request());
        }
        for tx in &mut self.pending_local {
            if tx.resolved || tx.epoch != self.epoch || tx.retries >= MAX_TX_RETRIES {
                continue;
            }
            if now.saturating_duration_since(tx.sent_at) >= TX_RETRANSMIT_AFTER {
                tx.retries += 1;
                tx.sent_at = now;
                out.push(RavioMsg::Request(RavioTxEnvelope {
                    tx_id: tx.tx_id,
                    sender_tag: self.sender_tag,
                    epoch: tx.epoch,
                    tx: tx.tx,
                }));
            }
        }
        out
    }

    pub fn on_reconnect(&mut self, now: Instant) -> Vec<RavioMsg> {
        self.active_reservations.clear();
        let mut out = vec![self.resync_request()];
        for tx in &mut self.pending_local {
            if tx.resolved || tx.epoch != self.epoch || tx.retries >= MAX_TX_RETRIES {
                continue;
            }
            tx.retries += 1;
            tx.sent_at = now;
            out.push(RavioMsg::Request(RavioTxEnvelope {
                tx_id: tx.tx_id,
                sender_tag: self.sender_tag,
                epoch: tx.epoch,
                tx: tx.tx,
            }));
        }
        out
    }

    fn resync_request(&self) -> RavioMsg {
        RavioMsg::ResyncRequest {
            sender_tag: self.sender_tag,
            last_seen_epoch: self.epoch,
            last_seen_seq: self.last_seq,
        }
    }

    fn remove_pending(&mut self, epoch: u64, tx_id: u32) {
        if let Some(pos) = self.pending_local.iter().position(|tx| tx.epoch == epoch && tx.tx_id == tx_id) {
            self.pending_local.remove(pos);
        }
    }

    fn drop_pending_before(&mut self, epoch: u64) -> usize {
        let before = self.pending_local.len();
        self.pending_local.retain(|tx| tx.epoch >= epoch);
        before - self.pending_local.len()
    }
}

pub fn apply_op_wallet_delta(ram_rupees: u16, delta: i32) -> u16 {
    i32::from(ram_rupees.min(MAX_RUPEES))
        .saturating_add(delta)
        .clamp(0, i32::from(MAX_RUPEES)) as u16
}

pub fn apply_slot_ops(ram_slots: &mut [RavioTier; 9], ops: &[RavioSlotOp]) {
    for &op in ops {
        match op {
            RavioSlotOp::SetMonotone { item, tier } => {
                let cur = &mut ram_slots[item.index()];
                if tier > *cur {
                    *cur = tier;
                }
            }
            RavioSlotOp::ReclaimRented { item } => {
                let cur = &mut ram_slots[item.index()];
                if *cur == RavioTier::Rented {
                    *cur = RavioTier::None;
                }
            }
            RavioSlotOp::RevertUnpaid { item, prev_tier } => {
                let cur = &mut ram_slots[item.index()];
                if *cur != RavioTier::Nice && prev_tier < *cur {
                    *cur = prev_tier;
                }
            }
        }
    }
}
