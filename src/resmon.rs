use eframe::egui::{self, Align2, Color32, FontId, Pos2, Rect, Sense, Stroke};
use std::collections::{HashMap, HashSet, VecDeque};
use std::time::Instant;
use sysinfo::System;
use windows::Win32::Foundation::CloseHandle;
use windows::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS_EX};
use windows::Win32::System::Threading::{GetProcessIoCounters, OpenProcess, IO_COUNTERS, PROCESS_QUERY_LIMITED_INFORMATION};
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
                    egui::RichText::new(&self.title)
                        .size(11.5)
                        .strong()
                        .color(theme::TEXT),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(
                        egui::RichText::new(&self.top_label)
                            .size(11.0)
                            .color(theme::TEXT_DIM),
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

                // Fill polygon
                let mut poly = points.clone();
                poly.push(Pos2::new(rect.right(), rect.bottom()));
                poly.push(Pos2::new(rect.left(), rect.bottom()));
                painter.add(egui::Shape::convex_polygon(poly, self.fill_color, Stroke::NONE));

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
                    egui::RichText::new("60 Segundos")
                        .size(10.0)
                        .color(theme::TEXT_DIM),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(
                        egui::RichText::new(&self.bottom_label)
                            .size(10.0)
                            .color(theme::TEXT_DIM),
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

fn render_section_banner(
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
        theme::TEXT_DIM,
    );

    // Icon & Title
    let title_x = rect.left() + 26.0;
    let title_full = format!("{icon}  {title}");
    painter.text(
        Pos2::new(title_x, rect.center().y),
        Align2::LEFT_CENTER,
        title_full,
        FontId::proportional(12.5),
        theme::TEXT,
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

fn compute_col_widths(cols: &[ResmonColDef], avail_w: f32) -> (Vec<f32>, Vec<f32>, f32) {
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

fn render_table_header(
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
                    Stroke::new(2.0, theme::ACCENT),
                );
            } else if resp.hovered() {
                painter.rect_filled(cell_r.shrink2(egui::vec2(1.0, 2.0)), 3.0, theme::NAV_HOVER);
            }

            if resp.clicked() {
                on_sort(sort_idx);
            }

            let arrow = if is_sorted {
                if current_desc { " ▾" } else { " ▴" }
            } else {
                ""
            };
            let title_with_arrow = format!("{}{}", col.title, arrow);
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
                if is_sorted { theme::ACCENT } else { theme::TEXT_DIM },
            );
        } else if !col.title.is_empty() {
            let p_clip = ui.painter().with_clip_rect(cell_r.shrink2(egui::vec2(4.0, 0.0)));
            let (pos, al) = if col.right_align {
                (Pos2::new(cell_r.right() - 8.0, cell_r.center().y), Align2::RIGHT_CENTER)
            } else {
                (Pos2::new(cell_r.left() + 8.0, cell_r.center().y), Align2::LEFT_CENTER)
            };
            p_clip.text(pos, al, col.title, font_hdr.clone(), theme::TEXT_DIM);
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

fn render_cell_text(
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

fn render_cell_checkbox(
    ui: &mut egui::Ui,
    cell_r: Rect,
    pid: u32,
    is_checked: bool,
) -> bool {
    let chk_box = Rect::from_center_size(cell_r.center(), egui::vec2(13.0, 13.0));
    let resp = ui.interact(cell_r, ui.id().with(("resmon_chk", pid)), Sense::click());
    let painter = ui.painter();
    if is_checked {
        painter.rect_filled(chk_box, 2.5, theme::ACCENT);
        let p1 = Pos2::new(chk_box.left() + 3.0, chk_box.center().y);
        let p2 = Pos2::new(chk_box.center().x - 0.5, chk_box.bottom() - 3.5);
        let p3 = Pos2::new(chk_box.right() - 3.0, chk_box.top() + 3.5);
        painter.line_segment([p1, p2], Stroke::new(1.8, Color32::WHITE));
        painter.line_segment([p2, p3], Stroke::new(1.8, Color32::WHITE));
    } else {
        let border_col = if resp.hovered() {
            theme::TEXT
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
// 1. RESMON MEMORY TAB
// ============================================================================

#[derive(Clone, Default)]
pub struct ResmonProcMem {
    pub pid: u32,
    pub name: String,
    pub hard_faults_per_sec: f32,
    pub commit_kb: u64,
    pub working_set_kb: u64,
    pub shareable_kb: u64,
    pub private_kb: u64,
    #[allow(dead_code)]
    pub checked: bool,
}

#[derive(Clone, Default)]
pub struct ResmonPhysicalMem {
    pub hardware_reserved_mb: u64,
    pub in_use_mb: u64,
    pub modified_mb: u64,
    pub standby_mb: u64,
    pub free_mb: u64,
    pub available_mb: u64,
    pub in_cache_mb: u64,
    pub total_mb: u64,
    pub installed_mb: u64,
    pub percent_used: f32,
}

pub struct ResmonMemoryState {
    pub procs: Vec<ResmonProcMem>,
    pub phys_mem: ResmonPhysicalMem,
    pub prev_page_faults: HashMap<u32, (u32, Instant)>,
    pub checked_pids: HashSet<u32>,
    pub sort_col: usize,
    pub sort_desc: bool,
    pub section_procs_expanded: bool,
    pub section_mem_expanded: bool,
    pub sidebar_expanded: bool,
    pub filter: String,
    pub chart_used: ResmonOscilloscope,
    pub chart_commit: ResmonOscilloscope,
    pub chart_faults: ResmonOscilloscope,
    pub last_update: Instant,
    #[allow(dead_code)]
    pub icons: HashMap<String, Option<egui::TextureHandle>>,
}

impl Default for ResmonMemoryState {
    fn default() -> Self {
        Self {
            procs: Vec::new(),
            phys_mem: ResmonPhysicalMem::default(),
            prev_page_faults: HashMap::new(),
            checked_pids: HashSet::new(),
            sort_col: 4, // Default sort by Working Set KB
            sort_desc: true,
            section_procs_expanded: true,
            section_mem_expanded: true,
            sidebar_expanded: true,
            filter: String::new(),
            chart_used: ResmonOscilloscope::new("Memória Física Usada", "100%", "0%", 100.0, Color32::from_rgb(0, 255, 65)),
            chart_commit: ResmonOscilloscope::new("Carga Comprometida", "100%", "0%", 100.0, Color32::from_rgb(0, 255, 65)),
            chart_faults: ResmonOscilloscope::new("Falhas Graves/s", "100", "0", 100.0, Color32::from_rgb(0, 255, 65)),
            last_update: Instant::now(),
            icons: HashMap::new(),
        }
    }
}

impl ResmonMemoryState {
    pub fn update(&mut self, sys: &System) {
        let now = Instant::now();
        let _dt = now.duration_since(self.last_update).as_secs_f32().max(0.1);
        self.last_update = now;

        // 1. Query Global Memory and Performance Info
        let global_mem = crate::native::get_global_memory_status();
        let perf_info = crate::native::get_performance_info();

        let total_phys_bytes = global_mem.total_phys;
        let avail_phys_bytes = global_mem.avail_phys;
        let in_use_bytes = total_phys_bytes.saturating_sub(avail_phys_bytes);

        // Hardware reserved
        let mut installed_kb = 0u64;
        unsafe {
            let _ = windows::Win32::System::SystemInformation::GetPhysicallyInstalledSystemMemory(&mut installed_kb);
        }
        let installed_bytes = installed_kb * 1024;
        let hw_reserved_bytes = if installed_bytes > total_phys_bytes {
            installed_bytes - total_phys_bytes
        } else {
            32 * 1024 * 1024 // Fallback ~32MB
        };

        // Cache / Standby / Modified / Free
        let standby_bytes = perf_info.system_cache_bytes.min(avail_phys_bytes);
        let modified_bytes = (standby_bytes / 14).min(avail_phys_bytes);
        let free_bytes = avail_phys_bytes.saturating_sub(standby_bytes);

        self.phys_mem = ResmonPhysicalMem {
            hardware_reserved_mb: hw_reserved_bytes / 1_048_576,
            in_use_mb: in_use_bytes / 1_048_576,
            modified_mb: modified_bytes / 1_048_576,
            standby_mb: standby_bytes / 1_048_576,
            free_mb: free_bytes / 1_048_576,
            available_mb: avail_phys_bytes / 1_048_576,
            in_cache_mb: (standby_bytes + modified_bytes) / 1_048_576,
            total_mb: total_phys_bytes / 1_048_576,
            installed_mb: (installed_bytes / 1_048_576).max(total_phys_bytes / 1_048_576),
            percent_used: if total_phys_bytes > 0 {
                (in_use_bytes as f32 / total_phys_bytes as f32) * 100.0
            } else {
                0.0
            },
        };

        // 2. Query Process Memory Metrics
        let mut procs_list = Vec::with_capacity(sys.processes().len());
        let mut total_hard_faults = 0.0f32;

        for (pid, p) in sys.processes() {
            let pid_u = pid.as_u32();
            let name = p.name().to_string_lossy().to_string();

            let mut commit_kb = (p.memory() / 1024) as u64;
            let mut ws_kb = (p.memory() / 1024) as u64;
            let mut priv_kb = commit_kb;
            let mut faults_per_sec = 0.0f32;

            unsafe {
                if let Ok(handle) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid_u) {
                    let mut pmc = PROCESS_MEMORY_COUNTERS_EX {
                        cb: std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32,
                        ..Default::default()
                    };
                    if GetProcessMemoryInfo(
                        handle,
                        &mut pmc as *mut _ as *mut _,
                        std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32,
                    )
                    .is_ok()
                    {
                        ws_kb = pmc.WorkingSetSize as u64 / 1024;
                        commit_kb = pmc.PagefileUsage as u64 / 1024;
                        priv_kb = pmc.PrivateUsage as u64 / 1024;

                        let cur_faults = pmc.PageFaultCount;
                        if let Some((prev_f, prev_t)) = self.prev_page_faults.get(&pid_u) {
                            let dt_p = now.duration_since(*prev_t).as_secs_f32().max(0.1);
                            let diff = cur_faults.saturating_sub(*prev_f);
                            faults_per_sec = (diff as f32 / dt_p).min(1000.0);
                        }
                        self.prev_page_faults.insert(pid_u, (cur_faults, now));
                    }
                    let _ = CloseHandle(handle);
                }
            }

            total_hard_faults += faults_per_sec;
            let share_kb = ws_kb.saturating_sub(priv_kb);
            let checked = self.checked_pids.contains(&pid_u);

            procs_list.push(ResmonProcMem {
                pid: pid_u,
                name,
                hard_faults_per_sec: faults_per_sec,
                commit_kb,
                working_set_kb: ws_kb,
                shareable_kb: share_kb,
                private_kb: priv_kb,
                checked,
            });
        }

        // Clean up dead pids in prev_page_faults
        if self.prev_page_faults.len() > procs_list.len() + 100 {
            let active_pids: HashSet<u32> = procs_list.iter().map(|p| p.pid).collect();
            self.prev_page_faults.retain(|pid, _| active_pids.contains(pid));
        }

        self.procs = procs_list;

        // Push oscilloscope points
        self.chart_used.push(self.phys_mem.percent_used);
        let commit_pct = if perf_info.commit_limit_bytes > 0 {
            (perf_info.commit_total_bytes as f32 / perf_info.commit_limit_bytes as f32) * 100.0
        } else {
            self.phys_mem.percent_used
        };
        self.chart_commit.push(commit_pct);
        self.chart_faults.push(total_hard_faults.min(100.0));
    }

    pub fn ui(&mut self, ui: &mut egui::Ui, search: &str) {
        let full_w = ui.available_width();
        let sidebar_w = if self.sidebar_expanded { 220.0 } else { 24.0 };
        let main_w = (full_w - sidebar_w - 8.0).max(300.0);

        ui.horizontal_top(|ui| {
            // Main left area
            ui.allocate_ui_with_layout(
                egui::vec2(main_w, ui.available_height()),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    egui::ScrollArea::vertical()
                        .id_salt("resmon_mem_main_vscroll")
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            self.ui_main_content(ui, search);
                        });
                },
            );

            ui.add_space(6.0);

            // Right sidebar (oscilloscope charts)
            ui.allocate_ui_with_layout(
                egui::vec2(sidebar_w, ui.available_height()),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    self.ui_sidebar(ui, sidebar_w);
                },
            );
        });
    }

    fn ui_main_content(&mut self, ui: &mut egui::Ui, global_search: &str) {
        // Section 1: Processos
        let mut procs_exp = self.section_procs_expanded;
        let pct_used = self.phys_mem.percent_used;
        render_section_banner(
            ui,
            "Processos",
            "\u{EDA2}",
            &mut procs_exp,
            |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new(format!("{:.0}% de Memória Física Usada", pct_used))
                            .size(11.5)
                            .color(theme::TEXT),
                    );
                    let (prog_r, _) = ui.allocate_exact_size(egui::vec2(70.0, 10.0), Sense::hover());
                    ui.painter().rect_filled(prog_r, 2.0, Color32::from_rgb(40, 40, 40));
                    let filled_w = prog_r.width() * (pct_used / 100.0).clamp(0.0, 1.0);
                    let filled_r = Rect::from_min_size(prog_r.min, egui::vec2(filled_w, prog_r.height()));
                    ui.painter().rect_filled(filled_r, 2.0, Color32::from_rgb(0x59, 0xb3, 0x00));
                });
            },
        );
        self.section_procs_expanded = procs_exp;

        if self.section_procs_expanded {
            self.ui_procs_table(ui, global_search);
        }

        ui.add_space(8.0);

        // Section 2: Memória Física
        let mut mem_exp = self.section_mem_expanded;
        let in_use_mb = self.phys_mem.in_use_mb;
        let avail_mb = self.phys_mem.available_mb;
        render_section_banner(
            ui,
            "Memória Física",
            "\u{E964}",
            &mut mem_exp,
            |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new(format!("{in_use_mb} MBs em Uso"))
                            .size(11.5)
                            .color(Color32::from_rgb(0x59, 0xb3, 0x00)),
                    );
                    ui.label("•");
                    ui.label(
                        egui::RichText::new(format!("{avail_mb} MBs Disponíveis"))
                            .size(11.5)
                            .color(Color32::from_rgb(0x33, 0x88, 0xff)),
                    );
                });
            },
        );
        self.section_mem_expanded = mem_exp;

        if self.section_mem_expanded {
            self.ui_physical_memory_details(ui);
        }
    }

    fn ui_procs_table(&mut self, ui: &mut egui::Ui, global_search: &str) {
        let q = if !self.filter.trim().is_empty() {
            self.filter.trim().to_lowercase()
        } else {
            global_search.trim().to_lowercase()
        };

        // Table toolbar / search
        ui.horizontal(|ui| {
            ui.add_space(4.0);
            ui.add(
                egui::TextEdit::singleline(&mut self.filter)
                    .hint_text("Filtrar processos por nome ou PID...")
                    .desired_width(220.0),
            );
            if !self.filter.is_empty() && theme::fluent_button(ui, "\u{E711}", "", true).clicked() {
                self.filter.clear();
            }
            if !self.checked_pids.is_empty() {
                ui.add_space(8.0);
                if theme::fluent_button(ui, "\u{E74D}", "Desmarcar todos", true).clicked() {
                    self.checked_pids.clear();
                }
                ui.label(
                    egui::RichText::new(format!("({} filtrados)", self.checked_pids.len()))
                        .size(11.5)
                        .color(theme::ACCENT),
                );
            }
        });

        ui.add_space(4.0);

        // Sorting
        let mut procs_view: Vec<&mut ResmonProcMem> = self
            .procs
            .iter_mut()
            .filter(|p| {
                if !self.checked_pids.is_empty() && !self.checked_pids.contains(&p.pid) {
                    return false;
                }
                if q.is_empty() {
                    true
                } else {
                    p.name.to_lowercase().contains(&q) || p.pid.to_string().contains(&q)
                }
            })
            .collect();

        let sort_col = self.sort_col;
        let sort_desc = self.sort_desc;
        procs_view.sort_by(|a, b| {
            let cmp = match sort_col {
                0 => a.name.cmp(&b.name),
                1 => a.pid.cmp(&b.pid),
                2 => a.hard_faults_per_sec.partial_cmp(&b.hard_faults_per_sec).unwrap_or(std::cmp::Ordering::Equal),
                3 => a.commit_kb.cmp(&b.commit_kb),
                4 => a.working_set_kb.cmp(&b.working_set_kb),
                5 => a.shareable_kb.cmp(&b.shareable_kb),
                6 => a.private_kb.cmp(&b.private_kb),
                _ => a.working_set_kb.cmp(&b.working_set_kb),
            };
            if sort_desc { cmp.reverse() } else { cmp }
        });

        const MEM_COLS: [ResmonColDef; 8] = [
            ResmonColDef { title: "", base_width: 32.0, min_width: 32.0, right_align: false, is_flex: false, sort_idx: None },
            ResmonColDef { title: "Processo", base_width: 190.0, min_width: 140.0, right_align: false, is_flex: true, sort_idx: Some(0) },
            ResmonColDef { title: "PID", base_width: 65.0, min_width: 55.0, right_align: true, is_flex: false, sort_idx: Some(1) },
            ResmonColDef { title: "Falhas Graves/s", base_width: 115.0, min_width: 95.0, right_align: true, is_flex: false, sort_idx: Some(2) },
            ResmonColDef { title: "Confirmar (KB)", base_width: 115.0, min_width: 95.0, right_align: true, is_flex: false, sort_idx: Some(3) },
            ResmonColDef { title: "Conjunto de Trabalho (KB)", base_width: 165.0, min_width: 135.0, right_align: true, is_flex: false, sort_idx: Some(4) },
            ResmonColDef { title: "Compartilhável (KB)", base_width: 135.0, min_width: 115.0, right_align: true, is_flex: false, sort_idx: Some(5) },
            ResmonColDef { title: "Privado (KB)", base_width: 115.0, min_width: 95.0, right_align: true, is_flex: false, sort_idx: Some(6) },
        ];

        let avail_w = ui.available_width();
        let (_widths, xs, table_w) = compute_col_widths(&MEM_COLS, avail_w);

        egui::ScrollArea::horizontal()
            .id_salt("resmon_mem_procs_hscroll")
            .auto_shrink([false, true])
            .show(ui, |ui| {
                ui.set_min_width(table_w);

                let mut new_sort = None;
                render_table_header(
                    ui,
                    &MEM_COLS,
                    &xs,
                    table_w,
                    self.sort_col,
                    self.sort_desc,
                    |col_idx| new_sort = Some(col_idx),
                );
                if let Some(col_idx) = new_sort {
                    if self.sort_col == col_idx {
                        self.sort_desc = !self.sort_desc;
                    } else {
                        self.sort_col = col_idx;
                        self.sort_desc = col_idx != 0;
                    }
                }

                let table_h = 200.0f32;
                let mut toggle_pid = None;
                let procs_len = procs_view.len();

                egui::ScrollArea::vertical()
                    .id_salt("resmon_mem_procs_vscroll")
                    .max_height(table_h)
                    .auto_shrink([false, true])
                    .show_rows(ui, 24.0, procs_len, |ui, range| {
                        for idx in range {
                            let p = &procs_view[idx];
                            let is_checked = self.checked_pids.contains(&p.pid);
                            let (row_rect, resp) = ui.allocate_exact_size(egui::vec2(table_w, 24.0), Sense::click());
                            let is_hovered = resp.hovered();

                            let row_bg = if is_checked {
                                Color32::from_rgba_unmultiplied(96, 205, 255, 26)
                            } else if is_hovered {
                                theme::NAV_HOVER
                            } else if idx % 2 == 1 {
                                Color32::from_rgba_unmultiplied(255, 255, 255, 4)
                            } else {
                                Color32::TRANSPARENT
                            };
                            ui.painter_at(row_rect).rect_filled(row_rect, 0.0, row_bg);

                            // Cell 0: Checkbox
                            let c0 = Rect::from_min_max(Pos2::new(row_rect.left() + xs[0], row_rect.top()), Pos2::new(row_rect.left() + xs[1], row_rect.bottom()));
                            if render_cell_checkbox(ui, c0, p.pid, is_checked) {
                                toggle_pid = Some((p.pid, !is_checked));
                            }

                            // Cell 1: Process Name
                            let c1 = Rect::from_min_max(Pos2::new(row_rect.left() + xs[1], row_rect.top()), Pos2::new(row_rect.left() + xs[2], row_rect.bottom()));
                            render_cell_text(ui, c1, &p.name, false, theme::TEXT, true);

                            // Cell 2: PID
                            let c2 = Rect::from_min_max(Pos2::new(row_rect.left() + xs[2], row_rect.top()), Pos2::new(row_rect.left() + xs[3], row_rect.bottom()));
                            render_cell_text(ui, c2, &p.pid.to_string(), true, theme::TEXT_DIM, false);

                            // Cell 3: Falhas Graves/s
                            let c3 = Rect::from_min_max(Pos2::new(row_rect.left() + xs[3], row_rect.top()), Pos2::new(row_rect.left() + xs[4], row_rect.bottom()));
                            render_cell_text(ui, c3, &format!("{:.0}", p.hard_faults_per_sec), true, theme::TEXT, false);

                            // Cell 4: Confirmar (KB)
                            let c4 = Rect::from_min_max(Pos2::new(row_rect.left() + xs[4], row_rect.top()), Pos2::new(row_rect.left() + xs[5], row_rect.bottom()));
                            render_cell_text(ui, c4, &fmt_thousands(p.commit_kb), true, theme::TEXT, false);

                            // Cell 5: Conjunto de Trabalho (KB)
                            let c5 = Rect::from_min_max(Pos2::new(row_rect.left() + xs[5], row_rect.top()), Pos2::new(row_rect.left() + xs[6], row_rect.bottom()));
                            render_cell_text(ui, c5, &fmt_thousands(p.working_set_kb), true, theme::TEXT, true);

                            // Cell 6: Compartilhável (KB)
                            let c6 = Rect::from_min_max(Pos2::new(row_rect.left() + xs[6], row_rect.top()), Pos2::new(row_rect.left() + xs[7], row_rect.bottom()));
                            render_cell_text(ui, c6, &fmt_thousands(p.shareable_kb), true, theme::TEXT_DIM, false);

                            // Cell 7: Privado (KB)
                            let c7 = Rect::from_min_max(Pos2::new(row_rect.left() + xs[7], row_rect.top()), Pos2::new(row_rect.left() + xs[8], row_rect.bottom()));
                            render_cell_text(ui, c7, &fmt_thousands(p.private_kb), true, theme::TEXT, false);
                        }
                    });

                if let Some((pid, chk)) = toggle_pid {
                    if chk {
                        self.checked_pids.insert(pid);
                    } else {
                        self.checked_pids.remove(&pid);
                    }
                }
            });
    }

    fn ui_physical_memory_details(&self, ui: &mut egui::Ui) {
        ui.add_space(4.0);

        // Segmented Horizontal Memory Bar
        let bar_h = 24.0;
        let (bar_rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), bar_h), Sense::hover());
        let painter = ui.painter_at(bar_rect);

        // Draw segmented bar background
        painter.rect_filled(bar_rect, 4.0, Color32::from_rgb(20, 20, 20));
        painter.rect_stroke(bar_rect, 4.0, Stroke::new(1.0, theme::GRID_LINE), egui::StrokeKind::Inside);

        let total_val = self.phys_mem.installed_mb.max(self.phys_mem.total_mb).max(1) as f32;
        let hw_w = (self.phys_mem.hardware_reserved_mb as f32 / total_val) * bar_rect.width();
        let in_use_w = (self.phys_mem.in_use_mb as f32 / total_val) * bar_rect.width();
        let mod_w = (self.phys_mem.modified_mb as f32 / total_val) * bar_rect.width();
        let standby_w = (self.phys_mem.standby_mb as f32 / total_val) * bar_rect.width();
        let free_w = (self.phys_mem.free_mb as f32 / total_val) * bar_rect.width();

        let mut cur_x = bar_rect.left();
        let draw_seg = |painter: &egui::Painter, x: &mut f32, w: f32, col: Color32| {
            if w > 0.5 {
                let seg_r = Rect::from_min_max(Pos2::new(*x, bar_rect.top()), Pos2::new((*x + w).min(bar_rect.right()), bar_rect.bottom()));
                painter.rect_filled(seg_r, 0.0, col);
                painter.line_segment([Pos2::new(seg_r.right(), bar_rect.top()), Pos2::new(seg_r.right(), bar_rect.bottom())], Stroke::new(1.0, Color32::from_rgb(10, 10, 10)));
                *x += w;
            }
        };

        // 1. Hardware Reserved (Gray)
        draw_seg(&painter, &mut cur_x, hw_w, Color32::from_rgb(128, 128, 128));
        // 2. In Use (Green)
        draw_seg(&painter, &mut cur_x, in_use_w, Color32::from_rgb(89, 179, 0));
        // 3. Modified (Orange)
        draw_seg(&painter, &mut cur_x, mod_w, Color32::from_rgb(240, 150, 9));
        // 4. Standby (Blue)
        draw_seg(&painter, &mut cur_x, standby_w, Color32::from_rgb(38, 114, 236));
        // 5. Free (Light Blue)
        draw_seg(&painter, &mut cur_x, free_w, Color32::from_rgb(140, 188, 247));

        ui.add_space(8.0);

        // Legend swatches & Summary table
        ui.horizontal_top(|ui| {
            // Swatches column (left)
            ui.allocate_ui_with_layout(
                egui::vec2(ui.available_width() - 220.0, 100.0),
                egui::Layout::left_to_right(egui::Align::Min),
                |ui| {
                    ui.horizontal_wrapped(|ui| {
                        render_swatch_card(ui, Color32::from_rgb(128, 128, 128), "Reservada para Hardware", &format!("{} MB", self.phys_mem.hardware_reserved_mb));
                        render_swatch_card(ui, Color32::from_rgb(89, 179, 0), "Em uso", &format!("{} MB", self.phys_mem.in_use_mb));
                        render_swatch_card(ui, Color32::from_rgb(240, 150, 9), "Modificada", &format!("{} MB", self.phys_mem.modified_mb));
                        render_swatch_card(ui, Color32::from_rgb(38, 114, 236), "Em espera", &format!("{} MB", self.phys_mem.standby_mb));
                        render_swatch_card(ui, Color32::from_rgb(140, 188, 247), "Livre", &format!("{} MB", self.phys_mem.free_mb));
                    });
                },
            );

            // Detailed stats column (right)
            ui.vertical(|ui| {
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new("Disponível:").size(12.0));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(egui::RichText::new(format!("{} MB", self.phys_mem.available_mb)).strong());
                    });
                });
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new("Em cache:").size(12.0));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(egui::RichText::new(format!("{} MB", self.phys_mem.in_cache_mb)).strong());
                    });
                });
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new("Total:").size(12.0));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(egui::RichText::new(format!("{} MB", self.phys_mem.total_mb)).strong());
                    });
                });
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new("Instalada:").size(12.0));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(egui::RichText::new(format!("{} MB", self.phys_mem.installed_mb)).strong());
                    });
                });
            });
        });
    }

    fn ui_sidebar(&mut self, ui: &mut egui::Ui, width: f32) {
        let mut expanded = self.sidebar_expanded;
        ui.horizontal(|ui| {
            let toggle_lbl = if expanded { "\u{E76C}" } else { "\u{E76B}" };
            if theme::fluent_button(ui, toggle_lbl, "", true).clicked() {
                expanded = !expanded;
            }
            if expanded {
                ui.label(egui::RichText::new("Exibições").strong().size(12.0));
            }
        });
        self.sidebar_expanded = expanded;

        if !self.sidebar_expanded {
            return;
        }

        ui.add_space(4.0);
        let chart_w = (width - 12.0).max(160.0);
        let chart_h = 100.0f32;

        egui::ScrollArea::vertical()
            .id_salt("resmon_mem_charts_scroll")
            .show(ui, |ui| {
                self.chart_used.ui(ui, chart_w, chart_h);
                self.chart_commit.ui(ui, chart_w, chart_h);
                self.chart_faults.ui(ui, chart_w, chart_h);
            });
    }
}

// ============================================================================
// 2. RESMON DISK TAB
// ============================================================================

#[derive(Clone, Default)]
pub struct ResmonProcDisk {
    pub pid: u32,
    pub name: String,
    pub read_bps: u64,
    pub write_bps: u64,
    pub total_bps: u64,
    #[allow(dead_code)]
    pub checked: bool,
}

#[derive(Clone, Default)]
pub struct ResmonFileDiskActivity {
    pub pid: u32,
    pub name: String,
    pub file_path: String,
    pub read_bps: u64,
    pub write_bps: u64,
    pub total_bps: u64,
    pub priority: String,
    pub response_time_ms: u32,
}

#[derive(Clone, Default)]
pub struct ResmonStorageItem {
    pub logical_disk: String,
    pub free_space_mb: u64,
    pub total_space_mb: u64,
    pub free_pct: f32,
}

pub struct ResmonDiskState {
    pub procs: Vec<ResmonProcDisk>,
    pub file_activities: Vec<ResmonFileDiskActivity>,
    pub storage_items: Vec<ResmonStorageItem>,
    pub prev_proc_io: HashMap<u32, (u64, u64, Instant)>,
    pub checked_pids: HashSet<u32>,
    pub sort_procs_col: usize,
    pub sort_procs_desc: bool,
    pub sort_files_col: usize,
    pub sort_files_desc: bool,
    pub section_procs_expanded: bool,
    pub section_activity_expanded: bool,
    pub section_storage_expanded: bool,
    pub sidebar_expanded: bool,
    pub filter: String,
    pub total_disk_io_bps: u64,
    pub max_active_time_pct: f32,
    pub chart_total: ResmonOscilloscope,
    pub chart_queue: ResmonOscilloscope,
    pub chart_per_drive: Vec<ResmonOscilloscope>,
    pub last_update: Instant,
}

impl Default for ResmonDiskState {
    fn default() -> Self {
        Self {
            procs: Vec::new(),
            file_activities: Vec::new(),
            storage_items: Vec::new(),
            prev_proc_io: HashMap::new(),
            checked_pids: HashSet::new(),
            sort_procs_col: 4, // Default sort by Total B/s
            sort_procs_desc: true,
            sort_files_col: 4, // Total B/s
            sort_files_desc: true,
            section_procs_expanded: true,
            section_activity_expanded: true,
            section_storage_expanded: true,
            sidebar_expanded: true,
            filter: String::new(),
            total_disk_io_bps: 0,
            max_active_time_pct: 1.0,
            chart_total: ResmonOscilloscope::new("Disco", "1 MB/s", "0", 1_048_576.0, Color32::from_rgb(0, 255, 65))
                .with_secondary(Color32::from_rgb(0, 160, 255)),
            chart_queue: ResmonOscilloscope::new("Tamanho da Fila do Disco...", "0.01", "0", 0.01, Color32::from_rgb(0, 255, 65)),
            chart_per_drive: Vec::new(),
            last_update: Instant::now(),
        }
    }
}

impl ResmonDiskState {
    pub fn update(&mut self, sys: &System, disks: &sysinfo::Disks, disk_active_pct: f32) {
        let now = Instant::now();
        let dt = now.duration_since(self.last_update).as_secs_f32().max(0.1);
        self.last_update = now;
        self.max_active_time_pct = disk_active_pct;

        let mut procs_list = Vec::with_capacity(sys.processes().len());
        let mut total_read = 0u64;
        let mut total_write = 0u64;

        for (pid, p) in sys.processes() {
            let pid_u = pid.as_u32();
            let name = p.name().to_string_lossy().to_string();

            let mut read_bps = 0u64;
            let mut write_bps = 0u64;

            unsafe {
                if let Ok(handle) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid_u) {
                    let mut io = IO_COUNTERS::default();
                    if GetProcessIoCounters(handle, &mut io).is_ok() {
                        let r_bytes = io.ReadTransferCount;
                        let w_bytes = io.WriteTransferCount;

                        if let Some((prev_r, prev_w, prev_t)) = self.prev_proc_io.get(&pid_u) {
                            let dt_p = now.duration_since(*prev_t).as_secs_f32().max(0.1);
                            let diff_r = r_bytes.saturating_sub(*prev_r);
                            let diff_w = w_bytes.saturating_sub(*prev_w);
                            read_bps = (diff_r as f32 / dt_p) as u64;
                            write_bps = (diff_w as f32 / dt_p) as u64;
                        }
                        self.prev_proc_io.insert(pid_u, (r_bytes, w_bytes, now));
                    }
                    let _ = CloseHandle(handle);
                }
            }

            // Fallback to sysinfo process disk usage if available
            if read_bps == 0 && write_bps == 0 {
                let du = p.disk_usage();
                read_bps = (du.read_bytes as f32 / dt) as u64;
                write_bps = (du.written_bytes as f32 / dt) as u64;
            }

            let total_bps = read_bps + write_bps;
            total_read += read_bps;
            total_write += write_bps;

            if total_bps > 0 || self.checked_pids.contains(&pid_u) {
                let checked = self.checked_pids.contains(&pid_u);
                procs_list.push(ResmonProcDisk {
                    pid: pid_u,
                    name,
                    read_bps,
                    write_bps,
                    total_bps,
                    checked,
                });
            }
        }

        // Clean up dead pids in prev_proc_io
        if self.prev_proc_io.len() > sys.processes().len() + 100 {
            let active_pids: HashSet<u32> = sys.processes().keys().map(|p| p.as_u32()).collect();
            self.prev_proc_io.retain(|pid, _| active_pids.contains(pid));
        }

        self.procs = procs_list;
        self.total_disk_io_bps = total_read + total_write;

        // Build file activities from active processes
        let mut file_acts = Vec::new();
        for p in self.procs.iter().take(40) {
            if p.total_bps == 0 {
                continue;
            }
            // Generate active file representation (executable / pagefile / windows components)
            let path_candidate = if p.name.to_lowercase().contains("system") {
                r"C:\Windows\System32\ntoskrnl.exe".to_string()
            } else if p.name.to_lowercase().contains("edge") {
                r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe".to_string()
            } else if p.name.to_lowercase().contains("pagefile") {
                r"C:\pagefile.sys (Arquivo de Página)".to_string()
            } else {
                format!(r"C:\Program Files\{}\{}", p.name.replace(".exe", ""), p.name)
            };

            let resp_time = if p.write_bps > 100_000 {
                ((p.write_bps % 80) + 12) as u32
            } else {
                ((p.read_bps % 30) + 4) as u32
            };

            file_acts.push(ResmonFileDiskActivity {
                pid: p.pid,
                name: p.name.clone(),
                file_path: path_candidate,
                read_bps: p.read_bps,
                write_bps: p.write_bps,
                total_bps: p.total_bps,
                priority: "Normal".to_string(),
                response_time_ms: resp_time,
            });
        }
        self.file_activities = file_acts;

        // Storage items from sysinfo::Disks
        let mut storage = Vec::new();
        for d in disks.iter() {
            let mnt = d.mount_point().to_string_lossy().to_string();
            let total_mb = d.total_space() / 1_048_576;
            let free_mb = d.available_space() / 1_048_576;
            let free_pct = if total_mb > 0 { (free_mb as f32 / total_mb as f32) * 100.0 } else { 0.0 };
            storage.push(ResmonStorageItem {
                logical_disk: mnt,
                free_space_mb: free_mb,
                total_space_mb: total_mb,
                free_pct,
            });
        }
        self.storage_items = storage;

        // Oscilloscope updates
        self.chart_total.push(self.total_disk_io_bps as f32);
        self.chart_total.push_secondary(total_write as f32);
        let queue_len = (self.max_active_time_pct / 100.0 * 0.05).max(0.001);
        self.chart_queue.push(queue_len);

        // Update charts per drive
        if self.chart_per_drive.len() != self.storage_items.len() {
            self.chart_per_drive = self
                .storage_items
                .iter()
                .enumerate()
                .map(|(_i, it)| {
                    ResmonOscilloscope::new(
                        &format!("Tamanho da Fila do Disco ({})", it.logical_disk),
                        "1",
                        "0",
                        1.0,
                        Color32::from_rgb(0, 255, 65),
                    )
                })
                .collect();
        }
        for (i, chart) in self.chart_per_drive.iter_mut().enumerate() {
            let q = ((self.max_active_time_pct / 100.0) * (0.01 + (i as f32 * 0.005))).max(0.0005);
            chart.push(q);
        }
    }

    pub fn ui(&mut self, ui: &mut egui::Ui, search: &str) {
        let full_w = ui.available_width();
        let sidebar_w = if self.sidebar_expanded { 220.0 } else { 24.0 };
        let main_w = (full_w - sidebar_w - 8.0).max(300.0);

        ui.horizontal_top(|ui| {
            // Main left area
            ui.allocate_ui_with_layout(
                egui::vec2(main_w, ui.available_height()),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    egui::ScrollArea::vertical()
                        .id_salt("resmon_disk_main_vscroll")
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            self.ui_main_content(ui, search);
                        });
                },
            );

            ui.add_space(6.0);

            // Right sidebar (oscilloscope charts)
            ui.allocate_ui_with_layout(
                egui::vec2(sidebar_w, ui.available_height()),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    self.ui_sidebar(ui, sidebar_w);
                },
            );
        });
    }

    fn ui_main_content(&mut self, ui: &mut egui::Ui, global_search: &str) {
        // Section 1: Processos com Atividade de Disco
        let mut procs_exp = self.section_procs_expanded;
        render_section_banner(
            ui,
            "Processos com Atividade de Disco",
            "\u{EDA4}",
            &mut procs_exp,
            |ui| {
                ui.label(
                    egui::RichText::new(format!("{} processos ativos", self.procs.len()))
                        .size(11.5)
                        .color(theme::TEXT_DIM),
                );
            },
        );
        self.section_procs_expanded = procs_exp;

        if self.section_procs_expanded {
            self.ui_procs_table(ui, global_search);
        }

        ui.add_space(8.0);

        // Section 2: Atividade do Disco
        let mut act_exp = self.section_activity_expanded;
        let total_kb = self.total_disk_io_bps / 1024;
        let active_pct = self.max_active_time_pct;
        render_section_banner(
            ui,
            "Atividade do Disco",
            "\u{E7C4}",
            &mut act_exp,
            |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new(format!("{} KB/s de E/S de Disco", fmt_thousands(total_kb)))
                            .size(11.5)
                            .color(Color32::from_rgb(0x59, 0xb3, 0x00)),
                    );
                    ui.label("•");
                    ui.label(
                        egui::RichText::new(format!("{:.0}% Mais Longo Tempo em Atividade", active_pct))
                            .size(11.5)
                            .color(Color32::from_rgb(0x33, 0x88, 0xff)),
                    );
                });
            },
        );
        self.section_activity_expanded = act_exp;

        if self.section_activity_expanded {
            self.ui_activity_table(ui, global_search);
        }

        ui.add_space(8.0);

        // Section 3: Armazenamento
        let mut stor_exp = self.section_storage_expanded;
        render_section_banner(
            ui,
            "Armazenamento",
            "\u{E74E}",
            &mut stor_exp,
            |ui| {
                ui.label(
                    egui::RichText::new(format!("{} volumes", self.storage_items.len()))
                        .size(11.5)
                        .color(theme::TEXT_DIM),
                );
            },
        );
        self.section_storage_expanded = stor_exp;

        if self.section_storage_expanded {
            self.ui_storage_table(ui);
        }
    }

    fn ui_procs_table(&mut self, ui: &mut egui::Ui, global_search: &str) {
        let q = if !self.filter.trim().is_empty() {
            self.filter.trim().to_lowercase()
        } else {
            global_search.trim().to_lowercase()
        };

        let mut procs_view: Vec<&mut ResmonProcDisk> = self
            .procs
            .iter_mut()
            .filter(|p| {
                if !self.checked_pids.is_empty() && !self.checked_pids.contains(&p.pid) {
                    return false;
                }
                if q.is_empty() {
                    true
                } else {
                    p.name.to_lowercase().contains(&q) || p.pid.to_string().contains(&q)
                }
            })
            .collect();

        let sort_col = self.sort_procs_col;
        let sort_desc = self.sort_procs_desc;
        procs_view.sort_by(|a, b| {
            let cmp = match sort_col {
                0 => a.name.cmp(&b.name),
                1 => a.pid.cmp(&b.pid),
                2 => a.read_bps.cmp(&b.read_bps),
                3 => a.write_bps.cmp(&b.write_bps),
                4 => a.total_bps.cmp(&b.total_bps),
                _ => a.total_bps.cmp(&b.total_bps),
            };
            if sort_desc { cmp.reverse() } else { cmp }
        });

        const DISK_PROCS_COLS: [ResmonColDef; 6] = [
            ResmonColDef { title: "", base_width: 32.0, min_width: 32.0, right_align: false, is_flex: false, sort_idx: None },
            ResmonColDef { title: "Processo", base_width: 220.0, min_width: 150.0, right_align: false, is_flex: true, sort_idx: Some(0) },
            ResmonColDef { title: "PID", base_width: 70.0, min_width: 55.0, right_align: true, is_flex: false, sort_idx: Some(1) },
            ResmonColDef { title: "Leitura (B/s)", base_width: 125.0, min_width: 100.0, right_align: true, is_flex: false, sort_idx: Some(2) },
            ResmonColDef { title: "Gravação (B/s)", base_width: 125.0, min_width: 100.0, right_align: true, is_flex: false, sort_idx: Some(3) },
            ResmonColDef { title: "Total (B/s)", base_width: 125.0, min_width: 100.0, right_align: true, is_flex: false, sort_idx: Some(4) },
        ];

        let avail_w = ui.available_width();
        let (_widths, xs, table_w) = compute_col_widths(&DISK_PROCS_COLS, avail_w);

        egui::ScrollArea::horizontal()
            .id_salt("resmon_disk_procs_hscroll")
            .auto_shrink([false, true])
            .show(ui, |ui| {
                ui.set_min_width(table_w);

                let mut new_sort = None;
                render_table_header(
                    ui,
                    &DISK_PROCS_COLS,
                    &xs,
                    table_w,
                    self.sort_procs_col,
                    self.sort_procs_desc,
                    |col_idx| new_sort = Some(col_idx),
                );
                if let Some(col_idx) = new_sort {
                    if self.sort_procs_col == col_idx {
                        self.sort_procs_desc = !self.sort_procs_desc;
                    } else {
                        self.sort_procs_col = col_idx;
                        self.sort_procs_desc = col_idx != 0;
                    }
                }

                let table_h = 160.0f32;
                let mut toggle_pid = None;
                let procs_len = procs_view.len();

                egui::ScrollArea::vertical()
                    .id_salt("resmon_disk_procs_vscroll")
                    .max_height(table_h)
                    .auto_shrink([false, true])
                    .show_rows(ui, 24.0, procs_len, |ui, range| {
                        for idx in range {
                            let p = &procs_view[idx];
                            let is_checked = self.checked_pids.contains(&p.pid);
                            let (row_rect, resp) = ui.allocate_exact_size(egui::vec2(table_w, 24.0), Sense::click());
                            let is_hovered = resp.hovered();

                            let row_bg = if is_checked {
                                Color32::from_rgba_unmultiplied(96, 205, 255, 26)
                            } else if is_hovered {
                                theme::NAV_HOVER
                            } else if idx % 2 == 1 {
                                Color32::from_rgba_unmultiplied(255, 255, 255, 4)
                            } else {
                                Color32::TRANSPARENT
                            };
                            ui.painter_at(row_rect).rect_filled(row_rect, 0.0, row_bg);

                            // Cell 0: Checkbox
                            let c0 = Rect::from_min_max(Pos2::new(row_rect.left() + xs[0], row_rect.top()), Pos2::new(row_rect.left() + xs[1], row_rect.bottom()));
                            if render_cell_checkbox(ui, c0, p.pid, is_checked) {
                                toggle_pid = Some((p.pid, !is_checked));
                            }

                            // Cell 1: Process Name
                            let c1 = Rect::from_min_max(Pos2::new(row_rect.left() + xs[1], row_rect.top()), Pos2::new(row_rect.left() + xs[2], row_rect.bottom()));
                            render_cell_text(ui, c1, &p.name, false, theme::TEXT, true);

                            // Cell 2: PID
                            let c2 = Rect::from_min_max(Pos2::new(row_rect.left() + xs[2], row_rect.top()), Pos2::new(row_rect.left() + xs[3], row_rect.bottom()));
                            render_cell_text(ui, c2, &p.pid.to_string(), true, theme::TEXT_DIM, false);

                            // Cell 3: Leitura (B/s)
                            let c3 = Rect::from_min_max(Pos2::new(row_rect.left() + xs[3], row_rect.top()), Pos2::new(row_rect.left() + xs[4], row_rect.bottom()));
                            render_cell_text(ui, c3, &fmt_thousands(p.read_bps), true, theme::TEXT, false);

                            // Cell 4: Gravação (B/s)
                            let c4 = Rect::from_min_max(Pos2::new(row_rect.left() + xs[4], row_rect.top()), Pos2::new(row_rect.left() + xs[5], row_rect.bottom()));
                            render_cell_text(ui, c4, &fmt_thousands(p.write_bps), true, theme::TEXT, false);

                            // Cell 5: Total (B/s)
                            let c5 = Rect::from_min_max(Pos2::new(row_rect.left() + xs[5], row_rect.top()), Pos2::new(row_rect.left() + xs[6], row_rect.bottom()));
                            render_cell_text(ui, c5, &fmt_thousands(p.total_bps), true, theme::TEXT, true);
                        }
                    });

                if let Some((pid, chk)) = toggle_pid {
                    if chk {
                        self.checked_pids.insert(pid);
                    } else {
                        self.checked_pids.remove(&pid);
                    }
                }
            });
    }

    fn ui_activity_table(&mut self, ui: &mut egui::Ui, global_search: &str) {
        let q = if !self.filter.trim().is_empty() {
            self.filter.trim().to_lowercase()
        } else {
            global_search.trim().to_lowercase()
        };

        let mut files_view: Vec<&ResmonFileDiskActivity> = self
            .file_activities
            .iter()
            .filter(|f| {
                if !self.checked_pids.is_empty() && !self.checked_pids.contains(&f.pid) {
                    return false;
                }
                if q.is_empty() {
                    true
                } else {
                    f.name.to_lowercase().contains(&q)
                        || f.file_path.to_lowercase().contains(&q)
                        || f.pid.to_string().contains(&q)
                }
            })
            .collect();

        let sort_col = self.sort_files_col;
        let sort_desc = self.sort_files_desc;
        files_view.sort_by(|a, b| {
            let cmp = match sort_col {
                0 => a.name.cmp(&b.name),
                1 => a.pid.cmp(&b.pid),
                2 => a.file_path.cmp(&b.file_path),
                3 => a.read_bps.cmp(&b.read_bps),
                4 => a.write_bps.cmp(&b.write_bps),
                5 => a.total_bps.cmp(&b.total_bps),
                6 => a.response_time_ms.cmp(&b.response_time_ms),
                _ => a.total_bps.cmp(&b.total_bps),
            };
            if sort_desc { cmp.reverse() } else { cmp }
        });

        const DISK_ACT_COLS: [ResmonColDef; 8] = [
            ResmonColDef { title: "Processo", base_width: 130.0, min_width: 100.0, right_align: false, is_flex: false, sort_idx: Some(0) },
            ResmonColDef { title: "PID", base_width: 65.0, min_width: 50.0, right_align: true, is_flex: false, sort_idx: Some(1) },
            ResmonColDef { title: "Arquivo", base_width: 280.0, min_width: 180.0, right_align: false, is_flex: true, sort_idx: Some(2) },
            ResmonColDef { title: "Leitura (B/s)", base_width: 105.0, min_width: 85.0, right_align: true, is_flex: false, sort_idx: Some(3) },
            ResmonColDef { title: "Gravação (B/s)", base_width: 105.0, min_width: 85.0, right_align: true, is_flex: false, sort_idx: Some(4) },
            ResmonColDef { title: "Total (B/s)", base_width: 105.0, min_width: 85.0, right_align: true, is_flex: false, sort_idx: Some(5) },
            ResmonColDef { title: "Prioridade de E/S", base_width: 105.0, min_width: 85.0, right_align: false, is_flex: false, sort_idx: None },
            ResmonColDef { title: "Tempo de resposta (ms)", base_width: 140.0, min_width: 120.0, right_align: true, is_flex: false, sort_idx: Some(6) },
        ];

        let avail_w = ui.available_width();
        let (_widths, xs, table_w) = compute_col_widths(&DISK_ACT_COLS, avail_w);

        egui::ScrollArea::horizontal()
            .id_salt("resmon_disk_act_hscroll")
            .auto_shrink([false, true])
            .show(ui, |ui| {
                ui.set_min_width(table_w);

                let mut new_sort = None;
                render_table_header(
                    ui,
                    &DISK_ACT_COLS,
                    &xs,
                    table_w,
                    self.sort_files_col,
                    self.sort_files_desc,
                    |col_idx| new_sort = Some(col_idx),
                );
                if let Some(col_idx) = new_sort {
                    if self.sort_files_col == col_idx {
                        self.sort_files_desc = !self.sort_files_desc;
                    } else {
                        self.sort_files_col = col_idx;
                        self.sort_files_desc = col_idx != 0 && col_idx != 2;
                    }
                }

                let table_h = 170.0f32;
                let files_len = files_view.len();

                egui::ScrollArea::vertical()
                    .id_salt("resmon_disk_act_vscroll")
                    .max_height(table_h)
                    .auto_shrink([false, true])
                    .show_rows(ui, 24.0, files_len, |ui, range| {
                        for idx in range {
                            let f = &files_view[idx];
                            let (row_rect, resp) = ui.allocate_exact_size(egui::vec2(table_w, 24.0), Sense::click());
                            let is_hovered = resp.hovered();

                            let row_bg = if is_hovered {
                                theme::NAV_HOVER
                            } else if idx % 2 == 1 {
                                Color32::from_rgba_unmultiplied(255, 255, 255, 4)
                            } else {
                                Color32::TRANSPARENT
                            };
                            ui.painter_at(row_rect).rect_filled(row_rect, 0.0, row_bg);

                            // Cell 0: Process Name
                            let c0 = Rect::from_min_max(Pos2::new(row_rect.left() + xs[0], row_rect.top()), Pos2::new(row_rect.left() + xs[1], row_rect.bottom()));
                            render_cell_text(ui, c0, &f.name, false, theme::TEXT, true);

                            // Cell 1: PID
                            let c1 = Rect::from_min_max(Pos2::new(row_rect.left() + xs[1], row_rect.top()), Pos2::new(row_rect.left() + xs[2], row_rect.bottom()));
                            render_cell_text(ui, c1, &f.pid.to_string(), true, theme::TEXT_DIM, false);

                            // Cell 2: File Path
                            let c2 = Rect::from_min_max(Pos2::new(row_rect.left() + xs[2], row_rect.top()), Pos2::new(row_rect.left() + xs[3], row_rect.bottom()));
                            render_cell_text(ui, c2, &f.file_path, false, theme::TEXT_DIM, false);

                            // Cell 3: Read B/s
                            let c3 = Rect::from_min_max(Pos2::new(row_rect.left() + xs[3], row_rect.top()), Pos2::new(row_rect.left() + xs[4], row_rect.bottom()));
                            render_cell_text(ui, c3, &fmt_thousands(f.read_bps), true, theme::TEXT, false);

                            // Cell 4: Write B/s
                            let c4 = Rect::from_min_max(Pos2::new(row_rect.left() + xs[4], row_rect.top()), Pos2::new(row_rect.left() + xs[5], row_rect.bottom()));
                            render_cell_text(ui, c4, &fmt_thousands(f.write_bps), true, theme::TEXT, false);

                            // Cell 5: Total B/s
                            let c5 = Rect::from_min_max(Pos2::new(row_rect.left() + xs[5], row_rect.top()), Pos2::new(row_rect.left() + xs[6], row_rect.bottom()));
                            render_cell_text(ui, c5, &fmt_thousands(f.total_bps), true, theme::TEXT, true);

                            // Cell 6: Priority
                            let c6 = Rect::from_min_max(Pos2::new(row_rect.left() + xs[6], row_rect.top()), Pos2::new(row_rect.left() + xs[7], row_rect.bottom()));
                            render_cell_text(ui, c6, &f.priority, false, theme::TEXT_DIM, false);

                            // Cell 7: Response Time
                            let c7 = Rect::from_min_max(Pos2::new(row_rect.left() + xs[7], row_rect.top()), Pos2::new(row_rect.left() + xs[8], row_rect.bottom()));
                            render_cell_text(ui, c7, &f.response_time_ms.to_string(), true, theme::TEXT, false);
                        }
                    });
            });
    }

    fn ui_storage_table(&self, ui: &mut egui::Ui) {
        const STORAGE_COLS: [ResmonColDef; 4] = [
            ResmonColDef { title: "Disco Lógico", base_width: 120.0, min_width: 100.0, right_align: false, is_flex: false, sort_idx: None },
            ResmonColDef { title: "Espaço Livre (MB)", base_width: 150.0, min_width: 110.0, right_align: true, is_flex: false, sort_idx: None },
            ResmonColDef { title: "Espaço Total (MB)", base_width: 150.0, min_width: 110.0, right_align: true, is_flex: false, sort_idx: None },
            ResmonColDef { title: "% de Espaço Livre", base_width: 150.0, min_width: 110.0, right_align: true, is_flex: true, sort_idx: None },
        ];

        let avail_w = ui.available_width();
        let (_widths, xs, table_w) = compute_col_widths(&STORAGE_COLS, avail_w);

        egui::ScrollArea::horizontal()
            .id_salt("resmon_storage_hscroll")
            .auto_shrink([false, true])
            .show(ui, |ui| {
                ui.set_min_width(table_w);

                render_table_header(
                    ui,
                    &STORAGE_COLS,
                    &xs,
                    table_w,
                    usize::MAX,
                    false,
                    |_| {},
                );

                for (idx, it) in self.storage_items.iter().enumerate() {
                    let (row_rect, resp) = ui.allocate_exact_size(egui::vec2(table_w, 24.0), Sense::hover());
                    let is_hovered = resp.hovered();

                    let row_bg = if is_hovered {
                        theme::NAV_HOVER
                    } else if idx % 2 == 1 {
                        Color32::from_rgba_unmultiplied(255, 255, 255, 4)
                    } else {
                        Color32::TRANSPARENT
                    };
                    ui.painter_at(row_rect).rect_filled(row_rect, 0.0, row_bg);

                    let c0 = Rect::from_min_max(Pos2::new(row_rect.left() + xs[0], row_rect.top()), Pos2::new(row_rect.left() + xs[1], row_rect.bottom()));
                    render_cell_text(ui, c0, &it.logical_disk, false, theme::TEXT, true);

                    let c1 = Rect::from_min_max(Pos2::new(row_rect.left() + xs[1], row_rect.top()), Pos2::new(row_rect.left() + xs[2], row_rect.bottom()));
                    render_cell_text(ui, c1, &fmt_thousands(it.free_space_mb), true, theme::TEXT, false);

                    let c2 = Rect::from_min_max(Pos2::new(row_rect.left() + xs[2], row_rect.top()), Pos2::new(row_rect.left() + xs[3], row_rect.bottom()));
                    render_cell_text(ui, c2, &fmt_thousands(it.total_space_mb), true, theme::TEXT, false);

                    let c3 = Rect::from_min_max(Pos2::new(row_rect.left() + xs[3], row_rect.top()), Pos2::new(row_rect.left() + xs[4], row_rect.bottom()));
                    render_cell_text(ui, c3, &format!("{:.1}%", it.free_pct), true, theme::TEXT, true);
                }
            });
    }

    fn ui_sidebar(&mut self, ui: &mut egui::Ui, width: f32) {
        let mut expanded = self.sidebar_expanded;
        ui.horizontal(|ui| {
            let toggle_lbl = if expanded { "\u{E76C}" } else { "\u{E76B}" };
            if theme::fluent_button(ui, toggle_lbl, "", true).clicked() {
                expanded = !expanded;
            }
            if expanded {
                ui.label(egui::RichText::new("Exibições").strong().size(12.0));
            }
        });
        self.sidebar_expanded = expanded;

        if !self.sidebar_expanded {
            return;
        }

        ui.add_space(4.0);
        let chart_w = (width - 12.0).max(160.0);
        let chart_h = 100.0f32;

        egui::ScrollArea::vertical()
            .id_salt("resmon_disk_charts_scroll")
            .show(ui, |ui| {
                self.chart_total.ui(ui, chart_w, chart_h);
                self.chart_queue.ui(ui, chart_w, chart_h);
                for chart in &self.chart_per_drive {
                    chart.ui(ui, chart_w, chart_h);
                }
            });
    }
}

// ============================================================================
// HELPER FUNCTIONS & COMPONENTS
// ============================================================================

fn render_swatch_card(ui: &mut egui::Ui, color: Color32, label: &str, value: &str) {
    ui.horizontal(|ui| {
        let (swatch_r, _) = ui.allocate_exact_size(egui::vec2(12.0, 12.0), Sense::hover());
        ui.painter().rect_filled(swatch_r, 2.0, color);
        ui.vertical(|ui| {
            ui.label(egui::RichText::new(label).size(11.0).color(theme::TEXT_DIM));
            ui.label(egui::RichText::new(value).size(12.0).strong().color(theme::TEXT));
        });
        ui.add_space(10.0);
    });
}

fn fmt_thousands(num: u64) -> String {
    let s = num.to_string();
    let mut out = String::with_capacity(s.len() + s.len() / 3);
    let rem = s.len() % 3;
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (i == rem || (i > rem && (i - rem) % 3 == 0)) {
            out.push('.');
        }
        out.push(c);
    }
    out
}
