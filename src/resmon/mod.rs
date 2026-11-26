mod disk;
mod memory;
mod network;

pub use disk::*;
pub use memory::*;
pub use network::*;

use eframe::egui::{self, Align2, Color32, FontId, Pos2, Rect, Sense, Stroke};
use std::collections::VecDeque;






use crate::theme;

// ============================================================================
// OSCILLOSCOPE GRAPH (Resmon classic green-on-black 60s monitor)
// ============================================================================

#[derive(Clone)]
pub struct ResmonOscilloscope {
    pub history: VecDeque<f32>,
    pub secondary_history: Option<VecDeque<f32>>,
    pub max_val: f32,
    pub title: String,
    pub top_label: String,
    pub bottom_label: String,
    pub primary_color: Color32,
    pub secondary_color: Color32,
    pub fill_color: Color32,
}

impl ResmonOscilloscope {
    pub fn new(title: &str, top_label: &str, bottom_label: &str, max_val: f32, color: Color32) -> Self {
        let mut history = VecDeque::with_capacity(60);
        for _ in 0..60 {
            history.push_back(0.0);
        }
        let fill_color = Color32::from_rgba_unmultiplied(color.r() / 3, color.g() / 2, color.b() / 3, 50);
        Self {
            history,
            secondary_history: None,
            max_val,
            title: title.to_string(),
            top_label: top_label.to_string(),
            bottom_label: bottom_label.to_string(),
            primary_color: color,
            secondary_color: Color32::from_rgb(0, 160, 255),
            fill_color,
        }
    }

    pub fn with_secondary(mut self, color: Color32) -> Self {
        let mut sec = VecDeque::with_capacity(60);
        for _ in 0..60 {
            sec.push_back(0.0);
        }
        self.secondary_history = Some(sec);
        self.secondary_color = color;
        self
    }

    pub fn push(&mut self, val: f32) {
        if self.history.len() >= 60 {
            self.history.pop_front();
        }
        self.history.push_back(val);
    }

    pub fn push_secondary(&mut self, val: f32) {
        if let Some(sec) = &mut self.secondary_history {
            if sec.len() >= 60 {
                sec.pop_front();
            }
            sec.push_back(val);
        }
    }

    pub fn ui(&self, ui: &mut egui::Ui, width: f32, height: f32) {
        ui.vertical(|ui| {
            // Header text
            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new(crate::i18n::t_dyn(&self.title).as_ref())
                        .size(11.5)
                        .strong()
                        .color(theme::text_color()),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(
                        egui::RichText::new(&self.top_label)
                            .size(11.0)
                            .color(theme::text_dim()),
                    );
                });
            });

            let (rect, _) = ui.allocate_exact_size(egui::vec2(width, height), Sense::hover());
            let painter = ui.painter_at(rect);

            // Black background
            painter.rect_filled(rect, 2.0, Color32::from_rgb(0, 0, 0));
            // Dark border
            painter.rect_stroke(rect, 2.0, Stroke::new(1.0, Color32::from_rgb(30, 45, 35)), egui::StrokeKind::Inside);

            // Grid lines (Resmon oscilloscope style)
            let grid_col = Color32::from_rgb(0, 42, 16);
            let stroke_grid = Stroke::new(1.0, grid_col);
            let n_h = 6;
            for i in 1..n_h {
                let y = rect.top() + (rect.height() / n_h as f32) * i as f32;
                painter.line_segment([Pos2::new(rect.left(), y), Pos2::new(rect.right(), y)], stroke_grid);
            }
            let n_w = 10;
            for i in 1..n_w {
                let x = rect.left() + (rect.width() / n_w as f32) * i as f32;
                painter.line_segment([Pos2::new(x, rect.top()), Pos2::new(x, rect.bottom())], stroke_grid);
            }

            // Draw primary waveform
            let n = self.history.len();
            if n >= 2 {
                let step_x = rect.width() / (n.saturating_sub(1).max(1) as f32);
                let mut max_val = self.max_val;
                for &v in &self.history {
                    if v > max_val {
                        max_val = v;
                    }
                }
                if let Some(sec) = &self.secondary_history {
                    for &v in sec {
                        if v > max_val {
                            max_val = v;
                        }
                    }
                }
                if max_val <= 0.0001 {
                    max_val = 1.0;
                }

                let mut points = Vec::with_capacity(n);
                for (i, &v) in self.history.iter().enumerate() {
                    let x = rect.left() + (i as f32) * step_x;
                    let frac = (v / max_val).clamp(0.0, 1.0);
                    let y = rect.bottom() - frac * (rect.height() - 2.0) - 1.0;
                    points.push(Pos2::new(x, y));
                }

                // Fill area using quad-strip mesh (safe for non-convex waveforms)
                let mut mesh = egui::Mesh::default();
                for pair in points.windows(2) {
                    let (a, b) = (pair[0], pair[1]);
                    let idx = mesh.vertices.len() as u32;
                    mesh.colored_vertex(a, self.fill_color);
                    mesh.colored_vertex(b, self.fill_color);
                    mesh.colored_vertex(Pos2::new(b.x, rect.bottom()), self.fill_color);
                    mesh.colored_vertex(Pos2::new(a.x, rect.bottom()), self.fill_color);
                    mesh.add_triangle(idx, idx + 1, idx + 2);
                    mesh.add_triangle(idx, idx + 2, idx + 3);
                }
                painter.add(egui::Shape::mesh(mesh));

                // Primary line
                for pair in points.windows(2) {
                    painter.line_segment([pair[0], pair[1]], Stroke::new(1.3, self.primary_color));
                }

                // Secondary line (if present)
                if let Some(sec) = &self.secondary_history {
                    let mut sec_points = Vec::with_capacity(sec.len());
                    for (i, &v) in sec.iter().enumerate() {
                        let x = rect.left() + (i as f32) * step_x;
                        let frac = (v / max_val).clamp(0.0, 1.0);
                        let y = rect.bottom() - frac * (rect.height() - 2.0) - 1.0;
                        sec_points.push(Pos2::new(x, y));
                    }
                    for pair in sec_points.windows(2) {
                        painter.line_segment([pair[0], pair[1]], Stroke::new(1.2, self.secondary_color));
                    }
                }
            }

            // Bottom scale text
            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new(crate::i18n::t("60 Segundos"))
                        .size(10.0)
                        .color(theme::text_dim()),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(
                        egui::RichText::new(&self.bottom_label)
                            .size(10.0)
                            .color(theme::text_dim()),
                    );
                });
            });
            ui.add_space(6.0);
        });
    }
}

// ============================================================================
// RESMON COLLAPSIBLE SECTION BANNER
// ============================================================================

pub(super) fn render_section_banner(
    ui: &mut egui::Ui,
    title: &str,
    icon: &str,
    expanded: &mut bool,
    summary_right: impl FnOnce(&mut egui::Ui),
) {
    let banner_h = 26.0;
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), banner_h), Sense::click());
    if resp.clicked() {
        *expanded = !*expanded;
    }

    let painter = ui.painter_at(rect);
    let bg_color = if resp.hovered() {
        Color32::from_rgba_unmultiplied(255, 255, 255, 18)
    } else {
        Color32::from_rgba_unmultiplied(255, 255, 255, 10)
    };
    painter.rect_filled(rect, 3.0, bg_color);
    painter.rect_stroke(rect, 3.0, Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 24)), egui::StrokeKind::Inside);

    // Chevron
    let chev = if *expanded { "\u{E70E}" } else { "\u{E70D}" };
    painter.text(
        Pos2::new(rect.left() + 8.0, rect.center().y),
        Align2::LEFT_CENTER,
        chev,
        FontId::proportional(11.0),
        theme::text_dim(),
    );

    // Icon & Title
    let title_x = rect.left() + 26.0;
    let title_tr = crate::i18n::t_dyn(title);
    let title_full = format!("{icon}  {title_tr}");
    painter.text(
        Pos2::new(title_x, rect.center().y),
        Align2::LEFT_CENTER,
        title_full,
        FontId::proportional(12.5),
        theme::text_color(),
    );

    // Right-aligned summary
    let mut right_ui = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(Rect::from_min_max(
                Pos2::new(rect.left() + 220.0, rect.top()),
                Pos2::new(rect.right() - 8.0, rect.bottom()),
            ))
            .layout(egui::Layout::right_to_left(egui::Align::Center)),
    );
    summary_right(&mut right_ui);
}

// ============================================================================
// FIXED-HEADER / FIXED-COLUMN TABLE COMPONENTS
// ============================================================================

#[derive(Clone, Copy)]
pub struct ResmonColDef {
    pub title: &'static str,
    pub base_width: f32,
    pub min_width: f32,
    pub right_align: bool,
    pub is_flex: bool,
    pub sort_idx: Option<usize>,
}

pub(super) fn compute_col_widths(cols: &[ResmonColDef], avail_w: f32) -> (Vec<f32>, Vec<f32>, f32) {
    let base_sum: f32 = cols.iter().map(|c| c.base_width).sum();
    let flex_count = cols.iter().filter(|c| c.is_flex).count().max(1) as f32;
    let extra = (avail_w - base_sum).max(0.0);
    let flex_extra = extra / flex_count;

    let widths: Vec<f32> = cols
        .iter()
        .map(|c| {
            let w = if c.is_flex {
                c.base_width + flex_extra
            } else {
                c.base_width
            };
            w.max(c.min_width)
        })
        .collect();

    let mut xs = Vec::with_capacity(widths.len() + 1);
    let mut acc = 0.0f32;
    xs.push(acc);
    for &w in &widths {
        acc += w;
        xs.push(acc);
    }
    let total_w = acc.max(avail_w);
    (widths, xs, total_w)
}

pub(super) fn render_table_header(
    ui: &mut egui::Ui,
    cols: &[ResmonColDef],
    xs: &[f32],
    table_w: f32,
    current_sort: usize,
    current_desc: bool,
    mut on_sort: impl FnMut(usize),
) {
    let header_h = 26.0;
    let (hrect, _) = ui.allocate_exact_size(egui::vec2(table_w, header_h), Sense::hover());
    let painter = ui.painter_at(hrect);

    painter.rect_filled(hrect, 0.0, Color32::from_rgba_unmultiplied(255, 255, 255, 6));

    let font_hdr = FontId::proportional(11.5);

    for (i, col) in cols.iter().enumerate() {
        let cell_r = Rect::from_min_max(
            Pos2::new(hrect.left() + xs[i], hrect.top()),
            Pos2::new(hrect.left() + xs[i + 1], hrect.bottom()),
        );

        if let Some(sort_idx) = col.sort_idx {
            let resp = ui.interact(cell_r, ui.id().with(("resmon_th", col.title, i)), Sense::click());
            let is_sorted = current_sort == sort_idx;

            if is_sorted {
                painter.rect_filled(cell_r.shrink2(egui::vec2(1.0, 2.0)), 3.0, Color32::from_rgba_unmultiplied(96, 205, 255, 20));
                painter.line_segment(
                    [
                        Pos2::new(cell_r.left() + 4.0, cell_r.bottom() - 1.0),
                        Pos2::new(cell_r.right() - 4.0, cell_r.bottom() - 1.0),
                    ],
                    Stroke::new(2.0, theme::accent_color()),
                );
            } else if resp.hovered() {
                painter.rect_filled(cell_r.shrink2(egui::vec2(1.0, 2.0)), 3.0, theme::nav_hover());
            }

            if resp.clicked() {
                on_sort(sort_idx);
            }

            let arrow = if is_sorted {
                if current_desc { " ▾" } else { " ▴" }
            } else {
                ""
            };
            let title_with_arrow = format!("{}{}", crate::i18n::t(col.title), arrow);
            let p_clip = ui.painter().with_clip_rect(cell_r.shrink2(egui::vec2(4.0, 0.0)));

            let (pos, al) = if col.right_align {
                (Pos2::new(cell_r.right() - 8.0, cell_r.center().y), Align2::RIGHT_CENTER)
            } else {
                (Pos2::new(cell_r.left() + 8.0, cell_r.center().y), Align2::LEFT_CENTER)
            };

            p_clip.text(
                pos,
                al,
                title_with_arrow,
                font_hdr.clone(),
                if is_sorted { theme::accent_color() } else { theme::text_dim() },
            );
        } else if !col.title.is_empty() {
            let p_clip = ui.painter().with_clip_rect(cell_r.shrink2(egui::vec2(4.0, 0.0)));
            let (pos, al) = if col.right_align {
                (Pos2::new(cell_r.right() - 8.0, cell_r.center().y), Align2::RIGHT_CENTER)
            } else {
                (Pos2::new(cell_r.left() + 8.0, cell_r.center().y), Align2::LEFT_CENTER)
            };
            p_clip.text(pos, al, crate::i18n::t(col.title), font_hdr.clone(), theme::text_dim());
        }

        // Column divider line
        if i + 1 < cols.len() {
            painter.line_segment(
                [
                    Pos2::new(cell_r.right(), hrect.top() + 4.0),
                    Pos2::new(cell_r.right(), hrect.bottom() - 4.0),
                ],
                Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 18)),
            );
        }
    }

    // Bottom border under header
    painter.line_segment(
        [Pos2::new(hrect.left(), hrect.bottom()), Pos2::new(hrect.right(), hrect.bottom())],
        Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 24)),
    );
}

pub(super) fn render_cell_text(
    ui: &mut egui::Ui,
    cell_r: Rect,
    text: &str,
    right_align: bool,
    color: Color32,
    strong: bool,
) {
    let font = if strong {
        FontId::new(11.5, egui::FontFamily::Proportional)
    } else {
        FontId::proportional(11.5)
    };
    let max_w = (cell_r.width() - 14.0).max(10.0);
    let ellipsized = crate::procs::ellipsize(ui, text, &font, max_w);
    let p_clip = ui.painter().with_clip_rect(cell_r.shrink2(egui::vec2(2.0, 0.0)));
    let (pos, al) = if right_align {
        (Pos2::new(cell_r.right() - 8.0, cell_r.center().y), Align2::RIGHT_CENTER)
    } else {
        (Pos2::new(cell_r.left() + 8.0, cell_r.center().y), Align2::LEFT_CENTER)
    };
    p_clip.text(pos, al, ellipsized, font, color);
}

pub(super) fn render_cell_checkbox(
    ui: &mut egui::Ui,
    cell_r: Rect,
    pid: u32,
    is_checked: bool,
) -> bool {
    let chk_box = Rect::from_center_size(cell_r.center(), egui::vec2(13.0, 13.0));
    let resp = ui.interact(cell_r, ui.id().with(("resmon_chk", pid)), Sense::click());
    let painter = ui.painter();
    if is_checked {
        painter.rect_filled(chk_box, 2.5, theme::accent_color());
        let p1 = Pos2::new(chk_box.left() + 3.0, chk_box.center().y);
        let p2 = Pos2::new(chk_box.center().x - 0.5, chk_box.bottom() - 3.5);
        let p3 = Pos2::new(chk_box.right() - 3.0, chk_box.top() + 3.5);
        painter.line_segment([p1, p2], Stroke::new(1.8, Color32::WHITE));
        painter.line_segment([p2, p3], Stroke::new(1.8, Color32::WHITE));
    } else {
        let border_col = if resp.hovered() {
            theme::text_color()
        } else {
            Color32::from_rgba_unmultiplied(255, 255, 255, 90)
        };
        painter.rect_stroke(chk_box, 2.5, Stroke::new(1.2, border_col), egui::StrokeKind::Inside);
        if resp.hovered() {
            painter.rect_filled(chk_box, 2.5, Color32::from_rgba_unmultiplied(255, 255, 255, 20));
        }
    }
    resp.clicked()
}

// ============================================================================
pub(super) fn render_resmon_proc_context_menu(
    resp: &egui::Response,
    pid: u32,
    name: &str,
    path: &str,
    open_props_pid: &mut Option<u32>,
    toast: &mut Option<String>,
) {
    if resp.double_clicked() {
        *open_props_pid = Some(pid);
    }
    resp.context_menu(|ui| {
        ui.set_min_width(220.0);
        ui.label(
            egui::RichText::new(format!("{} (PID {})", name, pid))
                .strong()
                .size(11.5)
                .color(theme::accent_color()),
        );
        ui.separator();

        if ui
            .button(crate::i18n::tr3(
                "\u{E946}  Propriedades Completas",
                "\u{E946}  Full Properties",
                "\u{E946}  Propiedades completas",
            ))
            .clicked()
        {
            *open_props_pid = Some(pid);
            ui.close_kind(egui::UiKind::Menu);
        }

        if ui
            .button(crate::i18n::tr3(
                "\u{EA99}  Limpar Memória (Empty Working Set)",
                "\u{EA99}  Trim Memory (Empty Working Set)",
                "\u{EA99}  Limpiar memoria (Empty Working Set)",
            ))
            .clicked()
        {
            if crate::native::empty_process_working_set(pid) {
                *toast = Some(format!("Working Set: {} (PID {})", name, pid));
            } else {
                *toast = Some(format!(
                    "{}: {} (PID {})",
                    crate::i18n::tr3("Acesso negado", "Access denied", "Acceso denegado"),
                    name,
                    pid
                ));
            }
            ui.close_kind(egui::UiKind::Menu);
        }

        if !path.is_empty()
            && ui
                .button(format!("\u{E8DA}  {}", crate::i18n::t("Abrir local do arquivo")))
                .clicked()
        {
            crate::native::open_location(path);
            ui.close_kind(egui::UiKind::Menu);
        }

        ui.separator();

        if ui
            .button(format!("\u{E769}  {}", crate::i18n::t("Suspender Processo")))
            .clicked()
        {
            match crate::native::suspend_process(pid) {
                Ok(_) => *toast = Some(format!("{}: {} (PID {})", crate::i18n::t("Suspenso"), name, pid)),
                Err(e) => *toast = Some(format!("Erro: {e}")),
            }
            ui.close_kind(egui::UiKind::Menu);
        }

        if ui
            .button(format!("\u{E768}  {}", crate::i18n::t("Retomar Processo")))
            .clicked()
        {
            match crate::native::resume_process(pid) {
                Ok(_) => *toast = Some(format!("{}: {} (PID {})", crate::i18n::t("Retomar"), name, pid)),
                Err(e) => *toast = Some(format!("Erro: {e}")),
            }
            ui.close_kind(egui::UiKind::Menu);
        }

        ui.separator();

        if ui
            .button(
                egui::RichText::new(format!("\u{E711}  {}", crate::i18n::t("Encerrar Processo")))
                    .color(theme::danger_color()),
            )
            .clicked()
        {
            match crate::native::kill(pid) {
                Ok(_) => *toast = Some(format!("PID {} ({}) — {}", pid, name, crate::i18n::t("Finalizar"))),
                Err(e) => *toast = Some(format!("Erro: {e}")),
            }
            ui.close_kind(egui::UiKind::Menu);
        }
    });
}


// ============================================================================
// HELPER FUNCTIONS & COMPONENTS
// ============================================================================

pub(super) fn render_swatch_card(ui: &mut egui::Ui, color: Color32, label: &str, value: &str) {
    ui.horizontal(|ui| {
        let (swatch_r, _) = ui.allocate_exact_size(egui::vec2(12.0, 12.0), Sense::hover());
        ui.painter().rect_filled(swatch_r, 2.0, color);
        ui.vertical(|ui| {
            ui.label(egui::RichText::new(crate::i18n::t_dyn(label).as_ref()).size(11.0).color(theme::text_dim()));
            ui.label(egui::RichText::new(value).size(12.0).strong().color(theme::text_color()));
        });
        ui.add_space(10.0);
    });
}

pub(super) fn fmt_thousands(num: u64) -> String {
    crate::native::fmt_thousands(num)
}
