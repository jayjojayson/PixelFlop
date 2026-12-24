//! Farben und Maße der Themes und ihre Übertragung auf egui.

use crate::design::Look;
use eframe::egui::*;
use serde::{Deserialize, Serialize};
use std::cell::Cell;
use std::sync::Arc;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Theme {
    Dark,
    Light,
    Lite,
    LiteDark,
    Modern,
}
impl Theme {
    pub const ALL: [Theme; 5] = [Theme::Dark, Theme::Light, Theme::Lite, Theme::LiteDark, Theme::Modern];
    pub fn name(self) -> &'static str {
        match self {
            Theme::Dark => "Dark",
            Theme::Light => "Light",
            Theme::Lite => "Lite",
            Theme::LiteDark => "Lite Dark",
            Theme::Modern => "Modern",
        }
    }
}

/// Farben des Logos.
pub const BRAND: [Color32; 5] =
    [Color32::from_rgb(0x22, 0xd3, 0xee), Color32::from_rgb(0x4f, 0x8c, 0xff), Color32::from_rgb(0xa8, 0x55, 0xf7), Color32::from_rgb(0xf0, 0x50, 0x9a), Color32::from_rgb(0xff, 0x9f, 0x43)];

#[derive(Clone, Copy, PartialEq)]
pub struct Tokens {
    pub dark: bool,
    pub bg: Color32,
    pub panel: Color32,
    pub panel2: Color32,
    pub panel3: Color32,
    pub border: Color32,
    pub border2: Color32,
    pub text: Color32,
    pub muted: Color32,
    pub accent: Color32,
    pub accent2: Color32,
    pub soft: Color32,
    pub danger: Color32,
    pub ok: Color32,
    pub bar1: Color32,
    pub bar2: Color32,
    pub view1: Color32,
    pub view2: Color32,
    pub check1: Color32,
    pub check2: Color32,
    pub radius: u8,
    /// Abstand zwischen schwebenden Paneelen, 0 bei angedockten.
    pub gap: f32,
    /// Faktor für Höhen und Abstände.
    pub density: f32,
    /// Logo-Verlauf für Hauptknöpfe und aktive Werkzeuge.
    pub gradient: bool,
    /// Linien zwischen den Bereichen.
    pub lines: bool,
    /// Ohne Bewegungen.
    pub still: bool,
}

const fn c(v: u32) -> Color32 {
    Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8)
}
fn soft(v: u32, a: u8) -> Color32 {
    Color32::from_rgba_unmultiplied((v >> 16) as u8, (v >> 8) as u8, v as u8, a)
}

impl Tokens {
    pub fn of(t: Theme) -> Tokens {
        let dark = Tokens {
            dark: true,
            bg: c(0x2b2c30),
            panel: c(0x383a3f),
            panel2: c(0x404247),
            panel3: c(0x4a4c52),
            border: c(0x4b4d53),
            border2: c(0x5c5f66),
            text: c(0xeeeff2),
            muted: c(0xb4b8c0),
            accent: c(0x4f8cff),
            accent2: c(0x8fb7ff),
            soft: soft(0x4f8cff, 41),
            danger: c(0xff5f56),
            ok: c(0x3ecf8e),
            bar1: c(0x3c3e43),
            bar2: c(0x35373b),
            view1: c(0x2f3034),
            view2: c(0x28292c),
            check1: c(0x5a5c61),
            check2: c(0x6a6c72),
            radius: 8,
            gap: 0.0,
            density: 1.0,
            gradient: false,
            lines: true,
            still: false,
        };
        match t {
            Theme::Dark => dark,
            Theme::Light => Tokens {
                dark: false,
                bg: c(0xe9ebf0),
                panel: c(0xf7f8fa),
                panel2: c(0xffffff),
                panel3: c(0xedeff3),
                border: c(0xd9dce3),
                border2: c(0xc4c9d3),
                text: c(0x1d2027),
                muted: c(0x5c6370),
                accent: c(0x2f6fed),
                accent2: c(0x1d57c9),
                soft: soft(0x2f6fed, 33),
                danger: c(0xd93a31),
                ok: c(0x16875a),
                bar1: c(0xffffff),
                bar2: c(0xf3f4f7),
                view1: c(0xdfe2e9),
                view2: c(0xd3d7df),
                check1: c(0xffffff),
                check2: c(0xdfe2e7),
                ..dark
            },
            // Annahme: „lite“ heißt reduziert. Flach, neutral, kompakt und fast ohne Linien.
            Theme::Lite => Tokens {
                dark: false,
                bg: c(0xf4f4f2),
                panel: c(0xfbfbfa),
                panel2: c(0xffffff),
                panel3: c(0xeeeeeb),
                border: c(0xe6e6e2),
                border2: c(0xd0d0cb),
                text: c(0x222222),
                muted: c(0x686864),
                accent: c(0x2b2b2b),
                accent2: c(0x000000),
                soft: soft(0x000000, 22),
                danger: c(0xc23b32),
                ok: c(0x2b7a55),
                bar1: c(0xfbfbfa),
                bar2: c(0xfbfbfa),
                view1: c(0xe8e8e5),
                view2: c(0xe8e8e5),
                check1: c(0xffffff),
                check2: c(0xe4e4e0),
                radius: 4,
                density: 0.86,
                lines: false,
                ..dark
            },
            // Dasselbe reduzierte Konzept in den Grautönen von „Dark“: heller Akzent, fast ohne Linien.
            Theme::LiteDark => Tokens {
                accent: c(0xdededb),
                accent2: c(0xffffff),
                soft: soft(0xffffff, 30),
                danger: c(0xff7a70),
                ok: c(0x6fcf9f),
                bar1: dark.panel,
                bar2: dark.panel,
                view1: dark.view1,
                view2: dark.view1,
                radius: 4,
                density: 0.86,
                lines: false,
                ..dark
            },
            // Annahme: „modern“ zeigt die Markenfarben, mit schwebenden Paneelen auf tiefem Blauviolett.
            Theme::Modern => Tokens {
                bg: c(0x0d0e1a),
                panel: c(0x181a2c),
                panel2: c(0x1f2238),
                panel3: c(0x292c47),
                border: c(0x2b2e4b),
                border2: c(0x414569),
                text: c(0xeef0ff),
                muted: c(0xa3a8cc),
                accent: c(0x8b6cff),
                accent2: c(0xb7a3ff),
                soft: soft(0x8b6cff, 56),
                danger: c(0xff6b81),
                ok: c(0x3fe0a5),
                bar1: c(0x181a2c),
                bar2: c(0x181a2c),
                view1: c(0x15172a),
                view2: c(0x0b0c17),
                check1: c(0x26283b),
                check2: c(0x303349),
                radius: 12,
                gap: 8.0,
                gradient: true,
                lines: false,
                ..dark
            },
        }
    }
    pub fn rad(&self, k: f32) -> CornerRadius {
        CornerRadius::same((self.radius as f32 * k).round() as u8)
    }
}

thread_local! {
    static CURRENT: Cell<Tokens> = Cell::new(Tokens::of(Theme::Dark));
}
pub fn tk() -> Tokens {
    CURRENT.with(|c| c.get())
}

/// Sucht für Zeichen, die der Oberflächenschrift fehlen, eine installierte Schrift.
fn other_scripts(r: &epaint::text::FallbackRequest<'_>) -> Option<epaint::text::FontInsert> {
    let c = r.cluster.chars().next()?;
    let (data, index) = pixelflop_core::text::font_for(c)?;
    let data = FontData { index, ..FontData::from_owned(data) };
    Some(epaint::text::FontInsert::new(&format!("script-{:x}", c as u32), data, vec![]))
}

pub fn semibold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("semibold".into()))
}

pub fn apply(ctx: &Context, theme: Theme, look: &Look) {
    let k = Tokens::styled(theme, look);
    CURRENT.with(|c| c.set(k));
    let mut s = Style { visuals: if k.dark { Visuals::dark() } else { Visuals::light() }, ..Default::default() };
    let v = &mut s.visuals;
    let r = k.rad(0.75);
    let wv = |bg: Color32, line: Color32, fg: Color32| style::WidgetVisuals {
        bg_fill: bg,
        weak_bg_fill: bg,
        bg_stroke: Stroke::new(1.0, line),
        corner_radius: r,
        fg_stroke: Stroke::new(1.0, fg),
        expansion: 0.0,
    };
    v.widgets.noninteractive = wv(k.panel, k.border, k.text);
    v.widgets.inactive = wv(k.panel3, if k.lines { k.border2 } else { k.border }, k.text);
    v.widgets.hovered = wv(k.panel3, k.accent, k.text);
    v.widgets.active = wv(k.soft, k.accent, k.accent2);
    v.widgets.open = wv(k.panel3, k.accent, k.text);
    v.selection.bg_fill = if k.dark { k.accent.gamma_multiply(0.45) } else { Color32::from_rgba_unmultiplied(k.accent.r(), k.accent.g(), k.accent.b(), 60) };
    v.selection.stroke = Stroke::new(1.0, k.accent2);
    v.override_text_color = None;
    v.weak_text_color = Some(k.muted);
    v.hyperlink_color = k.accent2;
    v.faint_bg_color = k.panel2;
    v.extreme_bg_color = if k.dark { k.bg } else { k.panel2 };
    v.text_edit_bg_color = Some(if k.dark { k.bg } else { k.panel2 });
    v.error_fg_color = k.danger;
    v.window_fill = k.panel;
    v.panel_fill = k.panel;
    v.window_stroke = Stroke::new(1.0, k.border2);
    v.window_corner_radius = CornerRadius::same(if let Some(r) = look.radius { r + r / 2 } else if matches!(theme, Theme::Lite | Theme::LiteDark) { 6 } else { 14 });
    v.menu_corner_radius = k.rad(1.0);
    let shade = Color32::from_black_alpha(if k.dark { 130 } else { 50 });
    v.window_shadow = Shadow { offset: [0, 16], blur: 48, spread: 0, color: shade };
    v.popup_shadow = Shadow { offset: [0, 6], blur: 20, spread: 0, color: shade };
    v.slider_trailing_fill = true;
    v.handle_shape = style::HandleShape::Circle;
    v.grid.striped = false;
    v.indent_has_left_vline = false;
    v.interact_cursor = Some(CursorIcon::PointingHand);

    let d = k.density;
    s.spacing.item_spacing = (vec2(7.0, 6.0) * d).round();
    s.spacing.button_padding = (vec2(9.0, 4.0) * d).round();
    s.spacing.interact_size = vec2(34.0, (25.0 * d).round());
    s.spacing.slider_width = 120.0;
    s.spacing.slider_rail_height = 4.0;
    s.spacing.menu_margin = Margin::same(6);
    s.spacing.window_margin = Margin::same(18);
    s.spacing.icon_width = 16.0;
    s.spacing.combo_width = 90.0;
    s.spacing.scroll.floating = true;
    s.interaction.tooltip_delay = 0.45;
    s.interaction.selectable_labels = false;
    s.animation_time = if k.still { 0.0 } else { 0.12 };
    if k.still {
        s.scroll_animation = style::ScrollAnimation::none();
    }
    let f = |n: f32| FontId::proportional(n);
    s.text_styles = [
        (TextStyle::Small, f(11.0)),
        (TextStyle::Body, f(12.5)),
        (TextStyle::Button, f(12.5)),
        (TextStyle::Heading, semibold(17.0)),
        (TextStyle::Monospace, FontId::monospace(12.0)),
    ]
    .into();
    let s = Arc::new(s);
    ctx.set_theme(if k.dark { eframe::egui::Theme::Dark } else { eframe::egui::Theme::Light });
    ctx.set_style_of(eframe::egui::Theme::Dark, s.clone());
    ctx.set_style_of(eframe::egui::Theme::Light, s);
}

/// Nutzt die gewählte Schrift oder die Oberflächenschrift des Systems, sonst die mitgelieferte.
pub fn fonts(ctx: &Context, look: &Look) {
    let mut f = FontDefinitions::default();
    let own = |bold: bool| {
        let (data, index) = pixelflop_core::text::font_data(&look.font, bold).filter(|_| !look.font.is_empty())?;
        Some(FontData { index, ..FontData::from_owned(data) })
    };
    let (own_regular, own_bold) = if look.font.is_empty() { (None, None) } else { (own(false), own(true)) };
    let load = |paths: &[&str]| paths.iter().find_map(|p| std::fs::read(p).ok()).map(FontData::from_owned);
    let (regular, bold): (&[&str], &[&str]) = if cfg!(target_os = "macos") {
        (&["/System/Library/Fonts/SFNS.ttf"], &["/System/Library/Fonts/SFNS.ttf"])
    } else if cfg!(windows) {
        (&["C:\\Windows\\Fonts\\segoeui.ttf"], &["C:\\Windows\\Fonts\\seguisb.ttf", "C:\\Windows\\Fonts\\segoeuib.ttf"])
    } else {
        (
            &["/usr/share/fonts/truetype/noto/NotoSans-Regular.ttf", "/usr/share/fonts/noto/NotoSans-Regular.ttf", "/usr/share/fonts/google-noto/NotoSans-Regular.ttf", "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf"],
            &["/usr/share/fonts/truetype/noto/NotoSans-Bold.ttf", "/usr/share/fonts/noto/NotoSans-Bold.ttf", "/usr/share/fonts/google-noto/NotoSans-Bold.ttf", "/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf"],
        )
    };
    let fallback = f.families.get(&FontFamily::Proportional).cloned().unwrap_or_default();
    let mut semi = fallback.clone();
    let system = own_bold.is_none();
    if let Some(mut d) = own_regular.or_else(|| load(regular)) {
        d.tweak.scale = look.font_size;
        f.font_data.insert("ui".into(), Arc::new(d));
        f.families.entry(FontFamily::Proportional).or_default().insert(0, "ui".into());
        semi.insert(0, "ui".into());
    }
    if let Some(mut data) = own_bold.or_else(|| load(bold)) {
        data.tweak.scale = look.font_size;
        if cfg!(target_os = "macos") && system {
            data.tweak.coords = epaint::text::VariationCoords::new([(b"wght", 620.0f32)]);
        }
        f.font_data.insert("ui-semibold".into(), Arc::new(data));
        semi.insert(0, "ui-semibold".into());
    }
    f.families.insert(FontFamily::Name("semibold".into()), semi);
    ctx.set_fonts(f);
    ctx.set_font_providers(vec![Arc::new(other_scripts)]);
    ctx.set_missing_glyph_policy(epaint::text::MissingGlyphPolicy::Tofu);
}
