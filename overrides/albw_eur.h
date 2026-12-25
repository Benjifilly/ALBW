#ifndef FRESC_ALBW_EUR_H
#define FRESC_ALBW_EUR_H

#include <stdint.h>

#define ALBW_EUR_TITLE_ID 0x00040000000EC400ULL

/* Post-.bss scratchpad before 0x007B0000, shared with Fresc's Rust side. */
#define ALBW_SCRATCH_HEARTBEAT     0x007AFD00u
#define ALBW_SCRATCH_PLAYER_PTR    0x007AFD04u
#define ALBW_SCRATCH_UPDATE_CALLS  0x007AFD08u
#define ALBW_SCRATCH_COLOUR_CALLS  0x007AFD0Cu
#define ALBW_SCRATCH_HOOK_VERSION  0x007AFD1Cu
#define ALBW_SCRATCH_WARP_REQUEST  0x007AFD20u
#define ALBW_SCRATCH_WARP_DONE     0x007AFD24u
#define ALBW_SCRATCH_WARP_RESULT   0x007AFD28u
#define ALBW_SCRATCH_WARP_SCENE    0x007AFD2Cu
#define COOP_SOUND_SCRATCH         0x007AFF90u /* 8 bytes: { ALBW_SOUND_VTABLE, cstr_addr } */

#define ALBW_HOOK_VERSION 19u

/* The co-op mailbox, in the padding after the game's data (data and BSS end
   at 0x007AFA44, the mapping at 0x007B0000), which FRESC fills with the
   other players' Links. See crates/zakuro/src/albw_coop.rs. The magic
   changes with each layout. */
#define COOP_BASE          0x007AFB00u
#define COOP_MAGIC         0x37504346u /* "FCP7" */
/* the look of the player's own Link: 0 to 2 a frame of the game's tunic,
   3 and on a dye, anything else his own */
#define COOP_LOCAL_COLOUR  (COOP_BASE + 0x04u)
#define COOP_SLOTS         2u
#define COOP_SLOT_BASE     (COOP_BASE + 0x20u)
#define COOP_SLOT_SIZE     0xD8u

/* The dyes, ALBW's copies of the game's tunic resource (albw_dye.rs): the
   resource they were made from, the model of the player's they were made
   for, how many, and each one's resource. */
#define COOP_DYE_BLOCK     (COOP_BASE + 0x08u)
#define COOP_DYE_SOURCE    (COOP_BASE + 0x0Cu)
#define COOP_DYE_OWNER     (COOP_BASE + 0x10u)
#define COOP_DYE_COUNT     (COOP_BASE + 0x14u)
#define COOP_DYE_TABLE     0x007AFCD0u
#define COOP_DYES_MOST     8u
#define COOP_SLOT_CALLS    0x007AFCF0u /* u32[2]: coop_slot passes per slot */
#define COOP_FRAME_CALLS   0x007AFCF8u /* u32: coop_frame passes into slot loop */
#define COOP_FRAME_HEARTBEAT 0x007AFCFCu /* u32: last heartbeat handled by coop_frame */

/* A heap of our own in linear memory for the swords and shields the
   others hold, because the local body's heap only fits one of them. */
#define COOP_HELD_HEAP_BLOCK (COOP_BASE + 0x18u)
#define COOP_HELD_HEAP       (COOP_BASE + 0x1Cu)
#define COOP_HELD_HEAP_SIZE  0x00080000u

/* After the 8-byte sound scratch. Only the second remote body uses this. */
#define COOP_SECOND_BODY_BLOCK 0x007AFF98u
#define COOP_SECOND_BODY_HEAP  0x007AFF9Cu
#define COOP_SECOND_BODY_SIZE  0x00020000u

/* What the others hold, sword then shield, after the warp's scratch. */
#define COOP_HELD_BASE      0x007AFD40u
#define COOP_HELD_SLOT_SIZE 0xC0u
#define COOP_HELD_SIZE      0x60u
#define HELD_WANTED   0x00u /* 1 shown, 2 not loaded here, 0 nothing */
#define HELD_VARIANT  0x04u
#define HELD_WRAPPER  0x08u /* Player+630 or +658 of the player's own */
#define HELD_INDEX    0x0Cu /* which of the wrapper's models */
#define HELD_SOURCE   0x10u /* that model */
#define HELD_RESOURCE 0x14u /* and its resource */
#define HELD_MATRIX   0x18u
#define HELD_SCALE    0x48u
#define HELD_MODEL    0x54u /* the hook's own from here */
#define HELD_BUILT    0x58u
#define HELD_STATUS   0x5Cu /* u16: 1 drawn, 2 hidden, 3 not loaded, 5 heap unknown, 6 heap full, 7 not built */
#define HELD_TRIES    0x5Eu /* u16 */
#define COOP_HELD_DESCRIPTOR 0x007AFEC0u
/* Persistent hook-only state in the tail of the 0x007AF000 mapping (saved/restored with savestates). */
#define COOP_SLOT_SHOWN_BASE    0x007AFF00u /* u32[2]: 0 hidden, 1 shown, 0xFF unknown */
#define COOP_HELD_SHOWN_BASE    0x007AFF08u /* u32[4]: 0 hidden, 1 shown */
#define COOP_LOCAL_APPLIED_BODY 0x007AFF18u
#define COOP_LOCAL_APPLIED_LOOK 0x007AFF1Cu
#define COOP_FRAME_DONE         0x007AFF20u
/* Per-slot, per-layer animation event sequences so same-ID retriggers and exact transitions fire cleanly. */
#define COOP_SLOT_ANIM_SEQ_BASE     0x007AFF24u /* u32[4]: slot * 2 + layer */
#define COOP_SLOT_ANIM_APPLIED_BASE 0x007AFF34u /* u32[4]: hook's last applied seq */

/* Private visual particles and 3D sound sync (FRESCEFX linear block + ExpHeap at block + 0xB000). */
#define COOP_EFX_HEAP_BLOCK   0x007AFF44u /* vaddr of 1 MiB FRESCEFX block */
#define COOP_EFX_HEAP         0x007AFF48u /* guest ExpHeap* at block + 0xB000 */
#define COOP_EFX_HEAP_SIZE    0x00100000u
#define COOP_EFX_TX           0x007AFF4Cu /* active publish table in FRESCEFX, or 0 */
#define COOP_EFX_RETIRED      0x007AFF50u /* set 1 by unload guards before scene EFLK teardown */
#define COOP_EFX_RETIRED_HB   0x007AFF54u /* heartbeat when unload guard ran */
#define COOP_EFX_MGR_PRIVATE  0x007AFF58u /* block + 0x180 cloned EFLK manager */
#define COOP_EFX_MGR_SRC      0x007AFF5Cu /* live local EFLK manager cloned from */
#define COOP_EFX_RING_HEAD    0x007AFF60u /* monotonic seq written by 0x00110DF0 hook */
#define COOP_EFX_BANK0        0x007AFF64u /* reserved/legacy mirror of bank slot 0..1 */
#define COOP_EFX_PARSER0      0x007AFF6Cu /* reserved/legacy mirror of parser slot 0..1 */
#define COOP_EFX_ACTIVE_CNT   0x007AFF74u /* u32: currently active private EFLK instances */
#define COOP_EFX_BANK_STATUS  0x007AFF78u /* u32: (err_hi16 | prepared_bank_count) */

/* The shared world (albw_world.c, crates/zakuro/src/albw_world.rs): a 64 KiB
   linear block FRESC allocates, marked FRESCWLD. */
#define COOP_WORLD_BLOCK      0x007AFF7Cu
#define WLD_SIZE              0x00010000u
#define WLD_COUNTERS          0x0010u /* u32[12]: cut, shrub, spawn, construct, lottery, suppressed, done, failed, death, kill, bound, captured */
#define WLD_REPLAYING         0x0040u /* u32: a replayed cut runs, its drops are not drawn */
#define WLD_SCOPE_SOURCE      0x0044u /* actor whose break draws drops now */
#define WLD_SCOPE_HB          0x0048u
#define WLD_SCOPE_INDEX       0x004Cu /* instance, 0xFFFFFFFF unknown */
#define WLD_DEATH_HB          0x0050u /* an enemy dies now, its drops stay its own */
#define WLD_WALLET_APPLIED    0x0058u /* u32: the rupees the others' commands moved, for FRESC to tell apart */
#define WLD_GIVING            0x005Cu /* an item given on the others' word, not to be told back */
#define WLD_WALLET_IN_FLIGHT  0x0060u /* u32: 1 while OP_WALLET runs ALBW_FN_WALLET_ADD */
#define WLD_WALLET_PLAYER     0x0064u /* u32: player ptr captured before ALBW_FN_WALLET_ADD */
#define WLD_WALLET_BEFORE     0x0068u /* u32: wallet u16 before ALBW_FN_WALLET_ADD */
#define WLD_WALLET_DELTA      0x006Cu /* u32: signed delta passed to ALBW_FN_WALLET_ADD */
#define WLD_CMD_ACTIVE        0x0070u /* u32: seq currently inside world_run(), or 0 */
#define WLD_CMD_WRITTEN       0x0080u /* last command Rust wrote */
#define WLD_CMD_DONE          0x0084u /* last command done */
#define WLD_CMD_NOT_NOW       0x0088u /* u32: count of result == 2 */
#define WLD_CMD_REFUSED       0x008Cu /* u32: count of result == 3 */
#define WLD_CMD_INTERRUPTED   0x0090u /* u32: count of result == 4 (ctx->exit) */
#define WLD_CMD_BASE          0x0100u /* 16 x 0x80 */
#define WLD_CMD_CAP           16u
#define WLD_CMD_SIZE          0x80u
#define WLD_SUPPRESS          0x0900u /* 16 x 0x20: source, index, x, z, until heartbeat */
#define WLD_SUPPRESS_CAP      16u
#define WLD_SUPPRESS_SIZE     0x20u
#define WLD_CUTS_HEAD         0x0B00u
#define WLD_CUTS_BASE         0x0C00u /* 32 x 0x20 */
#define WLD_CUTS_CAP          32u
#define WLD_CUTS_SIZE         0x20u
#define WLD_DROPS_HEAD        0x1000u
#define WLD_DROPS_BASE        0x1100u /* 32 x 0x80 */
#define WLD_DROPS_CAP         32u
#define WLD_DROPS_SIZE        0x80u
#define WLD_BINDINGS          0x2100u /* 32 x 0x20 */
#define WLD_BINDINGS_CAP      32u
#define WLD_BINDING_SIZE      0x20u
#define WLD_DESC              0x2600u /* 0x2C4 descriptor being built */
#define WLD_SOUND             0x2900u /* 8 bytes: a sound's name for 0x14DBF4 */
/* a fallen Link spectating, see albw_life.c */
#define WLD_LIFE              0x3000u
#define LIFE_GHOST            (WLD_LIFE + 0x00u) /* u32: spectating */
#define LIFE_LEASE            (WLD_LIFE + 0x04u) /* u32: frames FRESC renews, counted down by the hook */
#define LIFE_FOLLOW           (WLD_LIFE + 0x08u) /* u32: ride the target */
#define LIFE_TARGET           (WLD_LIFE + 0x0Cu) /* f32[3]: the watched Link */
#define LIFE_GLIDE            (WLD_LIFE + 0x18u) /* f32: the most he moves a frame */
#define LIFE_HIDDEN           (WLD_LIFE + 0x1Cu) /* u32: hidden and invincible by the hook */
#define LIFE_HOOK             (WLD_LIFE + 0x20u) /* u32: frames the hook saw */
#define LIFE_REMOVED          (WLD_LIFE + 0x24u) /* u32: the hook set Player+6BB, out of play */
#define LIFE_MODE             (WLD_LIFE + 0x28u) /* u32: how he rides, LIFE_MODE_* */
#define LIFE_FAR              (WLD_LIFE + 0x2Cu) /* f32: farther than this, put by him at once */
#define LIFE_SNAPS            (WLD_LIFE + 0x3Cu) /* u32: times he was put by him at once */
#define LIFE_MODE_OUT         1u /* out of play by Player+6BB, placed by 0x1DE378 every frame */
#define LIFE_MODE_SNAP        2u /* put by him through 0x1DBE44 when farther than LIFE_FAR */
#define LIFE_MODE_BLIND       4u /* the world's idea of where Link is put off by LIFE_BLIND */
#define LIFE_MODE_UNTOUCH     8u /* his hit volumes (+69B, +6A7, +6B3) kept down after his calc */
#define LIFE_DUMMY            (WLD_LIFE + 0x40u) /* f32[3]: the position the world sees while he spectates */
#define LIFE_POS_PTR          (WLD_LIFE + 0x4Cu) /* u32: the singleton's own +1C, put back after */
#define LIFE_BLIND            (WLD_LIFE + 0x50u) /* f32[3]: how far off the world sees him */
#define LIFE_PLACE            (WLD_LIFE + 0x30u) /* f32[3]: where the hook places him this frame */

#define WLD_PEERS             0x3100u
#define WLD_PEER_COUNT        (WLD_PEERS + 0x00u)
#define WLD_PEER_LEASE        (WLD_PEERS + 0x04u)
#define WLD_PEER_BASE         (WLD_PEERS + 0x10u)
#define WLD_PEER_CAP          8u
#define WLD_PEER_STRIDE       0x10u /* valid: u32, pos: f32[3] */

#define WLD_BLOCKS            0x3200u
#define WLD_BLOCK_COUNT       (WLD_BLOCKS + 0x00u)
#define WLD_BLOCK_LEASE       (WLD_BLOCKS + 0x04u)
#define WLD_BLOCK_BASE        (WLD_BLOCKS + 0x10u)
#define WLD_BLOCK_CAP         16u
#define WLD_BLOCK_STRIDE      0x28u /* handle, vtable, active, lease, x, y, z, yaw, snap, pad */
#define WBLK_HANDLE           0x00u
#define WBLK_VTABLE           0x04u
#define WBLK_ACTIVE           0x08u
#define WBLK_LEASE            0x0Cu
#define WBLK_POS              0x10u
#define WBLK_YAW              0x1Cu
#define WBLK_SNAP             0x20u

#define WLD_LIFE_GUARD        0x3500u
#define LIFE_HAZARDS_BLOCKED  (WLD_LIFE_GUARD + 0x00u)
#define LIFE_PICKUPS_BLOCKED  (WLD_LIFE_GUARD + 0x04u)
#define WLD_BOMB_HIT          0x3540u
#define BOMB_HIT_REQ_SEQ      (WLD_BOMB_HIT + 0x00u)
#define BOMB_HIT_ACK_SEQ      (WLD_BOMB_HIT + 0x04u)
#define BOMB_HIT_DIR          (WLD_BOMB_HIT + 0x08u)
#define BOMB_HIT_APPLIED      (WLD_BOMB_HIT + 0x14u)
#define WLD_WIPE              0x3600u

#define ALBW_FN_SWITCH_STEP_CHECK 0x0055E854u
#define ALBW_FN_PUSH_STATUE_CALC  0x00335774u
#define ALBW_FN_WATER_STATUE_CALC 0x0035CD3Cu
#define ALBW_FN_PLAYER_HAZARD     0x00291834u
#define ALBW_FN_PLAYER_SET_ACTION 0x002D55ACu
#define ALBW_VTABLE_PUSH_STATUE   0x006E2258u
#define ALBW_VTABLE_WATER_STATUE  0x006E3EB8u

/* the routines and data the world uses */
#define ALBW_PTR_WORLD_MGR    0x00706E20u
#define ALBW_OFF_ACTOR_TABLE  0x0003DBC0u /* table, then its end at +8 */
#define ALBW_OFF_ACTOR_HANDLE 0x2CCu
#define ALBW_OFF_ACTOR_PROFILE 0x2D0u
#define ALBW_FN_GRASS_CUT     0x00237288u /* (batch, index, kind) */
#define ALBW_FN_SHRUB_TOUCH   0x00238DD4u /* (record, &attack, position) */
#define ALBW_FN_LOTTERY       0x0014EC00u /* (actor, position, value, table) */
#define ALBW_FN_ENEMY_DEATH   0x004F4974u
#define ALBW_FN_SPAWN_QUEUE   0x004C43B8u /* (world, descriptor) */
#define ALBW_FN_SPAWN_NOW     0x004C4ACCu /* (world, descriptor, 1) */
#define ALBW_FN_CONSTRUCT     0x004C485Cu /* (world, descriptor, flag) -> actor */
#define ALBW_FN_DESC_INIT     0x002DFF58u
#define ALBW_PTR_PROFILES     0x00727C28u
#define ALBW_FN_PLAY_SOUND    0x0014DBF4u /* (actor, &{0x6F5988, name}, position, 0) */
#define ALBW_SOUND_VTABLE     0x006F5988u
#define ALBW_SE_SHRUB_BREAK   0x002399B4u
#define ALBW_SE_SHRUB_CUT     0x002399A4u
#define ALBW_SE_SHIELD_GUARD          0x001DEA38u
#define ALBW_SE_SHIELD_UP             0x0034B184u
#define ALBW_SE_SWORD_SWING           0x004EBAE8u
#define ALBW_SE_SWORD_SWING_360       0x0031E7E4u
#define ALBW_SE_SWORD_SWING_360_LV2   0x0031E818u
#define ALBW_SE_SWORD_CHARGE_FIN      0x0031FF6Cu
#define ALBW_SE_SWORD_PUT_IN          0x004EBA58u
#define ALBW_SE_SWORD_HIT_SWORD       0x00386FB0u
#define ALBW_SE_SWORD_HIT_EN_BOUNCE   0x004FDFCCu
#define ALBW_SE_ARROW_SHOT            0x0028E224u
#define ALBW_SE_HOOKSHOT_SHOT         0x0037767Cu
#define ALBW_SE_BOOMERANG_SHOT        0x0038B47Cu
#define ALBW_SE_HAMMER_HIT            0x00347550u
#define ALBW_SE_ICEROD_SWING          0x00347EC4u
#define ALBW_SE_FIREROD_SET           0x00365EA0u
#define ALBW_SE_SANDROD_SWING         0x00366560u
#define ALBW_SE_TORNADOROD_BLOWUP     0x00366874u
#define ALBW_SE_NET_SWING             0x0038BACCu
#define ALBW_SE_LAMP_SWING            0x0038BA9Cu
#define ALBW_SE_DASH                  0x002D6664u
#define ALBW_SE_DASH_BRAKE            0x002D6EF4u
#define ALBW_SE_THROW_S               0x004EB46Cu
#define ALBW_SE_BOMBS_EXPLOSION       0x00188EE8u
#define ALBW_SE_BOMBS_EXPLOSION_LV2   0x00188EFCu
#define ALBW_GRASS_VTABLE     0x006EE60Cu
#define ALBW_LAWN_VTABLE      0x006EC2D8u
#define ALBW_SHRUB_VTABLE     0x006D7C50u
#define ALBW_POT_VTABLE       0x006EB390u
#define ALBW_ROCK_VTABLE      0x006EC3B4u
#define ALBW_FN_HEAL          0x001DD484u /* (player singleton, quarters, 1) */
#define ALBW_HEART_HEAL_RET   0x004E8858u /* a heart picked up */
#define ALBW_FAIRY_HEAL_RET   0x004E6DECu /* a fairy's heal */
#define ALBW_FN_GIVE_ITEM     0x00344810u /* (item, player), the item-get's only grant */
#define ALBW_FN_WALLET_ADD    0x00255AECu /* (Player+0x40C, signed rupees), within 0..9999 */
#define ALBW_OFF_PLAYER_WALLET 0x40Cu      /* rupees at +0xF0 */
#define ALBW_POT_LOTTERY_RET  0x004BAE2Cu
#define ALBW_ROCK_LOTTERY_RET 0x004D66CCu

#define COOP_EFX_BANKS        32u
#define COOP_EFX_MAX_ACTIVE   32u
#define COOP_EFX_RING_CAP     64u
#define COOP_SND_CAP_CAP      64u
#define COOP_SND_PLAY_CAP     32u

/* Header fields inside FRESCEFX (+0x30..+0x7F). */
#define EFX_HDR_IN_COOP_SPAWN 0x0030u
#define EFX_HDR_SND_REPLAYING 0x0034u
#define EFX_HDR_SND_CAP_HEAD  0x0038u
#define EFX_HDR_SND_PLAY_HEAD 0x003Cu
#define EFX_HDR_SND_PLAY_DONE 0x0040u
#define EFX_HDR_SND_PLAYED    0x0044u
#define EFX_HDR_SND_CAPTURED  0x0048u

#define EFX_OFF_BANK_STATE    0x0080u /* 32 x 8 B: { bank_ptr, parser_ptr } */
#define EFX_OFF_MGR           0x0180u /* 0x40 bytes cloned EFLK manager */
#define EFX_OFF_VTABLE        0x01C0u /* { +0x1C4, 8x NOOP } */
#define EFX_OFF_BANK_INFO     0x0200u /* 32 x 0x80 Rust->C source archive/prefix descriptors */
#define EFX_OFF_DESC_BASE     0x1200u /* 32 x 0x80 bank descriptors */
#define EFX_DESC_SIZE         0x80u
#define EFX_DESC_NAME         0x18u
#define EFX_DESC_MAT          0x38u
#define EFX_DESC_SCALE        0x68u
#define EFX_OFF_ACTIVES       0x2200u /* 32 x 0x20 active private slots */
#define EFX_OFF_TX_A          0x2600u /* 0x40 hdr + 32 x 0x68 records = 0xD40 */
#define EFX_OFF_TX_B          0x3400u
#define EFX_OFF_RING          0x4200u /* 64 x 0xA0 = 0x2800 sender EFLK capture ring */
#define EFX_OFF_SND_CAP       0x6A00u /* 64 x 0x80 = 0x2000 sender 3D sound capture ring */
#define EFX_OFF_SND_PLAY      0x8A00u /* 32 x 0x80 = 0x1000 receiver 3D sound replay ring */
#define EFX_OFF_SCRATCH       0x9A00u /* 0x200 temp SafeString / pos / cstr scratch */
#define EFX_OFF_HEAP_START    0xB000u

/* TX control header (+0x00..+0x3F) and record (+0x40 + i*0x68). */
#define EFX_TX_ACTIVE         0x00u
#define EFX_TX_COURSE         0x04u
#define EFX_TX_STAGE          0x08u
#define EFX_TX_COUNT          0x0Cu
#define EFX_TX_HDR_SIZE       0x40u
#define EFX_REC_SIZE          0x68u
#define EFX_REC_UID           0x00u
#define EFX_REC_KIND          0x04u /* dynamic bank slot 0..31 */
#define EFX_REC_FLAGS         0x08u /* bit 0: one-shot burst */
#define EFX_REC_SELECTORS     0x0Cu /* u32[3] (+0x0C..+0x17) */
#define EFX_REC_MATRIX        0x18u /* float[12] (+0x18..+0x47) */
#define EFX_REC_NAME          0x48u /* char[32] (+0x48..+0x67) */

/* C active slot (+0x2200 + i*0x20). */
#define EFX_ACT_SIZE          0x20u
#define EFX_ACT_UID           0x00u
#define EFX_ACT_HANDLE        0x04u /* u32[2]: instance, generation */
#define EFX_ACT_BANK          0x0Cu
#define EFX_ACT_KIND          0x10u
#define EFX_ACT_FLAGS         0x14u
#define EFX_ACT_STATUS        0x18u /* 0 empty, 1 running, 2 finished */

/* Rust->C per-slot bank source descriptor (+0x0200 + slot*0x80). */
#define EFX_INFO_SIZE         0x80u
#define EFX_INFO_READY        0x00u
#define EFX_INFO_MGR_SRC      0x04u
#define EFX_INFO_HDR_VA       0x08u
#define EFX_INFO_RAW_SIZE     0x0Cu
#define EFX_INFO_CONTEXT      0x10u /* 3 x u32 from source wrapper + 0x20 */
#define EFX_INFO_PREFIX       0x1Cu /* 8 x u32 when live parsed */
#define EFX_INFO_COUNTS       0x3Cu /* 7 x u32 EFLK header counts */
#define EFX_INFO_NAME         0x58u /* char[32] */

/* Sender EFLK spawn/matrix capture ring (+0x4200 + slot*0xA0). */
#define EFX_RING_STRIDE       0xA0u
#define EFX_RING_SEQ          0x00u
#define EFX_RING_ACTOR        0x04u
#define EFX_RING_ACTOR_KIND   0x08u
#define EFX_RING_ACTOR_HANDLE 0x0Cu
#define EFX_RING_BANK         0x10u
#define EFX_RING_INSTANCE     0x14u
#define EFX_RING_GEN          0x18u
#define EFX_RING_CORE         0x1Cu
#define EFX_RING_CORE_GEN     0x20u
#define EFX_RING_HAS_MAT      0x24u
#define EFX_RING_SELECTORS    0x28u /* u32[3] (+0x28..+0x33) */
#define EFX_RING_MATRIX       0x34u /* float[12] (+0x34..+0x63) */
#define EFX_RING_BANK_NAME    0x64u /* char[28] (+0x64..+0x7F) */
#define EFX_RING_NAME         0x80u /* char[32] (+0x80..+0x9F) */

/* Sender 3D sound capture ring (+0x6A00 + slot*0x80). */
#define SND_CAP_STRIDE        0x80u
#define SND_CAP_SEQ           0x00u
#define SND_CAP_ACTOR         0x04u
#define SND_CAP_ACTOR_KIND    0x08u
#define SND_CAP_ACTOR_HANDLE  0x0Cu
#define SND_CAP_FLAGS         0x10u /* bit 0: hold/loop sound */
#define SND_CAP_POS           0x14u /* f32[3] (+0x14..+0x1F) */
#define SND_CAP_NAME          0x20u /* char[64] (+0x20..+0x5F) */

/* Receiver 3D sound replay ring (+0x8A00 + slot*0x80). */
#define SND_PLAY_STRIDE       0x80u
#define SND_PLAY_SEQ          0x00u
#define SND_PLAY_POS          0x04u /* f32[3] (+0x04..+0x0F) */
#define SND_PLAY_NAME         0x10u /* char[64] (+0x10..+0x4F) */

#define SLOT_ENABLED     0x00u
#define SLOT_LEASE       0x04u
#define SLOT_COURSE      0x08u
#define SLOT_STAGE       0x0Cu
#define SLOT_MODEL       0x10u /* the hook's own from here to SLOT_STATUS */
#define SLOT_OWNER       0x14u
#define SLOT_HANDLE      0x18u
#define SLOT_BODY        0x1Cu
#define SLOT_STATUS      0x20u /* 1 drawn, 2 hidden, 3 not built, 4 scene gone */
#define SLOT_POSITION    0x24u
#define SLOT_YAW         0x30u
#define SLOT_COLOUR      0x34u
#define SLOT_ANIMATIONS  0x38u
#define SLOT_TRANSITIONS 0x3Cu
#define SLOT_SCALE       0x40u
#define SLOT_SEQUENCE    0x4Cu
#define SLOT_APPLIED     0x50u /* the hook's own */
#define SLOT_VISUAL      0x54u
#define SLOT_GEAR        0x58u /* sword, shown, shield, shown, gloves, boots */
#define SLOT_MATRIX      0x70u
#define SLOT_FINAL_SCALE 0xA0u
#define SLOT_LAYERS      0xACu /* two of index, frame, previous, rate, length */
#define SLOT_ZERO        0xD4u

/* Link's model, Player+600, and the game's routines that build and pose
   one, as the co-op research for EUR found them. */
#define ALBW_FN_UPDATE_MODEL 0x001DC9C8u
#define ALBW_FN_NEW          0x0010BAB4u
#define ALBW_FN_SET_HEAP     0x0010983Cu
#define ALBW_PTR_HEAPS       0x00715210u
#define ALBW_FN_BODY_NEW     0x0028C97Cu
#define ALBW_FN_BODY_SELECT  0x0028C794u
#define ALBW_FN_BODY_COLOUR  0x0028C4F4u
#define ALBW_FN_BODY_PLACE   0x0028C090u
#define ALBW_FN_BODY_SWORD   0x0028C484u
#define ALBW_FN_BODY_SHIELD  0x004CE99Cu
#define ALBW_FN_BODY_GLOVES  0x0028C434u
#define ALBW_FN_BODY_BOOTS   0x00169A40u
#define ALBW_FN_ANIM_EVAL    0x00168E9Cu
#define ALBW_FN_BODY_CALC    0x0028C038u
#define ALBW_FN_BODY_SHOW    0x0028C054u
#define ALBW_FN_FACE_SHOW    0x002D16ACu /* (Player+604, shown) */
#define ALBW_FN_ITEM_SHOW    0x002D4164u /* (Player+630[i], shown) */
#define ALBW_FN_SHADOW_SHOW  0x00151148u /* (Player+60C, shown) */
#define ALBW_FN_PLAYER_SET_POS 0x001DBE44u /* (player singleton, &pos, yaw): old and new position, cameras onto him, no model update */
#define ALBW_FN_PLAYER_PLACE 0x001DE378u /* (Player, &pos, yaw): old and new position, model, cameras onto him */
#define ALBW_BODY_VTABLE     0x006DA424u
#define ALBW_BODY_SIZE       0x144u
#define ALBW_OFF_PLAYER_HANDLE 0x2CCu
#define ALBW_OFF_PLAYER_BODY   0x600u
/* the tunic's texture-pattern animation of a body, its state, and in that
   the resource it reads */
#define ALBW_OFF_BODY_TUNIC    0x18u

/* The models a sword or shield is held in, and the game's routines that
   build, calculate and show one (as the co-op research for EUR found them),
   with what a model's description holds. */
#define ALBW_G3D_VTABLE      0x006EBEF0u
#define ALBW_FN_G3D_NEW      0x002C2CDCu /* (description) */
#define ALBW_FN_G3D_CALC     0x004CEAC8u /* (model) */
#define ALBW_FN_G3D_LIST     0x004CF450u /* (model, on, 0) */
#define ALBW_FN_G3D_MESH     0x004CE9F0u /* (model, on, mesh) */
#define ALBW_FN_G3D_DTOR     0x004D0A38u /* (model) */
#define ALBW_FN_HEAP_LARGEST      0x00580334u /* (heap, alignment) */
#define ALBW_EXP_HEAP_VTABLE      0x006F7584u
#define ALBW_FN_EXP_HEAP_ALLOC    0x0010CF28u /* (size, heap, alignment) */
#define ALBW_FN_EXP_HEAP_FREE     0x0010CEE0u /* (heap, ptr) */
#define ALBW_FN_EXP_HEAP_FREE_ALL 0x0010CBE8u /* (heap) */
#define ALBW_FN_EXP_HEAP_CREATE   0x0010CC7Cu /* (start, size, SafeString*, 0) */
#define ALBW_PTR_SAFESTRING_VTBL  0x001012A4u
#define ALBW_G3D_DESC_A      0x006F5988u
#define ALBW_G3D_DESC_B      0x006C57E0u
#define ALBW_G3D_SWORD       0x00434D98u
#define ALBW_G3D_SHIELD      0x00434DB4u
#define ALBW_OFF_PLAYER_SWORD  0x630u
#define ALBW_OFF_PLAYER_SHIELD 0x658u

/* EFLK particle engine & SwordBeam offsets for EUR (v1.0). */
#define ALBW_VTABLE_SWORD_BEAM      0x006D19A8u
#define ALBW_OFF_ACTOR_HIDING       0x2D7u
#define ALBW_OFF_ACTOR_COMP         0x324u
#define ALBW_OFF_ACTOR_EFLK         0x344u
#define ALBW_FN_EFLK_CREATE_BANK    0x004A3940u
#define ALBW_FN_EFLK_PREPARE_BANK   0x004A1BD4u
#define ALBW_FN_EFLK_CREATE         0x004A1B74u
#define ALBW_FN_EFLK_SPAWN_CORE     0x00110DF0u
#define ALBW_FN_EFLK_STOP           0x004A3760u
#define ALBW_FN_EFLK_KILL_BANK      0x004A1AD8u
#define ALBW_FN_EFLK_DETACH_BANK    0x004A1FA4u
#define ALBW_FN_EFLK_BANK_CALC      0x004A1EF8u
#define ALBW_FN_EFLK_NOOP           0x004A2724u
#define ALBW_FN_EFLK_PARSE          0x004A21D0u
#define ALBW_FN_EFLK_SET_MATRIX     0x003E6DB4u
#define ALBW_FN_EFLK_SCENE_TEARDOWN 0x001E30E0u
#define ALBW_FN_EFLK_UNREGISTER     0x004A2680u
#define ALBW_FN_EFLK_UNREGISTER_ALL 0x004C907Cu
#define ALBW_FN_SND3D_START         0x0019A014u
#define ALBW_FN_SND_HOLD_POS        0x00150CD0u
#define ALBW_FN_SND_HOLD_ACT        0x004E9BC4u

/* Verified ALBW EUR (v1.0) heap pointer bounds. */
#define ALBW_HEAP_MIN 0x08000000u
#define ALBW_HEAP_MAX 0x1F000000u

/* Verified ALBW EUR (v1.0) static singletons and function addresses. */
#define ALBW_PTR_GAME_MGR         0x00709DF8u
#define ALBW_PTR_EVENT_MGR        0x0070B728u
#define ALBW_PTR_COURSE_MGR       0x0070C8E0u
#define ALBW_PTR_MINIGAME_MGR     0x0070D858u
#define ALBW_PTR_PLAYER_SINGLETON 0x0070FB60u
#define ALBW_PTR_SAVE_MGR         0x00711DE8u

#define ALBW_FN_PLAYER_CALC  0x001DE420u
/* scene_change(GameMgr*, const SceneDesc*, transition, 0), the routine doors
   use. The descriptor is course (u8, 3 pad), stage (u32), entrance (u16),
   then 1 and 0. Transition 2 is the game's own restart fade. It refuses a
   Link that is neither standing nor walking. */
#define ALBW_FN_SCENE_CHANGE 0x004EF3F0u
#define ALBW_SCENE_TRANSITION 2u

/* Verified GameMgr, EventMgr and Player offsets. */
#define ALBW_OFF_GAME_COURSE   0x18u
#define ALBW_OFF_GAME_STAGE    0x1Cu
#define ALBW_OFF_GAME_ENTRANCE 0x20u
/* the scene asked for next, 0xFF while none is */
#define ALBW_OFF_GAME_SCENE_REQUEST 0x48u
#define ALBW_OFF_EVENT_RUNNING 0x44u

#define ALBW_OFF_PLAYER_FROM_SINGLETON 0x10u
#define ALBW_OFF_SINGLETON_POS         0x1Cu /* Vec3* the world reads Link's position through, 0x520F98 */
#define ALBW_OFF_ACTOR_POS             0x3D0u
#define ALBW_OFF_ACTOR_POS_X           0x3D0u
#define ALBW_OFF_ACTOR_POS_Y           0x3D4u
#define ALBW_OFF_ACTOR_POS_Z           0x3D8u
#define ALBW_OFF_ACTOR_YAW             0x3E8u
#define ALBW_OFF_PLAYER_RUPEES         0x4FCu
#define ALBW_OFF_PLAYER_MAIAMAI        0x508u
#define ALBW_OFF_PLAYER_HEALTH         0x598u
#define ALBW_OFF_PLAYER_MAX_HEALTH     0x599u
#define ALBW_OFF_PLAYER_ACTION         0x614u
#define ALBW_OFF_ACTION_STATE          0x42u

#ifdef RECOMP_OVERRIDE
void albw_world_frame(Context *ctx);
void albw_life_frame(Context *ctx, uint32_t player, uint32_t ret);
void albw_life_after(Context *ctx, uint32_t player);
/* the other players' paintings (albw_wall.c): ALBW keeps the FRESCWAL
   linear block, writes at +WALL_CTRL_BASE what each remote slot's painting
   shows, and the hook builds and draws it */
#define COOP_WALL_BLOCK        0x007AFF80u /* vaddr of the FRESCWAL block */
#define WALL_MAGIC0            0x53455246u /* "FRES" */
#define WALL_MAGIC1            0x4C415743u /* "CWAL" */
#define WALL_SIZE              0x00300000u
#define WALL_ENABLED           0x0008u /* u32: 1 while FRESC wants paintings */
#define WALL_HEARTBEAT         0x000Cu /* u32: frames the hook ran */
#define WALL_HEAP_SLOT         0x0040u /* ExpHeap* at +WALL_HEAP_OFF */
#define WALL_STATE_BASE        0x0100u /* the hook's, per slot */
#define WALL_STATE_SIZE        0x0100u
#define WALL_CTRL_BASE         0x1000u /* FRESC's, per slot */
#define WALL_CTRL_SIZE         0x1000u
#define WALL_SCRATCH           0x3000u /* descriptors the hook builds */
#define WALL_EFX_HEAD          0x3800u /* u32: names the player's Link asked effects by */
#define WALL_EFX_BASE          0x3840u /* 16 x 32 bytes */
#define WALL_EFX_CAP           16u
#define WALL_HEAP_OFF          0x00080000u /* 0x4000 up to it: FRESC's dyed textures */
#define WALL_CTRL_MAGIC        0x47544E50u /* "PNTG" */
#define WALL_CTRL_TRIANGLES    32u
#define WALL_MAX_TRIANGLES     90u
#define WALL_RETRY_FRAMES      120u
#define WC_LEASE               0x004u /* frames left, the hook counts down */
#define WC_COURSE              0x008u
#define WC_STAGE               0x00Cu
#define WC_VARIANT             0x010u
#define WC_PHASE_SEQ           0x014u /* changes with each phase snapshot */
#define WC_MESH_MASK           0x018u /* u32[2] */
#define WC_MESH_COUNT          0x020u
#define WC_MATRIX              0x024u /* f32[12] flat Link world matrix */
#define WC_SCALE               0x054u /* f32[3] */
#define WC_PHASES              0x060u /* 3 x {index, frame, previous, rate, length} */
#define WC_PHASE_SIZE          0x014u
#define WC_SURFACE_SEQ         0x0A0u /* changes with each surface, 0 none yet */
#define WC_TRIANGLES           0x0A4u
#define WC_UV_TRANSFORM        0x0A8u /* f32[2] u scale, u offset */
#define WC_SURFACE_MATRIX      0x0B0u /* f32[12] */
#define WC_PROJECTION          0x0E0u /* f32[12] */
#define WC_SOUND_SEQ           0x110u /* changes with each sound asked for */
#define WC_SOUND               0x114u /* 1 into the wall, 2 out of it */
#define WC_POSITIONS           0x120u /* f32[32 * 9] */
#define WC_VECTORS             0x5A0u /* f32[32 * 9] */
#define WC_UV                  0xA20u /* f32[32 * 6] */
#define WC_BINDING_COUNT       0xD20u /* material texture commands FRESC dyed: */
#define WC_BINDINGS            0xD24u /* {field, commands}[WALL_BINDINGS_MAX] */
#define WALL_BINDINGS_MAX      64u
#define WALL_LOCAL_BINDINGS    0x3B00u /* the same for the player's own painting: */
#define WALL_LOCAL_MAX         96u /* count, then pairs */
_Static_assert(WALL_EFX_BASE + WALL_EFX_CAP * 32u <= WALL_LOCAL_BINDINGS, "effect names over the own painting's bindings");
_Static_assert(WALL_LOCAL_BINDINGS + 4u + WALL_LOCAL_MAX * 8u <= 0x4000u, "own painting's bindings over the dyed textures");
#define WALL_SE_IN             0x0038E4E0u /* "SE_PL_WALL_IN" */
#define WALL_SE_OUT            0x0038E520u /* "SE_PL_WALL_OUT" */
#define WS_BUILT               0x00u
#define WS_READY               0x04u
#define WS_SHOWN               0x08u
#define WS_STATUS              0x0Cu /* WALL_ST_* */
#define WS_RETRY               0x10u
#define WS_VARIANT_SHOWN       0x14u
#define WS_PHASE_SEQ           0x18u
#define WS_SURFACE_SEQ         0x1Cu
#define WS_FLAT                0x20u /* u32[2] per variant */
#define WS_FRESCO              0x28u
#define WS_RTT                 0x2Cu
#define WS_CMD_ADDR            0x30u
#define WS_CMD_SIZE            0x34u
#define WS_ANIMS               0x38u /* u32[2][3] */
#define WS_ANIM_IDS            0x50u /* u32[2][3] */
#define WS_MESHES              0x68u /* u32[2][2] */
#define WS_SOUND_SEQ           0x78u
#define WS_CHAIN_COUNT         0x7Cu
#define WS_CHAIN               0x80u /* {address, value}[WS_CHAIN_MAX] */
#define WS_CHAIN_MAX           15u
#define WALL_ST_READY          1u
#define WALL_ST_NO_LOCAL       2u
#define WALL_ST_RENDERER       3u
#define WALL_ST_HEAP           4u
#define WALL_ST_FLAT           5u
#define WALL_ST_FRESCO_UNINIT  6u
#define WALL_ST_FRESCO_NEW     7u
#define WALL_ST_FRESCO_SLOTS   8u
#define WALL_ST_FRESCO_TEX     9u
#define WALL_ST_RTT            10u
#define WALL_ST_FAILED         11u
#define WALL_ST_STALE          12u
#define WALL_OFF_CONTROLLER    0x604u  /* Player: its painting's controller */
#define WALL_OFF_WALL          0x28u   /* controller: the wall object */
#define WALL_FRESCO            0x08u   /* wall: its FrescoBase */
#define WALL_SLOTS             0x28u   /* wall: {flat Link, 3 animations} per variant */
#define WALL_SLOT_SIZE         0x28u
#define WALL_FRESCO_VTABLE     0x006DBB00u
#define WALL_RTT_VTABLE        0x006DE858u
#define WALL_FLAT_NAME0        0x002D201Cu
#define WALL_FLAT_NAME1        0x002D2524u
#define WALL_PTR_GRAPHICS      0x00712538u /* +WALL_OFF_GRAPHICS_HEAP: FrescoBase's heap */
#define WALL_OFF_GRAPHICS_HEAP 0x1FA8u
#define WALL_LINEAR_TO_PHYS    0x0C000000u
#define WALL_FN_ANIM_NEW       0x0016A2FCu /* (animation, count, name, 1) */
#define WALL_FN_ANIM_ADD       0x0016A2A4u /* (animation, index, resource) */
#define WALL_FN_ANIM_BIND      0x0016A02Cu /* (animation, -1, -1, model) */
#define WALL_FN_ANIM_SELECT    0x0016898Cu /* (animation, selection) */
#define WALL_FN_ANIM_ADVANCE   0x00169A80u /* (animation) */
#define WALL_FN_RTT_NEW        0x00300208u /* (target) */
#define WALL_FN_RTT_SETUP      0x002FF880u /* (target, w, h, 2; 1, heap, depth) */
#define WALL_FN_RTT_CLEAR      0x002FF718u /* (target) */
#define WALL_FN_RTT_ADD        0x002FF728u /* (target, model, 1) */
#define WALL_FN_RTT_SHOW       0x002FF598u /* (target) */
#define WALL_FN_RTT_REMOVE     0x003001F4u /* (target) */
#define WALL_FN_RTT_DESTROY    0x00300514u /* (target) */
#define WALL_FN_FRESCO_SLOT    0x002C16FCu /* (slot, wrapper, triangles) */
#define WALL_FN_FRESCO_U_SCALE 0x002C151Cu /* (fresco; s0) */
#define WALL_FN_FRESCO_U_OFFSET 0x002C15A8u /* (fresco; s0) */
void albw_wall_frame(Context *ctx, uint32_t player, uint32_t ret);
void coop_scrub_renderer(Context *ctx, uint32_t model);
void albw_wall_note_effect(Context *ctx, const char *name);
void albw_wall_local_colour(Context *ctx);

/* the shared progression (albw_prog.c, crates/zakuro/src/albw_prog.rs, which
   holds the layout and its checks): a 64 KiB linear block FRESC allocates,
   marked FRESCPRG, with a ring of what this game progressed and the commands
   of what the others did */
#define COOP_PROG_BLOCK        0x007AFF88u
#define PRG_MAGIC0             0x53455246u /* "FRES" */
#define PRG_MAGIC1             0x47525043u /* "CPRG" */
#define PRG_ENABLED            0x000Cu
#define PRG_REPLAYING_HB       0x0010u /* heartbeat + 1 while a command runs */
#define PRG_GIVING_HB          0x0014u /* the same around an item given */
#define PRG_HOOK_HB            0x0018u
#define PRG_COUNTERS           0x0020u /* u32[10], P_* */
#define PRG_CAP_HEAD           0x0080u
#define PRG_CMD_WRITTEN        0x0088u
#define PRG_CMD_DONE           0x008Cu
#define PRG_LAST_FLAG_COURSE   0x0090u /* the last chest or door opened */
#define PRG_LAST_FLAG_KIND     0x0094u
#define PRG_LAST_FLAG_INDEX    0x0098u
#define PRG_LAST_FLAG_HB       0x009Cu
#define PRG_LAST_FLAG_STAGE    0x00A0u
#define PRG_SET_AGAIN_COURSE   0x00A4u /* a chest or door another player opened first */
#define PRG_SET_AGAIN_INDEX    0x00A8u
#define PRG_SET_AGAIN_HB       0x00ACu
#define PRG_SET_AGAIN_LR       0x00B0u
#define PRG_LAST_FLAG_LR       0x00B4u
#define PRG_SUPPRESS_RECLAIM   0x00B8u /* u32: 1 suppresses LR_RAVIO_RECLAIM setItem */
#define PRG_CMD_ACTIVE_SEQ     0x00BCu /* u32: seq currently inside prog_run(), or 0 */
#define PRG_RESOURCES          0x00C0u /* hosted resource ledger active */
#define PRG_SHOP_GRANT         0x00C4u /* next ObjGetItem for a paid shop article */
#define PRG_SHOP_HB            0x00C8u
#define PRG_CAP_BASE           0x0100u /* 256 x 0x20 */
#define PRG_CAP_CAP            256u
#define PRG_CAP_SIZE           0x20u
#define PRG_CMD_BASE           0x2100u /* 128 x 0x40 */
#define PRG_CMD_CAP            128u
#define PRG_CMD_SIZE           0x40u
_Static_assert(PRG_COUNTERS + 10u * 4u <= PRG_CAP_HEAD, "progression counters over heads");
_Static_assert(PRG_CMD_ACTIVE_SEQ + 4u <= PRG_RESOURCES && PRG_SHOP_HB + 4u <= PRG_CAP_BASE, "progression heads over the capture ring");
_Static_assert(PRG_CAP_BASE + PRG_CAP_CAP * PRG_CAP_SIZE <= PRG_CMD_BASE, "capture ring over the commands");
_Static_assert(PRG_CMD_BASE + PRG_CMD_CAP * PRG_CMD_SIZE <= 0x4100u, "commands past the progression's wipe");
_Static_assert(COOP_WALL_BLOCK + 8u <= COOP_PROG_BLOCK && COOP_PROG_BLOCK + 4u <= 0x007B0000u, "progression's mailbox word");

#define ALBW_FN_SET_FLAG       0x004AD9C0u /* CourseMgr::setFlag(mgr, index, kind, value), notifies the room */
#define ALBW_FN_SET_EVENT      0x004CDF18u /* (EventMgr, flag, value) */
#define ALBW_FN_SET_SAVED_FLAG 0x001BB724u /* (course block, index, value), kind 3 */
#define ALBW_EVENT_REMAP       0x0069BC52u /* u16[1017]: event flag -> bit */
#define ALBW_FN_ADD_MAIAMAI    0x002559DCu /* (inventory) */
#define ALBW_FN_STAMINA_UP     0x002D3B04u /* (*(Player + 0x5F8), 1), after the scroll */
#define ALBW_PTR_HUD           0x007142C8u
#define ALBW_FN_HUD_ITEM       0x0051B84Cu /* (*ALBW_PTR_HUD, slot) */
#define ALBW_OFF_INVENTORY     0x40Cu
void albw_prog_frame(Context *ctx);
int albw_prog_grant(Context *ctx);

/* Shared enemies & bosses (albw_enemy.c, crates/zakuro/src/albw_enemy.rs):
   64 KiB linear block at 0x007AFF84, marked FRESCENM. */
#define COOP_ENEMY_BLOCK        0x007AFF84u
#define ENM_MAGIC0              0x53455246u /* "FRES" */
#define ENM_MAGIC1              0x4D4E4543u /* "CENM" */
#define ENM_VERSION_VAL         1u
#define ENM_SIZE                0x00010000u
#define ENM_WIPE                0x7000u
#define ENM_VERSION             0x0008u
#define ENM_ENABLED             0x000Cu
#define ENM_HOOK_HB             0x0010u
#define ENM_COURSE              0x0014u
#define ENM_STAGE               0x0018u
#define ENM_LOCAL_ALIVE         0x001Cu
#define ENM_COUNTERS            0x0020u /* u32[16] */
#define ENM_CURRENT_ACTOR       0x0060u
#define ENM_CURRENT_HB          0x0064u
#define ENM_REPLAY_ACTOR        0x0068u
#define ENM_REPLAY_HB           0x006Cu
#define ENM_REPLAY_CMD          0x0070u
#define ENM_REPLAY_INJECTED     0x0074u
#define ENM_ACTIVE_SYNC_BUF     0x0078u
#define ENM_SYNC_SEQ            0x007Cu
#define ENM_CAP_HEAD            0x0080u
#define ENM_NEAREST_POS         0x0090u /* f32[3] */
#define ENM_PEER_COUNT          0x00A0u
#define ENM_LOCAL_POS_VALID     0x00A4u
#define ENM_LOCAL_POS           0x00B0u /* f32[3] */
#define ENM_PEERS_BASE          0x0100u /* 8 x 0x20 */
#define ENM_PEERS_CAP           8u
#define ENM_PEER_SIZE           0x20u
#define ENM_HIT_SCRATCH         0x0200u /* 72 bytes HitInfo + 24 bytes AttackDesc at +0x48 */
#define ENM_HIT_DESC            0x0248u
#define ENM_SUPPRESS_HEAD       0x0260u
#define ENM_SUPPRESS_RING       0x0264u /* u32[32]: actor handles whose death drop is suppressed */
#define ENM_SUPPRESS_CAP        32u
#define ENM_ANIM_SEL            0x0300u /* 0x5C bytes for a single skeleton layer */
#define ENM_SYNC_A              0x0400u /* 0x40 hdr + 64 x 0x80 */
#define ENM_SYNC_B              0x2480u
#define ENM_SYNC_HDR            0x0040u
#define ENM_SYNC_CAP            64u
#define ENM_SYNC_SIZE           0x80u
#define ENM_CAP_BASE            0x4500u /* 64 x 0x40 */
#define ENM_CAP_CAP             64u
#define ENM_CAP_SIZE            0x40u
#define ENM_CMD_BASE            0x5500u /* 32 x 0x80 */
#define ENM_CMD_CAP             32u
#define ENM_CMD_SIZE            0x80u

#define ENM_MODE_OWNER          0u
#define ENM_MODE_FOLLOW         1u
#define ENM_MODE_DYING_FOLLOW   2u
#define ENM_MODE_KILL_SILENT    3u
#define ENM_FLAG_BOSS           1u
#define ENM_FLAG_HAS_ANIM       2u
#define ENM_FLAG_SUPPRESS_DROP  4u
#define ENM_FLAG_SNAP           8u
#define ENM_FLAG_REMOTE_ACTIVE  16u
#define ENM_CMD_FREE            0u
#define ENM_CMD_ARMED           1u
#define ENM_CMD_CLAIMED         2u
#define ENM_CMD_DONE            3u
#define ENM_CMD_REJECTED        4u
#define ENM_OP_REPLAY_HIT       1u
#define ENM_OP_SET_HP           2u
#define ENM_OP_KILL_SILENT      3u

#define ENM_VTABLE_SIG_4C       0x004FB130u
#define ENM_VTABLE_SIG_6C       0x004FC13Cu
#define ENM_VTABLE_EXCL_0       0x006DBE00u /* MiniGameRSPeace */
#define ENM_VTABLE_EXCL_1       0x006DEDB0u /* MiniGameRSCrowly */
#define ENM_VTABLE_HITINFO      0x006F0F80u
#define ENM_FN_DIE              0x004F4974u
#define ENM_FN_PREPARE_HIT      0x004F822Cu
#define ENM_FN_COMMIT_HIT       0x004F7E64u
#define ENM_FN_SET_ANIM         0x004FBF94u
#define ENM_FN_ANGLE_TO         0x004D80C4u
#define ENM_FN_SUBROOM_ACTIVE   0x00581C74u
#define ENM_FN_CAM_DIST         0x0051D560u
#define ENM_PTR_CAM_MGR         0x00708998u
#define ENM_PTR_COURSE_MGR      ALBW_PTR_COURSE_MGR

_Static_assert(ENM_LOCAL_POS + 12u <= ENM_PEERS_BASE, "enemy state over peer targets");
_Static_assert(ENM_PEERS_BASE + ENM_PEERS_CAP * ENM_PEER_SIZE <= ENM_HIT_SCRATCH, "peer targets over hit scratch");
_Static_assert(ENM_HIT_DESC + 24u <= ENM_SUPPRESS_HEAD, "hit scratch over suppress ring");
_Static_assert(ENM_SUPPRESS_RING + ENM_SUPPRESS_CAP * 4u <= ENM_SYNC_A, "suppress ring over sync A");
_Static_assert(ENM_SYNC_A + ENM_SYNC_HDR + ENM_SYNC_CAP * ENM_SYNC_SIZE <= ENM_SYNC_B, "sync A over sync B");
_Static_assert(ENM_SYNC_B + ENM_SYNC_HDR + ENM_SYNC_CAP * ENM_SYNC_SIZE <= ENM_CAP_BASE, "sync B over capture ring");
_Static_assert(ENM_CAP_BASE + ENM_CAP_CAP * ENM_CAP_SIZE <= ENM_CMD_BASE, "capture ring over commands");
_Static_assert(ENM_CMD_BASE + ENM_CMD_CAP * ENM_CMD_SIZE <= ENM_WIPE, "commands over enemy wipe");
_Static_assert(COOP_WALL_BLOCK + 4u <= COOP_ENEMY_BLOCK && COOP_ENEMY_BLOCK + 4u <= COOP_PROG_BLOCK, "enemy mailbox word");

void albw_enemy_frame(Context *ctx, uint32_t ret);
void albw_enemy_on_die(Context *ctx);

/* Remote held tools and projectiles (albw_item.c, crates/zakuro/src/albw_item.rs):
   1 MiB linear block at 0x007AFF8C, marked FRESCITM. */
#define COOP_ITEM_BLOCK         0x007AFF8Cu
#define ITM_MAGIC0              0x53455246u /* "FRES" */
#define ITM_MAGIC1              0x4D544943u /* "CITM" */
#define ITM_VERSION_VAL         1u
#define ITM_SIZE                0x00100000u
#define ITM_WIPE                0x3600u
#define ITM_HEAP_OFF            0x8000u

#define ITM_VERSION             0x0008u
#define ITM_ENABLED             0x000Cu
#define ITM_HOOK_HB             0x0010u
#define ITM_COURSE              0x0014u
#define ITM_STAGE               0x0018u
#define ITM_HEAP                0x001Cu
#define ITM_NAME                0x0020u /* SafeString "fresc_item\0" */
#define ITM_ACTIVE_COUNT        0x0030u
#define ITM_OWNER_PLAYER        0x0034u
#define ITM_OWNER_HANDLE        0x0038u
#define ITM_COUNTERS            0x0040u /* u32[16] */

#define ITM_DESC                0x0080u /* 0x40: G3D descriptor scratch */
#define ITM_ANIM_SEL            0x00C0u /* 0x60: animation select scratch */
#define ITM_EXP_HEAD            0x0140u /* u32: bomb explosion capture head */

#define ITM_EXP_RING            0x0200u /* 16 x 0x20 */
#define ITM_EXP_CAP             16u
#define ITM_EXP_SIZE            0x20u
#define IEXP_SEQ                0x00u
#define IEXP_ACTOR              0x04u
#define IEXP_HANDLE             0x08u
#define IEXP_LV2                0x0Cu
#define IEXP_POS                0x10u /* f32[3] */
#define IEXP_HB                 0x1Cu

#define ITM_ROWS_BASE           0x0600u /* 48 x 0x100 */
#define ITM_ROW_CAP             48u
#define ITM_ROW_SIZE            0x100u

#define IR_WANTED               0x00u
#define IR_KEY                  0x04u
#define IR_RESOURCE             0x08u
#define IR_ANIM_WRAPPER         0x0Cu
#define IR_MESH_COUNT           0x10u
#define IR_MESH_MASK            0x14u
#define IR_MATRIX               0x18u /* f32[12] */
#define IR_SCALE                0x48u /* f32[3] */
#define IR_LEAN                 0x54u /* f32 */
#define IR_BLINK_VALID          0x58u
#define IR_BLINK_INDEX          0x5Cu
#define IR_BLINK_FRAME          0x60u
#define IR_BLINK_PREV           0x64u
#define IR_BLINK_RATE           0x68u
#define IR_BLINK_LEN            0x6Cu
#define IR_LEASE                0x70u
/* Fire rod: spin, material scroll, fade. Local addresses only. */
#define IR_FLAME_WRAPPERS       0x74u /* u32[3] */
#define IR_FLAME_FRAMES         0x80u /* f32[3] */
#define IR_MODEL                0x90u
#define IR_BUILT_KEY            0x94u
#define IR_BUILT_RES            0x98u
#define IR_ANIM                 0x9Cu
#define IR_BUILT_ANIM           0xA0u
#define IR_SHOWN                0xA4u
#define IR_LAST_MASK            0xA8u
#define IR_ACTUAL_MESHES        0xACu
#define IR_TRIES                0xB0u
#define IR_STATUS               0xB4u
#define IR_FLAME_ANIMS          0xB8u /* u32[3] */
#define IR_BUILT_FLAME          0xC4u /* u32[3] */

#define ALBW_VTABLE_BOMB_S      0x006ED19Cu
#define ALBW_FN_BOMB_EXPLODE    0x00188DF0u

_Static_assert(EFX_OFF_BANK_STATE + COOP_EFX_BANKS * 8u <= EFX_OFF_MGR, "efx bank state over mgr");
_Static_assert(EFX_OFF_BANK_INFO + COOP_EFX_BANKS * EFX_INFO_SIZE <= EFX_OFF_DESC_BASE, "efx bank info over desc");
_Static_assert(EFX_OFF_DESC_BASE + COOP_EFX_BANKS * EFX_DESC_SIZE <= EFX_OFF_ACTIVES, "efx desc over actives");
_Static_assert(EFX_OFF_ACTIVES + COOP_EFX_MAX_ACTIVE * EFX_ACT_SIZE <= EFX_OFF_TX_A, "efx actives over TX A");
_Static_assert(EFX_OFF_TX_A + EFX_TX_HDR_SIZE + COOP_EFX_MAX_ACTIVE * EFX_REC_SIZE <= EFX_OFF_TX_B, "efx TX A over TX B");
_Static_assert(EFX_OFF_TX_B + EFX_TX_HDR_SIZE + COOP_EFX_MAX_ACTIVE * EFX_REC_SIZE <= EFX_OFF_RING, "efx TX B over ring");
_Static_assert(EFX_OFF_RING + COOP_EFX_RING_CAP * EFX_RING_STRIDE <= EFX_OFF_SND_CAP, "efx ring over snd cap");
_Static_assert(EFX_OFF_SND_CAP + COOP_SND_CAP_CAP * SND_CAP_STRIDE <= EFX_OFF_SND_PLAY, "snd cap over snd play");
_Static_assert(EFX_OFF_SND_PLAY + COOP_SND_PLAY_CAP * SND_PLAY_STRIDE <= EFX_OFF_SCRATCH, "snd play over scratch");
_Static_assert(EFX_OFF_SCRATCH + 0x200u <= EFX_OFF_HEAP_START && EFX_OFF_HEAP_START < COOP_EFX_HEAP_SIZE, "efx scratch over heap");
_Static_assert(COOP_PROG_BLOCK + 4u <= COOP_ITEM_BLOCK && COOP_ITEM_BLOCK + 4u <= COOP_SOUND_SCRATCH, "item mailbox word");
_Static_assert(COOP_SOUND_SCRATCH + 8u <= 0x007B0000u, "sound scratch past mapping");
_Static_assert(ITM_EXP_RING + ITM_EXP_CAP * ITM_EXP_SIZE <= ITM_ROWS_BASE, "explosion ring over item rows");
_Static_assert(ITM_ROWS_BASE + ITM_ROW_CAP * ITM_ROW_SIZE <= ITM_WIPE, "item rows over wipe");
_Static_assert(ITM_WIPE <= ITM_HEAP_OFF && ITM_HEAP_OFF < ITM_SIZE, "item heap bounds");
_Static_assert(WLD_PEER_BASE + WLD_PEER_CAP * WLD_PEER_STRIDE <= WLD_BLOCKS, "world peers over blocks");
_Static_assert(WLD_BLOCK_BASE + WLD_BLOCK_CAP * WLD_BLOCK_STRIDE <= WLD_LIFE_GUARD, "world blocks over guard");
_Static_assert(WLD_CMD_ACTIVE + 4u <= WLD_CMD_WRITTEN, "world active cmd over cmd heads");
_Static_assert(WLD_CMD_INTERRUPTED + 4u <= WLD_CMD_BASE, "world cmd counters over commands");
_Static_assert(WLD_LIFE_GUARD + 0x40u <= WLD_WIPE && WLD_WIPE <= WLD_SIZE, "world wipe bounds");

void albw_item_frame(Context *ctx, uint32_t player, uint32_t ret);
void albw_item_teardown(Context *ctx, uint32_t ret);
#endif

#endif
