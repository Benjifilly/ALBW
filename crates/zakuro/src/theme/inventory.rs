//! Inventory sprites, drawn on a 20 pixel grid. The cloth and the liquid
//! share the game's swatch, including the distinction between both reds.
use crate::{albw_dye, settings::LinkColour};
use egui::{Color32, ColorImage, Id, Painter, Pos2, Rect, TextureHandle, TextureOptions, Vec2};

const SIDE: usize = 20;
type Pixels = [&'static [u8; SIDE]; SIDE];

const TUNIC: Pixels = [
    b"....................",
    b"......########......",
    b"....##h#bb#w+h##....",
    b"...#h++gwwgg++==#...",
    b"..#h+==+gg+===-=-#..",
    b".#h+==-====+=--==-#.",
    b"#h+==-#=gg===-#-=--#",
    b"#++=-#h=++===-d#--d#",
    b".#g-##+======-d##g#.",
    b"..##.#-=====--#..#..",
    b".....##########.....",
    b".....#lb#wgg#b#.....",
    b".....#bb#gbg#b#.....",
    b"....#d--#ggg#dd#....",
    b"....#+===-===--#....",
    b"...#h+==-=+==-d-#...",
    b"...#++=-==+==--d#...",
    b"....#==--====-d#....",
    b".....##########.....",
    b"....................",
];

const MAIL: Pixels = [
    b"....................",
    b"......########......",
    b"...###g#dd#ggg###...",
    b"..#wgh+g##gg=++gg#..",
    b".#wh++==gg==-=====#.",
    b".#++=-#=++==--#=--#.",
    b"#gggg#h+=gg==-d#ggg#",
    b"#smms#++gwwg=-d#sms#",
    b".#ms#d===gg==-d#sm#.",
    b"..##.#-=====--#.##..",
    b".....##########.....",
    b".....#lb#wgg#b#.....",
    b".....#bb#gbg#b#.....",
    b"....#d--#ggg#dd#....",
    b"....#h+==-===--#....",
    b"...#h+==-==+=--d#...",
    b"...#gg++-==+-dgg#...",
    b"...#smggggggggms#...",
    b"....############....",
    b"....................",
];

const DYE: Pixels = [
    b".......######.......",
    b".......#gllb#.......",
    b"......#wggllb#......",
    b"......#wwssmm#......",
    b".......#wssm#.......",
    b"......##wssm##......",
    b".....#wwsssssM#.....",
    b"....#wswwsssssM#....",
    b"...#wsww++++++sM#...",
    b"...#wwwh++====-m#...",
    b"..#wswh+====+=-dM#..",
    b"..#ws++===+==--dM#..",
    b"..#wsh+=====--ddM#..",
    b"..#ss+======--ddM#..",
    b"...#s+====---ddM#...",
    b"...#ms==---dddmM#...",
    b"....#ms++===-mM#....",
    b".....#MssssmmM#.....",
    b"......########......",
    b"....................",
];

fn item(colour: LinkColour, bottle: bool) -> ColorImage {
    let sprite = match (bottle, colour.skin()) {
        (true, _) => &DYE,
        (_, LinkColour::Blue | LinkColour::MailRed) => &MAIL,
        _ => &TUNIC,
    };
    let [r, g, b] = albw_dye::swatch(colour);
    let base = Color32::from_rgb(r, g, b);
    let shade = |other, t| super::lerp_color(base, other, t);
    let dark = Color32::from_rgb(27, 16, 43);
    let light = Color32::from_rgb(255, 249, 183);
    let mut image = ColorImage::filled([SIDE; 2], Color32::TRANSPARENT);
    for (out, &pixel) in image.pixels.iter_mut().zip(sprite.iter().flat_map(|row| row.iter())) {
        *out = match pixel {
            b'.' => Color32::TRANSPARENT,
            b'#' => Color32::from_rgb(40, 23, 24),
            b'w' => Color32::from_rgb(255, 255, 240),
            b's' => Color32::from_rgb(192, 230, 229),
            b'm' => Color32::from_rgb(124, 149, 168),
            b'M' => Color32::from_rgb(77, 74, 99),
            b'g' => Color32::from_rgb(255, 206, 80),
            b'l' => Color32::from_rgb(195, 106, 51),
            b'b' => Color32::from_rgb(107, 50, 26),
            b'h' => shade(light, 0.66),
            b'+' => shade(light, 0.28),
            b'=' => base,
            b'-' => shade(dark, 0.33),
            b'd' => shade(dark, 0.63),
            _ => unreachable!(),
        };
    }
    image
}

fn draw(p: &Painter, center: Pos2, size: f32, colour: LinkColour, bottle: bool) {
    let id = Id::new(("wardrobe sprite", colour.id(), bottle));
    let ctx = p.ctx();
    let texture = ctx.data_mut(|d| d.get_temp::<TextureHandle>(id)).unwrap_or_else(|| {
        let handle = ctx.load_texture("wardrobe", item(colour, bottle), TextureOptions::NEAREST);
        ctx.data_mut(|d| d.insert_temp(id, handle.clone()));
        handle
    });
    let pixels = ctx.pixels_per_point();
    let actual = (size * pixels).round() / pixels;
    let rect = Rect::from_center_size(center, Vec2::splat(actual));
    let aligned = rect.translate((rect.min.to_vec2() * pixels).round() / pixels - rect.min.to_vec2());
    p.image(texture.id(), aligned, Rect::from_min_max(Pos2::ZERO, egui::pos2(1.0, 1.0)), Color32::WHITE);
}

pub fn tunic(p: &Painter, center: Pos2, size: f32, colour: LinkColour) {
    draw(p, center, size, colour, false);
}

fn choice(p: &Painter, center: Pos2, size: f32, colour: LinkColour) {
    draw(p, center, size, colour, !colour.from_game());
}

/// The equipped item has a permanent check. The four corners follow the
/// cursor independently so gamepad users can inspect another dye.
pub fn slot(p: &Painter, r: Rect, colour: LinkColour, name: &str, selected: bool, hot: bool) {
    use egui::{vec2, Align2, Stroke, StrokeKind};
    let ink = Color32::from_rgb(63, 37, 17);
    let fill = match (selected, hot) {
        (true, _) => Color32::from_rgb(255, 227, 151),
        (_, true) => Color32::from_rgb(243, 209, 147),
        _ => Color32::from_rgb(206, 166, 101),
    };
    p.rect_filled(r.translate(vec2(0.0, 2.0)), 6, Color32::from_rgb(22, 14, 11));
    p.rect(r, 6, fill, Stroke::new(1.5, if selected { super::TEXT } else { Color32::from_rgb(156, 109, 57) }), StrokeKind::Inside);
    // A light worn edge and a darker lip at the foot of the wooden slot.
    let inset = r.shrink(2.0);
    super::vertical_gradient(p, inset, super::tint(255, 246, 182, 38), super::tint(96, 43, 9, 18));
    let edge = vec2(4.0, 0.0);
    p.line_segment([inset.left_top() + edge, inset.right_top() - edge], Stroke::new(1.0, super::tint(255, 244, 191, 131)));
    p.line_segment([inset.left_bottom() + edge, inset.right_bottom() - edge], Stroke::new(2.0, super::tint(76, 35, 9, 45)));
    let narrow = r.width() < 81.0;
    let short = r.height() < 60.0;
    let size = if narrow {
        11.5
    } else if short {
        12.5
    } else {
        14.0
    };
    let label = p.layout_no_wrap(name.to_owned(), super::semibold(size), ink);
    let (center, side, caption) = if short {
        let side = (r.width() - label.size().x - 11.0).min(r.height() - 6.0).clamp(0.0, 36.0);
        let side = if side < 16.0 { 0.0 } else { side };
        let dx = if side > 0.0 { (side + 4.0) * 0.5 } else { 0.0 };
        (r.center() - vec2(label.size().x * 0.5 + 2.0, 0.0), side, r.center() + vec2(dx, 0.0))
    } else {
        let side = (r.height() - 24.0).min(r.width() - 10.0).min(if colour.from_game() { 60.0 } else { 51.0 });
        (r.center() - vec2(0.0, 8.0), side, r.center_bottom() - vec2(0.0, 13.0))
    };
    if side > 0.0 {
        if !short {
            let at = center + vec2(0.0, side * 0.41);
            p.add(egui::epaint::EllipseShape::filled(at, vec2(side * 0.32, side * 0.054), super::tint(76, 39, 12, 72)));
        }
        choice(p, center, side, colour);
    }
    p.galley(Align2::CENTER_CENTER.anchor_size(caption, label.size()).min, label, ink);
    if selected {
        let at = r.right_top() + if short { vec2(-4.0, 4.0) } else { vec2(-11.0, 11.0) };
        p.circle_filled(at, 7.0, Color32::from_rgb(57, 78, 35));
        super::icon_check(p, at, 9.0, Color32::WHITE);
    }
    if hot {
        let frame = r.expand(1.0);
        for dx in [-1.0, 1.0] {
            for dy in [-1.0, 1.0] {
                let corner = frame.center() + frame.size() * vec2(dx, dy) * 0.5;
                let arm = 0.22 * r.height().min(60.0);
                let path = vec![corner - vec2(dx * arm, 0.0), corner, corner - vec2(0.0, dy * arm)];
                p.add(egui::Shape::line(path.clone(), Stroke::new(5.0, ink)));
                p.add(egui::Shape::line(path, Stroke::new(2.5, Color32::from_rgb(255, 252, 214))));
            }
        }
    }
}
