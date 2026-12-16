/*
 * The other players' paintings. A Link merged into a wall is a flat Link (a
 * G3D of vtable 0x6EBEF0, one per variant) drawn into a 128x128 texture and
 * laid on the wall's surface (FrescoBase, vtable 0x6DBB00). Here each remote
 * slot gets its own flat Links, built from this game's painting resources
 * (Player+0x604 -> +0x28, the wall object), its own FrescoBase and render
 * target, all in the FRESCWAL linear block; ALBW writes what to draw into
 * that block (the sender's flat Link pose, animations and wall surface).
 * Ported from the old co-op mod (ALBW-Online-Coop: wall_model, fresco_model,
 * wall_model.arm, fresco_present.arm, fresco_surface.arm, remote_visuals.arm).
 */
#include "overrides.h"
#include "albw_eur.h"

#include <stdint.h>
#include <string.h>

#ifndef ALBW_PTR_RENDERER
#define ALBW_PTR_RENDERER 0x0070B960u
#endif

static inline int wall_heap(uint32_t ptr) {
    return ptr >= ALBW_HEAP_MIN && ptr < ALBW_HEAP_MAX;
}

static void wall_invoke(Context *ctx, uint32_t routine, uint32_t ret) {
    ctx->r[14] = ret;
    ctx->r[15] = routine;
    ctx->thumb = 0;
    CALL(recomp_call);
}

#define W_GUEST(routine)                  \
    do {                                  \
        wall_invoke(ctx, (routine), ret); \
        if (ctx->exit) return;            \
    } while (0)

#define W_GUEST_OR(routine, value)        \
    do {                                  \
        wall_invoke(ctx, (routine), ret); \
        if (ctx->exit) return (value);    \
    } while (0)

static void wall_set_f32(Context *ctx, uint32_t addr, float value) {
    uint32_t raw;
    memcpy(&raw, &value, 4);
    mem_write32(ctx, addr, raw);
}

static float wall_f32(Context *ctx, uint32_t addr) {
    uint32_t raw = mem_read32(ctx, addr);
    float value;
    memcpy(&value, &raw, 4);
    return value;
}

static void wall_copy(Context *ctx, uint32_t dst, uint32_t src, uint32_t words) {
    for (uint32_t i = 0; i < words; i++) {
        mem_write32(ctx, dst + i * 4u, mem_read32(ctx, src + i * 4u));
    }
}

static uint32_t wall_block(Context *ctx) {
    uint32_t block = mem_read32(ctx, COOP_WALL_BLOCK);
    if (!wall_heap(block) || (block & 0xFFFu) || mem_read32(ctx, block) != WALL_MAGIC0 || mem_read32(ctx, block + 4u) != WALL_MAGIC1) {
        return 0u;
    }
    return block;
}

static uint32_t wall_state(uint32_t block, uint32_t slot) {
    return block + WALL_STATE_BASE + slot * WALL_STATE_SIZE;
}

static uint32_t wall_control(uint32_t block, uint32_t slot) {
    return block + WALL_CTRL_BASE + slot * WALL_CTRL_SIZE;
}

static void wall_status(Context *ctx, uint32_t state, uint32_t code) {
    mem_write32(ctx, state + WS_STATUS, code);
}

/* the private heap at block + WALL_HEAP_OFF */
static uint32_t wall_heap_of(Context *ctx, uint32_t block, uint32_t ret) {
    uint32_t heap = mem_read32(ctx, block + WALL_HEAP_SLOT);
    if (heap >= block + WALL_HEAP_OFF && heap < block + WALL_SIZE && mem_read32(ctx, heap) == ALBW_EXP_HEAP_VTABLE) {
        return heap;
    }
    mem_write32(ctx, block + 0x10u, mem_read32(ctx, ALBW_PTR_SAFESTRING_VTBL));
    mem_write32(ctx, block + 0x14u, block + 0x20u);
    ctx->r[0] = block + WALL_HEAP_OFF;
    ctx->r[1] = WALL_SIZE - WALL_HEAP_OFF;
    ctx->r[2] = block + 0x10u;
    ctx->r[3] = 0u;
    W_GUEST_OR(ALBW_FN_EXP_HEAP_CREATE, 0u);
    heap = ctx->r[0];
    if (!wall_heap(heap) || mem_read32(ctx, heap) != ALBW_EXP_HEAP_VTABLE) {
        return 0u;
    }
    mem_write32(ctx, block + WALL_HEAP_SLOT, heap);
    return heap;
}

static uint32_t wall_alloc(Context *ctx, uint32_t heap, uint32_t size, uint32_t alignment, uint32_t ret) {
    ctx->r[0] = size;
    ctx->r[1] = heap;
    ctx->r[2] = alignment;
    W_GUEST_OR(ALBW_FN_EXP_HEAP_ALLOC, 0u);
    uint32_t at = ctx->r[0];
    return wall_heap(at) && at >= heap && at + size <= (heap & ~0xFFFFu) + WALL_SIZE ? at : 0u;
}

/* the local Link's painting resources: the wall object, or 0 */
static uint32_t wall_local(Context *ctx, uint32_t player) {
    uint32_t controller = mem_read32(ctx, player + WALL_OFF_CONTROLLER);
    if (!wall_heap(controller)) {
        return 0u;
    }
    uint32_t wall = mem_read32(ctx, controller + WALL_OFF_WALL);
    if (!wall_heap(wall) || mem_read32(ctx, wall) != player) {
        return 0u;
    }
    return wall;
}

/* the flat Link of a variant in the local wall object, or 0 */
static uint32_t wall_local_flat(Context *ctx, uint32_t wall, uint32_t variant) {
    uint32_t root = mem_read32(ctx, wall + WALL_SLOTS + variant * WALL_SLOT_SIZE);
    return wall_heap(root) && mem_read32(ctx, root) == ALBW_G3D_VTABLE ? root : 0u;
}

/* records a borrowed pointer: the painting is drawn only while each still
   reads as it did (a Continue rebuilds the Player, and his painting
   resources, at the same address) */
static void wall_chain_add(Context *ctx, uint32_t state, uint32_t address) {
    uint32_t count = mem_read32(ctx, state + WS_CHAIN_COUNT);
    if (count >= WS_CHAIN_MAX) {
        return;
    }
    mem_write32(ctx, state + WS_CHAIN + count * 8u, address);
    mem_write32(ctx, state + WS_CHAIN + count * 8u + 4u, mem_read32(ctx, address));
    mem_write32(ctx, state + WS_CHAIN_COUNT, count + 1u);
}

static int wall_chain_ok(Context *ctx, uint32_t state) {
    uint32_t count = mem_read32(ctx, state + WS_CHAIN_COUNT);
    if (count == 0u || count > WS_CHAIN_MAX) {
        return 0;
    }
    for (uint32_t i = 0; i < count; i++) {
        uint32_t address = mem_read32(ctx, state + WS_CHAIN + i * 8u);
        if (!wall_heap(address) || mem_read32(ctx, address) != mem_read32(ctx, state + WS_CHAIN + i * 8u + 4u)) {
            return 0;
        }
    }
    return 1;
}

static uint32_t wall_set_heap(Context *ctx, uint32_t heap, uint32_t ret) {
    ctx->r[0] = mem_read32(ctx, ALBW_PTR_HEAPS);
    ctx->r[1] = heap;
    W_GUEST_OR(ALBW_FN_SET_HEAP, 0u);
    return ctx->r[0];
}

static void wall_list(Context *ctx, uint32_t model, uint32_t on, uint32_t ret) {
    if (!wall_heap(model)) {
        return;
    }
    ctx->r[0] = model;
    ctx->r[1] = on;
    ctx->r[2] = 0u;
    W_GUEST(ALBW_FN_G3D_LIST);
}

/* a flat Link for a variant, posed by three private animations bound to the
   local painting's animation resources */
static uint32_t wall_build_flat(Context *ctx, uint32_t block, uint32_t state, uint32_t heap, uint32_t wall, uint32_t variant, uint32_t ret) {
    uint32_t root = wall_local_flat(ctx, wall, variant);
    if (!root) {
        return 0u;
    }
    uint32_t resource = mem_read32(ctx, root + 0x50u);
    uint32_t raw = wall_heap(resource) ? mem_read32(ctx, resource + 8u) : 0u;
    uint32_t count = mem_read32(ctx, root + 0x5Cu);
    if (!wall_heap(raw) || mem_read8(ctx, raw) != 2u || count == 0u || count > 64u) {
        return 0u;
    }
    uint32_t slot = wall + WALL_SLOTS + variant * WALL_SLOT_SIZE;
    uint32_t scratch = block + WALL_SCRATCH;
    for (uint32_t i = 0; i < 16u; i++) {
        mem_write32(ctx, scratch + i * 4u, 0u);
    }
    mem_write32(ctx, scratch + 0x00u, ALBW_G3D_DESC_A);
    mem_write32(ctx, scratch + 0x04u, ALBW_G3D_DESC_B);
    mem_write32(ctx, scratch + 0x08u, ALBW_G3D_DESC_A);
    mem_write32(ctx, scratch + 0x0Cu, variant == 0u ? WALL_FLAT_NAME0 : WALL_FLAT_NAME1);
    mem_write32(ctx, scratch + 0x10u, resource);
    mem_write32(ctx, scratch + 0x18u, 1u);
    mem_write8(ctx, scratch + 0x1Cu, 1u);
    mem_write8(ctx, scratch + 0x1Du, 1u);
    mem_write8(ctx, scratch + 0x38u, 1u);
    mem_write8(ctx, scratch + 0x39u, 0xC4u);
    ctx->r[0] = scratch;
    W_GUEST_OR(ALBW_FN_G3D_NEW, 0u);
    uint32_t model = ctx->r[0];
    if (!wall_heap(model) || mem_read32(ctx, model) != ALBW_G3D_VTABLE || mem_read32(ctx, model + 4u) != heap) {
        return 0u;
    }
    wall_list(ctx, model, 0u, ret);
    if (ctx->exit) {
        return 0u;
    }
    wall_chain_add(ctx, state, slot);
    for (uint32_t i = 0; i < 3u; i++) {
        uint32_t source = mem_read32(ctx, slot + 4u + i * 4u);
        uint32_t n = wall_heap(source) ? mem_read32(ctx, source + 4u) : 0u;
        uint32_t table = wall_heap(source) ? mem_read32(ctx, source + 8u) : 0u;
        uint32_t anim = 0u;
        if (n >= 1u && n <= 16u && wall_heap(table)) {
            wall_chain_add(ctx, state, slot + 4u + i * 4u);
            anim = wall_alloc(ctx, heap, 0xA8u, 4u, ret);
            if (ctx->exit) {
                return 0u;
            }
        }
        if (anim) {
            ctx->r[0] = anim;
            ctx->r[1] = n;
            ctx->r[2] = 0u;
            ctx->r[3] = 1u;
            W_GUEST_OR(WALL_FN_ANIM_NEW, 0u);
            for (uint32_t k = 0; k < n; k++) {
                ctx->r[0] = anim;
                ctx->r[1] = k;
                ctx->r[2] = mem_read32(ctx, table + k * 4u);
                W_GUEST_OR(WALL_FN_ANIM_ADD, 0u);
            }
            ctx->r[0] = anim;
            ctx->r[1] = 0xFFFFFFFFu;
            ctx->r[2] = 0xFFFFFFFFu;
            ctx->r[3] = 0u;
            W_GUEST_OR(WALL_FN_ANIM_BIND, 0u);
        }
        mem_write32(ctx, state + WS_ANIMS + (variant * 3u + i) * 4u, anim);
        mem_write32(ctx, state + WS_ANIM_IDS + (variant * 3u + i) * 4u, 0xFFFFFFFFu);
    }
    mem_write32(ctx, state + WS_MESHES + variant * 8u, 0xFFFFFFFFu);
    mem_write32(ctx, state + WS_MESHES + variant * 8u + 4u, 0xFFFFFFFFu);
    return model;
}

/* the FrescoBase the painting is laid on, and the render target it shows */
static int wall_build_fresco(Context *ctx, uint32_t block, uint32_t state, uint32_t heap, uint32_t wall, uint32_t ret) {
    uint32_t native = mem_read32(ctx, wall + WALL_FRESCO);
    if (!wall_heap(native) || mem_read32(ctx, native) != WALL_FRESCO_VTABLE) {
        return 0;
    }
    uint32_t resource = mem_read32(ctx, native + 0x50u);
    uint32_t raw = wall_heap(resource) ? mem_read32(ctx, resource + 8u) : 0u;
    if (!wall_heap(raw)) {
        return 0;
    }
    uint32_t materials = mem_read16(ctx, raw + 0x38u);
    uint32_t table = mem_read32(ctx, raw + 0x34u);
    if (materials == 0u || materials > 8u || !wall_heap(table)) {
        return 0;
    }
    /* 0x2C1270 initializes material+0xC4 of the shared resource on its
       first use; the painting waits for the game to have done it */
    for (uint32_t i = 0; i < materials; i++) {
        uint32_t material = mem_read32(ctx, table + i * 0x2Cu);
        float value = wall_heap(material) ? wall_f32(ctx, material + 0xC4u) : 0.0f;
        if (!(value == value) || value == 0.0f) {
            wall_status(ctx, state, WALL_ST_FRESCO_UNINIT);
            return 0;
        }
    }
    uint32_t scratch = block + WALL_SCRATCH;
    for (uint32_t i = 0; i < 16u; i++) {
        mem_write32(ctx, scratch + i * 4u, 0u);
    }
    mem_write32(ctx, scratch + 0x00u, ALBW_G3D_DESC_A);
    mem_write32(ctx, scratch + 0x04u, ALBW_G3D_DESC_B);
    mem_write32(ctx, scratch + 0x08u, ALBW_G3D_DESC_A);
    mem_write32(ctx, scratch + 0x0Cu, ALBW_G3D_DESC_B);
    mem_write32(ctx, scratch + 0x10u, resource);
    mem_write32(ctx, scratch + 0x18u, 1u);
    mem_write8(ctx, scratch + 0x1Cu, 2u);
    mem_write8(ctx, scratch + 0x1Du, 1u);
    mem_write8(ctx, scratch + 0x38u, 1u);
    mem_write8(ctx, scratch + 0x39u, mem_read8(ctx, native + 0x16Au));
    /* FrescoBase's constructor takes its heap from the graphics manager:
       ours for the length of the call */
    uint32_t graphics = mem_read32(ctx, WALL_PTR_GRAPHICS);
    if (!wall_heap(graphics)) {
        return 0;
    }
    uint32_t gheap = graphics + WALL_OFF_GRAPHICS_HEAP;
    uint32_t before = mem_read32(ctx, gheap);
    mem_write32(ctx, gheap, heap);
    ctx->r[0] = scratch;
    wall_invoke(ctx, ALBW_FN_G3D_NEW, ret);
    if (ctx->exit) {
        return 0;
    }
    mem_write32(ctx, gheap, before);
    uint32_t model = ctx->r[0];
    if (!wall_heap(model) || mem_read32(ctx, model) != WALL_FRESCO_VTABLE || mem_read32(ctx, model + 4u) != heap) {
        wall_status(ctx, state, WALL_ST_FRESCO_NEW);
        return 0;
    }
    mem_write32(ctx, state + WS_FRESCO, model);
    wall_list(ctx, model, 0u, ret);
    if (ctx->exit) {
        return 0;
    }
    for (uint32_t index = 0; index < 2u; index++) {
        uint32_t s = model + 0x17Cu + index * 0x28u;
        if (mem_read32(ctx, s) != WALL_MAX_TRIANGLES || mem_read32(ctx, s + 8u) != WALL_MAX_TRIANGLES || mem_read32(ctx, s + 16u) != WALL_MAX_TRIANGLES) {
            wall_status(ctx, state, WALL_ST_FRESCO_SLOTS);
            return 0;
        }
    }
    /* its texture commands, copied so that its Texture0 can point at our
       render target without touching the shared material's */
    uint32_t wrapper = mem_read32(ctx, model + 0x20u);
    uint32_t mtable = wall_heap(wrapper) ? mem_read32(ctx, wrapper) : 0u;
    uint32_t mcount = wall_heap(wrapper) ? mem_read32(ctx, wrapper + 4u) : 0u;
    uint32_t addr = mem_read32(ctx, model + 0x1E8u);
    uint32_t dim = mem_read32(ctx, model + 0x1ECu);
    uint32_t field = 0u, commands = 0u, words = 0u;
    if (!wall_heap(mtable) || mcount == 0u || mcount > 8u) {
        wall_status(ctx, state, WALL_ST_FRESCO_TEX);
        return 0;
    }
    for (uint32_t i = 0; i < mcount; i++) {
        uint32_t f = mtable + i * 0x154u + 0x13Cu;
        uint32_t c = mem_read32(ctx, f);
        uint32_t w = mem_read32(ctx, f + 4u);
        if (w >= 2u && w <= 1024u && wall_heap(c) && addr >= c && addr + 4u <= c + w * 4u && dim >= c && dim + 4u <= c + w * 4u) {
            if (field) {
                wall_status(ctx, state, WALL_ST_FRESCO_TEX);
                return 0;
            }
            field = f;
            commands = c;
            words = w;
        }
    }
    if (!field || mem_read32(ctx, addr + 4u) != (0xF0000u | 0x85u) || mem_read32(ctx, dim + 4u) != (0xF0000u | 0x82u)) {
        wall_status(ctx, state, WALL_ST_FRESCO_TEX);
        return 0;
    }
    uint32_t copy = wall_alloc(ctx, heap, words * 4u, 16u, ret);
    if (ctx->exit || !copy) {
        return 0;
    }
    wall_copy(ctx, copy, commands, words);
    uint32_t cmd_addr = copy + (addr - commands);
    uint32_t cmd_size = copy + (dim - commands);
    mem_write32(ctx, field, copy);
    mem_write32(ctx, model + 0x1E8u, cmd_addr);
    mem_write32(ctx, model + 0x1ECu, cmd_size);
    mem_write32(ctx, model + 0x164u, mem_read32(ctx, model + 0x164u) & ~1u);
    wall_set_f32(ctx, model + 0x134u, 0.0f);

    uint32_t rtt = wall_alloc(ctx, heap, 0x18Cu, 4u, ret);
    if (ctx->exit || !rtt) {
        return 0;
    }
    ctx->r[0] = rtt;
    W_GUEST_OR(WALL_FN_RTT_NEW, 0);
    if (mem_read32(ctx, rtt) != WALL_RTT_VTABLE || mem_read32(ctx, rtt + 4u) != heap) {
        wall_status(ctx, state, WALL_ST_RTT);
        return 0;
    }
    mem_write32(ctx, state + WS_RTT, rtt);
    uint32_t depth = wall_alloc(ctx, heap, 128u * 128u * 2u, 128u, ret);
    if (ctx->exit || !depth) {
        return 0;
    }
    uint32_t sp = ctx->r[13];
    ctx->r[13] = sp - 0x10u;
    mem_write32(ctx, sp - 0x10u, 1u);
    mem_write32(ctx, sp - 0x0Cu, heap);
    mem_write32(ctx, sp - 0x08u, depth);
    mem_write32(ctx, sp - 0x04u, 0u);
    ctx->r[0] = rtt;
    ctx->r[1] = 128u;
    ctx->r[2] = 128u;
    ctx->r[3] = 2u;
    wall_invoke(ctx, WALL_FN_RTT_SETUP, ret);
    if (ctx->exit) {
        return 0;
    }
    ctx->r[13] = sp;
    uint32_t colour = mem_read32(ctx, rtt + 0x3Cu);
    if (mem_read32(ctx, rtt + 0x44u) != 128u || mem_read32(ctx, rtt + 0x48u) != 128u || mem_read32(ctx, rtt + 0x60u) != depth || mem_read32(ctx, rtt + 0x17Cu) != 2u || !wall_heap(colour) || colour < heap) {
        wall_status(ctx, state, WALL_ST_RTT);
        return 0;
    }
    wall_set_f32(ctx, rtt + 0x164u, 1.1f);
    mem_write32(ctx, rtt + 0x168u, 0x80000000u);
    wall_set_f32(ctx, rtt + 0x16Cu, 0.0f);
    wall_set_f32(ctx, rtt + 0x170u, 0.89f);
    wall_set_f32(ctx, rtt + 0x174u, 0.0f);
    mem_write32(ctx, cmd_addr, (colour + WALL_LINEAR_TO_PHYS) >> 3);
    mem_write32(ctx, cmd_size, 0x00800080u);
    mem_write32(ctx, state + WS_CMD_ADDR, cmd_addr);
    mem_write32(ctx, state + WS_CMD_SIZE, cmd_size);
    return 1;
}

/* everything of a slot's painting, gone with the heap it was in */
static void wall_destroy(Context *ctx, uint32_t block, uint32_t state, uint32_t ret) {
    uint32_t heap = mem_read32(ctx, block + WALL_HEAP_SLOT);
    uint32_t previous = 0u;
    int switched = 0;
    if (heap >= block + WALL_HEAP_OFF && heap < block + WALL_SIZE && mem_read32(ctx, heap) == ALBW_EXP_HEAP_VTABLE) {
        previous = wall_set_heap(ctx, heap, ret);
        if (ctx->exit) {
            return;
        }
        switched = 1;
    }
    uint32_t rtt = mem_read32(ctx, state + WS_RTT);
    uint32_t fresco = mem_read32(ctx, state + WS_FRESCO);
    for (uint32_t v = 0; v < 2u; v++) {
        wall_list(ctx, mem_read32(ctx, state + WS_FLAT + v * 4u), 0u, ret);
        if (ctx->exit) {
            return;
        }
    }
    wall_list(ctx, fresco, 0u, ret);
    if (ctx->exit) {
        return;
    }
    if (wall_heap(rtt) && mem_read32(ctx, rtt) == WALL_RTT_VTABLE) {
        ctx->r[0] = rtt;
        W_GUEST(WALL_FN_RTT_REMOVE);
        ctx->r[0] = rtt;
        W_GUEST(WALL_FN_RTT_CLEAR);
        ctx->r[0] = rtt;
        W_GUEST(WALL_FN_RTT_DESTROY);
    }
    if (wall_heap(fresco) && mem_read32(ctx, fresco) == WALL_FRESCO_VTABLE) {
        ctx->r[0] = fresco;
        ctx->r[1] = 0u;
        W_GUEST(ALBW_FN_G3D_DTOR);
        coop_scrub_renderer(ctx, fresco);
        if (ctx->exit) {
            return;
        }
    }
    for (uint32_t v = 0; v < 2u; v++) {
        uint32_t flat = mem_read32(ctx, state + WS_FLAT + v * 4u);
        if (wall_heap(flat) && mem_read32(ctx, flat) == ALBW_G3D_VTABLE) {
            ctx->r[0] = flat;
            ctx->r[1] = 0u;
            W_GUEST(ALBW_FN_G3D_DTOR);
            coop_scrub_renderer(ctx, flat);
            if (ctx->exit) {
                return;
            }
        }
    }
    if (switched) {
        wall_set_heap(ctx, previous, ret);
        if (ctx->exit) {
            return;
        }
    }
    for (uint32_t i = 0; i < WALL_STATE_SIZE / 4u; i++) {
        if (i * 4u != WS_STATUS && i * 4u != WS_SOUND_SEQ) {
            mem_write32(ctx, state + i * 4u, 0u);
        }
    }
}

/* the heap goes once no slot keeps anything in it */
static void wall_free_heap(Context *ctx, uint32_t block, uint32_t ret) {
    for (uint32_t i = 0; i < COOP_SLOTS; i++) {
        if (mem_read32(ctx, wall_state(block, i) + WS_BUILT)) {
            return;
        }
    }
    uint32_t heap = mem_read32(ctx, block + WALL_HEAP_SLOT);
    if (heap >= block + WALL_HEAP_OFF && heap < block + WALL_SIZE && mem_read32(ctx, heap) == ALBW_EXP_HEAP_VTABLE) {
        ctx->r[0] = heap;
        W_GUEST(ALBW_FN_EXP_HEAP_FREE_ALL);
    }
}

static int wall_build(Context *ctx, uint32_t block, uint32_t slot, uint32_t player, uint32_t ret) {
    uint32_t state = wall_state(block, slot);
    uint32_t wall = wall_local(ctx, player);
    if (!wall) {
        wall_status(ctx, state, WALL_ST_NO_LOCAL);
        return 0;
    }
    uint32_t renderer = mem_read32(ctx, ALBW_PTR_RENDERER);
    if (!wall_heap(renderer) || mem_read32(ctx, renderer + 0x60u) - mem_read32(ctx, renderer + 0x5Cu) < 8u || mem_read32(ctx, renderer + 0x68u) == 0u) {
        wall_status(ctx, state, WALL_ST_RENDERER);
        return 0;
    }
    uint32_t heap = wall_heap_of(ctx, block, ret);
    if (ctx->exit) {
        return 0;
    }
    if (!heap) {
        wall_status(ctx, state, WALL_ST_HEAP);
        return 0;
    }
    uint32_t previous = wall_set_heap(ctx, heap, ret);
    if (ctx->exit) {
        return 0;
    }
    mem_write32(ctx, state + WS_BUILT, 1u);
    mem_write32(ctx, state + WS_CHAIN_COUNT, 0u);
    wall_chain_add(ctx, state, player + WALL_OFF_CONTROLLER);
    wall_chain_add(ctx, state, mem_read32(ctx, player + WALL_OFF_CONTROLLER) + WALL_OFF_WALL);
    int fine = 1;
    for (uint32_t v = 0; v < 2u && fine; v++) {
        uint32_t flat = wall_build_flat(ctx, block, state, heap, wall, v, ret);
        if (ctx->exit) {
            return 0;
        }
        mem_write32(ctx, state + WS_FLAT + v * 4u, flat);
        fine = flat != 0u;
        if (!fine) {
            wall_status(ctx, state, WALL_ST_FLAT);
        }
    }
    if (fine) {
        fine = wall_build_fresco(ctx, block, state, heap, wall, ret);
        if (ctx->exit) {
            return 0;
        }
    }
    wall_set_heap(ctx, previous, ret);
    if (ctx->exit) {
        return 0;
    }
    if (!fine) {
        uint32_t code = mem_read32(ctx, state + WS_STATUS);
        wall_destroy(ctx, block, state, ret);
        if (ctx->exit) {
            return 0;
        }
        wall_free_heap(ctx, block, ret);
        wall_status(ctx, state, code ? code : WALL_ST_FAILED);
        mem_write32(ctx, state + WS_RETRY, WALL_RETRY_FRAMES);
        return 0;
    }
    mem_write32(ctx, state + WS_READY, 1u);
    wall_status(ctx, state, WALL_ST_READY);
    return 1;
}

static void wall_hide(Context *ctx, uint32_t state, uint32_t ret) {
    if (!mem_read32(ctx, state + WS_SHOWN)) {
        return;
    }
    for (uint32_t v = 0; v < 2u; v++) {
        wall_list(ctx, mem_read32(ctx, state + WS_FLAT + v * 4u), 0u, ret);
        if (ctx->exit) {
            return;
        }
    }
    uint32_t rtt = mem_read32(ctx, state + WS_RTT);
    if (wall_heap(rtt)) {
        ctx->r[0] = rtt;
        W_GUEST(WALL_FN_RTT_REMOVE);
    }
    wall_list(ctx, mem_read32(ctx, state + WS_FRESCO), 0u, ret);
    if (ctx->exit) {
        return;
    }
    mem_write32(ctx, state + WS_SHOWN, 0u);
}

/* the sender's phase, when this animation plays the same one: its frame
   taken, then evaluated (remote_visuals.arm apply_phase) */
static void wall_phase(Context *ctx, uint32_t anim, uint32_t phase, uint32_t flat, uint32_t ret) {
    if (mem_read32(ctx, anim + 0xCu) != 1u) {
        return;
    }
    uint32_t entry = mem_read32(ctx, anim + 0x14u);
    if (!wall_heap(entry) || mem_read32(ctx, entry) != mem_read32(ctx, phase) || mem_read32(ctx, entry + 0x14u) != mem_read32(ctx, phase + 0x10u)) {
        return;
    }
    wall_copy(ctx, entry + 8u, phase + 4u, 3u);
    mem_write8(ctx, entry + 8u + 0x1Eu, 1u);
    ctx->r[0] = anim;
    ctx->r[1] = flat;
    ctx->r[2] = 0u;
    W_GUEST(ALBW_FN_ANIM_EVAL);
}

static void wall_select(Context *ctx, uint32_t block, uint32_t anim, uint32_t phase, uint32_t ret) {
    uint32_t desc = block + WALL_SCRATCH + 0x80u;
    for (uint32_t i = 0; i < 0x5Cu / 4u; i++) {
        mem_write32(ctx, desc + i * 4u, 0u);
    }
    mem_write32(ctx, desc + 0x00u, 1u);
    mem_write32(ctx, desc + 0x04u, 3u);
    mem_write32(ctx, desc + 0x08u, desc + 0x0Cu);
    mem_write32(ctx, desc + 0x0Cu, mem_read32(ctx, phase));
    mem_write32(ctx, desc + 0x10u, mem_read32(ctx, phase + 4u));
    mem_write32(ctx, desc + 0x14u, mem_read32(ctx, phase + 0xCu));
    wall_set_f32(ctx, desc + 0x18u, -1.0f);
    wall_set_f32(ctx, desc + 0x1Cu, 1.0f);
    mem_write32(ctx, desc + 0x20u, 0xFFFFFFFFu);
    ctx->r[0] = anim;
    ctx->r[1] = desc;
    W_GUEST(WALL_FN_ANIM_SELECT);
}

/* the surface ALBW wrote, into the FrescoBase's free buffer, then shown
   with its matrices (fresco_surface.arm) */
static void wall_surface(Context *ctx, uint32_t control, uint32_t fresco, uint32_t ret) {
    uint32_t count = mem_read32(ctx, control + WC_TRIANGLES);
    uint32_t active = mem_read32(ctx, fresco + 0x1CCu);
    if (count == 0u || count > WALL_CTRL_TRIANGLES || active > 1u) {
        return;
    }
    uint32_t index = 1u - active;
    uint32_t s = fresco + 0x17Cu + index * 0x28u;
    uint32_t pos = mem_read32(ctx, s + 4u);
    uint32_t uv = mem_read32(ctx, s + 12u);
    uint32_t vec = mem_read32(ctx, s + 20u);
    if (!wall_heap(pos) || !wall_heap(uv) || !wall_heap(vec)) {
        return;
    }
    wall_copy(ctx, pos, control + WC_POSITIONS, count * 9u);
    wall_copy(ctx, vec, control + WC_VECTORS, count * 9u);
    wall_copy(ctx, uv, control + WC_UV, count * 6u);
    ctx->r[0] = s;
    ctx->r[1] = mem_read32(ctx, fresco + 0x178u);
    ctx->r[2] = count;
    W_GUEST(WALL_FN_FRESCO_SLOT);
    mem_write32(ctx, fresco + 0x1CCu, index);
    wall_copy(ctx, fresco + 0x80u, control + WC_SURFACE_MATRIX, 12u);
    wall_copy(ctx, fresco + 0x1F0u, control + WC_PROJECTION, 12u);
    mem_write32(ctx, fresco + 0x164u, mem_read32(ctx, fresco + 0x164u) | 0x40000000u);
    ctx->r[0] = fresco;
    W_GUEST(ALBW_FN_G3D_CALC);
}

/* the texture commands ALBW dyed: each pair binds a material's texture unit
   to commands reading a dyed copy of its texture, or back to the game's */
static void wall_bind(Context *ctx, uint32_t list, uint32_t most) {
    uint32_t count = mem_read32(ctx, list);
    if (count > most) {
        return;
    }
    for (uint32_t i = 0; i < count; i++) {
        uint32_t field = mem_read32(ctx, list + 4u + i * 8u);
        uint32_t commands = mem_read32(ctx, list + 8u + i * 8u);
        if (wall_heap(field) && wall_heap(commands) && mem_read32(ctx, field) != commands) {
            mem_write32(ctx, field, commands);
        }
    }
}

/* the other Link's way into the wall or out of it, heard where he is */
static void wall_sound(Context *ctx, uint32_t block, uint32_t control, uint32_t player, uint32_t ret) {
    uint32_t which = mem_read32(ctx, control + WC_SOUND);
    uint32_t name = which == 1u ? WALL_SE_IN : which == 2u ? WALL_SE_OUT : 0u;
    if (!name || !wall_heap(player)) {
        return;
    }
    uint32_t at = block + WALL_SCRATCH + 0x100u;
    mem_write32(ctx, at, ALBW_SOUND_VTABLE);
    mem_write32(ctx, at + 4u, name);
    mem_write32(ctx, at + 0x10u, mem_read32(ctx, control + WC_MATRIX + 12u));
    mem_write32(ctx, at + 0x14u, mem_read32(ctx, control + WC_MATRIX + 28u));
    mem_write32(ctx, at + 0x18u, mem_read32(ctx, control + WC_MATRIX + 44u));
    ctx->r[0] = player;
    ctx->r[1] = at;
    ctx->r[2] = at + 0x10u;
    ctx->r[3] = 0u;
    W_GUEST(ALBW_FN_PLAY_SOUND);
}

static int wall_same_room(Context *ctx, uint32_t control) {
    uint32_t game = mem_read32(ctx, ALBW_PTR_GAME_MGR);
    return wall_heap(game) && mem_read8(ctx, game + 0x18u) == mem_read32(ctx, control + WC_COURSE) && mem_read32(ctx, game + 0x1Cu) == mem_read32(ctx, control + WC_STAGE);
}

static void wall_slot(Context *ctx, uint32_t block, uint32_t slot, uint32_t player, uint32_t ret) {
    uint32_t state = wall_state(block, slot);
    uint32_t control = wall_control(block, slot);
    uint32_t lease = mem_read32(ctx, control + WC_LEASE);
    int wanted = mem_read32(ctx, control) == WALL_CTRL_MAGIC && lease > 0u && mem_read32(ctx, control + WC_VARIANT) < 4u && wall_same_room(ctx, control) && mem_read32(ctx, control + WC_SURFACE_SEQ) != 0u;
    if (lease > 0u) {
        mem_write32(ctx, control + WC_LEASE, lease - 1u);
    }
    uint32_t sound = mem_read32(ctx, control + WC_SOUND_SEQ);
    if (sound != mem_read32(ctx, state + WS_SOUND_SEQ)) {
        mem_write32(ctx, state + WS_SOUND_SEQ, sound);
        if (mem_read32(ctx, control) == WALL_CTRL_MAGIC && wall_same_room(ctx, control)) {
            wall_sound(ctx, block, control, player, ret);
            if (ctx->exit) {
                return;
            }
        }
    }
    if (mem_read32(ctx, state + WS_BUILT) && !wall_chain_ok(ctx, state)) {
        /* the local painting resources were rebuilt: nothing of ours that
           borrows them may be evaluated again */
        wall_hide(ctx, state, ret);
        if (ctx->exit) {
            return;
        }
        wall_destroy(ctx, block, state, ret);
        if (ctx->exit) {
            return;
        }
        wall_free_heap(ctx, block, ret);
        wall_status(ctx, state, WALL_ST_STALE);
        return;
    }
    if (!wanted) {
        wall_hide(ctx, state, ret);
        return;
    }
    if (!mem_read32(ctx, state + WS_READY)) {
        uint32_t retry = mem_read32(ctx, state + WS_RETRY);
        if (retry > 0u) {
            mem_write32(ctx, state + WS_RETRY, retry - 1u);
            return;
        }
        if (mem_read32(ctx, state + WS_BUILT)) {
            return;
        }
        wall_build(ctx, block, slot, player, ret);
        return;
    }
    uint32_t heap = mem_read32(ctx, block + WALL_HEAP_SLOT);
    uint32_t previous = wall_set_heap(ctx, heap, ret);
    if (ctx->exit) {
        return;
    }
    /* 2 and 3 are the side and front Links again, built by 0x2D1C54 (r2 = 1)
       from another resource: the same animations, in the sender's colour */
    uint32_t variant = mem_read32(ctx, control + WC_VARIANT) & 1u;
    uint32_t flat = mem_read32(ctx, state + WS_FLAT + variant * 4u);
    uint32_t other = mem_read32(ctx, state + WS_FLAT + (1u - variant) * 4u);
    uint32_t fresco = mem_read32(ctx, state + WS_FRESCO);
    uint32_t rtt = mem_read32(ctx, state + WS_RTT);
    if (mem_read32(ctx, state + WS_VARIANT_SHOWN) != variant + 1u) {
        wall_list(ctx, other, 0u, ret);
        if (ctx->exit) {
            return;
        }
        mem_write32(ctx, state + WS_VARIANT_SHOWN, variant + 1u);
        mem_write32(ctx, state + WS_PHASE_SEQ, 0u);
    }
    wall_copy(ctx, flat + 0x80u, control + WC_MATRIX, 12u);
    wall_copy(ctx, flat + 0x74u, control + WC_SCALE, 3u);
    mem_write32(ctx, flat + 0x164u, mem_read32(ctx, flat + 0x164u) | 0x40000000u);
    wall_set_f32(ctx, flat + 0x134u, 0.0f);

    uint32_t meshes = mem_read32(ctx, control + WC_MESH_COUNT);
    for (uint32_t m = 0; m < meshes && m < 64u; m++) {
        uint32_t word = m / 32u, bit = 1u << (m % 32u);
        uint32_t want = mem_read32(ctx, control + WC_MESH_MASK + word * 4u) & bit;
        uint32_t have_at = state + WS_MESHES + variant * 8u + word * 4u;
        uint32_t have = mem_read32(ctx, have_at);
        if ((have & bit) != want) {
            ctx->r[0] = flat;
            ctx->r[1] = want ? 1u : 0u;
            ctx->r[2] = m;
            W_GUEST(ALBW_FN_G3D_MESH);
            mem_write32(ctx, have_at, want ? have | bit : have & ~bit);
        }
    }

    uint32_t seq = mem_read32(ctx, control + WC_PHASE_SEQ);
    int fresh = seq != mem_read32(ctx, state + WS_PHASE_SEQ);
    mem_write32(ctx, state + WS_PHASE_SEQ, seq);
    for (uint32_t i = 0; i < 3u; i++) {
        uint32_t anim = mem_read32(ctx, state + WS_ANIMS + (variant * 3u + i) * 4u);
        uint32_t phase = control + WC_PHASES + i * WC_PHASE_SIZE;
        uint32_t index = mem_read32(ctx, phase);
        if (!wall_heap(anim)) {
            continue;
        }
        uint32_t id_at = state + WS_ANIM_IDS + (variant * 3u + i) * 4u;
        if (index != 0xFFFFFFFFu && index < 16u && mem_read32(ctx, id_at) != index) {
            wall_select(ctx, block, anim, phase, ret);
            if (ctx->exit) {
                return;
            }
            mem_write32(ctx, id_at, index);
        }
        if (fresh && index != 0xFFFFFFFFu) {
            wall_phase(ctx, anim, phase, flat, ret);
        } else {
            ctx->r[0] = anim;
            W_GUEST(WALL_FN_ANIM_ADVANCE);
            ctx->r[0] = anim;
            ctx->r[1] = flat;
            ctx->r[2] = 0u;
            W_GUEST(ALBW_FN_ANIM_EVAL);
        }
    }
    ctx->r[0] = flat;
    W_GUEST(ALBW_FN_G3D_CALC);
    /* after the material animation, so that it cannot bring the green back */
    wall_bind(ctx, control + WC_BINDING_COUNT, WALL_BINDINGS_MAX);

    uint32_t surface = mem_read32(ctx, control + WC_SURFACE_SEQ);
    if (surface != mem_read32(ctx, state + WS_SURFACE_SEQ)) {
        wall_surface(ctx, control, fresco, ret);
        if (ctx->exit) {
            return;
        }
        mem_write32(ctx, state + WS_SURFACE_SEQ, surface);
    }

    /* the flat Link is drawn only into the render target (pass 7), never
       in the ordinary passes */
    mem_write32(ctx, flat + 0x164u, mem_read32(ctx, flat + 0x164u) | 0x3Fu);
    wall_list(ctx, flat, 1u, ret);
    if (ctx->exit) {
        return;
    }
    float mirror = wall_f32(ctx, control + WC_UV_TRANSFORM);
    float offset = wall_f32(ctx, control + WC_UV_TRANSFORM + 4u);
    ctx->r[0] = fresco;
    memcpy(&ctx->vfp[0], &mirror, sizeof(mirror));
    W_GUEST(WALL_FN_FRESCO_U_SCALE);
    ctx->r[0] = fresco;
    memcpy(&ctx->vfp[0], &offset, sizeof(offset));
    W_GUEST(WALL_FN_FRESCO_U_OFFSET);
    uint32_t bound = mem_read32(ctx, rtt + 0x184u);
    if (bound != flat) {
        if (bound) {
            wall_list(ctx, bound, 0u, ret);
            if (ctx->exit) {
                return;
            }
        }
        ctx->r[0] = rtt;
        W_GUEST(WALL_FN_RTT_CLEAR);
        ctx->r[0] = rtt;
        ctx->r[1] = flat;
        ctx->r[2] = 1u;
        W_GUEST(WALL_FN_RTT_ADD);
    }
    ctx->r[0] = rtt;
    W_GUEST(WALL_FN_RTT_SHOW);
    wall_list(ctx, fresco, 1u, ret);
    if (ctx->exit) {
        return;
    }
    mem_write32(ctx, state + WS_SHOWN, 1u);
    wall_set_heap(ctx, previous, ret);
}

/* the effects the player's own Link asks for, by name, for ALBW's traces
   (which of them enter and leave a wall) */
void albw_wall_note_effect(Context *ctx, const char *name) {
    uint32_t block = wall_block(ctx);
    if (!block) {
        return;
    }
    uint32_t seq = mem_read32(ctx, block + WALL_EFX_HEAD) + 1u;
    uint32_t entry = block + WALL_EFX_BASE + (seq % WALL_EFX_CAP) * 32u;
    for (uint32_t i = 0; i < 32u; i++) {
        mem_write8(ctx, entry + i, (uint8_t)name[i]);
        if (!name[i]) {
            break;
        }
    }
    mem_write8(ctx, entry + 31u, 0u);
    mem_write32(ctx, block + WALL_EFX_HEAD, seq);
}

/* the player's own painting in the colour he wears, once Player_calc has
   evaluated its materials, which bring the game's green back */
void albw_wall_local_colour(Context *ctx) {
    uint32_t block = wall_block(ctx);
    if (!block || mem_read32(ctx, COOP_BASE) != COOP_MAGIC || mem_read32(ctx, block + WALL_ENABLED) != 1u) {
        return;
    }
    wall_bind(ctx, block + WALL_LOCAL_BINDINGS, WALL_LOCAL_MAX);
}

/* each frame, from coop_frame, on the game thread with the body heap set */
void albw_wall_frame(Context *ctx, uint32_t player, uint32_t ret) {
    uint32_t block = wall_block(ctx);
    if (!block) {
        return;
    }
    uint32_t game = mem_read32(ctx, ALBW_PTR_GAME_MGR);
    int leaving = wall_heap(game) && mem_read8(ctx, game + ALBW_OFF_GAME_SCENE_REQUEST) != 0xFFu;
    for (uint32_t slot = 0; slot < COOP_SLOTS; slot++) {
        uint32_t state = wall_state(block, slot);
        if (leaving || mem_read32(ctx, block + WALL_ENABLED) != 1u) {
            if (mem_read32(ctx, state + WS_BUILT)) {
                wall_hide(ctx, state, ret);
                if (ctx->exit) {
                    return;
                }
                wall_destroy(ctx, block, state, ret);
                if (ctx->exit) {
                    return;
                }
                wall_free_heap(ctx, block, ret);
                if (ctx->exit) {
                    return;
                }
            }
            continue;
        }
        wall_slot(ctx, block, slot, player, ret);
        if (ctx->exit) {
            return;
        }
    }
    /* the player's own painting in the colour he wears */
    if (!leaving && mem_read32(ctx, block + WALL_ENABLED) == 1u) {
        wall_bind(ctx, block + WALL_LOCAL_BINDINGS, WALL_LOCAL_MAX);
    }
    mem_write32(ctx, block + WALL_HEARTBEAT, mem_read32(ctx, block + WALL_HEARTBEAT) + 1u);
}
