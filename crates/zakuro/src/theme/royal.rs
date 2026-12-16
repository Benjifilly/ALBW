//! Painted title screen and the lighter trim used inside the game.
use super::{load_cached_texture, tint, Tone, OCHRE, OCHRE_BRIGHT};
use egui::{pos2, vec2, Color32, CornerRadius, Painter, Pos2, Rect, Stroke, StrokeKind, Vec2};

const ATLAS: &[u8] = include_bytes!("../../assets/royal.png");
const BRASS: Color32 = Color32::from_rgb(193, 122, 49);
const LIGHT: Color32 = Color32::from_rgb(255, 227, 151);

fn textured(p: egui::TextureId, rect: Rect, radius: impl Into<CornerRadius>, source: Rect, color: Color32) -> egui::epaint::RectShape {
    // Sample within the tile even at fractional display scales.
    let uv = source.shrink(1.0);
    let at = |v: Pos2| pos2(v.x / 1024.0, v.y / 1792.0);
    egui::epaint::RectShape::filled(rect, radius, color).with_texture(p, Rect::from_min_max(at(uv.min), at(uv.max)))
}

fn paint(p: &Painter, rect: Rect, radius: impl Into<CornerRadius>, source: Rect, color: Color32) {
    if !rect.is_positive() || !rect.intersects(p.clip_rect()) {
        return;
    }
    let atlas = load_cached_texture(p.ctx(), "fresc_royal", ATLAS, [4, 7]);
    p.add(textured(atlas.id(), rect, radius, source, color));
}

fn tile(index: u8) -> Rect {
    Rect::from_min_size(pos2(f32::from(index % 4) * 256.0, f32::from(index / 4) * 256.0), Vec2::splat(256.0))
}

pub fn crest(p: &Painter, center: Pos2, width: f32) {
    paint(p, Rect::from_center_size(center, Vec2::splat(width)), 0, tile(12), Color32::WHITE);
}

#[derive(Copy, Clone)]
pub enum Glyph {
    Book,
    Shirt,
    Players,
    Settings,
    Home,
}

pub fn glyph(p: &Painter, center: Pos2, side: f32, glyph: Glyph, color: Color32) {
    let source = Rect::from_min_size(pos2(glyph as u8 as f32 * 64.0, 1692.0), Vec2::splat(64.0));
    paint(p, Rect::from_center_size(center, Vec2::splat(side)), 0, source, color);
}

/// The trim is outside the content rect so existing scroll and hit areas stay unchanged.
pub fn panel(p: &Painter, rect: Rect) {
    p.add(surface(rect));
    rim(p, rect);
}

pub(super) fn surface(rect: Rect) -> egui::epaint::RectShape {
    egui::epaint::RectShape::filled(rect, 10, super::PANEL)
}

pub(super) fn rim(p: &Painter, rect: Rect) {
    p.rect_stroke(rect.expand(2.5), 13, Stroke::new(4.0, Color32::from_rgb(35, 22, 16)), StrokeKind::Middle);
    p.rect_stroke(rect.expand(1.0), 11, Stroke::new(1.5, Color32::from_rgb(202, 161, 98)), StrokeKind::Middle);
}

pub fn header(p: &Painter, r: Rect) {
    let corners = CornerRadius { nw: 10, ne: 10, sw: 0, se: 0 };
    p.rect_filled(r, corners, super::PANEL_HEADER);
    p.line_segment([r.left_bottom(), r.right_bottom()], Stroke::new(1.0, super::LINE));
}

/// Actions within the menus. The bright fill is reserved for the main action.
pub fn action(p: &Painter, r: Rect, tone: Tone, hot: bool, down: bool) {
    let (fill, edge) = match tone {
        Tone::Primary => (if hot { LIGHT } else { Color32::from_rgb(242, 190, 96) }, LIGHT),
        Tone::Danger => (tint(161, 51, 36, if hot { 225 } else { 124 }), tint(236, 119, 90, 145)),
        _ if hot => (super::RAISED_HOVER, OCHRE),
        _ => (tint(235, 184, 107, 24), super::LINE),
    };
    p.rect(r, 5, fill, Stroke::new(1.0, edge), StrokeKind::Inside);
    if down {
        p.rect_filled(r, 5, Color32::from_black_alpha(42));
    }
}

pub fn button(p: &Painter, r: Rect, tone: Tone, hot: bool, down: bool) {
    let (index, edge) = match tone {
        Tone::Primary => (15, LIGHT),
        _ => (19, if hot { OCHRE_BRIGHT } else { BRASS }),
    };
    let radius = (r.height() * 0.2).clamp(4.0, 9.0);
    p.rect_filled(r.translate(vec2(0.0, 1.5)), radius, Color32::from_black_alpha(155));
    paint(p, r, radius, tile(index), Color32::from_gray(if down { 204 } else { 255 }));
    if hot && !down {
        p.rect_filled(r, radius, tint(255, 221, 130, 35));
    }
    p.rect_stroke(r, radius, Stroke::new(1.35, edge), StrokeKind::Inside);
    let line = |y, color| p.line_segment([pos2(r.left() + radius, y), pos2(r.right() - radius, y)], Stroke::new(1.0, color));
    line(r.top() + 2.0, tint(255, 239, 177, if tone == Tone::Primary { 165 } else { 57 }));
    line(r.bottom() - 2.0, tint(43, 14, 2, 112));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn title_art_and_glyphs_fit_the_atlas() {
        use image::GenericImageView;
        let image = image::load_from_memory(ATLAS).unwrap();
        assert_eq!(image.dimensions(), (1024, 1792));
        for index in [12, 15, 19] {
            let at = tile(index).center();
            assert!(image.get_pixel(at.x as u32, at.y as u32)[3] > 0);
        }
        for i in 0..5 {
            assert!((0..64).any(|x| (0..64).any(|y| image.get_pixel(i * 64 + x, 1692 + y)[3] != 0)));
        }
    }
}
