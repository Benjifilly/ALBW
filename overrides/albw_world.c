#include "overrides.h"
#include "albw_eur.h"

#include <stdint.h>
#include <string.h>

/*
 * The shared world (see crates/zakuro/src/albw_world.rs). What the player
 * cuts or breaks goes in a ring for ALBW to send, and so do the drops the
 * game draws for it. What the others broke comes back as commands, run here
 * with the game's own routines; the drops of a break done that way are not
 * drawn again, the breaker's are spawned instead.
 */

#define WORLD_BUDGET (1 << 24)
#define WORLD_LINGER 240u
#define WORLD_UNBOUND_LIFE 600u
#define WORLD_COMMANDS_A_FRAME 8u

enum { OP_GRASS = 1, OP_SHRUB = 2, OP_POT = 3, OP_ROCK = 4, OP_SPAWN = 5, OP_KILL = 6, OP_STATE = 7, OP_HEAL = 8, OP_GIVE = 9, OP_WALLET = 10 };
enum { CUT_GRASS = 1, CUT_SHRUB = 2, CUT_HEAL = 3, CUT_ITEM = 4 };
enum { C_CUT, C_SHRUB, C_SPAWN, C_CONSTRUCT, C_LOTTERY, C_SUPPRESSED, C_DONE, C_FAILED, C_DEATH, C_KILL, C_BOUND, C_CAPTURED };
enum { WLD_RES_NONE = 0, WLD_RES_APPLIED = 1, WLD_RES_NOT_NOW = 2, WLD_RES_REFUSED = 3, WLD_RES_INTERRUPTED = 4, WLD_RES_IN_PROGRESS = 5 };

#define CMD_SEQ    0x00u
#define CMD_OP     0x04u
#define CMD_A      0x08u
#define CMD_B      0x0Cu
#define CMD_C      0x10u
#define CMD_D      0x14u
#define CMD_RESULT 0x18u
#define CMD_DATA   0x20u /* descriptor +0x04..+0x2F, then +0x50..+0x59 */

#define CUT_SEQ    0x00u
#define CUT_KIND   0x04u
#define CUT_SOURCE 0x08u
#define CUT_INDEX  0x0Cu
#define CUT_HOW    0x10u
#define CUT_BEFORE 0x14u
#define CUT_AFTER  0x18u
#define CUT_HB     0x1Cu

#define DROP_SEQ    0x00u
#define DROP_SOURCE 0x04u
#define DROP_INDEX  0x08u
#define DROP_TYPE   0x0Cu
#define DROP_FLAGS  0x10u /* 1 not shared */
#define DROP_HB     0x14u
#define DROP_DATA   0x20u

#define BIND_TAG    0x00u
#define BIND_SLOT   0x04u
#define BIND_TYPE   0x08u
#define BIND_ACTOR  0x0Cu
#define BIND_HANDLE 0x10u
#define BIND_HB     0x14u
#define BIND_STATE  0x18u /* 1 queued, 2 built, 3 never built */

#define DESC_SIZE 0x2C4u
#define DESC_HEAD 0x2Cu
#define DESC_TAIL 0x0Au

static inline int world_heap(uint32_t ptr) {
    return ptr >= ALBW_HEAP_MIN && ptr < ALBW_HEAP_MAX;
}

static inline int world_static(uint32_t ptr) {
    return ptr >= 0x00100000u && ptr < 0x007B0000u && !(ptr & 3u);
}

static float world_f32(Context *ctx, uint32_t at) {
    uint32_t word = mem_read32(ctx, at);
    float value;
    memcpy(&value, &word, sizeof(value));
    return value;
}

static void world_set_f32(Context *ctx, uint32_t at, float value) {
    uint32_t word;
    memcpy(&word, &value, sizeof(word));
    mem_write32(ctx, at, word);
}

static uint32_t world_block(Context *ctx) {
    if (mem_read32(ctx, COOP_BASE) != COOP_MAGIC) {
        return 0u;
    }
    uint32_t block = mem_read32(ctx, COOP_WORLD_BLOCK);
    if (!world_heap(block) || (block & 0xFFFu) || mem_read32(ctx, block) != 0x53455246u || mem_read32(ctx, block + 4u) != 0x444C5743u) {
        return 0u;
    }
    return block;
}

static uint32_t world_hb(Context *ctx) {
    return mem_read32(ctx, ALBW_SCRATCH_HEARTBEAT);
}

static void world_count(Context *ctx, uint32_t block, uint32_t which) {
    uint32_t at = block + WLD_COUNTERS + which * 4u;
    mem_write32(ctx, at, mem_read32(ctx, at) + 1u);
}

static void world_copy(Context *ctx, uint32_t dst, uint32_t src, uint32_t len) {
    for (uint32_t i = 0u; i < len; i++) {
        mem_write8(ctx, dst + i, mem_read8(ctx, src + i));
    }
}

/* the live actor a handle names */
static uint32_t world_actor(Context *ctx, uint32_t handle) {
    uint32_t mgr = mem_read32(ctx, ALBW_PTR_WORLD_MGR);
    if (!world_heap(mgr) || !handle) {
        return 0u;
    }
    uint32_t table = mem_read32(ctx, mgr + ALBW_OFF_ACTOR_TABLE);
    uint32_t end = mem_read32(ctx, mgr + ALBW_OFF_ACTOR_TABLE + 8u);
    uint32_t at = table + (handle >> 22) * 4u;
    if (!world_heap(table) || at >= end) {
        return 0u;
    }
    uint32_t actor = mem_read32(ctx, at);
    if (!world_heap(actor) || mem_read32(ctx, actor + ALBW_OFF_ACTOR_HANDLE) != handle || mem_read8(ctx, actor + ALBW_OFF_ACTOR_HIDING)) {
        return 0u;
    }
    return actor;
}

typedef struct {
    uint32_t vtable, count, records, size;
} WorldFamily;

static const WorldFamily world_families[] = {
    { ALBW_GRASS_VTABLE, 0x630u, 0x634u, 0x104u },
    { ALBW_LAWN_VTABLE, 0x630u, 0x634u, 0x104u },
    { ALBW_SHRUB_VTABLE, 0x62Cu, 0x630u, 0xD8u },
    { ALBW_POT_VTABLE, 0x620u, 0x624u, 0x104u },
    { ALBW_ROCK_VTABLE, 0x620u, 0x624u, 0x118u },
};

static uint32_t world_placement(Context *ctx, uint32_t batch, uint32_t index) {
    if (index >= mem_read32(ctx, batch + 0x478u)) {
        return 0u;
    }
    uint32_t table = mem_read32(ctx, batch + 0x480u);
    if (!world_heap(table)) {
        return 0u;
    }
    uint32_t placement = mem_read32(ctx, table + index * 4u);
    return world_heap(placement) ? placement : 0u;
}

/* the record of a batch's instance, the batch of one of these kinds */
static uint32_t world_record(Context *ctx, uint32_t batch, uint32_t index, uint32_t vtable_a, uint32_t vtable_b) {
    if (!world_heap(batch)) {
        return 0u;
    }
    uint32_t vtable = mem_read32(ctx, batch);
    if (vtable != vtable_a && vtable != vtable_b) {
        return 0u;
    }
    for (size_t i = 0; i < sizeof(world_families) / sizeof(world_families[0]); i++) {
        const WorldFamily *family = &world_families[i];
        if (family->vtable != vtable) {
            continue;
        }
        uint32_t count = mem_read32(ctx, batch + family->count);
        uint32_t records = mem_read32(ctx, batch + family->records);
        if (index >= count || count > 4096u || !world_heap(records) || !world_placement(ctx, batch, index)) {
            return 0u;
        }
        return records + index * family->size;
    }
    return 0u;
}

/* props that are whole actors with a state machine, in the order
   albw_world.rs knows them: the state set again with the game's own
   setter, or their own reaction run again */
typedef struct {
    uint32_t vtable, machine, setter, count, reaction;
} WorldProp;

static const WorldProp world_props[] = {
    { 0x006D1830u, 0x414u, 0x0065CAA4u, 0x490u, 0u }, /* ObjScarecrow */
    { 0x006CFA74u, 0x788u, 0x0065BB50u, 0u, 0u },     /* MojSignboard */
    { 0x006DC288u, 0x40Cu, 0x0065BB50u, 0u, 0u },     /* MojSwitchCandle */
    { 0x006CFB70u, 0x408u, 0x001C4538u, 0u, 1u },     /* MojSwitchHit */
    { 0x006D4D24u, 0x428u, 0x003AAAE4u, 0u, 1u },     /* MojSwitchStep */
    { 0x006E25B8u, 0x428u, 0x003AAAE4u, 0u, 1u },     /* MojSwitchTile* */
    { 0x006D8010u, 0x414u, 0x0027E80Cu, 0u, 2u },     /* MojSwitchColor */
    { 0x006D80C8u, 0x4BCu, 0x00660F48u, 0u, 0u },     /* MojSwitchWater */
    { 0x006D4C50u, 0x4C0u, 0x0065F16Cu, 0u, 0u },     /* MojSwitchPull */
    { 0x006DC340u, 0x4B8u, 0x006637E8u, 0u, 0u },     /* MojSwitchTongue */
    { 0x006E2500u, 0x414u, 0x00665B58u, 0u, 0u },     /* MojSwitchSunlight */
    { 0x006E2670u, 0x40Cu, 0x00665C9Cu, 0u, 0u },     /* MojWindowSunlight */
    { 0x006C6864u, 0x40Cu, 0x0065718Cu, 0u, 0u },     /* MojIceCube */
};

static uint32_t world_find_index(Context *ctx, uint32_t batch, uint32_t pos_ptr) {
    if (!world_heap(batch)) {
        return 0xFFFFFFFFu;
    }
    uint32_t vtable = mem_read32(ctx, batch);
    for (size_t i = 0; i < sizeof(world_families) / sizeof(world_families[0]); i++) {
        const WorldFamily *family = &world_families[i];
        if (family->vtable != vtable) {
            continue;
        }
        uint32_t count = mem_read32(ctx, batch + family->count);
        uint32_t records = mem_read32(ctx, batch + family->records);
        if (!count || count > 4096u || !world_heap(records)) {
            return 0xFFFFFFFFu;
        }
        uint32_t span = count * family->size;
        if (pos_ptr >= records && pos_ptr < records + span) {
            return (pos_ptr - records) / family->size;
        }
        if (pos_ptr >= 0x08000000u && pos_ptr <= 0x3FFFFFF0u) {
            float x = world_f32(ctx, pos_ptr);
            float z = world_f32(ctx, pos_ptr + 8u);
            for (uint32_t idx = 0u; idx < count; idx++) {
                uint32_t placement = world_placement(ctx, batch, idx);
                if (!placement) {
                    continue;
                }
                float dx = x - world_f32(ctx, placement + 4u);
                float dz = z - world_f32(ctx, placement + 12u);
                if (dx * dx + dz * dz < 0.36f) {
                    return idx;
                }
            }
        }
        return 0xFFFFFFFFu;
    }
    return 0xFFFFFFFFu;
}

static int world_shared_type(uint32_t type) {
    switch (type) {
    case 36: case 37: case 45: case 63: case 64: case 66: case 93:
    case 106: case 107: case 129: case 130: case 131:
    case 526: case 529: case 531: case 562: case 585:
        return 1;
    default:
        return 0;
    }
}

static uint32_t world_desc_type(Context *ctx, uint32_t desc) {
    if (!world_heap(desc)) {
        return 0xFFFFFFFFu;
    }
    uint32_t profile = mem_read32(ctx, desc);
    if (!world_heap(profile) && !world_static(profile)) {
        return 0xFFFFFFFFu;
    }
    return mem_read32(ctx, profile + 8u);
}

typedef struct {
    uint32_t source, hb, index;
} WorldScope;

static WorldScope world_enter(Context *ctx, uint32_t block, uint32_t source, uint32_t index) {
    WorldScope was = {
        mem_read32(ctx, block + WLD_SCOPE_SOURCE),
        mem_read32(ctx, block + WLD_SCOPE_HB),
        mem_read32(ctx, block + WLD_SCOPE_INDEX),
    };
    mem_write32(ctx, block + WLD_SCOPE_SOURCE, source);
    mem_write32(ctx, block + WLD_SCOPE_HB, world_hb(ctx));
    mem_write32(ctx, block + WLD_SCOPE_INDEX, index);
    return was;
}

static void world_leave(Context *ctx, uint32_t block, WorldScope was) {
    mem_write32(ctx, block + WLD_SCOPE_SOURCE, was.source);
    mem_write32(ctx, block + WLD_SCOPE_HB, was.hb);
    mem_write32(ctx, block + WLD_SCOPE_INDEX, was.index);
}

static int world_scope(Context *ctx, uint32_t block, uint32_t *source, uint32_t *index) {
    uint32_t hb = world_hb(ctx);
    if (mem_read32(ctx, block + WLD_SCOPE_HB) != hb || mem_read32(ctx, block + WLD_DEATH_HB) == hb) {
        return 0;
    }
    *source = mem_read32(ctx, block + WLD_SCOPE_SOURCE);
    *index = mem_read32(ctx, block + WLD_SCOPE_INDEX);
    return *source != 0u;
}

static int world_replaying(Context *ctx, uint32_t block) {
    return mem_read32(ctx, block + WLD_REPLAYING) == world_hb(ctx) + 1u;
}

/* keeps the drops of a break the others made from being drawn here too */
static void world_suppress(Context *ctx, uint32_t block, uint32_t batch, uint32_t index) {
    uint32_t placement = world_placement(ctx, batch, index);
    uint32_t hb = world_hb(ctx);
    uint32_t pick = block + WLD_SUPPRESS;
    uint32_t soonest = 0xFFFFFFFFu;
    for (uint32_t i = 0u; i < WLD_SUPPRESS_CAP; i++) {
        uint32_t entry = block + WLD_SUPPRESS + i * WLD_SUPPRESS_SIZE;
        uint32_t until = mem_read32(ctx, entry + 0x10u);
        if ((int32_t)(until - hb) <= 0) {
            pick = entry;
            break;
        }
        if (until < soonest) {
            soonest = until;
            pick = entry;
        }
    }
    mem_write32(ctx, pick + 0x00u, batch);
    mem_write32(ctx, pick + 0x04u, index);
    mem_write32(ctx, pick + 0x08u, placement ? mem_read32(ctx, placement + 4u) : 0u);
    mem_write32(ctx, pick + 0x0Cu, placement ? mem_read32(ctx, placement + 12u) : 0u);
    mem_write32(ctx, pick + 0x10u, hb + WORLD_LINGER);
}

/* the same for a whole actor: whatever its lottery draws, drawn in its scope */
static void world_suppress_actor(Context *ctx, uint32_t block, uint32_t actor) {
    world_suppress(ctx, block, actor, 0xFFFFFFFFu);
    for (uint32_t i = 0u; i < WLD_SUPPRESS_CAP; i++) {
        uint32_t entry = block + WLD_SUPPRESS + i * WLD_SUPPRESS_SIZE;
        if (mem_read32(ctx, entry) == actor && mem_read32(ctx, entry + 4u) == 0xFFFFFFFFu) {
            mem_write32(ctx, entry + 4u, 0xFFFFFFFEu);
        }
    }
}

static int world_suppressed(Context *ctx, uint32_t block, uint32_t source, uint32_t index, uint32_t desc) {
    uint32_t hb = world_hb(ctx);
    float x = world_f32(ctx, desc + 4u), z = world_f32(ctx, desc + 12u);
    for (uint32_t i = 0u; i < WLD_SUPPRESS_CAP; i++) {
        uint32_t entry = block + WLD_SUPPRESS + i * WLD_SUPPRESS_SIZE;
        if ((int32_t)(mem_read32(ctx, entry + 0x10u) - hb) <= 0 || mem_read32(ctx, entry) != source) {
            continue;
        }
        if (mem_read32(ctx, entry + 4u) == 0xFFFFFFFEu) {
            return 1;
        }
        if (index != 0xFFFFFFFFu && mem_read32(ctx, entry + 4u) == index) {
            return 1;
        }
        float dx = x - world_f32(ctx, entry + 8u), dz = z - world_f32(ctx, entry + 12u);
        if (dx * dx + dz * dz < 0.36f) {
            return 1;
        }
    }
    return 0;
}

static void world_note_cut(Context *ctx, uint32_t block, uint32_t kind, uint32_t source, uint32_t index, uint32_t how, uint32_t before, uint32_t after) {
    uint32_t seq = mem_read32(ctx, block + WLD_CUTS_HEAD) + 1u;
    if (!seq) {
        seq = 1u;
    }
    uint32_t entry = block + WLD_CUTS_BASE + (seq % WLD_CUTS_CAP) * WLD_CUTS_SIZE;
    mem_write32(ctx, entry + CUT_SEQ, 0u);
    mem_write32(ctx, entry + CUT_KIND, kind);
    mem_write32(ctx, entry + CUT_SOURCE, source);
    mem_write32(ctx, entry + CUT_INDEX, index);
    mem_write32(ctx, entry + CUT_HOW, how);
    mem_write32(ctx, entry + CUT_BEFORE, before);
    mem_write32(ctx, entry + CUT_AFTER, after);
    mem_write32(ctx, entry + CUT_HB, world_hb(ctx));
    mem_write32(ctx, entry + CUT_SEQ, seq);
    mem_write32(ctx, block + WLD_CUTS_HEAD, seq);
}

/* a binding follows a queued spawn to the actor the game builds from it */
static uint32_t world_bind(Context *ctx, uint32_t block, uint32_t tag, uint32_t slot, uint32_t type) {
    uint32_t hb = world_hb(ctx);
    uint32_t pick = 0u;
    uint32_t oldest = 0u;
    uint32_t oldest_age = 0u;
    for (uint32_t i = 0u; i < WLD_BINDINGS_CAP; i++) {
        uint32_t entry = block + WLD_BINDINGS + i * WLD_BINDING_SIZE;
        uint32_t state = mem_read32(ctx, entry + BIND_STATE);
        uint32_t age = hb - mem_read32(ctx, entry + BIND_HB);
        if (!mem_read32(ctx, entry + BIND_TAG) || state == 3u || (state == 1u && age > WORLD_UNBOUND_LIFE)) {
            pick = entry;
            break;
        }
        if (age >= oldest_age) {
            oldest_age = age;
            oldest = entry;
        }
    }
    if (!pick) {
        pick = oldest ? oldest : block + WLD_BINDINGS;
    }
    mem_write32(ctx, pick + BIND_TAG, 0u);
    mem_write32(ctx, pick + BIND_SLOT, slot);
    mem_write32(ctx, pick + BIND_TYPE, type);
    mem_write32(ctx, pick + BIND_ACTOR, 0u);
    mem_write32(ctx, pick + BIND_HANDLE, 0u);
    mem_write32(ctx, pick + BIND_HB, hb);
    mem_write32(ctx, pick + BIND_STATE, 1u);
    mem_write32(ctx, pick + BIND_TAG, tag);
    return pick;
}

static uint32_t world_note_drop(Context *ctx, uint32_t block, uint32_t source, uint32_t index, uint32_t type, uint32_t flags, uint32_t desc) {
    uint32_t seq = mem_read32(ctx, block + WLD_DROPS_HEAD) + 1u;
    if (!seq || seq >= 0x80000000u) {
        seq = 1u;
    }
    uint32_t entry = block + WLD_DROPS_BASE + (seq % WLD_DROPS_CAP) * WLD_DROPS_SIZE;
    mem_write32(ctx, entry + DROP_SEQ, 0u);
    mem_write32(ctx, entry + DROP_SOURCE, source);
    mem_write32(ctx, entry + DROP_INDEX, index);
    mem_write32(ctx, entry + DROP_TYPE, type);
    mem_write32(ctx, entry + DROP_FLAGS, flags);
    mem_write32(ctx, entry + DROP_HB, world_hb(ctx));
    world_copy(ctx, entry + DROP_DATA, desc + 4u, DESC_HEAD);
    world_copy(ctx, entry + DROP_DATA + DESC_HEAD, desc + 0x50u, DESC_TAIL);
    mem_write32(ctx, entry + DROP_SEQ, seq);
    mem_write32(ctx, block + WLD_DROPS_HEAD, seq);
    world_count(ctx, block, C_CAPTURED);
    return seq;
}

/* whether a spawn of a drop is one of a break's, and whether this game
   leaves it to the breaker's: 1 when it does */
static int world_spawn_gate(Context *ctx, uint32_t block, uint32_t desc, uint32_t *noted) {
    *noted = 0u;
    uint32_t type = world_desc_type(ctx, desc);
    if (type == 0xFFFFFFFFu) {
        return 0;
    }
    int shared = world_shared_type(type);
    if (world_replaying(ctx, block)) {
        if (shared) {
            world_count(ctx, block, C_SUPPRESSED);
            return 1;
        }
        return 0;
    }
    uint32_t source = 0u, index = 0xFFFFFFFFu;
    if (!world_scope(ctx, block, &source, &index)) {
        return 0;
    }
    if (shared && world_suppressed(ctx, block, source, index, desc)) {
        world_count(ctx, block, C_SUPPRESSED);
        return 1;
    }
    uint32_t handle = world_heap(source) ? mem_read32(ctx, source + ALBW_OFF_ACTOR_HANDLE) : 0u;
    *noted = world_note_drop(ctx, block, handle, index, type, shared ? 0u : 1u, desc);
    if (!shared) {
        *noted = 0u;
    }
    return 0;
}

static void world_call(Context *ctx, uint32_t routine, uint32_t ret) {
    ctx->r[14] = ret;
    ctx->r[15] = routine;
    ctx->thumb = 0;
    CALL(recomp_call);
}

static uint32_t world_spawn(Context *ctx, uint32_t block, uint32_t cmd, uint32_t ret) {
    uint32_t tag = mem_read32(ctx, cmd + CMD_A);
    uint32_t type = mem_read32(ctx, cmd + CMD_B);
    if (!tag || type >= 0x280u || !world_shared_type(type)) {
        return 3u;
    }
    uint32_t profile = mem_read32(ctx, ALBW_PTR_PROFILES + type * 4u);
    uint32_t mgr = mem_read32(ctx, ALBW_PTR_WORLD_MGR);
    if ((!world_heap(profile) && !world_static(profile)) || mem_read32(ctx, profile + 8u) != type || !world_heap(mgr)) {
        return 3u;
    }
    uint32_t desc = block + WLD_DESC;
    ctx->r[0] = desc;
    world_call(ctx, ALBW_FN_DESC_INIT, ret);
    if (ctx->exit) {
        return 0u;
    }
    mem_write32(ctx, desc, profile);
    world_copy(ctx, desc + 4u, cmd + CMD_DATA, DESC_HEAD);
    world_copy(ctx, desc + 0x50u, cmd + CMD_DATA + DESC_HEAD, DESC_TAIL);
    uint32_t count = mem_read32(ctx, mgr + 0x34u);
    uint32_t cap = mem_read32(ctx, mgr + 0x2Cu);
    uint32_t head = mem_read32(ctx, mgr + 0x30u);
    uint32_t array = mem_read32(ctx, mgr + 0x28u);
    if (count >= cap || cap > 4096u || head >= cap || !world_heap(array)) {
        return 2u;
    }
    uint32_t at = count + head;
    if (at >= cap) {
        at -= cap;
    }
    uint32_t slot = array + at * DESC_SIZE;
    ctx->r[0] = mgr;
    ctx->r[1] = desc;
    world_call(ctx, ALBW_FN_SPAWN_QUEUE, ret);
    if (ctx->exit) {
        return 0u;
    }
    if (mem_read32(ctx, mgr + 0x34u) != count + 1u) {
        return 2u;
    }
    world_bind(ctx, block, tag, slot, type);
    return 1u;
}

/* what the others picked up or spent, given to the player here */
static uint32_t world_reward(Context *ctx, uint32_t block, uint32_t cmd, uint32_t op, uint32_t ret) {
    uint32_t singleton = mem_read32(ctx, ALBW_PTR_PLAYER_SINGLETON);
    uint32_t player = world_heap(singleton) ? mem_read32(ctx, singleton + ALBW_OFF_PLAYER_FROM_SINGLETON) : 0u;
    uint32_t value = mem_read32(ctx, cmd + CMD_A);
    if (!world_heap(player)) {
        return 2u;
    }
    switch (op) {
    case OP_HEAL:
        if (!value || value > 80u) {
            return 3u;
        }
        ctx->r[0] = singleton;
        ctx->r[1] = value;
        ctx->r[2] = 1u;
        world_call(ctx, ALBW_FN_HEAL, ret);
        return ctx->exit ? 0u : 1u;
    case OP_GIVE: {
        if (!value || value > 0x200u) {
            return 3u;
        }
        mem_write32(ctx, block + WLD_GIVING, world_hb(ctx) + 1u);
        ctx->r[0] = value;
        ctx->r[1] = player;
        world_call(ctx, ALBW_FN_GIVE_ITEM, ret);
        if (ctx->exit) {
            return 0u;
        }
        mem_write32(ctx, block + WLD_GIVING, 0u);
        return 1u;
    }
    case OP_WALLET: {
        int32_t delta = (int32_t)value;
        if (!delta || delta < -9999 || delta > 9999) {
            return WLD_RES_REFUSED;
        }
        uint32_t wallet = player + ALBW_OFF_PLAYER_WALLET;
        uint32_t before = mem_read16(ctx, wallet + 0xF0u);
        mem_write32(ctx, block + WLD_WALLET_PLAYER, player);
        mem_write32(ctx, block + WLD_WALLET_BEFORE, before);
        mem_write32(ctx, block + WLD_WALLET_DELTA, value);
        mem_write32(ctx, block + WLD_WALLET_IN_FLIGHT, 1u);
        ctx->r[0] = wallet;
        ctx->r[1] = value;
        world_call(ctx, ALBW_FN_WALLET_ADD, ret);
        if (ctx->exit) {
            return 0u;
        }
        uint32_t after = mem_read16(ctx, wallet + 0xF0u);
        mem_write32(ctx, block + WLD_WALLET_APPLIED, mem_read32(ctx, block + WLD_WALLET_APPLIED) + (after - before));
        mem_write32(ctx, block + WLD_WALLET_IN_FLIGHT, 0u);
        return WLD_RES_APPLIED;
    }
    default:
        return 3u;
    }
}

static uint32_t world_run(Context *ctx, uint32_t block, uint32_t cmd, uint32_t ret) {
    uint32_t op = mem_read32(ctx, cmd + CMD_OP);
    if (op == OP_SPAWN) {
        return world_spawn(ctx, block, cmd, ret);
    }
    if (op == OP_HEAL || op == OP_GIVE || op == OP_WALLET) {
        return world_reward(ctx, block, cmd, op, ret);
    }
    uint32_t actor = world_actor(ctx, mem_read32(ctx, cmd + CMD_A));
    uint32_t index = mem_read32(ctx, cmd + CMD_B);
    uint32_t how = mem_read32(ctx, cmd + CMD_C);
    if (!actor) {
        return 2u;
    }
    switch (op) {
    case OP_GRASS: {
        uint32_t record = world_record(ctx, actor, index, ALBW_GRASS_VTABLE, ALBW_LAWN_VTABLE);
        if (!record || how > 5u) {
            return 3u;
        }
        uint32_t timelines = mem_read32(ctx, actor + 0x618u);
        uint8_t state = mem_read8(ctx, record);
        if (index >= mem_read32(ctx, actor + 0x610u) || !world_heap(timelines) || !mem_read32(ctx, timelines + index * 4u) || !mem_read32(ctx, record + 8u)) {
            return 3u;
        }
        if (state == 2u || state == 5u) {
            return 2u;
        }
        world_suppress(ctx, block, actor, index);
        mem_write32(ctx, block + WLD_REPLAYING, world_hb(ctx) + 1u);
        ctx->r[0] = actor;
        ctx->r[1] = index;
        ctx->r[2] = how;
        world_call(ctx, ALBW_FN_GRASS_CUT, ret);
        if (ctx->exit) {
            return 0u;
        }
        mem_write32(ctx, block + WLD_REPLAYING, 0u);
        return 1u;
    }
    case OP_SHRUB: {
        uint32_t record = world_record(ctx, actor, index, ALBW_SHRUB_VTABLE, ALBW_SHRUB_VTABLE);
        if (!record || how > 3u) {
            return 3u;
        }
        if (mem_read8(ctx, record) != 0u) {
            return 2u;
        }
        world_suppress(ctx, block, actor, index);
        mem_write8(ctx, record + 0xD5u, 0u);
        mem_write8(ctx, record, how == 3u ? 6u : 2u);
        if (how == 1u || how == 2u) {
            mem_write32(ctx, block + WLD_SOUND, ALBW_SOUND_VTABLE);
            mem_write32(ctx, block + WLD_SOUND + 4u, how == 1u ? ALBW_SE_SHRUB_BREAK : ALBW_SE_SHRUB_CUT);
            ctx->r[0] = actor;
            ctx->r[1] = block + WLD_SOUND;
            ctx->r[2] = record + 0x1Cu;
            ctx->r[3] = 0u;
            world_call(ctx, ALBW_FN_PLAY_SOUND, ret);
            if (ctx->exit) {
                return 0u;
            }
        }
        return 1u;
    }
    case OP_POT: {
        uint32_t record = world_record(ctx, actor, index, ALBW_POT_VTABLE, ALBW_POT_VTABLE);
        if (!record) {
            return 3u;
        }
        uint8_t state = mem_read8(ctx, record);
        if (state != 0u && state != 3u) {
            return 2u;
        }
        world_suppress(ctx, block, actor, index);
        mem_write8(ctx, record, how == 1u ? 1u : 2u);
        return 1u;
    }
    case OP_ROCK: {
        uint32_t record = world_record(ctx, actor, index, ALBW_ROCK_VTABLE, ALBW_ROCK_VTABLE);
        if (!record) {
            return 3u;
        }
        uint8_t state = mem_read8(ctx, record);
        if (state != 0u && state != 1u) {
            return 2u;
        }
        world_suppress(ctx, block, actor, index);
        mem_write8(ctx, record, how == 2u ? 2u : 3u);
        return 1u;
    }
    case OP_KILL:
        mem_write8(ctx, actor + ALBW_OFF_ACTOR_HIDING, 1u);
        world_count(ctx, block, C_KILL);
        return 1u;
    case OP_STATE: {
        uint32_t which = how & 0xFFu;
        if (which >= sizeof(world_props) / sizeof(world_props[0]) || index > 0x7Fu) {
            return 3u;
        }
        const WorldProp *prop = &world_props[which];
        uint32_t actor_vt = mem_read32(ctx, actor);
        if (actor_vt != prop->vtable && !(which == 5u && world_static(actor_vt) && mem_read32(ctx, actor_vt + 0x1Cu) == 0x00338AFCu)) {
            return 3u;
        }
        if (how & 0x100u) {
            world_suppress_actor(ctx, block, actor);
        }
        if (prop->count) {
            mem_write32(ctx, actor + prop->count, mem_read32(ctx, cmd + CMD_D));
        }
        if (prop->reaction == 1u) {
            ctx->r[0] = actor;
            ctx->r[1] = 1u;
        } else if (prop->reaction == 2u) {
            ctx->r[0] = actor;
            ctx->r[1] = index;
        } else {
            ctx->r[0] = actor + prop->machine;
            ctx->r[1] = index;
        }
        world_call(ctx, prop->setter, ret);
        if (ctx->exit) {
            return 0u;
        }
        return 1u;
    }
    default:
        return 3u;
    }
}

static void world_reconcile_wallet(Context *ctx, uint32_t block) {
    if (!mem_read32(ctx, block + WLD_WALLET_IN_FLIGHT)) {
        return;
    }
    uint32_t saved_player = mem_read32(ctx, block + WLD_WALLET_PLAYER);
    uint32_t before = mem_read32(ctx, block + WLD_WALLET_BEFORE);
    uint32_t singleton = mem_read32(ctx, ALBW_PTR_PLAYER_SINGLETON);
    uint32_t cur_player = world_heap(singleton) ? mem_read32(ctx, singleton + ALBW_OFF_PLAYER_FROM_SINGLETON) : 0u;
    if (world_heap(saved_player) && cur_player == saved_player && before <= 9999u) {
        uint32_t after = mem_read16(ctx, saved_player + ALBW_OFF_PLAYER_WALLET + 0xF0u);
        if (after <= 9999u) {
            mem_write32(ctx, block + WLD_WALLET_APPLIED, mem_read32(ctx, block + WLD_WALLET_APPLIED) + (after - before));
        }
    }
    mem_write32(ctx, block + WLD_WALLET_IN_FLIGHT, 0u);
}

static void world_count_result(Context *ctx, uint32_t block, uint32_t result) {
    if (result == WLD_RES_APPLIED) {
        world_count(ctx, block, C_DONE);
        return;
    }
    world_count(ctx, block, C_FAILED);
    uint32_t at = result == WLD_RES_NOT_NOW ? WLD_CMD_NOT_NOW
        : result == WLD_RES_REFUSED ? WLD_CMD_REFUSED
        : result == WLD_RES_INTERRUPTED ? WLD_CMD_INTERRUPTED
        : 0u;
    if (at) {
        mem_write32(ctx, block + at, mem_read32(ctx, block + at) + 1u);
    }
}

/* runs the commands ALBW left, from Player_calc on the game thread */
void albw_world_frame(Context *ctx) {
    uint32_t block = world_block(ctx);
    if (!block) {
        return;
    }
    world_reconcile_wallet(ctx, block);
    mem_write32(ctx, block + WLD_REPLAYING, 0u);
    mem_write32(ctx, block + WLD_GIVING, 0u);
    uint32_t active = mem_read32(ctx, block + WLD_CMD_ACTIVE);
    if (active != 0u) {
        uint32_t cmd = block + WLD_CMD_BASE + (active % WLD_CMD_CAP) * WLD_CMD_SIZE;
        uint32_t written_now = mem_read32(ctx, block + WLD_CMD_WRITTEN);
        uint32_t done_now = mem_read32(ctx, block + WLD_CMD_DONE);
        if (mem_read32(ctx, cmd + CMD_SEQ) == active && mem_read32(ctx, cmd + CMD_RESULT) == WLD_RES_IN_PROGRESS) {
            mem_write32(ctx, cmd + CMD_RESULT, WLD_RES_INTERRUPTED);
            world_count_result(ctx, block, WLD_RES_INTERRUPTED);
            if (done_now + 1u == active && (int32_t)(written_now - active) >= 0) {
                mem_write32(ctx, block + WLD_CMD_DONE, active);
            }
        }
        mem_write32(ctx, block + WLD_CMD_ACTIVE, 0u);
    }
    uint32_t peer_lease = mem_read32(ctx, block + WLD_PEER_LEASE);
    if (peer_lease > 0u) {
        mem_write32(ctx, block + WLD_PEER_LEASE, peer_lease - 1u);
    }
    uint32_t blk_lease = mem_read32(ctx, block + WLD_BLOCK_LEASE);
    if (blk_lease > 0u) {
        mem_write32(ctx, block + WLD_BLOCK_LEASE, blk_lease - 1u);
        uint32_t bcnt = mem_read32(ctx, block + WLD_BLOCK_COUNT);
        if (bcnt > WLD_BLOCK_CAP) {
            bcnt = WLD_BLOCK_CAP;
        }
        for (uint32_t i = 0u; i < bcnt; i++) {
            uint32_t entry = block + WLD_BLOCK_BASE + i * WLD_BLOCK_STRIDE;
            uint32_t l = mem_read32(ctx, entry + WBLK_LEASE);
            if (l > 0u) {
                mem_write32(ctx, entry + WBLK_LEASE, l - 1u);
            }
        }
    }
    uint32_t written = mem_read32(ctx, block + WLD_CMD_WRITTEN);
    uint32_t done = mem_read32(ctx, block + WLD_CMD_DONE);
    if (written == done) {
        return;
    }
    uint32_t game = mem_read32(ctx, ALBW_PTR_GAME_MGR);
    if (!world_heap(game) || mem_read8(ctx, game + ALBW_OFF_GAME_SCENE_REQUEST) != 0xFFu) {
        return;
    }
    uint32_t saved[16];
    uint8_t thumb = ctx->thumb;
    int32_t budget = ctx->budget;
    memcpy(saved, ctx->r, sizeof(saved));
    uint32_t ret = saved[14];
    ctx->budget = WORLD_BUDGET;
    for (uint32_t n = 0u; done != written && n < WORLD_COMMANDS_A_FRAME; n++) {
        uint32_t next = done + 1u;
        uint32_t cmd = block + WLD_CMD_BASE + (next % WLD_CMD_CAP) * WLD_CMD_SIZE;
        if (mem_read32(ctx, cmd + CMD_SEQ) != next) {
            done = next;
            mem_write32(ctx, cmd + CMD_RESULT, WLD_RES_REFUSED);
            mem_write32(ctx, block + WLD_CMD_DONE, done);
            world_count_result(ctx, block, WLD_RES_REFUSED);
            continue;
        }
        mem_write32(ctx, cmd + CMD_RESULT, WLD_RES_IN_PROGRESS);
        mem_write32(ctx, block + WLD_CMD_ACTIVE, next);
        uint32_t result = world_run(ctx, block, cmd, ret);
        if (ctx->exit) {
            return;
        }
        mem_write32(ctx, block + WLD_CMD_ACTIVE, 0u);
        mem_write32(ctx, cmd + CMD_RESULT, result);
        done = next;
        mem_write32(ctx, block + WLD_CMD_DONE, done);
        world_count_result(ctx, block, result);
    }
    int32_t used = WORLD_BUDGET - ctx->budget;
    memcpy(ctx->r, saved, sizeof(saved));
    ctx->thumb = thumb;
    ctx->budget = budget > used ? budget - used : 0;
}

/* the Mass batches' updates, where their breaks draw drops */
static void world_scoped(Context *ctx, void (*original)(Context *)) {
    uint32_t block = world_block(ctx);
    if (!block) {
        CALL(original);
        return;
    }
    WorldScope was = world_enter(ctx, block, ctx->r[0], 0xFFFFFFFFu);
    CALL(original);
    world_leave(ctx, block, was);
}

RECOMP_OVERRIDE(0x00235ED4) {
    world_scoped(ctx, RECOMP_ORIGINAL(0x00235ED4));
}

RECOMP_OVERRIDE(0x002395CC) {
    world_scoped(ctx, RECOMP_ORIGINAL(0x002395CC));
}

RECOMP_OVERRIDE(0x004BA694) {
    world_scoped(ctx, RECOMP_ORIGINAL(0x004BA694));
}

RECOMP_OVERRIDE(0x004D5FAC) {
    world_scoped(ctx, RECOMP_ORIGINAL(0x004D5FAC));
}

/* grass and lawn cut, lifted or burnt (r0 batch, r1 instance, r2 how) */
RECOMP_OVERRIDE(0x00237288) {
    uint32_t block = world_block(ctx);
    if (!block) {
        CALL(RECOMP_ORIGINAL(0x00237288));
        return;
    }
    uint32_t batch = ctx->r[0], index = ctx->r[1], how = ctx->r[2];
    world_count(ctx, block, C_CUT);
    if (!world_replaying(ctx, block)) {
        uint32_t record = world_record(ctx, batch, index, ALBW_GRASS_VTABLE, ALBW_LAWN_VTABLE);
        if (record) {
            world_note_cut(ctx, block, CUT_GRASS, mem_read32(ctx, batch + ALBW_OFF_ACTOR_HANDLE), index, how, mem_read8(ctx, record), 0u);
        }
    }
    WorldScope was = world_enter(ctx, block, batch, index);
    CALL(RECOMP_ORIGINAL(0x00237288));
    world_leave(ctx, block, was);
}

/* an intact shrub touched (r0 record, r1 the attack's kind, r2 position) */
RECOMP_OVERRIDE(0x00238DD4) {
    uint32_t block = world_block(ctx);
    if (!block || world_replaying(ctx, block) || !world_heap(ctx->r[0]) || !world_heap(ctx->r[1])) {
        CALL(RECOMP_ORIGINAL(0x00238DD4));
        return;
    }
    uint32_t record = ctx->r[0];
    uint32_t attack = (uint32_t)(int32_t)(int8_t)mem_read8(ctx, ctx->r[1]);
    uint8_t before = mem_read8(ctx, record);
    world_count(ctx, block, C_SHRUB);
    CALL(RECOMP_ORIGINAL(0x00238DD4));
    uint8_t after = mem_read8(ctx, record);
    if (before == 0u && after != 0u) {
        world_note_cut(ctx, block, CUT_SHRUB, record, 0u, attack, before, after);
    }
}

/* a drop lottery (r0 the actor broken, r1 where) */
RECOMP_OVERRIDE(0x0014EC00) {
    uint32_t block = world_block(ctx);
    if (!block) {
        CALL(RECOMP_ORIGINAL(0x0014EC00));
        return;
    }
    world_count(ctx, block, C_LOTTERY);
    if (mem_read32(ctx, block + WLD_DEATH_HB) == world_hb(ctx)) {
        CALL(RECOMP_ORIGINAL(0x0014EC00));
        return;
    }
    uint32_t back = ctx->r[14] & ~1u;
    uint32_t source = ctx->r[0];
    uint32_t index = 0xFFFFFFFFu;
    uint32_t wanted = 0u;
    if (back == ALBW_POT_LOTTERY_RET) {
        wanted = ALBW_POT_VTABLE;
    } else if (back == ALBW_ROCK_LOTTERY_RET) {
        wanted = ALBW_ROCK_VTABLE;
    }
    uint32_t scoped = mem_read32(ctx, block + WLD_SCOPE_SOURCE);
    uint32_t scoped_hb = mem_read32(ctx, block + WLD_SCOPE_HB);
    if (wanted && (!world_heap(source) || mem_read32(ctx, source) != wanted)) {
        if (scoped_hb == world_hb(ctx) && world_heap(scoped) && mem_read32(ctx, scoped) == wanted) {
            source = scoped;
        }
    } else if (!world_heap(source) && scoped_hb == world_hb(ctx) && world_heap(scoped)) {
        source = scoped;
    }
    if (scoped_hb == world_hb(ctx) && scoped == source) {
        index = mem_read32(ctx, block + WLD_SCOPE_INDEX);
    }
    if (index == 0xFFFFFFFFu) {
        index = world_find_index(ctx, source, ctx->r[1]);
    }
    WorldScope was = world_enter(ctx, block, source, index);
    CALL(RECOMP_ORIGINAL(0x0014EC00));
    world_leave(ctx, block, was);
}

/* a heal (r0 the player singleton, r1 quarters of a heart): a heart's or a
   fairy's is noted with the actor that gave it (the caller's r4) */
RECOMP_OVERRIDE(0x001DD484) {
    uint32_t block = world_block(ctx);
    uint32_t back = ctx->r[14] & ~1u;
    if (!block || (back != ALBW_HEART_HEAL_RET && back != ALBW_FAIRY_HEAL_RET)) {
        CALL(RECOMP_ORIGINAL(0x001DD484));
        return;
    }
    if (mem_read32(ctx, block + LIFE_GHOST) != 0u && mem_read32(ctx, block + LIFE_LEASE) != 0u) {
        mem_write32(ctx, block + LIFE_PICKUPS_BLOCKED, mem_read32(ctx, block + LIFE_PICKUPS_BLOCKED) + 1u);
        ctx->r[0] = 0u;
        RETURN_TO(ctx->r[14]);
    }
    uint32_t amount = ctx->r[1];
    uint32_t giver = ctx->r[4];
    uint32_t handle = world_heap(giver) ? mem_read32(ctx, giver + ALBW_OFF_ACTOR_HANDLE) : 0u;
    CALL(RECOMP_ORIGINAL(0x001DD484));
    if (ctx->r[0]) {
        world_note_cut(ctx, block, CUT_HEAL, handle, back == ALBW_FAIRY_HEAL_RET ? 1u : 0u, amount, 0u, 0u);
    }
}

/* an item got (r0 the item, r1 the player), whatever gave it; nothing when
   it comes out of a chest another player opened first (albw_prog.c) */
RECOMP_OVERRIDE(0x00344810) {
    if (albw_prog_grant(ctx)) {
        ctx->r[0] = 1u;
        RETURN_TO(ctx->r[14]);
    }
    uint32_t block = world_block(ctx);
    if (block && mem_read32(ctx, block + WLD_GIVING) != world_hb(ctx) + 1u) {
        world_note_cut(ctx, block, CUT_ITEM, 0u, 0u, ctx->r[0], 0u, 0u);
    }
    CALL(RECOMP_ORIGINAL(0x00344810));
}

/* a monster part picked up once the game knows it (r0 the player manager):
   the pickup 0x1CD2E4 adds it through one of these three, its only caller,
   and never through the item-get above; item 0x3A is the count at +0xF9,
   0x3B at +0xFA, 0x3C at +0xFB, as 0x344810 gives them */
static void world_part(Context *ctx, uint32_t item) {
    uint32_t block = world_block(ctx);
    if (block && ctx->r[0] && mem_read32(ctx, block + WLD_GIVING) != world_hb(ctx) + 1u) {
        world_note_cut(ctx, block, CUT_ITEM, 0u, 0u, item, 0u, 0u);
    }
}

RECOMP_OVERRIDE(0x00255BF8) {
    CALL(RECOMP_ORIGINAL(0x00255BF8));
    world_part(ctx, 0x3Au);
}

RECOMP_OVERRIDE(0x00255C68) {
    CALL(RECOMP_ORIGINAL(0x00255C68));
    world_part(ctx, 0x3Bu);
}

RECOMP_OVERRIDE(0x00255CAC) {
    CALL(RECOMP_ORIGINAL(0x00255CAC));
    world_part(ctx, 0x3Cu);
}

/* an enemy's death: its drops stay this game's */
RECOMP_OVERRIDE(0x004F4974) {
    albw_enemy_on_die(ctx);
    uint32_t block = world_block(ctx);
    if (!block) {
        CALL(RECOMP_ORIGINAL(0x004F4974));
        return;
    }
    world_count(ctx, block, C_DEATH);
    uint32_t enm = mem_read32(ctx, COOP_ENEMY_BLOCK);
    int enm_active = enm >= 0x08000000u && enm < 0x3FFFFFF0u
        && mem_read32(ctx, enm) == ENM_MAGIC0
        && mem_read32(ctx, enm + 4u) == ENM_MAGIC1
        && mem_read32(ctx, enm + ENM_ENABLED) != 0u;
    if (enm_active && ctx->r[1] != 0u) {
        WorldScope was = world_enter(ctx, block, ctx->r[0], 0xFFFFFFFFu);
        CALL(RECOMP_ORIGINAL(0x004F4974));
        world_leave(ctx, block, was);
        return;
    }
    uint32_t was = mem_read32(ctx, block + WLD_DEATH_HB);
    mem_write32(ctx, block + WLD_DEATH_HB, world_hb(ctx));
    CALL(RECOMP_ORIGINAL(0x004F4974));
    mem_write32(ctx, block + WLD_DEATH_HB, was);
}

/* an actor asked for, built a frame later (r0 the world, r1 its descriptor) */
RECOMP_OVERRIDE(0x004C43B8) {
    uint32_t block = world_block(ctx);
    if (!block) {
        CALL(RECOMP_ORIGINAL(0x004C43B8));
        return;
    }
    uint32_t mgr = ctx->r[0], desc = ctx->r[1];
    uint32_t noted = 0u;
    world_count(ctx, block, C_SPAWN);
    if (world_spawn_gate(ctx, block, desc, &noted)) {
        RETURN_TO(ctx->r[14]);
    }
    uint32_t slot = 0u, count = 0u;
    if (noted && world_heap(mgr)) {
        count = mem_read32(ctx, mgr + 0x34u);
        uint32_t cap = mem_read32(ctx, mgr + 0x2Cu);
        uint32_t head = mem_read32(ctx, mgr + 0x30u);
        uint32_t array = mem_read32(ctx, mgr + 0x28u);
        if (count < cap && cap <= 4096u && head < cap && world_heap(array)) {
            uint32_t at = count + head;
            if (at >= cap) {
                at -= cap;
            }
            slot = array + at * DESC_SIZE;
        }
    }
    uint32_t type = noted ? world_desc_type(ctx, desc) : 0u;
    CALL(RECOMP_ORIGINAL(0x004C43B8));
    if (slot && mem_read32(ctx, mgr + 0x34u) == count + 1u) {
        world_bind(ctx, block, noted, slot, type);
    }
}

/* an actor built at once (r0 the world, r1 its descriptor) */
RECOMP_OVERRIDE(0x004C4ACC) {
    uint32_t block = world_block(ctx);
    if (!block) {
        CALL(RECOMP_ORIGINAL(0x004C4ACC));
        return;
    }
    uint32_t desc = ctx->r[1];
    uint32_t noted = 0u;
    world_count(ctx, block, C_SPAWN);
    if (world_spawn_gate(ctx, block, desc, &noted)) {
        ctx->r[0] = 0u;
        RETURN_TO(ctx->r[14]);
    }
    if (noted) {
        world_bind(ctx, block, noted, desc, world_desc_type(ctx, desc));
    }
    CALL(RECOMP_ORIGINAL(0x004C4ACC));
}

/* builds an actor from a descriptor, queued or not; a bound one is noted */
RECOMP_OVERRIDE(0x004C485C) {
    uint32_t block = world_block(ctx);
    if (!block) {
        CALL(RECOMP_ORIGINAL(0x004C485C));
        return;
    }
    uint32_t desc = ctx->r[1];
    uint32_t bound = 0u;
    uint32_t newest = 0u;
    uint32_t hb = world_hb(ctx);
    for (uint32_t i = 0u; i < WLD_BINDINGS_CAP; i++) {
        uint32_t entry = block + WLD_BINDINGS + i * WLD_BINDING_SIZE;
        if (mem_read32(ctx, entry + BIND_TAG) && mem_read32(ctx, entry + BIND_STATE) == 1u && mem_read32(ctx, entry + BIND_SLOT) == desc) {
            uint32_t age = hb - mem_read32(ctx, entry + BIND_HB);
            if (!bound || age < newest) {
                bound = entry;
                newest = age;
            }
        }
    }
    if (!bound) {
        CALL(RECOMP_ORIGINAL(0x004C485C));
        return;
    }
    uint32_t type = world_desc_type(ctx, desc);
    world_count(ctx, block, C_CONSTRUCT);
    CALL(RECOMP_ORIGINAL(0x004C485C));
    uint32_t actor = ctx->r[0];
    if (world_heap(actor) && type == mem_read32(ctx, bound + BIND_TYPE)) {
        mem_write32(ctx, bound + BIND_ACTOR, actor);
        mem_write32(ctx, bound + BIND_HANDLE, mem_read32(ctx, actor + ALBW_OFF_ACTOR_HANDLE));
        mem_write32(ctx, bound + BIND_STATE, 2u);
        world_count(ctx, block, C_BOUND);
    } else {
        mem_write32(ctx, bound + BIND_STATE, 3u);
    }
}

RECOMP_OVERRIDE(0x0055E854) {
    uint32_t actor = ctx->r[0];
    uint32_t block = world_block(ctx);
    if (block && world_heap(actor) && mem_read32(ctx, block + WLD_PEER_LEASE) > 0u) {
        uint32_t pcnt = mem_read32(ctx, block + WLD_PEER_COUNT);
        if (pcnt > WLD_PEER_CAP) {
            pcnt = WLD_PEER_CAP;
        }
        if (pcnt > 0u) {
            float sx = world_f32(ctx, actor + ALBW_OFF_ACTOR_POS_X);
            float sy = world_f32(ctx, actor + ALBW_OFF_ACTOR_POS_Y);
            float sz = world_f32(ctx, actor + ALBW_OFF_ACTOR_POS_Z);
            float radius = world_f32(ctx, actor + 0x40Cu);
            float max_dy = world_f32(ctx, actor + 0x414u);
            uint8_t state = mem_read8(ctx, actor + 0x42Cu);
            float min_dy = state == 2u ? -0.1f : -0.0001f;
            float r = state == 2u ? (radius + 0.08f) : radius;
            if (r > 0.0f && r < 16.0f && max_dy > 0.0f && max_dy < 16.0f) {
                float r2 = r * r;
                for (uint32_t i = 0u; i < pcnt; i++) {
                    uint32_t entry = block + WLD_PEER_BASE + i * WLD_PEER_STRIDE;
                    if (mem_read32(ctx, entry) == 0u) {
                        continue;
                    }
                    float px = world_f32(ctx, entry + 4u);
                    float py = world_f32(ctx, entry + 8u);
                    float pz = world_f32(ctx, entry + 12u);
                    float dy = py - sy;
                    float dx = px - sx;
                    float dz = pz - sz;
                    if (dy >= min_dy && dy < max_dy && (dx * dx + dz * dz) < r2) {
                        ctx->r[0] = 1u;
                        RETURN_TO(ctx->r[14]);
                    }
                }
            }
        }
    }
    CALL(RECOMP_ORIGINAL(0x0055E854));
}

static void world_apply_push_block(Context *ctx, uint32_t actor, uint32_t expected_vtable) {
    uint32_t block = world_block(ctx);
    if (!block || !world_heap(actor) || mem_read32(ctx, block + WLD_BLOCK_LEASE) == 0u) {
        return;
    }
    if (mem_read32(ctx, actor) != expected_vtable) {
        return;
    }
    uint32_t handle = mem_read32(ctx, actor + ALBW_OFF_ACTOR_HANDLE);
    if (!handle) {
        return;
    }
    uint32_t count = mem_read32(ctx, block + WLD_BLOCK_COUNT);
    if (count > WLD_BLOCK_CAP) {
        count = WLD_BLOCK_CAP;
    }
    for (uint32_t i = 0u; i < count; i++) {
        uint32_t entry = block + WLD_BLOCK_BASE + i * WLD_BLOCK_STRIDE;
        if (mem_read32(ctx, entry + WBLK_ACTIVE) == 0u || mem_read32(ctx, entry + WBLK_LEASE) == 0u) {
            continue;
        }
        if (mem_read32(ctx, entry + WBLK_HANDLE) != handle || mem_read32(ctx, entry + WBLK_VTABLE) != expected_vtable) {
            continue;
        }
        float tx = world_f32(ctx, entry + WBLK_POS + 0u);
        float ty = world_f32(ctx, entry + WBLK_POS + 4u);
        float tz = world_f32(ctx, entry + WBLK_POS + 8u);
        if (!(tx == tx && ty == ty && tz == tz)) {
            return;
        }
        float cx = world_f32(ctx, actor + ALBW_OFF_ACTOR_POS_X);
        float cy = world_f32(ctx, actor + ALBW_OFF_ACTOR_POS_Y);
        float cz = world_f32(ctx, actor + ALBW_OFF_ACTOR_POS_Z);
        float dx = tx - cx, dy = ty - cy, dz = tz - cz;
        float d2 = dx * dx + dy * dy + dz * dz;
        uint32_t snap = mem_read32(ctx, entry + WBLK_SNAP);
        float nx, ny, nz;
        if (snap || d2 > 2.25f || d2 < 0.0001f) {
            nx = tx;
            ny = ty;
            nz = tz;
            if (snap) {
                mem_write32(ctx, entry + WBLK_SNAP, 0u);
            }
        } else {
            nx = cx + dx * 0.45f;
            ny = cy + dy * 0.45f;
            nz = cz + dz * 0.45f;
        }
        world_set_f32(ctx, actor + ALBW_OFF_ACTOR_POS_X, nx);
        world_set_f32(ctx, actor + ALBW_OFF_ACTOR_POS_Y, ny);
        world_set_f32(ctx, actor + ALBW_OFF_ACTOR_POS_Z, nz);
        world_set_f32(ctx, actor + 0x478u, nx);
        world_set_f32(ctx, actor + 0x47Cu, ny);
        world_set_f32(ctx, actor + 0x480u, nz);
        world_set_f32(ctx, actor + 0x484u, nx);
        world_set_f32(ctx, actor + 0x488u, ny);
        world_set_f32(ctx, actor + 0x48Cu, nz);
        world_set_f32(ctx, actor + 0x3DCu, 0.0f);
        world_set_f32(ctx, actor + 0x3E0u, 0.0f);
        world_set_f32(ctx, actor + 0x3E4u, 0.0f);
        if (snap || d2 > 2.25f) {
            world_set_f32(ctx, actor + 0x368u, nx);
            world_set_f32(ctx, actor + 0x36Cu, ny);
            world_set_f32(ctx, actor + 0x370u, nz);
        }
        mem_write32(ctx, actor + ALBW_OFF_ACTOR_YAW, mem_read32(ctx, entry + WBLK_YAW));
        return;
    }
}

RECOMP_OVERRIDE(0x00335774) {
    world_apply_push_block(ctx, ctx->r[0], ALBW_VTABLE_PUSH_STATUE);
    CALL(RECOMP_ORIGINAL(0x00335774));
}

RECOMP_OVERRIDE(0x0035CD3C) {
    world_apply_push_block(ctx, ctx->r[0], ALBW_VTABLE_WATER_STATUE);
    CALL(RECOMP_ORIGINAL(0x0035CD3C));
}
