#include "overrides.h"
#include "albw_eur.h"

#include <stdint.h>
#include <string.h>

/*
 * A fallen Link spectating the others (crates/zakuro/src/albw_life.rs).
 * ALBW writes the control at FRESCWLD + WLD_LIFE every frame under a lease.
 * His game then takes him out of play the way it does in its own cutscenes:
 * with Player+6BB set, Player_calc skips all of Link (no collision, no hit,
 * no knockback, nothing for enemies to touch). Every frame he is placed by
 * the game's own 0x1DE378(Player, &pos, yaw), which writes his old and new
 * position, updates his model (and so the others' Links drawn in his world)
 * and moves the cameras onto him. While an event runs (an entrance walk, a
 * text) the game gets him back to drive him. Whatever asks for his body,
 * face, held items or shadow to show is told to hide them instead.
 */

static inline int life_heap(uint32_t ptr) {
    return ptr >= ALBW_HEAP_MIN && ptr < ALBW_HEAP_MAX;
}

static uint32_t life_block(Context *ctx) {
    if (mem_read32(ctx, COOP_BASE) != COOP_MAGIC) {
        return 0u;
    }
    uint32_t block = mem_read32(ctx, COOP_WORLD_BLOCK);
    if (!life_heap(block) || (block & 0xFFFu) || mem_read32(ctx, block) != 0x53455246u || mem_read32(ctx, block + 4u) != 0x444C5743u) {
        return 0u;
    }
    return block;
}

static uint32_t life_player(Context *ctx) {
    uint32_t singleton = mem_read32(ctx, ALBW_PTR_PLAYER_SINGLETON);
    return life_heap(singleton) ? mem_read32(ctx, singleton + ALBW_OFF_PLAYER_FROM_SINGLETON) : 0u;
}

static int life_local(Context *ctx, uint32_t player) {
    return life_heap(player) && life_player(ctx) == player;
}

/* calls a routine of the game with three arguments, every register kept. it
   returns to `ret`, the caller of the overridden routine, as the other hooks
   do: whatever a routine of the game left in r14 is no return address */
static void life_call(Context *ctx, uint32_t routine, uint32_t a0, uint32_t a1, uint32_t a2, uint32_t ret) {
    uint32_t saved[16];
    uint8_t thumb = ctx->thumb;
    memcpy(saved, ctx->r, sizeof(saved));
    ctx->r[0] = a0;
    ctx->r[1] = a1;
    ctx->r[2] = a2;
    ctx->r[14] = ret;
    ctx->r[15] = routine;
    ctx->thumb = 0;
    CALL(recomp_call);
    if (ctx->exit) {
        return;
    }
    memcpy(ctx->r, saved, sizeof(saved));
    ctx->thumb = thumb;
}

static float life_f32(Context *ctx, uint32_t addr) {
    uint32_t raw = mem_read32(ctx, addr);
    float value;
    memcpy(&value, &raw, 4);
    return value;
}

static void life_set_f32(Context *ctx, uint32_t addr, float value) {
    uint32_t raw;
    memcpy(&raw, &value, 4);
    mem_write32(ctx, addr, raw);
}

static int life_spectating(Context *ctx, uint32_t block) {
    return block && mem_read32(ctx, block + LIFE_GHOST) != 0u && mem_read32(ctx, block + LIFE_LEASE) != 0u;
}

/* the game gets the Player back: events and scene changes drive him */
static int life_busy(Context *ctx) {
    uint32_t events = mem_read32(ctx, ALBW_PTR_EVENT_MGR);
    if (life_heap(events) && mem_read32(ctx, events + ALBW_OFF_EVENT_RUNNING) != 0u) {
        return 1;
    }
    uint32_t game = mem_read32(ctx, ALBW_PTR_GAME_MGR);
    return life_heap(game) && mem_read8(ctx, game + ALBW_OFF_GAME_SCENE_REQUEST) != 0xFFu;
}

/* where the world thinks Link is: the player singleton's +1C points at his
   position for every enemy, NPC and trigger (0x520F98, 652 callers). While he
   spectates it points at a copy put off by LIFE_BLIND, so they leave him be */
static void life_blind(Context *ctx, uint32_t block, uint32_t player, int blind) {
    uint32_t singleton = mem_read32(ctx, ALBW_PTR_PLAYER_SINGLETON);
    if (!life_heap(singleton)) {
        return;
    }
    uint32_t at = singleton + ALBW_OFF_SINGLETON_POS;
    uint32_t dummy = block + LIFE_DUMMY;
    uint32_t now = mem_read32(ctx, at);
    if (!blind) {
        if (now == dummy) {
            mem_write32(ctx, at, mem_read32(ctx, block + LIFE_POS_PTR));
        }
        return;
    }
    uint32_t pos = player + ALBW_OFF_ACTOR_POS;
    for (uint32_t i = 0u; i < 3u; i++) {
        float off = life_f32(ctx, block + LIFE_BLIND + i * 4u);
        life_set_f32(ctx, dummy + i * 4u, life_f32(ctx, pos + i * 4u) + (off == off ? off : 0.0f));
    }
    if (now != dummy) {
        mem_write32(ctx, block + LIFE_POS_PTR, now);
        mem_write32(ctx, at, dummy);
    }
}

static void life_give_back(Context *ctx, uint32_t block, uint32_t player) {
    if (mem_read32(ctx, block + LIFE_REMOVED) != 0u) {
        mem_write32(ctx, block + LIFE_REMOVED, 0u);
        mem_write8(ctx, player + 0x6BBu, 0u);
    }
}

/* before Player_calc: the lease counted down, the spectator kept out of play
   and on the Link he watches, or back in play once he is not */
void albw_life_frame(Context *ctx, uint32_t player, uint32_t ret) {
    if (!life_local(ctx, player)) {
        return;
    }
    uint32_t block = life_block(ctx);
    if (!block) {
        return;
    }
    mem_write32(ctx, block + LIFE_HOOK, mem_read32(ctx, block + LIFE_HOOK) + 1u);
    if (life_spectating(ctx, block)) {
        mem_write32(ctx, block + LIFE_LEASE, mem_read32(ctx, block + LIFE_LEASE) - 1u);
        mem_write32(ctx, block + LIFE_HIDDEN, 1u);
        mem_write8(ctx, player + 0x6C1u, 1u);
        mem_write8(ctx, player + 0x6BCu, 1u);
        mem_write8(ctx, player + 0x69Bu, 0u);
        mem_write8(ctx, player + 0x6A7u, 0u);
        mem_write8(ctx, player + 0x6B3u, 0u);
        uint32_t mode = mem_read32(ctx, block + LIFE_MODE);
        int busy = life_busy(ctx);
        /* during an event or a scene change the game gets him back whole: an
           entrance walk or a door needs his calc and where he really is */
        life_blind(ctx, block, player, !busy && (mode & LIFE_MODE_BLIND));
        if (busy || !(mode & LIFE_MODE_OUT)) {
            life_give_back(ctx, block, player);
        }
        if (busy) {
            return;
        }
        if ((mode & LIFE_MODE_OUT) && mem_read8(ctx, player + 0x6BBu) == 0u) {
            mem_write8(ctx, player + 0x6BBu, 1u);
            mem_write32(ctx, block + LIFE_REMOVED, 1u);
        }
        uint32_t pos = player + ALBW_OFF_ACTOR_POS;
        float x = life_f32(ctx, pos), y = life_f32(ctx, pos + 4u), z = life_f32(ctx, pos + 8u);
        float tx = life_f32(ctx, block + LIFE_TARGET);
        float ty = life_f32(ctx, block + LIFE_TARGET + 4u);
        float tz = life_f32(ctx, block + LIFE_TARGET + 8u);
        float glide = life_f32(ctx, block + LIFE_GLIDE);
        float far = life_f32(ctx, block + LIFE_FAR);
        int follow = mem_read32(ctx, block + LIFE_FOLLOW) != 0u && tx == tx && ty == ty && tz == tz && glide > 0.0f && glide < 64.0f;
        int snap = 0;
        if (follow) {
            float dx = tx - x, dz = tz - z;
            float d2 = dx * dx + dz * dz;
            if ((mode & LIFE_MODE_SNAP) && far > 0.0f && d2 > far * far) {
                /* walls or a ledge between them: put by him at once */
                snap = 1;
            } else if (d2 > glide * glide) {
                /* one glide step a frame: after a warp he lands at the entrance
                   and the camera does not take one big jump */
                float scale = glide / __builtin_sqrtf(d2);
                dx *= scale;
                dz *= scale;
            }
            x += dx;
            y = ty;
            z += dz;
        }
        if (!(x == x && y == y && z == z)) {
            return;
        }
        uint32_t yaw = mem_read32(ctx, player + ALBW_OFF_ACTOR_YAW);
        life_set_f32(ctx, block + LIFE_PLACE, x);
        life_set_f32(ctx, block + LIFE_PLACE + 4u, y);
        life_set_f32(ctx, block + LIFE_PLACE + 8u, z);
        if (mode & LIFE_MODE_OUT) {
            /* out of play his calc does not run: placed even when he stays, so
               his model update, and the others' Links in his world, run */
            life_call(ctx, ALBW_FN_PLAYER_PLACE, player, block + LIFE_PLACE, yaw, ret);
        } else if (snap) {
            /* old and new position at once, so his calc does not run him into
               the wall on the way, and the cameras put onto him */
            life_call(ctx, ALBW_FN_PLAYER_SET_POS, mem_read32(ctx, ALBW_PTR_PLAYER_SINGLETON), block + LIFE_PLACE, yaw, ret);
        } else if (follow) {
            /* only his position before his calc: the camera follows that step */
            life_set_f32(ctx, pos, x);
            life_set_f32(ctx, pos + 4u, y);
            life_set_f32(ctx, pos + 8u, z);
        }
        mem_write32(ctx, block + LIFE_SNAPS, mem_read32(ctx, block + LIFE_SNAPS) + (uint32_t)snap);
        return;
    }
    if (mem_read32(ctx, block + LIFE_HIDDEN) != 0u) {
        /* the game never resets +6C1 by itself, nor shows his shadow again */
        mem_write32(ctx, block + LIFE_HIDDEN, 0u);
        mem_write32(ctx, block + LIFE_GHOST, 0u);
        life_blind(ctx, block, player, 0);
        life_give_back(ctx, block, player);
        mem_write8(ctx, player + 0x6C1u, 0u);
        mem_write8(ctx, player + 0x6BCu, 1u);
        uint32_t shadow = mem_read32(ctx, player + 0x60Cu);
        if (life_heap(shadow)) {
            life_call(ctx, ALBW_FN_SHADOW_SHOW, shadow, 1u, 0u, ret);
        }
    }
}

/* after the game's calc: the spectator's three hit volumes (+69B, +6A7,
   +6B3), which a hit drops for its grace and the calc lifts again, stay down
   for the frame, so an enemy walking into him finds nothing to hit */
void albw_life_after(Context *ctx, uint32_t player) {
    uint32_t block = life_block(ctx);
    if (!life_spectating(ctx, block) || !life_local(ctx, player)) {
        return;
    }
    mem_write8(ctx, player + 0x69Bu, 0u);
    mem_write8(ctx, player + 0x6A7u, 0u);
    mem_write8(ctx, player + 0x6B3u, 0u);
}

static int life_is_hazard_action(uint32_t action) {
    switch (action) {
    case 0x0Au: /* IceStagger */
    case 0x0Bu: /* DamageNormalF */
    case 0x0Cu: /* DamageNormalB */
    case 0x11u: /* DamageFall */
    case 0x12u: /* DamageDrown */
    case 0x13u: /* DamageSandDrown */
    case 0x15u: /* DamageBiriBiri */
    case 0x1Du: /* DamageSwimF */
    case 0x1Eu: /* DamageSwimB */
    case 0x28u: /* DamageSceneChange */
        return 1;
    default:
        return 0;
    }
}

RECOMP_OVERRIDE(0x00291834) {
    uint32_t block = life_block(ctx);
    if (life_spectating(ctx, block) && life_heap(ctx->r[0]) && life_local(ctx, mem_read32(ctx, ctx->r[0] + 0x10u))) {
        mem_write32(ctx, block + LIFE_HAZARDS_BLOCKED, mem_read32(ctx, block + LIFE_HAZARDS_BLOCKED) + 1u);
        ctx->r[0] = 0u;
        RETURN_TO(ctx->r[14]);
    }
    CALL(RECOMP_ORIGINAL(0x00291834));
}

RECOMP_OVERRIDE(0x002D55AC) {
    uint32_t block = life_block(ctx);
    if (life_spectating(ctx, block) && life_is_hazard_action(ctx->r[1])) {
        uint32_t player = life_player(ctx);
        if (life_heap(player)) {
            uint32_t action_ctrl = mem_read32(ctx, player + ALBW_OFF_PLAYER_ACTION);
            if (life_heap(action_ctrl)) {
                uint32_t state_machine = mem_read32(ctx, action_ctrl + 0x48u);
                if (life_heap(state_machine) && ctx->r[0] == state_machine) {
                    mem_write32(ctx, block + LIFE_HAZARDS_BLOCKED, mem_read32(ctx, block + LIFE_HAZARDS_BLOCKED) + 1u);
                    ctx->r[0] = 0u;
                    RETURN_TO(ctx->r[14]);
                }
            }
        }
    }
    CALL(RECOMP_ORIGINAL(0x002D55AC));
}

/* whether `object` is a part of the spectator's own Link, from `first` on,
   `count` words of the Player */
static int life_own(Context *ctx, uint32_t object, uint32_t first, uint32_t count) {
    if (!life_heap(object)) {
        return 0;
    }
    uint32_t block = life_block(ctx);
    if (!life_spectating(ctx, block)) {
        return 0;
    }
    uint32_t player = life_player(ctx);
    if (!life_heap(player)) {
        return 0;
    }
    for (uint32_t i = 0u; i < count; i++) {
        if (mem_read32(ctx, player + first + i * 4u) == object) {
            return 1;
        }
    }
    return 0;
}

/*
 * 0x2927C8(ActionCtrl, HitBoxCtrl, event running), called by Player_calc at
 * 0x1DE680: the hits Link takes. While an event runs it lets them all go
 * (0x292C44), so a spectator's Link is handled as if one ran and an enemy
 * walking into him no longer knocks him back.
 */
RECOMP_OVERRIDE(0x002927C8) {
    uint32_t action = ctx->r[0];
    uint32_t block = life_block(ctx);
    uint32_t injected_hit = 0u;
    if (block && life_heap(action) && life_local(ctx, mem_read32(ctx, action + 0x10u))) {
        uint32_t req = mem_read32(ctx, block + BOMB_HIT_REQ_SEQ);
        uint32_t ack = mem_read32(ctx, block + BOMB_HIT_ACK_SEQ);
        if (ctx->r[2] != 0u) {
            if (req != ack) {
                mem_write32(ctx, block + BOMB_HIT_ACK_SEQ, req);
            }
        } else if (life_spectating(ctx, block)) {
            ctx->r[2] = 1u;
            if (req != ack) {
                mem_write32(ctx, block + BOMB_HIT_ACK_SEQ, req);
            }
        } else if (req != 0u && req != ack) {
            mem_write32(ctx, block + BOMB_HIT_ACK_SEQ, req);
            uint32_t hit_recv = mem_read32(ctx, action + 0x1Cu);
            if (life_heap(hit_recv) && mem_read8(ctx, hit_recv + 0x16Bu) == 0u) {
                mem_write32(ctx, hit_recv + 0x170u, mem_read32(ctx, block + BOMB_HIT_DIR + 0u));
                mem_write32(ctx, hit_recv + 0x174u, mem_read32(ctx, block + BOMB_HIT_DIR + 4u));
                mem_write32(ctx, hit_recv + 0x178u, mem_read32(ctx, block + BOMB_HIT_DIR + 8u));
                mem_write8(ctx, hit_recv + 0x16Bu, 1u);
                mem_write32(ctx, block + BOMB_HIT_APPLIED, mem_read32(ctx, block + BOMB_HIT_APPLIED) + 1u);
                injected_hit = hit_recv;
            }
        }
    }
    CALL(RECOMP_ORIGINAL(0x002927C8));
    if (!ctx->exit && injected_hit) {
        mem_write8(ctx, injected_hit + 0x16Bu, 0u);
    }
}

/* (body, shown) */
RECOMP_OVERRIDE(0x0028C054) {
    if (ctx->r[1] != 0u && life_own(ctx, ctx->r[0], ALBW_OFF_PLAYER_BODY, 1u)) {
        ctx->r[1] = 0u;
    }
    CALL(RECOMP_ORIGINAL(0x0028C054));
}

/* (face, shown) */
RECOMP_OVERRIDE(0x002D16AC) {
    if (ctx->r[1] != 0u && life_own(ctx, ctx->r[0], 0x604u, 1u)) {
        ctx->r[1] = 0u;
    }
    CALL(RECOMP_ORIGINAL(0x002D16AC));
}

/* (held item, shown) */
RECOMP_OVERRIDE(0x002D4164) {
    if (ctx->r[1] != 0u && life_own(ctx, ctx->r[0], 0x630u, 0x19u)) {
        ctx->r[1] = 0u;
    }
    CALL(RECOMP_ORIGINAL(0x002D4164));
}

/* (shadow, shown) */
RECOMP_OVERRIDE(0x00151148) {
    if (ctx->r[1] != 0u && life_own(ctx, ctx->r[0], 0x60Cu, 1u)) {
        ctx->r[1] = 0u;
    }
    CALL(RECOMP_ORIGINAL(0x00151148));
}

/*
 * 0x1DD530(Player), called only by Player::updateModel at 0x1DCC34: prepares
 * Link's model and shows his body. A spectator is hidden right after with the
 * hiding half of 0x1DC844 (body, face, held items, shadow), for whatever was
 * shown before the overrides above could turn it.
 */
RECOMP_OVERRIDE(0x001DD530) {
    uint32_t player = ctx->r[0];
    uint32_t ret = ctx->r[14];
    CALL(RECOMP_ORIGINAL(0x001DD530));
    if (ctx->exit || !life_local(ctx, player) || !life_spectating(ctx, life_block(ctx))) {
        return;
    }
    uint32_t body = mem_read32(ctx, player + ALBW_OFF_PLAYER_BODY);
    if (life_heap(body)) {
        life_call(ctx, ALBW_FN_BODY_SHOW, body, 0u, 0u, ret);
        if (ctx->exit) {
            return;
        }
    }
    uint32_t face = mem_read32(ctx, player + 0x604u);
    if (life_heap(face)) {
        life_call(ctx, ALBW_FN_FACE_SHOW, face, 0u, 0u, ret);
        if (ctx->exit) {
            return;
        }
    }
    for (uint32_t i = 0u; i < 0x19u; i++) {
        uint32_t item = mem_read32(ctx, player + 0x630u + i * 4u);
        if (life_heap(item)) {
            life_call(ctx, ALBW_FN_ITEM_SHOW, item, 0u, 0u, ret);
            if (ctx->exit) {
                return;
            }
        }
    }
    uint32_t shadow = mem_read32(ctx, player + 0x60Cu);
    if (life_heap(shadow)) {
        life_call(ctx, ALBW_FN_SHADOW_SHOW, shadow, 0u, 0u, ret);
    }
}
