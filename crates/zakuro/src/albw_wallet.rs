use std::collections::{BTreeMap, VecDeque};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use zakuro_core::room::Mac;

pub const MAX_RUPEES: u16 = 9999;
pub const MAX_SEEN_TX: usize = 1024;
pub const MAX_SEEN_DROP_SOURCES: usize = 512;
pub const MAX_SEEN_CHEST_SOURCES: usize = 1024;
#[allow(dead_code)]
pub const MAX_PENDING_LOCAL: usize = 256;
#[allow(dead_code)]
pub const MAX_TX_RETRIES: u8 = 16;
#[allow(dead_code)]
pub const TX_RETRANSMIT_AFTER: Duration = Duration::from_millis(750);

#[allow(dead_code)]
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum AuthorityBinding {
    #[default]
    None,
    Host { self_mac: Mac },
    Client { self_mac: Mac, host_mac: Mac },
}

#[allow(dead_code)]
impl AuthorityBinding {
    pub const fn is_host(&self) -> bool {
        matches!(self, Self::Host { .. })
    }

    pub const fn host_mac(&self) -> Option<Mac> {
        match *self {
            Self::Host { self_mac } => Some(self_mac),
            Self::Client { host_mac, .. } => Some(host_mac),
            Self::None => None,
        }
    }

    pub const fn self_mac(&self) -> Option<Mac> {
        match *self {
            Self::Host { self_mac } | Self::Client { self_mac, .. } => Some(self_mac),
            Self::None => None,
        }
    }
}

#[allow(dead_code)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WalletError {
    NotHost,
    SpoofedAuthority { expected: Option<Mac>, got: Mac },
    InvalidRequest,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum RupeeSource {
    /// A shared spawn has the same origin on every machine. Two drops at
    /// the same spot in a later visit need distinct identities.
    SharedDrop { sender_tag: u32, spawn: u32 },
    Drop {
        course: u8,
        scene: u32,
        origin_x_mm: i32,
        origin_y_mm: i32,
        origin_z_mm: i32,
    },
    Chest {
        course: u8,
        flag_id: u16,
    },
}

impl RupeeSource {
    #[allow(dead_code)]
    pub fn drop_from_pos(course: u8, scene: u32, pos: [f32; 3]) -> Self {
        Self::Drop {
            course,
            scene,
            origin_x_mm: (pos[0] * 1000.0).round() as i32,
            origin_y_mm: (pos[1] * 1000.0).round() as i32,
            origin_z_mm: (pos[2] * 1000.0).round() as i32,
        }
    }
}

#[allow(dead_code)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum WalletTx {
    Deposit { delta: u16, source: Option<RupeeSource> },
    Spend { amount: u16 },
}

#[allow(dead_code)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TxPayload {
    Wallet(WalletTx),
}

#[allow(dead_code)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct TxEnvelope {
    pub tx_id: u32,
    pub sender_tag: u32,
    pub epoch: u64,
    pub payload: TxPayload,
}

impl TxEnvelope {
    #[allow(dead_code)]
    pub fn sane(&self) -> bool {
        self.tx_id >= 1
            && self.sender_tag != 0
            && self.epoch >= 1
            && match self.payload {
                TxPayload::Wallet(WalletTx::Deposit { delta, .. }) => (1..=MAX_RUPEES).contains(&delta),
                TxPayload::Wallet(WalletTx::Spend { amount }) => (1..=MAX_RUPEES).contains(&amount),
            }
    }
}

#[allow(dead_code)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RejectReason {
    InsufficientFunds { available: u16 },
    StaleEpoch,
    InvalidAmount,
    DuplicateTx,
    NotAuthorized,
    RateOrOverflow,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ResyncReason {
    Initial,
    Reconnect,
    HostSavestate,
    StaleEpoch,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum WalletMsg {
    Request(TxEnvelope),
    ResyncRequest {
        sender_tag: u32,
        last_seen_epoch: u64,
        last_seen_seq: u64,
    },
    Commit {
        from_host_epoch: u64,
        seq: u64,
        req_mac: Mac,
        req_sender_tag: u32,
        req_tx_id: u32,
        applied_delta: i32,
        balance: u16,
        duplicate_source: bool,
    },
    Reject {
        from_host_epoch: u64,
        seq: u64,
        req_mac: Mac,
        req_sender_tag: u32,
        req_tx_id: u32,
        reason: RejectReason,
        balance: u16,
    },
    Resync {
        epoch: u64,
        seq: u64,
        balance: u16,
        reason: ResyncReason,
    },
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

    fn contains_touch(&mut self, key: &K) -> bool {
        let tick = self.next_tick();
        let Some(entry) = self.entries.get_mut(key) else {
            return false;
        };
        entry.1 = tick;
        true
    }

    fn insert(&mut self, key: K, value: V, cap: usize) {
        let tick = self.next_tick();
        self.entries.insert(key, (value, tick));
        while self.entries.len() > cap {
            let Some(oldest) = self
                .entries
                .iter()
                .min_by_key(|(k, (_, t))| (*t, *k))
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

    #[cfg(test)]
    fn len(&self) -> usize {
        self.entries.len()
    }
}

#[allow(dead_code)]
pub struct WalletLedger {
    pub epoch: u64,
    pub seq: u64,
    pub balance: u16,
    seen_tx: LruMap<(Mac, u32, u32), WalletMsg>,
    // Both transports deliver in order. Even after an ACK leaves the cache,
    // a delayed retry must never debit the sender again.
    last_tx: LruMap<(Mac, u32), u32>,
    seen_drops: LruMap<RupeeSource, ()>,
    seen_chests: LruMap<RupeeSource, ()>,
}

#[allow(dead_code)]
impl WalletMsg {
    pub fn sane(&self, sender: u32) -> bool {
        match *self {
            Self::Request(req) => req.sender_tag == sender && req.sane(),
            Self::ResyncRequest { sender_tag, .. } => sender_tag != 0 && sender_tag == sender,
            Self::Resync { epoch, balance, .. } => epoch != 0 && balance <= MAX_RUPEES,
            Self::Commit { from_host_epoch, req_sender_tag, req_tx_id, applied_delta, balance, duplicate_source, .. } => {
                from_host_epoch != 0 && req_sender_tag != 0 && req_tx_id != 0
                    && balance <= MAX_RUPEES && applied_delta.unsigned_abs() <= u32::from(MAX_RUPEES)
                    && (!duplicate_source || applied_delta == 0)
            }
            Self::Reject { from_host_epoch, req_sender_tag, req_tx_id, balance, reason, .. } => {
                from_host_epoch != 0 && req_sender_tag != 0 && req_tx_id != 0 && balance <= MAX_RUPEES
                    && !matches!(reason, RejectReason::InsufficientFunds { available } if available > MAX_RUPEES)
            }
        }
    }
}

impl WalletLedger {
    pub fn new(initial_balance: u16) -> Self {
        Self {
            epoch: 1,
            seq: 0,
            balance: initial_balance.min(MAX_RUPEES),
            seen_tx: LruMap::default(),
            last_tx: LruMap::default(),
            seen_drops: LruMap::default(),
            seen_chests: LruMap::default(),
        }
    }

    pub fn arbitrate(&mut self, from_mac: Mac, req: TxEnvelope) -> Vec<WalletMsg> {
        if req.tx_id == 0 || req.sender_tag == 0 {
            return vec![WalletMsg::Reject {
                from_host_epoch: self.epoch,
                seq: self.seq,
                req_mac: from_mac,
                req_sender_tag: req.sender_tag,
                req_tx_id: req.tx_id,
                reason: RejectReason::InvalidAmount,
                balance: self.balance,
            }];
        }
        if req.epoch != self.epoch {
            return vec![
                WalletMsg::Reject {
                    from_host_epoch: self.epoch,
                    seq: self.seq,
                    req_mac: from_mac,
                    req_sender_tag: req.sender_tag,
                    req_tx_id: req.tx_id,
                    reason: RejectReason::StaleEpoch,
                    balance: self.balance,
                },
                self.build_resync(ResyncReason::StaleEpoch),
            ];
        }
        let tx_key = (from_mac, req.sender_tag, req.tx_id);
        if let Some(cached) = self.seen_tx.get_cloned(&tx_key) {
            return vec![cached];
        }
        let sender = (from_mac, req.sender_tag);
        if self.last_tx.get_cloned(&sender).is_some_and(|last| req.tx_id <= last) {
            return vec![WalletMsg::Reject {
                from_host_epoch: self.epoch,
                seq: self.seq,
                req_mac: from_mac,
                req_sender_tag: req.sender_tag,
                req_tx_id: req.tx_id,
                reason: RejectReason::DuplicateTx,
                balance: self.balance,
            }];
        }
        self.last_tx.insert(sender, req.tx_id, 128);
        let outcome = match req.payload {
            TxPayload::Wallet(WalletTx::Deposit { delta, source }) => {
                if delta == 0 || delta > MAX_RUPEES {
                    WalletMsg::Reject {
                        from_host_epoch: self.epoch,
                        seq: self.seq,
                        req_mac: from_mac,
                        req_sender_tag: req.sender_tag,
                        req_tx_id: req.tx_id,
                        reason: RejectReason::InvalidAmount,
                        balance: self.balance,
                    }
                } else if source.is_some_and(|src| self.has_seen_source(&src)) {
                    WalletMsg::Commit {
                        from_host_epoch: self.epoch,
                        seq: self.seq,
                        req_mac: from_mac,
                        req_sender_tag: req.sender_tag,
                        req_tx_id: req.tx_id,
                        applied_delta: 0,
                        balance: self.balance,
                        duplicate_source: true,
                    }
                } else {
                    if let Some(src) = source {
                        self.record_source(src);
                    }
                    let next = self.balance.saturating_add(delta).min(MAX_RUPEES);
                    let applied = i32::from(next) - i32::from(self.balance);
                    self.balance = next;
                    self.seq = self.seq.saturating_add(1);
                    WalletMsg::Commit {
                        from_host_epoch: self.epoch,
                        seq: self.seq,
                        req_mac: from_mac,
                        req_sender_tag: req.sender_tag,
                        req_tx_id: req.tx_id,
                        applied_delta: applied,
                        balance: self.balance,
                        duplicate_source: false,
                    }
                }
            }
            TxPayload::Wallet(WalletTx::Spend { amount }) => {
                if amount == 0 || amount > MAX_RUPEES {
                    WalletMsg::Reject {
                        from_host_epoch: self.epoch,
                        seq: self.seq,
                        req_mac: from_mac,
                        req_sender_tag: req.sender_tag,
                        req_tx_id: req.tx_id,
                        reason: RejectReason::InvalidAmount,
                        balance: self.balance,
                    }
                } else if self.balance < amount {
                    WalletMsg::Reject {
                        from_host_epoch: self.epoch,
                        seq: self.seq,
                        req_mac: from_mac,
                        req_sender_tag: req.sender_tag,
                        req_tx_id: req.tx_id,
                        reason: RejectReason::InsufficientFunds { available: self.balance },
                        balance: self.balance,
                    }
                } else {
                    self.balance -= amount;
                    self.seq = self.seq.saturating_add(1);
                    WalletMsg::Commit {
                        from_host_epoch: self.epoch,
                        seq: self.seq,
                        req_mac: from_mac,
                        req_sender_tag: req.sender_tag,
                        req_tx_id: req.tx_id,
                        applied_delta: -i32::from(amount),
                        balance: self.balance,
                        duplicate_source: false,
                    }
                }
            }
        };
        self.seen_tx.insert(tx_key, outcome, MAX_SEEN_TX);
        vec![outcome]
    }

    pub fn build_resync(&self, reason: ResyncReason) -> WalletMsg {
        WalletMsg::Resync {
            epoch: self.epoch,
            seq: self.seq,
            balance: self.balance,
            reason,
        }
    }

    pub fn handle_resync_request(&self, last_seen_epoch: u64, _last_seen_seq: u64) -> WalletMsg {
        let reason = if last_seen_epoch == 0 {
            ResyncReason::Initial
        } else if last_seen_epoch != self.epoch {
            ResyncReason::StaleEpoch
        } else {
            ResyncReason::Reconnect
        };
        self.build_resync(reason)
    }

    pub fn on_host_savestate_loaded(&mut self) -> WalletMsg {
        self.epoch = self.epoch.saturating_add(1).max(1);
        self.seq = self.seq.saturating_add(1);
        self.seen_tx.clear();
        self.last_tx.clear();
        self.build_resync(ResyncReason::HostSavestate)
    }

    fn has_seen_source(&mut self, source: &RupeeSource) -> bool {
        match source {
            RupeeSource::SharedDrop { .. } | RupeeSource::Drop { .. } => self.seen_drops.contains_touch(source),
            RupeeSource::Chest { .. } => self.seen_chests.contains_touch(source),
        }
    }

    fn record_source(&mut self, source: RupeeSource) {
        match source {
            RupeeSource::SharedDrop { .. } | RupeeSource::Drop { .. } => self.seen_drops.insert(source, (), MAX_SEEN_DROP_SOURCES),
            RupeeSource::Chest { .. } => self.seen_chests.insert(source, (), MAX_SEEN_CHEST_SOURCES),
        }
    }
}

#[allow(dead_code)]
pub struct WalletHost {
    binding: AuthorityBinding,
    pub ledger: WalletLedger,
    host_sender_tag: u32,
    host_next_tx_id: u32,
    pub local_cheat_offset: i32,
    pub pending_host_ram_reconcile: bool,
    pub spoofed_count: u64,
}

#[allow(dead_code)]
impl WalletHost {
    pub fn new(binding: AuthorityBinding, initial_balance: u16, host_sender_tag: u32) -> Self {
        Self {
            binding,
            ledger: WalletLedger::new(initial_balance),
            host_sender_tag,
            host_next_tx_id: 1,
            local_cheat_offset: 0,
            pending_host_ram_reconcile: false,
            spoofed_count: 0,
        }
    }

    pub fn binding(&self) -> AuthorityBinding {
        self.binding
    }

    pub fn set_binding(&mut self, binding: AuthorityBinding) {
        self.binding = binding;
    }

    pub fn arbitrate(&mut self, from_mac: Mac, req: TxEnvelope) -> Result<Vec<WalletMsg>, WalletError> {
        if !self.binding.is_host() {
            self.spoofed_count = self.spoofed_count.saturating_add(1);
            log::warn!("wallet: rejected arbitration attempt while not host from {from_mac:02X?}");
            return Err(WalletError::NotHost);
        }
        let msgs = self.ledger.arbitrate(from_mac, req);
        if msgs.iter().any(|m| matches!(m, WalletMsg::Commit { duplicate_source: false, .. })) {
            self.pending_host_ram_reconcile = true;
        }
        Ok(msgs)
    }

    pub fn handle_msg(&mut self, from_mac: Mac, msg: WalletMsg) -> Result<Vec<WalletMsg>, WalletError> {
        if !self.binding.is_host() {
            self.spoofed_count = self.spoofed_count.saturating_add(1);
            return Err(WalletError::NotHost);
        }
        match msg {
            WalletMsg::Request(env) => self.arbitrate(from_mac, env),
            WalletMsg::ResyncRequest { sender_tag, last_seen_epoch, last_seen_seq } => {
                if sender_tag == 0 {
                    return Err(WalletError::InvalidRequest);
                }
                Ok(vec![self.ledger.handle_resync_request(last_seen_epoch, last_seen_seq)])
            }
            WalletMsg::Commit { .. } | WalletMsg::Reject { .. } | WalletMsg::Resync { .. } => {
                self.spoofed_count = self.spoofed_count.saturating_add(1);
                log::warn!("wallet: rejected spoofed authoritative message sent to host from {from_mac:02X?}");
                Err(WalletError::SpoofedAuthority { expected: self.binding.self_mac(), got: from_mac })
            }
        }
    }

    pub fn build_resync(&self, reason: ResyncReason) -> Result<WalletMsg, WalletError> {
        if !self.binding.is_host() {
            return Err(WalletError::NotHost);
        }
        Ok(self.ledger.build_resync(reason))
    }

    pub fn rebind_sender(&mut self, tag: u32) {
        self.host_sender_tag = tag;
    }

    pub fn on_host_savestate_loaded(&mut self) -> Result<WalletMsg, WalletError> {
        if !self.binding.is_host() {
            return Err(WalletError::NotHost);
        }
        self.local_cheat_offset = 0;
        self.pending_host_ram_reconcile = true;
        Ok(self.ledger.on_host_savestate_loaded())
    }

    pub fn record_local_cheat_delta(&mut self, delta: i32) {
        self.local_cheat_offset = self.local_cheat_offset.saturating_add(delta);
    }

    pub fn on_local_host_wallet_delta(&mut self, delta: i32, source: Option<RupeeSource>) -> Option<WalletMsg> {
        let AuthorityBinding::Host { self_mac } = self.binding else {
            return None;
        };
        if delta == 0 || delta.abs() > i32::from(MAX_RUPEES) || self.host_sender_tag == 0 {
            return None;
        }
        let tx_id = self.host_next_tx_id;
        self.host_next_tx_id = self.host_next_tx_id.wrapping_add(1).max(1);
        let wallet_tx = if delta > 0 {
            WalletTx::Deposit { delta: delta as u16, source }
        } else {
            WalletTx::Spend { amount: (-delta) as u16 }
        };
        let env = TxEnvelope {
            tx_id,
            sender_tag: self.host_sender_tag,
            epoch: self.ledger.epoch,
            payload: TxPayload::Wallet(wallet_tx),
        };
        let msg = self.ledger.arbitrate(self_mac, env).into_iter().next()?;
        match msg {
            WalletMsg::Commit { applied_delta, .. } if applied_delta != delta => {
                self.pending_host_ram_reconcile = true;
            }
            WalletMsg::Reject { .. } => {
                self.pending_host_ram_reconcile = true;
            }
            _ => {}
        }
        Some(msg)
    }

    pub fn plan_host_ram_reconcile(&mut self, cur_ram_rupees: u16) -> i32 {
        let target = i32::from(self.ledger.balance)
            .saturating_add(self.local_cheat_offset)
            .clamp(0, i32::from(MAX_RUPEES));
        self.pending_host_ram_reconcile = false;
        target - i32::from(cur_ram_rupees.min(MAX_RUPEES))
    }
}

#[allow(dead_code)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PendingWalletTx {
    pub tx_id: u32,
    pub epoch: u64,
    pub optimistic_delta: i32,
    pub source: Option<RupeeSource>,
    pub payload: TxPayload,
    pub sent_at: Instant,
    pub retries: u8,
    pub resolved: bool,
}

#[allow(dead_code)]
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct WalletApplyPlan {
    pub op_wallet_delta: i32,
    pub outbound: Vec<WalletMsg>,
    pub dropped_stale_pending: usize,
    pub resync_requested: bool,
}

#[allow(dead_code)]
pub struct WalletClient {
    binding: AuthorityBinding,
    sender_tag: u32,
    pub epoch: u64,
    pub last_seq: u64,
    pub committed_balance: u16,
    pub local_cheat_offset: i32,
    next_tx_id: u32,
    pub pending_local: VecDeque<PendingWalletTx>,
    pub spoofed_count: u64,
}

#[allow(dead_code)]
impl WalletClient {
    pub fn new(binding: AuthorityBinding, sender_tag: u32, initial_balance: u16) -> Self {
        Self {
            binding,
            sender_tag,
            epoch: 1,
            last_seq: 0,
            committed_balance: initial_balance.min(MAX_RUPEES),
            local_cheat_offset: 0,
            next_tx_id: 1,
            pending_local: VecDeque::new(),
            spoofed_count: 0,
        }
    }

    pub fn binding(&self) -> AuthorityBinding {
        self.binding
    }

    pub fn set_binding(&mut self, binding: AuthorityBinding) {
        self.binding = binding;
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

    pub fn record_gameplay_delta(&mut self, delta: i32, source: Option<RupeeSource>, now: Instant) -> Option<WalletMsg> {
        if !matches!(self.binding, AuthorityBinding::Client { .. })
            || self.sender_tag == 0
            || delta == 0
            || delta.abs() > i32::from(MAX_RUPEES)
            || self.pending_local.len() >= MAX_PENDING_LOCAL
        {
            return None;
        }
        let tx_id = self.next_tx_id;
        self.next_tx_id = self.next_tx_id.wrapping_add(1).max(1);
        let payload = TxPayload::Wallet(if delta > 0 {
            WalletTx::Deposit { delta: delta as u16, source }
        } else {
            WalletTx::Spend { amount: (-delta) as u16 }
        });
        let env = TxEnvelope {
            tx_id,
            sender_tag: self.sender_tag,
            epoch: self.epoch,
            payload,
        };
        self.pending_local.push_back(PendingWalletTx {
            tx_id,
            epoch: self.epoch,
            optimistic_delta: delta,
            source,
            payload,
            sent_at: now,
            retries: 0,
            resolved: false,
        });
        Some(WalletMsg::Request(env))
    }

    pub fn on_authoritative_msg(&mut self, from_mac: Mac, msg: WalletMsg) -> Result<WalletApplyPlan, WalletError> {
        let AuthorityBinding::Client { self_mac, host_mac } = self.binding else {
            self.spoofed_count = self.spoofed_count.saturating_add(1);
            return Err(WalletError::SpoofedAuthority { expected: self.binding.host_mac(), got: from_mac });
        };
        if from_mac != host_mac {
            self.spoofed_count = self.spoofed_count.saturating_add(1);
            log::warn!("wallet: rejected spoofed authoritative msg from {from_mac:02X?}, expected {host_mac:02X?}");
            return Err(WalletError::SpoofedAuthority { expected: Some(host_mac), got: from_mac });
        }
        let mut plan = WalletApplyPlan::default();
        let prev_target = self.target_ram_balance();
        match msg {
            WalletMsg::Commit {
                from_host_epoch,
                seq,
                req_mac,
                req_sender_tag,
                req_tx_id,
                applied_delta: _,
                balance,
                duplicate_source,
            } => {
                if from_host_epoch < self.epoch || balance > MAX_RUPEES {
                    return Ok(plan);
                }
                if from_host_epoch > self.epoch {
                    plan.dropped_stale_pending = self.drop_pending_before(from_host_epoch);
                    plan.outbound.push(self.resync_request());
                    plan.resync_requested = true;
                    plan.op_wallet_delta = i32::from(self.target_ram_balance()) - i32::from(prev_target);
                    return Ok(plan);
                }
                let is_own = req_mac == self_mac && req_sender_tag == self.sender_tag;
                if is_own {
                    self.remove_pending(from_host_epoch, req_tx_id);
                }
                if !duplicate_source && self.last_seq != 0 && seq > self.last_seq.saturating_add(1) {
                    plan.outbound.push(self.resync_request());
                    plan.resync_requested = true;
                    plan.op_wallet_delta = i32::from(self.target_ram_balance()) - i32::from(prev_target);
                    return Ok(plan);
                }
                if !duplicate_source && seq <= self.last_seq {
                    plan.op_wallet_delta = i32::from(self.target_ram_balance()) - i32::from(prev_target);
                    return Ok(plan);
                }
                if duplicate_source && seq < self.last_seq {
                    plan.op_wallet_delta = i32::from(self.target_ram_balance()) - i32::from(prev_target);
                    return Ok(plan);
                }
                self.committed_balance = balance;
                if !duplicate_source {
                    self.last_seq = seq;
                }
            }
            WalletMsg::Reject {
                from_host_epoch,
                seq,
                req_mac,
                req_sender_tag,
                req_tx_id,
                reason,
                balance,
            } => {
                if from_host_epoch < self.epoch || balance > MAX_RUPEES {
                    return Ok(plan);
                }
                if from_host_epoch > self.epoch {
                    plan.dropped_stale_pending = self.drop_pending_before(from_host_epoch);
                    plan.outbound.push(self.resync_request());
                    plan.resync_requested = true;
                    plan.op_wallet_delta = i32::from(self.target_ram_balance()) - i32::from(prev_target);
                    return Ok(plan);
                }
                if req_mac != self_mac || req_sender_tag != self.sender_tag {
                    return Ok(plan);
                }
                if reason == RejectReason::StaleEpoch {
                    plan.dropped_stale_pending = self.drop_pending_before(from_host_epoch);
                    self.remove_pending(from_host_epoch, req_tx_id);
                    plan.outbound.push(self.resync_request());
                    plan.resync_requested = true;
                } else if self.last_seq != 0 && seq > self.last_seq.saturating_add(1) {
                    self.remove_pending(from_host_epoch, req_tx_id);
                    plan.outbound.push(self.resync_request());
                    plan.resync_requested = true;
                    plan.op_wallet_delta = i32::from(self.target_ram_balance()) - i32::from(prev_target);
                    return Ok(plan);
                } else {
                    self.remove_pending(from_host_epoch, req_tx_id);
                    if seq >= self.last_seq {
                        self.committed_balance = balance;
                        self.last_seq = seq;
                    }
                }
            }
            WalletMsg::Resync { epoch, seq, balance, .. } => {
                if epoch < self.epoch || balance > MAX_RUPEES {
                    return Ok(plan);
                }
                if epoch == self.epoch && seq < self.last_seq {
                    return Ok(plan);
                }
                plan.dropped_stale_pending = self.drop_pending_before(epoch);
                self.epoch = epoch;
                self.last_seq = seq;
                self.committed_balance = balance;
            }
            WalletMsg::Request(_) | WalletMsg::ResyncRequest { .. } => {
                return Err(WalletError::InvalidRequest);
            }
        }
        plan.op_wallet_delta = i32::from(self.target_ram_balance()) - i32::from(prev_target);
        Ok(plan)
    }

    pub fn plan_resync_ram_correction(&self, observed_ram_rupees: u16) -> i32 {
        i32::from(self.target_ram_balance()) - i32::from(observed_ram_rupees.min(MAX_RUPEES))
    }

    pub fn poll_retransmits(&mut self, now: Instant) -> Vec<WalletMsg> {
        let mut out = Vec::new();
        // A final lost ACK must not leave the optimistic balance on screen
        // forever. Ask for the host's current balance after the retry window.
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
                out.push(WalletMsg::Request(TxEnvelope {
                    tx_id: tx.tx_id,
                    sender_tag: self.sender_tag,
                    epoch: tx.epoch,
                    payload: tx.payload,
                }));
            }
        }
        out
    }

    pub fn on_reconnect(&mut self, now: Instant) -> Vec<WalletMsg> {
        let mut out = vec![self.resync_request()];
        for tx in &mut self.pending_local {
            if tx.resolved || tx.epoch != self.epoch || tx.retries >= MAX_TX_RETRIES {
                continue;
            }
            tx.retries += 1;
            tx.sent_at = now;
            out.push(WalletMsg::Request(TxEnvelope {
                tx_id: tx.tx_id,
                sender_tag: self.sender_tag,
                epoch: tx.epoch,
                payload: tx.payload,
            }));
        }
        out
    }

    pub fn resync_request(&self) -> WalletMsg {
        WalletMsg::ResyncRequest {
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

#[allow(dead_code)]
pub fn apply_op_wallet_delta(ram_rupees: u16, delta: i32) -> u16 {
    i32::from(ram_rupees.min(MAX_RUPEES))
        .saturating_add(delta)
        .clamp(0, i32::from(MAX_RUPEES)) as u16
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOST_MAC: Mac = [0x02, 0x5A, 0x4B, 0, 0, 1];
    const MAC_A: Mac = [0x02, 0x5A, 0x4B, 0, 0, 2];
    const MAC_B: Mac = [0x02, 0x5A, 0x4B, 0, 0, 3];

    fn host(bal: u16) -> WalletHost {
        WalletHost::new(AuthorityBinding::Host { self_mac: HOST_MAC }, bal, 10)
    }

    fn client(mac: Mac, tag: u32, bal: u16) -> WalletClient {
        WalletClient::new(AuthorityBinding::Client { self_mac: mac, host_mac: HOST_MAC }, tag, bal)
    }

    #[test]
    fn concurrent_double_spend_300_plus_300_on_500_clients_converge_at_200() {
        let now = Instant::now();
        let mut h = host(500);
        let mut a = client(MAC_A, 20, 500);
        let mut b = client(MAC_B, 30, 500);

        let mut ram_a = apply_op_wallet_delta(500, -300);
        let req_a = a.record_gameplay_delta(-300, None, now).unwrap();
        let mut ram_b = apply_op_wallet_delta(500, -300);
        let req_b = b.record_gameplay_delta(-300, None, now).unwrap();

        let out_a = h.handle_msg(MAC_A, req_a).unwrap();
        assert!(matches!(out_a.as_slice(), [WalletMsg::Commit { applied_delta: -300, balance: 200, .. }]));
        for msg in &out_a {
            let pa = a.on_authoritative_msg(HOST_MAC, *msg).unwrap();
            ram_a = apply_op_wallet_delta(ram_a, pa.op_wallet_delta);
            let pb = b.on_authoritative_msg(HOST_MAC, *msg).unwrap();
            ram_b = apply_op_wallet_delta(ram_b, pb.op_wallet_delta);
        }

        let out_b = h.handle_msg(MAC_B, req_b).unwrap();
        assert!(matches!(out_b.as_slice(), [WalletMsg::Reject { reason: RejectReason::InsufficientFunds { available: 200 }, balance: 200, .. }]));
        for msg in &out_b {
            let pa = a.on_authoritative_msg(HOST_MAC, *msg).unwrap();
            ram_a = apply_op_wallet_delta(ram_a, pa.op_wallet_delta);
            let pb = b.on_authoritative_msg(HOST_MAC, *msg).unwrap();
            ram_b = apply_op_wallet_delta(ram_b, pb.op_wallet_delta);
        }

        assert_eq!((h.ledger.balance, ram_a, ram_b), (200, 200, 200));
        assert!(a.pending_local.is_empty() && b.pending_local.is_empty());
    }

    #[test]
    fn concurrent_double_spend_host_and_client_on_500_converges_at_200() {
        let now = Instant::now();
        let mut h = host(500);
        let mut a = client(MAC_A, 20, 500);

        let mut ram_h = apply_op_wallet_delta(500, -300);
        let msg_h = h.on_local_host_wallet_delta(-300, None).unwrap();
        assert!(matches!(msg_h, WalletMsg::Commit { applied_delta: -300, balance: 200, .. }));

        let mut ram_a = apply_op_wallet_delta(500, -300);
        let req_a = a.record_gameplay_delta(-300, None, now).unwrap();

        let pa = a.on_authoritative_msg(HOST_MAC, msg_h).unwrap();
        ram_a = apply_op_wallet_delta(ram_a, pa.op_wallet_delta);

        let out_a = h.handle_msg(MAC_A, req_a).unwrap();
        assert!(matches!(out_a.as_slice(), [WalletMsg::Reject { reason: RejectReason::InsufficientFunds { available: 200 }, balance: 200, .. }]));
        let pa = a.on_authoritative_msg(HOST_MAC, out_a[0]).unwrap();
        ram_a = apply_op_wallet_delta(ram_a, pa.op_wallet_delta);
        ram_h = apply_op_wallet_delta(ram_h, h.plan_host_ram_reconcile(ram_h));

        assert_eq!((h.ledger.balance, ram_h, ram_a), (200, 200, 200));
    }

    #[test]
    fn three_player_deposits_and_spends_near_clamps_converge_without_drift() {
        let now = Instant::now();
        let mut h = host(9950);
        let mut a = client(MAC_A, 20, 9950);
        let mut b = client(MAC_B, 30, 9950);

        let mut ram_a = apply_op_wallet_delta(9950, 100);
        let req_a = a.record_gameplay_delta(100, None, now).unwrap();
        let mut ram_b = apply_op_wallet_delta(9950, -200);
        let req_b = b.record_gameplay_delta(-200, None, now).unwrap();
        let mut ram_h = apply_op_wallet_delta(9950, 80);
        let msg_h = h.on_local_host_wallet_delta(80, None).unwrap();

        let out_b = h.handle_msg(MAC_B, req_b).unwrap();
        let out_a = h.handle_msg(MAC_A, req_a).unwrap();
        for msg in [msg_h].into_iter().chain(out_b).chain(out_a) {
            ram_a = apply_op_wallet_delta(ram_a, a.on_authoritative_msg(HOST_MAC, msg).unwrap().op_wallet_delta);
            ram_b = apply_op_wallet_delta(ram_b, b.on_authoritative_msg(HOST_MAC, msg).unwrap().op_wallet_delta);
        }
        ram_h = apply_op_wallet_delta(ram_h, h.plan_host_ram_reconcile(ram_h));

        assert_eq!(h.ledger.balance, 9899);
        assert_eq!((ram_h, ram_a, ram_b), (9899, 9899, 9899));
    }

    #[test]
    fn duplicate_tx_replays_cached_outcome_and_forged_sender_tag_does_not_collide() {
        let mut h = host(500);
        let env_a = TxEnvelope { tx_id: 1, sender_tag: 77, epoch: 1, payload: TxPayload::Wallet(WalletTx::Spend { amount: 100 }) };
        let first = h.handle_msg(MAC_A, WalletMsg::Request(env_a)).unwrap();
        let replay = h.handle_msg(MAC_A, WalletMsg::Request(env_a)).unwrap();
        assert_eq!(first, replay);
        assert_eq!((h.ledger.balance, h.ledger.seq), (400, 1));

        let forged = h.handle_msg(MAC_B, WalletMsg::Request(env_a)).unwrap();
        assert!(matches!(forged.as_slice(), [WalletMsg::Commit { req_mac: MAC_B, applied_delta: -100, balance: 300, seq: 2, .. }]));
    }

    #[test]
    fn duplicate_drop_and_chest_sources_are_credited_once() {
        let now = Instant::now();
        let mut h = host(100);
        let mut a = client(MAC_A, 20, 100);
        let mut b = client(MAC_B, 30, 100);
        let drop_src = RupeeSource::drop_from_pos(0, 1, [12.345, 0.0, -4.5]);
        let chest_src = RupeeSource::Chest { course: 9, flag_id: 14 };

        let mut ram_a = apply_op_wallet_delta(100, 20);
        let req_a = a.record_gameplay_delta(20, Some(drop_src), now).unwrap();
        let mut ram_b = apply_op_wallet_delta(100, 20);
        let req_b = b.record_gameplay_delta(20, Some(drop_src), now).unwrap();

        let out_a = h.handle_msg(MAC_A, req_a).unwrap();
        let out_b = h.handle_msg(MAC_B, req_b).unwrap();
        assert!(matches!(out_a[0], WalletMsg::Commit { applied_delta: 20, balance: 120, duplicate_source: false, .. }));
        assert!(matches!(out_b[0], WalletMsg::Commit { applied_delta: 0, balance: 120, duplicate_source: true, .. }));
        for msg in out_a.into_iter().chain(out_b) {
            ram_a = apply_op_wallet_delta(ram_a, a.on_authoritative_msg(HOST_MAC, msg).unwrap().op_wallet_delta);
            ram_b = apply_op_wallet_delta(ram_b, b.on_authoritative_msg(HOST_MAC, msg).unwrap().op_wallet_delta);
        }
        assert_eq!((h.ledger.balance, ram_a, ram_b), (120, 120, 120));

        let c_a = a.record_gameplay_delta(100, Some(chest_src), now).unwrap();
        let c_b = b.record_gameplay_delta(100, Some(chest_src), now).unwrap();
        let out_ca = h.handle_msg(MAC_A, c_a).unwrap();
        let out_cb = h.handle_msg(MAC_B, c_b).unwrap();
        assert!(matches!(out_ca[0], WalletMsg::Commit { applied_delta: 100, balance: 220, duplicate_source: false, .. }));
        assert!(matches!(out_cb[0], WalletMsg::Commit { applied_delta: 0, balance: 220, duplicate_source: true, .. }));
    }

    #[test]
    fn reconnect_and_seq_gap_resync_without_double_apply() {
        let now = Instant::now();
        let mut h = host(500);
        let mut a = client(MAC_A, 20, 500);
        let mut b = client(MAC_B, 30, 500);

        let mut ram_a = apply_op_wallet_delta(500, -100);
        let req_a = a.record_gameplay_delta(-100, None, now).unwrap();
        let out_a = h.handle_msg(MAC_A, req_a).unwrap();
        ram_a = apply_op_wallet_delta(ram_a, a.on_authoritative_msg(HOST_MAC, out_a[0]).unwrap().op_wallet_delta);

        let req_b = b.record_gameplay_delta(50, None, now).unwrap();
        let _ = h.handle_msg(MAC_B, req_b).unwrap();
        let ram_b_before = apply_op_wallet_delta(500, 50);

        let reconnect_msgs = b.on_reconnect(now + Duration::from_secs(4));
        assert_eq!(reconnect_msgs.len(), 2);
        let mut ram_b = ram_b_before;
        for out in reconnect_msgs {
            for reply in h.handle_msg(MAC_B, out).unwrap() {
                let plan = b.on_authoritative_msg(HOST_MAC, reply).unwrap();
                ram_b = apply_op_wallet_delta(ram_b, plan.op_wallet_delta);
            }
        }
        assert_eq!((h.ledger.balance, ram_b), (450, 450));

        let gap_commit = WalletMsg::Commit {
            from_host_epoch: 1,
            seq: 5,
            req_mac: MAC_B,
            req_sender_tag: 30,
            req_tx_id: 99,
            applied_delta: 20,
            balance: 470,
            duplicate_source: false,
        };
        let gap_plan = a.on_authoritative_msg(HOST_MAC, gap_commit).unwrap();
        assert!(gap_plan.resync_requested && matches!(gap_plan.outbound.as_slice(), [WalletMsg::ResyncRequest { .. }]));
        let resync = h.handle_msg(MAC_A, gap_plan.outbound[0]).unwrap();
        let fix = a.on_authoritative_msg(HOST_MAC, resync[0]).unwrap();
        ram_a = apply_op_wallet_delta(ram_a, fix.op_wallet_delta);
        assert_eq!(ram_a, 450);

        let missed_b = b.record_gameplay_delta(100, None, now + Duration::from_secs(5)).unwrap();
        let _ = h.handle_msg(MAC_B, missed_b).unwrap();
        ram_a = apply_op_wallet_delta(ram_a, 50);
        let own_a = a.record_gameplay_delta(50, None, now + Duration::from_secs(5)).unwrap();
        let own_commit = h.handle_msg(MAC_A, own_a).unwrap()[0];
        let own_gap = a.on_authoritative_msg(HOST_MAC, own_commit).unwrap();
        assert!(own_gap.resync_requested && a.pending_local.is_empty());
        ram_a = apply_op_wallet_delta(ram_a, own_gap.op_wallet_delta);
        let resync2 = h.handle_msg(MAC_A, own_gap.outbound[0]).unwrap();
        let fix2 = a.on_authoritative_msg(HOST_MAC, resync2[0]).unwrap();
        ram_a = apply_op_wallet_delta(ram_a, fix2.op_wallet_delta);
        assert_eq!((h.ledger.balance, ram_a), (600, 600));
    }

    #[test]
    fn host_f8_savestate_preserves_balance_bumps_epoch_and_rejects_old_txs() {
        let now = Instant::now();
        let mut h = host(700);
        let mut a = client(MAC_A, 20, 700);
        let stale_ram_before = apply_op_wallet_delta(700, -100);
        let stale_req = a.record_gameplay_delta(-100, None, now).unwrap();

        let resync_msg = h.on_host_savestate_loaded().unwrap();
        assert!(matches!(resync_msg, WalletMsg::Resync { epoch: 2, balance: 700, reason: ResyncReason::HostSavestate, .. }));
        assert_eq!(h.plan_host_ram_reconcile(250), 450);

        let rejected = h.handle_msg(MAC_A, stale_req).unwrap();
        assert!(matches!(rejected.as_slice(), [WalletMsg::Reject { reason: RejectReason::StaleEpoch, .. }, WalletMsg::Resync { epoch: 2, balance: 700, .. }]));
        let mut ram_a = stale_ram_before;
        let mut dropped = 0;
        for msg in rejected {
            let plan = a.on_authoritative_msg(HOST_MAC, msg).unwrap();
            ram_a = apply_op_wallet_delta(ram_a, plan.op_wallet_delta);
            dropped += plan.dropped_stale_pending;
        }
        assert_eq!((dropped, ram_a, a.epoch), (1, 700, 2));
        assert!(a.pending_local.is_empty());
    }

    #[test]
    fn paused_host_arbitrates_without_ram_writes_then_reconciles_once_unpaused() {
        let now = Instant::now();
        let mut h = host(400);
        let mut a = client(MAC_A, 20, 400);
        let mut b = client(MAC_B, 30, 400);

        let r1 = a.record_gameplay_delta(150, None, now).unwrap();
        let r2 = b.record_gameplay_delta(-50, None, now).unwrap();
        let _ = h.handle_msg(MAC_A, r1).unwrap();
        let _ = h.handle_msg(MAC_B, r2).unwrap();
        assert!(h.pending_host_ram_reconcile);
        assert_eq!(h.ledger.balance, 500);
        assert_eq!(h.plan_host_ram_reconcile(400), 100);
        assert!(!h.pending_host_ram_reconcile);
    }

    #[test]
    fn spoofed_authority_none_binding_and_non_host_arbitration_are_rejected() {
        let mut h = host(500);
        let mut a = client(MAC_A, 20, 500);
        let mut unbound = WalletHost::new(AuthorityBinding::None, 500, 1);

        let fake_commit = WalletMsg::Commit {
            from_host_epoch: 1,
            seq: 1,
            req_mac: MAC_B,
            req_sender_tag: 30,
            req_tx_id: 1,
            applied_delta: 999,
            balance: 1499,
            duplicate_source: false,
        };
        assert_eq!(a.on_authoritative_msg(MAC_B, fake_commit), Err(WalletError::SpoofedAuthority { expected: Some(HOST_MAC), got: MAC_B }));
        assert_eq!((a.committed_balance, a.spoofed_count), (500, 1));

        let env = TxEnvelope { tx_id: 1, sender_tag: 20, epoch: 1, payload: TxPayload::Wallet(WalletTx::Deposit { delta: 50, source: None }) };
        assert_eq!(unbound.arbitrate(MAC_A, env), Err(WalletError::NotHost));
        assert_eq!(h.handle_msg(MAC_A, fake_commit), Err(WalletError::SpoofedAuthority { expected: Some(HOST_MAC), got: MAC_A }));
    }

    #[test]
    fn cheat_deltas_stay_purely_local_across_commits_and_resync() {
        let mut h = host(500);
        let mut a = client(MAC_A, 20, 500);

        let mut ram_a = apply_op_wallet_delta(500, 1000);
        a.record_local_cheat_delta(1000);
        assert!(a.pending_local.is_empty());

        let b_spend = TxEnvelope { tx_id: 1, sender_tag: 30, epoch: 1, payload: TxPayload::Wallet(WalletTx::Spend { amount: 200 }) };
        let commit = h.handle_msg(MAC_B, WalletMsg::Request(b_spend)).unwrap()[0];
        let p = a.on_authoritative_msg(HOST_MAC, commit).unwrap();
        ram_a = apply_op_wallet_delta(ram_a, p.op_wallet_delta);
        assert_eq!(ram_a, 1300);

        let b_deposit = TxEnvelope { tx_id: 2, sender_tag: 30, epoch: 1, payload: TxPayload::Wallet(WalletTx::Deposit { delta: 200, source: None }) };
        let _ = h.handle_msg(MAC_B, WalletMsg::Request(b_deposit)).unwrap();
        let resync = h.build_resync(ResyncReason::Reconnect).unwrap();
        let pr = a.on_authoritative_msg(HOST_MAC, resync).unwrap();
        ram_a = apply_op_wallet_delta(ram_a, pr.op_wallet_delta);
        assert_eq!((h.ledger.balance, ram_a), (500, 1500));

        h.record_local_cheat_delta(500);
        assert_eq!(h.plan_host_ram_reconcile(1000), 0);
        assert_eq!(h.ledger.balance, 500);
    }

    #[test]
    fn seen_tx_and_seen_sources_respect_lru_caps_under_churn() {
        let mut ledger = WalletLedger::new(100);
        for tx_id in 1..=(MAX_SEEN_TX as u32 + 50) {
            let env = TxEnvelope {
                tx_id,
                sender_tag: 1,
                epoch: 1,
                payload: TxPayload::Wallet(WalletTx::Deposit {
                    delta: 1,
                    source: Some(RupeeSource::Drop { course: 0, scene: 1, origin_x_mm: tx_id as i32, origin_y_mm: 0, origin_z_mm: 0 }),
                }),
            };
            let _ = ledger.arbitrate(MAC_A, env);
        }
        assert_eq!(ledger.seen_tx.len(), MAX_SEEN_TX);
        assert_eq!(ledger.seen_drops.len(), MAX_SEEN_DROP_SOURCES);
        let before = ledger.balance;
        let old = TxEnvelope {
            tx_id: 1, sender_tag: 1, epoch: 1,
            payload: TxPayload::Wallet(WalletTx::Deposit { delta: 1, source: None }),
        };
        assert!(matches!(ledger.arbitrate(MAC_A, old)[0], WalletMsg::Reject { reason: RejectReason::DuplicateTx, .. }));
        assert_eq!(ledger.balance, before);

        for flag in 1..=(MAX_SEEN_CHEST_SOURCES as u16 + 20) {
            let env = TxEnvelope {
                tx_id: 10_000 + u32::from(flag),
                sender_tag: 2,
                epoch: 1,
                payload: TxPayload::Wallet(WalletTx::Deposit {
                    delta: 1,
                    source: Some(RupeeSource::Chest { course: 9, flag_id: flag }),
                }),
            };
            let _ = ledger.arbitrate(MAC_A, env);
        }
        assert_eq!(ledger.seen_chests.len(), MAX_SEEN_CHEST_SOURCES);
    }

    #[test]
    fn wallet_msg_postcard_roundtrip_stays_compact() {
        let msgs = [
            WalletMsg::Request(TxEnvelope {
                tx_id: 42,
                sender_tag: 7,
                epoch: 3,
                payload: TxPayload::Wallet(WalletTx::Deposit {
                    delta: 300,
                    source: Some(RupeeSource::drop_from_pos(9, 4, [1.0, 2.0, 3.0])),
                }),
            }),
            WalletMsg::Commit {
                from_host_epoch: 3,
                seq: 19,
                req_mac: MAC_A,
                req_sender_tag: 7,
                req_tx_id: 42,
                applied_delta: 300,
                balance: 800,
                duplicate_source: false,
            },
            WalletMsg::Reject {
                from_host_epoch: 3,
                seq: 19,
                req_mac: MAC_B,
                req_sender_tag: 8,
                req_tx_id: 12,
                reason: RejectReason::InsufficientFunds { available: 200 },
                balance: 200,
            },
            WalletMsg::Resync {
                epoch: 3,
                seq: 20,
                balance: 800,
                reason: ResyncReason::HostSavestate,
            },
        ];
        for msg in msgs {
            let bytes = postcard::to_allocvec(&msg).unwrap();
            assert!(bytes.len() < 128);
            assert_eq!(postcard::from_bytes::<WalletMsg>(&bytes).unwrap(), msg);
        }
    }

    #[test]
    fn retransmit_timer_keeps_original_tx_id_and_resets_only_on_ack() {
        let t0 = Instant::now();
        let mut c = client(MAC_A, 20, 500);
        let first = c.record_gameplay_delta(-100, None, t0).unwrap();
        assert!(c.poll_retransmits(t0 + Duration::from_millis(200)).is_empty());
        let retry = c.poll_retransmits(t0 + TX_RETRANSMIT_AFTER);
        assert_eq!(retry, vec![first]);
        assert_eq!(c.pending_local.len(), 1);
    }
}
