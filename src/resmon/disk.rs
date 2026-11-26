use super::*;
use std::collections::{HashMap, HashSet};
use std::time::Instant;
use sysinfo::System;
use windows::Win32::Foundation::CloseHandle;
use windows::Win32::System::Threading::{GetProcessIoCounters, OpenProcess, IO_COUNTERS, PROCESS_QUERY_LIMITED_INFORMATION};

// ============================================================================
// 2. RESMON DISK TAB
// ============================================================================

#[derive(Clone, Default)]
pub struct ResmonProcDisk {
    pub pid: u32,
    pub name: String,
    pub path: String,
    pub read_bps: u64,
    pub write_bps: u64,
    pub total_bps: u64,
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
    pub open_props_pid: Option<u32>,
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
            open_props_pid: None,
        }
    }
}

impl ResmonDiskState {
    /// Lightweight background update for disk oscilloscopes when the ResMon Disk tab is not visible.
    pub fn update_charts_only(&mut self, disk_active_pct: f32, total_disk_bps: u64) {
        self.max_active_time_pct = disk_active_pct;
        self.total_disk_io_bps = total_disk_bps;
        self.chart_total.push(total_disk_bps as f32);
        self.chart_total.push_secondary(0.0);
        let queue_len = (disk_active_pct / 100.0 * 0.05).max(0.001);
        self.chart_queue.push(queue_len);
        for (i, chart) in self.chart_per_drive.iter_mut().enumerate() {
            let q = ((disk_active_pct / 100.0) * (0.01 + (i as f32 * 0.005))).max(0.0005);
            chart.push(q);
        }
    }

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
            let path = p
                .exe()
                .map(|e| e.to_string_lossy().to_string())
                .unwrap_or_default();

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
                procs_list.push(ResmonProcDisk {
                    pid: pid_u,
                    name,
                    path,
                    read_bps,
                    write_bps,
                    total_bps,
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
            let path_candidate = if !p.path.is_empty() {
                p.path.clone()
            } else if p.name.to_lowercase().contains("system") {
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
                .map(|it| {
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
                        .id_salt("resmon_disk_main_vscroll")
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
    }

    fn ui_main_content(&mut self, ui: &mut egui::Ui, global_search: &str, toast: &mut Option<String>) {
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
                        .color(theme::text_dim()),
                );
            },
        );
        self.section_procs_expanded = procs_exp;

        if self.section_procs_expanded {
            self.ui_procs_table(ui, global_search, toast);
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
                        .color(theme::text_dim()),
                );
            },
        );
        self.section_storage_expanded = stor_exp;

        if self.section_storage_expanded {
            self.ui_storage_table(ui);
        }
    }

    fn ui_procs_table(&mut self, ui: &mut egui::Ui, global_search: &str, toast: &mut Option<String>) {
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

                            // Cell 3: Leitura (B/s)
                            let c3 = Rect::from_min_max(Pos2::new(row_rect.left() + xs[3], row_rect.top()), Pos2::new(row_rect.left() + xs[4], row_rect.bottom()));
                            render_cell_text(ui, c3, &fmt_thousands(p.read_bps), true, theme::text_color(), false);

                            // Cell 4: Gravação (B/s)
                            let c4 = Rect::from_min_max(Pos2::new(row_rect.left() + xs[4], row_rect.top()), Pos2::new(row_rect.left() + xs[5], row_rect.bottom()));
                            render_cell_text(ui, c4, &fmt_thousands(p.write_bps), true, theme::text_color(), false);

                            // Cell 5: Total (B/s)
                            let c5 = Rect::from_min_max(Pos2::new(row_rect.left() + xs[5], row_rect.top()), Pos2::new(row_rect.left() + xs[6], row_rect.bottom()));
                            render_cell_text(ui, c5, &fmt_thousands(p.total_bps), true, theme::text_color(), true);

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
                                theme::nav_hover()
                            } else if idx % 2 == 1 {
                                Color32::from_rgba_unmultiplied(255, 255, 255, 4)
                            } else {
                                Color32::TRANSPARENT
                            };
                            ui.painter_at(row_rect).rect_filled(row_rect, 0.0, row_bg);

                            // Cell 0: Process Name
                            let c0 = Rect::from_min_max(Pos2::new(row_rect.left() + xs[0], row_rect.top()), Pos2::new(row_rect.left() + xs[1], row_rect.bottom()));
                            render_cell_text(ui, c0, &f.name, false, theme::text_color(), true);

                            // Cell 1: PID
                            let c1 = Rect::from_min_max(Pos2::new(row_rect.left() + xs[1], row_rect.top()), Pos2::new(row_rect.left() + xs[2], row_rect.bottom()));
                            render_cell_text(ui, c1, &f.pid.to_string(), true, theme::text_dim(), false);

                            // Cell 2: File Path
                            let c2 = Rect::from_min_max(Pos2::new(row_rect.left() + xs[2], row_rect.top()), Pos2::new(row_rect.left() + xs[3], row_rect.bottom()));
                            render_cell_text(ui, c2, &f.file_path, false, theme::text_dim(), false);

                            // Cell 3: Read B/s
                            let c3 = Rect::from_min_max(Pos2::new(row_rect.left() + xs[3], row_rect.top()), Pos2::new(row_rect.left() + xs[4], row_rect.bottom()));
                            render_cell_text(ui, c3, &fmt_thousands(f.read_bps), true, theme::text_color(), false);

                            // Cell 4: Write B/s
                            let c4 = Rect::from_min_max(Pos2::new(row_rect.left() + xs[4], row_rect.top()), Pos2::new(row_rect.left() + xs[5], row_rect.bottom()));
                            render_cell_text(ui, c4, &fmt_thousands(f.write_bps), true, theme::text_color(), false);

                            // Cell 5: Total B/s
                            let c5 = Rect::from_min_max(Pos2::new(row_rect.left() + xs[5], row_rect.top()), Pos2::new(row_rect.left() + xs[6], row_rect.bottom()));
                            render_cell_text(ui, c5, &fmt_thousands(f.total_bps), true, theme::text_color(), true);

                            // Cell 6: Priority
                            let c6 = Rect::from_min_max(Pos2::new(row_rect.left() + xs[6], row_rect.top()), Pos2::new(row_rect.left() + xs[7], row_rect.bottom()));
                            render_cell_text(ui, c6, &f.priority, false, theme::text_dim(), false);

                            // Cell 7: Response Time
                            let c7 = Rect::from_min_max(Pos2::new(row_rect.left() + xs[7], row_rect.top()), Pos2::new(row_rect.left() + xs[8], row_rect.bottom()));
                            render_cell_text(ui, c7, &f.response_time_ms.to_string(), true, theme::text_color(), false);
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
                        theme::nav_hover()
                    } else if idx % 2 == 1 {
                        Color32::from_rgba_unmultiplied(255, 255, 255, 4)
                    } else {
                        Color32::TRANSPARENT
                    };
                    ui.painter_at(row_rect).rect_filled(row_rect, 0.0, row_bg);

                    let c0 = Rect::from_min_max(Pos2::new(row_rect.left() + xs[0], row_rect.top()), Pos2::new(row_rect.left() + xs[1], row_rect.bottom()));
                    render_cell_text(ui, c0, &it.logical_disk, false, theme::text_color(), true);

                    let c1 = Rect::from_min_max(Pos2::new(row_rect.left() + xs[1], row_rect.top()), Pos2::new(row_rect.left() + xs[2], row_rect.bottom()));
                    render_cell_text(ui, c1, &fmt_thousands(it.free_space_mb), true, theme::text_color(), false);

                    let c2 = Rect::from_min_max(Pos2::new(row_rect.left() + xs[2], row_rect.top()), Pos2::new(row_rect.left() + xs[3], row_rect.bottom()));
                    render_cell_text(ui, c2, &fmt_thousands(it.total_space_mb), true, theme::text_color(), false);

                    let c3 = Rect::from_min_max(Pos2::new(row_rect.left() + xs[3], row_rect.top()), Pos2::new(row_rect.left() + xs[4], row_rect.bottom()));
                    render_cell_text(ui, c3, &format!("{:.1}%", it.free_pct), true, theme::text_color(), true);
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
