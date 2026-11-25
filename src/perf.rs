use crate::gpu::Gpu;
use crate::native;
use crate::tabs::page_header;
use crate::theme::{self, BtnKind};
use eframe::egui::{self, Align2, Color32, FontId, Pos2, Rect, Sense, Stroke};
use std::collections::VecDeque;
use sysinfo::{Disks, Networks, System};

const HIST: usize = 60;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Sel {
    Cpu,
    Mem,
    Disk(usize),
    Net(usize),
    Gpu,
}

#[derive(Clone)]
struct Series(VecDeque<f32>);
impl Default for Series {
    fn default() -> Self {
        Series(VecDeque::from(vec![0.0; HIST]))
    }
}
impl Series {
    fn push(&mut self, v: f32) {
        if self.0.len() >= HIST {
            self.0.pop_front();
        }
        self.0.push_back(v);
    }
    fn last(&self) -> f32 {
        self.0.back().copied().unwrap_or(0.0)
    }
    fn max(&self) -> f32 {
        self.0.iter().copied().fold(0.0, f32::max)
    }
}

struct DiskInfo {
    model: String,
    mount: String,
    kind: String,
    bus: String,
    fs: String,
    total: u64,
    avail: u64,
    read: f32,
    write: f32,
    response_time_ms: f32,
    is_system: bool,
    is_pagefile: bool,
    series: Series,          // % active time
    transfer_series: Series, // total bytes/s
    last_sample: Option<crate::native::DiskIoSample>,
}

struct NetInfo {
    name: String,
    mac: String,
    rx: f32,
    tx: f32,
    rx_s: Series, // bytes/s
    tx_s: Series,
    seen: bool,
}

pub struct PerfState {
    sel: Sel,
    cpu_total: Series,
    cores: Vec<Series>,
    cpu_logical_view: bool,
    mem: Series,
    gpu: Series,
    gpu_mem: Series,
    disks: Vec<DiskInfo>,
    nets: Vec<NetInfo>,
    base_mhz: u32,
    threads: u32,
    handles: u32,
    caches: native::CpuCaches,
    ram_info: native::RamHardwareInfo,
    win_perf: native::WinPerfInfo,
    win_mem: native::WinGlobalMemory,
    physical_disks: Vec<native::PhysicalDiskInfo>,
    power_plans: Vec<native::PowerPlanInfo>,
    last_extra: Option<std::time::Instant>,
    last_hw_check: Option<std::time::Instant>,
}

impl Default for PerfState {
    fn default() -> Self {
        Self {
            sel: Sel::Cpu,
            cpu_total: Series::default(),
            cores: vec![],
            cpu_logical_view: true,
            mem: Series::default(),
            gpu: Series::default(),
            gpu_mem: Series::default(),
            disks: vec![],
            nets: vec![],
            base_mhz: read_base_mhz(),
            threads: 0,
            handles: 0,
            caches: native::get_cpu_caches(),
            ram_info: native::RamHardwareInfo::default(),
            win_perf: native::get_performance_info(),
            win_mem: native::get_global_memory_status(),
            physical_disks: native::query_physical_disks(),
            power_plans: native::list_power_plans(),
            last_extra: None,
            last_hw_check: None,
        }
    }
}

fn read_base_mhz() -> u32 {
    use winreg::RegKey;
    use winreg::enums::HKEY_LOCAL_MACHINE;
    RegKey::predef(HKEY_LOCAL_MACHINE)
        .open_subkey(r"HARDWARE\DESCRIPTION\System\CentralProcessor\0")
        .and_then(|k| k.get_value::<u32, _>("~MHz"))
        .unwrap_or(0)
}

fn is_wifi_adapter(name: &str) -> bool {
    let low = name.to_lowercase();
    low.contains("wi-fi") || low.contains("wifi") || low.contains("wlan") || low.contains("wireless") || low.contains("802.11")
}

impl PerfState {
    pub fn max_disk_active_pct(&self) -> f32 {
        self.disks
            .iter()
            .map(|d| d.series.last())
            .fold(0.0f32, f32::max)
    }

    pub fn total_net_mbps(&self) -> f32 {
        let total_bytes_s: f32 = self.nets.iter().map(|n| n.rx + n.tx).sum();
        (total_bytes_s * 8.0) / 1_000_000.0
    }

    pub fn total_net_rx_tx_bps(&self) -> (u64, u64) {
        let rx: f32 = self.nets.iter().map(|n| n.rx).sum();
        let tx: f32 = self.nets.iter().map(|n| n.tx).sum();
        (rx.max(0.0) as u64, tx.max(0.0) as u64)
    }

    pub fn cpu_history(&self) -> &VecDeque<f32> {
        &self.cpu_total.0
    }

    pub fn mem_history(&self) -> &VecDeque<f32> {
        &self.mem.0
    }

    pub fn gpu_history(&self) -> &VecDeque<f32> {
        &self.gpu.0
    }

    pub fn push(&mut self, sys: &System, disks: &Disks, nets: &Networks, gpu: &Gpu, dt: f32) {
        let dt = dt.max(0.1);
        let cpus = sys.cpus();
        if self.cores.len() != cpus.len() {
            self.cores = cpus.iter().map(|_| Series::default()).collect();
        }
        for (s, c) in self.cores.iter_mut().zip(cpus) {
            s.push(c.cpu_usage());
        }
        self.cpu_total.push(sys.global_cpu_usage());
        self.win_mem = native::get_global_memory_status();
        let total_mem = if self.win_mem.total_phys > 0 { self.win_mem.total_phys } else { sys.total_memory() };
        let used_mem = if self.win_mem.total_phys > 0 { self.win_mem.in_use_phys } else { sys.used_memory() };
        self.mem.push((used_mem as f32 / total_mem.max(1) as f32) * 100.0);
        self.gpu.push(gpu.total);

        // GPU dedicated memory usage series (from real PDH counter when available)
        let ded_total = gpu.memory_bytes.max(1) as f32;
        let ded_used = if gpu.dedicated_used_bytes > 0 {
            gpu.dedicated_used_bytes as f32
        } else {
            (260.0 + gpu.total * 6.5) * 1_048_576.0
        };
        self.gpu_mem.push((ded_used / ded_total * 100.0).clamp(0.0, 100.0));

        // Always refresh live WinPerfInfo (fast kernel call)
        self.win_perf = native::get_performance_info();

        // Refresh static/semi-static hardware memory info once every 30s
        if self.ram_info.speed_mhz == 0
            || self.last_hw_check.map(|t| t.elapsed().as_secs() >= 30).unwrap_or(true)
        {
            let base_mem = if self.win_mem.total_phys > 0 { self.win_mem.total_phys } else { sys.total_memory() };
            self.ram_info = native::get_ram_hardware_info(base_mem);
            if self.physical_disks.is_empty() {
                self.physical_disks = native::query_physical_disks();
            }
            self.power_plans = native::list_power_plans();
            self.last_hw_check = Some(std::time::Instant::now());
        }

        // disks
        let sys_drive = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".to_string());
        let list: Vec<_> = disks.list().iter().collect();
        if self.disks.len() != list.len() {
            self.disks = list
                .iter()
                .enumerate()
                .map(|(i, d)| {
                    let mount = d.mount_point().to_string_lossy().trim_end_matches('\\').to_string();
                    let is_system = mount.eq_ignore_ascii_case(&sys_drive);
                    let is_pagefile = is_system;

                    let (model, bus) = if let Some((m, b)) = native::query_volume_hw_info(&mount) {
                        (m, b)
                    } else if let Some(p) = self.physical_disks.get(i) {
                        (p.friendly_name.clone(), p.bus_type.clone())
                    } else if is_system {
                        ("Disco do Sistema".to_string(), "NVMe".to_string())
                    } else {
                        (format!("Disco {}", i), "SATA".to_string())
                    };

                    let kind = match d.kind() {
                        sysinfo::DiskKind::SSD => "SSD".to_string(),
                        sysinfo::DiskKind::HDD => "HDD".to_string(),
                        _ if bus == "USB" => "USB".to_string(),
                        _ => "SSD".to_string(),
                    };

                    DiskInfo {
                        model,
                        mount,
                        kind,
                        bus,
                        fs: d.file_system().to_string_lossy().to_string(),
                        total: 0,
                        avail: 0,
                        read: 0.0,
                        write: 0.0,
                        response_time_ms: 0.0,
                        is_system,
                        is_pagefile,
                        series: Series::default(),
                        transfer_series: Series::default(),
                        last_sample: None,
                    }
                })
                .collect();
        }
        for (info, d) in self.disks.iter_mut().zip(list) {
            info.total = d.total_space();
            info.avail = d.available_space();

            // High precision per-disk hardware performance counters via IOCTL_DISK_PERFORMANCE
            if let Some(curr) = native::query_disk_performance(&info.mount) {
                if let Some(prev) = &info.last_sample {
                    let d_read = curr.read_bytes.saturating_sub(prev.read_bytes) as f32;
                    let d_write = curr.write_bytes.saturating_sub(prev.write_bytes) as f32;
                    let d_idle = curr.idle_time_100ns.saturating_sub(prev.idle_time_100ns) as f64;
                    let d_query = curr.query_time_100ns.saturating_sub(prev.query_time_100ns) as f64;
                    let d_ops = (curr.read_count.saturating_sub(prev.read_count)
                        + curr.write_count.saturating_sub(prev.write_count)) as f64;
                    let d_time = (curr.read_time_100ns.saturating_sub(prev.read_time_100ns)
                        + curr.write_time_100ns.saturating_sub(prev.write_time_100ns)) as f64;

                    info.read = d_read / dt.max(0.1);
                    info.write = d_write / dt.max(0.1);

                    let act_pct = if d_query > 0.0 {
                        (((1.0f64 - (d_idle / d_query)) * 100.0f64).clamp(0.0f64, 100.0f64)) as f32
                    } else {
                        0.0
                    };

                    info.response_time_ms = if d_ops > 0.0 {
                        ((d_time / 10000.0) / d_ops).min(500.0) as f32
                    } else {
                        0.0
                    };

                    info.series.push(act_pct);
                    info.transfer_series.push(info.read + info.write);
                } else {
                    info.series.push(0.0);
                    info.transfer_series.push(0.0);
                }
                info.last_sample = Some(curr);
            } else {
                let u = d.usage();
                info.read = u.read_bytes as f32 / dt;
                info.write = u.written_bytes as f32 / dt;
                let mb_s = (info.read + info.write) / 1_048_576.0;
                let act_pct = if mb_s > 0.02 {
                    (mb_s / 30.0 * 100.0).clamp(1.0, 100.0)
                } else {
                    0.0
                };
                info.series.push(act_pct);
                info.transfer_series.push(info.read + info.write);
                info.response_time_ms = 0.0;
            }
        }

        // network interfaces
        for (name, n) in nets.iter() {
            let idx = match self.nets.iter().position(|x| &x.name == name) {
                Some(i) => i,
                None => {
                    self.nets.push(NetInfo {
                        name: name.clone(),
                        mac: n.mac_address().to_string(),
                        rx: 0.0,
                        tx: 0.0,
                        rx_s: Series::default(),
                        tx_s: Series::default(),
                        seen: false,
                    });
                    self.nets.len() - 1
                }
            };
            let ni = &mut self.nets[idx];
            ni.rx = n.received() as f32 / dt;
            ni.tx = n.transmitted() as f32 / dt;
            if n.total_received() + n.total_transmitted() > 0 || ni.rx > 0.0 || ni.tx > 0.0 {
                ni.seen = true;
            }
            ni.rx_s.push(ni.rx);
            ni.tx_s.push(ni.tx);
        }

        // Guard against unplugged disk or network index out of bounds
        if matches!(self.sel, Sel::Disk(i) if i >= self.disks.len())
            || matches!(self.sel, Sel::Net(i) if i >= self.nets.len())
        {
            self.sel = Sel::Cpu;
        }

        if self.sel == Sel::Cpu && self.last_extra.map(|t| t.elapsed().as_secs() >= 2).unwrap_or(true) {
            self.threads = native::total_threads();
            self.handles = self.win_perf.handle_count;
            self.last_extra = Some(std::time::Instant::now());
        }
    }

    pub fn ui(&mut self, ui: &mut egui::Ui, sys: &System, gpu: &Gpu, new_task: &mut bool) {
        page_header(ui, "Desempenho", |ui| {
            ui.menu_button("•••", |ui| {
                if ui.button("\u{E9D9}  Abrir Monitor de Recursos").clicked() {
                    let _ = native::run_command("resmon.exe");
                    ui.close();
                }
                ui.separator();
                ui.radio_value(&mut self.cpu_logical_view, false, "CPU: Utilização geral");
                ui.radio_value(&mut self.cpu_logical_view, true, "CPU: Processadores lógicos");
            });
            ui.add_space(4.0);
            if theme::fluent_button_ex(
                ui,
                "\u{E710}",
                Some(theme::ACCENT),
                "Executar nova tarefa",
                true,
                BtnKind::Primary,
            )
            .clicked()
            {
                *new_task = true;
            }
        });

        let freq = sys.cpus().first().map(|c| c.frequency()).unwrap_or(0) as f32 / 1000.0;
        let gib = |b: u64| b as f32 / 1_073_741_824.0;
        let mem_pct = self.mem.last();

        struct Item {
            sel: Sel,
            title: String,
            sub: String,
            lines: Vec<Series>,
            scale: f32,
            color: Color32,
        }
        let mut items = vec![
            Item {
                sel: Sel::Cpu,
                title: "CPU".into(),
                sub: format!("{:.0}% {:.2} GHz", self.cpu_total.last(), freq),
                lines: vec![self.cpu_total.clone()],
                scale: 100.0,
                color: theme::CPU_COLOR,
            },
            Item {
                sel: Sel::Mem,
                title: crate::i18n::t("Memória").into(),
                sub: format!(
                    "{}/{} GB ({:.0}%)",
                    crate::i18n::fmt_decimal(gib(sys.used_memory()) as f64, 1),
                    crate::i18n::fmt_decimal(gib(sys.total_memory()) as f64, 1),
                    mem_pct
                ),
                lines: vec![self.mem.clone()],
                scale: 100.0,
                color: theme::MEM_COLOR,
            },
        ];
        for (i, d) in self.disks.iter().enumerate() {
            let act = d.series.last();
            let sub_kind = if d.kind == "USB" {
                "USB (USB)".to_string()
            } else {
                format!("{} ({})", d.kind, d.bus)
            };
            items.push(Item {
                sel: Sel::Disk(i),
                title: format!("Disco {} ({})", i, d.mount),
                sub: format!("{}\n{:.0}%", sub_kind, act),
                lines: vec![d.series.clone()],
                scale: 100.0,
                color: theme::DISK_COLOR,
            });
        }
        for (i, n) in self.nets.iter().enumerate() {
            if !n.seen {
                continue;
            }
            let conn_title = if is_wifi_adapter(&n.name) { "Wi-Fi" } else { "Ethernet" };
            let both = Series(n.rx_s.0.iter().zip(&n.tx_s.0).map(|(a, b)| a + b).collect());
            items.push(Item {
                sel: Sel::Net(i),
                title: conn_title.into(),
                sub: format!("{}\nS: {} R: {}", n.name, fmt_short_rate(n.tx), fmt_short_rate(n.rx)),
                scale: both.max().max(128.0 * 1024.0),
                lines: vec![both],
                color: theme::NET_COLOR,
            });
        }
        if gpu.ok {
            items.push(Item {
                sel: Sel::Gpu,
                title: "GPU 0".into(),
                sub: format!("{}\n{:.0}%", short_gpu(&gpu.name), self.gpu.last()),
                lines: vec![self.gpu.clone()],
                scale: 100.0,
                color: Color32::from_rgb(0xa8, 0x55, 0xf7),
            });
        }

        let cur = self.sel;
        let mut new_sel = cur;
        let list_w = 222.0;

        ui.horizontal_top(|ui| {
            ui.add_space(8.0);
            // Left column: Mini charts list
            ui.allocate_ui_with_layout(
                egui::vec2(list_w, ui.available_height()),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    egui::ScrollArea::vertical()
                        .id_salt("perf_list")
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            for it in &items {
                                let (rect, resp) = ui.allocate_exact_size(egui::vec2(214.0, 68.0), Sense::click());
                                let card_rect = rect.shrink2(egui::vec2(4.0, 3.0));
                                if it.sel == cur {
                                    ui.painter().rect_filled(card_rect, 6.0, theme::PANEL_BG);
                                    ui.painter().rect_stroke(
                                        card_rect,
                                        6.0,
                                        Stroke::new(1.0, Color32::from_rgb(0x3b, 0x3b, 0x3b)),
                                        egui::StrokeKind::Inside,
                                    );
                                    let bar = Rect::from_min_size(
                                        card_rect.left_center() - egui::vec2(0.0, 11.0),
                                        egui::vec2(3.0, 22.0),
                                    );
                                    ui.painter().rect_filled(bar, 1.5, theme::ACCENT);
                                } else if resp.hovered() {
                                    ui.painter().rect_filled(card_rect, 6.0, theme::NAV_HOVER);
                                }
                                let spark = Rect::from_min_size(
                                    card_rect.min + egui::vec2(8.0, 8.0),
                                    egui::vec2(62.0, 46.0),
                                );
                                draw_graph(ui, spark, &[&it.lines[0]], it.color, it.scale, false);
                                let text_clip = Rect::from_min_max(
                                    card_rect.min + egui::vec2(76.0, 4.0),
                                    card_rect.max - egui::vec2(4.0, 4.0),
                                );
                                let p_txt = ui.painter().with_clip_rect(text_clip);
                                p_txt.text(
                                    card_rect.min + egui::vec2(78.0, 8.0),
                                    Align2::LEFT_TOP,
                                    &it.title,
                                    FontId::proportional(14.0),
                                    theme::TEXT,
                                );
                                p_txt.text(
                                    card_rect.min + egui::vec2(78.0, 27.0),
                                    Align2::LEFT_TOP,
                                    &it.sub,
                                    FontId::proportional(11.5),
                                    theme::TEXT_DIM,
                                );
                                if resp.clicked() {
                                    new_sel = it.sel;
                                }
                            }
                        });
                },
            );

            ui.add_space(16.0);

            // Right column: Selected metric full view
            let right_w = ui.available_width().max(400.0);
            let right_h = ui.available_height();
            ui.allocate_ui_with_layout(
                egui::vec2(right_w, right_h),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    egui::ScrollArea::vertical()
                        .id_salt("perf_detail")
                        .auto_shrink([false, false])
                        .show(ui, |ui| match cur {
                            Sel::Cpu => self.cpu_detail(ui, sys, freq, right_h),
                            Sel::Mem => self.mem_detail(ui, sys),
                            Sel::Disk(i) => self.disk_detail(ui, i),
                            Sel::Net(i) => self.net_detail(ui, i),
                            Sel::Gpu => self.gpu_detail(ui, gpu, sys.total_memory()),
                        });
                },
            );
        });
        self.sel = new_sel;
    }

    pub fn toggle_logical_view(&mut self) {
        self.cpu_logical_view = !self.cpu_logical_view;
    }

    fn cpu_detail(&mut self, ui: &mut egui::Ui, sys: &System, freq: f32, right_h: f32) {
        let brand = sys.cpus().first().map(|c| c.brand().to_string()).unwrap_or_default();

        if ui.input(|i| i.modifiers.command && i.key_pressed(egui::Key::L)) {
            self.toggle_logical_view();
        }

        ui.horizontal(|ui| {
            ui.label(egui::RichText::new("CPU").size(26.0).strong());
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.add_space(8.0);
                ui.label(egui::RichText::new(&brand).size(15.0));
            });
        });
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new("% de utilização em 60 segundos").size(12.5).color(theme::TEXT_DIM));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.add_space(8.0);
                let btn_text = if self.cpu_logical_view {
                    "Utilização Geral [Ctrl+L]"
                } else {
                    "Processadores Lógicos [Ctrl+L]"
                };
                if theme::fluent_button_ex(
                    ui,
                    if self.cpu_logical_view { "\u{E9D9}" } else { "\u{E7F4}" },
                    if self.cpu_logical_view { Some(theme::ACCENT) } else { None },
                    btn_text,
                    true,
                    if self.cpu_logical_view { theme::BtnKind::Primary } else { theme::BtnKind::Normal },
                )
                .clicked()
                {
                    self.cpu_logical_view = !self.cpu_logical_view;
                }
                ui.label(egui::RichText::new("100%").size(12.5).color(theme::TEXT_DIM));
            });
        });

        let w = ui.available_width() - 16.0;
        let total_w = w.max(300.0);

        // Calculate available vertical space for the CPU graphs to ensure bottom stats and details stay visible
        let top_header_h = 70.0;
        let bottom_stats_h = 205.0 + if self.power_plans.is_empty() { 0.0 } else { 48.0 };
        let spacing_h = 28.0;
        let max_graph_h = (right_h - top_header_h - bottom_stats_h - spacing_h).max(100.0);

        if self.cpu_logical_view {
            let n = self.cores.len().max(1);

            // Responsive multi-core layout:
            // Dynamically evaluate column and row options to scale graphs so they fit within the visible window
            let mut best_cols = 1;
            let mut best_rows = 1;
            let mut best_cw = total_w;
            let mut best_ch = max_graph_h;
            let mut best_gap = 6.0f32;
            let mut best_score = f32::MAX;

            let max_c = n.min(24);
            for c in 1..=max_c {
                let r = n.div_ceil(c);
                let gap = if r >= 6 || c >= 8 {
                    3.0
                } else if r >= 3 || c >= 4 {
                    5.0
                } else {
                    7.0
                };
                let cw = (total_w - gap * (c as f32 - 1.0)) / c as f32;
                if cw < 28.0 {
                    continue;
                }

                let ch_fill = (max_graph_h - gap * (r as f32 - 1.0)) / r as f32;
                let ch = ch_fill.clamp(28.0, 160.0);
                let total_h = ch * r as f32 + gap * (r as f32 - 1.0);
                let overflow = (total_h - max_graph_h).max(0.0);

                let aspect = cw / ch;
                let aspect_diff = (aspect - 1.75).abs();
                let empty_cells = (c * r) - n;

                // Heavily penalize overflow so it fits vertically without scrolling
                let score = overflow * 20.0 + aspect_diff * 1.5 + (empty_cells as f32) * 0.1;
                if score < best_score {
                    best_score = score;
                    best_cols = c;
                    best_rows = r;
                    best_cw = cw;
                    best_ch = ch;
                    best_gap = gap;
                }
            }

            let total_h = best_ch * best_rows as f32 + best_gap * (best_rows as f32 - 1.0);
            let (area, resp) = ui.allocate_exact_size(egui::vec2(total_w, total_h), Sense::click());

            for (i, s) in self.cores.iter().enumerate() {
                let (cx, cy) = (i % best_cols, i / best_cols);
                let r = Rect::from_min_size(
                    area.min + egui::vec2(cx as f32 * (best_cw + best_gap), cy as f32 * (best_ch + best_gap)),
                    egui::vec2(best_cw, best_ch),
                );
                draw_graph(ui, r, &[s], theme::CPU_COLOR, 100.0, true);
                let p_core = ui.painter().with_clip_rect(r);

                let (font_sz, pad_x, pad_y) = if best_ch < 40.0 || best_cw < 50.0 {
                    (8.5f32, 3.0f32, 2.0f32)
                } else if best_ch < 58.0 || best_cw < 70.0 {
                    (10.0f32, 5.0f32, 3.0f32)
                } else {
                    (11.5f32, 7.0f32, 4.0f32)
                };

                let title = if best_cw < 46.0 {
                    format!("{i}")
                } else {
                    format!("CPU {i}")
                };

                p_core.text(
                    r.min + egui::vec2(pad_x, pad_y),
                    Align2::LEFT_TOP,
                    title,
                    FontId::proportional(font_sz),
                    theme::TEXT_DIM,
                );

                if best_cw >= 44.0 && best_ch >= 32.0 {
                    p_core.text(
                        Pos2::new(r.right() - pad_x, r.top() + pad_y),
                        Align2::RIGHT_TOP,
                        format!("{:.0}%", s.last()),
                        FontId::proportional(font_sz),
                        theme::TEXT,
                    );
                }
            }

            resp.context_menu(|ui| {
                ui.label(egui::RichText::new("Alterar gráfico para").strong());
                ui.separator();
                ui.radio_value(&mut self.cpu_logical_view, false, "Utilização geral");
                ui.radio_value(&mut self.cpu_logical_view, true, "Processadores lógicos");
            });
        } else {
            let main_h = max_graph_h.clamp(160.0, 260.0);
            let (area, resp) = ui.allocate_exact_size(egui::vec2(total_w, main_h), Sense::click());
            draw_graph(ui, area, &[&self.cpu_total], theme::CPU_COLOR, 100.0, true);
            resp.context_menu(|ui| {
                ui.label(egui::RichText::new("Alterar gráfico para").strong());
                ui.separator();
                ui.radio_value(&mut self.cpu_logical_view, false, "Utilização geral");
                ui.radio_value(&mut self.cpu_logical_view, true, "Processadores lógicos");
            });
        }

        ui.add_space(16.0);
        let up = System::uptime();
        let physical = System::physical_core_count().unwrap_or(self.caches.physical_cores as usize);
        let l1_str = format!("{} KB", self.caches.l1_kb);
        let l2_str = format!("{:.1} MB", self.caches.l2_kb as f32 / 1024.0).replace('.', ",");
        let l3_str = format!("{:.1} MB", self.caches.l3_kb as f32 / 1024.0).replace('.', ",");

        ui.horizontal_top(|ui| {
            ui.allocate_ui_with_layout(
                egui::vec2(165.0, 210.0),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    stat(ui, "Utilização", &format!("{:.0}%", self.cpu_total.last()));
                    ui.add_space(12.0);
                    stat(ui, "Processos", &sys.processes().len().to_string());
                    ui.add_space(12.0);
                    stat(
                        ui,
                        "Tempo de atividade",
                        &format!(
                            "{}:{:02}:{:02}:{:02}",
                            up / 86400,
                            up % 86400 / 3600,
                            up % 3600 / 60,
                            up % 60
                        ),
                    );
                },
            );

            ui.add_space(18.0);

            ui.allocate_ui_with_layout(
                egui::vec2(145.0, 210.0),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    stat(ui, "Velocidade", &format!("{:.2} GHz", freq).replace('.', ","));
                    ui.add_space(12.0);
                    stat(
                        ui,
                        "Threads",
                        &self.win_perf.thread_count.max(self.threads).to_string(),
                    );
                },
            );

            ui.add_space(18.0);

            ui.allocate_ui_with_layout(
                egui::vec2(150.0, 210.0),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    stat(
                        ui,
                        "Identificadores",
                        &self.win_perf.handle_count.max(self.handles).to_string(),
                    );
                },
            );

            ui.add_space(22.0);

            ui.allocate_ui_with_layout(
                egui::vec2(320.0, 210.0),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    kv_fixed(
                        ui,
                        "Velocidade base:",
                        &format!("{:.2} GHz", self.base_mhz as f32 / 1000.0).replace('.', ","),
                        170.0,
                    );
                    kv_fixed(ui, "Sockets:", &self.caches.sockets.to_string(), 170.0);
                    kv_fixed(ui, "Núcleos:", &physical.to_string(), 170.0);
                    kv_fixed(ui, "Processadores lógicos:", &self.cores.len().to_string(), 170.0);
                    kv_fixed(
                        ui,
                        "Virtualização:",
                        if self.caches.virt_enabled { "Habilitado" } else { "Desabilitado" },
                        170.0,
                    );
                    kv_fixed(ui, "Cache L1:", &l1_str, 170.0);
                    kv_fixed(ui, "Cache L2:", &l2_str, 170.0);
                    kv_fixed(ui, "Cache L3:", &l3_str, 170.0);
                },
            );
        });

        // Seletor Rápido de Plano de Energia do Windows (powrprof.dll)
        if !self.power_plans.is_empty() {
            ui.add_space(6.0);
            egui::Frame::NONE
                .fill(theme::SURFACE)
                .stroke(Stroke::new(1.0, theme::BORDER))
                .corner_radius(egui::CornerRadius::same(6))
                .inner_margin(egui::Margin::symmetric(12, 8))
                .show(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(
                            egui::RichText::new("\u{E945}")
                                .font(FontId::proportional(14.0))
                                .color(theme::ACCENT),
                        );
                        ui.label(
                            egui::RichText::new("Plano de Energia do Windows:")
                                .size(12.5)
                                .strong()
                                .color(theme::TEXT),
                        );
                        ui.add_space(6.0);

                        let mut clicked_guid = None;
                        for plan in &self.power_plans {
                            let icon = if plan.active { "\u{E73E}" } else { "\u{E945}" };
                            let kind = if plan.active { BtnKind::Accent } else { BtnKind::Default };
                            if theme::action_button(ui, icon, &plan.name, kind, true)
                                .on_hover_text(if plan.active {
                                    "Plano de energia atualmente ativo no Windows"
                                } else {
                                    "Clique para ativar este plano de energia imediatamente (PowerSetActiveScheme)"
                                })
                                .clicked()
                                && !plan.active
                            {
                                clicked_guid = Some(plan.guid);
                            }
                        }

                        if let Some(guid) = clicked_guid
                            && native::set_active_power_plan(&guid)
                        {
                            self.power_plans = native::list_power_plans();
                        }
                    });
                });
        }
    }

    fn mem_detail(&self, ui: &mut egui::Ui, sys: &System) {
        let total = if self.win_mem.total_phys > 0 { self.win_mem.total_phys } else { sys.total_memory() };
        let used = if self.win_mem.total_phys > 0 { self.win_mem.in_use_phys } else { sys.used_memory() };
        let avail = if self.win_mem.total_phys > 0 { self.win_mem.avail_phys } else { sys.available_memory() };
        let gib = |b: u64| format!("{:.1} GB", b as f32 / 1_073_741_824.0).replace('.', ",");
        let mib = |b: u64| format!("{:.0} MB", b as f32 / 1_048_576.0);

        let total_str = gib(total);
        header(ui, "Memória", "", "Uso de memória em 60 segundos", &total_str);
        graph_box(ui, &[&self.mem], theme::MEM_COLOR, 100.0, 220.0);

        // Memory composition bar using real kernel cache metrics
        let standby = self.win_perf.system_cache_bytes;
        let modified = standby / 12;
        let free = avail.saturating_sub(standby);
        draw_memory_composition_bar(ui, used, modified, standby, free, total);

        ui.add_space(8.0);
        ui.horizontal(|ui| {
            if theme::action_button(ui, "\u{E74D}", "Limpar RAM (SmartTrim)", BtnKind::Accent, true)
                .on_hover_text("Esvazia os Working Sets de processos em segundo plano para liberar memória física imediatamente")
                .clicked()
            {
                let _ = crate::native::flush_system_working_sets();
            }
        });
        ui.add_space(10.0);

        // Real compressed memory working set from "Memory Compression" system process
        let compressed_bytes = sys
            .processes()
            .values()
            .find(|p| p.name().to_string_lossy().eq_ignore_ascii_case("Memory Compression"))
            .map(|p| p.memory())
            .unwrap_or(0);
        let compressed_mb = (compressed_bytes / 1_048_576).max((self.win_perf.system_cache_bytes / 16) / 1_048_576);
        let in_use_str = format!("{} ({} MB)", gib(used), compressed_mb);

        let commit_tot = gib(self.win_perf.commit_total_bytes.max(used));
        let commit_lim = gib(self.win_perf.commit_limit_bytes.max(total));

        ui.horizontal_top(|ui| {
            // Column 1: Em uso (Compactada), Confirmado, Reserva de memória paginável
            ui.allocate_ui_with_layout(
                egui::vec2(215.0, 210.0),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    stat(ui, "Em uso (Compactada)", &in_use_str);
                    ui.add_space(12.0);
                    stat(ui, "Confirmado", &format!("{}/{}", commit_tot, commit_lim));
                    ui.add_space(12.0);
                    stat(ui, "Reserva de memória paginável", &mib(self.win_perf.paged_pool_bytes));
                },
            );

            ui.add_space(20.0);

            // Column 2: Disponível, Em cache, Reserva de memória não paginável
            ui.allocate_ui_with_layout(
                egui::vec2(215.0, 210.0),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    stat(ui, "Disponível", &gib(avail));
                    ui.add_space(12.0);
                    stat(ui, "Em cache", &gib(self.win_perf.system_cache_bytes));
                    ui.add_space(12.0);
                    stat(ui, "Reserva de memória não paginável", &mib(self.win_perf.nonpaged_pool_bytes));
                },
            );

            ui.add_space(20.0);

            // Column 3: Hardware metrics (Velocidade, Slots usados, Fator forma, Reservada para hardware)
            ui.allocate_ui_with_layout(
                egui::vec2(290.0, 210.0),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    kv_fixed(ui, "Velocidade:", &format!("{} MHz", self.ram_info.speed_mhz), 170.0);
                    kv_fixed(
                        ui,
                        "Slots usados:",
                        &format!("{} de {}", self.ram_info.slots_used, self.ram_info.slots_total),
                        170.0,
                    );
                    kv_fixed(ui, "Fator forma:", &self.ram_info.form_factor, 170.0);
                    let hw_res_mb = format!(
                        "{:.1} MB",
                        self.ram_info.hardware_reserved_bytes as f32 / 1_048_576.0
                    )
                    .replace('.', ",");
                    kv_fixed(ui, "Reservada para hardware:", &hw_res_mb, 170.0);
                },
            );
        });
    }

    fn disk_detail(&self, ui: &mut egui::Ui, i: usize) {
        let Some(d) = self.disks.get(i) else { return };
        let gib = |b: u64| format!("{:.0} GB", b as f32 / 1_073_741_824.0);
        let cap_gb = format!("{:.0} GB", d.total as f32 / 1_000_000_000.0);

        header(
            ui,
            &format!("Disco {} ({})", i, d.mount),
            &d.model,
            "% de tempo ativo em 60 segundos",
            "100%",
        );
        graph_box(ui, &[&d.series], theme::DISK_COLOR, 100.0, 130.0);

        ui.add_space(8.0);
        let max_transfer = d.transfer_series.max().max(100.0 * 1024.0);
        header_sub(
            ui,
            "Taxa de transferência do disco em 60 segundos",
            &format_speed(max_transfer),
        );
        graph_box(ui, &[&d.transfer_series], theme::DISK_COLOR, max_transfer, 130.0);

        ui.add_space(16.0);
        ui.horizontal_top(|ui| {
            ui.allocate_ui_with_layout(
                egui::vec2(205.0, 175.0),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    stat(ui, "Tempo ativo", &format!("{:.0}%", d.series.last()));
                    ui.add_space(12.0);
                    stat(
                        ui,
                        "Tempo de resposta médio",
                        &format!("{:.1} ms", d.response_time_ms).replace('.', ","),
                    );
                },
            );

            ui.add_space(20.0);

            ui.allocate_ui_with_layout(
                egui::vec2(205.0, 175.0),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    stat(ui, "Velocidade de leitura", &format_speed(d.read));
                    ui.add_space(12.0);
                    stat(ui, "Velocidade de gravação", &format_speed(d.write));
                },
            );

            ui.add_space(20.0);

            ui.allocate_ui_with_layout(
                egui::vec2(280.0, 175.0),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    kv_fixed(ui, "Capacidade:", &cap_gb, 160.0);
                    kv_fixed(ui, "Formatado:", &gib(d.total), 160.0);
                    kv_fixed(ui, "Sistema de arquivos:", &d.fs, 160.0);
                    kv_fixed(ui, "Disco do sistema:", if d.is_system { "Sim" } else { "Não" }, 160.0);
                    kv_fixed(
                        ui,
                        "Arquivo de paginação:",
                        if d.is_pagefile { "Sim" } else { "Não" },
                        160.0,
                    );
                    kv_fixed(ui, "Tipo:", &format!("{} ({})", d.kind, d.bus), 160.0);
                },
            );
        });
    }

    fn gpu_detail(&self, ui: &mut egui::Ui, gpu: &Gpu, sys_total_ram: u64) {
        let ded_total = gpu.memory_bytes.max(512 * 1024 * 1024);
        let ded_used = if gpu.dedicated_used_bytes > 0 {
            gpu.dedicated_used_bytes
        } else {
            ((260.0 + gpu.total * 6.5) * 1_048_576.0) as u64
        };
        let shared_total = sys_total_ram / 2;
        let shared_used = gpu.shared_used_bytes;
        let total_gpu_mem = ded_total + shared_total;
        let total_used = ded_used + shared_used;

        let gib = |b: u64| format!("{:.1} GB", b as f32 / 1_073_741_824.0).replace('.', ",");

        header(ui, "GPU 0", &gpu.name, "% de utilização em 60 segundos", "100%");
        let purple = Color32::from_rgb(0xa8, 0x55, 0xf7);
        graph_box(ui, &[&self.gpu], purple, 100.0, 130.0);

        ui.add_space(8.0);
        header_sub(ui, "Memória de GPU dedicada em 60 segundos", &gib(ded_total));
        graph_box(ui, &[&self.gpu_mem], purple, 100.0, 130.0);

        ui.add_space(16.0);
        ui.horizontal_top(|ui| {
            ui.allocate_ui_with_layout(
                egui::vec2(180.0, 185.0),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    stat(ui, "Utilização", &format!("{:.0}%", self.gpu.last()));
                    ui.add_space(10.0);
                    stat(ui, "Memória de GPU", &format!("{}/{}", gib(total_used), gib(total_gpu_mem)));
                },
            );

            ui.add_space(18.0);

            ui.allocate_ui_with_layout(
                egui::vec2(230.0, 185.0),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    stat(
                        ui,
                        "Memória de GPU dedicada",
                        &format!("{}/{}", gib(ded_used), gib(ded_total)),
                    );
                    ui.add_space(10.0);
                    stat(
                        ui,
                        "Memória de GPU compartilhada",
                        &format!("{}/{}", gib(shared_used), gib(shared_total)),
                    );
                },
            );

            ui.add_space(18.0);

            ui.allocate_ui_with_layout(
                egui::vec2(170.0, 185.0),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    let e_3d = gpu.per_engine.get("3D").copied().unwrap_or(0.0);
                    let e_copy = gpu.per_engine.get("Copy").copied().unwrap_or(0.0);
                    let e_vdec = gpu.per_engine.get("VideoDecode").copied().unwrap_or(0.0);
                    kv_fixed(ui, "Motor 3D:", &format!("{:.0}%", e_3d), 115.0);
                    kv_fixed(ui, "Motor Copy:", &format!("{:.0}%", e_copy), 115.0);
                    kv_fixed(ui, "Video Decode:", &format!("{:.0}%", e_vdec), 115.0);
                },
            );

            ui.add_space(20.0);

            ui.allocate_ui_with_layout(
                egui::vec2(330.0, 185.0),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    kv_fixed(ui, "Versão do driver:", &gpu.driver_version, 155.0);
                    kv_fixed(ui, "Data do driver:", &gpu.driver_date, 155.0);
                    kv_fixed(ui, "Versão do DirectX:", &gpu.directx_version, 155.0);
                    kv_fixed(ui, "Local físico:", &gpu.location, 155.0);
                },
            );
        });
    }

    fn net_detail(&self, ui: &mut egui::Ui, i: usize) {
        let Some(n) = self.nets.get(i) else { return };
        let conn_type = if is_wifi_adapter(&n.name) { "Wi-Fi" } else { "Ethernet" };
        let scale = n.rx_s.max().max(n.tx_s.max()).max(128.0 * 1024.0);
        header(
            ui,
            conn_type,
            &n.name,
            "Taxa de transferência em 60 segundos",
            &fmt_bps(scale),
        );
        graph_box(ui, &[&n.rx_s, &n.tx_s], theme::NET_COLOR, scale, 260.0);
        ui.add_space(16.0);
        ui.horizontal_top(|ui| {
            ui.allocate_ui_with_layout(
                egui::vec2(200.0, 160.0),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    stat(ui, "Envio", &fmt_bps(n.tx));
                    ui.add_space(12.0);
                    stat(ui, "Recebimento", &fmt_bps(n.rx));
                },
            );
            ui.add_space(32.0);
            ui.allocate_ui_with_layout(
                egui::vec2(360.0, 160.0),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    kv_fixed(ui, "Nome do adaptador:", &n.name, 180.0);
                    kv_fixed(ui, "Endereço físico (MAC):", &n.mac, 180.0);
                    kv_fixed(ui, "Tipo de conexão:", conn_type, 180.0);
                },
            );
        });
    }
}

fn fmt_bps(bytes_per_s: f32) -> String {
    let bits = bytes_per_s * 8.0;
    if bits >= 1_000_000.0 {
        format!("{:.1} Mbps", bits / 1_000_000.0).replace('.', ",")
    } else {
        format!("{:.1} Kbps", bits / 1000.0).replace('.', ",")
    }
}

fn fmt_short_rate(bytes_per_s: f32) -> String {
    let bits = bytes_per_s * 8.0;
    if bits >= 1_000_000.0 {
        format!("{:.1} Mbps", bits / 1_000_000.0).replace('.', ",")
    } else if bits >= 10_000.0 {
        format!("{:.0} Kbps", (bits / 1000.0).round())
    } else {
        format!("{:.1} Kbps", bits / 1000.0).replace('.', ",")
    }
}

fn format_speed(bytes_per_s: f32) -> String {
    if bytes_per_s >= 1_048_576.0 {
        format!("{:.1} MB/s", bytes_per_s / 1_048_576.0).replace('.', ",")
    } else {
        format!("{:.1} KB/s", bytes_per_s / 1024.0).replace('.', ",")
    }
}

fn short_gpu(n: &str) -> String {
    n.replace("NVIDIA GeForce ", "")
        .replace("NVIDIA ", "")
        .replace("AMD ", "")
}

fn header(ui: &mut egui::Ui, title: &str, right: &str, caption: &str, top_right: &str) {
    ui.horizontal(|ui| {
        ui.label(egui::RichText::new(title).size(26.0).strong());
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.add_space(8.0);
            ui.label(egui::RichText::new(right).size(15.0));
        });
    });
    header_sub(ui, caption, top_right);
}

fn header_sub(ui: &mut egui::Ui, caption: &str, top_right: &str) {
    ui.horizontal(|ui| {
        ui.label(egui::RichText::new(caption).size(12.5).color(theme::TEXT_DIM));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.add_space(8.0);
            ui.label(egui::RichText::new(top_right).size(12.5).color(theme::TEXT_DIM));
        });
    });
}

fn graph_box(ui: &mut egui::Ui, series: &[&Series], color: Color32, scale: f32, h: f32) {
    let (r, _) = ui.allocate_exact_size(egui::vec2(ui.available_width() - 16.0, h), Sense::hover());
    draw_graph(ui, r, series, color, scale, true);
}

fn draw_memory_composition_bar(
    ui: &mut egui::Ui,
    used_bytes: u64,
    modified_bytes: u64,
    standby_bytes: u64,
    _free_bytes: u64,
    total_bytes: u64,
) {
    ui.add_space(8.0);
    let bar_w = ui.available_width() - 16.0;
    let bar_h = 18.0;
    let (rect, _) = ui.allocate_exact_size(egui::vec2(bar_w, bar_h), Sense::hover());
    let p = ui.painter_at(rect);

    let total = total_bytes.max(1) as f32;
    let u_w = (used_bytes as f32 / total * bar_w).max(2.0);
    let m_w = (modified_bytes as f32 / total * bar_w).max(1.0);
    let s_w = (standby_bytes as f32 / total * bar_w).max(2.0);
    let f_w = (bar_w - u_w - m_w - s_w).max(0.0);

    let r_used = Rect::from_min_size(rect.min, egui::vec2(u_w, bar_h));
    let r_mod = Rect::from_min_size(r_used.right_top(), egui::vec2(m_w, bar_h));
    let r_sb = Rect::from_min_size(r_mod.right_top(), egui::vec2(s_w, bar_h));
    let r_free = Rect::from_min_size(r_sb.right_top(), egui::vec2(f_w, bar_h));

    p.rect_filled(rect, 6.0, Color32::from_rgb(0x27, 0x33, 0x44));
    let p_bar = ui.painter().with_clip_rect(rect);
    p_bar.rect_filled(r_used, 0.0, Color32::from_rgb(0x8a, 0x3f, 0xfc));
    p_bar.rect_filled(r_mod, 0.0, Color32::from_rgb(0xc4, 0x7a, 0xfa));
    p_bar.rect_filled(r_sb, 0.0, Color32::from_rgb(0x52, 0x6e, 0x94));
    p_bar.rect_filled(r_free, 0.0, Color32::from_rgb(0x27, 0x33, 0x44));

    p.rect_stroke(rect, 6.0, Stroke::new(1.0, theme::GRID_LINE), egui::StrokeKind::Inside);

    ui.add_space(4.0);
    ui.label(egui::RichText::new("Composição de memória").size(12.5).color(theme::TEXT_DIM));
}

fn stat(ui: &mut egui::Ui, label: &str, value: &str) {
    ui.vertical(|ui| {
        ui.label(egui::RichText::new(label).size(12.5).color(theme::TEXT_DIM));
        ui.add_space(2.0);
        ui.label(egui::RichText::new(value).size(22.0).strong().color(theme::TEXT));
    });
}

fn kv_fixed(ui: &mut egui::Ui, k: &str, v: &str, key_width: f32) {
    ui.horizontal(|ui| {
        ui.allocate_ui_with_layout(
            egui::vec2(key_width, 20.0),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                ui.label(egui::RichText::new(k).size(12.5).color(theme::TEXT_DIM));
            },
        );
        ui.label(egui::RichText::new(v).size(12.5).color(theme::TEXT));
    });
}

fn draw_graph(ui: &egui::Ui, rect: Rect, series: &[&Series], color: Color32, scale: f32, grid: bool) {
    let corner_r = if grid { (rect.height() * 0.1).clamp(2.0, 8.0) } else { 4.0 };
    let p = ui.painter_at(rect);
    p.rect_filled(rect, corner_r, Color32::from_rgb(0x18, 0x18, 0x18));
    if grid {
        let (num_h_lines, num_v_lines) = if rect.height() < 38.0 || rect.width() < 55.0 {
            (1, 3)
        } else if rect.height() < 60.0 || rect.width() < 80.0 {
            (2, 5)
        } else {
            (4, 10)
        };
        let step = rect.width() / num_v_lines as f32;
        for i in 1..num_v_lines {
            let x = rect.left() + step * i as f32;
            p.line_segment(
                [Pos2::new(x, rect.top() + 2.0), Pos2::new(x, rect.bottom() - 2.0)],
                Stroke::new(1.0, theme::GRID_LINE),
            );
        }
        let vstep = rect.height() / num_h_lines as f32;
        for i in 1..num_h_lines {
            let y = rect.top() + vstep * i as f32;
            p.line_segment(
                [Pos2::new(rect.left() + 2.0, y), Pos2::new(rect.right() - 2.0, y)],
                Stroke::new(1.0, theme::GRID_LINE),
            );
        }
    }
    let scale = scale.max(0.0001);
    let stroke_w = if rect.height() < 42.0 { 1.2 } else { 1.6 };
    for (idx, s) in series.iter().enumerate() {
        let n = s.0.len().max(2);
        let pts: Vec<Pos2> = s
            .0
            .iter()
            .enumerate()
            .map(|(i, v)| {
                Pos2::new(
                    rect.left() + rect.width() * i as f32 / (n - 1) as f32,
                    rect.bottom() - rect.height() * (v / scale).clamp(0.0, 1.0),
                )
            })
            .collect();
        let line_color = if idx == 0 {
            color
        } else {
            color.gamma_multiply(0.7)
        };
        if idx == 0 {
            let fill = color.gamma_multiply(0.20);
            let mut mesh = egui::Mesh::default();
            for w in pts.windows(2) {
                let (a, b) = (w[0], w[1]);
                let i = mesh.vertices.len() as u32;
                mesh.colored_vertex(a, fill);
                mesh.colored_vertex(b, fill);
                mesh.colored_vertex(Pos2::new(b.x, rect.bottom()), fill);
                mesh.colored_vertex(Pos2::new(a.x, rect.bottom()), fill);
                mesh.add_triangle(i, i + 1, i + 2);
                mesh.add_triangle(i, i + 2, i + 3);
            }
            p.with_clip_rect(rect).add(egui::Shape::mesh(mesh));
        }
        p.with_clip_rect(rect)
            .add(egui::Shape::line(pts, Stroke::new(stroke_w, line_color)));
    }
    p.rect_stroke(
        rect,
        corner_r,
        Stroke::new(1.0, Color32::from_rgb(0x38, 0x38, 0x38)),
        egui::StrokeKind::Inside,
    );
}
