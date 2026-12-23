//! Fonts and colours of the window.

use std::sync::Arc;

use eframe::egui::{
    Color32, Context, FontData, FontDefinitions, FontFamily, FontId, Stroke, TextStyle, Theme,
    Visuals,
};

pub const TEXT: Color32 = Color32::from_rgb(0xe8, 0xe6, 0xe3);
pub const DIM: Color32 = Color32::from_rgb(0x9b, 0x97, 0x92);
pub const PANEL: Color32 = Color32::from_rgb(0x1f, 0x1d, 0x1c);
/// Behind the video. The video itself is on black.
pub const STAGE: Color32 = Color32::from_rgb(0x15, 0x14, 0x13);
pub const LINE: Color32 = Color32::from_rgb(0x36, 0x33, 0x31);
pub const RAISED: Color32 = Color32::from_rgb(0x2c, 0x2a, 0x28);
/// Oxide.
pub const ACCENT: Color32 = Color32::from_rgb(0xf0, 0x7f, 0x4e);
pub const WARNING: Color32 = Color32::from_rgb(0xe9, 0xbd, 0x5b);
pub const ERROR: Color32 = Color32::from_rgb(0xff, 0x6b, 0x6b);
pub const ERROR_PANEL: Color32 = Color32::from_rgb(0x2b, 0x17, 0x17);

pub fn apply(ctx: &Context) {
    ctx.set_fonts(fonts());
    ctx.set_theme(Theme::Dark);
    let mut visuals = Visuals::dark();
    visuals.override_text_color = Some(TEXT);
    visuals.panel_fill = PANEL;
    visuals.window_fill = PANEL;
    visuals.selection.bg_fill = ACCENT.gamma_multiply(0.4);
    visuals.selection.stroke = Stroke::new(1.0, ACCENT);
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0, LINE);
    ctx.set_visuals_of(Theme::Dark, visuals);
    ctx.all_styles_mut(|style| {
        style.text_styles = [
            (TextStyle::Heading, FontId::proportional(15.0)),
            (TextStyle::Body, FontId::proportional(13.0)),
            (TextStyle::Button, FontId::proportional(13.0)),
            (TextStyle::Small, FontId::proportional(11.5)),
            (TextStyle::Monospace, FontId::monospace(12.0)),
        ]
        .into();
    });
}

/// The font that oxmotion contains for videos, and one for code.
fn fonts() -> FontDefinitions {
    let mut fonts = FontDefinitions::empty();
    for (name, data) in [
        ("Inter", oxmotion_render::INTER),
        ("Hack", epaint_default_fonts::HACK_REGULAR),
    ] {
        let data = Arc::new(FontData::from_static(data));
        fonts.font_data.insert(name.to_string(), data);
    }
    // Each has characters that the other doesn't.
    for (family, names) in [
        (FontFamily::Proportional, ["Inter", "Hack"]),
        (FontFamily::Monospace, ["Hack", "Inter"]),
    ] {
        fonts
            .families
            .insert(family, names.map(str::to_string).into());
    }
    fonts
}
