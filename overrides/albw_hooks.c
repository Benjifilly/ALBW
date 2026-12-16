#include "overrides.h"
#include "albw_eur.h"

#include <stdint.h>
#include <string.h>

/* enough instructions for the scene change to run in one go, the host
   taking over midway being what a run out budget does */
#define ALBW_WARP_BUDGET (1 << 24)

static inline int albw_is_heap_ptr(uint32_t ptr) {
    return ptr >= ALBW_HEAP_MIN && ptr < ALBW_HEAP_MAX;
}

/*
 * A warp asked by ALBW: once Link stands or walks with no event or scene
 * change under way, calls the game's scene change on the game thread, as
 * door code does, and publishes its result. Done before Player_calc runs,
 * as the host may take over during it, which skips what comes after.
 *
 * Should the host take over during the scene change too, an svc that has to
 * wait say, it returns to Player_calc's caller as if Player_calc had: the
 * request is marked taken first, and ALBW waits for Link to land.
 */
static void albw_serve_warp(Context *ctx, uint32_t player) {
    uint32_t wanted = mem_read32(ctx, ALBW_SCRATCH_WARP_REQUEST);
    if (wanted == mem_read32(ctx, ALBW_SCRATCH_WARP_DONE)) {
        return;
    }
    uint32_t events = mem_read32(ctx, ALBW_PTR_EVENT_MGR);
    if (albw_is_heap_ptr(events) && mem_read32(ctx, events + ALBW_OFF_EVENT_RUNNING) != 0u) {
        return;
    }
    uint32_t action = mem_read32(ctx, player + ALBW_OFF_PLAYER_ACTION);
    if (!albw_is_heap_ptr(action) || mem_read16(ctx, action + ALBW_OFF_ACTION_STATE) > 1u) {
        return;
    }
    uint32_t game = mem_read32(ctx, ALBW_PTR_GAME_MGR);
    if (!albw_is_heap_ptr(game)) {
        return;
    }
    if (mem_read8(ctx, game + ALBW_OFF_GAME_SCENE_REQUEST) != 0xFFu) {
        return;
    }
    mem_write32(ctx, ALBW_SCRATCH_WARP_RESULT, 1u);
    mem_write32(ctx, ALBW_SCRATCH_WARP_DONE, wanted);

    uint32_t saved[16];
    uint8_t thumb = ctx->thumb;
    int32_t budget = ctx->budget;
    memcpy(saved, ctx->r, sizeof(saved));
    ctx->r[0] = game;
    ctx->r[1] = ALBW_SCRATCH_WARP_SCENE;
    ctx->r[2] = ALBW_SCENE_TRANSITION;
    ctx->r[3] = 0u;
    ctx->r[14] = saved[14];
    ctx->r[15] = ALBW_FN_SCENE_CHANGE;
    ctx->thumb = 0;
    ctx->budget = ALBW_WARP_BUDGET;
    CALL(recomp_call);
    uint32_t result = ctx->r[0];
    int32_t used = ALBW_WARP_BUDGET - ctx->budget;
    memcpy(ctx->r, saved, sizeof(saved));
    ctx->thumb = thumb;
    ctx->budget = budget > used ? budget - used : 0;
    mem_write32(ctx, ALBW_SCRATCH_WARP_RESULT, result);
}

/*
 * Player_calc (0x001DE420): records a heartbeat, the Player and the hook's
 * version for ALBW, serves a warp asked for, then runs the game's own calc.
 * Auto-heal and move speed run on ALBW's side after each frame.
 */
RECOMP_OVERRIDE(0x001DE420) {
    uint32_t player = ctx->r[0];
    uint32_t ret = ctx->r[14];
    mem_write32(ctx, ALBW_SCRATCH_HEARTBEAT, mem_read32(ctx, ALBW_SCRATCH_HEARTBEAT) + 1u);
    mem_write32(ctx, ALBW_SCRATCH_PLAYER_PTR, player);
    mem_write32(ctx, ALBW_SCRATCH_HOOK_VERSION, ALBW_HOOK_VERSION);

    if (albw_is_heap_ptr(player)) {
        albw_world_frame(ctx);
        if (ctx->exit) {
            return;
        }
        albw_prog_frame(ctx);
        if (ctx->exit) {
            return;
        }
        albw_enemy_frame(ctx, ret);
        if (ctx->exit) {
            return;
        }
        albw_serve_warp(ctx, player);
        if (ctx->exit) {
            return;
        }
        albw_life_frame(ctx, player, ret);
        if (ctx->exit) {
            return;
        }
    }

    CALL(RECOMP_ORIGINAL(0x001DE420));
    if (albw_is_heap_ptr(player)) {
        albw_life_after(ctx, player);
        /* the calc just evaluated his painting's materials (0x342C00 ->
           0x2D3170): its colour goes back on after that */
        albw_wall_local_colour(ctx);
    }
}
