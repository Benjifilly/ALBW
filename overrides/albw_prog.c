#include "overrides.h"
#include "albw_eur.h"

#include <stdint.h>
#include <string.h>

/*
 * The shared progression (see crates/zakuro/src/albw_prog.rs). The flags a
 * chest, a door or a switch sets, the items got and the keys spent go in a
 * ring for ALBW to send, caught before the game's own routine runs, as the
 * host may take over inside it. What the others did comes back as commands,
 * run here with the game's routines and always against what this game holds.
 */

#define PROG_BUDGET (1 << 24)
#define PROG_COMMANDS_A_FRAME 8u
#define PROG_EVENT_FLAG_MAX 1016u
#define PROG_SOURCE_FRAMES 180u

enum { CAP_FLAG = 1, CAP_GRANT = 2, CAP_SLOT = 3, CAP_KEY = 4, CAP_SHOP = 5 };
enum { CAP_KEY_SMALL_SPEND = 1, CAP_KEY_BOSS_SPEND = 3, CAP_KEY_MAIAMAI_SPEND = 5 };
enum { OP_SET_FLAG = 1, OP_SET_EVENT = 2, OP_GRANT_ITEM = 3, OP_SET_SLOT = 4, OP_KEY_REFUND = 5, OP_HEART_ADD = 6, OP_MAIAMAI_SYNC = 7, OP_BOTTLE_QUEST = 8 };
enum { P_FLAGS, P_EVENTS, P_GRANTS, P_SLOTS, P_KEYS, P_SKIPPED, P_DONE, P_NOT_NOW, P_REFUSED, P_INTERRUPTED };

#define CMD_SEQ    0x00u
#define CMD_OP     0x04u
#define CMD_A      0x08u
#define CMD_B      0x0Cu
#define CMD_C      0x10u
#define CMD_D      0x14u
#define CMD_E      0x18u
#define CMD_RESULT 0x1Cu

#define CMD_PENDING     0u
#define CMD_APPLIED     1u
#define CMD_NOT_NOW     2u
#define CMD_REFUSED     3u
#define CMD_INTERRUPTED 4u
#define CMD_IN_PROGRESS 5u

#define SLOT_MODE_MONOTONE_MAX   1u
#define SLOT_MODE_STAMINA_SCROLL 2u
#define SLOT_MODE_RECLAIM_RENTED 3u

/* who set a kind 3 flag, as 0x004AD9C0 sees lr (0x00588BEC jumps there
   keeping it), and who spends or grants right after */
#define LR_CHEST_OPEN_FLAG    0x00326FE4u
#define LR_DOOR_KEY_FLAG      0x001372CCu
#define LR_DOOR_BOSS_FLAG     0x00173834u
#define LR_DOOR_KEY_SPEND     0x0013732Cu
#define LR_DOOR_BOSS_SPEND    0x00173894u
#define LR_OBJ_GET_ITEM_GRANT 0x0028EE1Cu
#define LR_FLAG_TO_EVENT      0x004ADAECu
#define LR_RAVIO_RECLAIM      0x0033AD5Cu
#define GRANT_END             0x003459A0u

#define INV_SLOTS     0x28u /* u32[45] */
#define INV_SMALL_KEY 0x24u
#define INV_BOSS_KEY  0x25u
#define INV_SMALL_KEYS_BY_COURSE 0x10Cu
#define INV_BOSS_KEYS_BY_COURSE  0x14Cu
#define INV_MAIAMAI_FOUND 0xFCu
#define INV_MAIAMAI_AVAILABLE 0xFDu
#define INV_BOTTLES   0x70u /* u32[5]: 2 held */
#define COURSE_BLOCKS 0x44u
#define COURSE_BLOCK_SIZE 0x16Cu

static inline int prog_heap(uint32_t ptr) {
    return ptr >= ALBW_HEAP_MIN && ptr < ALBW_HEAP_MAX;
}

static inline int prog_ptr(uint32_t ptr) {
    return !(ptr & 3u) && (prog_heap(ptr) || (ptr >= 0x00100000u && ptr < 0x007B0000u));
}

static uint32_t prog_block(Context *ctx) {
    if (mem_read32(ctx, COOP_BASE) != COOP_MAGIC) {
        return 0u;
    }
    uint32_t block = mem_read32(ctx, COOP_PROG_BLOCK);
    if (!prog_heap(block) || (block & 0xFFFu) || mem_read32(ctx, block) != PRG_MAGIC0 || mem_read32(ctx, block + 4u) != PRG_MAGIC1 || mem_read32(ctx, block + PRG_ENABLED) != 1u) {
        return 0u;
    }
    return block;
}

static uint32_t prog_hb(Context *ctx) {
    return mem_read32(ctx, ALBW_SCRATCH_HEARTBEAT);
}

static int prog_quiet(Context *ctx, uint32_t block) {
    uint32_t hb = prog_hb(ctx);
    return mem_read32(ctx, block + PRG_REPLAYING_HB) == hb + 1u || mem_read32(ctx, block + PRG_GIVING_HB) == hb + 1u;
}

static void prog_count(Context *ctx, uint32_t block, uint32_t which) {
    uint32_t at = block + PRG_COUNTERS + which * 4u;
    mem_write32(ctx, at, mem_read32(ctx, at) + 1u);
}

static uint32_t prog_course(Context *ctx) {
    uint32_t game = mem_read32(ctx, ALBW_PTR_GAME_MGR);
    return prog_heap(game) ? mem_read8(ctx, game + ALBW_OFF_GAME_COURSE) : 0xFFFFFFFFu;
}

static uint32_t prog_stage(Context *ctx) {
    uint32_t game = mem_read32(ctx, ALBW_PTR_GAME_MGR);
    return prog_heap(game) ? mem_read32(ctx, game + ALBW_OFF_GAME_STAGE) : 0xFFFFFFFFu;
}

static uint32_t prog_player(Context *ctx) {
    uint32_t singleton = mem_read32(ctx, ALBW_PTR_PLAYER_SINGLETON);
    uint32_t player = prog_heap(singleton) ? mem_read32(ctx, singleton + ALBW_OFF_PLAYER_FROM_SINGLETON) : 0u;
    return prog_heap(player) ? player : 0u;
}

static uint32_t prog_inventory(Context *ctx) {
    uint32_t player = prog_player(ctx);
    return player ? player + ALBW_OFF_INVENTORY : 0u;
}

static void prog_note(Context *ctx, uint32_t block, uint32_t type, uint32_t a, uint32_t b, uint32_t c, uint32_t lr) {
    uint32_t seq = mem_read32(ctx, block + PRG_CAP_HEAD) + 1u;
    if (!seq) {
        seq = 1u;
    }
    uint32_t entry = block + PRG_CAP_BASE + (seq % PRG_CAP_CAP) * PRG_CAP_SIZE;
    mem_write32(ctx, entry + 0x00u, 0u);
    mem_write32(ctx, entry + 0x04u, type);
    mem_write32(ctx, entry + 0x08u, a);
    mem_write32(ctx, entry + 0x0Cu, b);
    mem_write32(ctx, entry + 0x10u, c);
    mem_write32(ctx, entry + 0x14u, prog_course(ctx));
    mem_write32(ctx, entry + 0x18u, prog_stage(ctx));
    mem_write32(ctx, entry + 0x1Cu, lr);
    mem_write32(ctx, entry + 0x00u, seq);
    mem_write32(ctx, block + PRG_CAP_HEAD, seq);
}

/* a flag's bit before it is set, -1 when it cannot be read */
static int prog_bit(Context *ctx, uint32_t mgr, uint32_t index, uint32_t kind) {
    uint32_t word;
    if (kind == 4u) {
        uint32_t flag = index & 0xFFFFu;
        uint32_t events = mem_read32(ctx, ALBW_PTR_EVENT_MGR);
        if (!flag || flag > PROG_EVENT_FLAG_MAX || !prog_ptr(events)) {
            return -1;
        }
        uint32_t bit = mem_read16(ctx, ALBW_EVENT_REMAP + flag * 2u);
        if (!bit || bit >= 1024u) {
            return -1;
        }
        word = mem_read32(ctx, events + 0x48u + (bit >> 5) * 4u);
        return (int)((word >> (bit & 31u)) & 1u);
    }
    uint32_t course = prog_ptr(mgr) ? mem_read32(ctx, mgr + 0x40u) : 0u;
    if (!prog_ptr(course)) {
        return -1;
    }
    switch (kind) {
    case 1u: {
        uint32_t stage = mem_read32(ctx, course + 0x10u);
        if (index >= 32u || !prog_ptr(stage)) {
            return -1;
        }
        word = mem_read32(ctx, stage + 0x1Cu);
        break;
    }
    case 2u:
        if (index >= 256u) {
            return -1;
        }
        word = mem_read32(ctx, course + 0x13Cu + (index >> 5) * 4u);
        break;
    case 3u:
        if (index >= 256u) {
            return -1;
        }
        word = mem_read32(ctx, course + 0x11Cu + (index >> 5) * 4u);
        break;
    default:
        return -1;
    }
    return (int)((word >> (index & 31u)) & 1u);
}

static void prog_flag(Context *ctx, uint32_t block, uint32_t mgr, uint32_t index, uint32_t kind, uint32_t value, uint32_t lr) {
    int before = prog_bit(ctx, mgr, index, kind);
    if (before < 0) {
        return;
    }
    uint32_t hb = prog_hb(ctx);
    int opener = kind == 3u && value && (lr == LR_CHEST_OPEN_FLAG || lr == LR_DOOR_KEY_FLAG || lr == LR_DOOR_BOSS_FLAG);
    if (opener && before) {
        /* opened in another game while it still looked shut here: no reward,
           no key, see albw_prog::set_again_skips */
        mem_write32(ctx, block + PRG_SET_AGAIN_COURSE, prog_course(ctx));
        mem_write32(ctx, block + PRG_SET_AGAIN_INDEX, index);
        mem_write32(ctx, block + PRG_SET_AGAIN_HB, hb);
        mem_write32(ctx, block + PRG_SET_AGAIN_LR, lr);
        return;
    }
    if ((uint32_t)before == value) {
        return;
    }
    uint32_t flag = kind == 4u ? index & 0xFFFFu : index;
    prog_note(ctx, block, CAP_FLAG, kind, flag, value, lr);
    prog_count(ctx, block, kind == 4u ? P_EVENTS : P_FLAGS);
    if (opener) {
        mem_write32(ctx, block + PRG_SET_AGAIN_HB, 0u);
        mem_write32(ctx, block + PRG_LAST_FLAG_COURSE, prog_course(ctx));
        mem_write32(ctx, block + PRG_LAST_FLAG_KIND, kind);
        mem_write32(ctx, block + PRG_LAST_FLAG_INDEX, flag);
        mem_write32(ctx, block + PRG_LAST_FLAG_HB, hb);
        mem_write32(ctx, block + PRG_LAST_FLAG_STAGE, prog_stage(ctx));
        mem_write32(ctx, block + PRG_LAST_FLAG_LR, lr);
    }
}

/* CourseMgr::setFlag (r0 the manager, r1 the index, r2 the kind, r3 the
   value), every chest, door, switch and picture's flag, kind 4 an event flag */
RECOMP_OVERRIDE(0x004AD9C0) {
    uint32_t block = prog_block(ctx);
    if (block && ctx->r[1] && ctx->r[2] >= 1u && ctx->r[2] <= 4u && !prog_quiet(ctx, block)) {
        prog_flag(ctx, block, ctx->r[0], ctx->r[1], ctx->r[2], ctx->r[3] != 0u, ctx->r[14] & ~1u);
    }
    CALL(RECOMP_ORIGINAL(0x004AD9C0));
}

/* EventMgr::setEventFlag (r0 the manager, r1 the flag, r2 the value) from
   anywhere but setFlag above, which caught it already */
RECOMP_OVERRIDE(0x004CDF18) {
    uint32_t block = prog_block(ctx);
    uint32_t lr = ctx->r[14] & ~1u;
    if (block && lr != LR_FLAG_TO_EVENT && !prog_quiet(ctx, block)) {
        prog_flag(ctx, block, 0u, ctx->r[1], 4u, ctx->r[2] != 0u, lr);
    }
    CALL(RECOMP_ORIGINAL(0x004CDF18));
}

/* A short lease so a state loaded outside a room cannot leave item
   grants waiting for an absent host. */
static int prog_resources(Context *ctx, uint32_t block) {
    uint32_t stamp = mem_read32(ctx, block + PRG_RESOURCES);
    return stamp && prog_hb(ctx) - stamp <= 3u;
}

/* EUR rental counter, distinct from other stores and story rewards.
   +9D0 indexes the two item tables at 006A0348 and 006A0352.
   +A3A selects 0 = purchase or 1 = rental. Index 9 is not a tool. */
static uint32_t prog_article(Context *ctx, uint32_t shop, uint32_t *price) {
    if (!prog_heap(shop) || shop >= ALBW_HEAP_MAX - 0xA40u) {
        return 0u;
    }
    uint32_t index = mem_read8(ctx, shop + 0x9D0u);
    uint32_t rent = mem_read8(ctx, shop + 0xA3Au);
    if (index >= 9u || rent > 1u) {
        return 0u;
    }
    *price = mem_read16(ctx, shop + (rent ? 0x9CEu : 0x9CCu));
    return *price && *price <= 9999u ? (rent ? 0x20u : 0x09u) + index : 0u;
}

/* The shop's command 12 ignores the debit return value. Defer just this
   debit to the host, so the normal wallet watcher cannot send it again. */
RECOMP_OVERRIDE(0x0065307C) {
    uint32_t block = prog_block(ctx), shop = ctx->r[0], price = 0u;
    if (block && ctx->r[14] == 0x003120FCu && prog_resources(ctx, block) && !prog_quiet(ctx, block)) {
        uint32_t item = prog_article(ctx, shop, &price);
        if (item && ctx->r[1] == mem_read8(ctx, shop + 0xA3Au)) {
            prog_note(ctx, block, CAP_SHOP, item, price, 0u, ctx->r[14]);
            RETURN_TO(ctx->r[14]);
        }
    }
    CALL(RECOMP_ORIGINAL(0x0065307C));
}

/* The other shop callback starts ObjGetItem in state 3 (00652E48).
   Mark this exact grant even when it runs before the debit command. */
RECOMP_OVERRIDE(0x003126F0) {
    uint32_t block = prog_block(ctx), shop = ctx->r[0], price = 0u;
    if (block && prog_resources(ctx, block) && !prog_quiet(ctx, block)) {
        uint32_t item = prog_article(ctx, shop, &price);
        if (item && mem_read8(ctx, shop + 0x9D3u) == 3u) {
            mem_write32(ctx, block + PRG_SHOP_GRANT, item);
            mem_write32(ctx, block + PRG_SHOP_HB, prog_hb(ctx));
        }
    }
    CALL(RECOMP_ORIGINAL(0x003126F0));
}

/* EUR: the mother can take fewer than ten. Capture the cumulative donation
   target before the native subtraction, which also makes retries harmless. */
RECOMP_OVERRIDE(0x002559FC) {
    uint32_t block = prog_block(ctx);
    if (block && prog_resources(ctx, block) && !prog_quiet(ctx, block)
        && ctx->r[0] == mem_read32(ctx, ALBW_PTR_PLAYER_SINGLETON)) {
        uint32_t inv = prog_inventory(ctx), count = ctx->r[1];
        if (inv && count && count <= 10u) {
            uint32_t found = mem_read8(ctx, inv + INV_MAIAMAI_FOUND);
            uint32_t left = mem_read8(ctx, inv + INV_MAIAMAI_AVAILABLE);
            if (count <= left && left <= found && found <= 100u) {
                prog_note(ctx, block, CAP_KEY, CAP_KEY_MAIAMAI_SPEND, count, found - left + count, ctx->r[14] & ~1u);
            }
        }
    }
    CALL(RECOMP_ORIGINAL(0x002559FC));
}

static int prog_is_ravio_slot(uint32_t slot) {
    return (slot >= 2u && slot <= 4u) || (slot >= 6u && slot <= 11u);
}

/* Inventory::setItem (r0 the inventory, r1 the slot, r2 the level) outside the
   item-get, which tells its item: the stamina scroll, quests handed in,
   Ravio taking his items back */
RECOMP_OVERRIDE(0x002554BC) {
    uint32_t block = prog_block(ctx);
    uint32_t inv = ctx->r[0], slot = ctx->r[1], level = ctx->r[2], lr = ctx->r[14] & ~1u;
    if (block && slot < 45u && (lr < ALBW_FN_GIVE_ITEM || lr >= GRANT_END) && !prog_quiet(ctx, block) && inv == prog_inventory(ctx)) {
        uint32_t before = mem_read32(ctx, inv + INV_SLOTS + slot * 4u);
        if (lr == LR_RAVIO_RECLAIM && prog_is_ravio_slot(slot) && before == 1u && level == 0u && mem_read32(ctx, block + PRG_SUPPRESS_RECLAIM) != 0u) {
            prog_count(ctx, block, P_SKIPPED);
            RETURN_TO(ctx->r[14]);
        }
        if (before != level) {
            prog_note(ctx, block, CAP_SLOT, slot, level, before, lr);
            prog_count(ctx, block, P_SLOTS);
            if (level == 3u && prog_is_ravio_slot(slot) && prog_resources(ctx, block)) {
                /* The host issues the actual upgrade through OP_SET_SLOT. */
                RETURN_TO(ctx->r[14]);
            }
        }
    }
    CALL(RECOMP_ORIGINAL(0x002554BC));
}

/* a locked door's key spent, right after the door set its flag: free when
   another player opened it first, else told with that flag, for two players
   who opened it at once */
static int prog_spend(Context *ctx, uint32_t boss) {
    uint32_t block = prog_block(ctx);
    uint32_t lr = ctx->r[14] & ~1u;
    uint32_t opener = boss ? LR_DOOR_BOSS_FLAG : LR_DOOR_KEY_FLAG;
    if (!block || lr != (boss ? LR_DOOR_BOSS_SPEND : LR_DOOR_KEY_SPEND) || prog_quiet(ctx, block)) {
        return 0;
    }
    uint32_t hb = prog_hb(ctx);
    uint32_t mark = mem_read32(ctx, block + PRG_SET_AGAIN_HB);
    if (mark && mem_read32(ctx, block + PRG_SET_AGAIN_LR) == opener && hb - mark <= 1u) {
        mem_write32(ctx, block + PRG_SET_AGAIN_HB, 0u);
        prog_count(ctx, block, P_SKIPPED);
        return 1;
    }
    uint32_t inv = prog_inventory(ctx);
    uint32_t before = inv ? mem_read8(ctx, inv + (boss ? INV_BOSS_KEY : INV_SMALL_KEY)) : 0u;
    if (before && mem_read32(ctx, block + PRG_LAST_FLAG_LR) == opener && hb - mem_read32(ctx, block + PRG_LAST_FLAG_HB) <= 1u) {
        uint32_t door = (3u << 16) | (mem_read32(ctx, block + PRG_LAST_FLAG_INDEX) & 0xFFFFu);
        prog_note(ctx, block, CAP_KEY, boss ? CAP_KEY_BOSS_SPEND : CAP_KEY_SMALL_SPEND, door, before, lr);
        prog_count(ctx, block, P_KEYS);
    }
    return 0;
}

RECOMP_OVERRIDE(0x00361530) {
    if (prog_spend(ctx, 0u)) {
        RETURN_TO(ctx->r[14]);
    }
    CALL(RECOMP_ORIGINAL(0x00361530));
}

RECOMP_OVERRIDE(0x00361434) {
    if (prog_spend(ctx, 1u)) {
        RETURN_TO(ctx->r[14]);
    }
    CALL(RECOMP_ORIGINAL(0x00361434));
}

/*
 * From the item-get's override (albw_world.c), before the game's grant: 1
 * when the item comes out of a chest another player opened first, which
 * gives nothing then (ObjGetItem, its caller, does not look at the result).
 * Else the item is told, with the chest just opened as its source.
 */
int albw_prog_grant(Context *ctx) {
    uint32_t block = prog_block(ctx);
    if (!block || prog_quiet(ctx, block)) {
        return 0;
    }
    uint32_t lr = ctx->r[14] & ~1u, hb = prog_hb(ctx), item = ctx->r[0];
    uint32_t mark = mem_read32(ctx, block + PRG_SET_AGAIN_HB);
    if (mark && mem_read32(ctx, block + PRG_SET_AGAIN_LR) == LR_CHEST_OPEN_FLAG && lr == LR_OBJ_GET_ITEM_GRANT && hb - mark <= PROG_SOURCE_FRAMES) {
        mem_write32(ctx, block + PRG_SET_AGAIN_HB, 0u);
        prog_count(ctx, block, P_SKIPPED);
        return 1;
    }
    if (item >= 0x61u) {
        return 0;
    }
    if (item && lr == LR_OBJ_GET_ITEM_GRANT && item == mem_read32(ctx, block + PRG_SHOP_GRANT)) {
        mem_write32(ctx, block + PRG_SHOP_GRANT, 0u);
        if (prog_resources(ctx, block) && hb - mem_read32(ctx, block + PRG_SHOP_HB) <= 600u) {
            prog_count(ctx, block, P_SKIPPED);
            return 1;
        }
    }
    uint32_t source = 0u, has = 0u;
    if (mem_read32(ctx, block + PRG_LAST_FLAG_LR) == LR_CHEST_OPEN_FLAG && hb - mem_read32(ctx, block + PRG_LAST_FLAG_HB) <= PROG_SOURCE_FRAMES
        && mem_read32(ctx, block + PRG_LAST_FLAG_COURSE) == prog_course(ctx)) {
        source = (3u << 16) | (mem_read32(ctx, block + PRG_LAST_FLAG_INDEX) & 0xFFFFu);
        has = 1u;
        mem_write32(ctx, block + PRG_LAST_FLAG_LR, 0u);
    }
    prog_note(ctx, block, CAP_GRANT, item, source, has, lr);
    prog_count(ctx, block, P_GRANTS);
    /* Keep the item-get animation, but commit a Nice item only on approval. */
    return item >= 0x4Du && item <= 0x55u && prog_resources(ctx, block);
}

static void prog_call(Context *ctx, uint32_t routine, uint32_t ret) {
    ctx->r[14] = ret;
    ctx->r[15] = routine;
    ctx->thumb = 0;
    CALL(recomp_call);
}

static void prog_set_flag(Context *ctx, uint32_t block, uint32_t mgr, uint32_t index, uint32_t kind, uint32_t value, uint32_t ret) {
    mem_write32(ctx, block + PRG_REPLAYING_HB, prog_hb(ctx) + 1u);
    ctx->r[0] = mgr;
    ctx->r[1] = index;
    ctx->r[2] = kind;
    ctx->r[3] = value;
    prog_call(ctx, ALBW_FN_SET_FLAG, ret);
    if (!ctx->exit) {
        mem_write32(ctx, block + PRG_REPLAYING_HB, 0u);
    }
}

static void prog_give(Context *ctx, uint32_t block, uint32_t item, uint32_t player, uint32_t ret) {
    mem_write32(ctx, block + PRG_GIVING_HB, prog_hb(ctx) + 1u);
    ctx->r[0] = item;
    ctx->r[1] = player;
    prog_call(ctx, ALBW_FN_GIVE_ITEM, ret);
    if (!ctx->exit) {
        mem_write32(ctx, block + PRG_GIVING_HB, 0u);
    }
}

static void prog_hud(Context *ctx, uint32_t slot, uint32_t ret) {
    uint32_t hud = mem_read32(ctx, ALBW_PTR_HUD);
    if (!prog_ptr(hud)) {
        return;
    }
    ctx->r[0] = hud;
    ctx->r[1] = slot;
    prog_call(ctx, ALBW_FN_HUD_ITEM, ret);
}

/* CMD_APPLIED (1) done, CMD_NOT_NOW (2) not here, CMD_REFUSED (3) not sane */
static uint32_t prog_run(Context *ctx, uint32_t block, uint32_t cmd, uint32_t ret) {
    uint32_t op = mem_read32(ctx, cmd + CMD_OP);
    uint32_t a = mem_read32(ctx, cmd + CMD_A), b = mem_read32(ctx, cmd + CMD_B), c = mem_read32(ctx, cmd + CMD_C);
    uint32_t d = mem_read32(ctx, cmd + CMD_D), e = mem_read32(ctx, cmd + CMD_E);
    uint32_t course = prog_course(ctx), stage = prog_stage(ctx);
    uint32_t player = prog_player(ctx);
    uint32_t inv = player ? player + ALBW_OFF_INVENTORY : 0u;
    uint32_t mgr = mem_read32(ctx, ALBW_PTR_COURSE_MGR);
    if (!player) {
        return CMD_NOT_NOW;
    }
    switch (op) {
    case OP_SET_FLAG:
        if (!prog_ptr(mgr) || c > 1u) {
            return CMD_REFUSED;
        }
        if (a == 1u || a == 2u) {
            if (!b || b >= (a == 1u ? 32u : 256u)) {
                return CMD_REFUSED;
            }
            if (d != course || (a == 1u && e != stage)) {
                return CMD_NOT_NOW;
            }
            prog_set_flag(ctx, block, mgr, b, a, c, ret);
            return CMD_APPLIED;
        }
        if (a != 3u || b >= 256u || d >= 64u) {
            return CMD_REFUSED;
        }
        if (d == course && b) {
            prog_set_flag(ctx, block, mgr, b, 3u, c, ret);
            return CMD_APPLIED;
        }
        /* another dungeon's flag, or the compass: straight in its course's
           block, once the blocks are where they are thought to be */
        if (course >= 64u || mem_read32(ctx, mgr + 0x40u) != mgr + COURSE_BLOCKS + course * COURSE_BLOCK_SIZE) {
            return CMD_NOT_NOW;
        }
        mem_write32(ctx, block + PRG_REPLAYING_HB, prog_hb(ctx) + 1u);
        ctx->r[0] = mgr + COURSE_BLOCKS + d * COURSE_BLOCK_SIZE;
        ctx->r[1] = b;
        ctx->r[2] = c;
        prog_call(ctx, ALBW_FN_SET_SAVED_FLAG, ret);
        if (!ctx->exit) {
            mem_write32(ctx, block + PRG_REPLAYING_HB, 0u);
        }
        return CMD_APPLIED;
    case OP_SET_EVENT: {
        uint32_t events = mem_read32(ctx, ALBW_PTR_EVENT_MGR);
        if (!a || a > PROG_EVENT_FLAG_MAX || b > 1u || !prog_ptr(events)) {
            return CMD_REFUSED;
        }
        if (c && prog_ptr(mgr)) {
            prog_set_flag(ctx, block, mgr, a, 4u, b, ret);
            return CMD_APPLIED;
        }
        mem_write32(ctx, block + PRG_REPLAYING_HB, prog_hb(ctx) + 1u);
        ctx->r[0] = events;
        ctx->r[1] = a;
        ctx->r[2] = b;
        prog_call(ctx, ALBW_FN_SET_EVENT, ret);
        if (!ctx->exit) {
            mem_write32(ctx, block + PRG_REPLAYING_HB, 0u);
        }
        return CMD_APPLIED;
    }
    case OP_GRANT_ITEM:
        /* the first sword, which also gives the spin: not over a better one */
        if (a != 0x1Bu) {
            return CMD_REFUSED;
        }
        if (mem_read32(ctx, inv + INV_SLOTS) >= 2u) {
            return CMD_APPLIED;
        }
        prog_give(ctx, block, a, player, ret);
        return CMD_APPLIED;
    case OP_SET_SLOT: {
        if (a >= 45u || b > 5u || (c != SLOT_MODE_MONOTONE_MAX && c != SLOT_MODE_STAMINA_SCROLL && c != SLOT_MODE_RECLAIM_RENTED)) {
            return CMD_REFUSED;
        }
        uint32_t at = inv + INV_SLOTS + a * 4u;
        uint32_t cur = mem_read32(ctx, at);
        if (c == SLOT_MODE_RECLAIM_RENTED) {
            if (!prog_is_ravio_slot(a) || b != 0u) {
                return CMD_REFUSED;
            }
            if (cur != 1u) {
                return CMD_APPLIED;
            }
            mem_write32(ctx, at, 0u);
            if (d) {
                prog_hud(ctx, a, ret);
            }
            return CMD_APPLIED;
        }
        if (cur >= b) {
            return CMD_APPLIED;
        }
        if (c == SLOT_MODE_STAMINA_SCROLL) {
            uint32_t stamina = mem_read32(ctx, player + 0x5F8u);
            if (a != 0x26u || b != 2u) {
                return CMD_REFUSED;
            }
            mem_write32(ctx, at, b);
            if (prog_ptr(stamina)) {
                ctx->r[0] = stamina;
                ctx->r[1] = 1u;
                prog_call(ctx, ALBW_FN_STAMINA_UP, ret);
                if (ctx->exit) {
                    return CMD_INTERRUPTED;
                }
            }
        } else {
            mem_write32(ctx, at, b);
        }
        if (d) {
            prog_hud(ctx, a, ret);
        }
        return CMD_APPLIED;
    }
    case OP_KEY_REFUND:
        if (a >= 64u || b > 1u) {
            return CMD_REFUSED;
        }
        if (a == course) {
            uint32_t at = inv + (b ? INV_BOSS_KEY : INV_SMALL_KEY);
            uint8_t keys = mem_read8(ctx, at);
            mem_write8(ctx, at, b ? 1u : (keys < 8u ? keys + 1u : keys));
        } else {
            uint32_t at = inv + (b ? INV_BOSS_KEYS_BY_COURSE : INV_SMALL_KEYS_BY_COURSE) + a;
            uint8_t keys = mem_read8(ctx, at);
            mem_write8(ctx, at, b ? 1u : (keys < 8u ? keys + 1u : keys));
        }
        return CMD_APPLIED;
    case OP_HEART_ADD:
        /* through the game's own grant, one piece or one container to what
           this player has; never to a fallen Link */
        if (a > 1u) {
            return CMD_REFUSED;
        }
        if (!mem_read8(ctx, player + ALBW_OFF_PLAYER_HEALTH)) {
            return CMD_NOT_NOW;
        }
        prog_give(ctx, block, a ? 0x04u : 0x08u, player, ret);
        return CMD_APPLIED;
    case OP_MAIAMAI_SYNC:
        if (a) {
            return CMD_REFUSED;
        }
        if (mem_read8(ctx, inv + INV_MAIAMAI_FOUND) >= 100u) {
            return CMD_APPLIED;
        }
        ctx->r[0] = inv;
        prog_call(ctx, ALBW_FN_ADD_MAIAMAI, ret);
        return CMD_APPLIED;
    case OP_BOTTLE_QUEST:
        if (a) {
            return CMD_REFUSED;
        }
        for (uint32_t i = 0u; i < 5u; i++) {
            if (!mem_read32(ctx, inv + INV_BOTTLES + i * 4u)) {
                prog_give(ctx, block, 0x13u, player, ret);
                return CMD_APPLIED;
            }
        }
        return CMD_APPLIED;
    default:
        return CMD_REFUSED;
    }
}

/* runs the commands ALBW left, from Player_calc on the game thread, once no
   scene change and no event is under way */
void albw_prog_frame(Context *ctx) {
    uint32_t block = prog_block(ctx);
    if (!block) {
        return;
    }
    mem_write32(ctx, block + PRG_HOOK_HB, prog_hb(ctx));
    mem_write32(ctx, block + PRG_REPLAYING_HB, 0u);
    mem_write32(ctx, block + PRG_GIVING_HB, 0u);
    uint32_t written = mem_read32(ctx, block + PRG_CMD_WRITTEN);
    uint32_t done = mem_read32(ctx, block + PRG_CMD_DONE);
    uint32_t active = mem_read32(ctx, block + PRG_CMD_ACTIVE_SEQ);
    if (active) {
        mem_write32(ctx, block + PRG_CMD_ACTIVE_SEQ, 0u);
        uint32_t next = done + 1u ? done + 1u : 1u;
        if (active == next && written != done) {
            uint32_t cmd = block + PRG_CMD_BASE + (active % PRG_CMD_CAP) * PRG_CMD_SIZE;
            if (mem_read32(ctx, cmd + CMD_SEQ) == active && mem_read32(ctx, cmd + CMD_RESULT) == CMD_IN_PROGRESS) {
                mem_write32(ctx, cmd + CMD_RESULT, CMD_INTERRUPTED);
                prog_count(ctx, block, P_INTERRUPTED);
            }
            done = active;
            mem_write32(ctx, block + PRG_CMD_DONE, done);
        }
    }
    if (written == done) {
        return;
    }
    uint32_t game = mem_read32(ctx, ALBW_PTR_GAME_MGR);
    if (!prog_heap(game) || mem_read8(ctx, game + ALBW_OFF_GAME_SCENE_REQUEST) != 0xFFu) {
        return;
    }
    uint32_t events = mem_read32(ctx, ALBW_PTR_EVENT_MGR);
    if (prog_heap(events) && mem_read32(ctx, events + ALBW_OFF_EVENT_RUNNING) != 0u) {
        return;
    }
    uint32_t saved[16];
    uint8_t thumb = ctx->thumb;
    int32_t budget = ctx->budget;
    memcpy(saved, ctx->r, sizeof(saved));
    uint32_t ret = saved[14];
    ctx->budget = PROG_BUDGET;
    for (uint32_t n = 0u; done != written && n < PROG_COMMANDS_A_FRAME; n++) {
        uint32_t next = done + 1u ? done + 1u : 1u;
        uint32_t cmd = block + PRG_CMD_BASE + (next % PRG_CMD_CAP) * PRG_CMD_SIZE;
        if (mem_read32(ctx, cmd + CMD_SEQ) != next) {
            done = next;
            mem_write32(ctx, cmd + CMD_RESULT, CMD_REFUSED);
            mem_write32(ctx, block + PRG_CMD_DONE, done);
            prog_count(ctx, block, P_REFUSED);
            continue;
        }
        mem_write32(ctx, cmd + CMD_RESULT, CMD_IN_PROGRESS);
        mem_write32(ctx, block + PRG_CMD_ACTIVE_SEQ, next);
        uint32_t result = prog_run(ctx, block, cmd, ret);
        if (ctx->exit) {
            return;
        }
        mem_write32(ctx, block + PRG_CMD_ACTIVE_SEQ, 0u);
        mem_write32(ctx, cmd + CMD_RESULT, result);
        done = next;
        mem_write32(ctx, block + PRG_CMD_DONE, done);
        prog_count(ctx, block, result == CMD_APPLIED ? P_DONE : result == CMD_NOT_NOW ? P_NOT_NOW : P_REFUSED);
    }
    int32_t used = PROG_BUDGET - ctx->budget;
    memcpy(ctx->r, saved, sizeof(saved));
    ctx->thumb = thumb;
    ctx->budget = budget > used ? budget - used : 0;
}
