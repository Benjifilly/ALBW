#[path = "../src/albw_ravio.rs"]
mod albw_ravio;

use std::time::{Duration, Instant};

use albw_ravio::{
    apply_op_wallet_delta, apply_slot_ops, crc32, merge_ravio_slot, next_rent_epoch, next_wipe_epoch,
    suppress_reclaim, RavioApplyPlan, RavioAuthority, RavioClient, RavioError, RavioHost, RavioItem,
    RavioMode, RavioMsg, RavioRejectReason, RavioResyncReason, RavioSlotOp, RavioSnapshot, RavioTier,
    RavioTx, RavioTxEnvelope, MAX_LAST_TX, MAX_SEEN_TX, MAX_TX_RETRIES, RAVIO_SLOTS, RESERVATION_TTL,
    TX_RETRANSMIT_AFTER,
};
use zakuro_core::room::Mac;

const HOST_MAC: Mac = [0x02, 0x5A, 0x4B, 0, 0, 1];
const MAC_A: Mac = [0x02, 0x5A, 0x4B, 0, 0, 2];
const MAC_B: Mac = [0x02, 0x5A, 0x4B, 0, 0, 3];
const MAC_C: Mac = [0x02, 0x5A, 0x4B, 0, 0, 4];

struct SimPeer {
    client: RavioClient,
    ram_rupees: u16,
    ram_slots: [RavioTier; 9],
}

impl SimPeer {
    fn new(mac: Mac, tag: u32, bal: u16) -> Self {
        Self {
            client: RavioClient::new(
                RavioAuthority::Client { self_mac: mac, host_mac: HOST_MAC },
                tag,
                bal,
            ),
            ram_rupees: bal,
            ram_slots: [RavioTier::None; 9],
        }
    }

    fn apply_plan(&mut self, plan: &RavioApplyPlan) {
        self.ram_rupees = apply_op_wallet_delta(self.ram_rupees, plan.op_wallet_delta);
        apply_slot_ops(&mut self.ram_slots, &plan.slot_ops);
    }

    fn receive(&mut self, from: Mac, msg: RavioMsg) -> RavioApplyPlan {
        let plan = self.client.on_authoritative_msg(from, msg).unwrap();
        self.apply_plan(&plan);
        plan
    }

    fn optimistic_purchase(&mut self, item: RavioItem, tier: RavioTier, price: u16, now: Instant) -> RavioMsg {
        self.ram_rupees = apply_op_wallet_delta(self.ram_rupees, -i32::from(price));
        let cur = &mut self.ram_slots[item.index()];
        if tier > *cur {
            *cur = tier;
        }
        self.client.request_purchase(item, tier, price, None, true, now).unwrap()
    }
}

fn new_host(bal: u16) -> RavioHost {
    RavioHost::new(RavioAuthority::Host { self_mac: HOST_MAC }, bal, 10)
}

#[test]
fn all_nine_ravio_slots_and_grant_ids_match_verified_prog_table() {
    assert_eq!(RAVIO_SLOTS, [2, 3, 4, 6, 7, 8, 9, 10, 11]);
    assert_eq!(RavioItem::from_slot(0x05), None);
    for (idx, &slot) in RAVIO_SLOTS.iter().enumerate() {
        let item = RavioItem::from_slot(slot).unwrap();
        assert_eq!(item.index(), idx);
        assert_eq!(item.slot(), slot);
        let rented = RavioItem::from_grant_id(item.rented_grant_id()).unwrap();
        assert_eq!((rented.item, rented.tier, rented.paid_shop_grant, rented.refresh_hud), (item, RavioTier::Rented, true, true));
        let bought = RavioItem::from_grant_id(item.bought_grant_id()).unwrap();
        assert_eq!((bought.item, bought.tier, bought.paid_shop_grant, bought.refresh_hud), (item, RavioTier::Bought, true, true));
        let nice = RavioItem::from_grant_id(item.nice_grant_id()).unwrap();
        assert_eq!((nice.item, nice.tier, nice.paid_shop_grant, nice.refresh_hud), (item, RavioTier::Nice, false, true));
    }
    let special = RavioItem::from_grant_id(0x5F).unwrap();
    assert_eq!((special.item, special.tier, special.paid_shop_grant, special.refresh_hud), (RavioItem::Slot07, RavioTier::Rented, false, false));
    assert_eq!(RavioTier::from_u8(RavioTier::Nice.as_u8()), Some(RavioTier::Nice));
    assert_eq!(RavioTier::from_u8(4), None);
}

#[test]
fn scenario_1_simultaneous_identical_purchases_and_rentals_deduct_once() {
    let now = Instant::now();
    let mut host = new_host(1000);
    let mut a = SimPeer::new(MAC_A, 20, 1000);
    let mut b = SimPeer::new(MAC_B, 30, 1000);

    let req_a = a.optimistic_purchase(RavioItem::Slot02, RavioTier::Rented, 50, now);
    let req_b = b.optimistic_purchase(RavioItem::Slot02, RavioTier::Rented, 50, now);

    let out_a = host.handle_msg(MAC_A, req_a, now).unwrap();
    assert!(matches!(out_a.as_slice(), [RavioMsg::Commit { item: RavioItem::Slot02, new_tier: RavioTier::Rented, slot_epoch: 1, price_paid: 50, balance: 950, .. }]));
    for &msg in &out_a {
        a.receive(HOST_MAC, msg);
        b.receive(HOST_MAC, msg);
    }

    let out_b = host.handle_msg(MAC_B, req_b, now).unwrap();
    assert!(matches!(out_b.as_slice(), [RavioMsg::Reject { reason: RavioRejectReason::AlreadyOwned { current_tier: RavioTier::Rented }, revoke_item: false, balance: 950, .. }]));
    let plan_b = b.receive(HOST_MAC, out_b[0]);
    assert!(plan_b.slot_ops.is_empty());
    assert_eq!((host.ledger.balance, a.ram_rupees, b.ram_rupees), (950, 950, 950));
    assert_eq!((a.ram_slots[0], b.ram_slots[0]), (RavioTier::Rented, RavioTier::Rented));

    let buy_a = a.optimistic_purchase(RavioItem::Slot02, RavioTier::Bought, 800, now);
    let buy_b = b.optimistic_purchase(RavioItem::Slot02, RavioTier::Bought, 800, now);
    let out_buy_a = host.handle_msg(MAC_A, buy_a, now).unwrap();
    for &msg in &out_buy_a {
        a.receive(HOST_MAC, msg);
        b.receive(HOST_MAC, msg);
    }
    let out_buy_b = host.handle_msg(MAC_B, buy_b, now).unwrap();
    assert!(matches!(out_buy_b.as_slice(), [RavioMsg::Reject { reason: RavioRejectReason::AlreadyOwned { current_tier: RavioTier::Bought }, revoke_item: false, balance: 150, .. }]));
    b.receive(HOST_MAC, out_buy_b[0]);
    assert_eq!((host.ledger.balance, a.ram_rupees, b.ram_rupees), (150, 150, 150));
    assert_eq!((a.ram_slots[0], b.ram_slots[0]), (RavioTier::Bought, RavioTier::Bought));
}

#[test]
fn scenario_2_two_different_300_rupee_purchases_on_500_refuse_second_and_revoke() {
    let now = Instant::now();
    let mut host = new_host(500);
    let mut a = SimPeer::new(MAC_A, 20, 500);
    let mut b = SimPeer::new(MAC_B, 30, 500);

    let req_a = a.optimistic_purchase(RavioItem::Slot02, RavioTier::Bought, 300, now);
    let req_b = b.optimistic_purchase(RavioItem::Slot03, RavioTier::Bought, 300, now);

    let out_a = host.handle_msg(MAC_A, req_a, now).unwrap();
    for &msg in &out_a {
        a.receive(HOST_MAC, msg);
        b.receive(HOST_MAC, msg);
    }

    let out_b = host.handle_msg(MAC_B, req_b, now).unwrap();
    assert!(matches!(out_b.as_slice(), [RavioMsg::Reject { reason: RavioRejectReason::InsufficientFunds { available: 200 }, revoke_item: true, balance: 200, .. }]));
    let plan_b = b.receive(HOST_MAC, out_b[0]);
    assert!(plan_b.slot_ops.contains(&RavioSlotOp::RevertUnpaid { item: RavioItem::Slot03, prev_tier: RavioTier::None }));
    assert!(matches!(plan_b.rejected, Some((_, RavioRejectReason::InsufficientFunds { available: 200 }, true))));

    assert_eq!((host.ledger.balance, a.ram_rupees, b.ram_rupees), (200, 200, 200));
    assert_eq!(a.ram_slots[RavioItem::Slot02.index()], RavioTier::Bought);
    assert_eq!(b.ram_slots[RavioItem::Slot02.index()], RavioTier::Bought);
    assert_eq!(a.ram_slots[RavioItem::Slot03.index()], RavioTier::None);
    assert_eq!(b.ram_slots[RavioItem::Slot03.index()], RavioTier::None);
}

#[test]
fn scenario_3_refused_purchase_never_grants_item_pre_reserve_and_optimistic_rollback() {
    let now = Instant::now();
    let mut host = new_host(500);
    let mut a = SimPeer::new(MAC_A, 20, 500);
    let mut b = SimPeer::new(MAC_B, 30, 500);

    let res_a = a.client.request_reserve(RavioItem::Slot04, RavioTier::Bought, 300, now).unwrap();
    let out_res_a = host.handle_msg(MAC_A, res_a, now).unwrap();
    let plan_a = a.receive(HOST_MAC, out_res_a[0]);
    let (item_a, res_id_a) = plan_a.granted_reservation.unwrap();
    assert_eq!(item_a, RavioItem::Slot04);
    assert_eq!(host.ledger.available_balance(), 200);

    let res_b_same = b.client.request_reserve(RavioItem::Slot04, RavioTier::Bought, 300, now).unwrap();
    let out_same = host.handle_msg(MAC_B, res_b_same, now).unwrap();
    assert!(matches!(out_same.as_slice(), [RavioMsg::Reject { reason: RavioRejectReason::ReservedByOther { item: RavioItem::Slot04 }, revoke_item: false, .. }]));
    b.receive(HOST_MAC, out_same[0]);

    let res_b_other = b.client.request_reserve(RavioItem::Slot06, RavioTier::Bought, 300, now).unwrap();
    let out_other = host.handle_msg(MAC_B, res_b_other, now).unwrap();
    assert!(matches!(out_other.as_slice(), [RavioMsg::Reject { reason: RavioRejectReason::InsufficientFunds { available: 200 }, revoke_item: false, .. }]));
    b.receive(HOST_MAC, out_other[0]);
    assert_eq!((b.ram_rupees, b.ram_slots[RavioItem::Slot06.index()]), (500, RavioTier::None));

    let buy_a = a.client.request_purchase(RavioItem::Slot04, RavioTier::Bought, 300, Some(res_id_a), false, now).unwrap();
    let out_buy_a = host.handle_msg(MAC_A, buy_a, now).unwrap();
    for &msg in &out_buy_a {
        a.receive(HOST_MAC, msg);
        b.receive(HOST_MAC, msg);
    }
    assert_eq!((host.ledger.balance, a.ram_rupees, b.ram_rupees), (200, 200, 200));

    let rent_b = b.optimistic_purchase(RavioItem::Slot06, RavioTier::Rented, 50, now);
    let out_rent = host.handle_msg(MAC_B, rent_b, now).unwrap();
    for &msg in &out_rent {
        a.receive(HOST_MAC, msg);
        b.receive(HOST_MAC, msg);
    }
    let bad_upgrade = b.optimistic_purchase(RavioItem::Slot06, RavioTier::Bought, 800, now);
    let out_bad = host.handle_msg(MAC_B, bad_upgrade, now).unwrap();
    let plan_revert = b.receive(HOST_MAC, out_bad[0]);
    assert!(plan_revert.slot_ops.contains(&RavioSlotOp::RevertUnpaid { item: RavioItem::Slot06, prev_tier: RavioTier::Rented }));
    assert_eq!((b.ram_rupees, b.ram_slots[RavioItem::Slot06.index()]), (150, RavioTier::Rented));
}

#[test]
fn scenario_4_and_5_rental_to_purchase_individual_death_vs_team_wipe() {
    let now = Instant::now();
    assert!(!suppress_reclaim(false, false, false, false));
    assert!(suppress_reclaim(false, true, false, true));
    assert!(suppress_reclaim(false, false, true, true));
    assert!(!suppress_reclaim(false, false, false, true));

    let mut host = new_host(2000);
    let mut a = SimPeer::new(MAC_A, 20, 2000);
    let mut b = SimPeer::new(MAC_B, 30, 2000);

    let r1 = a.optimistic_purchase(RavioItem::Slot02, RavioTier::Rented, 50, now);
    let r2 = b.optimistic_purchase(RavioItem::Slot03, RavioTier::Rented, 50, now);
    for msg in host.handle_msg(MAC_A, r1, now).unwrap().into_iter().chain(host.handle_msg(MAC_B, r2, now).unwrap()) {
        a.receive(HOST_MAC, msg);
        b.receive(HOST_MAC, msg);
    }
    let buy1 = a.optimistic_purchase(RavioItem::Slot02, RavioTier::Bought, 800, now);
    for msg in host.handle_msg(MAC_A, buy1, now).unwrap() {
        a.receive(HOST_MAC, msg);
        b.receive(HOST_MAC, msg);
    }
    assert_eq!((a.ram_slots[0], a.ram_slots[1]), (RavioTier::Bought, RavioTier::Rented));

    assert!(suppress_reclaim(false, true, false, true));
    assert_eq!(host.ledger.slot(RavioItem::Slot03).tier, RavioTier::Rented);

    assert!(!suppress_reclaim(false, false, false, true));
    let wipe = host.on_team_wipe().unwrap();
    let plan_a = a.receive(HOST_MAC, wipe);
    let plan_b = b.receive(HOST_MAC, wipe);
    assert!(plan_a.slot_ops.contains(&RavioSlotOp::ReclaimRented { item: RavioItem::Slot03 }));
    assert!(plan_b.slot_ops.contains(&RavioSlotOp::ReclaimRented { item: RavioItem::Slot03 }));

    assert_eq!(host.ledger.slot(RavioItem::Slot02).tier, RavioTier::Bought);
    assert_eq!(host.ledger.slot(RavioItem::Slot03).tier, RavioTier::None);
    assert_eq!(host.ledger.slot(RavioItem::Slot03).slot_epoch, 2);
    assert_eq!((a.ram_slots[0], a.ram_slots[1]), (RavioTier::Bought, RavioTier::None));
    assert_eq!((b.ram_slots[0], b.ram_slots[1]), (RavioTier::Bought, RavioTier::None));
}

#[test]
fn scenario_6_disconnect_during_transaction_releases_reservation_and_converges_on_reconnect() {
    let t0 = Instant::now();
    let mut host = new_host(500);
    let mut a = SimPeer::new(MAC_A, 20, 500);
    let mut b = SimPeer::new(MAC_B, 30, 500);

    let res_a = a.client.request_reserve(RavioItem::Slot07, RavioTier::Bought, 300, t0).unwrap();
    let out_res = host.handle_msg(MAC_A, res_a, t0).unwrap();
    a.receive(HOST_MAC, out_res[0]);
    assert_eq!(host.ledger.available_balance(), 200);

    assert_eq!(host.on_peer_disconnected(MAC_A), 1);
    assert_eq!(host.ledger.available_balance(), 500);

    let buy_b = b.optimistic_purchase(RavioItem::Slot07, RavioTier::Bought, 300, t0 + Duration::from_secs(1));
    let out_b = host.handle_msg(MAC_B, buy_b, t0 + Duration::from_secs(1)).unwrap();
    b.receive(HOST_MAC, out_b[0]);

    let req_a_lost_ack = a.optimistic_purchase(RavioItem::Slot08, RavioTier::Rented, 50, t0 + Duration::from_secs(2));
    let _committed_while_disconnected = host.handle_msg(MAC_A, req_a_lost_ack, t0 + Duration::from_secs(2)).unwrap();

    let recon = a.client.on_reconnect(t0 + Duration::from_secs(5));
    assert_eq!(recon.len(), 2);
    for out in recon {
        for reply in host.handle_msg(MAC_A, out, t0 + Duration::from_secs(5)).unwrap() {
            a.receive(HOST_MAC, reply);
        }
    }
    assert_eq!((host.ledger.balance, a.ram_rupees), (150, 150));
    assert_eq!(a.ram_slots[RavioItem::Slot07.index()], RavioTier::Bought);
    assert_eq!(a.ram_slots[RavioItem::Slot08.index()], RavioTier::Rented);

    let res_b = b.client.request_reserve(RavioItem::Slot09, RavioTier::Rented, 50, t0 + Duration::from_secs(6)).unwrap();
    let out_res_b = host.handle_msg(MAC_B, res_b, t0 + Duration::from_secs(6)).unwrap();
    let (_, res_id) = b.receive(HOST_MAC, out_res_b[0]).granted_reservation.unwrap();
    let cancel_ok = b.client.request_cancel_reserve(RavioItem::Slot09, res_id, t0 + Duration::from_secs(7)).unwrap();
    let out_cancel_ok = host.handle_msg(MAC_B, cancel_ok, t0 + Duration::from_secs(7)).unwrap();
    assert!(matches!(out_cancel_ok.as_slice(), [RavioMsg::ReserveCancelled { item: RavioItem::Slot09, reservation_id, available_balance: 150, .. }] if *reservation_id == res_id));
    b.receive(HOST_MAC, out_cancel_ok[0]);
    assert!(b.client.active_reservations.is_empty());

    let res_b2 = b.client.request_reserve(RavioItem::Slot09, RavioTier::Rented, 50, t0 + Duration::from_secs(8)).unwrap();
    let out_res_b2 = host.handle_msg(MAC_B, res_b2, t0 + Duration::from_secs(8)).unwrap();
    let (_, res_id2) = b.receive(HOST_MAC, out_res_b2[0]).granted_reservation.unwrap();
    assert_eq!(host.expire_reservations(t0 + Duration::from_secs(8) + RESERVATION_TTL), 1);
    let cancel_after_expire = b.client.request_cancel_reserve(RavioItem::Slot09, res_id2, t0 + Duration::from_secs(19)).unwrap();
    assert!(matches!(host.handle_msg(MAC_B, cancel_after_expire, t0 + Duration::from_secs(19)).unwrap().as_slice(), [RavioMsg::Reject { reason: RavioRejectReason::ReservationInvalid, .. }]));
}

#[test]
fn scenario_7_reconnect_and_stale_snapshot_never_resurrect_wiped_rental() {
    let now = Instant::now();
    let mut host = new_host(1000);
    let mut a = SimPeer::new(MAC_A, 20, 1000);
    let mut c = SimPeer::new(MAC_C, 40, 0);

    let rent = a.optimistic_purchase(RavioItem::Slot09, RavioTier::Rented, 50, now);
    for msg in host.handle_msg(MAC_A, rent, now).unwrap() {
        a.receive(HOST_MAC, msg);
    }
    let pre_wipe_bytes = host.build_snapshot().unwrap().encode().unwrap();
    let mut missed_wipe = SimPeer::new(MAC_B, 30, 1000);
    let _ = missed_wipe.client.merge_snapshot(&pre_wipe_bytes).unwrap();
    missed_wipe.ram_slots[RavioItem::Slot09.index()] = RavioTier::Rented;

    let wipe = host.on_team_wipe().unwrap();
    a.receive(HOST_MAC, wipe);
    assert_eq!((a.client.slot(RavioItem::Slot09).tier, a.client.slot(RavioItem::Slot09).slot_epoch), (RavioTier::None, 2));

    let recon_resync = host.build_resync(RavioResyncReason::Reconnect).unwrap();
    let recon_plan = missed_wipe.receive(HOST_MAC, recon_resync);
    assert!(recon_plan.slot_ops.contains(&RavioSlotOp::ReclaimRented { item: RavioItem::Slot09 }));
    assert_eq!(missed_wipe.ram_slots[RavioItem::Slot09.index()], RavioTier::None);

    let stale_plan = a.client.merge_snapshot(&pre_wipe_bytes).unwrap();
    a.apply_plan(&stale_plan);
    assert_eq!(a.ram_slots[RavioItem::Slot09.index()], RavioTier::None);
    assert_eq!(a.client.slot(RavioItem::Slot09).slot_epoch, 2);

    let mut higher_seq_pre_wipe = RavioSnapshot::decode_checked(&pre_wipe_bytes).unwrap();
    higher_seq_pre_wipe.seq = 99;
    let higher_plan = a.client.merge_snapshot(&higher_seq_pre_wipe.encode().unwrap()).unwrap();
    a.apply_plan(&higher_plan);
    assert_eq!((a.ram_slots[RavioItem::Slot09.index()], a.client.slot(RavioItem::Slot09).slot_epoch), (RavioTier::None, 2));
    a.client.last_seq = 2;

    let (tier_v1, epoch_v1, op_v1) = merge_ravio_slot(RavioItem::Slot09, RavioTier::None, 2, RavioTier::Rented, 0);
    assert_eq!((tier_v1, epoch_v1, op_v1), (RavioTier::None, 2, None));
    assert_eq!(next_rent_epoch(2), 3);
    assert_eq!(next_wipe_epoch(3), 4);

    let buy = a.optimistic_purchase(RavioItem::Slot0A, RavioTier::Bought, 400, now);
    for msg in host.handle_msg(MAC_A, buy, now).unwrap() {
        a.receive(HOST_MAC, msg);
    }
    let live_bytes = host.build_snapshot().unwrap().encode().unwrap();
    let join_plan = c.client.merge_snapshot(&live_bytes).unwrap();
    c.apply_plan(&join_plan);
    assert_eq!((c.ram_rupees, c.ram_slots[RavioItem::Slot09.index()], c.ram_slots[RavioItem::Slot0A.index()]), (550, RavioTier::None, RavioTier::Bought));

    let mut corrupt = live_bytes.clone();
    let last = corrupt.len() - 1;
    corrupt[last] ^= 0xFF;
    assert!(RavioSnapshot::decode_checked(&corrupt).is_err());
    assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
}

#[test]
fn scenario_8_retransmission_and_last_tx_guard_prevent_double_debit_and_forged_tag_isolation() {
    let t0 = Instant::now();
    let mut host = new_host(5000);
    let mut a = SimPeer::new(MAC_A, 77, 5000);

    let req = a.optimistic_purchase(RavioItem::Slot0B, RavioTier::Rented, 50, t0);
    let first = host.handle_msg(MAC_A, req, t0).unwrap();
    let retry = a.client.poll_retransmits(t0 + TX_RETRANSMIT_AFTER);
    assert_eq!(retry, vec![req]);
    let replay = host.handle_msg(MAC_A, retry[0], t0 + TX_RETRANSMIT_AFTER).unwrap();
    assert_eq!(first, replay);
    assert_eq!((host.ledger.balance, host.ledger.seq), (4950, 1));

    let forged_same_tag = RavioTxEnvelope {
        tx_id: 1,
        sender_tag: 77,
        epoch: 1,
        tx: RavioTx::Purchase { item: RavioItem::Slot02, target_tier: RavioTier::Rented, price: 50, reservation_id: None },
    };
    let out_forged = host.handle_msg(MAC_B, RavioMsg::Request(forged_same_tag), t0).unwrap();
    assert!(matches!(out_forged.as_slice(), [RavioMsg::Commit { req_mac: MAC_B, item: RavioItem::Slot02, balance: 4900, seq: 2, .. }]));

    for i in 2..=(MAX_SEEN_TX as u32 + 25) {
        let env = RavioTxEnvelope {
            tx_id: i,
            sender_tag: 77,
            epoch: 1,
            tx: RavioTx::Purchase { item: RavioItem::Slot0B, target_tier: RavioTier::Rented, price: 50, reservation_id: None },
        };
        let _ = host.handle_msg(MAC_A, RavioMsg::Request(env), t0).unwrap();
    }
    assert_eq!(host.ledger.seen_tx_len(), MAX_SEEN_TX);
    assert!(host.ledger.last_tx_len() <= MAX_LAST_TX);
    let evicted_old = host.handle_msg(MAC_A, req, t0).unwrap();
    assert!(matches!(evicted_old.as_slice(), [RavioMsg::Reject { reason: RavioRejectReason::DuplicateTx, revoke_item: false, balance: 4900, .. }]));

    let mut stalled = SimPeer::new(MAC_C, 99, 500);
    let _ = stalled.optimistic_purchase(RavioItem::Slot03, RavioTier::Rented, 50, t0);
    let mut clock = t0;
    for _ in 0..MAX_TX_RETRIES {
        clock += TX_RETRANSMIT_AFTER;
        assert_eq!(stalled.client.poll_retransmits(clock).len(), 1);
    }
    clock += TX_RETRANSMIT_AFTER;
    let gave_up = stalled.client.poll_retransmits(clock);
    assert!(matches!(gave_up.as_slice(), [RavioMsg::ResyncRequest { sender_tag: 99, .. }]));
    assert!(stalled.client.pending_local.is_empty());
}

#[test]
fn scenario_9_nice_upgrade_survives_death_team_wipe_stale_snapshot_f8_and_late_join() {
    let now = Instant::now();
    let mut host = new_host(1000);
    let mut a = SimPeer::new(MAC_A, 20, 1000);
    let mut late = SimPeer::new(MAC_C, 40, 0);

    let bad_nice = a.client.request_nice_upgrade(RavioItem::Slot02, now).unwrap();
    let out_bad = host.handle_msg(MAC_A, bad_nice, now).unwrap();
    assert!(matches!(out_bad.as_slice(), [RavioMsg::Reject { reason: RavioRejectReason::InvalidTransition { current_tier: RavioTier::None, requested_tier: RavioTier::Nice }, .. }]));
    a.receive(HOST_MAC, out_bad[0]);

    let buy = a.optimistic_purchase(RavioItem::Slot02, RavioTier::Bought, 800, now);
    for msg in host.handle_msg(MAC_A, buy, now).unwrap() {
        a.receive(HOST_MAC, msg);
    }
    let pre_nice_snap = host.build_snapshot().unwrap().encode().unwrap();

    let nice_msg = host.record_nice_upgrade(RavioItem::Slot02, now).unwrap();
    assert!(matches!(nice_msg, RavioMsg::Commit { item: RavioItem::Slot02, new_tier: RavioTier::Nice, price_paid: 0, balance: 200, .. }));
    a.receive(HOST_MAC, nice_msg);
    assert_eq!(a.ram_slots[0], RavioTier::Nice);

    let wipe = host.on_team_wipe().unwrap();
    a.receive(HOST_MAC, wipe);
    assert_eq!((host.ledger.slot(RavioItem::Slot02).tier, a.ram_slots[0]), (RavioTier::Nice, RavioTier::Nice));

    let f8 = host.on_host_savestate_loaded().unwrap();
    a.receive(HOST_MAC, f8);
    assert_eq!((host.ledger.slot(RavioItem::Slot02).tier, a.ram_slots[0]), (RavioTier::Nice, RavioTier::Nice));

    let stale = a.client.merge_snapshot(&pre_nice_snap).unwrap();
    a.apply_plan(&stale);
    assert_eq!(a.ram_slots[0], RavioTier::Nice);

    let resync = host.build_resync(RavioResyncReason::Initial).unwrap();
    late.receive(HOST_MAC, resync);
    assert_eq!((late.ram_rupees, late.ram_slots[0]), (200, RavioTier::Nice));
}

#[test]
fn solo_mode_paused_host_f8_spoof_and_postcard_roundtrip() {
    let now = Instant::now();
    let mut solo = RavioClient::new_solo(300);
    assert_eq!(solo.binding().mode(), RavioMode::Solo);
    assert!(solo.binding().is_solo());
    assert!(solo.request_purchase(RavioItem::Slot02, RavioTier::Rented, 50, None, true, now).is_none());

    let mut host = new_host(600);
    let mut a = SimPeer::new(MAC_A, 20, 600);
    let mut b = SimPeer::new(MAC_B, 30, 600);

    let r1 = a.optimistic_purchase(RavioItem::Slot02, RavioTier::Rented, 50, now);
    let r2 = b.optimistic_purchase(RavioItem::Slot03, RavioTier::Bought, 400, now);
    for msg in host.handle_msg(MAC_A, r1, now).unwrap().into_iter().chain(host.handle_msg(MAC_B, r2, now).unwrap()) {
        a.receive(HOST_MAC, msg);
        b.receive(HOST_MAC, msg);
    }
    assert!(host.pending_host_ram_reconcile);
    host.record_local_cheat_delta(1000);
    let mut host_ram_slots = [RavioTier::None; 9];
    let reconcile = host.plan_host_ram_reconcile(1600, host_ram_slots);
    assert_eq!(reconcile.op_wallet_delta, -450);
    apply_slot_ops(&mut host_ram_slots, &reconcile.slot_ops);
    assert_eq!((host_ram_slots[0], host_ram_slots[1]), (RavioTier::Rented, RavioTier::Bought));
    assert!(!host.pending_host_ram_reconcile);

    let pre_f8_req = a.optimistic_purchase(RavioItem::Slot04, RavioTier::Rented, 50, now);
    let f8 = host.on_host_savestate_loaded().unwrap();
    assert!(matches!(f8, RavioMsg::Resync { epoch: 2, balance: 150, reason: RavioResyncReason::HostSavestate, .. }));
    let rejected = host.handle_msg(MAC_A, pre_f8_req, now).unwrap();
    assert!(matches!(rejected.as_slice(), [RavioMsg::Reject { reason: RavioRejectReason::StaleEpoch, revoke_item: true, .. }, RavioMsg::Resync { epoch: 2, balance: 150, .. }]));
    let p0 = a.receive(HOST_MAC, rejected[0]);
    assert_eq!((p0.dropped_stale_pending, p0.resync_requested), (1, true));
    assert!(matches!(p0.outbound.as_slice(), [RavioMsg::ResyncRequest { sender_tag: 20, .. }]));
    assert!(matches!(p0.rejected, Some((_, RavioRejectReason::StaleEpoch, true))));
    let _ = a.receive(HOST_MAC, rejected[1]);
    assert_eq!((a.ram_rupees, a.ram_slots[RavioItem::Slot04.index()], a.client.epoch), (150, RavioTier::None, 2));
    assert!(host.binding().is_host());
    assert_eq!(a.client.on_authoritative_msg(HOST_MAC, pre_f8_req), Err(RavioError::InvalidRequest));

    let fake_commit = RavioMsg::Commit {
        from_host_epoch: 2,
        seq: 99,
        req_mac: MAC_B,
        req_sender_tag: 30,
        req_tx_id: 1,
        item: RavioItem::Slot06,
        new_tier: RavioTier::Nice,
        slot_epoch: 1,
        price_paid: 0,
        balance: 9999,
    };
    assert_eq!(a.client.on_authoritative_msg(MAC_B, fake_commit), Err(RavioError::SpoofedAuthority { expected: Some(HOST_MAC), got: MAC_B }));
    assert_eq!(host.handle_msg(MAC_A, fake_commit, now), Err(RavioError::SpoofedAuthority { expected: Some(HOST_MAC), got: MAC_A }));
    let mut unbound = RavioHost::new(RavioAuthority::None, 500, 1);
    assert_eq!(unbound.handle_msg(MAC_A, pre_f8_req, now), Err(RavioError::NotHost));
    assert_eq!((a.client.spoofed_count, host.spoofed_count, unbound.spoofed_count), (1, 1, 1));

    a.client.record_local_cheat_delta(500);
    a.ram_rupees = apply_op_wallet_delta(a.ram_rupees, 500);
    let sync = host.build_resync(RavioResyncReason::Reconnect).unwrap();
    a.receive(HOST_MAC, sync);
    assert_eq!((host.ledger.balance, a.ram_rupees), (150, 650));

    let sample_msgs = [pre_f8_req, f8, fake_commit];
    assert!(pre_f8_req.sane(20));
    assert!(f8.sane(10));
    for msg in sample_msgs {
        let bytes = postcard::to_allocvec(&msg).unwrap();
        assert!(bytes.len() < 256);
        assert_eq!(postcard::from_bytes::<RavioMsg>(&bytes).unwrap(), msg);
    }
}
