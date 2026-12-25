#include "overrides.h"
#include "albw_eur.h"

#include <stdint.h>
#include <string.h>

/*
 * Co-op: the other players' Links, drawn as models of Link's own kind, built
 * and posed with the game's routines from what ALBW leaves in the mailbox
 * (see albw_eur.h and crates/zakuro/src/albw_coop.rs), with the sword and
 * shield in their hands and the tunic each chose. Done as
 * Player::updateModel starts, before the game's own, which the host may cut
 * short. Each routine is checked to be there first and runs with budget to
 * spare, so that the host has no reason to take over halfway through.
 */

#define COOP_BUDGET (1 << 24)
#define COOP_HELD_TRIES 2u
#define ALBW_PTR_RENDERER 0x0070B960u

static inline int coop_heap(uint32_t ptr) {
    return ptr >= ALBW_HEAP_MIN && ptr < ALBW_HEAP_MAX;
}

/* whether every routine the co-op calls has code, asked once */
static int coop_routines_ready(Context *ctx) {
    static int known = 0;
    if (known == 0) {
        static const uint32_t routines[] = {
            ALBW_FN_NEW, ALBW_FN_SET_HEAP, ALBW_FN_EXP_HEAP_ALLOC, ALBW_FN_EXP_HEAP_FREE,
            ALBW_FN_EXP_HEAP_FREE_ALL, ALBW_FN_EXP_HEAP_CREATE, ALBW_FN_BODY_NEW, ALBW_FN_BODY_SELECT,
            ALBW_FN_BODY_COLOUR, ALBW_FN_BODY_PLACE, ALBW_FN_BODY_SWORD, ALBW_FN_BODY_SHIELD,
            ALBW_FN_BODY_GLOVES, ALBW_FN_BODY_BOOTS, ALBW_FN_ANIM_EVAL, ALBW_FN_BODY_CALC,
            ALBW_FN_BODY_SHOW, ALBW_FN_G3D_NEW, ALBW_FN_G3D_CALC, ALBW_FN_G3D_LIST,
            ALBW_FN_G3D_MESH, ALBW_FN_G3D_DTOR, ALBW_FN_HEAP_LARGEST,
            ALBW_FN_EFLK_CREATE_BANK, ALBW_FN_EFLK_PREPARE_BANK, ALBW_FN_EFLK_CREATE, ALBW_FN_EFLK_STOP,
            ALBW_FN_EFLK_KILL_BANK, ALBW_FN_EFLK_DETACH_BANK, ALBW_FN_EFLK_BANK_CALC, ALBW_FN_EFLK_NOOP,
            ALBW_FN_EFLK_PARSE, ALBW_FN_EFLK_SET_MATRIX, ALBW_FN_PLAY_SOUND,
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

/* calls a routine of the game's with the arguments already in r0 to r3. should
   the host take over all the same, the routine returns to `ret`, the caller
   of Player::updateModel, as if it had returned */
static void coop_invoke(Context *ctx, uint32_t routine, uint32_t ret) {
    ctx->r[14] = ret;
    ctx->r[15] = routine;
    ctx->thumb = 0;
    CALL(recomp_call);
}

#define GUEST(routine)                    \
    do {                                  \
        coop_invoke(ctx, (routine), ret); \
        if (ctx->exit) return;            \
    } while (0)

#define GUEST_OR(routine, value)          \
    do {                                  \
        coop_invoke(ctx, (routine), ret); \
        if (ctx->exit) return (value);    \
    } while (0)

static uint32_t coop_slot_shown_addr(uint32_t slot) {
    uint32_t index = (slot - COOP_SLOT_BASE) / COOP_SLOT_SIZE;
    return COOP_SLOT_SHOWN_BASE + index * 4u;
}

static uint32_t coop_held_at(uint32_t slot, uint32_t kind) {
    uint32_t index = (slot - COOP_SLOT_BASE) / COOP_SLOT_SIZE;
    return COOP_HELD_BASE + index * COOP_HELD_SLOT_SIZE + kind * COOP_HELD_SIZE;
}

static uint32_t coop_held_shown_addr(uint32_t slot, uint32_t kind) {
    uint32_t index = (slot - COOP_SLOT_BASE) / COOP_SLOT_SIZE;
    return COOP_HELD_SHOWN_BASE + (index * 2u + kind) * 4u;
}

static uint32_t coop_actor_from_handle(Context *ctx, uint32_t handle) {
    uint32_t mgr = mem_read32(ctx, ALBW_PTR_WORLD_MGR);
    if (!coop_heap(mgr) || !handle) {
        return 0u;
    }
    uint32_t table = mem_read32(ctx, mgr + ALBW_OFF_ACTOR_TABLE);
    uint32_t end = mem_read32(ctx, mgr + ALBW_OFF_ACTOR_TABLE + 8u);
    uint32_t at = table + (handle >> 22) * 4u;
    if (!coop_heap(table) || at >= end) {
        return 0u;
    }
    uint32_t actor = mem_read32(ctx, at);
    if (!coop_heap(actor) || mem_read32(ctx, actor + ALBW_OFF_ACTOR_HANDLE) != handle) {
        return 0u;
    }
    return actor;
}

static uint32_t coop_actor_kind(Context *ctx, uint32_t actor) {
    if (!coop_heap(actor)) {
        return 0u;
    }
    uint32_t profile = mem_read32(ctx, actor + ALBW_OFF_ACTOR_PROFILE);
    if (!((profile >= 0x00100000u && profile < 0x007B0000u && !(profile & 3u)) || coop_heap(profile))) {
        return 0u;
    }
    return mem_read32(ctx, profile + 8u);
}

static int coop_is_player_item_kind(uint32_t kind) {
    switch (kind) {
    case 25u: case 26u: case 27u: case 28u: case 29u:
    case 35u: case 39u:
    case 42u: case 43u: case 44u:
    case 46u: case 47u: case 48u: case 49u: case 50u: case 51u: case 52u:
    case 53u: case 54u: case 55u: case 56u: case 57u: case 58u:
    case 59u: case 60u: case 61u: case 62u:
    case 86u: case 95u: case 96u:
    case 110u: case 111u: case 112u: case 113u: case 114u:
    case 143u:
        return 1;
    default:
        return 0;
    }
}

/* Clear nodes in [first, end) before reusing a private model heap. */
static void coop_scrub_range(Context *ctx, uint32_t first, uint32_t end) {
    uint32_t renderer = mem_read32(ctx, ALBW_PTR_RENDERER);
    if (!coop_heap(renderer)) {
        return;
    }
    uint32_t used = mem_read32(ctx, renderer + 0x5Cu);
    uint32_t cap = mem_read32(ctx, renderer + 0x60u);
    uint32_t arr = mem_read32(ctx, renderer + 0x64u);
    if (used > cap || cap > 4096u || !coop_heap(arr)) {
        return;
    }
    for (uint32_t i = 0; i < used; i++) {
        uint32_t node = mem_read32(ctx, arr + i * 4u);
        if (!coop_heap(node)) {
            continue;
        }
        uint32_t m = mem_read32(ctx, node);
        if (!m) {
            continue;
        }
        if (m >= first && m < end) {
            mem_write32(ctx, node, 0u);
            mem_write8(ctx, node + 4u, 1u);
        }
    }
}

/* the same for any model of ours, the paintings' (albw_wall.c) */
void coop_scrub_renderer(Context *ctx, uint32_t model) {
    if (model) {
        coop_scrub_range(ctx, model, model + 1u);
    }
}

/* takes a held sword or shield out of sight only when visibility transitions */
static void coop_held_hide(Context *ctx, uint32_t slot, uint32_t kind, uint32_t held, uint32_t status, uint32_t ret) {
    uint32_t was = mem_read16(ctx, held + HELD_STATUS);
    if (was < 5u || was > 7u) {
        mem_write16(ctx, held + HELD_STATUS, (uint16_t)status);
    }
    uint32_t shown_addr = coop_held_shown_addr(slot, kind);
    uint32_t model = mem_read32(ctx, held + HELD_MODEL);
    if (!model) {
        mem_write32(ctx, shown_addr, 0u);
        return;
    }
    if (mem_read32(ctx, shown_addr) != 1u) {
        return;
    }
    ctx->r[0] = model;
    ctx->r[1] = 0u;
    ctx->r[2] = 0u;
    GUEST(ALBW_FN_G3D_MESH);
    ctx->r[0] = model;
    ctx->r[1] = 0u;
    ctx->r[2] = 0u;
    GUEST(ALBW_FN_G3D_LIST);
    mem_write32(ctx, model + 0x134u, 0u);
    mem_write32(ctx, shown_addr, 0u);
}

/* destroys a held model via 0x4D0A38 while the scene still exists, then scrubs
   any lingering reference from 0x70B960 */
static void coop_held_destroy_one(Context *ctx, uint32_t slot, uint32_t kind, uint32_t held, uint32_t ret) {
    uint32_t model = mem_read32(ctx, held + HELD_MODEL);
    if (!model) {
        mem_write32(ctx, coop_held_shown_addr(slot, kind), 0u);
        return;
    }
    coop_held_hide(ctx, slot, kind, held, 2u, ret);
    if (ctx->exit) {
        return;
    }
    if (coop_heap(model) && mem_read32(ctx, model) == ALBW_G3D_VTABLE) {
        uint32_t block = mem_read32(ctx, COOP_HELD_HEAP_BLOCK);
        uint32_t heap = mem_read32(ctx, COOP_HELD_HEAP);
        uint32_t heaps = mem_read32(ctx, ALBW_PTR_HEAPS);
        uint32_t prev_heap = 0u;
        int switched = 0;
        if (coop_heap(block) && heap >= block + 0x100u && heap < block + COOP_HELD_HEAP_SIZE && mem_read32(ctx, heap) == ALBW_EXP_HEAP_VTABLE && coop_heap(heaps)) {
            ctx->r[0] = heaps;
            ctx->r[1] = heap;
            GUEST(ALBW_FN_SET_HEAP);
            prev_heap = ctx->r[0];
            switched = 1;
        }
        ctx->r[0] = model;
        GUEST(ALBW_FN_G3D_DTOR);
        if (switched && !ctx->exit) {
            ctx->r[0] = heaps;
            ctx->r[1] = prev_heap;
            GUEST(ALBW_FN_SET_HEAP);
        }
        if (ctx->exit) {
            return;
        }
        coop_scrub_range(ctx, model, model + 1u);
    }
    mem_write32(ctx, held + HELD_MODEL, 0u);
    mem_write32(ctx, coop_held_shown_addr(slot, kind), 0u);
}

/* the scene, and the heap his models were in, went: forgotten, never
   touched */
static void coop_held_forget(Context *ctx, uint32_t slot) {
    for (uint32_t kind = 0; kind < 2u; kind++) {
        uint32_t held = coop_held_at(slot, kind);
        mem_write32(ctx, held + HELD_MODEL, 0u);
        mem_write16(ctx, held + HELD_STATUS, 0u);
        mem_write16(ctx, held + HELD_TRIES, 0u);
        mem_write32(ctx, coop_held_shown_addr(slot, kind), 0u);
    }
}

/* shared helper to create or reuse a linear-memory ExpHeap */
static uint32_t coop_heap_init(
    Context *ctx, uint32_t block_addr, uint32_t block_size, uint32_t heap_off,
    uint32_t magic0, uint32_t magic1, uint32_t heap_slot, uint32_t ret
) {
    uint32_t block = mem_read32(ctx, block_addr);
    if (!coop_heap(block) || mem_read32(ctx, block) != magic0 || mem_read32(ctx, block + 4u) != magic1) {
        return 0u;
    }
    uint32_t heap = mem_read32(ctx, heap_slot);
    if (heap >= block + heap_off && heap < block + block_size && mem_read32(ctx, heap) == ALBW_EXP_HEAP_VTABLE) {
        return heap;
    }
    uint32_t vtbl = mem_read32(ctx, ALBW_PTR_SAFESTRING_VTBL);
    mem_write32(ctx, block + 0x10u, vtbl);
    mem_write32(ctx, block + 0x14u, block + 0x20u);
    ctx->r[0] = block + heap_off;
    ctx->r[1] = block_size - heap_off;
    ctx->r[2] = block + 0x10u;
    ctx->r[3] = 0u;
    GUEST_OR(ALBW_FN_EXP_HEAP_CREATE, 0u);
    heap = ctx->r[0];
    if (!coop_heap(heap) || mem_read32(ctx, heap) != ALBW_EXP_HEAP_VTABLE) {
        return 0u;
    }
    mem_write32(ctx, heap_slot, heap);
    return heap;
}

/* 0x0010CBE8 inserts the reset block without clearing existing lists;
   resetting them here avoids both heap corruption and stale scene
   disposers after a teardown. */
static void coop_heap_clear_and_free(Context *ctx, uint32_t block, uint32_t block_size, uint32_t heap_off, uint32_t heap, uint32_t ret) {
    if (!coop_heap(block) || heap < block + heap_off || heap >= block + block_size || mem_read32(ctx, heap) != ALBW_EXP_HEAP_VTABLE) {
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
    GUEST(ALBW_FN_EXP_HEAP_FREE_ALL);
}

/* the expandable heap built in our own linear memory block so both the
   sword and the shield have room */
static uint32_t coop_held_heap(Context *ctx, uint32_t ret) {
    return coop_heap_init(
        ctx, COOP_HELD_HEAP_BLOCK, COOP_HELD_HEAP_SIZE, 0x100u,
        0x53455246u, 0x444C4843u, COOP_HELD_HEAP, ret
    );
}

static void coop_held_heap_reset(Context *ctx, uint32_t ret) {
    for (uint32_t i = 0; i < COOP_SLOTS; i++) {
        uint32_t s = COOP_SLOT_BASE + i * COOP_SLOT_SIZE;
        for (uint32_t kind = 0; kind < 2u; kind++) {
            if (mem_read32(ctx, coop_held_at(s, kind) + HELD_MODEL) != 0u) {
                return;
            }
        }
    }
    uint32_t block = mem_read32(ctx, COOP_HELD_HEAP_BLOCK);
    if (coop_heap(block) && mem_read32(ctx, block) == 0x53455246u && mem_read32(ctx, block + 4u) == 0x444C4843u) {
        coop_scrub_range(ctx, block + 0x100u, block + COOP_HELD_HEAP_SIZE);
    }
    coop_heap_clear_and_free(
        ctx, mem_read32(ctx, COOP_HELD_HEAP_BLOCK), COOP_HELD_HEAP_SIZE, 0x100u,
        mem_read32(ctx, COOP_HELD_HEAP), ret
    );
}

static void coop_held_destroy_all(Context *ctx, uint32_t ret) {
    int any = 0;
    for (uint32_t i = 0; i < COOP_SLOTS; i++) {
        uint32_t slot = COOP_SLOT_BASE + i * COOP_SLOT_SIZE;
        for (uint32_t kind = 0; kind < 2u; kind++) {
            uint32_t held = coop_held_at(slot, kind);
            if (mem_read32(ctx, held + HELD_MODEL) != 0u) {
                any = 1;
                coop_held_destroy_one(ctx, slot, kind, held, ret);
                if (ctx->exit) {
                    return;
                }
                mem_write16(ctx, held + HELD_STATUS, 0u);
                mem_write16(ctx, held + HELD_TRIES, 0u);
            }
        }
    }
    if (any) {
        coop_held_heap_reset(ctx, ret);
    }
}

static void coop_hide(Context *ctx, uint32_t slot, uint32_t model, uint32_t ret) {
    mem_write32(ctx, slot + SLOT_STATUS, 2u);
    for (uint32_t kind = 0; kind < 2u; kind++) {
        coop_held_hide(ctx, slot, kind, coop_held_at(slot, kind), 2u, ret);
        if (ctx->exit) {
            return;
        }
    }
    uint32_t shown_addr = coop_slot_shown_addr(slot);
    if (!model) {
        mem_write32(ctx, shown_addr, 0u);
        return;
    }
    if (mem_read32(ctx, shown_addr) != 0u) {
        ctx->r[0] = model;
        ctx->r[1] = 0u;
        GUEST(ALBW_FN_BODY_SHOW);
        mem_write32(ctx, model + 0x100u, 0u);
        uint32_t first = mem_read32(ctx, model + 0x10u), second = mem_read32(ctx, model + 0x14u);
        if (coop_heap(first)) {
            mem_write32(ctx, first + 0x134u, 0u);
        }
        if (coop_heap(second)) {
            mem_write32(ctx, second + 0x134u, 0u);
        }
        mem_write32(ctx, shown_addr, 0u);
    }
}

/* whether a resource is one of the dyes */
static int coop_dyed(Context *ctx, uint32_t resource) {
    uint32_t count = mem_read32(ctx, COOP_DYE_COUNT);
    if (count > COOP_DYES_MOST) {
        count = COOP_DYES_MOST;
    }
    for (uint32_t i = 0; i < count; i++) {
        if (mem_read32(ctx, COOP_DYE_TABLE + i * 4u) == resource) {
            return 1;
        }
    }
    uint32_t block = mem_read32(ctx, COOP_DYE_BLOCK);
    if (coop_heap(block) && mem_read32(ctx, block) == 0x53455246u && mem_read32(ctx, block + 4u) == 0x45594443u) {
        if (resource >= block + 0x100u && resource < block + 0x1000u) {
            return 1;
        }
    }
    return 0;
}

/* points a model's tunic at the dye its look asks for, or back at the game's
   own texture; returning to a game tunic works even if DYE_OWNER is 0 */
static uint32_t coop_dress(Context *ctx, uint32_t model, uint32_t look, uint32_t body) {
    uint32_t frame = look <= 2u ? look : 0u;
    uint32_t source = mem_read32(ctx, COOP_DYE_SOURCE);
    if (!coop_heap(source)) {
        return frame;
    }
    uint32_t animation = mem_read32(ctx, model + ALBW_OFF_BODY_TUNIC);
    uint32_t state = coop_heap(animation) ? mem_read32(ctx, animation + 0x14u) : 0u;
    if (!coop_heap(state)) {
        return frame;
    }
    uint32_t current = mem_read32(ctx, state + 4u);
    uint32_t wanted = source;
    if (look >= 3u && look < 3u + COOP_DYES_MOST) {
        if (mem_read32(ctx, COOP_DYE_OWNER) != body) {
            return frame;
        }
        uint32_t count = mem_read32(ctx, COOP_DYE_COUNT);
        if (look - 3u < count) {
            uint32_t dye = mem_read32(ctx, COOP_DYE_TABLE + (look - 3u) * 4u);
            if (coop_heap(dye)) {
                wanted = dye;
            }
        }
    }
    if (current != wanted && (current == source || coop_dyed(ctx, current))) {
        mem_write32(ctx, state + 4u, wanted);
        mem_write8(ctx, state + 0x26u, 1u);
    }
    return frame;
}

/* puts the active animation at the sender's frame before BODY_PLACE runs
   its own evaluation and crossfade step, so transitions blend toward the
   moving target pose rather than a stale or zero frame */
static int coop_phase_prepare(Context *ctx, uint32_t animation, uint32_t layer, int triggered) {
    if (triggered || !coop_heap(animation) || mem_read32(ctx, animation + 0x0Cu) != 1u) {
        return 0;
    }
    uint32_t active = mem_read32(ctx, animation + 0x14u);
    if (!coop_heap(active) || mem_read32(ctx, active) != mem_read32(ctx, layer) || mem_read32(ctx, active + 0x14u) != mem_read32(ctx, layer + 0x10u)) {
        return 0;
    }
    uint32_t frame = mem_read32(ctx, layer + 4u);
    mem_write32(ctx, active + 0x08u, frame);
    mem_write32(ctx, active + 0x0Cu, frame);
    mem_write32(ctx, active + 0x10u, 0u);
    mem_write8(ctx, active + 0x26u, 1u);
    return 1;
}

static void coop_phase(Context *ctx, uint32_t animation, uint32_t layer, uint32_t root, int prepared, uint32_t ret) {
    if (!coop_heap(animation) || mem_read32(ctx, animation + 0x0Cu) != 1u) {
        return;
    }
    uint32_t active = mem_read32(ctx, animation + 0x14u);
    if (!coop_heap(active) || mem_read32(ctx, active) != mem_read32(ctx, layer) || mem_read32(ctx, active + 0x14u) != mem_read32(ctx, layer + 0x10u)) {
        return;
    }
    uint32_t eval_frame = mem_read32(ctx, active + 0x08u);
    uint32_t frame = mem_read32(ctx, layer + 4u);
    mem_write32(ctx, active + 0x08u, frame);
    mem_write32(ctx, active + 0x0Cu, frame);
    mem_write32(ctx, active + 0x10u, 0u);
    mem_write8(ctx, active + 0x26u, 1u);
    if (prepared || eval_frame == frame) {
        return;
    }
    /* BODY_PLACE already stepped an active fade once when starting the clip; restore one step only if re-evaluating for a different start frame */
    if (mem_read32(ctx, animation + 0x78u) != 0u) {
        float fade = 0.0f, step = 0.0f;
        uint32_t fade_bits = mem_read32(ctx, animation + 0x88u);
        uint32_t step_bits = mem_read32(ctx, animation + 0x8Cu);
        memcpy(&fade, &fade_bits, sizeof(fade));
        memcpy(&step, &step_bits, sizeof(step));
        if (step > 0.0f && fade + step <= 1.05f) {
            fade += step;
            if (fade > 1.0f) {
                fade = 1.0f;
            }
            memcpy(&fade_bits, &fade, sizeof(fade_bits));
            mem_write32(ctx, animation + 0x88u, fade_bits);
        }
    }
    ctx->r[0] = animation;
    ctx->r[1] = root;
    ctx->r[2] = 0u;
    GUEST(ALBW_FN_ANIM_EVAL);
}

/* builds the model for another Link, its animations owned as the player's
   own are, none when the game would not */
static void coop_build(Context *ctx, uint32_t slot, uint32_t player, uint32_t body, uint32_t ret) {
    ctx->r[0] = ALBW_BODY_SIZE;
    GUEST(ALBW_FN_NEW);
    uint32_t memory = ctx->r[0];
    if (!coop_heap(memory)) {
        mem_write32(ctx, slot + SLOT_STATUS, 3u);
        return;
    }
    ctx->r[0] = memory;
    GUEST(ALBW_FN_BODY_NEW);
    uint32_t model = ctx->r[0];
    if (!coop_heap(model) || mem_read32(ctx, model) != ALBW_BODY_VTABLE) {
        mem_write32(ctx, slot + SLOT_STATUS, 3u);
        return;
    }
    /* the owner and scalars of its two animations, the objects its own; the
       listener at +1C is left out, or the player would play the other's
       animation effects at his own hand */
    for (uint32_t k = 0; k < 2u; k++) {
        uint32_t from = body + 0x3Cu + k * 0x20u, to = model + 0x3Cu + k * 0x20u;
        for (uint32_t w = 0; w < 3u; w++) {
            mem_write32(ctx, to + w * 4u, mem_read32(ctx, from + w * 4u));
        }
        mem_write16(ctx, to + 0x14u, mem_read16(ctx, from + 0x16u));
        mem_write16(ctx, to + 0x16u, 0xFFFFu);
    }
    mem_write32(ctx, slot + SLOT_MODEL, model);
    mem_write32(ctx, slot + SLOT_OWNER, player);
    mem_write32(ctx, slot + SLOT_HANDLE, mem_read32(ctx, player + ALBW_OFF_PLAYER_HANDLE));
    mem_write32(ctx, slot + SLOT_BODY, body);
    mem_write32(ctx, slot + SLOT_APPLIED, mem_read32(ctx, slot + SLOT_SEQUENCE) - 1u);
    mem_write32(ctx, coop_slot_shown_addr(slot), 0xFFu);
}

/* builds a sword or shield model from the resource the player's own game
   loaded for his, in the heap the player's model is in, when it has room
   and the renderer a place. gives the status to keep */
static uint32_t coop_held_build(Context *ctx, uint32_t held, uint32_t kind, uint32_t resource, uint32_t heap, uint32_t ret) {
    uint32_t need = 0x4000u;
    for (uint32_t i = 0; i < 4u; i++) {
        uint32_t size = mem_read32(ctx, resource + 0x4Cu + i * 4u);
        if (size > 0x10000u) {
            return 7u;
        }
        need += size;
    }
    uint32_t renderer = mem_read32(ctx, ALBW_PTR_RENDERER);
    if (!coop_heap(renderer) || mem_read32(ctx, renderer + 0x60u) - mem_read32(ctx, renderer + 0x5Cu) < 4u || mem_read32(ctx, renderer + 0x68u) == 0u) {
        return 6u;
    }
    /* the largest block the heap has, asked through its own vtable at the
       place the expandable heap's keeps that question */
    uint32_t vtable = coop_heap(heap) ? mem_read32(ctx, heap) : 0u;
    uint32_t largest = 0u;
    if (vtable >= 0x00100000u && vtable < 0x00800000u) {
        for (uint32_t i = 0; i < 64u; i++) {
            if (mem_read32(ctx, ALBW_EXP_HEAP_VTABLE + i * 4u) == ALBW_FN_HEAP_LARGEST) {
                largest = mem_read32(ctx, vtable + i * 4u);
                break;
            }
        }
    }
    if (largest < 0x00100000u || largest >= 0x00700000u || !ctx->host->lookup(ctx, largest)) {
        return 5u;
    }
    ctx->r[0] = heap;
    ctx->r[1] = 4u;
    GUEST_OR(largest, 0u);
    if (ctx->r[0] < need) {
        return 6u;
    }
    uint32_t description = COOP_HELD_DESCRIPTOR;
    for (uint32_t i = 0; i < 16u; i++) {
        mem_write32(ctx, description + i * 4u, 0u);
    }
    mem_write32(ctx, description + 0x00u, ALBW_G3D_DESC_A);
    mem_write32(ctx, description + 0x04u, ALBW_G3D_DESC_B);
    mem_write32(ctx, description + 0x08u, ALBW_G3D_DESC_A);
    mem_write32(ctx, description + 0x0Cu, kind ? ALBW_G3D_SHIELD : ALBW_G3D_SWORD);
    mem_write32(ctx, description + 0x10u, resource);
    mem_write32(ctx, description + 0x18u, 1u);
    mem_write8(ctx, description + 0x1Cu, 1u);
    mem_write8(ctx, description + 0x1Du, 1u);
    mem_write8(ctx, description + 0x38u, 1u);
    mem_write8(ctx, description + 0x39u, 0xC4u);

    uint32_t heaps = mem_read32(ctx, ALBW_PTR_HEAPS);
    ctx->r[0] = heaps;
    ctx->r[1] = heap;
    GUEST_OR(ALBW_FN_SET_HEAP, 0u);
    uint32_t prev_heap = ctx->r[0];

    ctx->r[0] = description;
    coop_invoke(ctx, ALBW_FN_G3D_NEW, ret);
    if (ctx->exit) {
        return 0u;
    }
    uint32_t model = ctx->r[0];

    ctx->r[0] = heaps;
    ctx->r[1] = prev_heap;
    GUEST_OR(ALBW_FN_SET_HEAP, 0u);

    if (!coop_heap(model) || mem_read32(ctx, model) != ALBW_G3D_VTABLE) {
        return 7u;
    }
    ctx->r[0] = model;
    ctx->r[1] = 0u;
    ctx->r[2] = 0u;
    GUEST_OR(ALBW_FN_G3D_LIST, 0u);
    /* one that would call back into an owner it does not have stays out */
    if (mem_read32(ctx, model + 0x16Cu) != 0u) {
        return 7u;
    }
    ctx->r[0] = model;
    ctx->r[1] = 0u;
    ctx->r[2] = 0u;
    GUEST_OR(ALBW_FN_G3D_MESH, 0u);
    mem_write32(ctx, held + HELD_MODEL, model);
    return 1u;
}

/* a sword or shield in another Link's hand: built once from the player's
   own, checked to still be his every frame, placed where the sender's was */
static void coop_held(Context *ctx, uint32_t slot, uint32_t kind, uint32_t player, uint32_t body, uint32_t ret) {
    uint32_t held = coop_held_at(slot, kind);
    uint32_t wanted = mem_read32(ctx, held + HELD_WANTED);
    uint32_t wrapper = mem_read32(ctx, held + HELD_WRAPPER), index = mem_read32(ctx, held + HELD_INDEX);
    uint32_t source = mem_read32(ctx, held + HELD_SOURCE), resource = mem_read32(ctx, held + HELD_RESOURCE);
    int ok = wanted == 1u && index < 4u && coop_heap(wrapper) && mem_read32(ctx, player + (kind ? ALBW_OFF_PLAYER_SHIELD : ALBW_OFF_PLAYER_SWORD)) == wrapper
             && coop_heap(source) && mem_read32(ctx, wrapper + 0x1Cu + index * 4u) == source && mem_read32(ctx, source) == ALBW_G3D_VTABLE
             && coop_heap(resource) && mem_read32(ctx, source + 0x50u) == resource;
    uint32_t variant = mem_read32(ctx, held + HELD_VARIANT);
    uint32_t model = mem_read32(ctx, held + HELD_MODEL);
    if (model && ok && mem_read32(ctx, held + HELD_BUILT) != variant) {
        coop_held_destroy_one(ctx, slot, kind, held, ret);
        if (ctx->exit) {
            return;
        }
        coop_held_heap_reset(ctx, ret);
        if (ctx->exit) {
            return;
        }
        model = 0u;
    }
    if (!ok) {
        coop_held_hide(ctx, slot, kind, held, wanted == 2u ? 3u : 2u, ret);
        return;
    }
    if (!model) {
        uint32_t tries = mem_read16(ctx, held + HELD_TRIES);
        if (tries >= COOP_HELD_TRIES) {
            return;
        }
        mem_write16(ctx, held + HELD_TRIES, (uint16_t)(tries + 1u));
        mem_write32(ctx, held + HELD_BUILT, variant);
        mem_write32(ctx, coop_held_shown_addr(slot, kind), 0u);
        uint32_t held_heap = coop_held_heap(ctx, ret);
        if (ctx->exit) {
            return;
        }
        if (!held_heap) {
            held_heap = mem_read32(ctx, body + 4u);
        }
        uint32_t status = coop_held_build(ctx, held, kind, resource, held_heap, ret);
        if (ctx->exit) {
            return;
        }
        if (status == 5u || status == 6u) {
            /* nothing was built, so asking again later costs nothing */
            mem_write16(ctx, held + HELD_TRIES, (uint16_t)tries);
        }
        mem_write16(ctx, held + HELD_STATUS, (uint16_t)status);
        model = mem_read32(ctx, held + HELD_MODEL);
        if (status != 1u || !model) {
            return;
        }
    }
    for (uint32_t i = 0; i < 12u; i++) {
        mem_write32(ctx, model + 0x80u + i * 4u, mem_read32(ctx, held + HELD_MATRIX + i * 4u));
    }
    for (uint32_t i = 0; i < 3u; i++) {
        mem_write32(ctx, model + 0x74u + i * 4u, mem_read32(ctx, held + HELD_SCALE + i * 4u));
    }
    mem_write32(ctx, model + 0x164u, mem_read32(ctx, model + 0x164u) | 0x40000000u);
    mem_write32(ctx, model + 0x134u, 0x3F800000u);
    ctx->r[0] = model;
    GUEST(ALBW_FN_G3D_CALC);
    uint32_t shown_addr = coop_held_shown_addr(slot, kind);
    if (mem_read32(ctx, shown_addr) != 1u) {
        ctx->r[0] = model;
        ctx->r[1] = 1u;
        ctx->r[2] = 0u;
        GUEST(ALBW_FN_G3D_MESH);
        ctx->r[0] = model;
        ctx->r[1] = 1u;
        ctx->r[2] = 0u;
        GUEST(ALBW_FN_G3D_LIST);
        mem_write32(ctx, shown_addr, 1u);
    }
    mem_write16(ctx, held + HELD_STATUS, 1u);
}

/* one other Link: built when first seen, posed as he was sent, shown or
   hidden */
static void coop_slot(Context *ctx, uint32_t slot, uint32_t player, uint32_t body, uint32_t ret) {
    uint32_t index = (slot - COOP_SLOT_BASE) / COOP_SLOT_SIZE;
    if (index < COOP_SLOTS) {
        uint32_t addr = COOP_SLOT_CALLS + index * 4u;
        mem_write32(ctx, addr, mem_read32(ctx, addr) + 1u);
    }
    uint32_t model = mem_read32(ctx, slot + SLOT_MODEL);
    uint32_t handle = mem_read32(ctx, player + ALBW_OFF_PLAYER_HANDLE);
    if (model && (!coop_heap(model) || mem_read32(ctx, model) != ALBW_BODY_VTABLE || mem_read32(ctx, slot + SLOT_OWNER) != player || mem_read32(ctx, slot + SLOT_HANDLE) != handle || mem_read32(ctx, slot + SLOT_BODY) != body)) {
        /* the scene, and the heap the model was in, went with the old
           Player: forgotten, never touched */
        mem_write32(ctx, slot + SLOT_MODEL, 0u);
        mem_write32(ctx, slot + SLOT_STATUS, 4u);
        mem_write32(ctx, coop_slot_shown_addr(slot), 0xFFu);
        coop_held_forget(ctx, slot);
        coop_held_heap_reset(ctx, ret);
        if (ctx->exit) {
            return;
        }
        model = 0u;
    }
    int shown = mem_read32(ctx, slot + SLOT_ENABLED) == 1u;
    if (shown) {
        uint32_t lease = mem_read32(ctx, slot + SLOT_LEASE);
        shown = lease != 0u;
        if (shown) {
            mem_write32(ctx, slot + SLOT_LEASE, lease - 1u);
        }
    }
    if (shown) {
        uint32_t game = mem_read32(ctx, ALBW_PTR_GAME_MGR);
        shown = coop_heap(game) && mem_read8(ctx, game + ALBW_OFF_GAME_COURSE) == mem_read32(ctx, slot + SLOT_COURSE)
                && mem_read32(ctx, game + ALBW_OFF_GAME_STAGE) == mem_read32(ctx, slot + SLOT_STAGE)
                && mem_read8(ctx, game + ALBW_OFF_GAME_SCENE_REQUEST) == 0xFFu;
    }
    if (!shown) {
        coop_hide(ctx, slot, model, ret);
        return;
    }
    int just_built = 0;
    if (!model) {
        coop_held_forget(ctx, slot);
        coop_held_heap_reset(ctx, ret);
        if (ctx->exit) {
            return;
        }
        /* The EUR player's 0x24000-byte scene heap fits one extra body.
           G3D dereferences a failed allocation inside BODY_NEW, before the
           caller can check its result. Never fall back to that heap here. */
        if (index == 1u) {
            uint32_t heap = coop_heap_init(ctx, COOP_SECOND_BODY_BLOCK, COOP_SECOND_BODY_SIZE,
                0x100u, 0x53455246u, 0x59444243u, COOP_SECOND_BODY_HEAP, ret);
            if (!heap || ctx->exit) {
                mem_write32(ctx, slot + SLOT_STATUS, 3u);
                return;
            }
            uint32_t block = mem_read32(ctx, COOP_SECOND_BODY_BLOCK);
            coop_scrub_range(ctx, block + 0x100u, block + COOP_SECOND_BODY_SIZE);
            coop_heap_clear_and_free(ctx, block, COOP_SECOND_BODY_SIZE, 0x100u, heap, ret);
            if (ctx->exit) {
                return;
            }
            uint32_t heaps = mem_read32(ctx, ALBW_PTR_HEAPS);
            ctx->r[0] = heaps;
            ctx->r[1] = heap;
            GUEST(ALBW_FN_SET_HEAP);
            uint32_t previous = ctx->r[0];
            coop_build(ctx, slot, player, body, ret);
            if (ctx->exit) {
                return;
            }
            ctx->r[0] = heaps;
            ctx->r[1] = previous;
            GUEST(ALBW_FN_SET_HEAP);
        } else {
            coop_build(ctx, slot, player, body, ret);
        }
        if (ctx->exit) {
            return;
        }
        model = mem_read32(ctx, slot + SLOT_MODEL);
        if (!model) {
            return;
        }
        just_built = 1;
        if (index < COOP_SLOTS) {
            mem_write32(ctx, COOP_SLOT_ANIM_APPLIED_BASE + (index * 2u) * 4u, 0u);
            mem_write32(ctx, COOP_SLOT_ANIM_APPLIED_BASE + (index * 2u + 1u) * 4u, 0u);
        }
    }

    int triggered[2] = {0, 0};
    int stop_triggered[2] = {0, 0};
    uint32_t want_fade[2] = {0u, 0u};
    for (uint32_t k = 0; k < 2u; k++) {
        uint32_t entry = model + 0x3Cu + k * 0x20u;
        mem_write32(ctx, entry + 0x1Cu, 0u);
        uint16_t want = mem_read16(ctx, slot + SLOT_ANIMATIONS + k * 2u);
        uint16_t cur = mem_read16(ctx, entry + 0x16u);
        uint32_t seq_addr = COOP_SLOT_ANIM_SEQ_BASE + (index * 2u + k) * 4u;
        uint32_t app_addr = COOP_SLOT_ANIM_APPLIED_BASE + (index * 2u + k) * 4u;
        uint32_t want_seq = (index < COOP_SLOTS) ? mem_read32(ctx, seq_addr) : 0u;
        uint32_t app_seq = (index < COOP_SLOTS) ? mem_read32(ctx, app_addr) : 0u;
        uint32_t fade = mem_read16(ctx, slot + SLOT_TRANSITIONS + k * 2u);
        want_fade[k] = fade;
        if (want < 0xB0u || want == 0xFFFFu) {
            mem_write16(ctx, entry + 0x14u, want);
            if (want != cur || (index < COOP_SLOTS && want_seq != app_seq)) {
                triggered[k] = 1;
                if (index < COOP_SLOTS) {
                    mem_write32(ctx, app_addr, want_seq);
                }
                mem_write32(ctx, entry + 0x08u, fade);
                mem_write8(ctx, entry + 0x05u, (want == cur && want < 0xB0u) ? 1u : 0u);
                mem_write8(ctx, entry + 0x06u, 1u);
                stop_triggered[k] = (want == 0xFFFFu && cur != 0xFFFFu);
            } else {
                mem_write8(ctx, entry + 0x05u, 0u);
                mem_write8(ctx, entry + 0x06u, 0u);
            }
        }
    }
    (void)just_built;
    ctx->r[0] = model;
    GUEST(ALBW_FN_BODY_SELECT);

    /* the tunic: a frame of the game's own texture, or a dye */
    float frame = (float)coop_dress(ctx, model, mem_read32(ctx, slot + SLOT_COLOUR), body);
    ctx->r[0] = model;
    memcpy(&ctx->vfp[0], &frame, sizeof(frame));
    GUEST(ALBW_FN_BODY_COLOUR);

    int visual = mem_read32(ctx, slot + SLOT_VISUAL) == 1u;
    int prep0 = 0, prep1 = 0;
    if (visual) {
        prep0 = coop_phase_prepare(ctx, mem_read32(ctx, model + 0x4Cu), slot + SLOT_LAYERS, triggered[0]);
        prep1 = coop_phase_prepare(ctx, mem_read32(ctx, model + 0x6Cu), slot + SLOT_LAYERS + 0x14u, triggered[1]);
    }

    /* where he stands and how he turns, the fifth argument on the stack */
    uint32_t stack = ctx->r[13];
    uint32_t place = (stack - 8u) & ~7u;
    mem_write32(ctx, place, slot + SLOT_ZERO);
    ctx->r[13] = place;
    ctx->r[0] = model;
    ctx->r[1] = slot + SLOT_SCALE;
    ctx->r[2] = mem_read32(ctx, slot + SLOT_YAW);
    ctx->r[3] = slot + SLOT_POSITION;
    GUEST(ALBW_FN_BODY_PLACE);
    ctx->r[13] = stack;

    /* honor custom fade-out duration when stopping the upper layer instead of fixed 10f */
    for (uint32_t k = 0; k < 2u; k++) {
        if (stop_triggered[k] && want_fade[k] > 0u && want_fade[k] <= 60u && want_fade[k] != 10u) {
            uint32_t anim = mem_read32(ctx, model + 0x4Cu + k * 0x20u);
            if (coop_heap(anim)) {
                float step = 1.0f / (float)want_fade[k];
                float w = 1.0f - step;
                if (w < 0.0f) {
                    w = 0.0f;
                }
                uint32_t step_bits = 0u, w_bits = 0u;
                memcpy(&step_bits, &step, sizeof(step_bits));
                memcpy(&w_bits, &w, sizeof(w_bits));
                mem_write32(ctx, anim + 0x78u, want_fade[k]);
                mem_write32(ctx, anim + 0x8Cu, step_bits);
                mem_write32(ctx, anim + 0x88u, w_bits);
            }
        }
    }

    if (visual) {
        /* his gear, then the very transform his model had, jumps and
           landings in it */
        uint32_t gear = slot + SLOT_GEAR;
        ctx->r[0] = model;
        ctx->r[1] = mem_read32(ctx, gear);
        ctx->r[2] = mem_read32(ctx, gear + 4u);
        GUEST(ALBW_FN_BODY_SWORD);
        ctx->r[0] = model;
        ctx->r[1] = mem_read32(ctx, gear + 12u);
        ctx->r[2] = mem_read32(ctx, gear + 8u);
        GUEST(ALBW_FN_BODY_SHIELD);
        ctx->r[0] = model;
        ctx->r[1] = mem_read32(ctx, gear + 16u);
        GUEST(ALBW_FN_BODY_GLOVES);
        ctx->r[0] = model;
        ctx->r[1] = mem_read32(ctx, gear + 20u);
        GUEST(ALBW_FN_BODY_BOOTS);
        uint32_t root = mem_read32(ctx, model + 0x10u);
        if (coop_heap(root)) {
            for (uint32_t i = 0; i < 12u; i++) {
                mem_write32(ctx, root + 0x80u + i * 4u, mem_read32(ctx, slot + SLOT_MATRIX + i * 4u));
            }
            for (uint32_t i = 0; i < 3u; i++) {
                mem_write32(ctx, root + 0x74u + i * 4u, mem_read32(ctx, slot + SLOT_FINAL_SCALE + i * 4u));
            }
            mem_write32(ctx, root + 0x164u, mem_read32(ctx, root + 0x164u) | 0x40000000u);
            mem_write32(ctx, slot + SLOT_APPLIED, mem_read32(ctx, slot + SLOT_SEQUENCE));
            coop_phase(ctx, mem_read32(ctx, model + 0x4Cu), slot + SLOT_LAYERS, root, prep0, ret);
            if (ctx->exit) {
                return;
            }
            coop_phase(ctx, mem_read32(ctx, model + 0x6Cu), slot + SLOT_LAYERS + 0x14u, root, prep1, ret);
            if (ctx->exit) {
                return;
            }
        }
    }

    ctx->r[0] = model;
    GUEST(ALBW_FN_BODY_CALC);
    uint32_t shown_addr = coop_slot_shown_addr(slot);
    if (mem_read32(ctx, shown_addr) != 1u) {
        ctx->r[0] = model;
        ctx->r[1] = 1u;
        GUEST(ALBW_FN_BODY_SHOW);
        mem_write32(ctx, shown_addr, 1u);
    }
    mem_write32(ctx, slot + SLOT_STATUS, 1u);

    for (uint32_t kind = 0; kind < 2u; kind++) {
        if (visual) {
            coop_held(ctx, slot, kind, player, body, ret);
        } else {
            coop_held_hide(ctx, slot, kind, coop_held_at(slot, kind), 2u, ret);
        }
        if (ctx->exit) {
            return;
        }
    }
}

/* keeps the local Link's tunic in sync every frame even when settings change
   live, regardless of dye readiness or whether any peer slot is active */
static void coop_local_tunic(Context *ctx, uint32_t body, uint32_t ret) {
    uint32_t look = mem_read32(ctx, COOP_LOCAL_COLOUR);
    uint32_t animation = mem_read32(ctx, body + ALBW_OFF_BODY_TUNIC);
    uint32_t state = coop_heap(animation) ? mem_read32(ctx, animation + 0x14u) : 0u;
    uint32_t before = coop_heap(state) ? mem_read32(ctx, state + 4u) : 0u;
    uint32_t frame = coop_dress(ctx, body, look, body);
    uint32_t after = coop_heap(state) ? mem_read32(ctx, state + 4u) : 0u;
    uint32_t prev_body = mem_read32(ctx, COOP_LOCAL_APPLIED_BODY);
    uint32_t prev_look = mem_read32(ctx, COOP_LOCAL_APPLIED_LOOK);
    int res_changed = after != before;
    int target_changed = prev_body != body || prev_look != look;
    int dirty = coop_heap(state) && mem_read8(ctx, state + 0x26u) != 0u;

    if (look < 3u + COOP_DYES_MOST) {
        int dye_applied = look < 3u || res_changed || coop_dyed(ctx, after);
        if (target_changed || res_changed || dirty) {
            float shown = (float)frame;
            ctx->r[0] = body;
            memcpy(&ctx->vfp[0], &shown, sizeof(shown));
            GUEST(ALBW_FN_BODY_COLOUR);
            if (ctx->exit) {
                return;
            }
        }
        mem_write32(ctx, COOP_LOCAL_APPLIED_BODY, body);
        if (dye_applied) {
            mem_write32(ctx, COOP_LOCAL_APPLIED_LOOK, look);
        }
    } else {
        if (res_changed || dirty) {
            float shown = (float)frame;
            ctx->r[0] = body;
            memcpy(&ctx->vfp[0], &shown, sizeof(shown));
            GUEST(ALBW_FN_BODY_COLOUR);
            if (ctx->exit) {
                return;
            }
        }
        mem_write32(ctx, COOP_LOCAL_APPLIED_BODY, body);
        mem_write32(ctx, COOP_LOCAL_APPLIED_LOOK, look);
    }
}

static int coop_efx_readable_ptr(uint32_t p) {
    return (p >= 0x00100000u && p < 0x007B0000u - 64u) || (p >= ALBW_HEAP_MIN && p < ALBW_HEAP_MAX - 64u);
}

static uint32_t coop_efx_read_cstr(Context *ctx, uint32_t ptr, char *out, uint32_t cap) {
    if (!cap) {
        return 0u;
    }
    out[0] = '\0';
    if (!coop_efx_readable_ptr(ptr)) {
        return 0u;
    }
    uint32_t len = 0u;
    while (len + 1u < cap) {
        uint8_t ch = mem_read8(ctx, ptr + len);
        out[len] = (char)ch;
        if (ch == 0u) {
            return len;
        }
        len++;
    }
    out[cap - 1u] = '\0';
    return 0u;
}

static int coop_efx_is_ident(const char *s, uint32_t max_len) {
    if (!((s[0] >= 'A' && s[0] <= 'Z') || (s[0] >= 'a' && s[0] <= 'z'))) {
        return 0;
    }
    for (uint32_t i = 1u; s[i] != '\0'; i++) {
        char c = s[i];
        int ok = (c >= 'A' && c <= 'Z') || (c >= 'a' && c <= 'z') || (c >= '0' && c <= '9') || c == '_' || c == '-';
        if (!ok || i + 1u >= max_len) {
            return 0;
        }
    }
    return 1;
}

static int coop_efx_is_global_player_bank(const char *bname) {
    return strcmp(bname, "Player") == 0
        || strcmp(bname, "PlayerObject") == 0
        || strcmp(bname, "PlayerHSObj") == 0
        || strcmp(bname, "Player_State") == 0
        || strcmp(bname, "CommonUser") == 0;
}

static uint32_t coop_efx_bank_addr(uint32_t block, uint32_t kind) {
    return block + EFX_OFF_BANK_STATE + kind * 8u;
}

static uint32_t coop_efx_parser_addr(uint32_t block, uint32_t kind) {
    return block + EFX_OFF_BANK_STATE + kind * 8u + 4u;
}

static uint32_t coop_efx_desc_addr(uint32_t block, uint32_t kind) {
    return block + EFX_OFF_DESC_BASE + kind * EFX_DESC_SIZE;
}

static int coop_efx_block_valid(Context *ctx, uint32_t block) {
    return coop_heap(block) && mem_read32(ctx, block) == 0x53455246u && mem_read32(ctx, block + 4u) == 0x58464543u;
}

static void coop_efx_copy_mem(Context *ctx, uint32_t dst, uint32_t src, uint32_t len) {
    uint32_t i = 0u;
    for (; i + 4u <= len; i += 4u) {
        mem_write32(ctx, dst + i, mem_read32(ctx, src + i));
    }
    for (; i < len; i++) {
        mem_write8(ctx, dst + i, mem_read8(ctx, src + i));
    }
}

static void coop_efx_clear_actives(Context *ctx, uint32_t block) {
    for (uint32_t i = 0u; i < COOP_EFX_MAX_ACTIVE; i++) {
        uint32_t at = block + EFX_OFF_ACTIVES + i * EFX_ACT_SIZE;
        for (uint32_t o = 0u; o < EFX_ACT_SIZE; o += 4u) {
            mem_write32(ctx, at + o, 0u);
        }
    }
    mem_write32(ctx, COOP_EFX_ACTIVE_CNT, 0u);
}

static void coop_efx_clear_ring(Context *ctx, uint32_t block) {
    mem_write32(ctx, COOP_EFX_RING_HEAD, 0u);
    if (!coop_efx_block_valid(ctx, block)) {
        return;
    }
    mem_write32(ctx, block + EFX_HDR_IN_COOP_SPAWN, 0u);
    mem_write32(ctx, block + EFX_HDR_SND_REPLAYING, 0u);
    mem_write32(ctx, block + EFX_HDR_SND_PLAY_DONE, mem_read32(ctx, block + EFX_HDR_SND_PLAY_HEAD));
    for (uint32_t i = 0u; i < COOP_EFX_RING_CAP; i++) {
        mem_write32(ctx, block + EFX_OFF_RING + i * EFX_RING_STRIDE + EFX_RING_SEQ, 0u);
    }
}

static uint32_t coop_efx_find_tx(Context *ctx, uint32_t tx, uint32_t count, uint32_t uid) {
    for (uint32_t i = 0u; i < count; i++) {
        uint32_t rec = tx + EFX_TX_HDR_SIZE + i * EFX_REC_SIZE;
        if (mem_read32(ctx, rec + EFX_REC_UID) == uid) {
            return rec;
        }
    }
    return 0u;
}

static int coop_efx_instance_alive(Context *ctx, uint32_t bank, uint32_t inst, uint32_t gen) {
    if (!coop_heap(inst) || !coop_heap(bank)) {
        return 0;
    }
    if (mem_read32(ctx, inst + 0x18u) != bank || mem_read32(ctx, inst + 0x1Cu) != gen) {
        return 0;
    }
    if ((mem_read32(ctx, inst + 0x3Cu) & 8u) != 0u) {
        return 0;
    }
    uint32_t core = mem_read32(ctx, inst + 0x20u);
    uint32_t cgen = mem_read32(ctx, inst + 0x24u);
    if (!coop_heap(core) || mem_read32(ctx, core + 0x0Cu) != cgen) {
        return 0;
    }
    int32_t cnt = (int32_t)mem_read32(ctx, core + 4u);
    return cnt > 0;
}

static void coop_efx_apply_matrix(Context *ctx, uint32_t inst, uint32_t mat_addr, uint32_t ret) {
    uint32_t core = mem_read32(ctx, inst + 0x20u);
    if (!coop_heap(core)) {
        return;
    }
    uint32_t flags = mem_read32(ctx, inst + 0x3Cu);
    mem_write32(ctx, inst + 0x3Cu, flags & ~1u);
    ctx->r[0] = core;
    ctx->r[1] = mat_addr;
    GUEST(ALBW_FN_EFLK_SET_MATRIX);
}

static void coop_efx_retire_all(Context *ctx, uint32_t ret, int detach) {
    uint32_t block = mem_read32(ctx, COOP_EFX_HEAP_BLOCK);
    if (!coop_efx_block_valid(ctx, block)) {
        mem_write32(ctx, COOP_EFX_BANK0, 0u);
        mem_write32(ctx, COOP_EFX_BANK0 + 4u, 0u);
        mem_write32(ctx, COOP_EFX_PARSER0, 0u);
        mem_write32(ctx, COOP_EFX_PARSER0 + 4u, 0u);
        mem_write32(ctx, COOP_EFX_MGR_PRIVATE, 0u);
        mem_write32(ctx, COOP_EFX_MGR_SRC, 0u);
        mem_write32(ctx, COOP_EFX_ACTIVE_CNT, 0u);
        mem_write32(ctx, COOP_EFX_HEAP, 0u);
        mem_write32(ctx, COOP_EFX_BANK_STATUS, 0u);
        if (detach) {
            mem_write32(ctx, COOP_EFX_RETIRED, 1u);
            mem_write32(ctx, COOP_EFX_RETIRED_HB, mem_read32(ctx, ALBW_SCRATCH_HEARTBEAT));
        }
        return;
    }
    uint32_t heap = mem_read32(ctx, COOP_EFX_HEAP);
    uint32_t heaps = mem_read32(ctx, ALBW_PTR_HEAPS);
    uint32_t prev_heap = 0u;
    int switched = 0;
    if (heap >= block + EFX_OFF_HEAP_START && heap < block + COOP_EFX_HEAP_SIZE && mem_read32(ctx, heap) == ALBW_EXP_HEAP_VTABLE && coop_heap(heaps)) {
        ctx->r[0] = heaps;
        ctx->r[1] = heap;
        GUEST(ALBW_FN_SET_HEAP);
        prev_heap = ctx->r[0];
        switched = 1;
    }
    for (uint32_t k = 0u; k < COOP_EFX_BANKS; k++) {
        uint32_t bank = mem_read32(ctx, coop_efx_bank_addr(block, k));
        if (coop_heap(bank)) {
            ctx->r[0] = bank;
            GUEST(ALBW_FN_EFLK_KILL_BANK);
            if (detach) {
                ctx->r[0] = bank;
                GUEST(ALBW_FN_EFLK_DETACH_BANK);
            }
        }
    }
    coop_efx_clear_actives(ctx, block);
    if (detach) {
        for (uint32_t k = 0u; k < COOP_EFX_BANKS; k++) {
            mem_write32(ctx, coop_efx_bank_addr(block, k), 0u);
            mem_write32(ctx, coop_efx_parser_addr(block, k), 0u);
        }
        mem_write32(ctx, COOP_EFX_BANK0, 0u);
        mem_write32(ctx, COOP_EFX_BANK0 + 4u, 0u);
        mem_write32(ctx, COOP_EFX_PARSER0, 0u);
        mem_write32(ctx, COOP_EFX_PARSER0 + 4u, 0u);
        mem_write32(ctx, COOP_EFX_MGR_PRIVATE, 0u);
        mem_write32(ctx, COOP_EFX_MGR_SRC, 0u);
        mem_write32(ctx, block + EFX_HDR_IN_COOP_SPAWN, 0u);
        mem_write32(ctx, block + EFX_HDR_SND_REPLAYING, 0u);
        coop_heap_clear_and_free(ctx, block, COOP_EFX_HEAP_SIZE, EFX_OFF_HEAP_START, heap, ret);
        mem_write32(ctx, COOP_EFX_HEAP, 0u);
        mem_write32(ctx, COOP_EFX_BANK_STATUS, 0u);
        mem_write32(ctx, COOP_EFX_RETIRED, 1u);
        mem_write32(ctx, COOP_EFX_RETIRED_HB, mem_read32(ctx, ALBW_SCRATCH_HEARTBEAT));
    }
    if (switched && !ctx->exit) {
        ctx->r[0] = heaps;
        ctx->r[1] = prev_heap;
        GUEST(ALBW_FN_SET_HEAP);
    }
}

static uint32_t coop_efx_prepare_bank(Context *ctx, uint32_t block, uint32_t efx_heap, uint32_t kind, uint32_t seed_mat, uint32_t ret) {
    if (kind >= COOP_EFX_BANKS) {
        return 0u;
    }
    uint32_t info = block + EFX_OFF_BANK_INFO + kind * EFX_INFO_SIZE;
    if (mem_read32(ctx, info + EFX_INFO_READY) != 1u) {
        return 0u;
    }
    uint32_t mgr_src = mem_read32(ctx, info + EFX_INFO_MGR_SRC);
    if (!coop_heap(mgr_src)) {
        return 0u;
    }
    uint32_t existing = mem_read32(ctx, coop_efx_bank_addr(block, kind));
    if (coop_heap(existing) && mem_read32(ctx, COOP_EFX_MGR_SRC) == mgr_src) {
        return existing;
    }
    uint32_t priv = mem_read32(ctx, COOP_EFX_MGR_PRIVATE);
    if (!priv || mem_read32(ctx, COOP_EFX_MGR_SRC) != mgr_src) {
        priv = block + EFX_OFF_MGR;
        coop_efx_copy_mem(ctx, priv, mgr_src, 0x40u);
        mem_write32(ctx, priv + 0x04u, priv + 4u);
        mem_write32(ctx, priv + 0x08u, priv + 4u);
        mem_write32(ctx, priv + 0x0Cu, 0u);
        mem_write32(ctx, priv + 0x10u, 0u);
        mem_write32(ctx, priv + 0x1Cu, 0u);
        mem_write32(ctx, priv + 0x38u, 0u);
        uint32_t vt = block + EFX_OFF_VTABLE;
        mem_write32(ctx, vt, vt + 4u);
        for (uint32_t i = 0u; i < 8u; i++) {
            mem_write32(ctx, vt + 4u + i * 4u, ALBW_FN_EFLK_NOOP);
        }
        mem_write32(ctx, COOP_EFX_MGR_PRIVATE, priv);
        mem_write32(ctx, COOP_EFX_MGR_SRC, mgr_src);
    }

    uint32_t base = coop_efx_desc_addr(block, kind);
    uint32_t init_mat = base + EFX_DESC_MAT;
    uint32_t init_scale = base + EFX_DESC_SCALE;
    coop_efx_copy_mem(ctx, base + EFX_DESC_NAME, info + EFX_INFO_NAME, 32u);
    mem_write8(ctx, base + EFX_DESC_NAME + 31u, 0u);
    if (seed_mat) {
        coop_efx_copy_mem(ctx, init_mat, seed_mat, 48u);
    } else {
        static const float id[12] = { 1.f, 0.f, 0.f, 0.f, 0.f, 1.f, 0.f, 0.f, 0.f, 0.f, 1.f, 0.f };
        for (uint32_t i = 0u; i < 12u; i++) {
            uint32_t w;
            memcpy(&w, &id[i], 4u);
            mem_write32(ctx, init_mat + i * 4u, w);
        }
    }
    uint32_t one;
    float one_f = 1.0f;
    memcpy(&one, &one_f, 4u);
    for (uint32_t i = 0u; i < 3u; i++) {
        mem_write32(ctx, init_scale + i * 4u, one);
    }
    mem_write32(ctx, base + 0x00u, base + EFX_DESC_NAME);
    mem_write32(ctx, base + 0x04u, block + EFX_OFF_VTABLE);
    mem_write32(ctx, base + 0x08u, init_mat);
    mem_write32(ctx, base + 0x0Cu, 0u);
    mem_write32(ctx, base + 0x10u, init_scale);
    mem_write32(ctx, base + 0x14u, 0u);

    ctx->r[0] = priv;
    ctx->r[1] = base;
    ctx->r[2] = efx_heap;
    coop_invoke(ctx, ALBW_FN_EFLK_CREATE_BANK, ret);
    if (ctx->exit) {
        mem_write32(ctx, COOP_EFX_BANK_STATUS, 0xE600u | kind);
        return 0u;
    }
    uint32_t bank = ctx->r[0];
    if (bank < block + EFX_OFF_HEAP_START || bank > block + COOP_EFX_HEAP_SIZE - 0x5Cu) {
        mem_write32(ctx, COOP_EFX_BANK_STATUS, 0xE100u | kind);
        return 0u;
    }
    uint32_t priv_wrapper = mem_read32(ctx, bank + 0x0Cu);
    uint32_t priv_parser = coop_heap(priv_wrapper) ? mem_read32(ctx, priv_wrapper + 0x0Cu) : 0u;
    if (priv_wrapper < block + EFX_OFF_HEAP_START || priv_wrapper > block + COOP_EFX_HEAP_SIZE - 0x34u
        || priv_parser < block + EFX_OFF_HEAP_START || priv_parser > block + COOP_EFX_HEAP_SIZE - 0x34u) {
        mem_write32(ctx, COOP_EFX_BANK_STATUS, 0xE200u | kind);
        return 0u;
    }
    coop_efx_copy_mem(ctx, priv_wrapper + 0x20u, info + EFX_INFO_CONTEXT, 12u);

    uint32_t raw_size = mem_read32(ctx, info + EFX_INFO_RAW_SIZE);
    uint32_t hdr_va = mem_read32(ctx, info + EFX_INFO_HDR_VA);
    if (raw_size >= 28u && raw_size <= 0x40000u && coop_heap(hdr_va)) {
        uint32_t particles = mem_read32(ctx, info + EFX_INFO_COUNTS + 4u);
        uint32_t aux = mem_read32(ctx, info + EFX_INFO_COUNTS + 8u);
        uint32_t names = mem_read32(ctx, info + EFX_INFO_COUNTS + 12u);
        uint32_t strings = mem_read32(ctx, info + EFX_INFO_COUNTS + 20u);
        uint32_t selectors = mem_read32(ctx, info + EFX_INFO_COUNTS + 24u);
        if (particles > 512u || aux > 512u || names > 512u || selectors > 64u || strings < 28u || strings >= raw_size) {
            mem_write32(ctx, COOP_EFX_BANK_STATUS, 0xE300u | kind);
            return 0u;
        }
        ctx->r[0] = raw_size;
        ctx->r[1] = efx_heap;
        ctx->r[2] = 4u;
        GUEST_OR(ALBW_FN_EXP_HEAP_ALLOC, 0u);
        uint32_t copy = ctx->r[0];
        if (copy < block + EFX_OFF_HEAP_START || copy > block + COOP_EFX_HEAP_SIZE - raw_size) {
            mem_write32(ctx, COOP_EFX_BANK_STATUS, 0xE400u | kind);
            return 0u;
        }
        coop_efx_copy_mem(ctx, copy, hdr_va, raw_size);
        uint32_t defs = copy + 28u;
        uint32_t binds = defs + particles * 104u;
        uint32_t ntbl = binds + particles * selectors * 4u;
        uint32_t extra = ntbl + names * 20u;
        uint32_t tml = extra + aux * 60u;
        if (tml - copy > raw_size) {
            mem_write32(ctx, COOP_EFX_BANK_STATUS, 0xE500u | kind);
            return 0u;
        }
        mem_write32(ctx, priv_parser + 0x00u, copy);
        mem_write32(ctx, priv_parser + 0x04u, copy);
        mem_write32(ctx, priv_parser + 0x08u, defs);
        mem_write32(ctx, priv_parser + 0x0Cu, binds);
        mem_write32(ctx, priv_parser + 0x10u, extra);
        mem_write32(ctx, priv_parser + 0x14u, ntbl);
        mem_write32(ctx, priv_parser + 0x18u, tml);
        mem_write32(ctx, priv_parser + 0x1Cu, copy + strings);
        ctx->r[0] = priv_parser;
        coop_invoke(ctx, ALBW_FN_EFLK_PARSE, ret);
        if (ctx->exit) {
            mem_write32(ctx, COOP_EFX_BANK_STATUS, 0xE700u | kind);
            return 0u;
        }
    } else {
        coop_efx_copy_mem(ctx, priv_parser, info + EFX_INFO_PREFIX, 0x20u);
    }
    ctx->r[0] = bank;
    ctx->r[1] = efx_heap;
    coop_invoke(ctx, ALBW_FN_EFLK_PREPARE_BANK, ret);
    if (ctx->exit) {
        mem_write32(ctx, COOP_EFX_BANK_STATUS, 0xE800u | kind);
        return 0u;
    }
    mem_write32(ctx, coop_efx_bank_addr(block, kind), bank);
    mem_write32(ctx, coop_efx_parser_addr(block, kind), priv_parser);
    if (kind < 2u) {
        mem_write32(ctx, COOP_EFX_BANK0 + kind * 4u, bank);
        mem_write32(ctx, COOP_EFX_PARSER0 + kind * 4u, priv_parser);
    }
    return bank;
}

static void coop_efx_drain_sounds(Context *ctx, uint32_t player, uint32_t ret) {
    uint32_t block = mem_read32(ctx, COOP_EFX_HEAP_BLOCK);
    if (!coop_efx_block_valid(ctx, block) || !coop_heap(player)) {
        return;
    }
    mem_write32(ctx, block + EFX_HDR_SND_REPLAYING, 0u);
    uint32_t game = mem_read32(ctx, ALBW_PTR_GAME_MGR);
    if (!coop_heap(game) || mem_read8(ctx, game + ALBW_OFF_GAME_SCENE_REQUEST) != 0xFFu) {
        mem_write32(ctx, block + EFX_HDR_SND_PLAY_DONE, mem_read32(ctx, block + EFX_HDR_SND_PLAY_HEAD));
        return;
    }
    uint32_t head = mem_read32(ctx, block + EFX_HDR_SND_PLAY_HEAD);
    uint32_t done = mem_read32(ctx, block + EFX_HDR_SND_PLAY_DONE);
    if (head == done) {
        return;
    }
    if ((uint32_t)(head - done) > COOP_SND_PLAY_CAP) {
        done = head - COOP_SND_PLAY_CAP;
    }
    uint32_t budget_cnt = 0u;
    while (done != head && budget_cnt < 8u) {
        done++;
        if (!done) {
            done = 1u;
        }
        uint32_t slot = block + EFX_OFF_SND_PLAY + (done % COOP_SND_PLAY_CAP) * SND_PLAY_STRIDE;
        if (mem_read32(ctx, slot + SND_PLAY_SEQ) != done) {
            continue;
        }
        uint32_t scratch = block + EFX_OFF_SCRATCH;
        uint32_t pos_va = scratch + 0x10u;
        uint32_t cstr_va = scratch + 0x20u;
        coop_efx_copy_mem(ctx, pos_va, slot + SND_PLAY_POS, 12u);
        coop_efx_copy_mem(ctx, cstr_va, slot + SND_PLAY_NAME, 64u);
        mem_write8(ctx, cstr_va + 63u, 0u);
        if (mem_read8(ctx, cstr_va) == 0u) {
            continue;
        }
        mem_write32(ctx, scratch + 0x00u, ALBW_SOUND_VTABLE);
        mem_write32(ctx, scratch + 0x04u, cstr_va);
        mem_write32(ctx, block + EFX_HDR_SND_PLAY_DONE, done);
        mem_write32(ctx, block + EFX_HDR_SND_REPLAYING, 1u);
        ctx->r[0] = player;
        ctx->r[1] = scratch;
        ctx->r[2] = pos_va;
        ctx->r[3] = 0u;
        coop_invoke(ctx, ALBW_FN_PLAY_SOUND, ret);
        mem_write32(ctx, block + EFX_HDR_SND_REPLAYING, 0u);
        if (ctx->exit) {
            return;
        }
        mem_write32(ctx, block + EFX_HDR_SND_PLAYED, mem_read32(ctx, block + EFX_HDR_SND_PLAYED) + 1u);
        budget_cnt++;
    }
    mem_write32(ctx, block + EFX_HDR_SND_PLAY_DONE, done);
}

static void coop_efx_frame(Context *ctx, uint32_t hb, uint32_t ret) {
    if (mem_read32(ctx, COOP_EFX_RETIRED) != 0u) {
        if (hb == mem_read32(ctx, COOP_EFX_RETIRED_HB)) {
            return;
        }
        mem_write32(ctx, COOP_EFX_RETIRED, 0u);
    }
    uint32_t block = mem_read32(ctx, COOP_EFX_HEAP_BLOCK);
    if (!coop_efx_block_valid(ctx, block)) {
        return;
    }
    uint32_t game = mem_read32(ctx, ALBW_PTR_GAME_MGR);
    uint32_t scene_req = coop_heap(game) ? mem_read8(ctx, game + ALBW_OFF_GAME_SCENE_REQUEST) : 0xFFu;
    if (scene_req != 0xFFu) {
        coop_efx_retire_all(ctx, ret, 1);
        return;
    }
    uint32_t tx = mem_read32(ctx, COOP_EFX_TX);
    int tx_ok = tx >= block + EFX_OFF_TX_A && tx <= block + EFX_OFF_TX_B
        && mem_read32(ctx, tx + EFX_TX_ACTIVE) == 1u
        && coop_heap(game)
        && mem_read8(ctx, game + ALBW_OFF_GAME_COURSE) == mem_read32(ctx, tx + EFX_TX_COURSE)
        && mem_read32(ctx, game + ALBW_OFF_GAME_STAGE) == mem_read32(ctx, tx + EFX_TX_STAGE);
    if (!tx_ok) {
        coop_efx_retire_all(ctx, ret, 0);
        return;
    }
    uint32_t info0 = block + EFX_OFF_BANK_INFO;
    if (mem_read32(ctx, info0 + EFX_INFO_READY) == 1u) {
        uint32_t mgr_src = mem_read32(ctx, info0 + EFX_INFO_MGR_SRC);
        uint32_t old_mgr = mem_read32(ctx, COOP_EFX_MGR_SRC);
        if (old_mgr != 0u && old_mgr != mgr_src) {
            coop_efx_retire_all(ctx, ret, 1);
            if (ctx->exit) {
                return;
            }
            mem_write32(ctx, COOP_EFX_RETIRED, 0u);
        }
    }
    uint32_t count = mem_read32(ctx, tx + EFX_TX_COUNT);
    if (count > COOP_EFX_MAX_ACTIVE) {
        count = COOP_EFX_MAX_ACTIVE;
    }
    uint32_t heap = mem_read32(ctx, COOP_EFX_HEAP);
    int has_banks = 0;
    for (uint32_t k = 0u; k < COOP_EFX_BANKS; k++) {
        if (mem_read32(ctx, coop_efx_bank_addr(block, k)) != 0u) {
            has_banks = 1;
            break;
        }
    }
    if (!count && !has_banks && heap == 0u) {
        return;
    }
    heap = coop_heap_init(
        ctx, COOP_EFX_HEAP_BLOCK, COOP_EFX_HEAP_SIZE, EFX_OFF_HEAP_START,
        0x53455246u, 0x58464543u, COOP_EFX_HEAP, ret
    );
    if (!heap || ctx->exit) {
        return;
    }
    uint32_t heaps = mem_read32(ctx, ALBW_PTR_HEAPS);
    ctx->r[0] = heaps;
    ctx->r[1] = heap;
    GUEST(ALBW_FN_SET_HEAP);
    uint32_t prev_heap = ctx->r[0];

    /* retire slots no longer requested */
    for (uint32_t i = 0u; i < COOP_EFX_MAX_ACTIVE; i++) {
        uint32_t slot = block + EFX_OFF_ACTIVES + i * EFX_ACT_SIZE;
        uint32_t uid = mem_read32(ctx, slot + EFX_ACT_UID);
        uint32_t st = mem_read32(ctx, slot + EFX_ACT_STATUS);
        if (!uid || !st) {
            continue;
        }
        uint32_t rec = coop_efx_find_tx(ctx, tx, count, uid);
        if (!rec) {
            if (st == 1u) {
                uint32_t bank = mem_read32(ctx, slot + EFX_ACT_BANK);
                uint32_t inst = mem_read32(ctx, slot + EFX_ACT_HANDLE);
                uint32_t gen = mem_read32(ctx, slot + EFX_ACT_HANDLE + 4u);
                if (coop_heap(inst) && coop_heap(bank) && mem_read32(ctx, inst + 0x18u) == bank
                    && mem_read32(ctx, inst + 0x1Cu) == gen && (mem_read32(ctx, inst + 0x3Cu) & 8u) == 0u) {
                    ctx->r[0] = slot + EFX_ACT_HANDLE;
                    GUEST(ALBW_FN_EFLK_STOP);
                    if (ctx->exit) {
                        return;
                    }
                }
            }
            for (uint32_t o = 0u; o < EFX_ACT_SIZE; o += 4u) {
                mem_write32(ctx, slot + o, 0u);
            }
        } else if (st == 1u) {
            uint32_t bank = mem_read32(ctx, slot + EFX_ACT_BANK);
            uint32_t inst = mem_read32(ctx, slot + EFX_ACT_HANDLE);
            uint32_t gen = mem_read32(ctx, slot + EFX_ACT_HANDLE + 4u);
            if (!coop_efx_instance_alive(ctx, bank, inst, gen)) {
                if (coop_heap(inst) && mem_read32(ctx, inst + 0x18u) == bank
                    && mem_read32(ctx, inst + 0x1Cu) == gen && (mem_read32(ctx, inst + 0x3Cu) & 8u) == 0u) {
                    ctx->r[0] = slot + EFX_ACT_HANDLE;
                    GUEST(ALBW_FN_EFLK_STOP);
                    if (ctx->exit) {
                        return;
                    }
                }
                mem_write32(ctx, slot + EFX_ACT_STATUS, 2u);
            }
        }
    }

    /* spawn requested entries not yet active */
    uint32_t bank_err = 0u;
    for (uint32_t i = 0u; i < count; i++) {
        uint32_t rec = tx + EFX_TX_HDR_SIZE + i * EFX_REC_SIZE;
        uint32_t uid = mem_read32(ctx, rec + EFX_REC_UID);
        if (!uid) {
            continue;
        }
        int found = 0;
        for (uint32_t s = 0u; s < COOP_EFX_MAX_ACTIVE; s++) {
            uint32_t slot = block + EFX_OFF_ACTIVES + s * EFX_ACT_SIZE;
            if (mem_read32(ctx, slot + EFX_ACT_UID) == uid) {
                found = 1;
                break;
            }
        }
        if (found) {
            continue;
        }
        uint32_t dst_slot = 0u;
        for (uint32_t s = 0u; s < COOP_EFX_MAX_ACTIVE; s++) {
            uint32_t slot = block + EFX_OFF_ACTIVES + s * EFX_ACT_SIZE;
            if (mem_read32(ctx, slot + EFX_ACT_UID) == 0u) {
                dst_slot = slot;
                break;
            }
        }
        if (!dst_slot) {
            continue;
        }
        uint32_t kind = mem_read32(ctx, rec + EFX_REC_KIND);
        uint32_t bank = coop_efx_prepare_bank(ctx, block, heap, kind, rec + EFX_REC_MATRIX, ret);
        if (ctx->exit) {
            return;
        }
        if (!coop_heap(bank)) {
            uint32_t err = mem_read32(ctx, COOP_EFX_BANK_STATUS) & 0xFF00u;
            if (err) {
                bank_err = err;
            }
            continue;
        }
        uint32_t base = coop_efx_desc_addr(block, kind);
        coop_efx_copy_mem(ctx, base + EFX_DESC_MAT, rec + EFX_REC_MATRIX, 48u);
        mem_write32(ctx, bank + 0x24u, mem_read32(ctx, rec + EFX_REC_SELECTORS));
        mem_write32(ctx, bank + 0x28u, mem_read32(ctx, rec + EFX_REC_SELECTORS + 4u));
        mem_write32(ctx, bank + 0x2Cu, mem_read32(ctx, rec + EFX_REC_SELECTORS + 8u));
        mem_write32(ctx, dst_slot + EFX_ACT_UID, uid);
        mem_write32(ctx, dst_slot + EFX_ACT_HANDLE, 0u);
        mem_write32(ctx, dst_slot + EFX_ACT_HANDLE + 4u, 0u);
        mem_write32(ctx, dst_slot + EFX_ACT_BANK, bank);
        mem_write32(ctx, dst_slot + EFX_ACT_KIND, kind);
        mem_write32(ctx, dst_slot + EFX_ACT_FLAGS, mem_read32(ctx, rec + EFX_REC_FLAGS));
        mem_write32(ctx, block + EFX_HDR_IN_COOP_SPAWN, 1u);
        ctx->r[0] = dst_slot + EFX_ACT_HANDLE;
        ctx->r[1] = bank;
        ctx->r[2] = rec + EFX_REC_NAME;
        coop_invoke(ctx, ALBW_FN_EFLK_CREATE, ret);
        mem_write32(ctx, block + EFX_HDR_IN_COOP_SPAWN, 0u);
        if (ctx->exit) {
            return;
        }
        uint32_t inst = mem_read32(ctx, dst_slot + EFX_ACT_HANDLE);
        uint32_t gen = mem_read32(ctx, dst_slot + EFX_ACT_HANDLE + 4u);
        if (coop_efx_instance_alive(ctx, bank, inst, gen)) {
            mem_write32(ctx, dst_slot + EFX_ACT_STATUS, 1u);
            coop_efx_apply_matrix(ctx, inst, rec + EFX_REC_MATRIX, ret);
            if (ctx->exit) {
                return;
            }
        } else {
            mem_write32(ctx, dst_slot + EFX_ACT_STATUS, 2u);
        }
    }

    for (uint32_t k = 0u; k < COOP_EFX_BANKS; k++) {
        uint32_t bank = mem_read32(ctx, coop_efx_bank_addr(block, k));
        if (coop_heap(bank)) {
            ctx->r[0] = bank;
            GUEST(ALBW_FN_EFLK_BANK_CALC);
        }
    }

    uint32_t running = 0u;
    for (uint32_t i = 0u; i < COOP_EFX_MAX_ACTIVE; i++) {
        uint32_t slot = block + EFX_OFF_ACTIVES + i * EFX_ACT_SIZE;
        uint32_t uid = mem_read32(ctx, slot + EFX_ACT_UID);
        if (!uid || mem_read32(ctx, slot + EFX_ACT_STATUS) != 1u) {
            continue;
        }
        uint32_t rec = coop_efx_find_tx(ctx, tx, count, uid);
        if (!rec) {
            continue;
        }
        uint32_t bank = mem_read32(ctx, slot + EFX_ACT_BANK);
        uint32_t inst = mem_read32(ctx, slot + EFX_ACT_HANDLE);
        uint32_t gen = mem_read32(ctx, slot + EFX_ACT_HANDLE + 4u);
        if (!coop_efx_instance_alive(ctx, bank, inst, gen)) {
            if (coop_heap(inst) && mem_read32(ctx, inst + 0x18u) == bank
                && mem_read32(ctx, inst + 0x1Cu) == gen && (mem_read32(ctx, inst + 0x3Cu) & 8u) == 0u) {
                ctx->r[0] = slot + EFX_ACT_HANDLE;
                GUEST(ALBW_FN_EFLK_STOP);
                if (ctx->exit) {
                    return;
                }
            }
            mem_write32(ctx, slot + EFX_ACT_STATUS, 2u);
            continue;
        }
        mem_write32(ctx, bank + 0x24u, mem_read32(ctx, rec + EFX_REC_SELECTORS));
        mem_write32(ctx, bank + 0x28u, mem_read32(ctx, rec + EFX_REC_SELECTORS + 4u));
        mem_write32(ctx, bank + 0x2Cu, mem_read32(ctx, rec + EFX_REC_SELECTORS + 8u));
        coop_efx_apply_matrix(ctx, inst, rec + EFX_REC_MATRIX, ret);
        if (ctx->exit) {
            return;
        }
        running++;
    }
    uint32_t prepared = 0u;
    for (uint32_t k = 0u; k < COOP_EFX_BANKS; k++) {
        if (mem_read32(ctx, coop_efx_bank_addr(block, k)) != 0u) {
            prepared++;
        }
    }
    mem_write32(ctx, COOP_EFX_ACTIVE_CNT, running);
    mem_write32(ctx, COOP_EFX_BANK_STATUS, (bank_err & 0xFF00u) | (prepared & 0xFFu));

    ctx->r[0] = heaps;
    ctx->r[1] = prev_heap;
    GUEST(ALBW_FN_SET_HEAP);
}

static void coop_efx_unload_guard(Context *ctx) {
    if (mem_read32(ctx, COOP_BASE) != COOP_MAGIC) {
        return;
    }
    uint32_t block = mem_read32(ctx, COOP_EFX_HEAP_BLOCK);
    uint32_t heap = mem_read32(ctx, COOP_EFX_HEAP);
    if (!heap || !coop_efx_block_valid(ctx, block) || !coop_routines_ready(ctx)) {
        coop_efx_clear_ring(ctx, block);
        return;
    }
    uint32_t saved[16];
    uint8_t thumb = ctx->thumb;
    int32_t budget = ctx->budget;
    memcpy(saved, ctx->r, sizeof(saved));
    ctx->budget = COOP_BUDGET;
    coop_efx_retire_all(ctx, saved[14], 1);
    coop_efx_clear_ring(ctx, block);
    if (ctx->exit) {
        return;
    }
    memcpy(ctx->r, saved, sizeof(saved));
    ctx->thumb = thumb;
    ctx->budget = budget;
}

/* every other Link, in the heap the player's own model was built in, which
   the game's constructors take as the thread's for the time */
static void coop_frame(Context *ctx, uint32_t player, uint32_t hb) {
    uint32_t body = mem_read32(ctx, player + ALBW_OFF_PLAYER_BODY);
    if (!coop_heap(body) || mem_read32(ctx, body) != ALBW_BODY_VTABLE) {
        return;
    }
    uint32_t saved[16];
    uint8_t thumb = ctx->thumb;
    int32_t budget = ctx->budget;
    memcpy(saved, ctx->r, sizeof(saved));
    uint32_t ret = saved[14];
    ctx->budget = COOP_BUDGET;

    uint32_t heaps = mem_read32(ctx, ALBW_PTR_HEAPS);
    ctx->r[0] = heaps;
    ctx->r[1] = mem_read32(ctx, body + 4u);
    GUEST(ALBW_FN_SET_HEAP);
    uint32_t previous = ctx->r[0];

    coop_local_tunic(ctx, body, ret);
    if (ctx->exit) {
        return;
    }

    uint32_t game = mem_read32(ctx, ALBW_PTR_GAME_MGR);
    if (coop_heap(game) && mem_read8(ctx, game + ALBW_OFF_GAME_SCENE_REQUEST) != 0xFFu) {
        coop_held_destroy_all(ctx, ret);
        if (!ctx->exit) {
            albw_item_teardown(ctx, ret);
        }
        if (ctx->exit) {
            return;
        }
    }

    int work = 0;
    for (uint32_t i = 0; i < COOP_SLOTS; i++) {
        uint32_t slot = COOP_SLOT_BASE + i * COOP_SLOT_SIZE;
        work |= mem_read32(ctx, slot + SLOT_ENABLED) == 1u || mem_read32(ctx, slot + SLOT_MODEL) != 0u;
    }
    if (work) {
        mem_write32(ctx, COOP_FRAME_CALLS, mem_read32(ctx, COOP_FRAME_CALLS) + 1u);
        for (uint32_t i = 0; i < COOP_SLOTS; i++) {
            coop_slot(ctx, COOP_SLOT_BASE + i * COOP_SLOT_SIZE, player, body, ret);
            if (ctx->exit) {
                return;
            }
        }
    }

    coop_efx_drain_sounds(ctx, player, ret);
    if (ctx->exit) {
        return;
    }

    coop_efx_frame(ctx, hb, ret);
    if (ctx->exit) {
        return;
    }

    uint32_t efx_blk = mem_read32(ctx, COOP_EFX_HEAP_BLOCK);
    int wall_snd_guard = coop_efx_block_valid(ctx, efx_blk);
    if (wall_snd_guard) {
        mem_write32(ctx, efx_blk + EFX_HDR_SND_REPLAYING, 1u);
    }
    albw_wall_frame(ctx, player, ret);
    if (wall_snd_guard) {
        mem_write32(ctx, efx_blk + EFX_HDR_SND_REPLAYING, 0u);
    }
    if (ctx->exit) {
        return;
    }

    albw_item_frame(ctx, player, ret);
    if (ctx->exit) {
        return;
    }

    ctx->r[0] = heaps;
    ctx->r[1] = previous;
    GUEST(ALBW_FN_SET_HEAP);

    mem_write32(ctx, COOP_FRAME_DONE, 1u);
    mem_write32(ctx, COOP_FRAME_HEARTBEAT, hb);

    memcpy(ctx->r, saved, sizeof(saved));
    ctx->thumb = thumb;
    ctx->budget = budget;
}

/*
 * Player::updateModel (0x001DC9C8, r0 the Player): the other Links first,
 * then the player's own model as the game updates it.
 */
RECOMP_OVERRIDE(0x001DC9C8) {
    mem_write32(ctx, ALBW_SCRATCH_UPDATE_CALLS, mem_read32(ctx, ALBW_SCRATCH_UPDATE_CALLS) + 1u);
    uint32_t player = ctx->r[0];
    if (coop_heap(player) && mem_read32(ctx, COOP_BASE) == COOP_MAGIC && coop_routines_ready(ctx)) {
        uint32_t hb = mem_read32(ctx, ALBW_SCRATCH_HEARTBEAT);
        if (mem_read32(ctx, COOP_FRAME_DONE) != 1u || mem_read32(ctx, COOP_FRAME_HEARTBEAT) != hb) {
            coop_frame(ctx, player, hb);
            if (ctx->exit) {
                return;
            }
        } else {
            uint32_t game = mem_read32(ctx, ALBW_PTR_GAME_MGR);
            if (coop_heap(game) && mem_read8(ctx, game + ALBW_OFF_GAME_SCENE_REQUEST) != 0xFFu) {
                uint32_t saved[16];
                uint8_t thumb = ctx->thumb;
                int32_t budget = ctx->budget;
                memcpy(saved, ctx->r, sizeof(saved));
                uint32_t ret = saved[14];
                ctx->budget = COOP_BUDGET;
                coop_held_destroy_all(ctx, ret);
                if (!ctx->exit) {
                    albw_item_teardown(ctx, ret);
                }
                if (!ctx->exit) {
                    coop_efx_retire_all(ctx, ret, 1);
                }
                if (ctx->exit) {
                    return;
                }
                memcpy(ctx->r, saved, sizeof(saved));
                ctx->thumb = thumb;
                ctx->budget = budget;
            }
        }
    }
    CALL(RECOMP_ORIGINAL(0x001DC9C8));
}

/*
 * Link's tunic (0x0028C4F4, r0 a model of Link's, s0 the frame of the tunic
 * texture): in co-op, the player's own Link wears the tunic he chose, a
 * frame of the game's or a dye, and his own again once he leaves. Only how
 * he looks changes, never his mail.
 */
RECOMP_OVERRIDE(0x0028C4F4) {
    mem_write32(ctx, ALBW_SCRATCH_COLOUR_CALLS, mem_read32(ctx, ALBW_SCRATCH_COLOUR_CALLS) + 1u);
    if (mem_read32(ctx, COOP_BASE) == COOP_MAGIC) {
        uint32_t singleton = mem_read32(ctx, ALBW_PTR_PLAYER_SINGLETON);
        uint32_t player = coop_heap(singleton) ? mem_read32(ctx, singleton + ALBW_OFF_PLAYER_FROM_SINGLETON) : 0u;
        uint32_t body = ctx->r[0];
        if (coop_heap(player) && coop_heap(body) && mem_read32(ctx, player + ALBW_OFF_PLAYER_BODY) == body) {
            uint32_t look = mem_read32(ctx, COOP_LOCAL_COLOUR);
            uint32_t frame = coop_dress(ctx, body, look, body);
            if (look < 3u + COOP_DYES_MOST) {
                float shown = (float)frame;
                memcpy(&ctx->vfp[0], &shown, sizeof(shown));
            }
        }
    }
    CALL(RECOMP_ORIGINAL(0x0028C4F4));
}

static void coop_snd_record(Context *ctx, uint32_t block, uint32_t actor, uint32_t handle, const uint32_t pos_words[3], const char *name, uint32_t flags) {
    uint32_t seq = mem_read32(ctx, block + EFX_HDR_SND_CAP_HEAD) + 1u;
    if (!seq) {
        seq = 1u;
    }
    uint32_t kind = coop_actor_kind(ctx, actor);
    uint32_t slot = block + EFX_OFF_SND_CAP + (seq % COOP_SND_CAP_CAP) * SND_CAP_STRIDE;
    mem_write32(ctx, slot + SND_CAP_SEQ, 0u);
    mem_write32(ctx, slot + SND_CAP_ACTOR, actor);
    mem_write32(ctx, slot + SND_CAP_ACTOR_KIND, kind);
    mem_write32(ctx, slot + SND_CAP_ACTOR_HANDLE, handle);
    mem_write32(ctx, slot + SND_CAP_FLAGS, flags);
    mem_write32(ctx, slot + SND_CAP_POS + 0u, pos_words[0]);
    mem_write32(ctx, slot + SND_CAP_POS + 4u, pos_words[1]);
    mem_write32(ctx, slot + SND_CAP_POS + 8u, pos_words[2]);
    for (uint32_t i = 0u; i < 64u; i++) {
        mem_write8(ctx, slot + SND_CAP_NAME + i, (uint8_t)name[i]);
        if (name[i] == '\0') {
            for (uint32_t j = i + 1u; j < 64u; j++) {
                mem_write8(ctx, slot + SND_CAP_NAME + j, 0u);
            }
            break;
        }
    }
    mem_write32(ctx, slot + SND_CAP_SEQ, seq);
    mem_write32(ctx, block + EFX_HDR_SND_CAP_HEAD, seq);
    mem_write32(ctx, block + EFX_HDR_SND_CAPTURED, mem_read32(ctx, block + EFX_HDR_SND_CAPTURED) + 1u);
}

static int coop_snd_eligible_actor(Context *ctx, uint32_t actor) {
    if (!coop_heap(actor)) {
        return 0;
    }
    uint32_t player = mem_read32(ctx, ALBW_SCRATCH_PLAYER_PTR);
    if (actor == player) {
        return 1;
    }
    uint32_t kind = coop_actor_kind(ctx, actor);
    if (!coop_is_player_item_kind(kind)) {
        return 0;
    }
    if (kind == 110u && mem_read8(ctx, actor + 0x6B4u) != 0u) {
        return 0;
    }
    return 1;
}

RECOMP_OVERRIDE(0x00110DF0) {
    uint32_t out_handle = ctx->r[0];
    uint32_t bank = ctx->r[1];
    uint32_t desc_ptr = ctx->r[2];
    uint32_t sel0 = ctx->r[3];
    uint32_t sp = ctx->r[13];
    uint32_t sel1 = coop_efx_readable_ptr(sp) ? mem_read32(ctx, sp) : 0xFFFFFFFFu;
    uint32_t sel2 = coop_efx_readable_ptr(sp) ? mem_read32(ctx, sp + 4u) : 0u;
    int capture = 0;
    uint32_t actor = 0u;
    uint32_t actor_kind = 0u;
    uint32_t actor_handle = 0u;
    uint32_t block = 0u;
    uint32_t prev_head = 0u;
    uint32_t seq = 0u;
    uint32_t slot = 0u;
    char bname[28];
    char name[32];
    bname[0] = '\0';
    name[0] = '\0';

    if (coop_efx_readable_ptr(out_handle) && coop_heap(bank) && coop_efx_readable_ptr(desc_ptr) && mem_read32(ctx, COOP_BASE) == COOP_MAGIC) {
        block = mem_read32(ctx, COOP_EFX_HEAP_BLOCK);
        if (coop_efx_block_valid(ctx, block)
            && mem_read32(ctx, block + EFX_HDR_IN_COOP_SPAWN) == 0u
            && !(bank >= block + EFX_OFF_HEAP_START && bank < block + COOP_EFX_HEAP_SIZE)) {
            uint32_t res_entry = mem_read32(ctx, desc_ptr);
            uint32_t wrapper = mem_read32(ctx, bank + 0x0Cu);
            if (coop_efx_readable_ptr(res_entry) && coop_heap(wrapper)
                && coop_efx_read_cstr(ctx, mem_read32(ctx, wrapper + 8u), bname, sizeof(bname))
                && coop_efx_read_cstr(ctx, mem_read32(ctx, res_entry + 4u), name, sizeof(name))
                && coop_efx_is_ident(bname, sizeof(bname))
                && coop_efx_is_ident(name, sizeof(name))) {
                uint32_t comp = mem_read32(ctx, bank + 0x30u);
                if (coop_heap(comp) && comp >= ALBW_OFF_ACTOR_COMP + ALBW_HEAP_MIN) {
                    uint32_t cand = comp - ALBW_OFF_ACTOR_COMP;
                    if (coop_heap(cand) && mem_read32(ctx, cand + ALBW_OFF_ACTOR_EFLK) == bank) {
                        actor = cand;
                        actor_handle = mem_read32(ctx, actor + ALBW_OFF_ACTOR_HANDLE);
                        actor_kind = coop_actor_kind(ctx, actor);
                    }
                }
                uint32_t player = mem_read32(ctx, ALBW_SCRATCH_PLAYER_PTR);
                if (actor != 0u && actor == player) {
                    albw_wall_note_effect(ctx, name);
                    capture = 1;
                } else if (actor != 0u && (coop_is_player_item_kind(actor_kind) || strcmp(bname, "ObjFairy") == 0)) {
                    if (!(actor_kind == 110u && mem_read8(ctx, actor + 0x6B4u) != 0u)) {
                        capture = 1;
                    }
                } else if (actor == 0u && coop_efx_is_global_player_bank(bname)) {
                    capture = 1;
                }
            }
        }
    }

    if (capture) {
        prev_head = mem_read32(ctx, COOP_EFX_RING_HEAD);
        seq = prev_head + 1u;
        if (!seq) {
            seq = 1u;
        }
        slot = block + EFX_OFF_RING + (seq % COOP_EFX_RING_CAP) * EFX_RING_STRIDE;
        mem_write32(ctx, slot + EFX_RING_SEQ, 0u);
        mem_write32(ctx, slot + EFX_RING_ACTOR, actor);
        mem_write32(ctx, slot + EFX_RING_ACTOR_KIND, actor_kind);
        mem_write32(ctx, slot + EFX_RING_ACTOR_HANDLE, actor_handle);
        mem_write32(ctx, slot + EFX_RING_BANK, bank);
        mem_write32(ctx, slot + EFX_RING_INSTANCE, 0u);
        mem_write32(ctx, slot + EFX_RING_GEN, 0u);
        mem_write32(ctx, slot + EFX_RING_CORE, 0u);
        mem_write32(ctx, slot + EFX_RING_CORE_GEN, 0u);
        mem_write32(ctx, slot + EFX_RING_HAS_MAT, 0u);
        mem_write32(ctx, slot + EFX_RING_SELECTORS + 0u, sel0);
        mem_write32(ctx, slot + EFX_RING_SELECTORS + 4u, sel1);
        mem_write32(ctx, slot + EFX_RING_SELECTORS + 8u, sel2);
        uint32_t bank_mat = mem_read32(ctx, bank + 0x14u);
        int copied_mat = 0;
        if (coop_heap(bank_mat)) {
            uint32_t d0 = mem_read32(ctx, bank_mat + 0u);
            uint32_t d1 = mem_read32(ctx, bank_mat + 20u);
            uint32_t d2 = mem_read32(ctx, bank_mat + 40u);
            if ((d0 | d1 | d2) != 0u) {
                coop_efx_copy_mem(ctx, slot + EFX_RING_MATRIX, bank_mat, 48u);
                copied_mat = 1;
            }
        }
        if (!copied_mat) {
            uint32_t pos_src = actor ? actor : mem_read32(ctx, ALBW_SCRATCH_PLAYER_PTR);
            float mat[12] = { 1.f, 0.f, 0.f, 0.f, 0.f, 1.f, 0.f, 0.f, 0.f, 0.f, 1.f, 0.f };
            for (uint32_t i = 0u; i < 12u; i++) {
                uint32_t w;
                memcpy(&w, &mat[i], 4u);
                mem_write32(ctx, slot + EFX_RING_MATRIX + i * 4u, w);
            }
            if (coop_heap(pos_src)) {
                mem_write32(ctx, slot + EFX_RING_MATRIX + 12u, mem_read32(ctx, pos_src + ALBW_OFF_ACTOR_POS_X));
                mem_write32(ctx, slot + EFX_RING_MATRIX + 28u, mem_read32(ctx, pos_src + ALBW_OFF_ACTOR_POS_Y));
                mem_write32(ctx, slot + EFX_RING_MATRIX + 44u, mem_read32(ctx, pos_src + ALBW_OFF_ACTOR_POS_Z));
            }
        }
        for (uint32_t i = 0u; i < 28u; i++) {
            mem_write8(ctx, slot + EFX_RING_BANK_NAME + i, (uint8_t)bname[i]);
        }
        for (uint32_t i = 0u; i < 32u; i++) {
            mem_write8(ctx, slot + EFX_RING_NAME + i, (uint8_t)name[i]);
        }
        mem_write32(ctx, slot + EFX_RING_SEQ, seq);
        mem_write32(ctx, COOP_EFX_RING_HEAD, seq);
    }

    CALL(RECOMP_ORIGINAL(0x00110DF0));
    if (ctx->exit || !capture) {
        return;
    }

    uint32_t inst = mem_read32(ctx, out_handle);
    uint32_t gen = mem_read32(ctx, out_handle + 4u);
    if (!coop_heap(inst) || !gen || mem_read32(ctx, inst + 0x18u) != bank || mem_read32(ctx, inst + 0x1Cu) != gen) {
        if (mem_read32(ctx, slot + EFX_RING_SEQ) == seq) {
            mem_write32(ctx, slot + EFX_RING_SEQ, 0u);
        }
        if (mem_read32(ctx, COOP_EFX_RING_HEAD) == seq) {
            mem_write32(ctx, COOP_EFX_RING_HEAD, prev_head);
        }
        return;
    }
    if (mem_read32(ctx, slot + EFX_RING_SEQ) == seq) {
        uint32_t core = mem_read32(ctx, inst + 0x20u);
        uint32_t core_gen = mem_read32(ctx, inst + 0x24u);
        mem_write32(ctx, slot + EFX_RING_INSTANCE, inst);
        mem_write32(ctx, slot + EFX_RING_GEN, gen);
        mem_write32(ctx, slot + EFX_RING_CORE, core);
        mem_write32(ctx, slot + EFX_RING_CORE_GEN, core_gen);
        if (coop_heap(core)) {
            mem_write32(ctx, slot + EFX_RING_HAS_MAT, 1u);
            coop_efx_copy_mem(ctx, slot + EFX_RING_MATRIX, core + 0x19Cu, 48u);
        }
    }
}

RECOMP_OVERRIDE(0x0019A014) {
    uint32_t snd3d = ctx->r[0];
    uint32_t sstr = ctx->r[1];
    if (coop_heap(snd3d) && coop_efx_readable_ptr(sstr) && mem_read32(ctx, COOP_BASE) == COOP_MAGIC) {
        uint32_t block = mem_read32(ctx, COOP_EFX_HEAP_BLOCK);
        if (coop_efx_block_valid(ctx, block) && mem_read32(ctx, block + EFX_HDR_SND_REPLAYING) == 0u) {
            uint32_t handle = mem_read32(ctx, snd3d + 0x38u);
            uint32_t actor = coop_actor_from_handle(ctx, handle);
            if (coop_snd_eligible_actor(ctx, actor)) {
                char name[64];
                uint32_t cstr_ptr = mem_read32(ctx, sstr + 4u);
                if (coop_efx_read_cstr(ctx, cstr_ptr, name, sizeof(name)) && coop_efx_is_ident(name, sizeof(name))) {
                    uint32_t pos_words[3];
                    uint32_t inner = mem_read32(ctx, snd3d + 0x14u);
                    if (coop_heap(inner)) {
                        pos_words[0] = mem_read32(ctx, inner + 0x6Cu);
                        pos_words[1] = mem_read32(ctx, inner + 0x70u);
                        pos_words[2] = mem_read32(ctx, inner + 0x74u);
                    } else {
                        pos_words[0] = mem_read32(ctx, actor + ALBW_OFF_ACTOR_POS_X);
                        pos_words[1] = mem_read32(ctx, actor + ALBW_OFF_ACTOR_POS_Y);
                        pos_words[2] = mem_read32(ctx, actor + ALBW_OFF_ACTOR_POS_Z);
                    }
                    coop_snd_record(ctx, block, actor, handle, pos_words, name, 0u);
                }
            }
        }
    }
    CALL(RECOMP_ORIGINAL(0x0019A014));
}

RECOMP_OVERRIDE(0x00150CD0) {
    uint32_t actor = ctx->r[0];
    uint32_t sstr = ctx->r[1];
    uint32_t pos_ptr = ctx->r[2];
    if (coop_heap(actor) && coop_efx_readable_ptr(sstr) && mem_read32(ctx, COOP_BASE) == COOP_MAGIC) {
        uint32_t block = mem_read32(ctx, COOP_EFX_HEAP_BLOCK);
        if (coop_efx_block_valid(ctx, block) && mem_read32(ctx, block + EFX_HDR_SND_REPLAYING) == 0u && coop_snd_eligible_actor(ctx, actor)) {
            char name[64];
            uint32_t cstr_ptr = mem_read32(ctx, sstr + 4u);
            if (coop_efx_read_cstr(ctx, cstr_ptr, name, sizeof(name)) && coop_efx_is_ident(name, sizeof(name))) {
                uint32_t pos_words[3];
                uint32_t src = coop_efx_readable_ptr(pos_ptr) ? pos_ptr : (actor + ALBW_OFF_ACTOR_POS);
                pos_words[0] = mem_read32(ctx, src + 0u);
                pos_words[1] = mem_read32(ctx, src + 4u);
                pos_words[2] = mem_read32(ctx, src + 8u);
                coop_snd_record(ctx, block, actor, mem_read32(ctx, actor + ALBW_OFF_ACTOR_HANDLE), pos_words, name, 1u);
            }
        }
    }
    CALL(RECOMP_ORIGINAL(0x00150CD0));
}

RECOMP_OVERRIDE(0x004E9BC4) {
    uint32_t actor = ctx->r[0];
    uint32_t sstr = ctx->r[1];
    if (coop_heap(actor) && coop_efx_readable_ptr(sstr) && mem_read32(ctx, COOP_BASE) == COOP_MAGIC) {
        uint32_t block = mem_read32(ctx, COOP_EFX_HEAP_BLOCK);
        if (coop_efx_block_valid(ctx, block) && mem_read32(ctx, block + EFX_HDR_SND_REPLAYING) == 0u && coop_snd_eligible_actor(ctx, actor)) {
            char name[64];
            uint32_t cstr_ptr = mem_read32(ctx, sstr + 4u);
            if (coop_efx_read_cstr(ctx, cstr_ptr, name, sizeof(name)) && coop_efx_is_ident(name, sizeof(name))) {
                uint32_t pos_words[3];
                pos_words[0] = mem_read32(ctx, actor + ALBW_OFF_ACTOR_POS_X);
                pos_words[1] = mem_read32(ctx, actor + ALBW_OFF_ACTOR_POS_Y);
                pos_words[2] = mem_read32(ctx, actor + ALBW_OFF_ACTOR_POS_Z);
                coop_snd_record(ctx, block, actor, mem_read32(ctx, actor + ALBW_OFF_ACTOR_HANDLE), pos_words, name, 1u);
            }
        }
    }
    CALL(RECOMP_ORIGINAL(0x004E9BC4));
}

/* Updates ring matrix right when EFLK_SET_MATRIX (0x003E6DB4) writes core+0x19C. */
RECOMP_OVERRIDE(0x003E6DB4) {
    uint32_t core = ctx->r[0];
    uint32_t mat_ptr = ctx->r[1];
    if (coop_heap(core) && coop_efx_readable_ptr(mat_ptr) && mem_read32(ctx, COOP_BASE) == COOP_MAGIC) {
        uint32_t block = mem_read32(ctx, COOP_EFX_HEAP_BLOCK);
        uint32_t head = mem_read32(ctx, COOP_EFX_RING_HEAD);
        if (head && coop_efx_block_valid(ctx, block)) {
            uint32_t limit = head < COOP_EFX_RING_CAP ? head : COOP_EFX_RING_CAP;
            for (uint32_t d = 0u; d < limit; d++) {
                uint32_t s = head - d;
                uint32_t slot = block + EFX_OFF_RING + (s % COOP_EFX_RING_CAP) * EFX_RING_STRIDE;
                if (mem_read32(ctx, slot + EFX_RING_SEQ) == s && mem_read32(ctx, slot + EFX_RING_CORE) == core) {
                    coop_efx_copy_mem(ctx, slot + EFX_RING_MATRIX, mat_ptr, 48u);
                    mem_write32(ctx, slot + EFX_RING_HAS_MAT, 2u);
                    break;
                }
            }
        }
    }
    CALL(RECOMP_ORIGINAL(0x003E6DB4));
}

/* Unload guards: retire all private EFLK instances BEFORE game archives unregister. */
RECOMP_OVERRIDE(0x001E30E0) {
    coop_efx_unload_guard(ctx);
    if (ctx->exit) {
        return;
    }
    CALL(RECOMP_ORIGINAL(0x001E30E0));
}

RECOMP_OVERRIDE(0x004A2680) {
    coop_efx_unload_guard(ctx);
    if (ctx->exit) {
        return;
    }
    CALL(RECOMP_ORIGINAL(0x004A2680));
}

RECOMP_OVERRIDE(0x004C907C) {
    coop_efx_unload_guard(ctx);
    if (ctx->exit) {
        return;
    }
    CALL(RECOMP_ORIGINAL(0x004C907C));
}
