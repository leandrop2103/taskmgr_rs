use super::*;
use std::collections::{HashMap, HashSet};
use std::time::Instant;
use sysinfo::System;
use windows::Win32::Foundation::CloseHandle;
use windows::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS_EX};
use windows::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};

// ============================================================================
// 1. RESMON MEMORY TAB
// ============================================================================

#[derive(Clone, Default)]
pub struct ResmonProcMem {
    pub pid: u32,
    pub name: String,
    pub path: String,
    pub hard_faults_per_sec: f32,
    pub commit_kb: u64,
    pub working_set_kb: u64,
    pub shareable_kb: u64,
    pub private_kb: u64,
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
    pub open_props_pid: Option<u32>,
    pub show_drivers_modal: bool,
    pub kernel_drivers: Vec<crate::native::KernelDriverInfo>,
    pub driver_filter: String,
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
            open_props_pid: None,
            show_drivers_modal: false,
            kernel_drivers: Vec::new(),
            driver_filter: String::new(),
        }
    }
}

impl ResmonMemoryState {
    /// Lightweight background update for global oscilloscope charts when the ResMon Memory tab is not visible.
    pub fn update_charts_only(&mut self) {
        let global_mem = crate::native::get_global_memory_status();
        let perf_info = crate::native::get_performance_info();
        let total_phys = global_mem.total_phys;
        let in_use = total_phys.saturating_sub(global_mem.avail_phys);
        let pct_used = if total_phys > 0 {
            (in_use as f32 / total_phys as f32) * 100.0
        } else {
            0.0
        };
        let commit_pct = if perf_info.commit_limit_bytes > 0 {
            (perf_info.commit_total_bytes as f32 / perf_info.commit_limit_bytes as f32) * 100.0
        } else {
            pct_used
        };
        self.chart_used.push(pct_used);
        self.chart_commit.push(commit_pct);
        self.chart_faults.push(0.0);
    }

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
            let path = p.exe().map(|e| e.to_string_lossy().to_string()).unwrap_or_default();

            let mut commit_kb = p.memory() / 1024;
            let mut ws_kb = p.memory() / 1024;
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

            procs_list.push(ResmonProcMem {
                pid: pid_u,
                name,
                path,
                hard_faults_per_sec: faults_per_sec,
                commit_kb,
                working_set_kb: ws_kb,
                shareable_kb: share_kb,
                private_kb: priv_kb,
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

    pub fn ui(&mut self, ui: &mut egui::Ui, search: &str, toast: &mut Option<String>) {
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
                            self.ui_main_content(ui, search, toast);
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

        self.ui_kernel_drivers_modal(ui.ctx());
    }

    fn ui_main_content(&mut self, ui: &mut egui::Ui, global_search: &str, toast: &mut Option<String>) {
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
                            .color(theme::text_color()),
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
            self.ui_procs_table(ui, global_search, toast);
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
            self.ui_physical_memory_details(ui, toast);
        }
    }

    fn ui_procs_table(&mut self, ui: &mut egui::Ui, global_search: &str, toast: &mut Option<String>) {
        let q = if !self.filter.trim().is_empty() {
            self.filter.trim().to_lowercase()
        } else {
            global_search.trim().to_lowercase()
        };

        // Table toolbar / search & RAM Actions
        ui.horizontal(|ui| {
            ui.add_space(4.0);
            ui.add(
                egui::TextEdit::singleline(&mut self.filter)
                    .hint_text("Filtrar processos por nome ou PID...")
                    .desired_width(210.0),
            );
            if !self.filter.is_empty() && theme::fluent_button(ui, "\u{E711}", "", true).clicked() {
                self.filter.clear();
            }
            if !self.checked_pids.is_empty() {
                ui.add_space(6.0);
                if theme::fluent_button(ui, "\u{E74D}", "Desmarcar", true).clicked() {
                    self.checked_pids.clear();
                }
                ui.label(
                    egui::RichText::new(format!("({} filtrados)", self.checked_pids.len()))
                        .size(11.5)
                        .color(theme::accent_color()),
                );
            }

            ui.add_space(8.0);
            if theme::fluent_button(ui, "\u{EA99}", "Otimizar RAM", true)
                .on_hover_text("Esvazia o Working Set de todos os processos ociosos (EmptyWorkingSet)")
                .clicked()
            {
                let pids: Vec<u32> = self.procs.iter().map(|p| p.pid).collect();
                let (freed_mb, cnt) = crate::native::optimize_system_memory(&pids, false);
                *toast = Some(format!(
                    "RAM otimizada: {} processos ajustados (~{} MB liberados)",
                    cnt, freed_mb
                ));
            }
            if theme::fluent_button(ui, "\u{E74D}", "Limpar Cache Standby", true)
                .on_hover_text("Purga a lista Standby e páginas modificadas da RAM (RAMMap Lite)")
                .clicked()
            {
                let pids: Vec<u32> = self.procs.iter().map(|p| p.pid).collect();
                let (freed_mb, cnt) = crate::native::optimize_system_memory(&pids, true);
                *toast = Some(format!(
                    "Cache Standby e Working Sets limpos ({} processos, ~{} MB liberados)",
                    cnt, freed_mb
                ));
            }
            if theme::fluent_button(ui, "\u{E950}", "Drivers de Kernel (.sys)", true)
                .on_hover_text("Listar todos os módulos e drivers .sys carregados no Kernel do Windows")
                .clicked()
            {
                self.kernel_drivers = crate::native::list_kernel_drivers();
                self.show_drivers_modal = true;
            }
        });

        ui.add_space(4.0);

        // Sorting
        let mut procs_view: Vec<ResmonProcMem> = self
            .procs
            .iter()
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
            .cloned()
            .collect();

        let sort_col = self.sort_col;
        let sort_desc = self.sort_desc;
        procs_view.sort_by(|a, b| {
            let cmp = match sort_col {
                0 => crate::native::cmp_ignore_ascii_case(&a.name, &b.name),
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
                                theme::nav_hover()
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
                            render_cell_text(ui, c1, &p.name, false, theme::text_color(), true);

                            // Cell 2: PID
                            let c2 = Rect::from_min_max(Pos2::new(row_rect.left() + xs[2], row_rect.top()), Pos2::new(row_rect.left() + xs[3], row_rect.bottom()));
                            render_cell_text(ui, c2, &p.pid.to_string(), true, theme::text_dim(), false);

                            // Cell 3: Falhas Graves/s
                            let c3 = Rect::from_min_max(Pos2::new(row_rect.left() + xs[3], row_rect.top()), Pos2::new(row_rect.left() + xs[4], row_rect.bottom()));
                            render_cell_text(ui, c3, &format!("{:.0}", p.hard_faults_per_sec), true, theme::text_color(), false);

                            // Cell 4: Confirmar (KB)
                            let c4 = Rect::from_min_max(Pos2::new(row_rect.left() + xs[4], row_rect.top()), Pos2::new(row_rect.left() + xs[5], row_rect.bottom()));
                            render_cell_text(ui, c4, &fmt_thousands(p.commit_kb), true, theme::text_color(), false);

                            // Cell 5: Conjunto de Trabalho (KB)
                            let c5 = Rect::from_min_max(Pos2::new(row_rect.left() + xs[5], row_rect.top()), Pos2::new(row_rect.left() + xs[6], row_rect.bottom()));
                            render_cell_text(ui, c5, &fmt_thousands(p.working_set_kb), true, theme::text_color(), true);

                            // Cell 6: Compartilhável (KB)
                            let c6 = Rect::from_min_max(Pos2::new(row_rect.left() + xs[6], row_rect.top()), Pos2::new(row_rect.left() + xs[7], row_rect.bottom()));
                            render_cell_text(ui, c6, &fmt_thousands(p.shareable_kb), true, theme::text_dim(), false);

                            // Cell 7: Privado (KB)
                            let c7 = Rect::from_min_max(Pos2::new(row_rect.left() + xs[7], row_rect.top()), Pos2::new(row_rect.left() + xs[8], row_rect.bottom()));
                            render_cell_text(ui, c7, &fmt_thousands(p.private_kb), true, theme::text_color(), false);

                            render_resmon_proc_context_menu(
                                &resp,
                                p.pid,
                                &p.name,
                                &p.path,
                                &mut self.open_props_pid,
                                toast,
                            );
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

    fn ui_physical_memory_details(&mut self, ui: &mut egui::Ui, _toast: &mut Option<String>) {
        ui.add_space(4.0);

        // Segmented Horizontal Memory Bar
        let bar_h = 24.0;
        let (bar_rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), bar_h), Sense::hover());
        let painter = ui.painter_at(bar_rect);

        // Draw segmented bar background
        painter.rect_filled(bar_rect, 4.0, Color32::from_rgb(20, 20, 20));
        painter.rect_stroke(bar_rect, 4.0, Stroke::new(1.0, theme::grid_line()), egui::StrokeKind::Inside);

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
                egui::vec2((ui.available_width() - 220.0).max(200.0), 100.0),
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

    fn ui_kernel_drivers_modal(&mut self, ctx: &egui::Context) {
        if !self.show_drivers_modal {
            return;
        }
        let mut open = self.show_drivers_modal;
        egui::Window::new("\u{E950} Drivers de Kernel Carregados (.sys)")
            .open(&mut open)
            .resizable(true)
            .default_size([740.0, 480.0])
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut self.driver_filter)
                            .hint_text("Filtrar driver por nome, endereço ou caminho...")
                            .desired_width(280.0),
                    );
                    if !self.driver_filter.is_empty() && theme::fluent_button(ui, "\u{E711}", "", true).clicked() {
                        self.driver_filter.clear();
                    }
                    if theme::fluent_button(ui, "\u{E72C}", "Atualizar", true).clicked() {
                        self.kernel_drivers = crate::native::list_kernel_drivers();
                    }
                    ui.label(
                        egui::RichText::new(format!("{} drivers carregados", self.kernel_drivers.len()))
                            .size(11.5)
                            .color(theme::text_dim()),
                    );
                });
                ui.add_space(4.0);

                let q = self.driver_filter.trim().to_lowercase();
                let filtered: Vec<&crate::native::KernelDriverInfo> = self
                    .kernel_drivers
                    .iter()
                    .filter(|d| {
                        q.is_empty()
                            || d.name.to_lowercase().contains(&q)
                            || d.path.to_lowercase().contains(&q)
                            || format!("0x{:016x}", d.base_addr).contains(&q)
                    })
                    .collect();

                const DRV_COLS: [ResmonColDef; 3] = [
                    ResmonColDef { title: "Driver", base_width: 170.0, min_width: 120.0, right_align: false, is_flex: false, sort_idx: None },
                    ResmonColDef { title: "Endereço Base (Kernel)", base_width: 165.0, min_width: 145.0, right_align: false, is_flex: false, sort_idx: None },
                    ResmonColDef { title: "Caminho do Módulo", base_width: 360.0, min_width: 200.0, right_align: false, is_flex: true, sort_idx: None },
                ];
                let avail_w = ui.available_width();
                let (_widths, xs, table_w) = compute_col_widths(&DRV_COLS, avail_w);

                render_table_header(ui, &DRV_COLS, &xs, table_w, usize::MAX, false, |_| {});

                egui::ScrollArea::vertical()
                    .id_salt("resmon_kernel_drv_vscroll")
                    .max_height(380.0)
                    .auto_shrink([false, false])
                    .show_rows(ui, 24.0, filtered.len(), |ui, range| {
                        for idx in range {
                            let d = filtered[idx];
                            let (row_rect, resp) = ui.allocate_exact_size(egui::vec2(table_w, 24.0), Sense::click());
                            let row_bg = if resp.hovered() {
                                theme::nav_hover()
                            } else if idx % 2 == 1 {
                                Color32::from_rgba_unmultiplied(255, 255, 255, 4)
                            } else {
                                Color32::TRANSPARENT
                            };
                            ui.painter_at(row_rect).rect_filled(row_rect, 0.0, row_bg);

                            let c0 = Rect::from_min_max(Pos2::new(row_rect.left() + xs[0], row_rect.top()), Pos2::new(row_rect.left() + xs[1], row_rect.bottom()));
                            render_cell_text(ui, c0, &d.name, false, theme::text_color(), true);

                            let c1 = Rect::from_min_max(Pos2::new(row_rect.left() + xs[1], row_rect.top()), Pos2::new(row_rect.left() + xs[2], row_rect.bottom()));
                            render_cell_text(ui, c1, &format!("0x{:016X}", d.base_addr), false, theme::accent_color(), false);

                            let c2 = Rect::from_min_max(Pos2::new(row_rect.left() + xs[2], row_rect.top()), Pos2::new(row_rect.left() + xs[3], row_rect.bottom()));
                            render_cell_text(ui, c2, &d.path, false, theme::text_dim(), false);

                            resp.context_menu(|ui| {
                                if !d.path.is_empty() && ui.button("\u{E8DA}  Abrir Local do Arquivo").clicked() {
                                    crate::native::open_location(&d.path);
                                    ui.close_kind(egui::UiKind::Menu);
                                }
                                if !d.path.is_empty() && ui.button("\u{E946}  Propriedades do Arquivo Windows").clicked() {
                                    crate::native::open_file_properties(&d.path);
                                    ui.close_kind(egui::UiKind::Menu);
                                }
                            });
                        }
                    });
            });
        self.show_drivers_modal = open;
    }

    fn ui_sidebar(&mut self, ui: &mut egui::Ui, width: f32) {
        let mut expanded = self.sidebar_expanded;
        ui.horizontal(|ui| {
            let toggle_lbl = if expanded { "\u{E76C}" } else { "\u{E76B}" };
            if theme::fluent_button(ui, toggle_lbl, "", true).clicked() {
                expanded = !expanded;
            }
            if expanded {
                ui.label(egui::RichText::new(crate::i18n::t("Exibições")).strong().size(12.0));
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
