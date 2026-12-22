//! Renkler, yazı tipleri ve egui stilinin bunlara uydurulması.

use eframe::egui::{
    self, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Stroke, TextStyle,
    vec2,
};

pub const GROUND: Color32 = Color32::from_rgb(0x12, 0x0C, 0x2E);
pub const RAIL: Color32 = Color32::from_rgb(0x2B, 0x1A, 0x86);
pub const RAIL_HOVER: Color32 = Color32::from_rgb(0x3A, 0x28, 0xA0);
pub const PANEL: Color32 = Color32::from_rgb(0x1B, 0x12, 0x44);
pub const CONTROL: Color32 = Color32::from_rgb(0x2C, 0x20, 0x66);
pub const CONTROL_HOVER: Color32 = Color32::from_rgb(0x3A, 0x2C, 0x82);
pub const TRACK: Color32 = Color32::from_rgb(0x43, 0x35, 0x8C);
pub const INK: Color32 = Color32::from_rgb(0xF3, 0xEF, 0xFF);
pub const MUTED: Color32 = Color32::from_rgb(0xBD, 0xB3, 0xE8);
/// Açık zemin üstündeki yazı.
pub const INK_ON_LIGHT: Color32 = Color32::from_rgb(0x1C, 0x11, 0x60);
/// Yalnızca etkin sekme ve klavye odağı.
pub const YELLOW: Color32 = Color32::from_rgb(0xFF, 0xE1, 0x4A);
pub const WARNING: Color32 = Color32::from_rgb(0xFF, 0xB0, 0x8A);
pub const DEVICE_BODY: Color32 = Color32::from_rgb(0x07, 0x04, 0x17);
pub const KEY_CAP: Color32 = Color32::from_rgb(0x15, 0x0F, 0x30);
pub const LED_OFF: Color32 = Color32::from_rgb(0x24, 0x1B, 0x4B);
pub const KEY_LEGEND: Color32 = Color32::from_rgb(0x6C, 0x62, 0x9C);
pub const TILE_GROUND: Color32 = Color32::from_rgb(0x1D, 0x15, 0x3F);

pub fn body() -> FontFamily {
    FontFamily::Proportional
}

pub fn bold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("bold".into()))
}

/// Cihaz ve uygulama adları: genişletilmiş Archivo.
pub fn display(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("display".into()))
}

pub fn install(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    let fallback = fonts
        .families
        .get(&FontFamily::Proportional)
        .cloned()
        .unwrap_or_default();
    let font_bytes: [(&str, &[u8]); 13] = [
        (
            "archivo-medium",
            include_bytes!("../assets/fonts/Archivo-Medium.ttf"),
        ),
        (
            "archivo-bold",
            include_bytes!("../assets/fonts/Archivo-Bold.ttf"),
        ),
        (
            "archivo-display",
            include_bytes!("../assets/fonts/Archivo-Display.ttf"),
        ),
        (
            "noto-sans-medium",
            include_bytes!("../assets/fonts/NotoSans-Medium.ttf"),
        ),
        (
            "noto-sans-bold",
            include_bytes!("../assets/fonts/NotoSans-Bold.ttf"),
        ),
        (
            "noto-arabic-medium",
            include_bytes!("../assets/fonts/NotoSansArabic-Medium.ttf"),
        ),
        (
            "noto-arabic-bold",
            include_bytes!("../assets/fonts/NotoSansArabic-Bold.ttf"),
        ),
        (
            "noto-devanagari-medium",
            include_bytes!("../assets/fonts/NotoSansDevanagari-Medium.ttf"),
        ),
        (
            "noto-devanagari-bold",
            include_bytes!("../assets/fonts/NotoSansDevanagari-Bold.ttf"),
        ),
        (
            "noto-bengali-medium",
            include_bytes!("../assets/fonts/NotoSansBengali-Medium.ttf"),
        ),
        (
            "noto-bengali-bold",
            include_bytes!("../assets/fonts/NotoSansBengali-Bold.ttf"),
        ),
        (
            "noto-cjk-medium",
            include_bytes!("../assets/fonts/NotoSansCJK-Medium.otf"),
        ),
        (
            "noto-cjk-bold",
            include_bytes!("../assets/fonts/NotoSansCJK-Bold.otf"),
        ),
    ];
    for (name, bytes) in font_bytes {
        fonts
            .font_data
            .insert(name.to_owned(), FontData::from_static(bytes).into());
    }
    const MEDIUM_FALLBACK: [&str; 5] = [
        "noto-sans-medium",
        "noto-arabic-medium",
        "noto-devanagari-medium",
        "noto-bengali-medium",
        "noto-cjk-medium",
    ];
    const BOLD_FALLBACK: [&str; 5] = [
        "noto-sans-bold",
        "noto-arabic-bold",
        "noto-devanagari-bold",
        "noto-bengali-bold",
        "noto-cjk-bold",
    ];
    let chain = |first: &str, noto: &[&str]| {
        let mut chain = vec![first.to_owned()];
        chain.extend(noto.iter().map(|name| (*name).to_owned()));
        chain.extend(fallback.iter().cloned());
        chain
    };
    for (family, first, noto) in [
        (
            FontFamily::Proportional,
            "archivo-medium",
            &MEDIUM_FALLBACK[..],
        ),
        (
            FontFamily::Name("bold".into()),
            "archivo-bold",
            &BOLD_FALLBACK[..],
        ),
        (
            FontFamily::Name("display".into()),
            "archivo-display",
            &BOLD_FALLBACK[..],
        ),
    ] {
        fonts.families.insert(family, chain(first, noto));
    }
    ctx.set_fonts(fonts);

    ctx.set_theme(egui::Theme::Dark);
    ctx.all_styles_mut(|style| {
        for (text, size) in [
            (TextStyle::Small, 13.0),
            (TextStyle::Body, 15.0),
            (TextStyle::Button, 15.0),
        ] {
            style.text_styles.insert(text, FontId::new(size, body()));
        }
        style.spacing.item_spacing = vec2(10.0, 8.0);
        style.spacing.button_padding = vec2(14.0, 7.0);
        style.spacing.interact_size.y = 32.0;
        style.spacing.slider_width = 260.0;
        style.spacing.slider_rail_height = 6.0;

        let visuals = &mut style.visuals;
        visuals.override_text_color = None;
        visuals.panel_fill = GROUND;
        visuals.window_fill = PANEL;
        visuals.window_stroke = Stroke::new(1.0, TRACK);
        visuals.extreme_bg_color = GROUND;
        visuals.weak_text_color = Some(MUTED);
        visuals.selection.bg_fill = INK;
        visuals.hyperlink_color = INK;
        visuals.selection.stroke = Stroke::new(1.0, INK_ON_LIGHT);
        visuals.slider_trailing_fill = true;
        visuals.handle_shape = egui::style::HandleShape::Circle;
        visuals.text_cursor.stroke = Stroke::new(2.0, YELLOW);
        let widgets = &mut visuals.widgets;
        widgets.noninteractive.fg_stroke = Stroke::new(1.0, INK);
        widgets.noninteractive.bg_stroke = Stroke::new(1.0, TRACK);
        for (state, fill, control, stroke) in [
            (&mut widgets.inactive, TRACK, CONTROL, Stroke::NONE),
            (&mut widgets.hovered, TRACK, CONTROL_HOVER, Stroke::NONE),
            (
                &mut widgets.active,
                INK_ON_LIGHT,
                TRACK,
                Stroke::new(2.0, YELLOW),
            ),
            (&mut widgets.open, TRACK, CONTROL_HOVER, Stroke::NONE),
        ] {
            state.bg_fill = fill;
            state.weak_bg_fill = control;
            state.bg_stroke = stroke;
            state.fg_stroke = Stroke::new(2.0, INK);
            state.corner_radius = CornerRadius::same(6);
            state.expansion = 0.0;
        }
    });
}
