use eframe::egui::{self, Align2, Color32, FontId, Pos2, Sense, Stroke};
use std::sync::atomic::{AtomicU8, Ordering};

// Active resolved theme: 0 = Dark, 1 = Light, 2 = HighContrast
static ACTIVE_THEME: AtomicU8 = AtomicU8::new(0);

pub fn is_light_theme() -> bool {
    ACTIVE_THEME.load(Ordering::Acquire) == 1
}

pub fn title_bg() -> Color32 {
    match ACTIVE_THEME.load(Ordering::Acquire) {
        1 => Color32::from_rgb(0xea, 0xea, 0xea),
        2 => Color32::BLACK,
        _ => TITLE_BG,
    }
}

pub fn content_bg() -> Color32 {
    match ACTIVE_THEME.load(Ordering::Acquire) {
        1 => Color32::from_rgb(0xf3, 0xf3, 0xf3),
        2 => Color32::BLACK,
        _ => CONTENT_BG,
    }
}

pub fn panel_bg() -> Color32 {
    match ACTIVE_THEME.load(Ordering::Acquire) {
        1 => Color32::from_rgb(0xff, 0xff, 0xff),
        2 => Color32::from_rgb(0x0c, 0x0c, 0x0c),
        _ => PANEL_BG,
    }
}

pub fn nav_selected() -> Color32 {
    match ACTIVE_THEME.load(Ordering::Acquire) {
        1 => Color32::from_rgb(0xdc, 0xe8, 0xf6),
        2 => Color32::from_rgb(0x00, 0x4e, 0x9a),
        _ => NAV_SELECTED,
    }
}

pub fn nav_hover() -> Color32 {
    match ACTIVE_THEME.load(Ordering::Acquire) {
        1 => Color32::from_rgb(0xe2, 0xe2, 0xe2),
        2 => Color32::from_rgb(0x1f, 0x1f, 0x1f),
        _ => NAV_HOVER,
    }
}

pub fn text_color() -> Color32 {
    match ACTIVE_THEME.load(Ordering::Acquire) {
        1 => Color32::from_rgb(0x1a, 0x1a, 0x1a),
        _ => TEXT,
    }
}

pub fn text_dim() -> Color32 {
    match ACTIVE_THEME.load(Ordering::Acquire) {
        1 => Color32::from_rgb(0x4a, 0x4a, 0x4a),
        2 => Color32::from_rgb(0xe0, 0xe0, 0xe0),
        _ => TEXT_DIM,
    }
}

pub fn grid_line() -> Color32 {
    match ACTIVE_THEME.load(Ordering::Acquire) {
        1 => Color32::from_rgb(0xcc, 0xcc, 0xcc),
        2 => Color32::from_rgb(0xff, 0xff, 0x00),
        _ => GRID_LINE,
    }
}

pub fn accent_color() -> Color32 {
    match ACTIVE_THEME.load(Ordering::Acquire) {
        1 => Color32::from_rgb(0x00, 0x5a, 0x9e),
        2 => Color32::from_rgb(0x00, 0xff, 0xff),
        _ => ACCENT,
    }
}

pub fn danger_color() -> Color32 {
    match ACTIVE_THEME.load(Ordering::Acquire) {
        1 => Color32::from_rgb(0xc4, 0x2b, 0x1c),
        2 => Color32::from_rgb(0xff, 0x55, 0x55),
        _ => DANGER,
    }
}

pub fn success_color() -> Color32 {
    match ACTIVE_THEME.load(Ordering::Acquire) {
        1 => Color32::from_rgb(0x10, 0x7c, 0x10),
        2 => Color32::from_rgb(0x00, 0xff, 0x66),
        _ => Color32::from_rgb(0x58, 0xd6, 0x8d),
    }
}

pub fn warning_color() -> Color32 {
    match ACTIVE_THEME.load(Ordering::Acquire) {
        1 => Color32::from_rgb(0xb4, 0x53, 0x09),
        2 => Color32::from_rgb(0xff, 0xff, 0x00),
        _ => Color32::from_rgb(0xfc, 0xc4, 0x19),
    }
}

pub fn heat_base() -> Color32 {
    match ACTIVE_THEME.load(Ordering::Acquire) {
        1 => Color32::from_rgb(0xdf, 0xee, 0xfc),
        2 => Color32::from_rgb(0x00, 0x26, 0x54),
        _ => HEAT_BASE,
    }
}

pub fn heat_max() -> Color32 {
    match ACTIVE_THEME.load(Ordering::Acquire) {
        1 => Color32::from_rgb(0x90, 0xc8, 0xf6),
        2 => Color32::from_rgb(0x00, 0x5a, 0x9e),
        _ => HEAT_MAX,
    }
}

pub fn sparkline_color(metric_idx: usize) -> Color32 {
    if is_light_theme() {
        match metric_idx {
            0 => Color32::from_rgb(0x00, 0x5a, 0x9e), // CPU: Deep Blue
            1 => Color32::from_rgb(0x7b, 0x2c, 0xbf), // Mem: Deep Purple
            2 => Color32::from_rgb(0x00, 0x79, 0x6b), // Disk: Deep Teal
            3 => Color32::from_rgb(0xd9, 0x77, 0x06), // Net: Deep Amber
            4 => Color32::from_rgb(0xb4, 0x53, 0x09), // GPU: Burnt Gold
            _ => accent_color(),
        }
    } else {
        match metric_idx {
            0 => accent_color(),
            1 => Color32::from_rgb(0xbb, 0x86, 0xfc),
            2 => Color32::from_rgb(0x20, 0xdb, 0xb8),
            3 => Color32::from_rgb(0xff, 0xa5, 0x00),
            4 => Color32::from_rgb(0xf5, 0xc5, 0x18),
            _ => accent_color(),
        }
    }
}

pub const TITLE_BG: Color32 = Color32::from_rgb(0x1f, 0x1f, 0x1f);
pub const CONTENT_BG: Color32 = Color32::from_rgb(0x19, 0x19, 0x19);
pub const PANEL_BG: Color32 = Color32::from_rgb(0x25, 0x25, 0x25);
pub const NAV_SELECTED: Color32 = Color32::from_rgb(0x2d, 0x2d, 0x2d);
pub const NAV_HOVER: Color32 = Color32::from_rgb(0x29, 0x29, 0x29);
pub const ACCENT: Color32 = Color32::from_rgb(0x60, 0xcd, 0xff);
pub const TEXT: Color32 = Color32::from_rgb(0xff, 0xff, 0xff);
pub const TEXT_DIM: Color32 = Color32::from_rgb(0xc5, 0xc5, 0xc5);
pub const GRID_LINE: Color32 = Color32::from_rgb(0x38, 0x38, 0x38);
pub const HEAT_BASE: Color32 = Color32::from_rgb(0x0a, 0x1f, 0x44);
pub const HEAT_MAX: Color32 = Color32::from_rgb(0x00, 0x4e, 0x9a);

pub const CPU_COLOR: Color32 = Color32::from_rgb(0x17, 0xa5, 0xd6);
pub const MEM_COLOR: Color32 = Color32::from_rgb(0x8b, 0x12, 0xae);
pub const DISK_COLOR: Color32 = Color32::from_rgb(0x4d, 0xa5, 0x00);
pub const NET_COLOR: Color32 = Color32::from_rgb(0xa7, 0x4a, 0x6c);
pub const GPU_COLOR: Color32 = Color32::from_rgb(0x60, 0xcd, 0xff);
pub const DANGER: Color32 = Color32::from_rgb(0xff, 0x6b, 0x6b);

pub const ICON_FONT_DATA: &[u8] = include_bytes!("../assets/SegoeIcons.ttf");

/// Detects whether Windows is configured to use Light mode for apps.
pub fn detect_windows_light_mode() -> bool {
    let hkcu = winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER);
    hkcu.open_subkey(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize")
        .ok()
        .and_then(|k| k.get_value::<u32, _>("AppsUseLightTheme").ok())
        .map(|v| v == 1)
        .unwrap_or(false)
}

pub fn apply_visuals(ctx: &egui::Context, mode: crate::config::ThemeMode) {
    use crate::config::ThemeMode;
    let resolved = match mode {
        ThemeMode::Auto => {
            if detect_windows_light_mode() {
                ThemeMode::Light
            } else {
                ThemeMode::Dark
            }
        }
        other => other,
    };
    ACTIVE_THEME.store(
        match resolved {
            ThemeMode::Light => 1,
            ThemeMode::HighContrast => 2,
            ThemeMode::Dark | ThemeMode::Auto => 0,
        },
        Ordering::Release,
    );

    let mut v = match resolved {
        ThemeMode::Light => {
            let mut l = egui::Visuals::light();
            l.panel_fill = Color32::from_rgb(0xf3, 0xf3, 0xf3);
            l.window_fill = Color32::from_rgb(0xff, 0xff, 0xff);
            l.extreme_bg_color = Color32::from_rgb(0xe8, 0xe8, 0xe8);
            l.override_text_color = Some(Color32::from_rgb(0x1a, 0x1a, 0x1a));
            l.hyperlink_color = Color32::from_rgb(0x00, 0x5a, 0x9e);
            l.selection.bg_fill = Color32::from_rgb(0x00, 0x67, 0xc0);
            l.selection.stroke = Stroke::new(1.0, Color32::WHITE);
            l
        }
        ThemeMode::HighContrast => {
            let mut hc = egui::Visuals::dark();
            hc.panel_fill = Color32::BLACK;
            hc.window_fill = Color32::BLACK;
            hc.extreme_bg_color = Color32::from_rgb(0x0a, 0x0a, 0x0a);
            hc.override_text_color = Some(Color32::WHITE);
            hc.widgets.noninteractive.bg_stroke = Stroke::new(1.5, Color32::from_rgb(0xff, 0xff, 0x00));
            hc.widgets.inactive.bg_stroke = Stroke::new(1.5, Color32::WHITE);
            hc.widgets.hovered.bg_stroke = Stroke::new(2.0, Color32::from_rgb(0x00, 0xff, 0xff));
            hc.selection.bg_fill = Color32::from_rgb(0x00, 0x4e, 0x9a);
            hc
        }
        ThemeMode::Dark | ThemeMode::Auto => {
            let mut d = egui::Visuals::dark();
            d.panel_fill = CONTENT_BG;
            d.window_fill = PANEL_BG;
            d.extreme_bg_color = Color32::from_rgb(0x22, 0x22, 0x22);
            d.override_text_color = Some(TEXT);
            d.widgets.noninteractive.bg_stroke = egui::Stroke::new(1.0, GRID_LINE);
            d.selection.bg_fill = Color32::from_rgb(0x00, 0x4e, 0x9a);
            d.widgets.inactive.weak_bg_fill = Color32::from_rgb(0x2b, 0x2b, 0x2b);
            d.widgets.inactive.bg_fill = Color32::from_rgb(0x2b, 0x2b, 0x2b);
            d.widgets.inactive.bg_stroke = Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 20));
            d.widgets.hovered.weak_bg_fill = Color32::from_rgb(0x35, 0x35, 0x35);
            d.widgets.hovered.bg_fill = Color32::from_rgb(0x35, 0x35, 0x35);
            d.widgets.hovered.bg_stroke = Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 38));
            d.widgets.active.weak_bg_fill = Color32::from_rgb(0x24, 0x24, 0x24);
            d.widgets.active.bg_fill = Color32::from_rgb(0x24, 0x24, 0x24);
            d.widgets.active.bg_stroke = Stroke::new(1.0, ACCENT);
            d
        }
    };

    let cr = egui::CornerRadius::same(6);
    v.widgets.noninteractive.corner_radius = cr;
    v.widgets.inactive.corner_radius = cr;
    v.widgets.hovered.corner_radius = cr;
    v.widgets.active.corner_radius = cr;
    v.widgets.open.corner_radius = cr;
    v.window_corner_radius = egui::CornerRadius::same(8);
    v.menu_corner_radius = egui::CornerRadius::same(8);
    ctx.set_visuals(v);
}

pub fn apply(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::empty();

    let win_dir = std::env::var("WINDIR").unwrap_or_else(|_| r"C:\Windows".to_string());
    let load_first = |fonts: &mut egui::FontDefinitions, key: &str, candidates: &[&str]| -> bool {
        for file in candidates {
            let path = format!(r"{}\Fonts\{}", win_dir, file);
            if let Ok(bytes) = std::fs::read(&path) {
                fonts.font_data.insert(
                    key.to_owned(),
                    std::sync::Arc::new(egui::FontData::from_owned(bytes)),
                );
                return true;
            }
        }
        false
    };

    // Native Windows 7/8/10/11 fonts loaded directly from %WINDIR%\Fonts (keeps binary tiny!)
    let has_ui = load_first(&mut fonts, "win_ui", &["SegUIVar.ttf", "segoeui.ttf", "arial.ttf", "tahoma.ttf"]);
    let has_mono = load_first(&mut fonts, "win_mono", &["consola.ttf", "lucon.ttf", "cour.ttf"]);
    let has_sym = load_first(&mut fonts, "win_sym", &["seguisym.ttf", "seguiemj.ttf"]);

    fonts.font_data.insert(
        "segoe_icons".to_owned(),
        std::sync::Arc::new(egui::FontData::from_static(ICON_FONT_DATA)),
    );

    let mut prop_list = Vec::new();
    if has_ui {
        prop_list.push("win_ui".to_owned());
    }
    prop_list.push("segoe_icons".to_owned());
    if has_sym {
        prop_list.push("win_sym".to_owned());
    }
    if has_mono {
        prop_list.push("win_mono".to_owned());
    }
    fonts.families.insert(egui::FontFamily::Proportional, prop_list);

    let mut mono_list = Vec::new();
    if has_mono {
        mono_list.push("win_mono".to_owned());
    }
    mono_list.push("segoe_icons".to_owned());
    if has_sym {
        mono_list.push("win_sym".to_owned());
    }
    if has_ui {
        mono_list.push("win_ui".to_owned());
    }
    fonts.families.insert(egui::FontFamily::Monospace, mono_list);

    ctx.set_fonts(fonts);
    apply_visuals(ctx, crate::config::ThemeMode::Dark);

    let mut style = (*ctx.global_style()).clone();
    style.spacing.item_spacing = egui::vec2(8.0, 4.0);
    style.spacing.button_padding = egui::vec2(10.0, 5.0);
    ctx.set_global_style(style);
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum BtnKind {
    Normal,
    Primary,
    Danger,
    Eco,
    Default,
    Accent,
    Subtle,
}

/// Renders a polished Windows 11 Fluent command bar button with icon, label, top specular border, and smooth hover state.
pub fn fluent_button_ex(
    ui: &mut egui::Ui,
    icon: &str,
    icon_color: Option<Color32>,
    label: &str,
    enabled: bool,
    kind: BtnKind,
) -> egui::Response {
    let label = crate::i18n::t_dyn(label);
    let label = label.as_ref();
    let font_label = FontId::proportional(12.5);
    let font_icon = FontId::proportional(13.5);

    let label_w = if label.is_empty() {
        0.0
    } else {
        ui.painter()
            .layout_no_wrap(label.to_owned(), font_label.clone(), TEXT)
            .size()
            .x
    };
    let icon_w = if icon.is_empty() { 0.0 } else { 18.0 };
    let gap = if !icon.is_empty() && !label.is_empty() { 6.0 } else { 0.0 };
    let pad_x = 12.0;
    let total_w = (pad_x * 2.0 + icon_w + gap + label_w).max(32.0);
    let height = 30.0;

    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(total_w, height), sense);

    if enabled && resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }

    let p = ui.painter_at(rect);
    let light = is_light_theme();
    let (bg, border, top_hi) = if !enabled {
        if light {
            (
                Color32::from_rgba_unmultiplied(0xe6, 0xe6, 0xe6, 180),
                Color32::from_rgba_unmultiplied(0, 0, 0, 20),
                Color32::TRANSPARENT,
            )
        } else {
            (
                Color32::from_rgba_unmultiplied(0x26, 0x26, 0x26, 140),
                Color32::from_rgba_unmultiplied(255, 255, 255, 10),
                Color32::TRANSPARENT,
            )
        }
    } else if resp.is_pointer_button_down_on() {
        match kind {
            BtnKind::Primary | BtnKind::Accent => (
                Color32::from_rgb(0x00, 0x5a, 0x9e),
                Color32::from_rgb(0x40, 0xa8, 0xf5),
                Color32::TRANSPARENT,
            ),
            BtnKind::Danger => (
                Color32::from_rgb(0x9e, 0x2a, 0x2b),
                Color32::from_rgb(0xe8, 0x5d, 0x64),
                Color32::TRANSPARENT,
            ),
            BtnKind::Eco => (
                Color32::from_rgb(0x1e, 0x5c, 0x35),
                Color32::from_rgb(0x50, 0xc8, 0x78),
                Color32::TRANSPARENT,
            ),
            BtnKind::Normal | BtnKind::Default | BtnKind::Subtle => {
                if light {
                    (Color32::from_rgb(0xd8, 0xd8, 0xd8), Color32::from_rgba_unmultiplied(0, 0, 0, 40), Color32::TRANSPARENT)
                } else {
                    (Color32::from_rgb(0x23, 0x23, 0x23), Color32::from_rgba_unmultiplied(255, 255, 255, 20), Color32::TRANSPARENT)
                }
            }
        }
    } else if resp.hovered() {
        match kind {
            BtnKind::Primary | BtnKind::Accent => (
                Color32::from_rgb(0x00, 0x74, 0xcc),
                Color32::from_rgb(0x70, 0xd4, 0xff),
                Color32::from_rgba_unmultiplied(255, 255, 255, 55),
            ),
            BtnKind::Danger => (
                Color32::from_rgb(0xb8, 0x32, 0x36),
                Color32::from_rgb(0xff, 0x75, 0x7c),
                Color32::from_rgba_unmultiplied(255, 180, 180, 45),
            ),
            BtnKind::Eco => (
                Color32::from_rgb(0x24, 0x6b, 0x3e),
                Color32::from_rgb(0x58, 0xd6, 0x8d),
                Color32::from_rgba_unmultiplied(180, 255, 200, 45),
            ),
            BtnKind::Normal | BtnKind::Default | BtnKind::Subtle => {
                if light {
                    (Color32::from_rgb(0xe8, 0xe8, 0xe8), Color32::from_rgba_unmultiplied(0, 0, 0, 45), Color32::TRANSPARENT)
                } else {
                    (Color32::from_rgb(0x36, 0x36, 0x36), Color32::from_rgba_unmultiplied(255, 255, 255, 36), Color32::from_rgba_unmultiplied(255, 255, 255, 48))
                }
            }
        }
    } else {
        match kind {
            BtnKind::Primary | BtnKind::Accent => (
                Color32::from_rgb(0x00, 0x67, 0xb8),
                Color32::from_rgba_unmultiplied(96, 205, 255, 90),
                Color32::from_rgba_unmultiplied(255, 255, 255, 40),
            ),
            BtnKind::Danger => (
                if light { Color32::from_rgb(0xc8, 0x3c, 0x3e) } else { Color32::from_rgb(0x2e, 0x26, 0x27) },
                Color32::from_rgba_unmultiplied(255, 110, 110, 40),
                Color32::from_rgba_unmultiplied(255, 255, 255, 26),
            ),
            BtnKind::Eco => (
                if light { Color32::from_rgb(0x1f, 0x7a, 0x43) } else { Color32::from_rgb(0x23, 0x30, 0x27) },
                Color32::from_rgba_unmultiplied(80, 200, 120, 45),
                Color32::from_rgba_unmultiplied(255, 255, 255, 26),
            ),
            BtnKind::Normal | BtnKind::Default | BtnKind::Subtle => {
                if light {
                    (Color32::from_rgb(0xf4, 0xf4, 0xf4), Color32::from_rgba_unmultiplied(0, 0, 0, 32), Color32::TRANSPARENT)
                } else {
                    (Color32::from_rgb(0x2c, 0x2c, 0x2c), Color32::from_rgba_unmultiplied(255, 255, 255, 20), Color32::from_rgba_unmultiplied(255, 255, 255, 30))
                }
            }
        }
    };

    p.rect_filled(rect, 6.0, bg);
    p.rect_stroke(rect, 6.0, Stroke::new(1.0, border), egui::StrokeKind::Inside);
    if top_hi != Color32::TRANSPARENT {
        p.line_segment(
            [Pos2::new(rect.left() + 5.0, rect.top() + 0.5), Pos2::new(rect.right() - 5.0, rect.top() + 0.5)],
            Stroke::new(1.0, top_hi),
        );
    }

    let is_colored_btn = matches!(kind, BtnKind::Primary | BtnKind::Accent | BtnKind::Danger | BtnKind::Eco);
    let text_col = if enabled {
        if light && !is_colored_btn {
            Color32::from_rgb(0x1a, 0x1a, 0x1a)
        } else {
            TEXT
        }
    } else if light {
        Color32::from_rgba_unmultiplied(120, 120, 120, 150)
    } else {
        Color32::from_rgba_unmultiplied(180, 180, 180, 110)
    };
    let ic_col = if !enabled {
        text_col
    } else {
        icon_color.unwrap_or(match kind {
            BtnKind::Primary | BtnKind::Accent => ACCENT,
            BtnKind::Danger => Color32::from_rgb(0xff, 0x7b, 0x82),
            BtnKind::Eco => Color32::from_rgb(0x58, 0xd6, 0x8d),
            BtnKind::Normal | BtnKind::Default | BtnKind::Subtle => ACCENT,
        })
    };

    let mut cur_x = rect.left() + pad_x;
    let cy = rect.center().y;
    if !icon.is_empty() {
        p.text(
            Pos2::new(cur_x + icon_w * 0.5, cy),
            Align2::CENTER_CENTER,
            icon,
            font_icon,
            ic_col,
        );
        cur_x += icon_w + gap;
    }
    if !label.is_empty() {
        p.text(
            Pos2::new(cur_x, cy),
            Align2::LEFT_CENTER,
            label,
            font_label,
            text_col,
        );
    }

    resp
}

pub fn fluent_button(ui: &mut egui::Ui, icon: &str, label: &str, enabled: bool) -> egui::Response {
    fluent_button_ex(ui, icon, None, label, enabled, BtnKind::Normal)
}

pub fn action_button(ui: &mut egui::Ui, icon: &str, label: &str, kind: BtnKind, enabled: bool) -> egui::Response {
    fluent_button_ex(ui, icon, None, label, enabled, kind)
}

/// Blend between two colors, t in 0..=1.
pub fn lerp(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let f = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgb(f(a.r(), b.r()), f(a.g(), b.g()), f(a.b(), b.b()))
}
