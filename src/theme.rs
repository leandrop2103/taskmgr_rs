use eframe::egui::{self, Align2, Color32, FontId, Pos2, Sense, Stroke};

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
pub const SURFACE: Color32 = PANEL_BG;
pub const BORDER: Color32 = GRID_LINE;
pub const DANGER: Color32 = Color32::from_rgb(0xff, 0x6b, 0x6b);

pub const FONT_DATA: &[u8] = include_bytes!("../assets/MesloLGLNerdFont.ttf");
pub const ICON_FONT_DATA: &[u8] = include_bytes!("../assets/SegoeIcons.ttf");

pub fn apply(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();

    // Load native Windows 11 Segoe UI Variable / Segoe UI if present on the machine
    let win_dir = std::env::var("WINDIR").unwrap_or_else(|_| r"C:\Windows".to_string());
    let segoe_candidates = [
        format!(r"{}\Fonts\SegUIVar.ttf", win_dir),
        format!(r"{}\Fonts\segoeui.ttf", win_dir),
    ];
    let mut loaded_segoe = false;
    for path in &segoe_candidates {
        if let Ok(bytes) = std::fs::read(path) {
            fonts.font_data.insert(
                "segoe_ui".to_owned(),
                std::sync::Arc::new(egui::FontData::from_owned(bytes)),
            );
            loaded_segoe = true;
            break;
        }
    }

    fonts.font_data.insert(
        "meslo_nerd".to_owned(),
        std::sync::Arc::new(egui::FontData::from_static(FONT_DATA)),
    );
    fonts.font_data.insert(
        "segoe_icons".to_owned(),
        std::sync::Arc::new(egui::FontData::from_static(ICON_FONT_DATA)),
    );

    if let Some(vec) = fonts.families.get_mut(&egui::FontFamily::Proportional) {
        if loaded_segoe {
            vec.insert(0, "segoe_ui".to_owned());
            vec.insert(1, "segoe_icons".to_owned());
            vec.push("meslo_nerd".to_owned());
        } else {
            // Keep default proportional font ahead of monospace fallback
            vec.insert(0, "segoe_icons".to_owned());
            vec.push("meslo_nerd".to_owned());
        }
    }
    if let Some(vec) = fonts.families.get_mut(&egui::FontFamily::Monospace) {
        vec.insert(0, "segoe_icons".to_owned());
        vec.insert(1, "meslo_nerd".to_owned());
    }
    ctx.set_fonts(fonts);

    let mut v = egui::Visuals::dark();
    v.panel_fill = CONTENT_BG;
    v.window_fill = PANEL_BG;
    v.extreme_bg_color = Color32::from_rgb(0x22, 0x22, 0x22);
    v.override_text_color = Some(TEXT);
    v.widgets.noninteractive.bg_stroke = egui::Stroke::new(1.0, GRID_LINE);
    v.selection.bg_fill = Color32::from_rgb(0x00, 0x4e, 0x9a);

    // Windows 11 WinUI 3 Fluent button & widget styling
    let cr = egui::CornerRadius::same(6);
    v.widgets.noninteractive.corner_radius = cr;
    v.widgets.inactive.corner_radius = cr;
    v.widgets.inactive.weak_bg_fill = Color32::from_rgb(0x2b, 0x2b, 0x2b);
    v.widgets.inactive.bg_fill = Color32::from_rgb(0x2b, 0x2b, 0x2b);
    v.widgets.inactive.bg_stroke = Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 20));

    v.widgets.hovered.corner_radius = cr;
    v.widgets.hovered.weak_bg_fill = Color32::from_rgb(0x35, 0x35, 0x35);
    v.widgets.hovered.bg_fill = Color32::from_rgb(0x35, 0x35, 0x35);
    v.widgets.hovered.bg_stroke = Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 38));

    v.widgets.active.corner_radius = cr;
    v.widgets.active.weak_bg_fill = Color32::from_rgb(0x24, 0x24, 0x24);
    v.widgets.active.bg_fill = Color32::from_rgb(0x24, 0x24, 0x24);
    v.widgets.active.bg_stroke = Stroke::new(1.0, ACCENT);

    v.widgets.open.corner_radius = cr;
    v.window_corner_radius = egui::CornerRadius::same(8);
    v.menu_corner_radius = egui::CornerRadius::same(8);
    ctx.set_visuals(v);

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
    let (bg, border, top_hi) = if !enabled {
        (
            Color32::from_rgba_unmultiplied(0x26, 0x26, 0x26, 140),
            Color32::from_rgba_unmultiplied(255, 255, 255, 10),
            Color32::TRANSPARENT,
        )
    } else if resp.is_pointer_button_down_on() {
        match kind {
            BtnKind::Primary | BtnKind::Accent => (
                Color32::from_rgb(0x00, 0x5a, 0x9e),
                Color32::from_rgb(0x40, 0xa8, 0xf5),
                Color32::TRANSPARENT,
            ),
            BtnKind::Danger => (
                Color32::from_rgb(0x48, 0x22, 0x24),
                Color32::from_rgb(0xe8, 0x5d, 0x64),
                Color32::TRANSPARENT,
            ),
            BtnKind::Eco => (
                Color32::from_rgb(0x1e, 0x3b, 0x29),
                Color32::from_rgb(0x50, 0xc8, 0x78),
                Color32::TRANSPARENT,
            ),
            BtnKind::Normal | BtnKind::Default | BtnKind::Subtle => (
                Color32::from_rgb(0x23, 0x23, 0x23),
                Color32::from_rgba_unmultiplied(255, 255, 255, 20),
                Color32::TRANSPARENT,
            ),
        }
    } else if resp.hovered() {
        match kind {
            BtnKind::Primary | BtnKind::Accent => (
                Color32::from_rgb(0x00, 0x74, 0xcc),
                Color32::from_rgb(0x70, 0xd4, 0xff),
                Color32::from_rgba_unmultiplied(255, 255, 255, 55),
            ),
            BtnKind::Danger => (
                Color32::from_rgb(0x3f, 0x24, 0x26),
                Color32::from_rgb(0xff, 0x75, 0x7c),
                Color32::from_rgba_unmultiplied(255, 180, 180, 45),
            ),
            BtnKind::Eco => (
                Color32::from_rgb(0x24, 0x3e, 0x2d),
                Color32::from_rgb(0x58, 0xd6, 0x8d),
                Color32::from_rgba_unmultiplied(180, 255, 200, 45),
            ),
            BtnKind::Normal | BtnKind::Default | BtnKind::Subtle => (
                Color32::from_rgb(0x36, 0x36, 0x36),
                Color32::from_rgba_unmultiplied(255, 255, 255, 36),
                Color32::from_rgba_unmultiplied(255, 255, 255, 48),
            ),
        }
    } else {
        match kind {
            BtnKind::Primary | BtnKind::Accent => (
                Color32::from_rgb(0x00, 0x67, 0xb8),
                Color32::from_rgba_unmultiplied(96, 205, 255, 90),
                Color32::from_rgba_unmultiplied(255, 255, 255, 40),
            ),
            BtnKind::Danger => (
                Color32::from_rgb(0x2e, 0x26, 0x27),
                Color32::from_rgba_unmultiplied(255, 110, 110, 40),
                Color32::from_rgba_unmultiplied(255, 255, 255, 26),
            ),
            BtnKind::Eco => (
                Color32::from_rgb(0x23, 0x30, 0x27),
                Color32::from_rgba_unmultiplied(80, 200, 120, 45),
                Color32::from_rgba_unmultiplied(255, 255, 255, 26),
            ),
            BtnKind::Normal | BtnKind::Default | BtnKind::Subtle => (
                Color32::from_rgb(0x2c, 0x2c, 0x2c),
                Color32::from_rgba_unmultiplied(255, 255, 255, 20),
                Color32::from_rgba_unmultiplied(255, 255, 255, 30),
            ),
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

    let text_col = if enabled {
        TEXT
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
