#include "overrides.h"
#include "albw_eur.h"

#include <stdint.h>
#include <string.h>

#define ITM_BUDGET (1 << 24)
#define ITM_MAX_TRIES 2u
#define ITM_SAFESTRING_SCRATCH 0x0180u
#define ALBW_PTR_RENDERER 0x0070B960u

enum {
    IC_BUILT,
    IC_DRAWN,
    IC_HIDDEN,
    IC_DESTROYED,
    IC_EXP_CAP,
    IC_HEAP_RESETS,
    IC_FAILED,
    IC_RENDERER_FULL,
};

static inline int itm_heap(uint32_t ptr) {
    return ptr >= ALBW_HEAP_MIN && ptr < ALBW_HEAP_MAX;
}

static inline uint32_t itm_block(Context *ctx) {
    if (mem_read32(ctx, COOP_BASE) != COOP_MAGIC) {
        return 0u;
    }
    uint32_t block = mem_read32(ctx, COOP_ITEM_BLOCK);
    if (!itm_heap(block) || mem_read32(ctx, block) != ITM_MAGIC0 || mem_read32(ctx, block + 4u) != ITM_MAGIC1) {
        return 0u;
    }
    return block;
}

static inline void itm_count(Context *ctx, uint32_t block, uint32_t idx) {
    uint32_t addr = block + ITM_COUNTERS + idx * 4u;
    mem_write32(ctx, addr, mem_read32(ctx, addr) + 1u);
}

static int itm_routines_ready(Context *ctx) {
    static int known = 0;
    if (known == 0) {
        static const uint32_t routines[] = {
            ALBW_FN_SET_HEAP, ALBW_FN_EXP_HEAP_ALLOC, ALBW_FN_EXP_HEAP_FREE,
            ALBW_FN_EXP_HEAP_FREE_ALL, ALBW_FN_EXP_HEAP_CREATE, ALBW_FN_HEAP_LARGEST,
            ALBW_FN_G3D_NEW, ALBW_FN_G3D_CALC, ALBW_FN_G3D_LIST, ALBW_FN_G3D_MESH,
            ALBW_FN_G3D_DTOR, ALBW_FN_ANIM_EVAL,
            WALL_FN_ANIM_NEW, WALL_FN_ANIM_ADD, WALL_FN_ANIM_BIND, WALL_FN_ANIM_SELECT,
        };
        known = 1;
        for (size_t i = 0; i < sizeof(routines) / sizeof(routines[0]); i++) {
            if (!ctx->host->lookup(ctx, routines[i])) {
                known = -1;
                break;
            }
        }
    }
    return known == 1;
}

static void itm_invoke(Context *ctx, uint32_t routine, uint32_t ret) {
    ctx->r[14] = ret;
    ctx->r[15] = routine;
    ctx->thumb = 0;
    CALL(recomp_call);
}

#define I_GUEST(routine)                  \
    do {                                  \
        itm_invoke(ctx, (routine), ret);  \
        if (ctx->exit) return;            \
    } while (0)

#define I_GUEST_OR(routine, value)        \
    do {                                  \
        itm_invoke(ctx, (routine), ret);  \
        if (ctx->exit) return (value);    \
    } while (0)

static void itm_scrub_range(Context *ctx, uint32_t block) {
    uint32_t renderer = mem_read32(ctx, ALBW_PTR_RENDERER);
    if (!itm_heap(renderer)) {
        return;
    }
    uint32_t used = mem_read32(ctx, renderer + 0x5Cu);
    uint32_t cap = mem_read32(ctx, renderer + 0x60u);
    uint32_t arr = mem_read32(ctx, renderer + 0x64u);
    if (used > cap || cap > 4096u || !itm_heap(arr)) {
        return;
    }
    uint32_t lo = block + ITM_HEAP_OFF;
    uint32_t hi = block + ITM_SIZE;
    for (uint32_t i = 0u; i < used; i++) {
        uint32_t node = mem_read32(ctx, arr + i * 4u);
        if (!itm_heap(node)) {
            continue;
        }
        uint32_t m = mem_read32(ctx, node);
        if (m >= lo && m < hi) {
            mem_write32(ctx, node, 0u);
            mem_write8(ctx, node + 4u, 1u);
        }
    }
}

static void itm_clear_row_state(Context *ctx, uint32_t row) {
    mem_write32(ctx, row + IR_MODEL, 0u);
    mem_write32(ctx, row + IR_BUILT_KEY, 0u);
    mem_write32(ctx, row + IR_BUILT_RES, 0u);
    mem_write32(ctx, row + IR_ANIM, 0u);
    mem_write32(ctx, row + IR_BUILT_ANIM, 0u);
    for (uint32_t i = 0; i < 3u; i++) {
        mem_write32(ctx, row + IR_FLAME_ANIMS + i * 4u, 0u);
        mem_write32(ctx, row + IR_BUILT_FLAME + i * 4u, 0u);
    }
    mem_write32(ctx, row + IR_SHOWN, 0u);
    mem_write32(ctx, row + IR_LAST_MASK, 0xFFFFFFFFu);
    mem_write32(ctx, row + IR_ACTUAL_MESHES, 0u);
    mem_write32(ctx, row + IR_TRIES, 0u);
    mem_write32(ctx, row + IR_STATUS, 0u);
}

static void itm_forget_all(Context *ctx, uint32_t block) {
    for (uint32_t i = 0u; i < ITM_ROW_CAP; i++) {
        itm_clear_row_state(ctx, block + ITM_ROWS_BASE + i * ITM_ROW_SIZE);
    }
    mem_write32(ctx, block + ITM_ACTIVE_COUNT, 0u);
}

static uint32_t itm_heap_init(Context *ctx, uint32_t block, uint32_t ret) {
    uint32_t heap = mem_read32(ctx, block + ITM_HEAP);
    if (heap >= block + ITM_HEAP_OFF && heap < block + ITM_SIZE && mem_read32(ctx, heap) == ALBW_EXP_HEAP_VTABLE) {
        return heap;
    }
    uint32_t vtbl = mem_read32(ctx, ALBW_PTR_SAFESTRING_VTBL);
    mem_write32(ctx, block + ITM_SAFESTRING_SCRATCH, vtbl);
    mem_write32(ctx, block + ITM_SAFESTRING_SCRATCH + 4u, block + ITM_NAME);
    ctx->r[0] = block + ITM_HEAP_OFF;
    ctx->r[1] = ITM_SIZE - ITM_HEAP_OFF;
    ctx->r[2] = block + ITM_SAFESTRING_SCRATCH;
    ctx->r[3] = 0u;
    I_GUEST_OR(ALBW_FN_EXP_HEAP_CREATE, 0u);
    heap = ctx->r[0];
    if (!itm_heap(heap) || mem_read32(ctx, heap) != ALBW_EXP_HEAP_VTABLE) {
        return 0u;
    }
    mem_write32(ctx, block + ITM_HEAP, heap);
    return heap;
}

static void itm_heap_reset(Context *ctx, uint32_t block, uint32_t ret) {
    uint32_t heap = mem_read32(ctx, block + ITM_HEAP);
    if (heap < block + ITM_HEAP_OFF || heap >= block + ITM_SIZE || mem_read32(ctx, heap) != ALBW_EXP_HEAP_VTABLE) {
        mem_write32(ctx, block + ITM_HEAP, 0u);
        return;
    }
    if (mem_read32(ctx, heap + 0x90u) == 0u
        && mem_read32(ctx, heap + 0x48u) == 0u
        && mem_read32(ctx, heap + 0x80u) == 1u) {
        return;
    }
    uint32_t disp = heap + 0x40u;
    mem_write32(ctx, disp + 0x00u, disp);
    mem_write32(ctx, disp + 0x04u, disp);
    mem_write32(ctx, disp + 0x08u, 0u);
    uint32_t free_list = heap + 0x78u;
    mem_write32(ctx, free_list + 0x00u, free_list);
    mem_write32(ctx, free_list + 0x04u, free_list);
    mem_write32(ctx, free_list + 0x08u, 0u);
    mem_write32(ctx, free_list + 0x0Cu, 0u);
    uint32_t use_list = heap + 0x88u;
    mem_write32(ctx, use_list + 0x00u, use_list);
    mem_write32(ctx, use_list + 0x04u, use_list);
    mem_write32(ctx, use_list + 0x08u, 0u);
    mem_write32(ctx, use_list + 0x0Cu, 0u);
    ctx->r[0] = heap;
    I_GUEST(ALBW_FN_EXP_HEAP_FREE_ALL);
    itm_count(ctx, block, IC_HEAP_RESETS);
}

static void itm_hide_row(Context *ctx, uint32_t block, uint32_t row, uint32_t ret) {
    uint32_t model = mem_read32(ctx, row + IR_MODEL);
    if (!model) {
        mem_write32(ctx, row + IR_SHOWN, 0u);
        return;
    }
    if (mem_read32(ctx, row + IR_SHOWN) != 1u) {
        return;
    }
    uint32_t meshes = mem_read32(ctx, row + IR_ACTUAL_MESHES);
    if (meshes == 0u || meshes > 8u) {
        meshes = 1u;
    }
    for (uint32_t m = 0u; m < meshes; m++) {
        ctx->r[0] = model;
        ctx->r[1] = 0u;
        ctx->r[2] = m;
        I_GUEST(ALBW_FN_G3D_MESH);
    }
    ctx->r[0] = model;
    ctx->r[1] = 0u;
    ctx->r[2] = 0u;
    I_GUEST(ALBW_FN_G3D_LIST);
    mem_write32(ctx, model + 0x134u, 0u);
    mem_write32(ctx, row + IR_SHOWN, 0u);
    mem_write32(ctx, row + IR_LAST_MASK, 0xFFFFFFFFu);
    mem_write32(ctx, row + IR_STATUS, 2u);
    itm_count(ctx, block, IC_HIDDEN);
}

static void itm_destroy_row(Context *ctx, uint32_t block, uint32_t row, uint32_t heap, uint32_t ret) {
    uint32_t model = mem_read32(ctx, row + IR_MODEL);
    uint32_t anim = mem_read32(ctx, row + IR_ANIM);
    if (!model && !anim) {
        itm_clear_row_state(ctx, row);
        return;
    }
    itm_hide_row(ctx, block, row, ret);
    if (ctx->exit) {
        return;
    }
    uint32_t heaps = mem_read32(ctx, ALBW_PTR_HEAPS);
    uint32_t prev_heap = 0u;
    int switched = 0;
    if (itm_heap(heap) && mem_read32(ctx, heap) == ALBW_EXP_HEAP_VTABLE && itm_heap(heaps)) {
        ctx->r[0] = heaps;
        ctx->r[1] = heap;
        I_GUEST(ALBW_FN_SET_HEAP);
        prev_heap = ctx->r[0];
        switched = 1;
    }
    if (model >= block + ITM_HEAP_OFF && model < block + ITM_SIZE && mem_read32(ctx, model) == ALBW_G3D_VTABLE) {
        ctx->r[0] = model;
        I_GUEST(ALBW_FN_G3D_DTOR);
        coop_scrub_renderer(ctx, model);
        itm_count(ctx, block, IC_DESTROYED);
    }
    for (uint32_t i = 0; switched && i < 3u; i++) {
        uint32_t layer = mem_read32(ctx, row + IR_FLAME_ANIMS + i * 4u);
        if (layer >= block + ITM_HEAP_OFF && layer < block + ITM_SIZE) {
            ctx->r[0] = heap;
            ctx->r[1] = layer;
            I_GUEST(ALBW_FN_EXP_HEAP_FREE);
        }
    }
    if (anim >= block + ITM_HEAP_OFF && anim < block + ITM_SIZE && switched) {
        ctx->r[0] = heap;
        ctx->r[1] = anim;
        I_GUEST(ALBW_FN_EXP_HEAP_FREE);
    }
    if (switched && !ctx->exit) {
        ctx->r[0] = heaps;
        ctx->r[1] = prev_heap;
        I_GUEST(ALBW_FN_SET_HEAP);
    }
    itm_clear_row_state(ctx, row);
}

static uint32_t itm_build_anim(Context *ctx, uint32_t block, uint32_t heap, uint32_t wrapper, uint32_t bind_model, uint32_t ret) {
    if (!itm_heap(wrapper)) {
        return 0u;
    }
    ctx->r[0] = 0xA8u;
    ctx->r[1] = heap;
    ctx->r[2] = 4u;
    I_GUEST_OR(ALBW_FN_EXP_HEAP_ALLOC, 0u);
    uint32_t anim = ctx->r[0];
    if (anim < block + ITM_HEAP_OFF || anim >= block + ITM_SIZE - 0xA8u) {
        return 0u;
    }
    ctx->r[0] = anim;
    ctx->r[1] = 1u;
    ctx->r[2] = 0u;
    ctx->r[3] = 1u;
    I_GUEST_OR(WALL_FN_ANIM_NEW, 0u);
    ctx->r[0] = anim;
    ctx->r[1] = 0u;
    ctx->r[2] = wrapper;
    I_GUEST_OR(WALL_FN_ANIM_ADD, 0u);
    ctx->r[0] = anim;
    ctx->r[1] = 0xFFFFFFFFu;
    ctx->r[2] = 0xFFFFFFFFu;
    ctx->r[3] = bind_model;
    I_GUEST_OR(WALL_FN_ANIM_BIND, 0u);

    uint32_t sel = block + ITM_ANIM_SEL;
    for (uint32_t i = 0u; i < 0x5Cu; i += 4u) {
        mem_write32(ctx, sel + i, 0u);
    }
    mem_write32(ctx, sel + 0x00u, 1u);
    mem_write32(ctx, sel + 0x04u, 3u);
    mem_write32(ctx, sel + 0x08u, sel + 0x0Cu);
    mem_write32(ctx, sel + 0x0Cu, 0u);
    mem_write32(ctx, sel + 0x10u, 0u);
    mem_write32(ctx, sel + 0x14u, 0x3F800000u);
    mem_write32(ctx, sel + 0x18u, 0xBF800000u);
    mem_write32(ctx, sel + 0x1Cu, 0x3F800000u);
    mem_write32(ctx, sel + 0x20u, 0xFFFFFFFFu);

    ctx->r[0] = anim;
    ctx->r[1] = sel;
    I_GUEST_OR(WALL_FN_ANIM_SELECT, 0u);
    return anim;
}

static uint32_t itm_build_row(Context *ctx, uint32_t block, uint32_t row, uint32_t heap, uint32_t resource, uint32_t anim_wrap, uint32_t ret) {
    uint32_t need = 0x4000u;
    for (uint32_t i = 0u; i < 4u; i++) {
        uint32_t sz = mem_read32(ctx, resource + 0x4Cu + i * 4u);
        if (sz > 0x20000u) {
            itm_count(ctx, block, IC_FAILED);
            return 3u;
        }
        need += sz;
    }
    uint32_t renderer = mem_read32(ctx, ALBW_PTR_RENDERER);
    if (!itm_heap(renderer) || mem_read32(ctx, renderer + 0x60u) - mem_read32(ctx, renderer + 0x5Cu) < 4u || mem_read32(ctx, renderer + 0x68u) == 0u) {
        itm_count(ctx, block, IC_RENDERER_FULL);
        return 4u;
    }
    ctx->r[0] = heap;
    ctx->r[1] = 4u;
    I_GUEST_OR(ALBW_FN_HEAP_LARGEST, 0u);
    if (ctx->r[0] < need) {
        return 5u;
    }

    uint32_t desc = block + ITM_DESC;
    for (uint32_t i = 0u; i < 16u; i++) {
        mem_write32(ctx, desc + i * 4u, 0u);
    }
    mem_write32(ctx, desc + 0x00u, ALBW_G3D_DESC_A);
    mem_write32(ctx, desc + 0x04u, ALBW_G3D_DESC_B);
    mem_write32(ctx, desc + 0x08u, ALBW_G3D_DESC_A);
    mem_write32(ctx, desc + 0x0Cu, ALBW_G3D_SWORD);
    mem_write32(ctx, desc + 0x10u, resource);
    mem_write32(ctx, desc + 0x18u, 1u);
    mem_write8(ctx, desc + 0x1Cu, 1u);
    mem_write8(ctx, desc + 0x1Du, 1u);
    mem_write8(ctx, desc + 0x38u, 1u);
    mem_write8(ctx, desc + 0x39u, 0xC4u);

    uint32_t heaps = mem_read32(ctx, ALBW_PTR_HEAPS);
    ctx->r[0] = heaps;
    ctx->r[1] = heap;
    I_GUEST_OR(ALBW_FN_SET_HEAP, 0u);
    uint32_t prev_heap = ctx->r[0];

    ctx->r[0] = desc;
    itm_invoke(ctx, ALBW_FN_G3D_NEW, ret);
    if (ctx->exit) {
        return 0u;
    }
    uint32_t model = ctx->r[0];

    uint32_t anim = 0u;
    if (model >= block + ITM_HEAP_OFF && model < block + ITM_SIZE && mem_read32(ctx, model) == ALBW_G3D_VTABLE && mem_read32(ctx, model + 0x16Cu) == 0u) {
        if (itm_heap(anim_wrap)) {
            anim = itm_build_anim(ctx, block, heap, anim_wrap, 0u, ret);
        }
        for (uint32_t i = 0; i < 3u && !ctx->exit; i++) {
            uint32_t wrapper = mem_read32(ctx, row + IR_FLAME_WRAPPERS + i * 4u);
            uint32_t layer = itm_build_anim(ctx, block, heap, wrapper, i == 0 ? model : 0u, ret);
            mem_write32(ctx, row + IR_FLAME_ANIMS + i * 4u, layer);
            mem_write32(ctx, row + IR_BUILT_FLAME + i * 4u, wrapper);
        }
        if (ctx->exit) {
            return 0u;
        }
    }

    ctx->r[0] = heaps;
    ctx->r[1] = prev_heap;
    I_GUEST_OR(ALBW_FN_SET_HEAP, 0u);

    if (model < block + ITM_HEAP_OFF || model >= block + ITM_SIZE || mem_read32(ctx, model) != ALBW_G3D_VTABLE || mem_read32(ctx, model + 0x16Cu) != 0u) {
        itm_count(ctx, block, IC_FAILED);
        return 3u;
    }
    uint32_t actual = mem_read32(ctx, model + 0x5Cu);
    if (actual == 0u || actual > 8u) {
        itm_count(ctx, block, IC_FAILED);
        return 3u;
    }
    ctx->r[0] = model;
    ctx->r[1] = 0u;
    ctx->r[2] = 0u;
    I_GUEST_OR(ALBW_FN_G3D_LIST, 0u);
    for (uint32_t m = 0u; m < actual; m++) {
        ctx->r[0] = model;
        ctx->r[1] = 0u;
        ctx->r[2] = m;
        I_GUEST_OR(ALBW_FN_G3D_MESH, 0u);
    }

    mem_write32(ctx, row + IR_MODEL, model);
    mem_write32(ctx, row + IR_BUILT_KEY, mem_read32(ctx, row + IR_KEY));
    mem_write32(ctx, row + IR_BUILT_RES, resource);
    mem_write32(ctx, row + IR_ANIM, anim);
    mem_write32(ctx, row + IR_BUILT_ANIM, anim_wrap);
    mem_write32(ctx, row + IR_ACTUAL_MESHES, actual);
    mem_write32(ctx, row + IR_SHOWN, 0u);
    mem_write32(ctx, row + IR_LAST_MASK, 0xFFFFFFFFu);
    itm_count(ctx, block, IC_BUILT);
    return 1u;
}

void albw_item_teardown(Context *ctx, uint32_t ret) {
    uint32_t block = itm_block(ctx);
    if (!block || !itm_routines_ready(ctx)) {
        return;
    }
    uint32_t heap = mem_read32(ctx, block + ITM_HEAP);
    for (uint32_t i = 0u; i < ITM_ROW_CAP; i++) {
        uint32_t row = block + ITM_ROWS_BASE + i * ITM_ROW_SIZE;
        if (mem_read32(ctx, row + IR_MODEL) || mem_read32(ctx, row + IR_ANIM)) {
            itm_destroy_row(ctx, block, row, heap, ret);
            if (ctx->exit) {
                return;
            }
        }
    }
    itm_scrub_range(ctx, block);
    itm_heap_reset(ctx, block, ret);
    if (ctx->exit) {
        return;
    }
    mem_write32(ctx, block + ITM_ACTIVE_COUNT, 0u);
}

void albw_item_frame(Context *ctx, uint32_t player, uint32_t ret) {
    uint32_t block = itm_block(ctx);
    if (!block || !itm_routines_ready(ctx)) {
        return;
    }
    uint32_t hb = mem_read32(ctx, ALBW_SCRATCH_HEARTBEAT);
    mem_write32(ctx, block + ITM_HOOK_HB, hb);

    uint32_t game = mem_read32(ctx, ALBW_PTR_GAME_MGR);
    if (!itm_heap(game) || mem_read8(ctx, game + ALBW_OFF_GAME_SCENE_REQUEST) != 0xFFu) {
        albw_item_teardown(ctx, ret);
        return;
    }

    uint32_t handle = mem_read32(ctx, player + ALBW_OFF_PLAYER_HANDLE);
    uint32_t prev_player = mem_read32(ctx, block + ITM_OWNER_PLAYER);
    uint32_t prev_handle = mem_read32(ctx, block + ITM_OWNER_HANDLE);
    if (prev_player != player || prev_handle != handle) {
        itm_forget_all(ctx, block);
        itm_scrub_range(ctx, block);
        itm_heap_reset(ctx, block, ret);
        if (ctx->exit) {
            return;
        }
        mem_write32(ctx, block + ITM_OWNER_PLAYER, player);
        mem_write32(ctx, block + ITM_OWNER_HANDLE, handle);
    }

    int room_ok = mem_read32(ctx, block + ITM_ENABLED) == 1u
        && mem_read8(ctx, game + ALBW_OFF_GAME_COURSE) == mem_read32(ctx, block + ITM_COURSE)
        && mem_read32(ctx, game + ALBW_OFF_GAME_STAGE) == mem_read32(ctx, block + ITM_STAGE);

    int any_wanted = 0;
    if (room_ok) {
        for (uint32_t i = 0u; i < ITM_ROW_CAP; i++) {
            uint32_t row = block + ITM_ROWS_BASE + i * ITM_ROW_SIZE;
            if (mem_read32(ctx, row + IR_WANTED) == 1u && mem_read32(ctx, row + IR_LEASE) > 0u) {
                any_wanted = 1;
                break;
            }
        }
    }

    uint32_t heap = mem_read32(ctx, block + ITM_HEAP);
    if (!any_wanted && !heap) {
        mem_write32(ctx, block + ITM_ACTIVE_COUNT, 0u);
        return;
    }
    if (any_wanted) {
        heap = itm_heap_init(ctx, block, ret);
        if (ctx->exit || !heap) {
            return;
        }
    }

    uint32_t drawn = 0u;
    uint32_t live_models = 0u;
    for (uint32_t i = 0u; i < ITM_ROW_CAP; i++) {
        uint32_t row = block + ITM_ROWS_BASE + i * ITM_ROW_SIZE;
        uint32_t wanted = room_ok ? mem_read32(ctx, row + IR_WANTED) : 0u;
        uint32_t lease = wanted == 1u ? mem_read32(ctx, row + IR_LEASE) : 0u;
        if (wanted == 1u && lease > 0u) {
            mem_write32(ctx, row + IR_LEASE, lease - 1u);
        } else {
            wanted = 0u;
        }

        uint32_t model = mem_read32(ctx, row + IR_MODEL);
        if (!wanted) {
            if (model) {
                itm_hide_row(ctx, block, row, ret);
                if (ctx->exit) {
                    return;
                }
                live_models++;
            }
            continue;
        }

        uint32_t key = mem_read32(ctx, row + IR_KEY);
        uint32_t resource = mem_read32(ctx, row + IR_RESOURCE);
        uint32_t anim_wrap = mem_read32(ctx, row + IR_ANIM_WRAPPER);
        if (!key || !itm_heap(resource)) {
            if (model) {
                itm_hide_row(ctx, block, row, ret);
                if (ctx->exit) {
                    return;
                }
                live_models++;
            }
            continue;
        }

        int flame_changed = 0;
        for (uint32_t k = 0; model && k < 3u; k++) {
            flame_changed |= mem_read32(ctx, row + IR_BUILT_FLAME + k * 4u)
                != mem_read32(ctx, row + IR_FLAME_WRAPPERS + k * 4u);
        }
        if (model && (flame_changed || mem_read32(ctx, row + IR_BUILT_KEY) != key
            || mem_read32(ctx, row + IR_BUILT_RES) != resource
            || mem_read32(ctx, row + IR_BUILT_ANIM) != anim_wrap)) {
            itm_destroy_row(ctx, block, row, heap, ret);
            if (ctx->exit) {
                return;
            }
            model = 0u;
        }

        if (!model) {
            uint32_t tries = mem_read32(ctx, row + IR_TRIES);
            if (tries >= ITM_MAX_TRIES) {
                continue;
            }
            mem_write32(ctx, row + IR_TRIES, tries + 1u);
            uint32_t st = itm_build_row(ctx, block, row, heap, resource, anim_wrap, ret);
            if (ctx->exit) {
                return;
            }
            if (st == 4u || st == 5u) {
                mem_write32(ctx, row + IR_TRIES, tries);
            }
            mem_write32(ctx, row + IR_STATUS, st);
            model = mem_read32(ctx, row + IR_MODEL);
            if (st != 1u || !model) {
                continue;
            }
        }

        live_models++;
        for (uint32_t k = 0u; k < 12u; k++) {
            mem_write32(ctx, model + 0x80u + k * 4u, mem_read32(ctx, row + IR_MATRIX + k * 4u));
        }
        for (uint32_t k = 0u; k < 3u; k++) {
            mem_write32(ctx, model + 0x74u + k * 4u, mem_read32(ctx, row + IR_SCALE + k * 4u));
        }
        mem_write32(ctx, model + 0x164u, mem_read32(ctx, model + 0x164u) | 0x40000000u);
        uint32_t lean_bits = mem_read32(ctx, row + IR_LEAN);
        /* GrassLight/LawnLight and their dark variants are carried with
           zero lean. Preserve that value through the throw as well. */
        uint32_t family = key & 0xFFFFFF00u;
        int grass = family == 0x20003900u || family == 0x20003A00u;
        if (!lean_bits && !grass && !mem_read32(ctx, row + IR_FLAME_ANIMS)) {
            lean_bits = 0x3F800000u;
        }
        mem_write32(ctx, model + 0x134u, lean_bits);

        /* Sample all tracks before calculating the model. Never advance on the
           receiver's clock: a delayed packet must still match its transform. */
        for (uint32_t k = 0; k < 4u; k++) {
            if (!k && mem_read32(ctx, row + IR_BLINK_VALID) != 1u) {
                continue;
            }
            uint32_t track = k ? IR_FLAME_ANIMS + (k - 1u) * 4u : IR_ANIM;
            uint32_t anim = mem_read32(ctx, row + track);
            if (!anim || mem_read32(ctx, anim + 0x0Cu) != 1u) {
                continue;
            }
            uint32_t active = mem_read32(ctx, anim + 0x14u);
            if (!itm_heap(active)) {
                continue;
            }
            uint32_t frame = mem_read32(ctx, row + (k ? IR_FLAME_FRAMES + (k - 1u) * 4u : IR_BLINK_FRAME));
            /* The skeletal evaluator skips unchanged frames. Preserve the last
               sample, even across a 60-frame wrap, before setting this one. */
            uint32_t previous = k ? mem_read32(ctx, active + 0x08u) : mem_read32(ctx, row + IR_BLINK_PREV);
            mem_write32(ctx, active + 0x08u, frame);
            mem_write32(ctx, active + 0x0Cu, previous);
            mem_write32(ctx, active + 0x10u, 0u);
            mem_write8(ctx, active + 0x26u, 1u);
            ctx->r[0] = anim;
            ctx->r[1] = model;
            ctx->r[2] = 0u;
            I_GUEST(ALBW_FN_ANIM_EVAL);
        }

        ctx->r[0] = model;
        I_GUEST(ALBW_FN_G3D_CALC);

        uint32_t actual = mem_read32(ctx, row + IR_ACTUAL_MESHES);
        if (actual == 0u || actual > 8u) {
            actual = 1u;
        }
        uint32_t mask = mem_read32(ctx, row + IR_MESH_MASK);
        if (mem_read32(ctx, row + IR_MESH_COUNT) == 0u) {
            mask = (1u << actual) - 1u;
        }
        if (mem_read32(ctx, row + IR_LAST_MASK) != mask || mem_read32(ctx, row + IR_SHOWN) != 1u) {
            for (uint32_t m = 0u; m < actual; m++) {
                ctx->r[0] = model;
                ctx->r[1] = (mask >> m) & 1u;
                ctx->r[2] = m;
                I_GUEST(ALBW_FN_G3D_MESH);
            }
            mem_write32(ctx, row + IR_LAST_MASK, mask);
        }
        if (mem_read32(ctx, row + IR_SHOWN) != 1u) {
            ctx->r[0] = model;
            ctx->r[1] = 1u;
            ctx->r[2] = 0u;
            I_GUEST(ALBW_FN_G3D_LIST);
            mem_write32(ctx, row + IR_SHOWN, 1u);
        }
        mem_write32(ctx, row + IR_STATUS, 1u);
        drawn++;
    }

    mem_write32(ctx, block + ITM_ACTIVE_COUNT, drawn);
    if (drawn) {
        itm_count(ctx, block, IC_DRAWN);
    }
    if (drawn == 0u && live_models > 0u && heap) {
        ctx->r[0] = heap;
        ctx->r[1] = 4u;
        I_GUEST(ALBW_FN_HEAP_LARGEST);
        if (ctx->r[0] < 0x20000u) {
            albw_item_teardown(ctx, ret);
        }
    }
}

RECOMP_OVERRIDE(0x00188DF0) {
    uint32_t actor = ctx->r[0];
    uint32_t block = itm_block(ctx);
    if (block && itm_heap(actor)
        && mem_read32(ctx, actor) == ALBW_VTABLE_BOMB_S
        && mem_read8(ctx, actor + 0x6B4u) == 0u) {
        uint32_t seq = mem_read32(ctx, block + ITM_EXP_HEAD) + 1u;
        if (!seq) {
            seq = 1u;
        }
        uint32_t slot = block + ITM_EXP_RING + (seq % ITM_EXP_CAP) * ITM_EXP_SIZE;
        mem_write32(ctx, slot + IEXP_SEQ, 0u);
        mem_write32(ctx, slot + IEXP_ACTOR, actor);
        mem_write32(ctx, slot + IEXP_HANDLE, mem_read32(ctx, actor + ALBW_OFF_ACTOR_HANDLE));
        mem_write32(ctx, slot + IEXP_LV2, mem_read32(ctx, actor + 0x6E8u) == 3u ? 1u : 0u);
        mem_write32(ctx, slot + IEXP_POS + 0u, mem_read32(ctx, actor + ALBW_OFF_ACTOR_POS_X));
        mem_write32(ctx, slot + IEXP_POS + 4u, mem_read32(ctx, actor + ALBW_OFF_ACTOR_POS_Y));
        mem_write32(ctx, slot + IEXP_POS + 8u, mem_read32(ctx, actor + ALBW_OFF_ACTOR_POS_Z));
        mem_write32(ctx, slot + IEXP_HB, mem_read32(ctx, ALBW_SCRATCH_HEARTBEAT));
        mem_write32(ctx, slot + IEXP_SEQ, seq);
        mem_write32(ctx, block + ITM_EXP_HEAD, seq);
        itm_count(ctx, block, IC_EXP_CAP);
    }
    CALL(RECOMP_ORIGINAL(0x00188DF0));
}
