//! ALBW's look: palette, fonts, the backdrop, the game's own icon as its
//! emblem, and the widgets the menus are built from.

pub mod royal;
pub mod inventory;

use std::sync::Arc;

use egui::text::{LayoutJob, TextFormat};
use egui::{
    pos2, vec2, Align, Align2, Color32, CornerRadius, EventFilter, FontFamily, FontId, Galley, Id, Key, Layout, Margin, Mesh, Painter, Pos2, Rect, Response, Sense, Shadow, Shape, Stroke,
    StrokeKind, TextureHandle, TextureOptions, Ui, UiBuilder, Vec2,
};

pub const APP_NAME: &str = "ALBW";
pub const APP_TAGLINE: &str = "Native PC Port";
pub const APP_VERSION: &str = "0.2.5";

const fn premultiply(c: u8, a: u8) -> u8 {
    ((c as u16 * a as u16 + 127) / 255) as u8
}

/// A color with transparency, from its straight components.
pub const fn tint(r: u8, g: u8, b: u8, a: u8) -> Color32 {
    Color32::from_rgba_premultiplied(premultiply(r, a), premultiply(g, a), premultiply(b, a), a)
}

pub const INK: Color32 = Color32::from_rgb(44, 18, 5);
pub const SURFACE: Color32 = Color32::from_rgb(57, 26, 10);
pub const PANEL: Color32 = Color32::from_rgb(52, 37, 27);
pub const PANEL_HEADER: Color32 = Color32::from_rgb(39, 27, 21);
pub const SCRIM: Color32 = tint(21, 8, 3, 174);
pub const RAISED: Color32 = tint(25, 16, 11, 96);
pub const RAISED_HOVER: Color32 = tint(192, 128, 50, 93);
pub const LINE: Color32 = tint(235, 199, 144, 58);
pub const LINE_STRONG: Color32 = tint(255, 197, 107, 145);

pub const TEXT: Color32 = Color32::from_rgb(255, 239, 206);
pub const TEXT_DIM: Color32 = Color32::from_rgb(241, 205, 157);
pub const TEXT_FAINT: Color32 = Color32::from_rgb(210, 170, 126);

pub const OCHRE: Color32 = Color32::from_rgb(243, 181, 81);
pub const OCHRE_BRIGHT: Color32 = Color32::from_rgb(255, 222, 146);
pub const OCHRE_DEEP: Color32 = Color32::from_rgb(153, 85, 32);
pub const OCHRE_LINE: Color32 = tint(247, 181, 83, 163);
pub const OCHRE_WASH: Color32 = tint(246, 170, 52, 48);
pub const VIOLET: Color32 = Color32::from_rgb(132, 114, 214);
pub const VIOLET_BRIGHT: Color32 = Color32::from_rgb(210, 185, 255);
pub const GOOD: Color32 = Color32::from_rgb(173, 224, 139);
pub const BAD: Color32 = Color32::from_rgb(255, 158, 125);

pub const ROW_HEIGHT: f32 = 34.0;
pub const RADIUS: u8 = 8;

const WORDMARK: &str = "albw-wordmark";
const HUD: &str = "albw-hud";
const SEMIBOLD: &str = "fresc-semibold";
const DISPLAY: &str = "fresc-display";
const DISPLAY_ITALIC: &str = "fresc-display-italic";

const BACKDROP_BYTES: &[u8] = include_bytes!("../assets/fresc_backdrop.jpg");
const GAME_ICON: &str = "fresc_game_icon";

/// Shrink long translated labels before clipping at a single line.
pub fn fit(painter: &Painter, text: String, mut font: FontId, color: Color32, width: f32) -> Arc<egui::Galley> {
    let galley = painter.layout_no_wrap(text.clone(), font.clone(), color);
    if galley.size().x <= width {
        return galley;
    }
    font.size = (font.size * width / galley.size().x).max(font.size.min(11.0));
    let mut job = LayoutJob::simple_singleline(text, font, color);
    job.wrap = egui::text::TextWrapping::truncate_at_width(width.max(1.0));
    painter.layout_job(job)
}

pub fn regular(size: f32) -> FontId {
    FontId::proportional(size)
}

pub fn hud(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(HUD.into()))
}

pub fn semibold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(SEMIBOLD.into()))
}

pub fn wordmark(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(WORDMARK.into()))
}

pub fn display(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(DISPLAY.into()))
}

/// The serif's italic, for the headings of sections.
pub fn display_italic(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(DISPLAY_ITALIC.into()))
}

pub fn mono(size: f32) -> FontId {
    FontId::monospace(size)
}

/// Interface and HUD typefaces available on the player's system.
fn brand_font_files() -> [Option<Vec<u8>>; 5] {
    #[cfg(windows)]
    {
        let folder = std::path::PathBuf::from(std::env::var_os("WINDIR").unwrap_or_else(|| "C:\\Windows".into())).join("Fonts");
        let read = |name: &str| std::fs::read(folder.join(name)).ok();
        [read("segoeui.ttf"), read("seguisb.ttf"), read("pala.ttf"), read("palai.ttf"), read("ARLRDBD.TTF").or_else(|| read("segoeuib.ttf"))]
    }
    #[cfg(not(windows))]
    {
        [None, None, None, None, None]
    }
}

/// egui's fonts with ALBW's families on top, then `extra` to fall back on for the scripts they lack.
pub fn font_definitions(extra: Vec<Vec<u8>>) -> egui::FontDefinitions {
    let mut fonts = egui::FontDefinitions::default();
    let base = fonts.families.get(&FontFamily::Proportional).cloned().unwrap_or_default();
    let [regular, semibold, display, italic, hud] = brand_font_files();

    let add = |fonts: &mut egui::FontDefinitions, name: &str, bytes: Option<Vec<u8>>| -> Option<String> {
        let bytes = bytes?;
        fonts.font_data.insert(name.to_owned(), Arc::new(egui::FontData::from_owned(bytes)));
        Some(name.to_owned())
    };
    let regular = add(&mut fonts, "fresc-ui", regular);
    let semibold = add(&mut fonts, "fresc-ui-semibold", semibold).or_else(|| regular.clone());
    let display = add(&mut fonts, "fresc-serif", display);
    let italic = add(&mut fonts, "fresc-serif-italic", italic).or_else(|| display.clone());

    let mut proportional = base.clone();
    if let Some(name) = &regular {
        proportional.insert(0, name.clone());
    }
    let mut strong = proportional.clone();
    if let Some(name) = &semibold {
        strong.retain(|font| font != name);
        strong.insert(0, name.clone());
    }
    let mut rounded = strong.clone();
    if let Some(name) = add(&mut fonts, HUD, hud) {
        rounded.insert(0, name);
    }
    fonts.families.insert(FontFamily::Name(HUD.into()), rounded);
    let mut serif = proportional.clone();
    if let Some(name) = &display {
        serif.insert(0, name.clone());
    }
    let mut slanted = proportional.clone();
    if let Some(name) = &italic {
        slanted.insert(0, name.clone());
    }
    let mut title = serif.clone();
    fonts.font_data.insert(WORDMARK.into(), Arc::new(egui::FontData::from_static(include_bytes!("../assets/Cinzel-ExtraBold.ttf"))));
    title.insert(0, WORDMARK.into());
    fonts.families.insert(FontFamily::Name(WORDMARK.into()), title);
    fonts.families.insert(FontFamily::Proportional, proportional);
    fonts.families.insert(FontFamily::Name(SEMIBOLD.into()), strong);
    fonts.families.insert(FontFamily::Name(DISPLAY.into()), serif);
    fonts.families.insert(FontFamily::Name(DISPLAY_ITALIC.into()), slanted);

    for (i, font) in extra.into_iter().enumerate() {
        let name = format!("system {i}");
        // epaint centers the fallback face including its line gap, but the
        // glyph baseline omits the top half of that gap (notably Yu Gothic).
        use ab_glyph::{Font, FontRef};
        let offset = FontRef::try_from_slice(&font).ok().and_then(|face| {
            face.units_per_em().map(|em| (face.line_gap_unscaled() / (2.0 * em)).clamp(0.0, 0.3))
        }).unwrap_or_default();
        let mut data = egui::FontData::from_owned(font);
        data.tweak.y_offset_factor = offset;
        fonts.font_data.insert(name.clone(), Arc::new(data));
        for family in fonts.families.values_mut() {
            family.push(name.clone());
        }
    }
    fonts
}

/// ALBW's fonts and look on an egui context, `extra` being fonts to fall back on.
pub fn install(ctx: &egui::Context, extra: Vec<Vec<u8>>) {
    ctx.set_fonts(font_definitions(extra));
    apply(ctx);
}

/// ALBW's colors, spacing and text sizes on an egui context.
pub fn apply(ctx: &egui::Context) {
    ctx.set_theme(egui::Theme::Dark);
    ctx.all_styles_mut(|style| {
        let mut visuals = egui::Visuals::dark();
        visuals.override_text_color = None;
        visuals.weak_text_color = Some(TEXT_DIM);
        visuals.panel_fill = INK;
        visuals.window_fill = SURFACE;
        visuals.faint_bg_color = RAISED;
        visuals.extreme_bg_color = Color32::from_rgb(35, 14, 5);
        visuals.code_bg_color = RAISED;
        visuals.hyperlink_color = OCHRE_BRIGHT;
        visuals.warn_fg_color = OCHRE;
        visuals.error_fg_color = BAD;
        visuals.window_corner_radius = CornerRadius::same(10);
        visuals.menu_corner_radius = CornerRadius::same(8);
        visuals.window_stroke = Stroke::new(1.0, LINE_STRONG);
        visuals.window_shadow = Shadow { offset: [0, 12], blur: 32, spread: 0, color: Color32::from_black_alpha(160) };
        visuals.popup_shadow = Shadow { offset: [0, 6], blur: 18, spread: 0, color: Color32::from_black_alpha(150) };
        visuals.selection = egui::style::Selection { bg_fill: tint(217, 165, 82, 70), stroke: Stroke::new(1.0, OCHRE_BRIGHT) };
        visuals.interact_cursor = Some(egui::CursorIcon::PointingHand);
        visuals.slider_trailing_fill = true;
        visuals.handle_shape = egui::style::HandleShape::Circle;
        visuals.striped = false;

        let radius = CornerRadius::same(6);
        let widget = |bg: Color32, stroke: Stroke, fg: Color32, expansion: f32| egui::style::WidgetVisuals {
            bg_fill: bg,
            weak_bg_fill: bg,
            bg_stroke: stroke,
            corner_radius: radius,
            fg_stroke: Stroke::new(1.0, fg),
            expansion,
        };
        visuals.widgets.noninteractive = widget(Color32::TRANSPARENT, Stroke::new(1.0, LINE), TEXT, 0.0);
        visuals.widgets.inactive = widget(RAISED, Stroke::new(1.0, LINE_STRONG), TEXT, 0.0);
        visuals.widgets.hovered = widget(RAISED_HOVER, Stroke::new(1.0, OCHRE_LINE), TEXT, 0.0);
        visuals.widgets.active = widget(OCHRE_WASH, Stroke::new(1.0, OCHRE), OCHRE_BRIGHT, 0.0);
        visuals.widgets.open = widget(RAISED_HOVER, Stroke::new(1.0, OCHRE_LINE), TEXT, 0.0);

        style.visuals = visuals;
        style.spacing.item_spacing = vec2(8.0, 6.0);
        style.spacing.button_padding = vec2(12.0, 6.0);
        style.spacing.interact_size = vec2(36.0, 26.0);
        style.spacing.window_margin = Margin::same(16);
        style.spacing.menu_margin = Margin::same(6);
        style.spacing.slider_width = 150.0;
        style.spacing.scroll = egui::style::ScrollStyle {
            bar_width: 5.0,
            floating_width: 3.0,
            floating_allocated_width: 0.0,
            bar_inner_margin: 3.0,
            bar_outer_margin: 2.0,
            dormant_background_opacity: 0.0,
            dormant_handle_opacity: 0.18,
            active_background_opacity: 0.0,
            active_handle_opacity: 0.45,
            interact_background_opacity: 0.1,
            interact_handle_opacity: 0.75,
            ..egui::style::ScrollStyle::floating()
        };

        use egui::TextStyle;
        style.text_styles = [
            (TextStyle::Small, regular(11.5)),
            (TextStyle::Body, regular(13.5)),
            (TextStyle::Button, regular(13.5)),
            (TextStyle::Heading, semibold(17.0)),
            (TextStyle::Monospace, mono(12.0)),
        ]
        .into();
    });
}

fn load_cached_texture(ctx: &egui::Context, key: &'static str, bytes: &[u8], fallback_size: [usize; 2]) -> TextureHandle {
    let id = Id::new(key);
    if let Some(cached) = ctx.data_mut(|data| data.get_temp::<TextureHandle>(id)) {
        return cached;
    }
    let side = ctx.input(|input| input.max_texture_side) as u32;
    let image = match image::load_from_memory(bytes) {
        Ok(decoded) => {
            let decoded = if decoded.width().max(decoded.height()) > side { decoded.resize(side, side, image::imageops::FilterType::Triangle) } else { decoded };
            let rgba = decoded.to_rgba8();
            egui::ColorImage::from_rgba_unmultiplied([rgba.width() as usize, rgba.height() as usize], rgba.as_raw())
        }
        Err(_) => egui::ColorImage::filled(fallback_size, INK),
    };
    let handle = ctx.load_texture(key, image, TextureOptions::LINEAR);
    ctx.data_mut(|data| data.insert_temp(id, handle.clone()));
    handle
}

/// The title screen's default backdrop, Thomas Cole's The Departure (2560x1440).
pub fn backdrop(ctx: &egui::Context) -> TextureHandle {
    load_cached_texture(ctx, "fresc_backdrop", BACKDROP_BYTES, [64, 36])
}

/// Takes the game's own icon, RGBA and `side` pixels square, read from the
/// player's copy, as the emblem. ALBW carries no picture of the game.
pub fn set_game_icon(ctx: &egui::Context, rgba: &[u8], side: usize) {
    let Some(icon) = image::RgbaImage::from_raw(side as u32, side as u32, rgba.to_vec()) else { return };
    let large = image::imageops::resize(&icon, side as u32 * 4, side as u32 * 4, image::imageops::FilterType::CatmullRom);
    let picture = egui::ColorImage::from_rgba_unmultiplied([large.width() as usize, large.height() as usize], large.as_raw());
    let handle = ctx.load_texture(GAME_ICON, picture, TextureOptions::LINEAR);
    ctx.data_mut(|data| data.insert_temp(Id::new(GAME_ICON), handle));
}

/// The game's icon, once a copy of it was found.
pub fn game_icon(ctx: &egui::Context) -> Option<TextureHandle> {
    ctx.data_mut(|data| data.get_temp::<TextureHandle>(Id::new(GAME_ICON)))
}

/// The game's icon as the window's.
pub fn window_icon(rgba: &[u8], side: usize) -> Option<winit::window::Icon> {
    winit::window::Icon::from_rgba(rgba.to_vec(), side as u32, side as u32).ok()
}

/// The game's icon as a Windows .ico, at its own size and at 256 pixels,
/// which the build links into the executable when it finds one.
pub fn icon_file(rgba: &[u8], side: usize) -> Option<Vec<u8>> {
    let icon = image::RgbaImage::from_raw(side as u32, side as u32, rgba.to_vec())?;
    let large = image::imageops::resize(&icon, 256, 256, image::imageops::FilterType::CatmullRom);
    let mut pictures = Vec::new();
    for picture in [icon, large] {
        let mut png = std::io::Cursor::new(Vec::new());
        picture.write_to(&mut png, image::ImageFormat::Png).ok()?;
        pictures.push((picture.width(), png.into_inner()));
    }
    let mut file = Vec::new();
    file.extend_from_slice(&[0, 0, 1, 0]);
    file.extend_from_slice(&(pictures.len() as u16).to_le_bytes());
    let mut offset = 6 + 16 * pictures.len();
    for (width, png) in &pictures {
        let side = if *width >= 256 { 0 } else { *width as u8 };
        file.extend_from_slice(&[side, side, 0, 0, 1, 0, 32, 0]);
        file.extend_from_slice(&(png.len() as u32).to_le_bytes());
        file.extend_from_slice(&(offset as u32).to_le_bytes());
        offset += png.len();
    }
    for (_, png) in &pictures {
        file.extend_from_slice(png);
    }
    Some(file)
}

/// Laid out text with extra spacing between its letters.
pub fn spaced(painter: &Painter, text: &str, font: FontId, color: Color32, spacing: f32) -> Arc<Galley> {
    let mut job = LayoutJob::default();
    job.append(text, 0.0, TextFormat { font_id: font, color, extra_letter_spacing: spacing, ..Default::default() });
    painter.layout_job(job)
}

/// How far below the middle of its box a line of the serif sits to look
/// centred, its box leaving more room below the letters than above.
pub fn serif_nudge(font_size: f32) -> f32 {
    font_size * 0.28
}

/// A title or a name in the serif, as on a painting's label, `size` the
/// size small capitals were once drawn at.
pub fn caps(painter: &Painter, text: &str, size: f32, color: Color32) -> Arc<Galley> {
    spaced(painter, text, display(size * 1.32), color, 0.0)
}

/// The same for `ui.label`.
pub fn caps_text(text: &str, size: f32, color: Color32) -> egui::RichText {
    egui::RichText::new(text).font(display(size * 1.32)).color(color)
}

/// A horizontal gradient between two colors over a rectangle.
pub fn horizontal_gradient(painter: &Painter, rect: Rect, left: Color32, right: Color32) {
    let mut mesh = Mesh::default();
    mesh.colored_vertex(rect.left_top(), left);
    mesh.colored_vertex(rect.right_top(), right);
    mesh.colored_vertex(rect.right_bottom(), right);
    mesh.colored_vertex(rect.left_bottom(), left);
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(0, 2, 3);
    painter.add(Shape::Mesh(Arc::new(mesh)));
}

/// A vertical gradient between two colors over a rectangle.
pub fn vertical_gradient(painter: &Painter, rect: Rect, top: Color32, bottom: Color32) {
    let mut mesh = Mesh::default();
    mesh.colored_vertex(rect.left_top(), top);
    mesh.colored_vertex(rect.right_top(), top);
    mesh.colored_vertex(rect.right_bottom(), bottom);
    mesh.colored_vertex(rect.left_bottom(), bottom);
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(0, 2, 3);
    painter.add(Shape::Mesh(Arc::new(mesh)));
}

/// A crisp checkmark glyph.
pub fn icon_check(painter: &Painter, center: Pos2, size: f32, color: Color32) {
    let s = Stroke::new((size * 0.22).max(1.5), color);
    painter.line_segment([pos2(center.x - size * 0.45, center.y + size * 0.05), pos2(center.x - size * 0.10, center.y + size * 0.40)], s);
    painter.line_segment([pos2(center.x - size * 0.10, center.y + size * 0.40), pos2(center.x + size * 0.48, center.y - size * 0.34)], s);
}

/// Wireless signal waves for nearby room cards.
pub fn icon_signal(painter: &Painter, center: Pos2, size: f32, color: Color32) {
    let origin = pos2(center.x - size * 0.42, center.y + size * 0.42);
    painter.circle_filled(origin, (size * 0.22).max(1.8), color);
    for (r_frac, alpha) in [(0.58f32, 0.88f32), (0.98f32, 0.55f32)] {
        let r = size * r_frac;
        let pts: Vec<Pos2> = (0..=8)
            .map(|i| {
                let a = (i as f32 / 8.0) * std::f32::consts::FRAC_PI_2;
                pos2(origin.x + r * a.cos(), origin.y - r * a.sin())
            })
            .collect();
        painter.add(Shape::line(pts, Stroke::new(1.5, color.gamma_multiply(alpha))));
    }
}

/// Dual player silhouette for multiplayer headers and room banners.
pub fn icon_users(painter: &Painter, center: Pos2, size: f32, color: Color32) {
    let back = color.gamma_multiply(0.55);
    let back_c = pos2(center.x + size * 0.36, center.y - size * 0.08);
    painter.circle_filled(pos2(back_c.x, back_c.y - size * 0.32), size * 0.23, back);
    painter.add(Shape::convex_polygon(
        vec![
            pos2(back_c.x - size * 0.34, back_c.y + size * 0.46),
            pos2(back_c.x - size * 0.22, back_c.y + size * 0.04),
            pos2(back_c.x + size * 0.22, back_c.y + size * 0.04),
            pos2(back_c.x + size * 0.34, back_c.y + size * 0.46),
        ],
        back,
        Stroke::NONE,
    ));

    let front_c = pos2(center.x - size * 0.20, center.y + size * 0.04);
    painter.circle_filled(pos2(front_c.x, front_c.y - size * 0.34), size * 0.27, color);
    painter.add(Shape::convex_polygon(
        vec![
            pos2(front_c.x - size * 0.42, front_c.y + size * 0.48),
            pos2(front_c.x - size * 0.28, front_c.y + size * 0.04),
            pos2(front_c.x + size * 0.28, front_c.y + size * 0.04),
            pos2(front_c.x + size * 0.42, front_c.y + size * 0.48),
        ],
        color,
        Stroke::NONE,
    ));
}

/// Stylized hero tunic silhouette for appearance previews.
pub fn icon_tunic(painter: &Painter, center: Pos2, size: f32, fill: Color32, outline: Color32) {
    let w = size;
    let h = size * 1.15;
    let stroke = Stroke::new(1.2, outline);
    let left_sleeve = vec![
        pos2(center.x - w * 0.44, center.y - h * 0.36),
        pos2(center.x - w * 0.92, center.y - h * 0.06),
        pos2(center.x - w * 0.72, center.y + h * 0.20),
        pos2(center.x - w * 0.38, center.y - h * 0.02),
    ];
    let right_sleeve = vec![
        pos2(center.x + w * 0.38, center.y - h * 0.02),
        pos2(center.x + w * 0.72, center.y + h * 0.20),
        pos2(center.x + w * 0.92, center.y - h * 0.06),
        pos2(center.x + w * 0.44, center.y - h * 0.36),
    ];
    let torso = vec![
        pos2(center.x - w * 0.44, center.y - h * 0.38),
        pos2(center.x + w * 0.44, center.y - h * 0.38),
        pos2(center.x + w * 0.34, center.y + h * 0.14),
        pos2(center.x - w * 0.34, center.y + h * 0.14),
    ];
    let skirt = vec![
        pos2(center.x - w * 0.34, center.y + h * 0.12),
        pos2(center.x + w * 0.34, center.y + h * 0.12),
        pos2(center.x + w * 0.56, center.y + h * 0.76),
        pos2(center.x - w * 0.56, center.y + h * 0.76),
    ];
    for poly in [left_sleeve, right_sleeve, torso, skirt] {
        painter.add(Shape::convex_polygon(poly, fill, stroke));
    }
    painter.add(Shape::convex_polygon(
        vec![
            pos2(center.x - w * 0.18, center.y - h * 0.38),
            pos2(center.x + w * 0.18, center.y - h * 0.38),
            pos2(center.x, center.y - h * 0.14),
        ],
        INK.gamma_multiply(0.65),
        Stroke::NONE,
    ));
    let belt = Rect::from_min_max(pos2(center.x - w * 0.36, center.y + h * 0.08), pos2(center.x + w * 0.36, center.y + h * 0.20));
    painter.rect_filled(belt, CornerRadius::same(1), OCHRE_DEEP);
    painter.rect_filled(Rect::from_center_size(belt.center(), vec2(w * 0.20, h * 0.14)), CornerRadius::same(1), OCHRE_BRIGHT);
}

/// Minimal image frame glyph for empty texture pack tiles.
pub fn icon_image(painter: &Painter, center: Pos2, size: f32, color: Color32) {
    let box_rect = Rect::from_center_size(center, vec2(size * 1.9, size * 1.5));
    painter.rect_stroke(box_rect, CornerRadius::same(3), Stroke::new(1.2, color), StrokeKind::Inside);
    painter.circle_filled(pos2(box_rect.left() + box_rect.width() * 0.30, box_rect.top() + box_rect.height() * 0.32), (size * 0.18).max(1.5), color);
    let base_y = box_rect.bottom() - box_rect.height() * 0.18;
    let peaks = vec![
        pos2(box_rect.left() + box_rect.width() * 0.15, base_y),
        pos2(box_rect.left() + box_rect.width() * 0.42, center.y + size * 0.02),
        pos2(box_rect.left() + box_rect.width() * 0.60, center.y + size * 0.24),
        pos2(box_rect.left() + box_rect.width() * 0.74, center.y - size * 0.12),
        pos2(box_rect.right() - box_rect.width() * 0.15, base_y),
    ];
    painter.add(Shape::line(peaks, Stroke::new(1.2, color)));
}

/// A chevron pointing left or right.
pub fn chevron(painter: &Painter, center: Pos2, size: f32, right: bool, stroke: Stroke) {
    let dx = if right { size * 0.5 } else { -size * 0.5 };
    painter.line_segment([pos2(center.x - dx, center.y - size), pos2(center.x + dx, center.y)], stroke);
    painter.line_segment([pos2(center.x + dx, center.y), pos2(center.x - dx, center.y + size)], stroke);
}

/// The frame of a dialog or modal window.
pub fn dialog_frame() -> egui::Frame {
    egui::Frame::new()
        .fill(PANEL)
        .stroke(Stroke::new(1.0, OCHRE_LINE))
        .corner_radius(CornerRadius::same(12))
        .inner_margin(Margin::ZERO)
        .shadow(Shadow { offset: [0, 16], blur: 40, spread: 0, color: Color32::from_black_alpha(170) })
}

/// The frame of a floating panel over the game, such as the HUD.
pub fn hud_frame() -> egui::Frame {
    egui::Frame::new()
        .fill(tint(51, 22, 7, 227))
        .stroke(Stroke::new(1.0, LINE_STRONG))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::symmetric(12, 7))
}

/// A rounded card inside a dialog.
pub fn card_frame() -> egui::Frame {
    egui::Frame::new().fill(RAISED).stroke(Stroke::new(1.0, LINE)).corner_radius(CornerRadius::same(RADIUS)).inner_margin(Margin::same(12))
}

pub struct Popup {
    pub dismissed: bool,
}

/// True when a complete pointer click landed outside `rect` (below `top_inset`)
/// while no higher modal or floating window absorbed it, and not from the same click that opened it.
pub fn clicked_outside(ctx: &egui::Context, id: Id, rect: Rect, layer: egui::LayerId, top_inset: f32) -> bool {
    let pass = ctx.cumulative_pass_nr();
    let pass_id = id.with("popup_open_pass");
    let ready_id = id.with("popup_click_ready");
    let prev = ctx.data_mut(|data| data.get_temp::<u64>(pass_id));
    let same_session = prev.is_some_and(|p| p + 1 >= pass);
    ctx.data_mut(|data| data.insert_temp(pass_id, pass));
    let primary_clicked = ctx.input(|input| input.pointer.primary_clicked());
    let mut ready = if same_session { ctx.data_mut(|data| data.get_temp::<bool>(ready_id).unwrap_or(false)) } else { false };
    if !ready && !primary_clicked {
        ready = true;
    }
    ctx.data_mut(|data| data.insert_temp(ready_id, ready));
    if !ready || !primary_clicked {
        return false;
    }
    if ctx.memory(|memory| memory.top_modal_layer()).is_some_and(|modal| modal != layer && modal.order >= layer.order) {
        return false;
    }
    let screen = ctx.content_rect();
    let clickable = Rect::from_min_max(pos2(screen.left(), screen.top() + top_inset), screen.max);
    let (pos, origin) = ctx.input(|input| (input.pointer.interact_pos(), input.pointer.press_origin()));
    let Some(pos) = pos else {
        return false;
    };
    let rect = ctx.layer_transform_to_global(layer).map_or(rect, |transform| transform * rect);
    if !clickable.contains(pos) || rect.contains(pos) {
        return false;
    }
    if origin.is_some_and(|o| !clickable.contains(o) || rect.contains(o)) {
        return false;
    }
    if let Some(hit) = ctx.layer_id_at(pos) {
        if hit.order > layer.order || (hit.order == layer.order && hit != layer && hit.id != Id::new("pause_dimmer") && hit.id != Id::new("confirm_scrim")) {
            return false;
        }
    }
    true
}

/// A modal window centered on the screen below `top_inset`, `size` at most, its contents filling it.
pub fn modal(ctx: &egui::Context, id: &str, size: Vec2, top_inset: f32, add_contents: impl FnOnce(&mut Ui)) -> Popup {
    modal_at(ctx, id, size, top_inset, 0.0, add_contents)
}

/// A horizontal offset leaves the middle of the playfield clear for compact windows.
pub fn modal_at(ctx: &egui::Context, id: &str, size: Vec2, top_inset: f32, offset: f32, add_contents: impl FnOnce(&mut Ui)) -> Popup {
    let screen = ctx.content_rect();
    let room = (screen.height() - top_inset - 24.0).max(160.0);
    let width = size.x.min(screen.width() - 24.0).max(280.0);
    let height = size.y.min(room).max(160.0);
    let shown = egui::Window::new(id)
        .id(Id::new(id))
        .title_bar(false)
        .frame(dialog_frame())
        .collapsible(false)
        .resizable(false)
        .fixed_size([width, height])
        .anchor(Align2::CENTER_CENTER, vec2(offset, top_inset / 2.0))
        .show(ctx, |ui| {
            ui.set_min_size(vec2(width, height));
            ui.set_max_size(vec2(width, height));
            let mut background = ui.painter().clone();
            background.set_clip_rect(screen);
            royal::panel(&background, ui.max_rect());
            add_contents(ui);
        });
    match shown {
        Some(shown) => {
            let dismissed = clicked_outside(ctx, Id::new(id), shown.response.rect, shown.response.layer_id, top_inset);
            Popup { dismissed }
        }
        None => Popup { dismissed: false },
    }
}

/// A window of a fixed size over everything, below `top_inset`, whose
/// focus stays in it like a dialog's.
pub fn sheet(ctx: &egui::Context, id: &str, size: Vec2, top_inset: f32, add_contents: impl FnOnce(&mut Ui)) -> Popup {
    if top_inset > 0.0 {
        // The F1 rail must remain usable while switching between in-game pages.
        return modal(ctx, id, size, top_inset, add_contents);
    }
    let screen = ctx.content_rect();
    let room = (screen.height() - top_inset - 24.0).max(200.0);
    let width = size.x.min(screen.width() - 24.0).max(320.0);
    let height = size.y.min(room).max(200.0);
    let shown = egui::Window::new(id)
        .id(Id::new(id))
        .order(egui::Order::Foreground)
        .title_bar(false)
        .frame(dialog_frame())
        .collapsible(false)
        .resizable(false)
        .fixed_size([width, height])
        .anchor(Align2::CENTER_CENTER, vec2(0.0, top_inset / 2.0))
        .show(ctx, |ui| {
            ui.set_min_size(vec2(width, height));
            ui.set_max_size(vec2(width, height));
            let mut background = ui.painter().clone();
            background.set_clip_rect(screen);
            royal::panel(&background, ui.max_rect());
            add_contents(ui);
        });
    match shown {
        Some(shown) => {
            ctx.memory_mut(|memory| memory.set_modal_layer(shown.response.layer_id));
            let dismissed = clicked_outside(ctx, Id::new(id), shown.response.rect, shown.response.layer_id, top_inset);
            Popup { dismissed }
        }
        None => Popup { dismissed: false },
    }
}

/// A small dialog sized to its contents, with a title. The focus stays in
/// it: a controller moving around never lands on what lies behind.
pub fn dialog(ctx: &egui::Context, id: &str, title: &str, width: f32, add_contents: impl FnOnce(&mut Ui)) -> Popup {
    let screen = ctx.content_rect();
    let width = width.min(screen.width() - 24.0).max(240.0);
    let shown = egui::Window::new(id)
        .id(Id::new(id))
        .order(egui::Order::Foreground)
        .title_bar(false)
        .frame(dialog_frame())
        .collapsible(false)
        .resizable(false)
        .max_width(width)
        .max_height(screen.height() - 24.0)
        .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
        .show(ctx, |ui| {
            ui.set_width(width);
            let behind = ui.painter().add(Shape::Noop);
            egui::Frame::new()
                .inner_margin(Margin { left: 20, right: 20, top: 18, bottom: 18 })
                .show(ui, |ui| {
                    ui.set_width(width - 40.0);
                    if !title.is_empty() {
                        ui.label(caps_text(&crate::i18n::tr(title), 12.0, OCHRE));
                        ui.add_space(8.0);
                    }
                    add_contents(ui);
                });
            let mut painter = ui.painter().clone();
            painter.set_clip_rect(screen);
            painter.set(behind, royal::surface(ui.min_rect()));
            royal::rim(&painter, ui.min_rect());
        });
    match shown {
        Some(shown) => {
            ctx.memory_mut(|memory| memory.set_modal_layer(shown.response.layer_id));
            let dismissed = clicked_outside(ctx, Id::new(id), shown.response.rect, shown.response.layer_id, 0.0);
            Popup { dismissed }
        }
        None => Popup { dismissed: false },
    }
}

/// A line of buttons along the right edge, the first one added rightmost.
pub fn buttons_right<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    let width = ui.available_width();
    ui.allocate_ui_with_layout(vec2(width, 34.0), Layout::right_to_left(Align::Center), |ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        add(ui)
    })
    .inner
}

/// A close button, a cross in a circle that lights up under the pointer.
pub fn close_button(ui: &mut Ui) -> Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(30.0), Sense::click());
    let hot = response.hovered() || response.has_focus();
    if hot {
        ui.painter().circle_filled(rect.center(), 14.0, RAISED_HOVER);
    }
    let color = if hot { TEXT } else { TEXT_DIM };
    let c = rect.center();
    let r = 5.0;
    let stroke = Stroke::new(1.5, color);
    ui.painter().line_segment([pos2(c.x - r, c.y - r), pos2(c.x + r, c.y + r)], stroke);
    ui.painter().line_segment([pos2(c.x - r, c.y + r), pos2(c.x + r, c.y - r)], stroke);
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// The header of a modal: tabs on the left, `right` then a close button on the right.
/// Returns whether the close button was pressed.
pub fn tab_bar<T: Copy + PartialEq>(ui: &mut Ui, tabs: &[(T, &str)], active: &mut T, right: impl FnOnce(&mut Ui)) -> bool {
    let width = ui.available_width();
    let height = 48.0;
    let (bar, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
    let painter = ui.painter_at(bar);
    royal::header(&painter, bar);

    let mut closed = false;
    let mut right_ui = ui.new_child(
        UiBuilder::new()
            .max_rect(Rect::from_min_max(pos2(bar.left() + 12.0, bar.top()), pos2(bar.right() - 10.0, bar.bottom())))
            .layout(Layout::right_to_left(Align::Center)),
    );
    if close_button(&mut right_ui).clicked() {
        closed = true;
    }
    right_ui.add_space(4.0);
    right(&mut right_ui);
    let right_edge = right_ui.min_rect().left() - 8.0;

    let labels: Vec<&str> = tabs.iter().map(|(_, label)| *label).collect();
    let current = tabs.iter().position(|(value, _)| value == active);
    let area = Rect::from_min_max(pos2(bar.left() + 10.0, bar.top()), pos2(right_edge, bar.bottom()));
    if tabs.len() == 1 {
        let p = ui.painter_at(area);
        let mut job = LayoutJob::simple_singleline(crate::i18n::tr(labels[0]).into_owned(), display(21.0), TEXT);
        job.wrap = egui::text::TextWrapping::truncate_at_width((area.width() - 18.0).max(10.0));
        let title = p.layout_job(job);
        p.galley(area.left_center() + vec2(10.0, -title.size().y / 2.0 + serif_nudge(21.0)), title, TEXT);
    } else if let Some(index) = tabs_in(ui, area, &labels, current) {
        *active = tabs[index].0;
    }
    closed
}

/// Fit the navigation to the bar. On the smallest windows keep the current
/// page and previous/next arrows instead of cutting off the last tabs.
pub fn tabs_in(ui: &mut Ui, area: Rect, labels: &[&str], active: Option<usize>) -> Option<usize> {
    if labels.is_empty() || area.width() < 1.0 {
        return None;
    }
    let p = ui.painter_at(area);
    let glyph = |label: &str| match label {
        "Session" => Some(royal::Glyph::Book),
        "Tunics" | "Link" => Some(royal::Glyph::Shirt),
        "Multiplayer" => Some(royal::Glyph::Players),
        "Settings" => Some(royal::Glyph::Settings),
        _ => None,
    };
    let mut icons = area.width() >= 610.0;
    let mut size = 15.0;
    let mut pad = 14.0;
    let widths = loop {
        let widths: Vec<_> = labels.iter().map(|text| {
            let extra = if icons && glyph(text).is_some() { 24.0 } else { 0.0 };
            p.layout_no_wrap(crate::i18n::tr(text).into_owned(), semibold(size), TEXT).size().x + pad * 2.0 + extra
        }).collect();
        if widths.iter().sum::<f32>() <= area.width() {
            break widths;
        }
        if pad > 7.0 {
            pad -= 1.0;
        } else if icons {
            icons = false;
        } else if size > 12.0 {
            size -= 0.5;
        } else {
            let at = active.unwrap_or(0);
            let w = 28.0_f32.min(area.width() * 0.26);
            for (side, right) in [(area.left() + w / 2.0, false), (area.right() - w / 2.0, true)] {
                let r = Rect::from_center_size(pos2(side, area.center().y), vec2(w, 32.0));
                let arrow = ui.interact(r, ui.id().with(("cycle tabs", right)), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
                if arrow.hovered() || arrow.has_focus() {
                    royal::action(&p, r, Tone::Secondary, true, false);
                }
                chevron(&p, r.center(), 5.0, right, Stroke::new(2.0, OCHRE_BRIGHT));
                if arrow.clicked() {
                    return Some((at + if right { 1 } else { labels.len() - 1 }) % labels.len());
                }
            }
            let galley = fit(&p, crate::i18n::tr(labels[at]).into_owned(), semibold(12.0), OCHRE_BRIGHT, area.width() - 64.0);
            p.galley(area.center() - galley.size() / 2.0, galley, OCHRE_BRIGHT);
            return None;
        }
    };
    let mut x = area.left();
    let mut clicked = None;
    for (index, (label, width)) in labels.iter().zip(widths).enumerate() {
        let r = Rect::from_min_size(pos2(x, area.top()), vec2(width, area.height())).shrink2(vec2(2.0, 7.0));
        x += width;
        let response = ui.interact(r, ui.id().with(("tab", *label)), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
        let selected = active == Some(index);
        let hot = response.hovered() || response.has_focus();
        if hot {
            p.rect_filled(r, 5, RAISED_HOVER);
        }
        if selected {
            let y = area.bottom() - 2.0;
            p.line_segment([pos2(r.left() + 6.0, y), pos2(r.right() - 6.0, y)], Stroke::new(3.0, OCHRE));
        }
        if response.has_focus() {
            p.rect_stroke(r.expand(2.0), 8, Stroke::new(1.4, OCHRE_BRIGHT), StrokeKind::Outside);
        }
        let color = if selected { OCHRE_BRIGHT } else { TEXT };
        let mut center = r.center();
        if let Some(icon) = glyph(label).filter(|_| icons) {
            royal::glyph(&p, r.left_center() + vec2(pad + 8.0, 0.0), 19.0, icon, color);
            center.x += 12.0;
        }
        p.text(center, Align2::CENTER_CENTER, crate::i18n::tr(label), semibold(size), color);
        if response.clicked() {
            clicked = Some(index);
        }
    }
    clicked
}

/// Section heading with a fading rule.
pub fn section(ui: &mut Ui, title: &str) {
    ui.add_space(10.0);
    let color = OCHRE_BRIGHT;
    let galley = ui.painter().layout_no_wrap(crate::i18n::tr(title).into_owned(), display(17.0), color);
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), galley.size().y + 2.0), Sense::hover());
    let text_width = galley.size().x;
    let middle = rect.center().y.floor();
    ui.painter().galley(pos2(rect.left() + 2.0, rect.top() + serif_nudge(17.0)), galley, color);
    let rule = Rect::from_min_max(pos2(rect.left() + text_width + 12.0, middle), pos2(rect.right(), middle + 1.0));
    if rule.width() > 8.0 {
        horizontal_gradient(ui.painter(), rule, OCHRE_LINE, tint(255, 236, 206, 0));
    }
    ui.add_space(2.0);
}

fn focus_request_id() -> Id {
    Id::new("fresc focus request")
}

/// Asks the first widget that takes it to grab the keyboard focus, for a
/// controller starting to move around a menu.
pub fn request_focus_first(ctx: &egui::Context) {
    let pass = ctx.cumulative_pass_nr();
    ctx.data_mut(|data| data.insert_temp(focus_request_id(), pass));
}

/// Whether the focus was asked for and is still waiting, taking the request.
pub fn take_focus_request(ctx: &egui::Context) -> bool {
    let pass = ctx.cumulative_pass_nr();
    ctx.data_mut(|data| match data.get_temp::<u64>(focus_request_id()) {
        Some(asked) => {
            data.remove::<u64>(focus_request_id());
            pass <= asked + 2
        }
        None => false,
    })
}

/// What a row of settings gives back: its response, and whether it is the one pointed at or focused.
pub struct RowState {
    pub response: Response,
    pub hot: bool,
}

/// The common part of every row: background, label, and the area left for the value.
fn row_base(ui: &mut Ui, label: &str, interactive: bool) -> (RowState, Rect) {
    let width = ui.available_width();
    let sense = if interactive { Sense::click() } else { Sense::hover() };
    let (rect, response) = ui.allocate_exact_size(vec2(width, ROW_HEIGHT), sense);
    if interactive && ui.is_enabled() && take_focus_request(ui.ctx()) {
        response.request_focus();
        response.scroll_to_me(Some(Align::Center));
    }
    if response.gained_focus() {
        response.scroll_to_me(None);
    }
    let focused = response.has_focus();
    let hot = response.hovered() || focused;
    let hover_t = ui.ctx().animate_bool_with_time(response.id.with("hot"), interactive && hot, 0.14);
    let painter = ui.painter();
    if interactive && hot {
        let edge = if focused { Stroke::new(1.0, OCHRE) } else { Stroke::NONE };
        painter.rect(rect, 4, RAISED_HOVER, edge, StrokeKind::Inside);
    } else {
        painter.line_segment([rect.left_bottom(), rect.right_bottom()], Stroke::new(1.0, tint(232, 198, 142, 25)));
    }
    if hover_t > 0.02 {
        let accent = if focused { OCHRE_BRIGHT } else { OCHRE };
        let bar = Rect::from_min_max(pos2(rect.left() + 1.5, rect.top() + 7.0), pos2(rect.left() + 4.0, rect.bottom() - 7.0));
        painter.rect_filled(bar, CornerRadius::same(1), accent.gamma_multiply(hover_t));
    }
    let color = if hot && interactive { OCHRE_BRIGHT } else { TEXT };
    let galley = fit(painter, crate::i18n::tr(label).into_owned(), regular(14.5), color, (rect.width() - 105.0).max(rect.width() * 0.44));
    if galley.elided {
        response.clone().on_hover_text(crate::i18n::tr(label).as_ref());
    }
    let label_width = galley.size().x;
    painter.galley(pos2(rect.left() + 14.0, rect.center().y - galley.size().y / 2.0), galley, color);
    let value = Rect::from_min_max(pos2((rect.left() + 14.0 + label_width + 14.0).min(rect.right() - 40.0), rect.top()), pos2(rect.right() - 12.0, rect.bottom()));
    let response = if interactive { response.on_hover_cursor(egui::CursorIcon::PointingHand) } else { response };
    (RowState { response, hot }, value)
}

fn value_ui(ui: &mut Ui, value: Rect) -> Ui {
    ui.new_child(UiBuilder::new().max_rect(value).layout(Layout::right_to_left(Align::Center)))
}

/// Paints a value text right aligned in a row's value area, returning where it went.
fn value_text(painter: &Painter, value: Rect, text: &str, color: Color32, right_inset: f32) -> Rect {
    if value.width() <= right_inset + 4.0 { return Rect::NOTHING; }
    let text = crate::i18n::tr(text);
    let galley = painter.layout(text.as_ref().to_owned(), regular(13.0), color, f32::INFINITY);
    let size = galley.size();
    let max_width = (value.width() - right_inset).max(10.0);
    let galley = if size.x > max_width {
        let mut job = LayoutJob::simple_singleline(text.into_owned(), regular(13.0), color);
        job.wrap = egui::text::TextWrapping::truncate_at_width(max_width);
        painter.layout_job(job)
    } else {
        galley
    };
    let pos = pos2(value.right() - right_inset - galley.size().x, value.center().y - galley.size().y / 2.0);
    let rect = Rect::from_min_size(pos, galley.size());
    painter.galley(pos, galley, color);
    rect
}

/// A switch, half way from off to on by `t`.
pub fn paint_switch(painter: &Painter, rect: Rect, t: f32) {
    let track = lerp_color(INK, Color32::from_rgb(78, 123, 44), t);
    painter.rect(rect, rect.height() / 2.0, track, Stroke::new(1.0, OCHRE_LINE), StrokeKind::Inside);
    let radius = rect.height() / 2.0 - 2.5;
    let x = egui::lerp(rect.left() + radius + 2.5..=rect.right() - radius - 2.5, t);
    let knob = lerp_color(TEXT_DIM, TEXT, t);
    painter.circle_filled(pos2(x, rect.center().y), radius, knob);
}

pub fn lerp_color(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let mix = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgba_premultiplied(mix(a.r(), b.r()), mix(a.g(), b.g()), mix(a.b(), b.b()), mix(a.a(), b.a()))
}

/// A row that turns something on or off, anywhere on it.
pub fn toggle_row(ui: &mut Ui, label: &str, value: &mut bool) -> RowState {
    let (mut row, area) = row_base(ui, label, true);
    if row.response.clicked() {
        *value = !*value;
        row.response.mark_changed();
    }
    let t = ui.ctx().animate_bool_with_time(row.response.id, *value, 0.12);
    let switch = Rect::from_min_size(pos2(area.right() - 32.0, area.center().y - 9.0), vec2(32.0, 18.0));
    paint_switch(ui.painter(), switch, t);
    let (text, color) = if *value { ("On", OCHRE_BRIGHT) } else { ("Off", TEXT_FAINT) };
    value_text(ui.painter(), area, text, color, 42.0);
    row
}

/// A row picking one of a few values: a click or Right goes to the next, Left or a right click to the one before.
pub fn choice_row<T: Copy + PartialEq>(ui: &mut Ui, label: &str, value: &mut T, options: &[(T, &str)]) -> RowState {
    let (mut row, area) = row_base(ui, label, true);
    if options.is_empty() {
        return row;
    }
    let index = options.iter().position(|(option, _)| option == value).unwrap_or(0);
    let chevrons = options.len() > 1;
    let text_rect = {
        let painter = ui.painter();
        let color = if row.hot { OCHRE_BRIGHT } else { TEXT };
        value_text(painter, area, options[index].1, color, if chevrons { 20.0 } else { 0.0 })
    };
    let mut step = 0i32;
    if chevrons {
        let stroke = Stroke::new(1.4, if row.hot { OCHRE } else { TEXT_FAINT });
        let left = pos2(text_rect.left() - 12.0, area.center().y);
        let right = pos2(area.right() - 6.0, area.center().y);
        chevron(ui.painter(), left, 4.0, false, stroke);
        chevron(ui.painter(), right, 4.0, true, stroke);
        if row.response.clicked() {
            let back = row.response.interact_pointer_pos().is_some_and(|pos| pos.x < text_rect.left() - 2.0 && pos.x > text_rect.left() - 26.0);
            step = if back { -1 } else { 1 };
        }
        if row.response.secondary_clicked() {
            step = -1;
        }
        if row.response.has_focus() {
            ui.memory_mut(|memory| memory.set_focus_lock_filter(row.response.id, EventFilter { horizontal_arrows: true, ..Default::default() }));
            ui.input(|input| {
                if input.key_pressed(Key::ArrowLeft) {
                    step = -1;
                }
                if input.key_pressed(Key::ArrowRight) {
                    step = 1;
                }
            });
        }
    }
    if step != 0 {
        let count = options.len() as i32;
        let next = (index as i32 + step).rem_euclid(count) as usize;
        *value = options[next].0;
        row.response.mark_changed();
    }
    row
}

/// A row with a slider: drag or click along it, or Left and Right while it has focus.
pub fn slider_row(ui: &mut Ui, label: &str, value: &mut f32, range: std::ops::RangeInclusive<f32>, step: f32, format: impl Fn(f32) -> String) -> RowState {
    let (mut row, area) = row_base(ui, label, true);
    let (low, high) = (*range.start(), *range.end());
    let track_width = (area.width() - 64.0).clamp(60.0, 170.0);
    let track = Rect::from_min_size(pos2(area.right() - track_width, area.center().y - 2.0), vec2(track_width, 4.0));
    let hit = track.expand2(vec2(8.0, 10.0));
    let drag = ui.interact(hit, row.response.id.with("track"), Sense::click_and_drag());
    let mut changed = false;
    if let Some(pos) = drag.interact_pointer_pos().filter(|_| drag.dragged() || drag.clicked()) {
        let t = ((pos.x - track.left()) / track.width()).clamp(0.0, 1.0);
        let mut v = low + (high - low) * t;
        if step > 0.0 {
            v = (v / step).round() * step;
        }
        if (v - *value).abs() > f32::EPSILON {
            *value = v.clamp(low, high);
            changed = true;
        }
    }
    if row.response.has_focus() {
        ui.memory_mut(|memory| memory.set_focus_lock_filter(row.response.id, EventFilter { horizontal_arrows: true, ..Default::default() }));
        let nudge = if step > 0.0 { step } else { (high - low) / 20.0 };
        ui.input(|input| {
            if input.key_pressed(Key::ArrowLeft) {
                *value = (*value - nudge).clamp(low, high);
                changed = true;
            }
            if input.key_pressed(Key::ArrowRight) {
                *value = (*value + nudge).clamp(low, high);
                changed = true;
            }
        });
    }
    let hot = row.hot || drag.hovered() || drag.dragged();
    let t = if high > low { ((*value - low) / (high - low)).clamp(0.0, 1.0) } else { 0.0 };
    let painter = ui.painter();
    painter.rect_filled(track, CornerRadius::same(2), tint(255, 238, 214, 26));
    let filled = Rect::from_min_max(track.min, pos2(track.left() + track.width() * t, track.bottom()));
    painter.rect_filled(filled, CornerRadius::same(2), if hot { OCHRE_BRIGHT } else { OCHRE });
    painter.circle_filled(pos2(filled.right(), track.center().y), if hot { 6.5 } else { 5.5 }, if hot { OCHRE_BRIGHT } else { TEXT });
    let text = format(*value);
    let text_area = Rect::from_min_max(area.min, pos2(track.left() - 12.0, area.bottom()));
    value_text(painter, text_area, &text, if hot { OCHRE_BRIGHT } else { TEXT }, 0.0);
    row.hot = hot;
    if changed {
        row.response.mark_changed();
    }
    row
}

/// A row that does something when clicked, showing `value` and an arrow.
pub fn action_row(ui: &mut Ui, label: &str, value: Option<&str>) -> RowState {
    let (row, area) = row_base(ui, label, true);
    let stroke = Stroke::new(1.4, if row.hot { OCHRE } else { TEXT_FAINT });
    chevron(ui.painter(), pos2(area.right() - 6.0, area.center().y), 4.0, true, stroke);
    if let Some(value) = value {
        value_text(ui.painter(), area, value, if row.hot { OCHRE_BRIGHT } else { TEXT_DIM }, 20.0);
    }
    row
}

/// A row that only shows something.
pub fn info_row(ui: &mut Ui, label: &str, value: &str, color: Color32) -> RowState {
    let (row, area) = row_base(ui, label, false);
    value_text(ui.painter(), area, value, color, 0.0);
    row
}

/// A row with widgets of its own on the right, laid out right to left.
pub fn custom_row(ui: &mut Ui, label: &str, add: impl FnOnce(&mut Ui)) -> RowState {
    let (row, area) = row_base(ui, label, false);
    let mut child = value_ui(ui, area);
    child.spacing_mut().item_spacing.x = 6.0;
    add(&mut child);
    row
}

/// How a button looks.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    Primary,
    Secondary,
    Quiet,
    /// a tool aside, grey until pointed at.
    Faint,
    Danger,
}

/// A button of ALBW's own, `height` points tall.
pub fn button_sized(ui: &mut Ui, text: &str, tone: Tone, height: f32) -> Response {
    let font = semibold(if height >= 32.0 { 13.5 } else { 12.5 });
    let color_for = |hot: bool| match tone {
        Tone::Primary => INK,
        Tone::Secondary => {
            if hot {
                TEXT
            } else {
                TEXT_DIM
            }
        }
        Tone::Quiet => {
            if hot {
                OCHRE_BRIGHT
            } else {
                OCHRE
            }
        }
        Tone::Faint => {
            if hot {
                TEXT
            } else {
                TEXT_FAINT
            }
        }
        Tone::Danger => {
            if hot {
                TEXT
            } else {
                BAD
            }
        }
    };
    let text = crate::i18n::tr(text);
    let galley = fit(ui.painter(), text.as_ref().to_owned(), font.clone(), TEXT, ui.max_rect().width() - 28.0);
    let pad = if matches!(tone, Tone::Quiet | Tone::Faint) { 8.0 } else { 14.0 };
    let size = vec2((galley.size().x + pad * 2.0).max(height), height);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    if ui.is_rect_visible(rect) {
        let hot = response.hovered() || response.has_focus();
        let pressed = response.is_pointer_button_down_on();
        let painter = ui.painter();
        match tone {
            Tone::Primary | Tone::Secondary | Tone::Danger => royal::action(painter, rect, tone, hot, pressed),
            Tone::Quiet | Tone::Faint => {
                if hot {
                    painter.rect_filled(rect, 7, RAISED_HOVER);
                }
            }
        }
        if response.has_focus() && tone != Tone::Primary {
            painter.rect_stroke(rect.expand(2.0), CornerRadius::same(9), Stroke::new(1.0, OCHRE), StrokeKind::Outside);
        } else if response.has_focus() {
            painter.rect_stroke(rect.expand(2.0), CornerRadius::same(9), Stroke::new(1.5, OCHRE_BRIGHT), StrokeKind::Outside);
        }
        let color = color_for(hot);
        ui.painter().galley_with_override_text_color(rect.center() - galley.size() / 2.0, galley, color);
    }
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

pub fn button(ui: &mut Ui, text: &str, tone: Tone) -> Response {
    button_sized(ui, text, tone, 28.0)
}

/// A small square button for a value among several, lit when chosen.
pub fn segment(ui: &mut Ui, text: &str, selected: bool, width: f32) -> Response {
    let (rect, response) = ui.allocate_exact_size(vec2(width, 26.0), Sense::click());
    let hot = response.hovered() || response.has_focus();
    let painter = ui.painter();
    let color = if selected { INK } else { TEXT };
    royal::action(painter, rect, if selected { Tone::Primary } else { Tone::Secondary }, hot, response.is_pointer_button_down_on());
    if response.has_focus() {
        painter.rect_stroke(rect.expand(2.0), CornerRadius::same(8), Stroke::new(1.0, OCHRE), StrokeKind::Outside);
    }
    let galley = fit(painter, crate::i18n::tr(text).into_owned(), semibold(12.5), color, rect.width() - 6.0);
    painter.galley(rect.center() - galley.size() / 2.0, galley, color);
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Compact status text. Only interactive controls have a button background.
pub fn chip(ui: &mut Ui, text: &str, color: Color32) -> Response {
    let galley = ui.painter().layout_no_wrap(crate::i18n::tr(text).into_owned(), regular(12.0), color);
    let size = vec2(galley.size().x + 10.0, 21.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
    let painter = ui.painter();
    painter.galley(rect.center() - galley.size() / 2.0, galley, color);
    response
}

/// A dot and a word, saying how something stands.
pub fn status(ui: &mut Ui, text: &str, color: Color32) -> Response {
    let galley = ui.painter().layout_no_wrap(crate::i18n::tr(text).into_owned(), semibold(12.5), TEXT);
    let size = vec2(galley.size().x + 14.0, galley.size().y.max(16.0));
    let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
    ui.painter().circle_filled(pos2(rect.left() + 4.0, rect.center().y), 3.5, color);
    ui.painter().galley(pos2(rect.left() + 14.0, rect.center().y - galley.size().y / 2.0), galley, TEXT);
    response
}

/// A thin progress bar.
pub fn progress_bar(ui: &mut Ui, fraction: f32, width: f32) -> Response {
    let (rect, response) = ui.allocate_exact_size(vec2(width, 4.0), Sense::hover());
    ui.painter().rect_filled(rect, CornerRadius::same(2), tint(255, 238, 214, 26));
    let fill = Rect::from_min_max(rect.min, pos2(rect.left() + rect.width() * fraction.clamp(0.0, 1.0), rect.bottom()));
    ui.painter().rect_filled(fill, CornerRadius::same(2), OCHRE);
    response
}

/// A key as drawn in hints, in a small box.
pub fn keycap(ui: &mut Ui, key: &str) {
    let galley = ui.painter().layout_no_wrap(crate::i18n::tr(key).into_owned(), semibold(11.0), TEXT);
    let size = vec2((galley.size().x + 10.0).max(20.0), 20.0);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    ui.painter().rect(rect, CornerRadius::same(5), RAISED, Stroke::new(1.0, LINE_STRONG), StrokeKind::Inside);
    ui.painter().galley(rect.center() - galley.size() / 2.0, galley, TEXT);
}

/// A key and what it does, for the hints along the bottom of a menu.
pub fn key_hint(ui: &mut Ui, key: &str, action: &str) {
    keycap(ui, key);
    ui.label(egui::RichText::new(crate::i18n::tr(action).as_ref()).font(regular(12.0)).color(TEXT_DIM));
    ui.add_space(8.0);
}

/// A text field in ALBW's look.
pub fn text_field<'a>(text: &'a mut String, hint: &str) -> egui::TextEdit<'a> {
    egui::TextEdit::singleline(text)
        .hint_text(egui::RichText::new(crate::i18n::tr(hint).as_ref()).color(TEXT_FAINT))
        .font(regular(13.0))
        .margin(Margin::symmetric(10, 6))
        .background_color(tint(0, 0, 0, 70))
}

/// The game's icon, once found, followed by the name, `height` the icon's
/// size; returns the area used.
pub fn paint_wordmark(painter: &Painter, ctx: &egui::Context, left_center: Pos2, height: f32, color: Color32) -> Rect {
    let icon_rect = Rect::from_center_size(pos2(left_center.x + height / 2.0, left_center.y), Vec2::splat(height));
    let text_left = match game_icon(ctx) {
        Some(icon) => {
            painter.image(icon.id(), icon_rect, Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)), Color32::WHITE);
            icon_rect.right() + height * 0.22
        }
        None => left_center.x,
    };
    let size = height * 0.62;
    let galley = spaced(painter, APP_NAME, wordmark(size), color, size * 0.085);
    let text_pos = pos2(text_left, left_center.y - galley.size().y / 2.0 + size * 0.04);
    let text_rect = Rect::from_min_size(text_pos, galley.size());
    painter.galley(text_pos, galley, color);
    if text_left > left_center.x {
        icon_rect.union(text_rect)
    } else {
        text_rect
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_assets_decode_with_expected_dimensions() {
        let decoded = image::load_from_memory(BACKDROP_BYTES).unwrap();
        assert_eq!((decoded.width(), decoded.height()), (2560, 1440));
    }

    #[test]
    fn the_games_icon_becomes_the_emblem_the_window_icon_and_an_ico() {
        let side = 48;
        let rgba: Vec<u8> = (0..side * side).flat_map(|i| [(i % 251) as u8, 40, 200, 255]).collect();
        assert!(window_icon(&rgba, side).is_some());
        let ico = icon_file(&rgba, side).unwrap();
        assert_eq!(&ico[..6], &[0, 0, 1, 0, 2, 0]);
        assert_eq!(ico[6], 48);
        let first = u32::from_le_bytes(ico[18..22].try_into().unwrap()) as usize;
        assert_eq!(first, 6 + 32);
        assert_eq!(image::load_from_memory(&ico[first..]).unwrap().width(), 48);
        let second = u32::from_le_bytes(ico[34..38].try_into().unwrap()) as usize;
        assert_eq!(image::load_from_memory(&ico[second..]).unwrap().width(), 256);

        let ctx = egui::Context::default();
        assert!(game_icon(&ctx).is_none());
        set_game_icon(&ctx, &rgba, side);
        assert_eq!(game_icon(&ctx).unwrap().size(), [192, 192]);
    }

    #[test]
    fn named_families_are_always_bound() {
        let fonts = font_definitions(Vec::new());
        for family in [FontFamily::Proportional, FontFamily::Name(WORDMARK.into()), FontFamily::Name(SEMIBOLD.into()), FontFamily::Name(DISPLAY.into()), FontFamily::Name(DISPLAY_ITALIC.into())] {
            assert!(!fonts.families[&family].is_empty(), "{family:?}");
        }
    }

    #[test]
    fn rows_change_their_values() {
        let ctx = egui::Context::default();
        install(&ctx, Vec::new());
        let at = pos2(40.0, 30.0);
        let click = |pressed| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
        let mut on = false;
        let mut choice = 1u8;
        for events in [vec![egui::Event::PointerMoved(at)], vec![click(true), click(false)]] {
            let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(400.0, 300.0))), events, ..Default::default() };
            ctx.run_ui(input, |ui| {
                egui::Frame::NONE.inner_margin(16.0).show(ui, |ui| {
                    toggle_row(ui, "Vsync", &mut on);
                    choice_row(ui, "Mode", &mut choice, &[(1, "One"), (2, "Two")]);
                });
            })
            .drop_without_applying_deltas();
        }
        assert!(on);
        assert_eq!(choice, 1);
    }

    #[test]
    fn the_widgets_draw_without_panicking() {
        let ctx = egui::Context::default();
        install(&ctx, Vec::new());
        #[derive(Clone, Copy, PartialEq)]
        enum Tab {
            A,
            B,
        }
        let mut tab = Tab::A;
        let mut volume = 0.5f32;
        ctx.run_ui(egui::RawInput::default(), |ui| {
            tab_bar(ui, &[(Tab::A, "General"), (Tab::B, "Video")], &mut tab, |ui| {
                chip(ui, "Per game", OCHRE);
            });
            section(ui, "Display");
            slider_row(ui, "Volume", &mut volume, 0.0..=1.0, 0.01, |v| format!("{:.0}%", v * 100.0));
            action_row(ui, "Open folder", Some("user/saves"));
            info_row(ui, "Data", "Portable", GOOD);
            custom_row(ui, "Slots", |ui| {
                segment(ui, "1", true, 26.0);
            });
            button(ui, "Play", Tone::Primary);
            button(ui, "Cancel", Tone::Secondary);
            button(ui, "Quit", Tone::Danger);
            progress_bar(ui, 0.4, 120.0);
            key_hint(ui, "F1", "Menu");
            status(ui, "Ready", GOOD);
            paint_wordmark(ui.painter(), ui.ctx(), pos2(20.0, 20.0), 40.0, TEXT);
        })
        .drop_without_applying_deltas();
    }
}
