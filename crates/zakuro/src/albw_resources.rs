//! Consumable progression for a hosted room. Requests carry the identity of
//! the pickup, door or reward, never a delta or a player-selected balance.
//! All mutations are idempotent, including a partial donation to Mother.
use super::*;
use crate::albw_native::{AlbwSnapshot, is_heap_ptr, read_u8, write_u8};
use crate::albw_ravio::{RavioItem, RavioTier};
use crate::albw_world::wallet::{AuthorityBinding, WalletHost, WalletMsg};
use std::time::{Duration, Instant};
use zakuro_core::room::Mac;

const FIRST: u8 = 9;
const DUNGEONS: usize = 12; // Eastern Palace through Lorule Castle
const BOSS: u8 = 0x10;
const AVAILABLE: u32 = INV_MAIAMAI_FOUND + 1;
const SMALL: u32 = 0x24;
const LARGE: u32 = 0x25;
const SAVED_SMALL: u32 = 0x10c;
const SAVED_LARGE: u32 = 0x14c;
const MAX_PENDING: usize = 128;
// Newly opened doors and key chests. Keep both through host F8.
const MAX_FLAGS: usize = 384;
const MAX_SENDERS: usize = 128;
const RETRY: Duration = Duration::from_millis(300);
const REFRESH: Duration = Duration::from_secs(2);

fn dungeon(course: u8) -> Option<usize> {
    course.checked_sub(FIRST).map(usize::from).filter(|&i| i < DUNGEONS)
}

fn shop_article(grant: u8) -> Option<crate::albw_ravio::RavioGrantInfo> {
    RavioItem::from_grant_id(grant as u16).filter(|info| info.paid_shop_grant)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Pickup {
    Chest(u8),
    // A loose pickup has no chest flag. Compare nearby pickup positions
    // inside one stage instead of using a transient actor address.
    Loose { stage: u32, at: [i16; 3] },
}

impl Pickup {
    fn same(self, other: Self) -> bool {
        match (self, other) {
            (Self::Loose { stage, at }, Self::Loose { stage: b, at: pos }) => {
                stage == b && at.into_iter().zip(pos).all(|(a, b)| a.abs_diff(b) <= 2)
            }
            _ => self == other,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Action {
    Find { course: u8, item: u8, source: Pickup },
    Door { course: u8, index: u8, boss: bool },
    Donate { target: u8 },
    Upgrade { slot: u8 },
    Shop { grant: u8, price: u16, wipe: u32 },
}

impl Action {
    fn sane(self) -> bool {
        match self {
            Self::Find { course, item, source } => {
                let valid = match source {
                    Pickup::Chest(index) => index != 0,
                    Pickup::Loose { stage, .. } => stage < 0x10000,
                };
                valid
                    && match item {
                        1 | 2 => dungeon(course).is_some(),
                        0x32 => course < PERSISTED_COURSES,
                        _ => false,
                    }
            }
            Self::Door { course, index, .. } => index != 0 && dungeon(course).is_some(),
            Self::Donate { target } => (1..=MAIAMAI_MAX).contains(&target),
            Self::Upgrade { slot } => RavioItem::from_slot(slot).is_some(),
            Self::Shop { grant, price, .. } => shop_article(grant).is_some() && (1..=9999).contains(&price),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stock {
    keys: [u8; DUNGEONS],
    found: u8,
    donated: u8,
    tools: [RavioTier; 9],
    wipe: u32,
    opened: Vec<(u8, u8)>,
}

impl Stock {
    fn sane(&self) -> bool {
        self.found <= MAIAMAI_MAX
            && self.donated <= self.found
            && self.keys.iter().all(|&k| (k & !BOSS) <= SMALL_KEY_MAX)
            && self.opened.len() <= MAX_FLAGS
            && self.opened.iter().all(|&(c, i)| dungeon(c).is_some() && i != 0)
            && self.opened.windows(2).all(|ab| ab[0] < ab[1])
    }

    fn from_game(mem: &mut Memory, inv: u32, course: u8) -> Option<Self> {
        let found = read_u8(mem, inv + INV_MAIAMAI_FOUND)?;
        let donated = found.checked_sub(read_u8(mem, inv + AVAILABLE)?)?;
        let mut stock = Self { found, donated, ..Self::default() };
        for item in RavioItem::ALL {
            let value = read_u32(mem, inv + INV_SLOTS + 4 * item.slot() as u32)?;
            stock.tools[item.index()] = RavioTier::from_u8(u8::try_from(value).ok()?)?;
        }
        for (i, k) in stock.keys.iter_mut().enumerate() {
            let c = FIRST + i as u8;
            let (small, big) = key_offsets(c, course);
            let count = read_u8(mem, inv + small)?;
            let boss = read_u8(mem, inv + big)?;
            if count > SMALL_KEY_MAX || boss > 1 {
                return None;
            }
            *k = count | (boss << 4);
        }
        stock.sane().then_some(stock)
    }

    fn reconcile(&self, mem: &mut Memory, inv: u32, course: u8) {
        let mut set = |off, value| {
            if read_u8(mem, inv + off).is_some_and(|old| old != value) {
                write_u8(mem, inv + off, value);
            }
        };
        set(INV_MAIAMAI_FOUND, self.found);
        set(AVAILABLE, self.found - self.donated);
        for (i, k) in self.keys.iter().copied().enumerate() {
            let c = FIRST + i as u8;
            let (small, big) = key_offsets(c, course);
            set(small, k & !BOSS);
            set(big, k >> 4);
        }
    }
}

fn key_offsets(c: u8, active: u8) -> (u32, u32) {
    if c == active { (SMALL, LARGE) } else { (SAVED_SMALL + c as u32, SAVED_LARGE + c as u32) }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Frame {
    Request { epoch: u64, id: u32, action: Action },
    Update { epoch: u64, revision: u64, stock: Stock, ack: Option<(Mac, u32, u32)> },
}

impl Frame {
    pub fn sane(&self) -> bool {
        match self {
            Self::Request { epoch, id, action } => *epoch != 0 && *id != 0 && action.sane(),
            Self::Update { epoch, revision, stock, ack } => {
                *epoch != 0 && *revision != 0 && stock.sane() && ack.is_none_or(|(_, tag, id)| tag != 0 && id != 0)
            }
        }
    }
}

#[derive(Default)]
pub struct Shared {
    binding: AuthorityBinding,
    stock: Option<Stock>,
    epoch: u64,
    revision: u64,
    sales: VecDeque<(u8, u16, u32)>,
    claimed: Vec<(u8, u8, Pickup)>,
    baseline: BTreeSet<(u8, u8)>,
    pending: VecDeque<(u32, Action)>,
    next_id: u32,
    last: VecDeque<(Mac, u32, u32)>,
    acknowledgements: VecDeque<(Mac, u32, u32)>,
    rejected: Vec<(u8, u8)>,
    sent_at: Option<Instant>,
    position: [i16; 3],
    dirty: bool,
}

impl Shared {
    pub fn active(&self) -> bool {
        self.binding != AuthorityBinding::None
    }

    pub fn after_load(&mut self) {
        self.epoch = self.epoch.saturating_add(1);
        self.revision = 1;
        self.sent_at = None;
        self.acknowledgements.clear();
        self.sales.clear();
        self.last.clear();
        self.dirty = true;
    }

    // Only the transport-designated host calls this. Each action spends
    // once by world identity, even after the guest changes sender tags.
    fn arbitrate(&mut self, action: Action) -> bool {
        if !self.binding.is_host() || !action.sane() {
            return false;
        }
        let Some(stock) = self.stock.as_mut() else { return false };
        match action {
            Action::Find { course, item, source } => {
                if let Pickup::Chest(index) = source {
                    if self.baseline.contains(&(course, index))
                        || (dungeon(course).is_some()
                            && (stock.opened.len() >= MAX_FLAGS || stock.opened.binary_search(&(course, index)).is_ok()))
                    {
                        return false;
                    }
                }
                if self.claimed.len() >= 512
                    || self
                        .claimed
                        .iter()
                        .any(|&(c, kind, src)| c == course && src.same(source) && (item == kind || matches!(source, Pickup::Chest(_))))
                {
                    return false;
                }
                if item == 0x32 {
                    if stock.found >= MAIAMAI_MAX {
                        return false;
                    }
                    stock.found += 1;
                } else {
                    let k = &mut stock.keys[dungeon(course).unwrap()];
                    if item == 2 {
                        if *k & BOSS != 0 {
                            return false;
                        }
                        *k |= BOSS;
                    } else {
                        if *k & !BOSS >= SMALL_KEY_MAX {
                            return false;
                        }
                        *k += 1;
                    }
                }
                if let Pickup::Chest(index) = source {
                    if dungeon(course).is_some() {
                        let flag = (course, index);
                        let pos = stock.opened.partition_point(|&f| f < flag);
                        stock.opened.insert(pos, flag);
                    }
                }
                self.claimed.push((course, item, source));
            }
            Action::Door { course, index, boss } => {
                let flag = (course, index);
                if self.baseline.contains(&flag) || stock.opened.len() >= MAX_FLAGS {
                    return false;
                }
                let Err(pos) = stock.opened.binary_search(&flag) else { return false };
                let k = &mut stock.keys[dungeon(course).unwrap()];
                if boss {
                    if *k & BOSS == 0 {
                        return false;
                    }
                    *k &= !BOSS;
                } else {
                    if *k & !BOSS == 0 {
                        return false;
                    }
                    *k -= 1;
                }
                stock.opened.insert(pos, flag);
            }
            Action::Donate { target } => {
                // EUR takes up to the next multiple of ten, including partial hand-ins.
                let next = (stock.donated / 10 + 1) * 10;
                if target <= stock.donated || target > next || target > stock.found {
                    return false;
                }
                stock.donated = target;
            }
            Action::Upgrade { slot } => {
                let i = RavioItem::from_slot(slot).unwrap().index();
                let used = stock.tools.iter().filter(|&&tier| tier == RavioTier::Nice).count();
                if stock.tools[i] != RavioTier::Bought || usize::from(stock.donated / 10) <= used {
                    return false;
                }
                stock.tools[i] = RavioTier::Nice;
            }
            Action::Shop { grant, price, wipe } => {
                if wipe != stock.wipe || self.sales.len() >= MAX_PENDING {
                    return false;
                }
                self.sales.push_back((grant, price, wipe));
                // No stock change until the wallet actually commits.
                return true;
            }
        }
        self.revision += 1;
        self.dirty = true;
        self.sent_at = None;
        true
    }

    // Called synchronously after a packet or local capture batch and before
    // outbound(). Using the normal wallet sequence avoids a second balance.
    pub fn settle_sales(&mut self, wallet: &mut WalletHost, mut emit: impl FnMut(WalletMsg)) {
        if !self.binding.is_host() {
            return;
        }
        let Some(stock) = self.stock.as_mut() else { return };
        while let Some((grant, price, wipe)) = self.sales.pop_front() {
            let Some(info) = shop_article(grant) else { continue };
            let current = &mut stock.tools[info.item.index()];
            if wipe != stock.wipe || current.check_purchase(info.tier, price).is_err() || wallet.ledger.balance < price {
                continue;
            }
            let debit = -i32::from(price);
            let Some(msg) = wallet.on_local_host_wallet_delta(debit, None) else { continue };
            if matches!(msg, WalletMsg::Commit { applied_delta, .. } if applied_delta == debit) {
                *current = info.tier;
                self.revision += 1;
                self.dirty = true;
                self.sent_at = None;
            }
            emit(msg);
        }
    }

    pub(super) fn reclaim_rentals(&mut self) {
        if !self.binding.is_host() {
            return;
        }
        let Some(stock) = self.stock.as_mut() else { return };
        if !stock.tools.contains(&RavioTier::Rented) {
            return;
        }
        for tier in &mut stock.tools {
            if *tier == RavioTier::Rented {
                *tier = RavioTier::None;
            }
        }
        stock.wipe = stock.wipe.saturating_add(1);
        self.revision += 1;
        self.dirty = true;
        self.sent_at = None;
    }

    fn submit(&mut self, action: Action) {
        if self.binding.is_host() {
            if !self.arbitrate(action) {
                self.reject(action);
            }
        } else if self.pending.len() < MAX_PENDING && action.sane() {
            self.next_id = self.next_id.wrapping_add(1).max(1);
            self.pending.push_back((self.next_id, action));
            self.sent_at = None;
        } else {
            self.reject(action);
            log::warn!("progress: invalid resource request or full queue");
        }
    }

    fn reject(&mut self, action: Action) {
        if let Action::Door { course, index, .. } = action {
            let flag = (course, index);
            if !self.baseline.contains(&flag) && !self.stock.as_ref().is_some_and(|s| s.opened.contains(&flag)) {
                self.rejected.push(flag);
            }
        }
    }

    fn receive(&mut self, from: Mac, tag: u32, local_tag: u32, msg: &Frame) {
        if !msg.sane() || tag == 0 {
            return;
        }
        match (self.binding, msg) {
            (AuthorityBinding::Host { self_mac }, &Frame::Request { epoch, id, action }) if from != self_mac => {
                if epoch == self.epoch && self.stock.is_some() {
                    // One outstanding request per peer. Record refusals too:
                    // a lost ACK must never turn a rejection into a later purchase.
                    // Reconnects and F8 rotate the sender tag. Retire the least
                    // recently seen stream instead of permanently sealing the room.
                    let previous = self
                        .last
                        .iter()
                        .position(|&(m, t, _)| (m, t) == (from, tag))
                        .and_then(|i| self.last.remove(i))
                        .map_or(0, |(_, _, last)| last);
                    if self.last.len() >= MAX_SENDERS {
                        self.last.pop_front();
                    }
                    self.last.push_back((from, tag, id.max(previous)));
                    if id > previous {
                        self.arbitrate(action);
                    }
                    let ack = (from, tag, id);
                    if !self.acknowledgements.contains(&ack) && self.acknowledgements.len() < 32 {
                        self.acknowledgements.push_back(ack);
                    }
                }
                self.sent_at = None;
            }
            (AuthorityBinding::Client { self_mac, host_mac }, Frame::Update { epoch, revision, stock, ack }) if from == host_mac => {
                if (*epoch, *revision) < (self.epoch, self.revision) {
                    return;
                }
                if *epoch > self.epoch && self.epoch != 0 {
                    while let Some((_, action)) = self.pending.pop_front() {
                        self.reject(action);
                    }
                }
                if (*epoch, *revision) != (self.epoch, self.revision) {
                    self.stock = Some(stock.clone());
                    self.epoch = *epoch;
                    self.revision = *revision;
                    self.dirty = true;
                }
                if let Some((id, action)) = self.pending.front().copied() {
                    if *ack == Some((self_mac, local_tag, id)) {
                        self.pending.pop_front();
                        self.reject(action); // only rolls back an unconfirmed door
                        self.sent_at = None;
                    }
                }
            }
            _ => {}
        }
    }

    pub fn outbound(&mut self, now: Instant) -> Option<Frame> {
        let stock = self.stock.as_ref()?;
        let out = if self.binding.is_host() {
            if self.acknowledgements.is_empty() && self.sent_at.is_some_and(|t| now.saturating_duration_since(t) < REFRESH) {
                return None;
            }
            Frame::Update { epoch: self.epoch, revision: self.revision, stock: stock.clone(), ack: self.acknowledgements.pop_front() }
        } else {
            if self.sent_at.is_some_and(|t| now.saturating_duration_since(t) < RETRY) {
                return None;
            }
            let &(id, action) = self.pending.front()?;
            Frame::Request { epoch: self.epoch, id, action }
        };
        self.sent_at = Some(now);
        Some(out)
    }
    // Returns true for captures owned exclusively by the resource ledger.
    pub(super) fn capture(&mut self, e: RawCapEntry, standing: bool) -> bool {
        if !self.active() {
            return false;
        }
        let course = e.course as u8;
        let action = match e.cap_type {
            CAP_TYPE_SHOP => Action::Shop { grant: e.a as u8, price: e.b as u16, wipe: self.stock.as_ref().map_or(0, |s| s.wipe) },
            CAP_TYPE_GRANT if e.a == 0x32 || (matches!(e.a, 1 | 2) && dungeon(course).is_some()) => {
                let source = if e.c & 1 != 0 && e.b >> 16 == 3 {
                    Pickup::Chest(e.b as u8)
                } else {
                    Pickup::Loose { stage: e.stage, at: self.position }
                };
                Action::Find { course, item: e.a as u8, source }
            }
            CAP_TYPE_GRANT if (0x4d..=0x55).contains(&e.a) => {
                let Some(GrantAction::Slot { slot, level: 3, .. }) = classify_grant_item(e.a as u16) else { return false };
                Action::Upgrade { slot }
            }
            CAP_TYPE_SLOT if e.b == 3 && RavioItem::from_slot(e.a as u8).is_some() => Action::Upgrade { slot: e.a as u8 },
            CAP_TYPE_KEY if e.a == CAP_KEY_MAIAMAI_SPEND => Action::Donate { target: e.c as u8 },
            // The door sets its persistent flag *before* spending. Submit one
            // action here, and suppress the old spend/refund path below.
            CAP_TYPE_FLAG
                if e.a == 3 && e.c == 1 && dungeon(course).is_some() && matches!(e.caller_lr, LR_DOOR_KEY_FLAG | LR_DOOR_BOSS_FLAG) =>
            {
                Action::Door { course, index: e.b as u8, boss: e.caller_lr == LR_DOOR_BOSS_FLAG }
            }
            CAP_TYPE_KEY if matches!(e.a, CAP_KEY_SMALL_SPEND | CAP_KEY_BOSS_SPEND) && dungeon(course).is_some() => return true,
            _ => return false,
        };
        if standing {
            self.submit(action);
        }
        true
    }
}

pub(super) fn exclusive(change: ProgChange) -> bool {
    match change {
        ProgChange::MaiamaiAdd { .. } | ProgChange::MaiamaiSpend { .. } => true,
        ProgChange::GrantItem { item_id, .. } => matches!(item_id, 0x09..=0x11 | 0x20..=0x28 | 0x32 | 0x4d..=0x55),
        ProgChange::Slot { slot, level: 1..=3, .. } => RavioItem::from_slot(slot).is_some(),
        ProgChange::DoorSpend { course, .. } => dungeon(course).is_some(),
        _ => false,
    }
}

impl Progress {
    pub fn resource_message(&mut self, from: Mac, tag: u32, local_tag: u32, msg: &Frame) {
        self.resources.receive(from, tag, local_tag, msg);
    }

    pub fn start_resources(&mut self, mem: &mut Memory, snap: &AlbwSnapshot, binding: AuthorityBinding) {
        if !self.attached() || binding == AuthorityBinding::None || snap.hook_version < 19 {
            return;
        }
        if !snap.in_game || snap.scene_pending || !is_heap_ptr(snap.player_ptr) {
            return;
        }
        let shared = &mut self.resources;
        shared.position = [snap.pos_x, snap.pos_y, snap.pos_z].map(|v| v.round() as i16);
        if !shared.active() && binding.is_host() {
            let Some(stock) = Stock::from_game(mem, snap.player_ptr + OFF_INVENTORY, snap.course) else { return };
            shared.stock = Some(stock);
            shared.epoch = 1;
            shared.revision = 1;
            shared.dirty = true;
            shared.baseline = self
                .state
                .course_flags
                .iter()
                .filter_map(|(&(c, i), &set)| (set && dungeon(c).is_some() && i < KIND3_BITS).then_some((c, i as u8)))
                .collect();
        }
        shared.binding = binding;
        write_u32(mem, self.block + PRG_RESOURCES as u32, snap.hook_beats);
    }

    pub fn finish_resources(&mut self, mem: &mut Memory, snap: &AlbwSnapshot) {
        if !self.resources.active() || !snap.in_game || snap.scene_pending || !is_heap_ptr(snap.player_ptr) {
            return;
        }
        let Some(stock) = self.resources.stock.as_ref() else { return };
        // Apply only after consuming captures. Never reinterpret reconciliation
        // writes as a local pickup, and never write live keys during a warp.
        let inv = snap.player_ptr + OFF_INVENTORY;
        stock.reconcile(mem, inv, snap.course);
        self.state.maiamai_total = stock.found;
        self.state.maiamai_spent = stock.donated;
        let mut ops = Vec::new();
        if std::mem::take(&mut self.resources.dirty) {
            for &(course, index) in &stock.opened {
                self.state.apply_flag(course, 0, 3, index as u16, true, false, &mut ops);
            }
            for item in RavioItem::ALL {
                let slot = item.slot();
                let tier = stock.tools[item.index()];
                if tier != RavioTier::None {
                    self.state.apply_slot(slot, u32::from(tier.as_u8()), false, true, &mut ops);
                } else if stock.wipe > 0 && self.state.drop_rented_slot(slot) {
                    ops.push(ReplayOp::SetSlot { slot, level: 0, mode: SLOT_MODE_RECLAIM_RENTED, refresh_hud: true });
                }
            }
        }
        for (course, index) in self.resources.rejected.drain(..) {
            if !stock.opened.contains(&(course, index)) && !self.state.course_flag(course, index as u16) {
                ops.push(ReplayOp::SetFlag { course, stage: 0, kind: 3, index: index as u16, value: false });
            }
        }
        for op in ops {
            if replayable(&op) {
                self.enqueue_replay(op, 0);
            }
        }
    }

    pub fn stop_resources(&self, memory: &mut Memory) {
        if self.attached() {
            write_u32(memory, self.block + PRG_RESOURCES as u32, 0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use zakuro_core::memory::{MemoryRegion, MemoryState, Permission};

    const HOST: Mac = [2, 0, 0, 0, 0, 1];
    const A: Mac = [2, 0, 0, 0, 0, 2];
    const B: Mac = [2, 0, 0, 0, 0, 3];
    const BLOCK: u32 = 0x09010000;
    const PLAYER: u32 = BLOCK + 0x8000;
    const INV: u32 = PLAYER + OFF_INVENTORY;

    fn host() -> Shared {
        Shared {
            binding: AuthorityBinding::Host { self_mac: HOST },
            epoch: 1,
            revision: 1,
            stock: Some(Stock::default()),
            ..Shared::default()
        }
    }

    fn guest() -> Shared {
        Shared { binding: AuthorityBinding::Client { self_mac: A, host_mac: HOST }, ..Shared::default() }
    }

    fn chest(course: u8, item: u8, id: u8) -> Action {
        Action::Find { course, item, source: Pickup::Chest(id) }
    }

    fn door(course: u8, index: u8, boss: bool) -> Action {
        Action::Door { course, index, boss }
    }

    fn fixture() -> (Memory, AlbwSnapshot) {
        let mut mem = Memory::new(false, 64 * 1024 * 1024);
        let b = mem.phys.allocate(MemoryRegion::Application, PROG_SIZE as u32).unwrap();
        mem.map(BLOCK, b.addr, PROG_SIZE as u32, Permission::RW, MemoryState::Private);
        let snap =
            AlbwSnapshot { hook_version: 19, hook_beats: 10, player_ptr: PLAYER, in_game: true, course: 9, stage: 1, ..Default::default() };
        (mem, snap)
    }

    fn capture(mem: &mut Memory, mut entry: RawCapEntry) {
        entry.seq = read_u32(mem, BLOCK + PRG_CAP_HEAD as u32).unwrap() + 1;
        mem.write_bytes(BLOCK + (PRG_CAP_BASE + entry.seq as usize * PRG_CAP_SIZE) as u32, &entry.encode());
        assert!(write_u32(mem, BLOCK + PRG_CAP_HEAD as u32, entry.seq));
    }

    #[test]
    fn one_key_one_door_even_across_peers_and_epochs() {
        let mut h = host();
        for (mac, id, action) in [
            (A, 1, chest(9, 1, 1)),
            (B, 1, chest(9, 1, 1)),
            (A, 2, door(9, 5, false)),
            (B, 2, door(9, 5, false)),
            (A, 3, door(9, 6, false)),
        ] {
            h.receive(mac, 11, 99, &Frame::Request { epoch: 1, id, action });
        }
        let stock = h.stock.as_ref().unwrap();
        assert_eq!(stock.keys[0], 0);
        assert_eq!(stock.opened, [(9, 1), (9, 5)]);
        assert!(h.arbitrate(chest(9, 1, 2)));
        h.receive(A, 11, 99, &Frame::Request { epoch: 1, id: 3, action: door(9, 6, false) });
        assert_eq!(h.stock.as_ref().unwrap().keys[0], 1, "a lost rejection is final");
        h.after_load();
        h.receive(A, 12, 99, &Frame::Request { epoch: 1, id: 1, action: door(9, 6, false) });
        assert!(!h.arbitrate(chest(9, 1, 1)));
        assert!(!h.arbitrate(door(9, 5, false)));
        assert!(h.arbitrate(door(9, 6, false)));
    }

    #[test]
    fn dungeon_keys_boss_keys_and_capacity_are_independent() {
        let mut h = host();
        for i in 1..=8 {
            assert!(h.arbitrate(chest(9, 1, i)));
        }
        assert!(!h.arbitrate(chest(9, 1, 9)));
        assert!(h.arbitrate(chest(10, 1, 1)));
        assert!(h.arbitrate(chest(9, 2, 10)));
        assert!(!h.arbitrate(door(10, 22, true)));
        assert!(h.arbitrate(door(9, 22, true)));
        assert!(h.arbitrate(door(10, 22, false)));
        assert_eq!(&h.stock.as_ref().unwrap().keys[..2], &[8, 0]);
        for invalid in [chest(8, 1, 1), chest(21, 2, 2), door(9, 0, true), chest(9, 4, 1), Action::Upgrade { slot: 0 }] {
            assert!(!h.arbitrate(invalid));
        }
    }

    #[test]
    fn ten_maiamai_allow_only_one_owned_upgrade_and_partial_donations_survive() {
        let mut h = host();
        h.stock.as_mut().unwrap().tools[..3].copy_from_slice(&[RavioTier::Bought, RavioTier::Bought, RavioTier::Rented]);
        let pick = |x| Action::Find { course: 0, item: 0x32, source: Pickup::Loose { stage: 2, at: [x, 0, 0] } };
        assert!(h.arbitrate(pick(0)));
        assert!(!h.arbitrate(pick(1)));
        for n in 1..10 {
            assert!(h.arbitrate(pick(n * 8)));
        }
        assert!(h.arbitrate(Action::Donate { target: 3 }));
        assert!(!h.arbitrate(Action::Upgrade { slot: 2 }));
        assert!(h.arbitrate(Action::Donate { target: 10 }));
        assert!(!h.arbitrate(Action::Donate { target: 10 }));
        assert!(!h.arbitrate(Action::Upgrade { slot: 4 }));
        for (from, slot) in [(A, 2), (B, 3)] {
            h.receive(from, 3, 9, &Frame::Request { epoch: 1, id: 1, action: Action::Upgrade { slot } });
        }
        let stock = h.stock.as_ref().unwrap();
        assert_eq!((stock.found, stock.donated, stock.tools[0]), (10, 10, RavioTier::Nice));
        for n in 10..100 {
            assert!(h.arbitrate(pick(n * 8)));
        }
        assert!(!h.arbitrate(pick(999)));
        assert!(!h.arbitrate(Action::Donate { target: 40 }));
        assert!(h.arbitrate(Action::Donate { target: 20 }));
        assert!(!h.arbitrate(Action::Upgrade { slot: 2 }));
        assert!(h.arbitrate(Action::Upgrade { slot: 3 }));
    }

    #[test]
    fn packet_loss_rejoin_host_pause_and_spoofed_state() {
        let (mut h, mut a) = (host(), guest());
        let now = Instant::now();
        let initial = h.outbound(now).unwrap();
        a.receive(B, 99, 4, &initial);
        assert!(a.stock.is_none());
        a.receive(HOST, 99, 4, &initial);
        a.submit(chest(9, 1, 31));
        let req = a.outbound(now).unwrap();
        assert_eq!(a.outbound(now + RETRY), Some(req.clone()));
        h.receive(A, 4, 99, &req);
        let _lost = h.outbound(now).unwrap();
        h.receive(A, 4, 99, &req);
        let update = h.outbound(now).unwrap();
        let bytes = postcard::to_allocvec(&update).unwrap();
        assert!(bytes.len() < 100);
        a.receive(HOST, 99, 4, &postcard::from_bytes(&bytes).unwrap());
        a.receive(HOST, 99, 4, &initial);
        assert!(a.pending.is_empty());
        assert_eq!(a.stock.as_ref().unwrap().keys[0], 1);
        let mut new = guest();
        new.receive(HOST, 99, 5, &h.outbound(now + REFRESH).unwrap());
        assert_eq!(new.stock, a.stock);
        assert!(!new.arbitrate(door(9, 2, false)));
    }

    #[test]
    fn many_sender_rotations_do_not_freeze_spending() {
        let mut h = host();
        let now = Instant::now();
        for tag in 1..=200 {
            let req = Frame::Request { epoch: 1, id: 1, action: door(9, 8, false) };
            h.receive(A, tag, 99, &req);
            assert!(matches!(h.outbound(now), Some(Frame::Update { ack: Some((A, t, 1)), .. }) if t == tag));
        }
        assert_eq!(h.last.len(), MAX_SENDERS);
        assert!(h.arbitrate(chest(9, 1, 33)));
        for id in 1..=2 {
            h.receive(A, 200, 99, &Frame::Request { epoch: 1, id, action: door(9, 8, false) });
            assert_eq!(h.stock.as_ref().unwrap().keys[0], (2 - id) as u8);
        }
    }

    #[test]
    fn stale_guest_snapshot_cannot_award_nice_and_f8_restores_open_chests() {
        let (mut mem, snap) = fixture();
        let mut p = Progress::default();
        p.attach(&mut mem, BLOCK, true);
        p.start_resources(&mut mem, &snap, AuthorityBinding::Host { self_mac: HOST });
        let mut old = ProgState::default().to_snapshot_with_epoch(5);
        old.maiamai_total = 100;
        old.maiamai_spent = 90;
        old.slots.insert(2, 3);
        p.apply_snapshot(&old.encode().unwrap()).unwrap();
        assert_eq!(p.state.slot_level(2), 0);
        assert_eq!(p.state.maiamai_total, 0);
        assert!(p.resources.arbitrate(chest(9, 1, 42)));
        p.resources.after_load();
        p.finish_resources(&mut mem, &snap);
        assert!(p.state.course_flag(9, 42));
        assert_eq!(read_u8(&mut mem, INV + SMALL), Some(1));
        assert!(!p.resources.arbitrate(chest(9, 1, 42)));
        assert!(!p.resources.arbitrate(door(9, 42, false)));
    }

    #[test]
    fn shop_uses_the_same_wallet_and_retries_cannot_charge_twice() {
        let (mut h, mut a) = (host(), guest());
        let mut wallet = WalletHost::new(h.binding, 500, 33);
        let now = Instant::now();
        let mut commits = vec![];
        a.receive(HOST, 33, 22, &h.outbound(now).unwrap());
        let buy = Action::Shop { grant: 0x09, price: 300, wipe: 0 };
        a.submit(buy);
        let req = a.outbound(now).unwrap();
        let req: Frame = postcard::from_bytes(&postcard::to_allocvec(&req).unwrap()).unwrap();
        for (mac, tag) in [(A, 22), (B, 22), (A, 22)] {
            h.receive(mac, tag, 33, &req);
            h.settle_sales(&mut wallet, |m| commits.push(m));
        }
        h.submit(buy);
        h.submit(Action::Shop { grant: 0x0a, price: 300, wipe: 0 });
        h.settle_sales(&mut wallet, |m| commits.push(m));
        assert_eq!(commits.len(), 1);
        assert!(matches!(commits[0], WalletMsg::Commit { applied_delta: -300, balance: 200, .. }));
        assert_eq!(wallet.ledger.balance, 200);
        let update = h.outbound(now).unwrap();
        a.receive(HOST, 33, 22, &update);
        assert!(a.pending.is_empty());
        assert_eq!(a.stock, h.stock);
        let stock = a.stock.as_ref().unwrap();
        assert_eq!(stock.tools[RavioItem::Slot09.index()], RavioTier::Bought);
        assert_eq!(stock.tools[RavioItem::Slot07.index()], RavioTier::None);
        assert!(!Action::Shop { grant: 0x5f, price: 1, wipe: 0 }.sane());
        assert!(!Action::Shop { grant: 0x4d, price: 1, wipe: 0 }.sane());
        // No double-debit even after a load or regaining the cost.
        h.after_load();
        wallet.on_host_savestate_loaded().unwrap();
        wallet.on_local_host_wallet_delta(500, None).unwrap();
        h.submit(buy);
        h.settle_sales(&mut wallet, |_| panic!("already bought"));
        assert_eq!(wallet.ledger.balance, 700);
    }

    #[test]
    fn native_rent_then_buy_and_team_wipe_keep_only_purchases() {
        let (mut mem, snap) = fixture();
        let mut p = Progress::default();
        p.attach(&mut mem, BLOCK, true);
        let binding = AuthorityBinding::Host { self_mac: HOST };
        p.start_resources(&mut mem, &snap, binding);
        let mut wallet = WalletHost::new(binding, 500, 33);
        let mut entry = RawCapEntry { seq: 1, cap_type: CAP_TYPE_SHOP, a: 0x20, b: 50, c: 0, course: 0, stage: 1, caller_lr: 0x3120fc };
        assert!(!RawCapEntry { caller_lr: 0, ..entry }.sane());
        assert!(!RawCapEntry { b: 0, ..entry }.sane());
        for (grant, price) in [(0x20, 50), (0x21, 50), (0x09, 300)] {
            entry.a = grant;
            entry.b = price;
            capture(&mut mem, entry);
            assert!(p.frame(&mut mem, 33, true).is_empty());
            p.resources.settle_sales(&mut wallet, |_| {});
            p.finish_resources(&mut mem, &snap);
        }
        assert_eq!(p.state.slot_level(9), 2);
        assert_eq!(p.state.slot_level(7), 1);
        p.drop_rented_on_team_wipe();
        p.finish_resources(&mut mem, &snap);
        assert_eq!(p.state.slot_level(9), 2);
        assert_eq!(p.state.slot_level(7), 0);
        let stale = Action::Shop { grant: 0x21, price: 50, wipe: 0 };
        p.resources.submit(stale);
        p.resources.settle_sales(&mut wallet, |_| panic!("stale rental"));
        assert_eq!(wallet.ledger.balance, 100);
        p.resources.submit(Action::Shop { grant: 0x21, price: 50, wipe: 1 });
        p.resources.settle_sales(&mut wallet, |_| {});
        p.finish_resources(&mut mem, &snap);
        assert_eq!(wallet.ledger.balance, 50);
        assert_eq!(p.state.slot_level(7), 1);
    }

    #[test]
    fn game_ring_updates_active_and_saved_keys_without_legacy_echo() {
        let (mut mem, mut snap) = fixture();
        let mut p = Progress::default();
        p.attach(&mut mem, BLOCK, true);
        write_u8(&mut mem, INV + SAVED_SMALL + 10, 4);
        write_u8(&mut mem, INV + SMALL, 2);
        write_u8(&mut mem, INV + INV_MAIAMAI_FOUND, 17);
        write_u8(&mut mem, INV + AVAILABLE, 10);
        p.state.slots[9] = 2;
        write_u32(&mut mem, INV + INV_SLOTS + 9 * 4, 2);
        p.start_resources(&mut mem, &snap, AuthorityBinding::Host { self_mac: HOST });
        let grant = RawCapEntry {
            seq: 0,
            cap_type: CAP_TYPE_GRANT,
            a: 1,
            b: (3 << 16) | 12,
            c: 1,
            course: 9,
            stage: 1,
            caller_lr: LR_OBJ_GET_ITEM_GRANT,
        };
        capture(&mut mem, grant);
        capture(&mut mem, RawCapEntry { cap_type: CAP_TYPE_FLAG, a: 3, b: 16, c: 1, caller_lr: LR_DOOR_KEY_FLAG, ..grant });
        capture(
            &mut mem,
            RawCapEntry { cap_type: CAP_TYPE_KEY, a: CAP_KEY_SMALL_SPEND, b: (3 << 16) | 16, c: 3, caller_lr: LR_DOOR_KEY_SPEND, ..grant },
        );
        capture(&mut mem, RawCapEntry { cap_type: CAP_TYPE_KEY, a: CAP_KEY_MAIAMAI_SPEND, b: 3, c: 10, ..grant });
        capture(&mut mem, RawCapEntry { a: 0x4d, b: 0, c: 0, ..grant });
        assert!(p.frame(&mut mem, 42, true).is_empty());
        p.finish_resources(&mut mem, &snap);
        assert_eq!(read_u8(&mut mem, INV + SMALL), Some(2));
        assert_eq!(read_u8(&mut mem, INV + AVAILABLE), Some(7));
        assert_eq!(p.state.slot_level(9), 3);
        assert!(p.state.course_flag(9, 16));
        assert!(p.resources.arbitrate(chest(10, 2, 21)));
        p.finish_resources(&mut mem, &snap);
        assert_eq!(read_u8(&mut mem, INV + SAVED_LARGE + 10), Some(1));
        snap.course = 10;
        snap.scene_pending = true;
        p.finish_resources(&mut mem, &snap);
        assert_eq!(read_u8(&mut mem, INV + SMALL), Some(2));
        snap.scene_pending = false;
        p.finish_resources(&mut mem, &snap);
        assert_eq!(read_u8(&mut mem, INV + SMALL), Some(4));
        assert_eq!(read_u8(&mut mem, INV + LARGE), Some(1));
        assert_eq!(read_u8(&mut mem, INV + SAVED_SMALL + 9), Some(2));
        p.stop_resources(&mut mem);
        assert_eq!(read_u32(&mut mem, BLOCK + PRG_RESOURCES as u32), Some(0));
    }
}
