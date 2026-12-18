#include "overrides.h"
#include "albw_eur.h"

#include <math.h>
#include <stdint.h>
#include <string.h>

#define ENM_BUDGET (1 << 24)
#define ENM_PROFILE_COUNT 5u
#define ENM_UNCULL_DIST_SQ 900.0f
#define ENM_LOCAL_HYST_SQ 0.81f

enum {
    EC_POSES,
    EC_ANIMS,
    EC_HITS_CAP,
    EC_HITS_NATIVE,
    EC_HITS_FALLBACK,
    EC_KILLS_SILENT,
    EC_NEAREST,
    EC_UNCULLS,
    EC_DIE_SUPPRESSED,
    EC_FAILED,
};

#define PEER_VALID 0x00u
#define PEER_POS   0x04u

#define SB_SEQ      0x00u
#define SB_COUNT    0x04u
#define SB_COURSE   0x08u
#define SB_STAGE    0x0Cu
#define SB_WRITE_HB 0x10u
#define SB_DURATION 0x14u

#define SE_ACTOR      0x00u
#define SE_HANDLE     0x04u
#define SE_VTABLE     0x08u
#define SE_KIND       0x0Cu
#define SE_PLACEMENT  0x10u
#define SE_MODE       0x14u
#define SE_FLAGS      0x18u
#define SE_ANIM       0x1Cu
#define SE_INIT_POS   0x20u
#define SE_START_POS  0x2Cu
#define SE_TARGET_POS 0x38u
#define SE_START_YAW  0x44u
#define SE_TARGET_YAW 0x48u
#define SE_TARGET_HP  0x4Cu
#define SE_MAX_HP     0x50u

#define ECAP_SEQ       0x00u
#define ECAP_ACTOR     0x04u
#define ECAP_HANDLE    0x08u
#define ECAP_VTABLE    0x0Cu
#define ECAP_KIND      0x10u
#define ECAP_PLACEMENT 0x14u
#define ECAP_HP_BEFORE 0x18u
#define ECAP_HP_AFTER  0x1Cu
#define ECAP_MAX_HP    0x20u
#define ECAP_PROFILE   0x24u
#define ECAP_HB        0x28u
#define ECAP_FLAGS     0x2Cu
#define ECAP_HIT_DIR   0x30u

#define ECMD_SEQ       0x00u
#define ECMD_STATE     0x04u
#define ECMD_OP        0x08u
#define ECMD_LEASE     0x0Cu
#define ECMD_ACTOR     0x10u
#define ECMD_HANDLE    0x14u
#define ECMD_VTABLE    0x18u
#define ECMD_KIND      0x1Cu
#define ECMD_PLACEMENT 0x20u
#define ECMD_TARGET_HP 0x24u
#define ECMD_MAX_HP    0x28u
#define ECMD_PROFILE   0x2Cu
#define ECMD_FLAGS     0x30u
#define ECMD_RESULT    0x34u
#define ECMD_HP_AFTER  0x38u
#define ECMD_INIT_POS  0x40u
#define ECMD_HIT_DIR   0x4Cu

typedef struct {
    uint32_t desc[6];
    uint32_t category;
    uint32_t kind;
    uint32_t flags;
} EnmAttackProfile;

static const EnmAttackProfile enm_profiles[ENM_PROFILE_COUNT] = {
    { { 0x00000509u, 0u, 0u, 0u, 0xFFFF0008u, 0x3F800000u }, 0u,    0u,       0x04000000u },
    { { 0x00000509u, 0u, 0u, 0u, 0xFFFF0010u, 0x3F800000u }, 0u,    0u,       0x24000000u },
    { { 0x0000060Cu, 0u, 0u, 0u, 0xFFFF0004u, 0x3F800000u }, 0u,    0x20000u, 0u },
    { { 0x01070F0Cu, 0u, 0u, 0u, 0xFFFF000Cu, 0x3F800000u }, 0xE0u, 0x8000u,  0u },
    { { 0x0000000Cu, 0u, 0u, 0u, 0xFFFF0004u, 0x3F800000u }, 0u,    0u,       0u },
};

static inline int enm_heap(uint32_t ptr) {
    return ptr >= ALBW_HEAP_MIN && ptr < ALBW_HEAP_MAX && !(ptr & 3u);
}

static inline int enm_static(uint32_t ptr) {
    return ptr >= 0x00100000u && ptr < 0x007B0000u && !(ptr & 3u);
}

static inline float enm_f32(Context *ctx, uint32_t addr) {
    uint32_t raw = mem_read32(ctx, addr);
    float v;
    memcpy(&v, &raw, 4);
    return v;
}

static inline void enm_set_f32(Context *ctx, uint32_t addr, float v) {
    uint32_t raw;
    memcpy(&raw, &v, 4);
    mem_write32(ctx, addr, raw);
}

static inline int enm_finite_vec(const float v[3], float bound) {
    for (int i = 0; i < 3; i++) {
        if (!isfinite(v[i]) || fabsf(v[i]) > bound) {
            return 0;
        }
    }
    return 1;
}

static inline uint32_t enm_hb(Context *ctx) {
    return mem_read32(ctx, ALBW_SCRATCH_HEARTBEAT);
}

static inline void enm_count(Context *ctx, uint32_t block, uint32_t which) {
    uint32_t at = block + ENM_COUNTERS + which * 4u;
    mem_write32(ctx, at, mem_read32(ctx, at) + 1u);
}

static uint32_t enm_block(Context *ctx) {
    if (mem_read32(ctx, COOP_BASE) != COOP_MAGIC) {
        return 0u;
    }
    uint32_t block = mem_read32(ctx, COOP_ENEMY_BLOCK);
    if (!enm_heap(block) || (block & 0xFFFu)
        || mem_read32(ctx, block) != ENM_MAGIC0
        || mem_read32(ctx, block + 4u) != ENM_MAGIC1
        || mem_read32(ctx, block + ENM_VERSION) != ENM_VERSION_VAL
        || mem_read32(ctx, block + ENM_ENABLED) != 1u) {
        return 0u;
    }
    return block;
}

static int enm_room_match(Context *ctx, uint32_t block) {
    uint32_t game = mem_read32(ctx, ALBW_PTR_GAME_MGR);
    if (!enm_heap(game)) {
        return 0;
    }
    return mem_read8(ctx, game + ALBW_OFF_GAME_COURSE) == mem_read32(ctx, block + ENM_COURSE)
        && mem_read32(ctx, game + ALBW_OFF_GAME_STAGE) == mem_read32(ctx, block + ENM_STAGE);
}

static int enm_room_ok(Context *ctx, uint32_t block) {
    uint32_t game = mem_read32(ctx, ALBW_PTR_GAME_MGR);
    if (!enm_heap(game) || mem_read8(ctx, game + ALBW_OFF_GAME_SCENE_REQUEST) != 0xFFu) {
        return 0;
    }
    return enm_room_match(ctx, block);
}

static void enm_suppress_add(Context *ctx, uint32_t block, uint32_t handle) {
    if (!handle) {
        return;
    }
    for (uint32_t i = 0u; i < ENM_SUPPRESS_CAP; i++) {
        if (mem_read32(ctx, block + ENM_SUPPRESS_RING + i * 4u) == handle) {
            return;
        }
    }
    uint32_t head = mem_read32(ctx, block + ENM_SUPPRESS_HEAD);
    mem_write32(ctx, block + ENM_SUPPRESS_RING + (head % ENM_SUPPRESS_CAP) * 4u, handle);
    mem_write32(ctx, block + ENM_SUPPRESS_HEAD, head + 1u);
}

static int enm_suppress_has(Context *ctx, uint32_t block, uint32_t handle) {
    if (!handle) {
        return 0;
    }
    for (uint32_t i = 0u; i < ENM_SUPPRESS_CAP; i++) {
        if (mem_read32(ctx, block + ENM_SUPPRESS_RING + i * 4u) == handle) {
            return 1;
        }
    }
    return 0;
}

static int enm_is_enemy(Context *ctx, uint32_t actor) {
    if (!enm_heap(actor) || mem_read8(ctx, actor + ALBW_OFF_ACTOR_HIDING) != 0u) {
        return 0;
    }
    uint32_t handle = mem_read32(ctx, actor + ALBW_OFF_ACTOR_HANDLE);
    if (!handle) {
        return 0;
    }
    uint32_t vtable = mem_read32(ctx, actor);
    if (vtable < 0x006B0000u || vtable >= 0x00705000u || (vtable & 3u)
        || vtable == ENM_VTABLE_EXCL_0 || vtable == ENM_VTABLE_EXCL_1) {
        return 0;
    }
    if (mem_read32(ctx, vtable + 0x04u) != 0u || mem_read32(ctx, vtable + 0x10u) != 0u) {
        return 0;
    }
    uint32_t sig4c = mem_read32(ctx, vtable + 0x4Cu);
    uint32_t sig6c = mem_read32(ctx, vtable + 0x6Cu);
    if (sig4c != ENM_VTABLE_SIG_4C && sig6c != ENM_VTABLE_SIG_6C) {
        return 0;
    }
    uint32_t mgr = mem_read32(ctx, ALBW_PTR_WORLD_MGR);
    if (!enm_heap(mgr)) {
        return 0;
    }
    uint32_t table = mem_read32(ctx, mgr + ALBW_OFF_ACTOR_TABLE);
    uint32_t end = mem_read32(ctx, mgr + ALBW_OFF_ACTOR_TABLE + 8u);
    uint32_t slot = table + (handle >> 22) * 4u;
    if (!enm_heap(table) || !enm_heap(end) || slot < table || slot >= end) {
        return 0;
    }
    return mem_read32(ctx, slot) == actor;
}

static uint32_t enm_actor_kind(Context *ctx, uint32_t actor) {
    uint32_t profile = mem_read32(ctx, actor + ALBW_OFF_ACTOR_PROFILE);
    if (!enm_heap(profile) && !enm_static(profile)) {
        return 0xFFFFFFFFu;
    }
    return mem_read32(ctx, profile + 8u);
}

static int enm_match_identity(Context *ctx, uint32_t actor, uint32_t handle, uint32_t vtable, uint32_t kind, int32_t placement, uint32_t init_addr) {
    if (mem_read32(ctx, actor) != vtable
        || mem_read32(ctx, actor + ALBW_OFF_ACTOR_HANDLE) != handle
        || enm_actor_kind(ctx, actor) != kind
        || (int32_t)(int16_t)mem_read16(ctx, actor + 0x58u) != placement) {
        return 0;
    }
    for (uint32_t i = 0u; i < 3u; i++) {
        if (mem_read32(ctx, actor + 0x08u + i * 4u) != mem_read32(ctx, init_addr + i * 4u)) {
            return 0;
        }
    }
    return 1;
}

static uint32_t enm_find_sync(Context *ctx, uint32_t block, uint32_t actor, uint32_t *hdr_out) {
    if (!enm_room_match(ctx, block) || !enm_is_enemy(ctx, actor)) {
        return 0u;
    }
    uint32_t buf_off = mem_read32(ctx, block + ENM_ACTIVE_SYNC_BUF);
    if (buf_off != ENM_SYNC_A && buf_off != ENM_SYNC_B) {
        return 0u;
    }
    uint32_t hdr = block + buf_off;
    uint32_t seq = mem_read32(ctx, hdr + SB_SEQ);
    uint32_t count = mem_read32(ctx, hdr + SB_COUNT);
    if (!seq || (seq & 1u) || count > ENM_SYNC_CAP
        || mem_read32(ctx, hdr + SB_COURSE) != mem_read32(ctx, block + ENM_COURSE)
        || mem_read32(ctx, hdr + SB_STAGE) != mem_read32(ctx, block + ENM_STAGE)) {
        return 0u;
    }
    uint32_t handle = mem_read32(ctx, actor + ALBW_OFF_ACTOR_HANDLE);
    uint32_t vtable = mem_read32(ctx, actor);
    uint32_t kind = enm_actor_kind(ctx, actor);
    int32_t placement = (int16_t)mem_read16(ctx, actor + 0x58u);
    for (uint32_t i = 0u; i < count; i++) {
        uint32_t entry = hdr + ENM_SYNC_HDR + i * ENM_SYNC_SIZE;
        if (mem_read32(ctx, entry + SE_ACTOR) != actor || mem_read32(ctx, entry + SE_HANDLE) != handle) {
            continue;
        }
        if (mem_read32(ctx, entry + SE_VTABLE) == vtable
            && mem_read32(ctx, entry + SE_KIND) == kind
            && (int32_t)mem_read32(ctx, entry + SE_PLACEMENT) == placement
            && enm_match_identity(ctx, actor, handle, vtable, kind, placement, entry + SE_INIT_POS)) {
            if (hdr_out) {
                *hdr_out = hdr;
            }
            return entry;
        }
    }
    return 0u;
}

static void enm_call_guest(Context *ctx, uint32_t routine, uint32_t a0, uint32_t a1, uint32_t a2, uint32_t a3, uint32_t ret, uint32_t *out) {
    uint32_t saved[16];
    uint8_t thumb = ctx->thumb;
    int32_t budget = ctx->budget;
    memcpy(saved, ctx->r, sizeof(saved));
    ctx->r[0] = a0;
    ctx->r[1] = a1;
    ctx->r[2] = a2;
    ctx->r[3] = a3;
    ctx->r[14] = ret;
    ctx->r[15] = routine;
    ctx->thumb = 0;
    ctx->budget = ENM_BUDGET;
    CALL(recomp_call);
    if (ctx->exit) {
        return;
    }
    if (out) {
        *out = ctx->r[0];
    }
    int32_t used = ENM_BUDGET - ctx->budget;
    memcpy(ctx->r, saved, sizeof(saved));
    ctx->thumb = thumb;
    ctx->budget = budget > used ? budget - used : 0;
}

static uint32_t enm_local_player(Context *ctx, uint32_t *handle_out) {
    uint32_t singleton = mem_read32(ctx, ALBW_PTR_PLAYER_SINGLETON);
    uint32_t player = enm_heap(singleton) ? mem_read32(ctx, singleton + ALBW_OFF_PLAYER_FROM_SINGLETON) : 0u;
    if (!enm_heap(player)) {
        return 0u;
    }
    uint32_t handle = mem_read32(ctx, player + ALBW_OFF_ACTOR_HANDLE);
    if (!handle) {
        return 0u;
    }
    uint32_t mgr = mem_read32(ctx, ALBW_PTR_WORLD_MGR);
    if (!enm_heap(mgr)) {
        return 0u;
    }
    uint32_t table = mem_read32(ctx, mgr + ALBW_OFF_ACTOR_TABLE);
    uint32_t end = mem_read32(ctx, mgr + ALBW_OFF_ACTOR_TABLE + 8u);
    uint32_t slot = table + (handle >> 22) * 4u;
    if (!enm_heap(table) || !enm_heap(end) || slot < table || slot >= end || mem_read32(ctx, slot) != player) {
        return 0u;
    }
    *handle_out = handle;
    return player;
}

static uint32_t enm_choose_profile(Context *ctx, uint32_t actor, uint32_t requested) {
    uint32_t sens = mem_read32(ctx, actor + 0x4B0u);
    int sens_ok = enm_heap(sens) || (sens >= 0x005E0000u && sens < 0x007AFB00u && !(sens & 3u));
    if (!sens_ok) {
        return requested < ENM_PROFILE_COUNT ? requested : 0u;
    }
    if (requested < ENM_PROFILE_COUNT) {
        int32_t react = (int8_t)(enm_profiles[requested].desc[0] >> 8);
        if (react >= 0 && react < 18 && (mem_read16(ctx, sens + 0x0Eu + (uint32_t)react * 2u) & 0xFFu) != 0u) {
            return requested;
        }
    }
    for (uint32_t i = 0u; i < ENM_PROFILE_COUNT; i++) {
        int32_t react = (int8_t)(enm_profiles[i].desc[0] >> 8);
        if (react >= 0 && react < 18 && (mem_read16(ctx, sens + 0x0Eu + (uint32_t)react * 2u) & 0xFFu) != 0u) {
            return i;
        }
    }
    return requested < ENM_PROFILE_COUNT ? requested : 0u;
}

static uint32_t enm_match_record_profile(Context *ctx, uint32_t actor) {
    uint32_t rec = mem_read32(ctx, actor + 0x43Cu);
    if (enm_heap(rec) && mem_read32(ctx, rec) != 0u) {
        uint32_t desc0 = mem_read32(ctx, rec + 0x20u);
        uint32_t flags = mem_read32(ctx, rec + 0x38u);
        for (uint32_t i = 0u; i < ENM_PROFILE_COUNT; i++) {
            if (desc0 == enm_profiles[i].desc[0] && flags == enm_profiles[i].flags) {
                return i;
            }
        }
    }
    return enm_choose_profile(ctx, actor, 0u);
}

static void enm_write_pose_to_actor(Context *ctx, uint32_t actor, const float pos[3], uint32_t yaw, int set_prev) {
    for (uint32_t i = 0u; i < 3u; i++) {
        enm_set_f32(ctx, actor + ALBW_OFF_ACTOR_POS + i * 4u, pos[i]);
        if (set_prev) {
            enm_set_f32(ctx, actor + 0x368u + i * 4u, pos[i]);
        }
    }
    mem_write32(ctx, actor + ALBW_OFF_ACTOR_YAW, yaw);
    mem_write32(ctx, actor + 0x4FCu, 0u);
    mem_write32(ctx, actor + 0x504u, 0u);
}

/* The two field soldiers use +410 for the body and +418 for materials.
   Select just the visual layer. The actor-level setter also changes AI flags. */
static void enm_soldier_pose(Context *ctx, uint32_t block, uint32_t actor, uint32_t pose, uint32_t ret) {
    uint32_t kind = enm_actor_kind(ctx, actor);
    uint32_t clip = (pose >> 8) & 0x7Fu;
    float frame = (float)(pose & 0xFFu);
    if ((kind != 526u && kind != 527u) || clip >= 15u || (int16_t)mem_read16(ctx, actor + 0x508u) <= 0) {
        return;
    }
    uint32_t anim = mem_read32(ctx, actor + 0x410u);
    if (!enm_heap(anim) || mem_read32(ctx, anim) != 0u || mem_read32(ctx, anim + 4u) != 15u
        || mem_read32(ctx, anim + 0x0Cu) != 1u) {
        return;
    }
    uint32_t table = mem_read32(ctx, anim + 8u);
    uint32_t active = mem_read32(ctx, anim + 0x14u);
    if (!enm_heap(table) || !enm_heap(active)) {
        return;
    }
    uint32_t res = mem_read32(ctx, table + clip * 4u);
    uint32_t raw = enm_heap(res) ? mem_read32(ctx, res) : 0u;
    if (!enm_heap(raw) || !(frame <= enm_f32(ctx, raw + 8u))) {
        return;
    }
    if (mem_read32(ctx, active) != clip) {
        uint32_t sel = block + ENM_ANIM_SEL;
        for (uint32_t i = 0u; i < 0x5Cu; i += 4u) {
            mem_write32(ctx, sel + i, 0u);
        }
        mem_write32(ctx, sel, 1u);
        mem_write32(ctx, sel + 4u, 3u);
        mem_write32(ctx, sel + 8u, sel + 0x0Cu);
        mem_write32(ctx, sel + 0x0Cu, clip);
        enm_set_f32(ctx, sel + 0x10u, frame);
        enm_set_f32(ctx, sel + 0x14u, 1.0f);
        enm_set_f32(ctx, sel + 0x18u, -1.0f);
        enm_set_f32(ctx, sel + 0x1Cu, 1.0f);
        mem_write32(ctx, sel + 0x20u, 0xFFFFFFFFu);
        enm_call_guest(ctx, WALL_FN_ANIM_SELECT, anim, sel, 0u, 0u, ret, NULL);
        if (ctx->exit) {
            return;
        }
        active = mem_read32(ctx, anim + 0x14u);
        if (!enm_heap(active) || mem_read32(ctx, active) != clip) {
            return;
        }
    }
    /* Leave playback speed intact for the next local tick or ownership handoff. */
    enm_set_f32(ctx, active + 8u, frame);
    enm_set_f32(ctx, active + 0x0Cu, frame);
    mem_write8(ctx, active + 0x26u, 1u);
    enm_count(ctx, block, EC_ANIMS);
}

static void enm_sync_anim(Context *ctx, uint32_t block, uint32_t actor, uint32_t target_anim, uint32_t ret) {
    if ((target_anim & 0xF000u) == 0x8000u) {
        enm_soldier_pose(ctx, block, actor, target_anim, ret);
        return;
    }
    if (target_anim >= 512u) {
        return;
    }
    uint32_t anim = mem_read32(ctx, actor + 0x418u);
    if (!enm_heap(anim)) {
        return;
    }
    uint32_t res_count = mem_read32(ctx, anim + 0x04u);
    uint32_t res_table = mem_read32(ctx, anim + 0x08u);
    uint32_t active = mem_read32(ctx, anim + 0x14u);
    if (!res_count || res_count > 512u || target_anim >= res_count || !enm_heap(res_table) || !enm_heap(active)) {
        return;
    }
    uint32_t res = mem_read32(ctx, res_table + target_anim * 4u);
    if (!enm_heap(res)) {
        return;
    }
    if (mem_read32(ctx, anim + 0x0Cu) != 0u && mem_read32(ctx, active) == target_anim) {
        return;
    }
    enm_call_guest(ctx, ENM_FN_SET_ANIM, actor, target_anim, 0u, 0u, ret, NULL);
    if (!ctx->exit) {
        enm_count(ctx, block, EC_ANIMS);
    }
}

void albw_enemy_frame(Context *ctx, uint32_t ret) {
    uint32_t block = enm_block(ctx);
    if (!block) {
        return;
    }
    uint32_t hb = enm_hb(ctx);
    mem_write32(ctx, block + ENM_HOOK_HB, hb);
    if (mem_read32(ctx, block + ENM_CURRENT_HB) != hb) {
        mem_write32(ctx, block + ENM_CURRENT_ACTOR, 0u);
    }
    if (mem_read32(ctx, block + ENM_REPLAY_HB) && mem_read32(ctx, block + ENM_REPLAY_HB) != hb + 1u) {
        mem_write32(ctx, block + ENM_REPLAY_ACTOR, 0u);
        mem_write32(ctx, block + ENM_REPLAY_CMD, 0u);
        mem_write32(ctx, block + ENM_REPLAY_HB, 0u);
    }
    if (!enm_room_match(ctx, block)) {
        return;
    }
    int scene_ready = enm_room_ok(ctx, block);

    uint32_t buf_off = mem_read32(ctx, block + ENM_ACTIVE_SYNC_BUF);
    if (buf_off == ENM_SYNC_A || buf_off == ENM_SYNC_B) {
        uint32_t hdr = block + buf_off;
        uint32_t seq = mem_read32(ctx, hdr + SB_SEQ);
        uint32_t count = mem_read32(ctx, hdr + SB_COUNT);
        if (seq && !(seq & 1u) && count <= ENM_SYNC_CAP
            && mem_read32(ctx, hdr + SB_COURSE) == mem_read32(ctx, block + ENM_COURSE)
            && mem_read32(ctx, hdr + SB_STAGE) == mem_read32(ctx, block + ENM_STAGE)) {
            for (uint32_t i = 0u; i < count; i++) {
                uint32_t e = hdr + ENM_SYNC_HDR + i * ENM_SYNC_SIZE;
                uint32_t mode = mem_read32(ctx, e + SE_MODE);
                uint32_t flags = mem_read32(ctx, e + SE_FLAGS);
                uint32_t handle = mem_read32(ctx, e + SE_HANDLE);
                if (mode == ENM_MODE_KILL_SILENT || mode == ENM_MODE_DYING_FOLLOW || (flags & ENM_FLAG_SUPPRESS_DROP)) {
                    enm_suppress_add(ctx, block, handle);
                }
                if (mode != ENM_MODE_FOLLOW && mode != ENM_MODE_DYING_FOLLOW) {
                    continue;
                }
                uint32_t actor = mem_read32(ctx, e + SE_ACTOR);
                if (!enm_is_enemy(ctx, actor)) {
                    continue;
                }
                if (!enm_match_identity(ctx, actor, handle, mem_read32(ctx, e + SE_VTABLE),
                    mem_read32(ctx, e + SE_KIND), (int32_t)mem_read32(ctx, e + SE_PLACEMENT), e + SE_INIT_POS)) {
                    continue;
                }
                int culled = mem_read8(ctx, actor + 0x3CDu) != 0u;
                int snap = (flags & ENM_FLAG_SNAP) != 0u;
                if (!culled && !snap && scene_ready) {
                    continue;
                }
                float target[3] = {
                    enm_f32(ctx, e + SE_TARGET_POS),
                    enm_f32(ctx, e + SE_TARGET_POS + 4u),
                    enm_f32(ctx, e + SE_TARGET_POS + 8u),
                };
                if (!enm_finite_vec(target, 1e6f)) {
                    continue;
                }
                enm_write_pose_to_actor(ctx, actor, target, mem_read32(ctx, e + SE_TARGET_YAW), 1);
                for (uint32_t k = 0u; k < 3u; k++) {
                    mem_write32(ctx, actor + 0x3DCu + k * 4u, 0u);
                }
                enm_count(ctx, block, EC_POSES);
            }
        }
    }
    if (!scene_ready) {
        return;
    }

    for (uint32_t i = 0u; i < ENM_CMD_CAP; i++) {
        uint32_t cmd = block + ENM_CMD_BASE + i * ENM_CMD_SIZE;
        if (mem_read32(ctx, cmd + ECMD_STATE) != ENM_CMD_ARMED) {
            continue;
        }
        uint32_t actor = mem_read32(ctx, cmd + ECMD_ACTOR);
        uint32_t handle = mem_read32(ctx, cmd + ECMD_HANDLE);
        uint32_t op = mem_read32(ctx, cmd + ECMD_OP);
        if (op == ENM_OP_KILL_SILENT || (int32_t)mem_read32(ctx, cmd + ECMD_TARGET_HP) <= 0) {
            enm_suppress_add(ctx, block, handle);
        }
        if (!enm_is_enemy(ctx, actor)
            || !enm_match_identity(ctx, actor, handle, mem_read32(ctx, cmd + ECMD_VTABLE),
                mem_read32(ctx, cmd + ECMD_KIND), (int32_t)mem_read32(ctx, cmd + ECMD_PLACEMENT), cmd + ECMD_INIT_POS)) {
            mem_write32(ctx, cmd + ECMD_RESULT, 6u);
            mem_write32(ctx, cmd + ECMD_STATE, ENM_CMD_REJECTED);
            enm_count(ctx, block, EC_FAILED);
            continue;
        }
        int culled = mem_read8(ctx, actor + 0x3CDu) != 0u;
        if (culled && op == ENM_OP_KILL_SILENT) {
            mem_write32(ctx, cmd + ECMD_STATE, ENM_CMD_CLAIMED);
            enm_call_guest(ctx, ENM_FN_DIE, actor, 0u, 0u, 0u, ret, NULL);
            if (ctx->exit) {
                return;
            }
            mem_write32(ctx, cmd + ECMD_HP_AFTER, 0u);
            mem_write32(ctx, cmd + ECMD_RESULT, 3u);
            mem_write32(ctx, cmd + ECMD_STATE, ENM_CMD_DONE);
            enm_count(ctx, block, EC_KILLS_SILENT);
            continue;
        }
        if (culled && (op == ENM_OP_REPLAY_HIT || op == ENM_OP_SET_HP)) {
            int32_t target_hp = (int32_t)mem_read32(ctx, cmd + ECMD_TARGET_HP);
            int32_t max_hp = (int16_t)mem_read16(ctx, actor + 0x50Au);
            int32_t cur_hp = (int16_t)mem_read16(ctx, actor + 0x508u);
            if (target_hp == 0 && !(mem_read32(ctx, cmd + ECMD_FLAGS) & ENM_FLAG_BOSS)) {
                mem_write32(ctx, cmd + ECMD_STATE, ENM_CMD_CLAIMED);
                mem_write16(ctx, actor + 0x508u, 0u);
                enm_call_guest(ctx, ENM_FN_DIE, actor, 0u, 0u, 0u, ret, NULL);
                if (ctx->exit) {
                    return;
                }
                mem_write32(ctx, cmd + ECMD_HP_AFTER, 0u);
                mem_write32(ctx, cmd + ECMD_RESULT, 3u);
                mem_write32(ctx, cmd + ECMD_STATE, ENM_CMD_DONE);
                enm_count(ctx, block, EC_KILLS_SILENT);
                continue;
            }
            if (target_hp >= 0 && target_hp <= max_hp) {
                mem_write32(ctx, cmd + ECMD_STATE, ENM_CMD_CLAIMED);
                if (cur_hp > target_hp) {
                    mem_write16(ctx, actor + 0x508u, (uint16_t)(int16_t)target_hp);
                    mem_write32(ctx, cmd + ECMD_RESULT, 2u);
                    enm_count(ctx, block, EC_HITS_FALLBACK);
                } else {
                    mem_write32(ctx, cmd + ECMD_RESULT, 4u);
                }
                mem_write32(ctx, cmd + ECMD_HP_AFTER, (uint32_t)(int32_t)(int16_t)mem_read16(ctx, actor + 0x508u));
                mem_write32(ctx, cmd + ECMD_STATE, ENM_CMD_DONE);
                continue;
            }
        }
        uint32_t lease = mem_read32(ctx, cmd + ECMD_LEASE);
        if (!lease) {
            mem_write32(ctx, cmd + ECMD_RESULT, 5u);
            mem_write32(ctx, cmd + ECMD_STATE, ENM_CMD_REJECTED);
            enm_count(ctx, block, EC_FAILED);
        } else {
            mem_write32(ctx, cmd + ECMD_LEASE, lease - 1u);
        }
    }
}

void albw_enemy_on_die(Context *ctx) {
    if (!ctx->r[1]) {
        return;
    }
    uint32_t block = enm_block(ctx);
    if (!block) {
        return;
    }
    uint32_t actor = ctx->r[0];
    uint32_t handle = enm_heap(actor) ? mem_read32(ctx, actor + ALBW_OFF_ACTOR_HANDLE) : 0u;
    if (mem_read32(ctx, block + ENM_REPLAY_ACTOR) == actor || enm_suppress_has(ctx, block, handle)) {
        ctx->r[1] = 0u;
        enm_count(ctx, block, EC_DIE_SUPPRESSED);
        return;
    }
    uint32_t entry = enm_find_sync(ctx, block, actor, NULL);
    if (!entry) {
        return;
    }
    uint32_t mode = mem_read32(ctx, entry + SE_MODE);
    uint32_t flags = mem_read32(ctx, entry + SE_FLAGS);
    if (mode == ENM_MODE_KILL_SILENT || mode == ENM_MODE_DYING_FOLLOW || (flags & ENM_FLAG_SUPPRESS_DROP)) {
        ctx->r[1] = 0u;
        enm_count(ctx, block, EC_DIE_SUPPRESSED);
    }
}

RECOMP_OVERRIDE(0x0014F794) {
    uint32_t actor = ctx->r[0];
    uint32_t lr = ctx->r[14];
    uint32_t block = enm_block(ctx);
    uint32_t entry = 0u;
    if (block && enm_is_enemy(ctx, actor)) {
        mem_write32(ctx, block + ENM_CURRENT_ACTOR, actor);
        mem_write32(ctx, block + ENM_CURRENT_HB, enm_hb(ctx));
        entry = enm_find_sync(ctx, block, actor, NULL);
    }
    CALL(RECOMP_ORIGINAL(0x0014F794));
    if (ctx->r[0] || !entry || !block) {
        return;
    }
    uint32_t mode = mem_read32(ctx, entry + SE_MODE);
    if (mode != ENM_MODE_FOLLOW && mode != ENM_MODE_DYING_FOLLOW) {
        return;
    }
    uint32_t flags = mem_read32(ctx, entry + SE_FLAGS);
    if (!(flags & ENM_FLAG_REMOTE_ACTIVE)) {
        return;
    }
    if (enm_f32(ctx, actor + 0x3ACu) < 0.0f) {
        return;
    }
    uint32_t cam_mgr = mem_read32(ctx, ENM_PTR_CAM_MGR);
    if (!enm_heap(cam_mgr)) {
        return;
    }
    uint32_t cam = mem_read32(ctx, cam_mgr + 0x18u);
    if (!enm_heap(cam)) {
        return;
    }
    enm_call_guest(ctx, ENM_FN_CAM_DIST, cam, actor + ALBW_OFF_ACTOR_POS, 0u, 0u, lr, NULL);
    if (ctx->exit) {
        return;
    }
    float dist_sq = vfp_s(ctx, 0);
    float radius_sq = enm_f32(ctx, actor + 0x3ACu);
    float allow_sq = radius_sq > ENM_UNCULL_DIST_SQ ? radius_sq : ENM_UNCULL_DIST_SQ;
    if (dist_sq <= allow_sq) {
        uint32_t course_mgr = mem_read32(ctx, ENM_PTR_COURSE_MGR);
        if (enm_heap(course_mgr)) {
            int32_t subroom = (int16_t)mem_read16(ctx, actor + 0x54u);
            uint32_t sub_ok = 0u;
            enm_call_guest(ctx, ENM_FN_SUBROOM_ACTIVE, course_mgr, (uint32_t)subroom, 0u, 0u, lr, &sub_ok);
            if (ctx->exit || !sub_ok) {
                return;
            }
        }
        enm_count(ctx, block, EC_UNCULLS);
        ctx->r[0] = 1u;
    }
}

RECOMP_OVERRIDE(0x0014E138) {
    uint32_t block = enm_block(ctx);
    if (block && mem_read32(ctx, block + ENM_CURRENT_ACTOR) == ctx->r[0]) {
        mem_write32(ctx, block + ENM_CURRENT_ACTOR, 0u);
    }
    CALL(RECOMP_ORIGINAL(0x0014E138));
}

RECOMP_OVERRIDE(0x004F7080) {
    uint32_t actor = ctx->r[0];
    uint32_t lr = ctx->r[14];
    uint32_t block = enm_block(ctx);
    if (!block || !enm_room_ok(ctx, block) || !enm_is_enemy(ctx, actor)) {
        CALL(RECOMP_ORIGINAL(0x004F7080));
        return;
    }
    uint32_t hb = enm_hb(ctx);
    mem_write32(ctx, block + ENM_CURRENT_ACTOR, actor);
    mem_write32(ctx, block + ENM_CURRENT_HB, hb);

    uint32_t handle = mem_read32(ctx, actor + ALBW_OFF_ACTOR_HANDLE);
    uint32_t vtable = mem_read32(ctx, actor);
    uint32_t kind = enm_actor_kind(ctx, actor);
    int32_t placement = (int16_t)mem_read16(ctx, actor + 0x58u);
    int16_t hp_before = (int16_t)mem_read16(ctx, actor + 0x508u);
    int16_t max_hp = (int16_t)mem_read16(ctx, actor + 0x50Au);

    uint32_t cmd = 0u;
    uint32_t cmd_op = 0u;
    for (uint32_t i = 0u; i < ENM_CMD_CAP; i++) {
        uint32_t c = block + ENM_CMD_BASE + i * ENM_CMD_SIZE;
        if (mem_read32(ctx, c + ECMD_STATE) != ENM_CMD_ARMED) {
            continue;
        }
        if (mem_read32(ctx, c + ECMD_ACTOR) == actor
            && mem_read32(ctx, c + ECMD_HANDLE) == handle
            && mem_read32(ctx, c + ECMD_VTABLE) == vtable
            && mem_read32(ctx, c + ECMD_KIND) == kind
            && (int32_t)mem_read32(ctx, c + ECMD_PLACEMENT) == placement
            && enm_match_identity(ctx, actor, handle, vtable, kind, placement, c + ECMD_INIT_POS)) {
            cmd = c;
            cmd_op = mem_read32(ctx, c + ECMD_OP);
            break;
        }
    }

    if (cmd && cmd_op == ENM_OP_KILL_SILENT) {
        enm_suppress_add(ctx, block, handle);
        mem_write32(ctx, cmd + ECMD_STATE, ENM_CMD_CLAIMED);
        enm_call_guest(ctx, ENM_FN_DIE, actor, 0u, 0u, 0u, lr, NULL);
        if (ctx->exit) {
            return;
        }
        mem_write32(ctx, cmd + ECMD_HP_AFTER, 0u);
        mem_write32(ctx, cmd + ECMD_RESULT, 3u);
        mem_write32(ctx, cmd + ECMD_STATE, ENM_CMD_DONE);
        enm_count(ctx, block, EC_KILLS_SILENT);
        ctx->r[0] = 0u;
        RETURN_TO(lr);
    }

    if (cmd && (cmd_op == ENM_OP_REPLAY_HIT || cmd_op == ENM_OP_SET_HP)) {
        if ((int32_t)mem_read32(ctx, cmd + ECMD_TARGET_HP) <= 0) {
            enm_suppress_add(ctx, block, handle);
        }
        mem_write32(ctx, block + ENM_REPLAY_ACTOR, actor);
        mem_write32(ctx, block + ENM_REPLAY_HB, hb + 1u);
        mem_write32(ctx, block + ENM_REPLAY_CMD, cmd);
        mem_write32(ctx, block + ENM_REPLAY_INJECTED, 0u);
    }

    CALL(RECOMP_ORIGINAL(0x004F7080));

    block = enm_block(ctx);
    if (!block) {
        return;
    }
    int16_t hp_after = (int16_t)mem_read16(ctx, actor + 0x508u);
    int replayed = 0;

    if (cmd && mem_read32(ctx, block + ENM_REPLAY_CMD) == cmd) {
        uint32_t injected = mem_read32(ctx, block + ENM_REPLAY_INJECTED);
        uint32_t cmd_state = mem_read32(ctx, cmd + ECMD_STATE);
        mem_write32(ctx, block + ENM_REPLAY_ACTOR, 0u);
        mem_write32(ctx, block + ENM_REPLAY_CMD, 0u);
        mem_write32(ctx, block + ENM_REPLAY_HB, 0u);
        mem_write32(ctx, block + ENM_REPLAY_INJECTED, 0u);

        int32_t target_hp = (int32_t)mem_read32(ctx, cmd + ECMD_TARGET_HP);
        if (cmd_op == ENM_OP_REPLAY_HIT && cmd_state == ENM_CMD_ARMED && !injected && hp_after < hp_before) {
            /* A simultaneous local hit beat injection this frame: capture it and let the next frame replay. */
            replayed = 0;
        } else if (target_hp >= 0 && target_hp <= (int32_t)max_hp) {
            replayed = 1;
            mem_write32(ctx, cmd + ECMD_STATE, ENM_CMD_CLAIMED);
            if (injected) {
                if ((target_hp > 0 && hp_after != target_hp) || (target_hp == 0 && hp_after > 0)) {
                    mem_write16(ctx, actor + 0x508u, (uint16_t)(int16_t)target_hp);
                }
                mem_write32(ctx, cmd + ECMD_RESULT, 1u);
                enm_count(ctx, block, EC_HITS_NATIVE);
            } else if (hp_after > target_hp) {
                mem_write16(ctx, actor + 0x508u, (uint16_t)(int16_t)target_hp);
                mem_write32(ctx, cmd + ECMD_RESULT, 2u);
                enm_count(ctx, block, EC_HITS_FALLBACK);
            } else {
                mem_write32(ctx, cmd + ECMD_RESULT, 4u);
            }
            mem_write32(ctx, cmd + ECMD_HP_AFTER, (uint32_t)(int32_t)(int16_t)mem_read16(ctx, actor + 0x508u));
            mem_write32(ctx, cmd + ECMD_STATE, ENM_CMD_DONE);
        }
    }

    if (!replayed && hp_after < hp_before && hp_before > 0 && max_hp > 0) {
        uint32_t seq = mem_read32(ctx, block + ENM_CAP_HEAD) + 1u;
        if (!seq) {
            seq = 1u;
        }
        uint32_t slot = block + ENM_CAP_BASE + (seq % ENM_CAP_CAP) * ENM_CAP_SIZE;
        uint32_t rec = mem_read32(ctx, actor + 0x43Cu);
        float dir[3] = { 0.0f, 0.0f, -1.0f };
        if (enm_heap(rec) && mem_read32(ctx, rec) != 0u) {
            float cand[3] = { enm_f32(ctx, rec + 0x08u), enm_f32(ctx, rec + 0x0Cu), enm_f32(ctx, rec + 0x10u) };
            if (enm_finite_vec(cand, 16.0f)) {
                memcpy(dir, cand, sizeof(dir));
            }
        }
        uint32_t prof = enm_match_record_profile(ctx, actor);
        uint32_t flags = enm_f32(ctx, actor + 0x3ACu) < 0.0f ? ENM_FLAG_BOSS : 0u;
        mem_write32(ctx, slot + ECAP_SEQ, 0u);
        mem_write32(ctx, slot + ECAP_ACTOR, actor);
        mem_write32(ctx, slot + ECAP_HANDLE, handle);
        mem_write32(ctx, slot + ECAP_VTABLE, vtable);
        mem_write32(ctx, slot + ECAP_KIND, kind);
        mem_write32(ctx, slot + ECAP_PLACEMENT, (uint32_t)placement);
        mem_write32(ctx, slot + ECAP_HP_BEFORE, (uint32_t)(int32_t)hp_before);
        mem_write32(ctx, slot + ECAP_HP_AFTER, (uint32_t)(int32_t)(hp_after > 0 ? hp_after : 0));
        mem_write32(ctx, slot + ECAP_MAX_HP, (uint32_t)(int32_t)max_hp);
        mem_write32(ctx, slot + ECAP_PROFILE, prof);
        mem_write32(ctx, slot + ECAP_HB, hb);
        mem_write32(ctx, slot + ECAP_FLAGS, flags);
        for (uint32_t i = 0u; i < 3u; i++) {
            enm_set_f32(ctx, slot + ECAP_HIT_DIR + i * 4u, dir[i]);
        }
        mem_write32(ctx, slot + ECAP_SEQ, seq);
        mem_write32(ctx, block + ENM_CAP_HEAD, seq);
        enm_count(ctx, block, EC_HITS_CAP);
    }
}

RECOMP_OVERRIDE(0x0014E2A0) {
    uint32_t actor = ctx->r[0];
    uint32_t hitbox = ctx->r[1];
    uint32_t lr = ctx->r[14];
    uint32_t ret = lr & ~1u;
    if (ret == 0x0037CF38u || ret == 0x0037D0B0u) {
        if (mem_read32(ctx, COOP_BASE) == COOP_MAGIC) {
            uint32_t wblock = mem_read32(ctx, COOP_WORLD_BLOCK);
            if (enm_heap(wblock) && !(wblock & 0xFFFu)
                && mem_read32(ctx, wblock) == 0x53455246u
                && mem_read32(ctx, wblock + 4u) == 0x444C5743u
                && mem_read32(ctx, wblock + LIFE_GHOST) != 0u
                && mem_read32(ctx, wblock + LIFE_LEASE) != 0u) {
                mem_write32(ctx, wblock + LIFE_PICKUPS_BLOCKED, mem_read32(ctx, wblock + LIFE_PICKUPS_BLOCKED) + 1u);
                ctx->r[0] = 0u;
                RETURN_TO(ctx->r[14]);
            }
        }
    }
    CALL(RECOMP_ORIGINAL(0x0014E2A0));

    if (ret != 0x004F7244u && ret != 0x004F727Cu && ret != 0x004F72B0u && ret != 0x004F72FCu) {
        return;
    }
    uint32_t block = enm_block(ctx);
    if (!block) {
        return;
    }
    uint32_t hb = enm_hb(ctx);
    if (mem_read32(ctx, block + ENM_REPLAY_ACTOR) != actor
        || mem_read32(ctx, block + ENM_REPLAY_HB) != hb + 1u
        || mem_read32(ctx, block + ENM_REPLAY_INJECTED) != 0u) {
        return;
    }
    uint32_t body_box = mem_read32(ctx, actor + 0x430u);
    uint32_t shield_box = mem_read32(ctx, actor + 0x434u);
    if (hitbox != body_box && (body_box != 0u || hitbox != shield_box)) {
        return;
    }
    uint32_t cmd = mem_read32(ctx, block + ENM_REPLAY_CMD);
    if (cmd < block + ENM_CMD_BASE || cmd >= block + ENM_CMD_BASE + ENM_CMD_CAP * ENM_CMD_SIZE) {
        return;
    }
    if (mem_read32(ctx, cmd + ECMD_STATE) != ENM_CMD_ARMED || mem_read32(ctx, cmd + ECMD_OP) != ENM_OP_REPLAY_HIT) {
        return;
    }
    uint32_t rec = mem_read32(ctx, actor + 0x43Cu);
    if (!enm_heap(rec) || mem_read32(ctx, rec) != 0u) {
        return;
    }
    uint32_t player_handle = 0u;
    if (!enm_local_player(ctx, &player_handle)) {
        return;
    }

    uint32_t prof_idx = enm_choose_profile(ctx, actor, mem_read32(ctx, cmd + ECMD_PROFILE));
    const EnmAttackProfile *prof = &enm_profiles[prof_idx];

    uint32_t desc_va = block + ENM_HIT_DESC;
    for (uint32_t w = 0u; w < 6u; w++) {
        mem_write32(ctx, desc_va + w * 4u, prof->desc[w]);
    }
    float dir[3] = {
        enm_f32(ctx, cmd + ECMD_HIT_DIR),
        enm_f32(ctx, cmd + ECMD_HIT_DIR + 4u),
        enm_f32(ctx, cmd + ECMD_HIT_DIR + 8u),
    };
    if (!enm_finite_vec(dir, 16.0f)) {
        dir[0] = 0.0f;
        dir[1] = 0.0f;
        dir[2] = -1.0f;
    }
    float pos[3] = {
        enm_f32(ctx, actor + ALBW_OFF_ACTOR_POS),
        enm_f32(ctx, actor + ALBW_OFF_ACTOR_POS + 4u),
        enm_f32(ctx, actor + ALBW_OFF_ACTOR_POS + 8u),
    };
    if (!enm_finite_vec(pos, 1e6f)) {
        return;
    }

    uint32_t hit_va = block + ENM_HIT_SCRATCH;
    for (uint32_t o = 0u; o < 0x48u; o += 4u) {
        mem_write32(ctx, hit_va + o, 0u);
    }
    mem_write32(ctx, hit_va + 0x00u, ENM_VTABLE_HITINFO);
    for (uint32_t i = 0u; i < 3u; i++) {
        enm_set_f32(ctx, hit_va + 0x04u + i * 4u, dir[i]);
        enm_set_f32(ctx, hit_va + 0x10u + i * 4u, pos[i]);
        enm_set_f32(ctx, hit_va + 0x3Cu + i * 4u, pos[i] - dir[i]);
    }
    mem_write32(ctx, hit_va + 0x20u, prof->category);
    mem_write32(ctx, hit_va + 0x24u, prof->kind);
    mem_write32(ctx, hit_va + 0x28u, player_handle);
    mem_write32(ctx, hit_va + 0x2Cu, desc_va);
    mem_write32(ctx, hit_va + 0x30u, prof->flags);

    mem_write32(ctx, cmd + ECMD_STATE, ENM_CMD_CLAIMED);
    uint32_t ok = 0u;
    enm_call_guest(ctx, ENM_FN_PREPARE_HIT, actor, hit_va, 0u, 0u, lr, &ok);
    if (ctx->exit) {
        return;
    }
    if (ok == 1u && mem_read32(ctx, actor + 0x7B4u) != 0u && mem_read32(ctx, rec) == 0u) {
        enm_call_guest(ctx, ENM_FN_COMMIT_HIT, actor, hit_va, 0u, 0u, lr, NULL);
        if (ctx->exit) {
            return;
        }
        mem_write32(ctx, block + ENM_REPLAY_INJECTED, 1u);
    }
}

RECOMP_OVERRIDE(0x004F48C8) {
    uint32_t actor = ctx->r[0];
    uint32_t lr = ctx->r[14];
    float old_pos[3] = { 0.0f, 0.0f, 0.0f };
    int have_old = enm_heap(actor);
    if (have_old) {
        old_pos[0] = enm_f32(ctx, actor + ALBW_OFF_ACTOR_POS);
        old_pos[1] = enm_f32(ctx, actor + ALBW_OFF_ACTOR_POS + 4u);
        old_pos[2] = enm_f32(ctx, actor + ALBW_OFF_ACTOR_POS + 8u);
    }
    uint32_t block = enm_block(ctx);
    if (block && enm_is_enemy(ctx, actor)) {
        mem_write32(ctx, block + ENM_CURRENT_ACTOR, actor);
        mem_write32(ctx, block + ENM_CURRENT_HB, enm_hb(ctx));
    }
    CALL(RECOMP_ORIGINAL(0x004F48C8));

    block = enm_block(ctx);
    if (!block) {
        return;
    }
    uint32_t hdr = 0u;
    uint32_t entry = enm_find_sync(ctx, block, actor, &hdr);
    if (!entry) {
        return;
    }
    uint32_t mode = mem_read32(ctx, entry + SE_MODE);
    if (mode != ENM_MODE_FOLLOW && mode != ENM_MODE_DYING_FOLLOW) {
        return;
    }
    int16_t hp = (int16_t)mem_read16(ctx, actor + 0x508u);
    if ((mode == ENM_MODE_FOLLOW && hp <= 0) || (mode == ENM_MODE_DYING_FOLLOW && hp > 0)) {
        return;
    }

    float start[3], target[3];
    for (uint32_t i = 0u; i < 3u; i++) {
        start[i] = enm_f32(ctx, entry + SE_START_POS + i * 4u);
        target[i] = enm_f32(ctx, entry + SE_TARGET_POS + i * 4u);
    }
    if (!enm_finite_vec(start, 1e6f) || !enm_finite_vec(target, 1e6f)) {
        return;
    }
    uint32_t flags = mem_read32(ctx, entry + SE_FLAGS);
    uint32_t write_hb = mem_read32(ctx, hdr + SB_WRITE_HB);
    uint32_t duration = mem_read32(ctx, hdr + SB_DURATION);
    if (!duration || duration > 16u) {
        duration = 1u;
    }
    float t = 1.0f;
    if (!(flags & ENM_FLAG_SNAP)) {
        uint32_t elapsed = (enm_hb(ctx) - write_hb) + 1u;
        t = (float)elapsed / (float)duration;
        if (t < 0.0f) {
            t = 0.0f;
        } else if (t > 1.0f) {
            t = 1.0f;
        }
    }

    float pos[3];
    for (int i = 0; i < 3; i++) {
        pos[i] = start[i] + (target[i] - start[i]) * t;
    }
    uint32_t syaw = mem_read32(ctx, entry + SE_START_YAW);
    uint32_t tyaw = mem_read32(ctx, entry + SE_TARGET_YAW);
    int32_t dyaw = (int32_t)(tyaw - syaw);
    uint32_t yaw = syaw + (uint32_t)(int32_t)((float)dyaw * t);

    int snap = (flags & ENM_FLAG_SNAP) != 0u;
    enm_write_pose_to_actor(ctx, actor, pos, yaw, snap);
    if (snap || !have_old || !enm_finite_vec(old_pos, 1e6f)) {
        for (uint32_t i = 0u; i < 3u; i++) {
            mem_write32(ctx, actor + 0x3DCu + i * 4u, 0u);
        }
    } else {
        for (uint32_t i = 0u; i < 3u; i++) {
            enm_set_f32(ctx, actor + 0x3DCu + i * 4u, pos[i] - old_pos[i]);
        }
    }
    enm_count(ctx, block, EC_POSES);

    if (flags & ENM_FLAG_HAS_ANIM) {
        enm_sync_anim(ctx, block, actor, mem_read32(ctx, entry + SE_ANIM), lr);
    }
}

static int enm_pick_nearest_peer(Context *ctx, uint32_t block, uint32_t actor, float out_pos[3], float *best_dist_sq_out) {
    uint32_t peer_count = mem_read32(ctx, block + ENM_PEER_COUNT);
    if (!peer_count || peer_count > ENM_PEERS_CAP) {
        return 0;
    }
    if (!enm_room_ok(ctx, block) || !enm_is_enemy(ctx, actor)) {
        return 0;
    }
    float ax = enm_f32(ctx, actor + ALBW_OFF_ACTOR_POS);
    float ay = enm_f32(ctx, actor + ALBW_OFF_ACTOR_POS + 4u);
    float az = enm_f32(ctx, actor + ALBW_OFF_ACTOR_POS + 8u);
    if (!isfinite(ax) || !isfinite(ay) || !isfinite(az)) {
        return 0;
    }

    float best = 1e30f;
    if (mem_read32(ctx, block + ENM_LOCAL_ALIVE) == 1u && mem_read32(ctx, block + ENM_LOCAL_POS_VALID) == 1u) {
        float lx = enm_f32(ctx, block + ENM_LOCAL_POS);
        float ly = enm_f32(ctx, block + ENM_LOCAL_POS + 4u);
        float lz = enm_f32(ctx, block + ENM_LOCAL_POS + 8u);
        if (isfinite(lx) && isfinite(ly) && isfinite(lz)) {
            float dx = lx - ax, dy = ly - ay, dz = lz - az;
            best = (dx * dx + dy * dy + dz * dz) * ENM_LOCAL_HYST_SQ;
        }
    }

    int found = 0;
    for (uint32_t i = 0u; i < peer_count; i++) {
        uint32_t p = block + ENM_PEERS_BASE + i * ENM_PEER_SIZE;
        if (mem_read32(ctx, p + PEER_VALID) != 1u) {
            continue;
        }
        float px = enm_f32(ctx, p + PEER_POS);
        float py = enm_f32(ctx, p + PEER_POS + 4u);
        float pz = enm_f32(ctx, p + PEER_POS + 8u);
        if (!isfinite(px) || !isfinite(py) || !isfinite(pz)) {
            continue;
        }
        float dx = px - ax, dy = py - ay, dz = pz - az;
        float d2 = dx * dx + dy * dy + dz * dz;
        if (d2 < best) {
            best = d2;
            out_pos[0] = px;
            out_pos[1] = py;
            out_pos[2] = pz;
            found = 1;
        }
    }
    if (!found) {
        return 0;
    }
    if (best_dist_sq_out) {
        *best_dist_sq_out = best;
    }
    enm_count(ctx, block, EC_NEAREST);
    return 1;
}

static uint32_t enm_asking_actor(Context *ctx, uint32_t block) {
    if (mem_read32(ctx, block + ENM_CURRENT_HB) == enm_hb(ctx)) {
        uint32_t cur = mem_read32(ctx, block + ENM_CURRENT_ACTOR);
        if (cur) {
            return cur;
        }
    }
    return 0u;
}

static int enm_return_nearest_pos(Context *ctx) {
    uint32_t block = enm_block(ctx);
    if (!block || !mem_read32(ctx, block + ENM_PEER_COUNT)) {
        return 0;
    }
    float pos[3];
    if (!enm_pick_nearest_peer(ctx, block, enm_asking_actor(ctx, block), pos, NULL)) {
        return 0;
    }
    for (uint32_t i = 0u; i < 3u; i++) {
        enm_set_f32(ctx, block + ENM_NEAREST_POS + i * 4u, pos[i]);
    }
    ctx->r[0] = block + ENM_NEAREST_POS;
    return 1;
}

RECOMP_OVERRIDE(0x00520F98) {
    if (enm_return_nearest_pos(ctx)) {
        RETURN_TO(ctx->r[14]);
    }
    CALL(RECOMP_ORIGINAL(0x00520F98));
}

RECOMP_OVERRIDE(0x00521018) {
    if (enm_return_nearest_pos(ctx)) {
        RETURN_TO(ctx->r[14]);
    }
    CALL(RECOMP_ORIGINAL(0x00521018));
}

RECOMP_OVERRIDE(0x00521270) {
    uint32_t block = enm_block(ctx);
    if (block && mem_read32(ctx, block + ENM_PEER_COUNT)) {
        uint32_t actor = ctx->r[0];
        float pos[3];
        if (enm_pick_nearest_peer(ctx, block, actor, pos, NULL)) {
            float dx = pos[0] - enm_f32(ctx, actor + ALBW_OFF_ACTOR_POS);
            float dz = pos[2] - enm_f32(ctx, actor + ALBW_OFF_ACTOR_POS + 8u);
            vfp_set_s(ctx, 0, dx * dx + dz * dz);
            RETURN_TO(ctx->r[14]);
        }
    }
    CALL(RECOMP_ORIGINAL(0x00521270));
}

RECOMP_OVERRIDE(0x0052115C) {
    uint32_t block = enm_block(ctx);
    if (block && mem_read32(ctx, block + ENM_PEER_COUNT)) {
        uint32_t actor = ctx->r[0];
        float pos[3];
        if (enm_pick_nearest_peer(ctx, block, actor, pos, NULL)) {
            uint32_t lr = ctx->r[14];
            for (uint32_t i = 0u; i < 3u; i++) {
                enm_set_f32(ctx, block + ENM_NEAREST_POS + i * 4u, pos[i]);
            }
            ctx->r[2] = mem_read32(ctx, actor + ALBW_OFF_ACTOR_YAW);
            ctx->r[0] = actor + ALBW_OFF_ACTOR_POS;
            ctx->r[1] = block + ENM_NEAREST_POS;
            ctx->r[15] = ENM_FN_ANGLE_TO;
            ctx->thumb = 0;
            CALL(recomp_call);
            if (ctx->exit) {
                return;
            }
            RETURN_TO(lr);
        }
    }
    CALL(RECOMP_ORIGINAL(0x0052115C));
}

RECOMP_OVERRIDE(0x005210D8) {
    uint32_t block = enm_block(ctx);
    if (block && mem_read32(ctx, block + ENM_PEER_COUNT)) {
        uint32_t actor = ctx->r[0];
        float pos[3];
        if (enm_pick_nearest_peer(ctx, block, actor, pos, NULL)) {
            float y_off = vfp_s(ctx, 0);
            float dy = pos[1] - (enm_f32(ctx, actor + 0x3D4u) + y_off);
            float ymin = enm_f32(ctx, actor + 0x3B0u);
            float ymax = enm_f32(ctx, actor + 0x3B4u);
            ctx->r[0] = (ymin < dy && dy < ymax) ? 1u : 0u;
            RETURN_TO(ctx->r[14]);
        }
    }
    CALL(RECOMP_ORIGINAL(0x005210D8));
}

RECOMP_OVERRIDE(0x00521194) {
    uint32_t block = enm_block(ctx);
    if (block && mem_read32(ctx, block + ENM_PEER_COUNT)) {
        uint32_t actor = ctx->r[0];
        float pos[3];
        if (enm_pick_nearest_peer(ctx, block, actor, pos, NULL)) {
            float radius = vfp_s(ctx, 0);
            float y_off = vfp_s(ctx, 1);
            float dy = pos[1] - (enm_f32(ctx, actor + 0x3D4u) + y_off);
            float ymin = enm_f32(ctx, actor + 0x3B0u);
            float ymax = enm_f32(ctx, actor + 0x3B4u);
            float dx = pos[0] - enm_f32(ctx, actor + ALBW_OFF_ACTOR_POS);
            float dz = pos[2] - enm_f32(ctx, actor + ALBW_OFF_ACTOR_POS + 8u);
            ctx->r[0] = (ymin < dy && dy < ymax && (dx * dx + dz * dz) < (radius * radius)) ? 1u : 0u;
            RETURN_TO(ctx->r[14]);
        }
    }
    CALL(RECOMP_ORIGINAL(0x00521194));
}
