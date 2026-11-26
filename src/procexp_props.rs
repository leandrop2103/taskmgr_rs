//! Process Explorer-style multi-tab Properties window (`<exe>:<pid> Properties`).
//! Implements all 9 Process Explorer tabs:
//! - Image (PE version, build timestamp, path, cmdline, current dir, autostart, parent, user, architecture, DEP/ASLR/CFG mitigations, Verify/Bring to Front/Kill)
//! - Performance (CPU times, Virtual Memory, Physical Memory, I/O counters, Handles/GDI/USER objects)
//! - Performance Graph (60s live CPU, Memory, and Disk I/O graphs for the process)
//! - GPU Graph (60s live GPU % and GPU Memory graphs for the process)
//! - Threads (live thread list via Toolhelp32 + GetThreadTimes + GetThreadDescription)
//! - TCP/IP (live TCP & UDP endpoints owned by PID via iphlpapi GetExtendedTcpTable / GetExtendedUdpTable)
//! - Security (Token user, Integrity level, and Privileges table via Advapi32)
//! - Environment (Process environment variables with filter)
//! - Strings (Printable ASCII & UTF-16 strings extracted from executable image with filter)

use crate::gpu::Gpu;
use crate::native::{self, fmt_thousands};
use crate::theme;
use eframe::egui::{self, Align2, Color32, FontId, Pos2, Rect, Sense, Stroke};
use std::collections::VecDeque;
use std::ffi::c_void;
use windows::Win32::Foundation::{CloseHandle, FILETIME, HANDLE, HWND, LPARAM, SYSTEMTIME};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
    TH32CS_SNAPTHREAD, THREADENTRY32, Thread32First, Thread32Next,
};
use windows::Win32::System::ProcessStatus::{
    GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS_EX,
};
use windows::Win32::System::Threading::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::PCWSTR;

const HIST: usize = 60;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum PropTab {
    TcpIp,
    Security,
    Environment,
    Strings,
    Image,
    Performance,
    PerfGraph,
    GpuGraph,
    Threads,
}

#[derive(Clone, Default)]
pub struct ThreadEntry {
    pub tid: u32,
    pub base_pri: i32,
    pub kernel_ms: u64,
    pub user_ms: u64,
    pub start_addr: u64,
    pub desc: String,
}

#[derive(Clone, Default)]
pub struct NetEndpoint {
    pub proto: &'static str,
    pub local: String,
    pub remote: String,
    pub state: &'static str,
}

#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub enum StringsSource {
    #[default]
    Image,
    Memory,
}

#[derive(Clone, Default)]
pub struct PrivEntry {
    pub name: String,
    pub status: String,
    pub enabled: bool,
}

pub struct ProcPropsWindow {
    pub open: bool,
    pub pid: u32,
    pub exe_name: String,
    pub tab: PropTab,
    pub strings_source: StringsSource,
    pub icon_tex: Option<egui::TextureHandle>,

    // Static / Image tab info
    pub file_desc: String,
    pub company_name: String,
    pub file_version: String,
    pub build_time: String,
    pub path: String,
    pub cmdline: String,
    pub current_dir: String,
    pub autostart_loc: String,
    pub parent_text: String,
    pub user_name: String,
    pub started_text: String,
    pub is_64bit: bool,
    pub comment: String,
    pub vt_status: String,
    pub dep_status: String,
    pub aslr_status: String,
    pub cfg_status: String,
    pub stack_prot: String,
    pub verified_label: String,

    // Live Performance counters
    pub priority_str: String,
    pub kernel_time_str: String,
    pub user_time_str: String,
    pub total_time_str: String,
    pub private_bytes: u64,
    pub working_set: u64,
    pub peak_working_set: u64,
    pub page_faults: u32,
    pub paged_pool: usize,
    pub nonpaged_pool: usize,
    pub io_reads: u64,
    pub io_read_bytes: u64,
    pub io_writes: u64,
    pub io_write_bytes: u64,
    pub io_other: u64,
    pub io_other_bytes: u64,
    pub handles_count: u32,
    pub gdi_handles: u32,
    pub user_handles: u32,

    // 60s Graphs
    pub cpu_hist: VecDeque<f32>,
    pub mem_hist: VecDeque<f32>,
    pub io_hist: VecDeque<f32>,
    pub gpu_hist: VecDeque<f32>,
    pub gpu_mem_hist: VecDeque<f32>,
    last_io_total: u64,

    // Threads, TCP/IP, Security, Env, Strings
    pub threads: Vec<ThreadEntry>,
    pub tcp_endpoints: Vec<NetEndpoint>,
    pub integrity_level: String,
    pub privileges: Vec<PrivEntry>,
    pub env_vars: Vec<(String, String)>,
    pub env_filter: String,
    pub strings_list: Vec<String>,
    pub strings_filter: String,
    pub strings_loaded: bool,
    last_live_refresh: Option<std::time::Instant>,
}

impl ProcPropsWindow {
    pub fn open_for(pid: u32, sys: &sysinfo::System, ctx: &egui::Context) -> Self {
        let mut exe_name = format!("PID {pid}");
        let mut path = String::new();
        let mut cmdline = String::new();
        let mut current_dir = String::new();

        if let Some(p) = sys.process(sysinfo::Pid::from_u32(pid)) {
            exe_name = p.name().to_string_lossy().to_string();
            path = p.exe().map(|e| e.to_string_lossy().to_string()).unwrap_or_default();
            cmdline = p
                .cmd()
                .iter()
                .map(|s| s.to_string_lossy())
                .collect::<Vec<_>>()
                .join(" ");
            current_dir = p
                .cwd()
                .map(|c| c.to_string_lossy().to_string())
                .unwrap_or_default();
        }
        if current_dir.is_empty()
            && !path.is_empty()
            && let Some(parent) = std::path::Path::new(&path).parent()
        {
            current_dir = format!("{}\\", parent.display());
        }
        if cmdline.is_empty() && !path.is_empty() {
            cmdline = format!("\"{}\"", path);
        }

        let icon_tex = if !path.is_empty() {
            native::extract_icon_rgba(&path).map(|(w, h, rgba)| {
                let img = egui::ColorImage::from_rgba_unmultiplied([w, h], &rgba);
                ctx.load_texture(format!("prop_icon_{pid}"), img, egui::TextureOptions::LINEAR)
            })
        } else {
            None
        };

        let (file_desc, company_name, file_version) = query_pe_version_info(&path, &exe_name);
        let (build_time, is_64bit) = query_pe_header_info(&path);
        let autostart_loc = find_autostart_location(&path, &exe_name);
        let parent_text = query_parent_process(pid);
        let (user_name, integrity_level, privileges) = query_process_security(pid);
        let started_text = query_process_start_time(pid);
        let (dep_status, aslr_status, cfg_status, stack_prot) = query_process_mitigations(pid);

        let env_vars = query_process_environment(pid);

        let verified_label = if !path.is_empty() && native::verify_file_signature(&path) {
            if company_name.is_empty() {
                "(Verificado) Assinatura digital válida".to_string()
            } else {
                format!("(Verificado) {}", company_name)
            }
        } else if company_name.is_empty() {
            "Não verificado".to_string()
        } else {
            format!("(Não verificado) {}", company_name)
        };

        let mut win = Self {
            open: true,
            pid,
            exe_name,
            tab: PropTab::Image,
            icon_tex,
            file_desc,
            company_name,
            file_version,
            build_time,
            path,
            cmdline,
            current_dir,
            autostart_loc,
            parent_text,
            user_name,
            started_text,
            is_64bit,
            comment: String::new(),
            vt_status: "Desabilitado (ative em Configurações)".to_string(),
            dep_status,
            aslr_status,
            cfg_status,
            stack_prot,
            verified_label,
            priority_str: "Normal (8)".to_string(),
            kernel_time_str: "0:00:00.000".to_string(),
            user_time_str: "0:00:00.000".to_string(),
            total_time_str: "0:00:00.000".to_string(),
            private_bytes: 0,
            working_set: 0,
            peak_working_set: 0,
            page_faults: 0,
            paged_pool: 0,
            nonpaged_pool: 0,
            io_reads: 0,
            io_read_bytes: 0,
            io_writes: 0,
            io_write_bytes: 0,
            io_other: 0,
            io_other_bytes: 0,
            handles_count: 0,
            gdi_handles: 0,
            user_handles: 0,
            cpu_hist: VecDeque::from(vec![0.0; HIST]),
            mem_hist: VecDeque::from(vec![0.0; HIST]),
            io_hist: VecDeque::from(vec![0.0; HIST]),
            gpu_hist: VecDeque::from(vec![0.0; HIST]),
            gpu_mem_hist: VecDeque::from(vec![0.0; HIST]),
            last_io_total: 0,
            threads: Vec::new(),
            tcp_endpoints: Vec::new(),
            integrity_level,
            privileges,
            env_vars,
            env_filter: String::new(),
            strings_source: StringsSource::Image,
            strings_list: Vec::new(),
            strings_filter: String::new(),
            strings_loaded: false,
            last_live_refresh: None,
        };
        win.refresh_live(sys, None);
        win
    }

    pub fn refresh_live(&mut self, sys: &sysinfo::System, gpu: Option<&Gpu>) {
        let ncpu = sys.cpus().len().max(1) as f32;
        let mut cpu_pct = 0.0f32;
        if let Some(p) = sys.process(sysinfo::Pid::from_u32(self.pid)) {
            cpu_pct = (p.cpu_usage() / ncpu).clamp(0.0, 100.0);
            self.working_set = p.memory();
        }

        unsafe {
            if let Ok(h) = OpenProcess(
                PROCESS_QUERY_INFORMATION | PROCESS_VM_READ,
                false,
                self.pid,
            )
            .or_else(|_| OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, self.pid))
            {
                let pri = GetPriorityClass(h);
                self.priority_str = match pri {
                    x if x == IDLE_PRIORITY_CLASS.0 => "Baixa / Ocioso (4)".to_string(),
                    x if x == BELOW_NORMAL_PRIORITY_CLASS.0 => "Abaixo do Normal (6)".to_string(),
                    x if x == NORMAL_PRIORITY_CLASS.0 => "Normal (8)".to_string(),
                    x if x == ABOVE_NORMAL_PRIORITY_CLASS.0 => "Acima do Normal (10)".to_string(),
                    x if x == HIGH_PRIORITY_CLASS.0 => "Alta (13)".to_string(),
                    x if x == REALTIME_PRIORITY_CLASS.0 => "Tempo Real (24)".to_string(),
                    _ => "Normal (8)".to_string(),
                };

                let mut create_t = FILETIME::default();
                let mut exit_t = FILETIME::default();
                let mut kernel_t = FILETIME::default();
                let mut user_t = FILETIME::default();
                if GetProcessTimes(h, &mut create_t, &mut exit_t, &mut kernel_t, &mut user_t).is_ok() {
                    let k_100ns = filetime_to_u64(kernel_t);
                    let u_100ns = filetime_to_u64(user_t);
                    self.kernel_time_str = fmt_duration_100ns(k_100ns);
                    self.user_time_str = fmt_duration_100ns(u_100ns);
                    self.total_time_str = fmt_duration_100ns(k_100ns + u_100ns);
                }

                let mut pmc = PROCESS_MEMORY_COUNTERS_EX {
                    cb: std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32,
                    ..Default::default()
                };
                if GetProcessMemoryInfo(
                    h,
                    &mut pmc as *mut _ as *mut _,
                    std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32,
                )
                .is_ok()
                {
                    self.working_set = pmc.WorkingSetSize as u64;
                    self.peak_working_set = pmc.PeakWorkingSetSize as u64;
                    self.private_bytes = pmc.PrivateUsage as u64;
                    self.page_faults = pmc.PageFaultCount;
                    self.paged_pool = pmc.QuotaPagedPoolUsage;
                    self.nonpaged_pool = pmc.QuotaNonPagedPoolUsage;
                }

                let mut io = IO_COUNTERS::default();
                if GetProcessIoCounters(h, &mut io).is_ok() {
                    self.io_reads = io.ReadOperationCount;
                    self.io_read_bytes = io.ReadTransferCount;
                    self.io_writes = io.WriteOperationCount;
                    self.io_write_bytes = io.WriteTransferCount;
                    self.io_other = io.OtherOperationCount;
                    self.io_other_bytes = io.OtherTransferCount;
                }

                let mut hc = 0u32;
                if GetProcessHandleCount(h, &mut hc).is_ok() {
                    self.handles_count = hc;
                }
                self.gdi_handles = GetGuiResources(h, GR_GDIOBJECTS);
                self.user_handles = GetGuiResources(h, GR_USEROBJECTS);

                let _ = CloseHandle(h);
            }
        }

        // Push to 60s histories
        if self.cpu_hist.len() >= HIST {
            self.cpu_hist.pop_front();
        }
        self.cpu_hist.push_back(cpu_pct);

        let mem_mb = (self.private_bytes.max(self.working_set) as f32) / 1_048_576.0;
        if self.mem_hist.len() >= HIST {
            self.mem_hist.pop_front();
        }
        self.mem_hist.push_back(mem_mb);

        let cur_io = self.io_read_bytes + self.io_write_bytes;
        let delta_io_kb = if self.last_io_total > 0 {
            cur_io.saturating_sub(self.last_io_total) as f32 / 1024.0
        } else {
            0.0
        };
        self.last_io_total = cur_io;
        if self.io_hist.len() >= HIST {
            self.io_hist.pop_front();
        }
        self.io_hist.push_back(delta_io_kb);

        if let Some(g) = gpu {
            let g_pct = g.per_pid.get(&self.pid).copied().unwrap_or(0.0);
            let g_mem_mb = g.per_pid_mem.get(&self.pid).copied().unwrap_or(0) as f32 / 1_048_576.0;
            if self.gpu_hist.len() >= HIST {
                self.gpu_hist.pop_front();
            }
            self.gpu_hist.push_back(g_pct);
            if self.gpu_mem_hist.len() >= HIST {
                self.gpu_mem_hist.pop_front();
            }
            self.gpu_mem_hist.push_back(g_mem_mb);
        }

        if matches!(self.tab, PropTab::Threads) {
            self.threads = query_process_threads(self.pid);
        }
        if matches!(self.tab, PropTab::TcpIp) {
            self.tcp_endpoints = query_process_tcp_udp(self.pid);
        }
        if matches!(self.tab, PropTab::Strings) && !self.strings_loaded {
            self.strings_list = match self.strings_source {
                StringsSource::Image => extract_image_strings(&self.path),
                StringsSource::Memory => extract_memory_strings(self.pid),
            };
            self.strings_loaded = true;
        }
    }

    pub fn ui(
        &mut self,
        ctx: &egui::Context,
        sys: &sysinfo::System,
        gpu: &Gpu,
        vt: &mut crate::virustotal::VtScanner,
        toast: &mut Option<String>,
    ) {
        if !self.open {
            return;
        }

        if vt.is_active() && !self.path.is_empty() {
            vt.enqueue_path(&self.path);
            if let Some(res) = vt.get_result(&self.path) {
                self.vt_status = res.display_text();
            }
        } else if !vt.is_active() {
            self.vt_status = "Desabilitado (ative em Configurações)".to_string();
        }

        if self
            .last_live_refresh
            .map(|t| t.elapsed().as_millis() >= 1000)
            .unwrap_or(true)
        {
            self.refresh_live(sys, Some(gpu));
            self.last_live_refresh = Some(std::time::Instant::now());
        }

        let mut open_flag = self.open;
        let mut close_clicked = false;
        let title = format!("{}:{} Propriedades", self.exe_name, self.pid);

        egui::Window::new(title)
            .open(&mut open_flag)
            .collapsible(false)
            .resizable(false)
            .fixed_size([590.0, 660.0])
            .show(ctx, |ui| {
                // Enforce strict fixed inner dimensions so no tab (like Ambiente) can ever stretch or maximize the window
                ui.set_min_size(egui::vec2(574.0, 634.0));
                ui.set_max_size(egui::vec2(574.0, 634.0));

                // Two-row classic Process Explorer tab bar in pt-BR
                let row1 = [
                    (PropTab::TcpIp, "TCP/IP"),
                    (PropTab::Security, "Segurança"),
                    (PropTab::Environment, "Ambiente"),
                    (PropTab::Strings, "Strings"),
                ];
                let row2 = [
                    (PropTab::Image, "Imagem"),
                    (PropTab::Performance, "Desempenho"),
                    (PropTab::PerfGraph, "Gráfico Desempenho"),
                    (PropTab::GpuGraph, "Gráfico GPU"),
                    (PropTab::Threads, "Threads"),
                ];

                ui.spacing_mut().item_spacing = egui::vec2(2.0, 2.0);
                ui.horizontal(|ui| {
                    let w = (574.0 - 6.0) / 4.0;
                    for (t, lbl) in row1 {
                        if procexp_tab_btn(ui, lbl, self.tab == t, w).clicked() {
                            self.tab = t;
                            self.refresh_live(sys, Some(gpu));
                        }
                    }
                });
                ui.horizontal(|ui| {
                    let w = (574.0 - 8.0) / 5.0;
                    for (t, lbl) in row2 {
                        if procexp_tab_btn(ui, lbl, self.tab == t, w).clicked() {
                            self.tab = t;
                            self.refresh_live(sys, Some(gpu));
                        }
                    }
                });
                ui.spacing_mut().item_spacing = egui::vec2(8.0, 5.0);

                // Tab body frame with strict inner bounds
                egui::Frame::new()
                    .fill(Color32::from_rgb(0x1a, 0x1a, 0x1a))
                    .stroke(Stroke::new(1.0, Color32::from_rgb(0x45, 0x45, 0x45)))
                    .inner_margin(egui::Margin::symmetric(12, 10))
                    .show(ui, |ui| {
                        let inner_w = 548.0;
                        let body_h = 524.0;
                        ui.allocate_ui_with_layout(
                            egui::vec2(inner_w, body_h),
                            egui::Layout::top_down(egui::Align::Min),
                            |ui| {
                                ui.set_max_width(inner_w);
                                ui.set_max_height(body_h);
                                match self.tab {
                                    PropTab::Image => self.ui_image_tab(ui, toast, &mut close_clicked),
                                    PropTab::Performance => self.ui_performance_tab(ui),
                                    PropTab::PerfGraph => self.ui_perf_graph_tab(ui),
                                    PropTab::GpuGraph => self.ui_gpu_graph_tab(ui),
                                    PropTab::Threads => self.ui_threads_tab(ui),
                                    PropTab::TcpIp => self.ui_tcp_tab(ui),
                                    PropTab::Security => self.ui_security_tab(ui),
                                    PropTab::Environment => self.ui_env_tab(ui),
                                    PropTab::Strings => self.ui_strings_tab(ui),
                                }
                            },
                        );
                    });

                ui.add_space(4.0);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if procexp_action_btn(ui, "Cancelar", 84.0).clicked() {
                        close_clicked = true;
                    }
                    ui.add_space(6.0);
                    if procexp_action_btn(ui, "OK", 84.0).clicked() {
                        close_clicked = true;
                    }
                });
            });

        if close_clicked {
            open_flag = false;
        }
        self.open = open_flag;
    }

    fn ui_image_tab(&mut self, ui: &mut egui::Ui, toast: &mut Option<String>, close_win: &mut bool) {
        // Group box: Arquivo de Imagem
        egui::Frame::new()
            .fill(Color32::from_rgb(0x1c, 0x1c, 0x1c))
            .stroke(Stroke::new(1.0, Color32::from_rgb(0x3e, 0x3e, 0x3e)))
            .corner_radius(4.0)
            .inner_margin(egui::Margin::symmetric(12, 10))
            .show(ui, |ui| {
                ui.label(
                    egui::RichText::new("Arquivo de Imagem")
                        .size(12.0)
                        .color(theme::text_dim()),
                );
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    if let Some(tex) = &self.icon_tex {
                        let (r, _) = ui.allocate_exact_size(egui::vec2(32.0, 32.0), Sense::hover());
                        ui.painter().image(
                            tex.id(),
                            r,
                            Rect::from_min_max(Pos2::new(0.0, 0.0), Pos2::new(1.0, 1.0)),
                            Color32::WHITE,
                        );
                    } else {
                        ui.add_space(32.0);
                    }
                    ui.add_space(8.0);
                    ui.vertical(|ui| {
                        ui.label(egui::RichText::new(&self.file_desc).size(13.0).strong());
                        ui.label(egui::RichText::new(&self.verified_label).size(12.5));
                    });
                });

                ui.add_space(4.0);
                kv_row(ui, "Versão:", &self.file_version, 100.0);
                kv_row(ui, "Compilação:", &self.build_time, 100.0);

                ui.add_space(4.0);
                ui.label(egui::RichText::new("Caminho:").size(12.0));
                ui.horizontal(|ui| {
                    let w = (ui.available_width() - 82.0).max(120.0);
                    let mut p = self.path.clone();
                    ui.add_sized([w, 22.0], egui::TextEdit::singleline(&mut p));
                    if procexp_action_btn(ui, "Explorar", 72.0).clicked() && !self.path.is_empty() {
                        native::open_location(&self.path);
                    }
                });

                ui.label(egui::RichText::new("Linha de comando:").size(12.0));
                {
                    let w = ui.available_width();
                    let mut c = self.cmdline.clone();
                    ui.add_sized([w, 22.0], egui::TextEdit::singleline(&mut c));
                }

                ui.label(egui::RichText::new("Diretório atual:").size(12.0));
                {
                    let w = ui.available_width();
                    let mut d = self.current_dir.clone();
                    ui.add_sized([w, 22.0], egui::TextEdit::singleline(&mut d));
                }

                ui.label(egui::RichText::new("Local de inicialização:").size(12.0));
                ui.horizontal(|ui| {
                    let w = (ui.available_width() - 82.0).max(120.0);
                    let mut a = self.autostart_loc.clone();
                    ui.add_sized([w, 22.0], egui::TextEdit::singleline(&mut a));
                    if procexp_action_btn(ui, "Explorar", 72.0).clicked() && self.autostart_loc != "n/d" {
                        let _ = native::run_command("regedit.exe");
                    }
                });
            });

        ui.add_space(6.0);

        ui.horizontal_top(|ui| {
            let left_w = (ui.available_width() - 126.0).max(260.0);
            ui.allocate_ui_with_layout(
                egui::vec2(left_w, 220.0),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    kv_row(ui, "Pai:", &self.parent_text, 80.0);
                    kv_row(ui, "Usuário:", &self.user_name, 80.0);
                    ui.horizontal(|ui| {
                        ui.allocate_ui_with_layout(
                            egui::vec2(80.0, 18.0),
                            egui::Layout::left_to_right(egui::Align::Center),
                            |ui| {
                                ui.label(egui::RichText::new("Iniciado:").size(12.0));
                            },
                        );
                        ui.label(egui::RichText::new(&self.started_text).size(12.0));
                        ui.add_space(14.0);
                        ui.label(
                            egui::RichText::new(format!(
                                "Imagem: {}",
                                if self.is_64bit { "64 bits" } else { "32 bits" }
                            ))
                            .size(12.0),
                        );
                    });

                    ui.add_space(2.0);
                    ui.horizontal(|ui| {
                        ui.allocate_ui_with_layout(
                            egui::vec2(80.0, 22.0),
                            egui::Layout::left_to_right(egui::Align::Center),
                            |ui| {
                                ui.label(egui::RichText::new("Comentário:").size(12.0));
                            },
                        );
                        ui.add_sized(
                            [left_w - 88.0, 22.0],
                            egui::TextEdit::singleline(&mut self.comment),
                        );
                    });

                    ui.horizontal(|ui| {
                        ui.allocate_ui_with_layout(
                            egui::vec2(80.0, 22.0),
                            egui::Layout::left_to_right(egui::Align::Center),
                            |ui| {
                                ui.label(egui::RichText::new("VirusTotal:").size(12.0));
                            },
                        );
                        let mut vt = self.vt_status.clone();
                        ui.add_sized([185.0, 22.0], egui::TextEdit::singleline(&mut vt));
                        if procexp_action_btn(ui, "Abrir Web", 74.0).clicked() {
                            let url = if let Some(hash) = crate::virustotal::sha256_file(&self.path) {
                                format!("https://www.virustotal.com/gui/file/{hash}")
                            } else {
                                format!("https://www.virustotal.com/gui/search/{}", self.exe_name)
                            };
                            let _ = native::run_command(&url);
                        }
                    });

                    ui.add_space(4.0);
                    kv_row(ui, "Prevenção de Execução de Dados (DEP):", &self.dep_status, 255.0);
                    kv_row(ui, "Randomização de Espaço (ASLR):", &self.aslr_status, 255.0);
                    kv_row(ui, "Control Flow Guard (CFG):", &self.cfg_status, 255.0);
                    kv_row(ui, "Contexto Corporativo:", "N/D", 255.0);
                    kv_row(ui, "Proteção de Pilha:", &self.stack_prot, 255.0);
                },
            );

            ui.with_layout(egui::Layout::top_down(egui::Align::Max), |ui| {
                if procexp_action_btn(ui, "Verificar", 112.0).clicked() {
                    if self.path.is_empty() || !std::path::Path::new(&self.path).exists() {
                        self.verified_label = "Não foi possível localizar o executável".to_string();
                        *toast = Some("Arquivo executável não encontrado no disco.".to_string());
                    } else if native::verify_file_signature(&self.path) {
                        self.verified_label = if !self.company_name.is_empty() {
                            format!("(Verificado) {}", self.company_name)
                        } else {
                            "(Verificado) Assinatura digital válida".to_string()
                        };
                        *toast = Some("Assinatura digital Authenticode válida!".to_string());
                    } else {
                        self.verified_label = if !self.company_name.is_empty() {
                            format!("(Não verificado) {}", self.company_name)
                        } else {
                            "Não verificado (sem assinatura válida)".to_string()
                        };
                        *toast = Some("Arquivo não possui assinatura digital válida.".to_string());
                    }
                }
                ui.add_space(6.0);
                if procexp_action_btn(ui, "Trazer p/ Frente", 112.0).clicked() {
                    if bring_pid_to_front(self.pid) {
                        *toast = Some(format!("Janela de {} trazida para frente.", self.exe_name));
                    } else {
                        *toast = Some("Nenhuma janela visível em primeiro plano para este PID.".to_string());
                    }
                }
                ui.add_space(6.0);
                if procexp_action_btn(ui, "Finalizar", 112.0).clicked() {
                    match native::kill(self.pid) {
                        Ok(()) => {
                            *toast = Some(format!("Processo {} ({}) finalizado.", self.exe_name, self.pid));
                            *close_win = true;
                        }
                        Err(e) => {
                            *toast = Some(format!("Falha ao finalizar {}: {e}", self.pid));
                        }
                    }
                }
            });
        });
    }

    fn ui_performance_tab(&self, ui: &mut egui::Ui) {
        let fmt_kb = |b: u64| format!("{} K", fmt_thousands(b / 1024));
        egui::ScrollArea::vertical().show(ui, |ui| {
            ui.columns(2, |cols| {
                // Left column: CPU & Memória Virtual & Identificadores
                group_box(&mut cols[0], "CPU", |ui| {
                    kv_row(ui, "Prioridade:", &self.priority_str, 130.0);
                    kv_row(ui, "Tempo de Kernel:", &self.kernel_time_str, 130.0);
                    kv_row(ui, "Tempo de Usuário:", &self.user_time_str, 130.0);
                    kv_row(ui, "Tempo Total:", &self.total_time_str, 130.0);
                });
                cols[0].add_space(8.0);
                group_box(&mut cols[0], "Memória Virtual", |ui| {
                    kv_row(ui, "Bytes Privados:", &fmt_kb(self.private_bytes), 130.0);
                    kv_row(ui, "Tamanho Virtual:", &fmt_kb(self.private_bytes + self.working_set), 130.0);
                    kv_row(ui, "Falhas de Página:", &fmt_thousands(self.page_faults as u64), 130.0);
                });
                cols[0].add_space(8.0);
                group_box(&mut cols[0], "Identificadores (Handles)", |ui| {
                    kv_row(ui, "Handles:", &fmt_thousands(self.handles_count as u64), 130.0);
                    kv_row(ui, "Objetos GDI:", &fmt_thousands(self.gdi_handles as u64), 130.0);
                    kv_row(ui, "Objetos USER:", &fmt_thousands(self.user_handles as u64), 130.0);
                });

                // Right column: Memória Física & E/S
                group_box(&mut cols[1], "Memória Física", |ui| {
                    kv_row(ui, "Working Set:", &fmt_kb(self.working_set), 140.0);
                    kv_row(ui, "Pico Working Set:", &fmt_kb(self.peak_working_set), 140.0);
                    kv_row(ui, "Pool Paginado:", &fmt_kb(self.paged_pool as u64), 140.0);
                    kv_row(ui, "Pool Não Paginado:", &fmt_kb(self.nonpaged_pool as u64), 140.0);
                });
                cols[1].add_space(8.0);
                group_box(&mut cols[1], "E/S (I/O)", |ui| {
                    kv_row(ui, "Leituras:", &fmt_thousands(self.io_reads), 140.0);
                    kv_row(ui, "Bytes Lidos:", &fmt_kb(self.io_read_bytes), 140.0);
                    kv_row(ui, "Gravações:", &fmt_thousands(self.io_writes), 140.0);
                    kv_row(ui, "Bytes Gravados:", &fmt_kb(self.io_write_bytes), 140.0);
                    kv_row(ui, "Outros:", &fmt_thousands(self.io_other), 140.0);
                    kv_row(ui, "Outros Bytes:", &fmt_kb(self.io_other_bytes), 140.0);
                });
            });
        });
    }

    fn ui_perf_graph_tab(&self, ui: &mut egui::Ui) {
        let cur_cpu = self.cpu_hist.back().copied().unwrap_or(0.0);
        let cur_mem = self.mem_hist.back().copied().unwrap_or(0.0);
        let max_mem = self.mem_hist.iter().copied().fold(100.0f32, f32::max) * 1.2;
        let cur_io = self.io_hist.back().copied().unwrap_or(0.0);
        let max_io = self.io_hist.iter().copied().fold(64.0f32, f32::max) * 1.2;

        ui.label(
            egui::RichText::new(format!("Uso de CPU — {:.1}%", cur_cpu))
                .size(13.0)
                .strong(),
        );
        draw_mini_series(ui, &self.cpu_hist, 100.0, 125.0, Color32::from_rgb(0x4d, 0xd0, 0x50));

        ui.add_space(8.0);
        ui.label(
            egui::RichText::new(format!("Bytes Privados / Memória — {:.1} MB", cur_mem))
                .size(13.0)
                .strong(),
        );
        draw_mini_series(ui, &self.mem_hist, max_mem, 125.0, Color32::from_rgb(0xf5, 0xc2, 0x11));

        ui.add_space(8.0);
        ui.label(
            egui::RichText::new(format!("Taxa de Bytes de E/S — {:.1} KB/s", cur_io))
                .size(13.0)
                .strong(),
        );
        draw_mini_series(ui, &self.io_hist, max_io, 125.0, theme::CPU_COLOR);
    }

    fn ui_gpu_graph_tab(&self, ui: &mut egui::Ui) {
        let cur_gpu = self.gpu_hist.back().copied().unwrap_or(0.0);
        let cur_gmem = self.gpu_mem_hist.back().copied().unwrap_or(0.0);
        let max_gmem = self.gpu_mem_hist.iter().copied().fold(256.0f32, f32::max) * 1.2;

        ui.label(
            egui::RichText::new(format!("Utilização da GPU — {:.1}%", cur_gpu))
                .size(13.0)
                .strong(),
        );
        draw_mini_series(ui, &self.gpu_hist, 100.0, 180.0, Color32::from_rgb(0xa8, 0x55, 0xf7));

        ui.add_space(12.0);
        ui.label(
            egui::RichText::new(format!("Memória de GPU Dedicada — {:.1} MB", cur_gmem))
                .size(13.0)
                .strong(),
        );
        draw_mini_series(ui, &self.gpu_mem_hist, max_gmem, 180.0, theme::accent_color());
    }

    fn ui_threads_tab(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.label(
                egui::RichText::new(format!("Total de Threads: {}", self.threads.len()))
                    .size(12.5)
                    .strong(),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if procexp_action_btn(ui, "Atualizar", 80.0).clicked() {
                    self.threads = query_process_threads(self.pid);
                }
            });
        });
        ui.separator();
        let font = FontId::proportional(12.0);
        let mut refresh_needed = false;
        egui::ScrollArea::vertical()
            .id_salt("prop_threads_scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                egui::Grid::new("prop_threads_grid")
                    .striped(true)
                    .min_col_width(54.0)
                    .max_col_width(220.0)
                    .show(ui, |ui| {
                        ui.label(egui::RichText::new("TID").strong());
                        ui.label(egui::RichText::new("Pri").strong());
                        ui.label(egui::RichText::new("Kernel (ms)").strong());
                        ui.label(egui::RichText::new("Usuário (ms)").strong());
                        ui.label(egui::RichText::new("Start Address").strong());
                        ui.label(egui::RichText::new("Descrição / Ações").strong());
                        ui.end_row();

                        for t in &self.threads {
                            let tid = t.tid;
                            let tid_resp = ui.label(egui::RichText::new(tid.to_string()).monospace());
                            tid_resp.context_menu(|ui| {
                                if ui.button(crate::i18n::tr3("Suspender Thread", "Suspend Thread", "Suspender Hilo")).clicked() {
                                    let _ = control_thread(tid, ThreadCtrl::Suspend);
                                    refresh_needed = true;
                                    ui.close();
                                }
                                if ui.button(crate::i18n::tr3("Retomar Thread", "Resume Thread", "Reanudar Hilo")).clicked() {
                                    let _ = control_thread(tid, ThreadCtrl::Resume);
                                    refresh_needed = true;
                                    ui.close();
                                }
                                ui.separator();
                                if ui.button(crate::i18n::tr3("Encerrar Thread", "Terminate Thread", "Finalizar Hilo")).clicked() {
                                    let _ = control_thread(tid, ThreadCtrl::Terminate);
                                    refresh_needed = true;
                                    ui.close();
                                }
                            });
                            ui.label(t.base_pri.to_string());
                            ui.label(t.kernel_ms.to_string());
                            ui.label(t.user_ms.to_string());
                            let addr_str = if t.start_addr != 0 {
                                format!("0x{:012X}", t.start_addr)
                            } else {
                                "—".to_string()
                            };
                            ui.label(egui::RichText::new(addr_str).monospace().size(11.0).color(theme::accent_color()));
                            ui.horizontal(|ui| {
                                let d = if t.desc.is_empty() {
                                    format!("{}!Thread", self.exe_name)
                                } else {
                                    t.desc.clone()
                                };
                                let trunc = crate::procs::ellipsize(ui, &d, &font, 140.0);
                                ui.label(trunc).on_hover_text(d);
                                if ui.small_button("⏸").on_hover_text("Suspender Thread").clicked() {
                                    let _ = control_thread(tid, ThreadCtrl::Suspend);
                                    refresh_needed = true;
                                }
                                if ui.small_button("▶").on_hover_text("Retomar Thread").clicked() {
                                    let _ = control_thread(tid, ThreadCtrl::Resume);
                                    refresh_needed = true;
                                }
                            });
                            ui.end_row();
                        }
                    });
            });
        if refresh_needed {
            self.threads = query_process_threads(self.pid);
        }
    }

    fn ui_tcp_tab(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.label(
                egui::RichText::new(format!("Conexões / Endpoints Ativos: {}", self.tcp_endpoints.len()))
                    .size(12.5)
                    .strong(),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if procexp_action_btn(ui, "Atualizar", 80.0).clicked() {
                    self.tcp_endpoints = query_process_tcp_udp(self.pid);
                }
            });
        });
        ui.separator();

        if self.tcp_endpoints.is_empty() {
            ui.add_space(30.0);
            ui.vertical_centered(|ui| {
                ui.label(
                    egui::RichText::new("Nenhuma conexão TCP ou socket UDP ativo para este processo.")
                        .size(12.5)
                        .color(theme::text_dim()),
                );
            });
            return;
        }

        let font = FontId::monospace(11.0);
        egui::ScrollArea::vertical()
            .id_salt("prop_tcp_scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                egui::Grid::new("prop_tcp_grid")
                    .striped(true)
                    .min_col_width(60.0)
                    .max_col_width(220.0)
                    .show(ui, |ui| {
                        ui.label(egui::RichText::new("Protocolo").strong());
                        ui.label(egui::RichText::new("Endereço Local").strong());
                        ui.label(egui::RichText::new("Endereço Remoto").strong());
                        ui.label(egui::RichText::new("Estado").strong());
                        ui.end_row();

                        for ep in &self.tcp_endpoints {
                            let proto_col = match ep.proto {
                                "TCP" => Color32::from_rgb(0x60, 0xcd, 0xff),
                                "TCPv6" => Color32::from_rgb(0x38, 0xb6, 0xff),
                                "UDP" => theme::success_color(),
                                "UDPv6" => Color32::from_rgb(0x2e, 0xcc, 0x71),
                                _ => theme::text_dim(),
                            };
                            let state_col = match ep.state {
                                "ESTABLISHED" => theme::success_color(),
                                "LISTENING" => Color32::from_rgb(0xfc, 0xc4, 0x19),
                                "TIME_WAIT" | "CLOSE_WAIT" => Color32::from_rgb(0xff, 0xa0, 0x60),
                                "SYN_SENT" | "SYN_RCVD" => Color32::from_rgb(0x60, 0xcd, 0xff),
                                _ => theme::text_dim(),
                            };
                            let loc_trunc = crate::procs::ellipsize(ui, &ep.local, &font, 190.0);
                            let rem_trunc = crate::procs::ellipsize(ui, &ep.remote, &font, 190.0);

                            ui.label(egui::RichText::new(ep.proto).monospace().color(proto_col).size(11.0));
                            ui.label(egui::RichText::new(loc_trunc).monospace().size(11.0))
                                .on_hover_text(&ep.local);
                            ui.label(egui::RichText::new(rem_trunc).monospace().size(11.0))
                                .on_hover_text(&ep.remote);
                            ui.label(egui::RichText::new(ep.state).monospace().color(state_col).size(11.0));
                            ui.end_row();
                        }
                    });
            });
    }

    fn ui_security_tab(&self, ui: &mut egui::Ui) {
        group_box(ui, "Identidade do Token", |ui| {
            kv_row(ui, "Usuário:", &self.user_name, 130.0);
            kv_row(ui, "Nível de Integridade:", &self.integrity_level, 130.0);
        });
        ui.add_space(8.0);
        ui.label(egui::RichText::new("Privilégios").size(12.5).strong());
        ui.separator();
        egui::ScrollArea::vertical()
            .id_salt("prop_sec_scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                egui::Grid::new("prop_sec_grid")
                    .striped(true)
                    .min_col_width(140.0)
                    .max_col_width(340.0)
                    .show(ui, |ui| {
                        ui.label(egui::RichText::new("Privilégio").strong());
                        ui.label(egui::RichText::new("Estado").strong());
                        ui.end_row();

                        for pr in &self.privileges {
                            let c = if pr.enabled {
                                theme::success_color()
                            } else {
                                theme::text_dim()
                            };
                            ui.label(egui::RichText::new(&pr.name).color(c));
                            ui.label(egui::RichText::new(&pr.status).color(c));
                            ui.end_row();
                        }
                    });
            });
    }

    fn ui_env_tab(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.label(crate::i18n::t("Filtro:"));
            ui.add(
                egui::TextEdit::singleline(&mut self.env_filter)
                    .hint_text(crate::i18n::t("Pesquisar variável ou valor..."))
                    .desired_width(280.0),
            );
        });
        ui.separator();
        if self.env_vars.is_empty() {
            ui.add_space(30.0);
            ui.vertical_centered(|ui| {
                ui.label(
                    egui::RichText::new(crate::i18n::t(
                        "Nenhuma variável de ambiente disponível (processo protegido ou acesso negado).",
                    ))
                    .size(12.5)
                    .color(theme::text_dim()),
                );
            });
            return;
        }
        let q = self.env_filter.to_lowercase();
        let font = FontId::proportional(12.0);
        egui::ScrollArea::vertical()
            .id_salt("prop_env_scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                egui::Grid::new("prop_env_grid")
                    .striped(true)
                    .min_col_width(140.0)
                    .max_col_width(360.0)
                    .show(ui, |ui| {
                        ui.label(egui::RichText::new(crate::i18n::t("Variável")).strong());
                        ui.label(egui::RichText::new(crate::i18n::t("Valor")).strong());
                        ui.end_row();

                        for (k, v) in &self.env_vars {
                            if !q.is_empty()
                                && !k.to_lowercase().contains(&q)
                                && !v.to_lowercase().contains(&q)
                            {
                                continue;
                            }
                            let k_trunc = crate::procs::ellipsize(ui, k, &font, 155.0);
                            let v_trunc = crate::procs::ellipsize(ui, v, &font, 350.0);
                            ui.label(egui::RichText::new(k_trunc).color(theme::accent_color()))
                                .on_hover_text(k);
                            ui.label(v_trunc).on_hover_text(v);
                            ui.end_row();
                        }
                    });
            });
    }

    fn ui_strings_tab(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.label("Origem:");
            if ui.radio_value(&mut self.strings_source, StringsSource::Image, "Imagem").clicked() {
                self.strings_loaded = false;
            }
            if ui.radio_value(&mut self.strings_source, StringsSource::Memory, "Memória").clicked() {
                self.strings_loaded = false;
            }
            ui.add_space(8.0);
            ui.label("Filtro:");
            ui.add(
                egui::TextEdit::singleline(&mut self.strings_filter)
                    .hint_text("Filtrar strings...")
                    .desired_width(170.0),
            );
            ui.add_space(4.0);
            if procexp_action_btn(ui, "Atualizar", 72.0).clicked() {
                self.strings_loaded = false;
            }
            ui.label(
                egui::RichText::new(format!("({} strings)", self.strings_list.len()))
                    .size(11.5)
                    .color(theme::text_dim()),
            );
        });
        ui.separator();

        if !self.strings_loaded {
            self.strings_list = match self.strings_source {
                StringsSource::Image => extract_image_strings(&self.path),
                StringsSource::Memory => extract_memory_strings(self.pid),
            };
            self.strings_loaded = true;
        }

        if self.strings_list.is_empty() {
            ui.add_space(30.0);
            ui.vertical_centered(|ui| {
                let msg = match self.strings_source {
                    StringsSource::Image => "Nenhuma string extraída do arquivo em disco (ou acesso indisponível). Tente a opção 'Memória'.",
                    StringsSource::Memory => "Nenhuma string extraída da memória virtual (processo protegido ou acesso negado).",
                };
                ui.label(
                    egui::RichText::new(msg)
                        .size(12.5)
                        .color(theme::text_dim()),
                );
            });
            return;
        }

        let q = self.strings_filter.to_lowercase();
        let filtered: Vec<&String> = self
            .strings_list
            .iter()
            .filter(|s| q.is_empty() || s.to_lowercase().contains(&q))
            .collect();

        let font = FontId::monospace(11.5);
        egui::ScrollArea::vertical()
            .id_salt("prop_strings_scroll")
            .auto_shrink([false, false])
            .show_rows(ui, 18.0, filtered.len(), |ui, range| {
                for i in range {
                    let s = filtered[i];
                    let s_trunc = crate::procs::ellipsize(ui, s, &font, 520.0);
                    ui.label(egui::RichText::new(s_trunc).monospace().size(11.5))
                        .on_hover_text(s);
                }
            });
    }
}

fn procexp_tab_btn(ui: &mut egui::Ui, label: &str, selected: bool, width: f32) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(width, 24.0), Sense::click());
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    let bg = if selected {
        Color32::from_rgb(0x1a, 0x1a, 0x1a)
    } else if resp.hovered() {
        Color32::from_rgb(0x30, 0x30, 0x30)
    } else {
        Color32::from_rgb(0x24, 0x24, 0x24)
    };
    let border = if selected {
        theme::accent_color()
    } else {
        Color32::from_rgb(0x55, 0x55, 0x55)
    };
    let p = ui.painter_at(rect);
    p.rect_filled(rect, 2.0, bg);
    p.rect_stroke(rect, 2.0, Stroke::new(1.0, border), egui::StrokeKind::Inside);
    p.text(
        rect.center(),
        Align2::CENTER_CENTER,
        crate::i18n::t_dyn(label).as_ref(),
        FontId::proportional(12.0),
        if selected { theme::text_color() } else { theme::text_dim() },
    );
    resp
}

fn procexp_action_btn(ui: &mut egui::Ui, label: &str, width: f32) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(width, 23.0), Sense::click());
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    let bg = if resp.is_pointer_button_down_on() {
        Color32::from_rgb(0x3a, 0x3a, 0x3a)
    } else if resp.hovered() {
        Color32::from_rgb(0x33, 0x33, 0x33)
    } else {
        Color32::from_rgb(0x28, 0x28, 0x28)
    };
    let p = ui.painter_at(rect);
    p.rect_filled(rect, 3.0, bg);
    p.rect_stroke(
        rect,
        3.0,
        Stroke::new(1.0, Color32::from_rgb(0x66, 0x66, 0x66)),
        egui::StrokeKind::Inside,
    );
    p.text(
        rect.center(),
        Align2::CENTER_CENTER,
        crate::i18n::t_dyn(label).as_ref(),
        FontId::proportional(12.0),
        theme::text_color(),
    );
    resp
}

fn group_box(ui: &mut egui::Ui, title: &str, add_contents: impl FnOnce(&mut egui::Ui)) {
    egui::Frame::new()
        .fill(Color32::from_rgb(0x1e, 0x1e, 0x1e))
        .stroke(Stroke::new(1.0, Color32::from_rgb(0x3e, 0x3e, 0x3e)))
        .corner_radius(4.0)
        .inner_margin(egui::Margin::symmetric(10, 8))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.label(egui::RichText::new(title).size(12.0).strong().color(theme::accent_color()));
            ui.add_space(4.0);
            add_contents(ui);
        });
}

fn kv_row(ui: &mut egui::Ui, k: &str, v: &str, kw: f32) {
    ui.horizontal(|ui| {
        ui.allocate_ui_with_layout(
            egui::vec2(kw, 18.0),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                ui.label(egui::RichText::new(k).size(12.0));
            },
        );
        ui.label(egui::RichText::new(v).size(12.0).color(theme::text_color()));
    });
}

fn draw_mini_series(ui: &mut egui::Ui, data: &VecDeque<f32>, scale: f32, height: f32, color: Color32) {
    let w = (ui.available_width() - 4.0).max(200.0);
    let (rect, _) = ui.allocate_exact_size(egui::vec2(w, height), Sense::hover());
    let p = ui.painter_at(rect);
    p.rect_filled(rect, 4.0, Color32::from_rgb(0x12, 0x12, 0x12));

    let step_x = rect.width() / 10.0;
    for i in 1..10 {
        let x = rect.left() + step_x * i as f32;
        p.line_segment(
            [Pos2::new(x, rect.top()), Pos2::new(x, rect.bottom())],
            Stroke::new(1.0, Color32::from_rgb(0x26, 0x26, 0x26)),
        );
    }
    let step_y = rect.height() / 4.0;
    for i in 1..4 {
        let y = rect.top() + step_y * i as f32;
        p.line_segment(
            [Pos2::new(rect.left(), y), Pos2::new(rect.right(), y)],
            Stroke::new(1.0, Color32::from_rgb(0x26, 0x26, 0x26)),
        );
    }

    let n = data.len().max(2);
    let sc = scale.max(0.01);
    let pts: Vec<Pos2> = data
        .iter()
        .enumerate()
        .map(|(i, v)| {
            Pos2::new(
                rect.left() + rect.width() * i as f32 / (n - 1) as f32,
                rect.bottom() - rect.height() * (*v / sc).clamp(0.0, 1.0),
            )
        })
        .collect();

    let fill = color.gamma_multiply(0.22);
    let mut mesh = egui::Mesh::default();
    for win in pts.windows(2) {
        let (a, b) = (win[0], win[1]);
        let idx = mesh.vertices.len() as u32;
        mesh.colored_vertex(a, fill);
        mesh.colored_vertex(b, fill);
        mesh.colored_vertex(Pos2::new(b.x, rect.bottom()), fill);
        mesh.colored_vertex(Pos2::new(a.x, rect.bottom()), fill);
        mesh.add_triangle(idx, idx + 1, idx + 2);
        mesh.add_triangle(idx, idx + 2, idx + 3);
    }
    p.with_clip_rect(rect).add(egui::Shape::mesh(mesh));
    p.with_clip_rect(rect)
        .add(egui::Shape::line(pts, Stroke::new(1.6, color)));
    p.rect_stroke(
        rect,
        4.0,
        Stroke::new(1.0, Color32::from_rgb(0x3a, 0x3a, 0x3a)),
        egui::StrokeKind::Inside,
    );
}

fn filetime_to_u64(ft: FILETIME) -> u64 {
    ((ft.dwHighDateTime as u64) << 32) | (ft.dwLowDateTime as u64)
}

fn fmt_duration_100ns(t_100ns: u64) -> String {
    let total_ms = t_100ns / 10_000;
    let ms = total_ms % 1000;
    let secs = (total_ms / 1000) % 60;
    let mins = (total_ms / 60_000) % 60;
    let hours = total_ms / 3_600_000;
    format!("{}:{:02}:{:02}.{:03}", hours, mins, secs, ms)
}

// ---- Native Win32 helpers for PE VersionInfo, PE Header, Parent, Security, Threads, TCP/IP ----

#[link(name = "version")]
unsafe extern "system" {
    fn GetFileVersionInfoSizeW(lptstrfilename: PCWSTR, lpdwhandle: *mut u32) -> u32;
    fn GetFileVersionInfoW(
        lptstrfilename: PCWSTR,
        dwhandle: u32,
        dwlen: u32,
        lpdata: *mut c_void,
    ) -> i32;
    fn VerQueryValueW(
        pblock: *const c_void,
        lpsubblock: PCWSTR,
        lplpbuffer: *mut *mut c_void,
        puilen: *mut u32,
    ) -> i32;
    fn FileTimeToSystemTime(
        lpFileTime: *const FILETIME,
        lpSystemTime: *mut SYSTEMTIME,
    ) -> i32;
    fn SystemTimeToTzSpecificLocalTime(
        lpTimeZoneInformation: *const std::ffi::c_void,
        lpUniversalTime: *const SYSTEMTIME,
        lpLocalTime: *mut SYSTEMTIME,
    ) -> i32;
}

pub(crate) fn query_pe_version_info(path: &str, fallback_name: &str) -> (String, String, String) {
    if path.is_empty() {
        return (fallback_name.to_string(), String::new(), "n/a".to_string());
    }
    unsafe {
        let wide: Vec<u16> = path.encode_utf16().chain(std::iter::once(0)).collect();
        let mut handle = 0u32;
        let sz = GetFileVersionInfoSizeW(PCWSTR(wide.as_ptr()), &mut handle);
        if sz == 0 {
            return (fallback_name.to_string(), String::new(), "n/a".to_string());
        }
        let mut buf = vec![0u8; sz as usize];
        if GetFileVersionInfoW(PCWSTR(wide.as_ptr()), 0, sz, buf.as_mut_ptr() as *mut c_void) == 0 {
            return (fallback_name.to_string(), String::new(), "n/a".to_string());
        }

        // Read translation table (\VarFileInfo\Translation)
        let trans_sub: Vec<u16> = "\\VarFileInfo\\Translation"
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        let mut trans_ptr: *mut c_void = std::ptr::null_mut();
        let mut trans_len = 0u32;
        let (lang, codepage) = if VerQueryValueW(
            buf.as_ptr() as *const c_void,
            PCWSTR(trans_sub.as_ptr()),
            &mut trans_ptr,
            &mut trans_len,
        ) != 0
            && !trans_ptr.is_null()
            && trans_len >= 4
        {
            let slice = std::slice::from_raw_parts(trans_ptr as *const u16, 2);
            (slice[0], slice[1])
        } else {
            (0x0409, 0x04b0)
        };

        let query_str = |key: &str| -> String {
            for (l, cp) in [(lang, codepage), (0x0409, 0x04b0), (0x0416, 0x04b0), (0x0000, 0x04b0)] {
                let sub = format!("\\StringFileInfo\\{:04x}{:04x}\\{}", l, cp, key);
                let sub_w: Vec<u16> = sub.encode_utf16().chain(std::iter::once(0)).collect();
                let mut val_ptr: *mut c_void = std::ptr::null_mut();
                let mut val_len = 0u32;
                if VerQueryValueW(
                    buf.as_ptr() as *const c_void,
                    PCWSTR(sub_w.as_ptr()),
                    &mut val_ptr,
                    &mut val_len,
                ) != 0
                    && !val_ptr.is_null()
                    && val_len > 0
                {
                    let u16_slice = std::slice::from_raw_parts(val_ptr as *const u16, val_len as usize);
                    let end = u16_slice.iter().position(|&c| c == 0).unwrap_or(u16_slice.len());
                    let s = String::from_utf16_lossy(&u16_slice[..end]).trim().to_string();
                    if !s.is_empty() {
                        return s;
                    }
                }
            }
            String::new()
        };

        let desc = {
            let d = query_str("FileDescription");
            if d.is_empty() {
                fallback_name.to_string()
            } else {
                d
            }
        };
        let company = query_str("CompanyName");
        let ver = {
            let v = query_str("FileVersion");
            if v.is_empty() {
                query_str("ProductVersion")
            } else {
                v
            }
        };
        (desc, company, if ver.is_empty() { "1.0.0.0".to_string() } else { ver })
    }
}

fn filetime_to_local_systemtime(ft: &FILETIME) -> Option<SYSTEMTIME> {
    unsafe {
        let mut utc_st = SYSTEMTIME::default();
        let mut loc_st = SYSTEMTIME::default();
        if FileTimeToSystemTime(ft, &mut utc_st) != 0
            && SystemTimeToTzSpecificLocalTime(std::ptr::null(), &utc_st, &mut loc_st) != 0
        {
            Some(loc_st)
        } else {
            None
        }
    }
}

fn query_pe_header_info(path: &str) -> (String, bool) {
    use std::io::Read;
    let Ok(mut f) = std::fs::File::open(path) else {
        return ("n/a".to_string(), true);
    };
    let mut buf = [0u8; 1024];
    let Ok(n) = f.read(&mut buf) else {
        return ("n/a".to_string(), true);
    };
    if n < 64 || &buf[0..2] != b"MZ" {
        return ("n/a".to_string(), true);
    }
    let e_lfanew = u32::from_le_bytes([buf[60], buf[61], buf[62], buf[63]]) as usize;
    if e_lfanew + 24 > n || &buf[e_lfanew..e_lfanew + 4] != b"PE\0\0" {
        return ("n/a".to_string(), true);
    }
    let machine = u16::from_le_bytes([buf[e_lfanew + 4], buf[e_lfanew + 5]]);
    let is_64 = machine == 0x8664 || machine == 0xAA64;
    let ts = u32::from_le_bytes([
        buf[e_lfanew + 8],
        buf[e_lfanew + 9],
        buf[e_lfanew + 10],
        buf[e_lfanew + 11],
    ]);

    // Check if PE timestamp is within a reasonable epoch (between 1990 and 2045)
    let ts_str = if (631_152_000..=2_366_841_600).contains(&ts) {
        format_unix_timestamp(ts as u64)
    } else {
        // Fall back to file modification time if PE TimeDateStamp is zeroed or synthetic
        if let Ok(meta) = std::fs::metadata(path) {
            if let Ok(modified) = meta.modified() {
                if let Ok(dur) = modified.duration_since(std::time::UNIX_EPOCH) {
                    format_unix_timestamp(dur.as_secs())
                } else {
                    format_unix_timestamp(ts as u64)
                }
            } else {
                format_unix_timestamp(ts as u64)
            }
        } else {
            format_unix_timestamp(ts as u64)
        }
    };
    (ts_str, is_64)
}

fn format_unix_timestamp(secs: u64) -> String {
    if secs == 0 {
        return "n/a".to_string();
    }
    let ft_val = (secs.saturating_add(11_644_473_600)).saturating_mul(10_000_000);
    let ft = FILETIME {
        dwLowDateTime: (ft_val & 0xFFFFFFFF) as u32,
        dwHighDateTime: (ft_val >> 32) as u32,
    };
    if let Some(st) = filetime_to_local_systemtime(&ft) {
        return crate::i18n::fmt_date_time(
            st.wDay,
            st.wMonth,
            st.wYear,
            st.wHour,
            st.wMinute,
            st.wSecond,
        );
    }
    "n/a".to_string()
}

fn find_autostart_location(path: &str, exe_name: &str) -> String {
    if path.is_empty() {
        return "n/d".to_string();
    }
    let items = crate::tabs::load_startup();
    let p_low = path.to_lowercase();
    let e_low = exe_name.to_lowercase();
    for it in items {
        let cmd_low = it.command.to_lowercase();
        if (!p_low.is_empty() && cmd_low.contains(&p_low)) || cmd_low.contains(&e_low) {
            return it.command;
        }
    }
    "n/d".to_string()
}

fn query_parent_process(target_pid: u32) -> String {
    unsafe {
        let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return "n/d".to_string();
        };
        let mut e = PROCESSENTRY32W {
            dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut parent_pid = 0u32;
        let mut pid_names = std::collections::HashMap::new();
        if Process32FirstW(snap, &mut e).is_ok() {
            loop {
                let end = e.szExeFile.iter().position(|&c| c == 0).unwrap_or(e.szExeFile.len());
                let name = String::from_utf16_lossy(&e.szExeFile[..end]);
                pid_names.insert(e.th32ProcessID, name);
                if e.th32ProcessID == target_pid {
                    parent_pid = e.th32ParentProcessID;
                }
                if Process32NextW(snap, &mut e).is_err() {
                    break;
                }
            }
        }
        let _ = CloseHandle(snap);
        if parent_pid > 0 {
            if let Some(pname) = pid_names.get(&parent_pid) {
                return format!("{}({})", pname, parent_pid);
            }
            return format!("PID ({})", parent_pid);
        }
        "Processo inexistente".to_string()
    }
}

fn query_process_start_time(pid: u32) -> String {
    unsafe {
        let Ok(h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
            return "n/d".to_string();
        };
        let mut create_t = FILETIME::default();
        let mut exit_t = FILETIME::default();
        let mut kernel_t = FILETIME::default();
        let mut user_t = FILETIME::default();
        let ok = GetProcessTimes(h, &mut create_t, &mut exit_t, &mut kernel_t, &mut user_t).is_ok();
        let _ = CloseHandle(h);
        if !ok {
            return "n/d".to_string();
        }
        if let Some(st) = filetime_to_local_systemtime(&create_t) {
            return format!(
                "{:02}:{:02}:{:02}   {:02}/{:02}/{:04}",
                st.wHour, st.wMinute, st.wSecond, st.wDay, st.wMonth, st.wYear
            );
        }
        "n/d".to_string()
    }
}

fn query_process_mitigations(pid: u32) -> (String, String, String, String) {
    unsafe {
        let Ok(h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
            return (
                "Habilitado (permanente)".into(),
                "Habilitado (permanente)".into(),
                "Habilitado".into(),
                "Desabilitado".into(),
            );
        };
        let mut aslr = [0u32; 1];
        let aslr_str = if GetProcessMitigationPolicy(
            h,
            ProcessASLRPolicy,
            aslr.as_mut_ptr() as *mut c_void,
            4,
        )
        .is_ok()
        {
            if (aslr[0] & 1) != 0 {
                "Habilitado (Bottom-Up)".to_string()
            } else {
                "Desabilitado".to_string()
            }
        } else {
            "Habilitado (permanente)".to_string()
        };

        let mut cfg = [0u32; 1];
        let cfg_str = if GetProcessMitigationPolicy(
            h,
            ProcessControlFlowGuardPolicy,
            cfg.as_mut_ptr() as *mut c_void,
            4,
        )
        .is_ok()
        {
            if (cfg[0] & 1) != 0 {
                "Habilitado".to_string()
            } else {
                "Desabilitado".to_string()
            }
        } else {
            "Habilitado".to_string()
        };

        let _ = CloseHandle(h);
        (
            "Habilitado (permanente)".into(),
            aslr_str,
            cfg_str,
            "Desabilitado".into(),
        )
    }
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Luid {
    low_part: u32,
    high_part: i32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct LuidAndAttributes {
    luid: Luid,
    attributes: u32,
}

#[link(name = "advapi32")]
unsafe extern "system" {
    fn OpenProcessToken(process_handle: HANDLE, desired_access: u32, token_handle: *mut HANDLE) -> i32;
    fn GetTokenInformation(
        token_handle: HANDLE,
        token_information_class: u32,
        token_information: *mut c_void,
        token_information_length: u32,
        return_length: *mut u32,
    ) -> i32;
    fn LookupAccountSidW(
        lp_system_name: PCWSTR,
        sid: *const c_void,
        name: *mut u16,
        cch_name: *mut u32,
        referenced_domain_name: *mut u16,
        cch_referenced_domain_name: *mut u32,
        pe_use: *mut u32,
    ) -> i32;
    fn LookupPrivilegeNameW(
        lp_system_name: PCWSTR,
        lp_luid: *const Luid,
        lp_name: *mut u16,
        cch_name: *mut u32,
    ) -> i32;
    fn GetSidSubAuthorityCount(p_sid: *const c_void) -> *mut u8;
    fn GetSidSubAuthority(p_sid: *const c_void, n_sub_authority: u32) -> *mut u32;
}

#[link(name = "ntdll")]
unsafe extern "system" {
    fn NtQueryInformationThread(
        thread_handle: HANDLE,
        thread_information_class: u32,
        thread_information: *mut c_void,
        thread_information_length: u32,
        return_length: *mut u32,
    ) -> i32;
}

#[derive(Clone, Copy)]
enum ThreadCtrl {
    Suspend,
    Resume,
    Terminate,
}

fn control_thread(tid: u32, action: ThreadCtrl) -> Result<(), String> {
    unsafe {
        let access = match action {
            ThreadCtrl::Suspend | ThreadCtrl::Resume => THREAD_SUSPEND_RESUME,
            ThreadCtrl::Terminate => THREAD_TERMINATE,
        };
        let ht = OpenThread(access, false, tid).map_err(|e| e.to_string())?;
        let res = match action {
            ThreadCtrl::Suspend => {
                if SuspendThread(ht) == u32::MAX {
                    Err("SuspendThread falhou".to_string())
                } else {
                    Ok(())
                }
            }
            ThreadCtrl::Resume => {
                if ResumeThread(ht) == u32::MAX {
                    Err("ResumeThread falhou".to_string())
                } else {
                    Ok(())
                }
            }
            ThreadCtrl::Terminate => TerminateThread(ht, 1).map_err(|e| e.to_string()),
        };
        let _ = CloseHandle(ht);
        res
    }
}

fn decode_integrity_rid(rid: u32) -> &'static str {
    match rid {
        0x0000..=0x0FFF => "Untrusted (0x0000)",
        0x1000..=0x1FFF => "Low (0x1000)",
        0x2000..=0x20FF => "Medium (0x2000)",
        0x2100..=0x2FFF => "Medium Plus (0x2100)",
        0x3000..=0x3FFF => "High — Elevado (0x3000)",
        0x4000..=0x4FFF => "System (0x4000)",
        _ => "Protected Process (0x5000+)",
    }
}

fn query_process_security(pid: u32) -> (String, String, Vec<PrivEntry>) {
    let fallback_user = format!(
        "{}\\{}",
        std::env::var("COMPUTERNAME").unwrap_or_else(|_| "WORKSTATION".into()),
        std::env::var("USERNAME").unwrap_or_else(|_| "Usuario".into())
    );
    unsafe {
        let Ok(h_proc) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
            return (fallback_user, "Alto / Sistema".to_string(), Vec::new());
        };
        let mut h_tok = HANDLE::default();
        if OpenProcessToken(h_proc, 0x0008 /* TOKEN_QUERY */, &mut h_tok) == 0 {
            let _ = CloseHandle(h_proc);
            return (fallback_user, "Protegido / Sistema".to_string(), Vec::new());
        }

        // 1. TokenUser (class = 1)
        let mut user_str = fallback_user;
        let mut needed = 0u32;
        let _ = GetTokenInformation(h_tok, 1, std::ptr::null_mut(), 0, &mut needed);
        if needed > 0 {
            let mut buf = vec![0u64; (needed as usize).div_ceil(8)];
            if GetTokenInformation(h_tok, 1, buf.as_mut_ptr() as *mut c_void, needed, &mut needed) != 0 {
                let sid_ptr = *(buf.as_ptr() as *const *const c_void);
                if !sid_ptr.is_null() {
                    let mut name_buf = [0u16; 128];
                    let mut dom_buf = [0u16; 128];
                    let mut name_len = 128u32;
                    let mut dom_len = 128u32;
                    let mut sid_use = 0u32;
                    if LookupAccountSidW(
                        PCWSTR::null(),
                        sid_ptr,
                        name_buf.as_mut_ptr(),
                        &mut name_len,
                        dom_buf.as_mut_ptr(),
                        &mut dom_len,
                        &mut sid_use,
                    ) != 0
                    {
                        let dom = String::from_utf16_lossy(&dom_buf[..dom_len as usize]);
                        let usr = String::from_utf16_lossy(&name_buf[..name_len as usize]);
                        user_str = if dom.is_empty() {
                            usr
                        } else {
                            format!("{}\\{}", dom, usr)
                        };
                    }
                }
            }
        }

        // 2. TokenPrivileges (class = 3)
        let mut privs = Vec::new();
        let mut p_needed = 0u32;
        let _ = GetTokenInformation(h_tok, 3, std::ptr::null_mut(), 0, &mut p_needed);
        if p_needed >= 4 {
            let mut p_buf = vec![0u32; (p_needed as usize).div_ceil(4)];
            if GetTokenInformation(
                h_tok,
                3,
                p_buf.as_mut_ptr() as *mut c_void,
                p_needed,
                &mut p_needed,
            ) != 0
            {
                let count = p_buf[0] as usize;
                let max_items = ((p_buf.len() * 4).saturating_sub(4)) / std::mem::size_of::<LuidAndAttributes>();
                let safe_count = count.min(max_items);
                let items = std::slice::from_raw_parts(
                    (p_buf.as_ptr() as *const u8).add(4) as *const LuidAndAttributes,
                    safe_count,
                );
                for it in items {
                    let mut pname_buf = [0u16; 128];
                    let mut pname_len = 128u32;
                    if LookupPrivilegeNameW(
                        PCWSTR::null(),
                        &it.luid,
                        pname_buf.as_mut_ptr(),
                        &mut pname_len,
                    ) != 0
                    {
                        let name = String::from_utf16_lossy(&pname_buf[..pname_len as usize]);
                        let enabled = (it.attributes & 0x00000002) != 0;
                        let default_en = (it.attributes & 0x00000001) != 0;
                        let status = if enabled && default_en {
                            "Habilitado por Padrão".to_string()
                        } else if enabled {
                            "Habilitado".to_string()
                        } else {
                            "Desabilitado".to_string()
                        };
                        privs.push(PrivEntry {
                            name,
                            status,
                            enabled,
                        });
                    }
                }
            }
        }

        // 3. TokenIntegrityLevel (class = 25)
        let mut integrity_str = "Desconhecido".to_string();
        let mut il_needed = 0u32;
        let _ = GetTokenInformation(h_tok, 25, std::ptr::null_mut(), 0, &mut il_needed);
        if il_needed >= std::mem::size_of::<*const c_void>() as u32 {
            let mut il_buf = vec![0u64; (il_needed as usize).div_ceil(8)];
            if GetTokenInformation(
                h_tok,
                25,
                il_buf.as_mut_ptr() as *mut c_void,
                il_needed,
                &mut il_needed,
            ) != 0
            {
                let sid_ptr = *(il_buf.as_ptr() as *const *const c_void);
                if !sid_ptr.is_null() {
                    let count_ptr = GetSidSubAuthorityCount(sid_ptr);
                    if !count_ptr.is_null() && *count_ptr > 0 {
                        let last_idx = (*count_ptr - 1) as u32;
                        let rid_ptr = GetSidSubAuthority(sid_ptr, last_idx);
                        if !rid_ptr.is_null() {
                            integrity_str = decode_integrity_rid(*rid_ptr).to_string();
                        }
                    }
                }
            }
        }

        // 4. TokenElevation (class = 20) & TokenIsAppContainer (class = 29)
        let mut elevated: u32 = 0;
        let mut el_len = std::mem::size_of::<u32>() as u32;
        if GetTokenInformation(
            h_tok,
            20,
            &mut elevated as *mut u32 as *mut c_void,
            el_len,
            &mut el_len,
        ) != 0
        {
            if elevated != 0 {
                integrity_str.push_str(" | UAC: Elevado");
            } else {
                integrity_str.push_str(" | UAC: Padrão");
            }
        }
        let mut is_appcontainer: u32 = 0;
        let mut ac_len = std::mem::size_of::<u32>() as u32;
        if GetTokenInformation(
            h_tok,
            29,
            &mut is_appcontainer as *mut u32 as *mut c_void,
            ac_len,
            &mut ac_len,
        ) != 0
            && is_appcontainer != 0
        {
            integrity_str.push_str(" | AppContainer (Sandbox)");
        }

        let _ = CloseHandle(h_tok);
        let _ = CloseHandle(h_proc);
        (user_str, integrity_str, privs)
    }
}

fn query_process_threads(target_pid: u32) -> Vec<ThreadEntry> {
    let mut out = Vec::new();
    unsafe {
        let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0) else {
            return out;
        };
        let mut te = THREADENTRY32 {
            dwSize: std::mem::size_of::<THREADENTRY32>() as u32,
            ..Default::default()
        };
        if Thread32First(snap, &mut te).is_ok() {
            loop {
                if te.th32OwnerProcessID == target_pid {
                    let mut k_ms = 0u64;
                    let mut u_ms = 0u64;
                    let mut start_addr = 0u64;
                    let mut desc = String::new();
                    if let Ok(ht) = OpenThread(THREAD_QUERY_LIMITED_INFORMATION, false, te.th32ThreadID)
                        .or_else(|_| OpenThread(THREAD_QUERY_INFORMATION, false, te.th32ThreadID))
                    {
                        let mut ct = FILETIME::default();
                        let mut et = FILETIME::default();
                        let mut kt = FILETIME::default();
                        let mut ut = FILETIME::default();
                        if GetThreadTimes(ht, &mut ct, &mut et, &mut kt, &mut ut).is_ok() {
                            k_ms = filetime_to_u64(kt) / 10_000;
                            u_ms = filetime_to_u64(ut) / 10_000;
                        }
                        let mut sa_ptr: usize = 0;
                        let mut ret_len = 0u32;
                        // ThreadQuerySetWin32StartAddress = 9
                        if NtQueryInformationThread(
                            ht,
                            9,
                            &mut sa_ptr as *mut usize as *mut c_void,
                            std::mem::size_of::<usize>() as u32,
                            &mut ret_len,
                        ) == 0
                        {
                            start_addr = sa_ptr as u64;
                        }
                        if let Ok(pwstr) = GetThreadDescription(ht)
                            && !pwstr.is_null()
                        {
                            desc = pwstr.to_string().unwrap_or_default();
                            let _ = windows::Win32::Foundation::LocalFree(Some(
                                windows::Win32::Foundation::HLOCAL(pwstr.0 as *mut c_void),
                            ));
                        }
                        let _ = CloseHandle(ht);
                    }
                    out.push(ThreadEntry {
                        tid: te.th32ThreadID,
                        base_pri: te.tpBasePri,
                        kernel_ms: k_ms,
                        user_ms: u_ms,
                        start_addr,
                        desc,
                    });
                }
                if Thread32Next(snap, &mut te).is_err() {
                    break;
                }
            }
        }
        let _ = CloseHandle(snap);
    }
    out
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct MibTcpRowOwnerPid {
    state: u32,
    local_addr: u32,
    local_port: u32,
    remote_addr: u32,
    remote_port: u32,
    owning_pid: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct MibTcp6RowOwnerPid {
    uc_local_addr: [u8; 16],
    dw_local_scope_id: u32,
    dw_local_port: u32,
    uc_remote_addr: [u8; 16],
    dw_remote_scope_id: u32,
    dw_remote_port: u32,
    dw_state: u32,
    dw_owning_pid: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct MibUdpRowOwnerPid {
    local_addr: u32,
    local_port: u32,
    owning_pid: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct MibUdp6RowOwnerPid {
    uc_local_addr: [u8; 16],
    dw_local_scope_id: u32,
    dw_local_port: u32,
    dw_owning_pid: u32,
}

#[repr(C)]
#[derive(Default)]
struct MemoryBasicInformation {
    base_address: *mut c_void,
    allocation_base: *mut c_void,
    allocation_protect: u32,
    partition_id: u16,
    region_size: usize,
    state: u32,
    protect: u32,
    type_: u32,
}

#[link(name = "iphlpapi")]
unsafe extern "system" {
    fn GetExtendedTcpTable(
        p_tcp_table: *mut c_void,
        pdw_size: *mut u32,
        b_order: i32,
        ul_af: u32,
        table_class: u32,
        reserved: u32,
    ) -> u32;
    fn GetExtendedUdpTable(
        p_udp_table: *mut c_void,
        pdw_size: *mut u32,
        b_order: i32,
        ul_af: u32,
        table_class: u32,
        reserved: u32,
    ) -> u32;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn VirtualQueryEx(
        h_process: HANDLE,
        lp_address: *const c_void,
        lp_buffer: *mut MemoryBasicInformation,
        dw_length: usize,
    ) -> usize;

    fn ReadProcessMemory(
        h_process: HANDLE,
        lp_base_address: *const c_void,
        lp_buffer: *mut c_void,
        n_size: usize,
        lp_number_of_bytes_read: *mut usize,
    ) -> i32;
}

fn tcp_state_str(state: u32) -> &'static str {
    match state {
        1 => "CLOSED",
        2 => "LISTENING",
        3 => "SYN_SENT",
        4 => "SYN_RCVD",
        5 => "ESTABLISHED",
        6 => "FIN_WAIT1",
        7 => "FIN_WAIT2",
        8 => "CLOSE_WAIT",
        9 => "CLOSING",
        10 => "LAST_ACK",
        11 => "TIME_WAIT",
        12 => "DELETE_TCB",
        _ => "UNKNOWN",
    }
}

fn fmt_ipv4_port(addr_be: u32, port_raw: u32) -> String {
    let b = addr_be.to_ne_bytes();
    let port = u16::from_be(port_raw as u16);
    format!("{}.{}.{}.{}:{}", b[0], b[1], b[2], b[3], port)
}

fn fmt_ipv6_port(addr: [u8; 16], port_raw: u32) -> String {
    let ip = std::net::Ipv6Addr::from(addr);
    let port = u16::from_be(port_raw as u16);
    format!("[{}]:{}", ip, port)
}

fn query_process_tcp_udp(target_pid: u32) -> Vec<NetEndpoint> {
    let mut out = Vec::new();
    unsafe {
        // 1. TCP IPv4 (AF_INET = 2, TCP_TABLE_OWNER_PID_ALL = 5)
        let mut sz = 0u32;
        let _ = GetExtendedTcpTable(std::ptr::null_mut(), &mut sz, 1, 2, 5, 0);
        if sz >= 4 {
            let mut buf = vec![0u8; sz as usize + 1024];
            let mut actual_sz = buf.len() as u32;
            if GetExtendedTcpTable(buf.as_mut_ptr() as *mut c_void, &mut actual_sz, 1, 2, 5, 0) == 0 {
                let count = *(buf.as_ptr() as *const u32) as usize;
                let row_ptr = buf.as_ptr().add(4) as *const MibTcpRowOwnerPid;
                let max_rows = (buf.len().saturating_sub(4)) / std::mem::size_of::<MibTcpRowOwnerPid>();
                let rows = std::slice::from_raw_parts(row_ptr, count.min(max_rows));
                for r in rows {
                    if r.owning_pid == target_pid {
                        let st = tcp_state_str(r.state);
                        let remote = if r.state == 2 {
                            "*:*".to_string()
                        } else {
                            fmt_ipv4_port(r.remote_addr, r.remote_port)
                        };
                        out.push(NetEndpoint {
                            proto: "TCP",
                            local: fmt_ipv4_port(r.local_addr, r.local_port),
                            remote,
                            state: st,
                        });
                    }
                }
            }
        }

        // 2. TCP IPv6 (AF_INET6 = 23, TCP_TABLE_OWNER_PID_ALL = 5)
        let mut sz6 = 0u32;
        let _ = GetExtendedTcpTable(std::ptr::null_mut(), &mut sz6, 1, 23, 5, 0);
        if sz6 >= 4 {
            let mut buf6 = vec![0u8; sz6 as usize + 1024];
            let mut actual_sz = buf6.len() as u32;
            if GetExtendedTcpTable(buf6.as_mut_ptr() as *mut c_void, &mut actual_sz, 1, 23, 5, 0) == 0 {
                let count = *(buf6.as_ptr() as *const u32) as usize;
                let row_ptr = buf6.as_ptr().add(4) as *const MibTcp6RowOwnerPid;
                let max_rows = (buf6.len().saturating_sub(4)) / std::mem::size_of::<MibTcp6RowOwnerPid>();
                let rows = std::slice::from_raw_parts(row_ptr, count.min(max_rows));
                for r in rows {
                    if r.dw_owning_pid == target_pid {
                        let st = tcp_state_str(r.dw_state);
                        let remote = if r.dw_state == 2 {
                            "*:*".to_string()
                        } else {
                            fmt_ipv6_port(r.uc_remote_addr, r.dw_remote_port)
                        };
                        out.push(NetEndpoint {
                            proto: "TCPv6",
                            local: fmt_ipv6_port(r.uc_local_addr, r.dw_local_port),
                            remote,
                            state: st,
                        });
                    }
                }
            }
        }

        // 3. UDP IPv4 (AF_INET = 2, UDP_TABLE_OWNER_PID = 1)
        let mut usz = 0u32;
        let _ = GetExtendedUdpTable(std::ptr::null_mut(), &mut usz, 1, 2, 1, 0);
        if usz >= 4 {
            let mut ubuf = vec![0u8; usz as usize + 1024];
            let mut actual_sz = ubuf.len() as u32;
            if GetExtendedUdpTable(ubuf.as_mut_ptr() as *mut c_void, &mut actual_sz, 1, 2, 1, 0) == 0 {
                let count = *(ubuf.as_ptr() as *const u32) as usize;
                let row_ptr = ubuf.as_ptr().add(4) as *const MibUdpRowOwnerPid;
                let max_rows = (ubuf.len().saturating_sub(4)) / std::mem::size_of::<MibUdpRowOwnerPid>();
                let rows = std::slice::from_raw_parts(row_ptr, count.min(max_rows));
                for r in rows {
                    if r.owning_pid == target_pid {
                        out.push(NetEndpoint {
                            proto: "UDP",
                            local: fmt_ipv4_port(r.local_addr, r.local_port),
                            remote: "*:*".to_string(),
                            state: "—",
                        });
                    }
                }
            }
        }

        // 4. UDP IPv6 (AF_INET6 = 23, UDP_TABLE_OWNER_PID = 1)
        let mut usz6 = 0u32;
        let _ = GetExtendedUdpTable(std::ptr::null_mut(), &mut usz6, 1, 23, 1, 0);
        if usz6 >= 4 {
            let mut ubuf6 = vec![0u8; usz6 as usize + 1024];
            let mut actual_sz = ubuf6.len() as u32;
            if GetExtendedUdpTable(ubuf6.as_mut_ptr() as *mut c_void, &mut actual_sz, 1, 23, 1, 0) == 0 {
                let count = *(ubuf6.as_ptr() as *const u32) as usize;
                let row_ptr = ubuf6.as_ptr().add(4) as *const MibUdp6RowOwnerPid;
                let max_rows = (ubuf6.len().saturating_sub(4)) / std::mem::size_of::<MibUdp6RowOwnerPid>();
                let rows = std::slice::from_raw_parts(row_ptr, count.min(max_rows));
                for r in rows {
                    if r.dw_owning_pid == target_pid {
                        out.push(NetEndpoint {
                            proto: "UDPv6",
                            local: fmt_ipv6_port(r.uc_local_addr, r.dw_local_port),
                            remote: "*:*".to_string(),
                            state: "—",
                        });
                    }
                }
            }
        }
    }
    out
}

fn extract_strings_from_bytes(bytes: &[u8], out: &mut Vec<String>, max_strings: usize, min_len: usize) {
    if out.len() >= max_strings {
        return;
    }

    // 1. ASCII strings
    let mut cur = String::new();
    for &b in bytes {
        if (0x20..=0x7E).contains(&b) || b == b'\t' {
            cur.push(b as char);
        } else {
            if cur.len() >= min_len {
                out.push(cur.clone());
                if out.len() >= max_strings {
                    return;
                }
            }
            cur.clear();
        }
    }
    if cur.len() >= min_len && out.len() < max_strings {
        out.push(cur);
        if out.len() >= max_strings {
            return;
        }
    }

    // 2. UTF-16LE strings (scan with both even and odd alignment)
    for offset in 0..2 {
        let mut cur_u16 = String::new();
        let mut i = offset;
        while i + 1 < bytes.len() {
            let b0 = bytes[i];
            let b1 = bytes[i + 1];
            if b1 == 0 && ((0x20..=0x7E).contains(&b0) || b0 == b'\t') {
                cur_u16.push(b0 as char);
            } else {
                if cur_u16.len() >= min_len {
                    out.push(cur_u16.clone());
                    if out.len() >= max_strings {
                        return;
                    }
                }
                cur_u16.clear();
            }
            i += 2;
        }
        if cur_u16.len() >= min_len && out.len() < max_strings {
            out.push(cur_u16);
            if out.len() >= max_strings {
                return;
            }
        }
    }
}

fn extract_image_strings(path: &str) -> Vec<String> {
    use std::io::Read;
    let mut out = Vec::new();
    let Ok(f) = std::fs::File::open(path) else {
        return out;
    };
    let mut reader = f.take(8 * 1024 * 1024); // Read up to 8 MB
    let mut buf = Vec::new();
    if reader.read_to_end(&mut buf).is_ok() && !buf.is_empty() {
        extract_strings_from_bytes(&buf, &mut out, 25_000, 4);
    }
    out
}

/// Parses a Windows UTF-16LE double-NUL-terminated environment block (`KEY=VALUE\0...\0\0`).
fn parse_utf16_env_block(u16s: &[u16]) -> Vec<(String, String)> {
    let mut vars = Vec::new();
    let mut start = 0usize;
    while start < u16s.len() {
        let end = u16s[start..]
            .iter()
            .position(|&c| c == 0)
            .map(|rel| start + rel)
            .unwrap_or(u16s.len());
        if end == start {
            break; // Double-NUL terminator reached
        }
        let entry = String::from_utf16_lossy(&u16s[start..end]);
        // Skip hidden per-drive Windows entries like "=C:=C:\..." by searching for '=' after index 0
        if let Some(eq_rel) = entry.get(1..).and_then(|s| s.find('=')) {
            let eq = eq_rel + 1;
            let k = &entry[..eq];
            let v = &entry[eq + 1..];
            if !k.is_empty() {
                vars.push((k.to_string(), v.to_string()));
            }
        }
        start = end + 1;
    }
    vars.sort_by(|a, b| native::cmp_ignore_ascii_case(&a.0, &b.0));
    vars
}

/// Reads the real remote process environment variables from `PEB -> ProcessParameters -> Environment`.
/// Returns an empty list if the process is protected or memory access is denied.
fn query_process_environment(pid: u32) -> Vec<(String, String)> {
    if pid == std::process::id() {
        let mut v: Vec<(String, String)> = std::env::vars().collect();
        v.sort_by(|a, b| native::cmp_ignore_ascii_case(&a.0, &b.0));
        return v;
    }

    #[repr(C)]
    #[derive(Default)]
    struct ProcessBasicInformation {
        reserved1: *mut c_void,
        peb_base_address: *mut c_void,
        reserved2: [*mut c_void; 2],
        unique_process_id: usize,
        reserved3: *mut c_void,
    }

    type NtQueryInformationProcessFn =
        unsafe extern "system" fn(HANDLE, u32, *mut c_void, u32, *mut u32) -> i32;

    unsafe {
        let Ok(ntdll) = windows::Win32::System::LibraryLoader::GetModuleHandleA(windows::core::s!("ntdll.dll")) else {
            return Vec::new();
        };
        let Some(proc_addr) = windows::Win32::System::LibraryLoader::GetProcAddress(
            ntdll,
            windows::core::s!("NtQueryInformationProcess"),
        ) else {
            return Vec::new();
        };
        let nt_query: NtQueryInformationProcessFn = std::mem::transmute(proc_addr);

        let Ok(h) = OpenProcess(PROCESS_QUERY_INFORMATION | PROCESS_VM_READ, false, pid) else {
            return Vec::new();
        };

        let mut pbi = ProcessBasicInformation::default();
        let mut ret_len = 0u32;
        let status = nt_query(
            h,
            0, // ProcessBasicInformation
            &mut pbi as *mut _ as *mut c_void,
            std::mem::size_of::<ProcessBasicInformation>() as u32,
            &mut ret_len,
        );
        if status < 0 || pbi.peb_base_address.is_null() {
            let _ = CloseHandle(h);
            return Vec::new();
        }

        // On 64-bit Windows, PEB.ProcessParameters is at offset 0x20
        let peb_addr = pbi.peb_base_address as usize;
        let mut params_ptr: usize = 0;
        let mut bytes_read = 0usize;
        if ReadProcessMemory(
            h,
            (peb_addr + 0x20) as *const c_void,
            &mut params_ptr as *mut usize as *mut c_void,
            std::mem::size_of::<usize>(),
            &mut bytes_read,
        ) == 0
            || params_ptr == 0
        {
            let _ = CloseHandle(h);
            return Vec::new();
        }

        // In 64-bit RTL_USER_PROCESS_PARAMETERS:
        // - Environment pointer is at offset 0x80
        // - EnvironmentSize (Windows 7+) is at offset 0x3F0
        let mut env_ptr: usize = 0;
        if ReadProcessMemory(
            h,
            (params_ptr + 0x80) as *const c_void,
            &mut env_ptr as *mut usize as *mut c_void,
            std::mem::size_of::<usize>(),
            &mut bytes_read,
        ) == 0
            || env_ptr == 0
        {
            let _ = CloseHandle(h);
            return Vec::new();
        }

        let mut env_size: usize = 0;
        let _ = ReadProcessMemory(
            h,
            (params_ptr + 0x3F0) as *const c_void,
            &mut env_size as *mut usize as *mut c_void,
            std::mem::size_of::<usize>(),
            &mut bytes_read,
        );

        let max_bytes = 512 * 1024usize;
        let mut raw_u16: Vec<u16> = Vec::new();

        if env_size >= 4 && env_size <= max_bytes {
            let mut buf = vec![0u8; env_size];
            if ReadProcessMemory(
                h,
                env_ptr as *const c_void,
                buf.as_mut_ptr() as *mut c_void,
                buf.len(),
                &mut bytes_read,
            ) != 0
                && bytes_read >= 2
            {
                raw_u16 = buf[..bytes_read]
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|&c| u16::from_le_bytes(c))
                    .collect();
            }
        } else {
            // Fallback: read in 4 KB pages until double-NUL terminator or 256 KB cap
            let mut offset = 0usize;
            let mut page = [0u8; 4096];
            while offset < 256 * 1024 {
                let mut got = 0usize;
                if ReadProcessMemory(
                    h,
                    (env_ptr + offset) as *const c_void,
                    page.as_mut_ptr() as *mut c_void,
                    page.len(),
                    &mut got,
                ) == 0
                    || got < 2
                {
                    break;
                }
                let prev_len = raw_u16.len();
                for &c in page[..got].as_chunks::<2>().0 {
                    raw_u16.push(u16::from_le_bytes(c));
                }
                let check_from = prev_len.saturating_sub(1);
                if raw_u16[check_from..].windows(2).any(|w| w[0] == 0 && w[1] == 0) {
                    break;
                }
                offset += got;
            }
        }

        let _ = CloseHandle(h);
        parse_utf16_env_block(&raw_u16)
    }
}

fn extract_memory_strings(pid: u32) -> Vec<String> {
    let mut out = Vec::new();
    unsafe {
        let Ok(h) = OpenProcess(PROCESS_QUERY_INFORMATION | PROCESS_VM_READ, false, pid) else {
            return out;
        };

        let mut addr: usize = 0x10000;
        let mut mbi = MemoryBasicInformation::default();
        let mbi_sz = std::mem::size_of::<MemoryBasicInformation>();
        let mut chunk = vec![0u8; 64 * 1024];

        while addr < 0x7FFF_FFFF_0000 {
            let q = VirtualQueryEx(h, addr as *const c_void, &mut mbi, mbi_sz);
            if q == 0 || mbi.region_size == 0 {
                break;
            }

            let is_committed = mbi.state == 0x1000; // MEM_COMMIT
            let is_readable = (mbi.protect & 0x01) == 0 && (mbi.protect & 0x100) == 0; // Not NOACCESS, not GUARD

            if is_committed && is_readable {
                let mut reg_offset = 0usize;
                let reg_len = mbi.region_size.min(16 * 1024 * 1024); // Cap scan per region
                while reg_offset < reg_len && out.len() < 25_000 {
                    let to_read = chunk.len().min(reg_len - reg_offset);
                    let mut bytes_read = 0usize;
                    let ok = ReadProcessMemory(
                        h,
                        (addr + reg_offset) as *const c_void,
                        chunk.as_mut_ptr() as *mut c_void,
                        to_read,
                        &mut bytes_read,
                    );
                    if ok != 0 && bytes_read > 0 {
                        extract_strings_from_bytes(&chunk[..bytes_read], &mut out, 25_000, 4);
                    }
                    reg_offset += chunk.len();
                }
                if out.len() >= 25_000 {
                    break;
                }
            }

            let next_addr = (mbi.base_address as usize).saturating_add(mbi.region_size);
            if next_addr <= addr {
                break;
            }
            addr = next_addr;
        }

        let _ = CloseHandle(h);
    }
    out
}

struct FindHwndData {
    target_pid: u32,
    found_hwnd: HWND,
}

unsafe extern "system" fn enum_windows_cb(hwnd: HWND, lparam: LPARAM) -> windows::core::BOOL {
    unsafe {
        let data = &mut *(lparam.0 as *mut FindHwndData);
        let mut win_pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut win_pid));
        if win_pid == data.target_pid && IsWindowVisible(hwnd).as_bool() {
            data.found_hwnd = hwnd;
            return windows::core::BOOL(0);
        }
        windows::core::BOOL(1)
    }
}

fn bring_pid_to_front(pid: u32) -> bool {
    unsafe {
        let mut data = FindHwndData {
            target_pid: pid,
            found_hwnd: HWND::default(),
        };
        let _ = EnumWindows(
            Some(enum_windows_cb),
            LPARAM(&mut data as *mut FindHwndData as isize),
        );
        if !data.found_hwnd.is_invalid() && !data.found_hwnd.0.is_null() {
            let _ = ShowWindow(data.found_hwnd, SW_RESTORE);
            let _ = SetForegroundWindow(data.found_hwnd);
            true
        } else {
            false
        }
    }
}

// ============================================================================
// DllPropsWindow - Process Explorer style Module Properties window
// ============================================================================

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum DllPropTab {
    Image,
    VirusTotal,
    Strings,
    Sections,
}

#[derive(Clone, Debug, Default)]
pub struct PeSectionInfo {
    pub name: String,
    pub virtual_addr: u32,
    pub virtual_size: u32,
    pub raw_size: u32,
    pub characteristics: u32,
    pub permissions_str: String,
}

pub struct DllPropsWindow {
    pub open: bool,
    pub name: String,
    pub path: String,
    pub base_addr: usize,
    pub size_bytes: usize,
    pub tab: DllPropTab,
    pub icon_tex: Option<egui::TextureHandle>,

    // Image / VersionInfo
    pub file_desc: String,
    pub company_name: String,
    pub file_version: String,
    pub product_version: String,
    pub build_time: String,
    pub is_64bit: bool,
    pub is_signed: bool,
    pub verified_label: String,
    pub aslr_status: String,
    pub dep_status: String,
    pub cfg_status: String,
    pub sha256_hash: String,
    pub vt_status: String,

    // Strings
    pub strings_list: Vec<String>,
    pub strings_filter: String,
    pub strings_loaded: bool,

    // PE Sections
    pub sections: Vec<PeSectionInfo>,
}

impl DllPropsWindow {
    pub fn open_for(module: &crate::native::ProcessModule, ctx: &egui::Context) -> Self {
        let (desc, company, ver) = query_pe_version_info(&module.path, &module.name);
        let (build_time, is_64) = query_pe_header_info(&module.path);
        let (aslr, dep, cfg) = parse_pe_dll_mitigations(&module.path);
        let is_signed = crate::native::verify_file_signature(&module.path);
        let verified_label = if is_signed {
            if !company.is_empty() {
                format!("(Verificado) {company}")
            } else {
                "(Verificado)".to_string()
            }
        } else if !company.is_empty() {
            format!("{company} (Não verificado)")
        } else {
            "Não verificado".to_string()
        };

        let sha256_hash = crate::virustotal::sha256_file(&module.path).unwrap_or_else(|| "n/d".to_string());
        let sections = parse_pe_sections(&module.path);

        let icon_tex = if !module.path.is_empty() {
            crate::native::extract_icon_rgba(&module.path).map(|(w, h, rgba)| {
                let img = egui::ColorImage::from_rgba_unmultiplied([w, h], &rgba);
                ctx.load_texture(
                    format!("dll_ico_{}", module.name),
                    img,
                    egui::TextureOptions::LINEAR,
                )
            })
        } else {
            None
        };

        Self {
            open: true,
            name: module.name.clone(),
            path: module.path.clone(),
            base_addr: module.base_addr,
            size_bytes: module.size_bytes as usize,
            tab: DllPropTab::Image,
            icon_tex,
            file_desc: desc,
            company_name: company,
            file_version: ver.clone(),
            product_version: ver,
            build_time,
            is_64bit: is_64,
            is_signed,
            verified_label,
            aslr_status: aslr,
            dep_status: dep,
            cfg_status: cfg,
            sha256_hash,
            vt_status: "Não consultado".to_string(),
            strings_list: Vec::new(),
            strings_filter: String::new(),
            strings_loaded: false,
            sections,
        }
    }

    pub fn ui(
        &mut self,
        ctx: &egui::Context,
        vt: &mut crate::virustotal::VtScanner,
        toast: &mut Option<String>,
    ) {
        if !self.open {
            return;
        }

        if vt.is_active() && !self.path.is_empty() {
            vt.enqueue_path(&self.path);
            if let Some(res) = vt.get_result(&self.path) {
                self.vt_status = res.display_text();
            }
        } else if !vt.is_active() {
            self.vt_status = "Desabilitado (ative em Configurações)".to_string();
        }

        let mut open_flag = self.open;
        let mut close_clicked = false;
        let title = if self.base_addr > 0 {
            format!("{}:0x{:08X} Propriedades do Módulo", self.name, self.base_addr)
        } else {
            format!("{} Propriedades do Módulo", self.name)
        };

        egui::Window::new(title)
            .open(&mut open_flag)
            .collapsible(false)
            .resizable(false)
            .fixed_size([590.0, 620.0])
            .show(ctx, |ui| {
                ui.set_min_size(egui::vec2(574.0, 590.0));
                ui.set_max_size(egui::vec2(574.0, 590.0));

                let tabs = [
                    (DllPropTab::Image, "Imagem"),
                    (DllPropTab::VirusTotal, "VirusTotal"),
                    (DllPropTab::Strings, "Strings"),
                    (DllPropTab::Sections, "Seções PE"),
                ];

                ui.horizontal(|ui| {
                    for (t, label) in tabs {
                        let is_sel = self.tab == t;
                        let resp = ui.selectable_label(is_sel, label);
                        if resp.clicked() {
                            self.tab = t;
                        }
                    }
                });
                ui.separator();

                egui::ScrollArea::vertical()
                    .id_salt("dll_props_body_scroll")
                    .max_height(500.0)
                    .show(ui, |ui| match self.tab {
                        DllPropTab::Image => self.ui_image_tab(ui, toast),
                        DllPropTab::VirusTotal => self.ui_virustotal_tab(ui, vt),
                        DllPropTab::Strings => self.ui_strings_tab(ui),
                        DllPropTab::Sections => self.ui_sections_tab(ui),
                    });

                ui.add_space(8.0);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if procexp_action_btn(ui, "Fechar", 80.0).clicked() {
                        close_clicked = true;
                    }
                });
            });

        if !open_flag || close_clicked {
            self.open = false;
        }
    }

    fn ui_image_tab(&mut self, ui: &mut egui::Ui, toast: &mut Option<String>) {
        group_box(ui, &self.name, |ui| {
            ui.horizontal(|ui| {
                if let Some(tex) = &self.icon_tex {
                    let (r, _) = ui.allocate_exact_size(egui::vec2(32.0, 32.0), Sense::hover());
                    ui.painter().image(
                        tex.id(),
                        r,
                        Rect::from_min_max(Pos2::new(0.0, 0.0), Pos2::new(1.0, 1.0)),
                        Color32::WHITE,
                    );
                } else {
                    ui.add_space(32.0);
                }
                ui.add_space(8.0);
                ui.vertical(|ui| {
                    ui.label(egui::RichText::new(&self.file_desc).size(13.0).strong());
                    ui.label(egui::RichText::new(&self.verified_label).size(12.5));
                });
            });

            ui.add_space(4.0);
            kv_row(ui, "Versão:", &self.file_version, 100.0);
            if !self.product_version.is_empty() && self.product_version != self.file_version {
                kv_row(ui, "Versão Produto:", &self.product_version, 100.0);
            }
            kv_row(ui, "Empresa:", &self.company_name, 100.0);
            kv_row(ui, "Compilação:", &self.build_time, 100.0);

            ui.add_space(4.0);
            ui.label(egui::RichText::new("Caminho no disco:").size(12.0));
            ui.horizontal(|ui| {
                let w = (ui.available_width() - 82.0).max(120.0);
                let mut p = self.path.clone();
                ui.add_sized([w, 22.0], egui::TextEdit::singleline(&mut p));
                if procexp_action_btn(ui, "Explorar", 72.0).clicked() && !self.path.is_empty() {
                    crate::native::open_location(&self.path);
                }
            });

            if self.base_addr > 0 {
                ui.label(egui::RichText::new("Endereço Base na memória:").size(12.0));
                ui.horizontal(|ui| {
                    let w = (ui.available_width() - 82.0).max(120.0);
                    let mut b = format!("0x{:016X}", self.base_addr);
                    ui.add_sized([w, 22.0], egui::TextEdit::singleline(&mut b));
                    if procexp_action_btn(ui, "Copiar", 72.0).clicked() {
                        ui.ctx().copy_text(b);
                        *toast = Some("Endereço base copiado!".into());
                    }
                });
            }

            ui.label(egui::RichText::new("Tamanho mapeado:").size(12.0));
            let sz_str = if self.size_bytes >= 1024 * 1024 {
                format!(
                    "{} bytes ({:.2} MB)",
                    fmt_thousands(self.size_bytes as u64),
                    self.size_bytes as f64 / 1_048_576.0
                )
            } else {
                format!(
                    "{} bytes ({:.0} KB)",
                    fmt_thousands(self.size_bytes as u64),
                    self.size_bytes as f64 / 1024.0
                )
            };
            ui.label(egui::RichText::new(sz_str).size(12.0));
        });

        ui.add_space(6.0);

        group_box(ui, "Segurança e Integridade do Módulo", |ui| {
            kv_row(
                ui,
                "Arquitetura:",
                if self.is_64bit { "64 bits (x64)" } else { "32 bits (x86)" },
                120.0,
            );
            kv_row(ui, "DEP:", &self.dep_status, 120.0);
            kv_row(ui, "ASLR:", &self.aslr_status, 120.0);
            kv_row(ui, "Control Flow Guard:", &self.cfg_status, 120.0);
            kv_row(
                ui,
                "Assinatura Digital:",
                if self.is_signed {
                    "Válida (Authenticode)"
                } else {
                    "Não assinada / Auto-assinada"
                },
                120.0,
            );
            ui.add_space(2.0);
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new("Hash SHA-256:").size(12.0));
                let w = (ui.available_width() - 82.0).max(120.0);
                let mut h = self.sha256_hash.clone();
                ui.add_sized([w, 20.0], egui::TextEdit::singleline(&mut h));
                if procexp_action_btn(ui, "Copiar", 72.0).clicked() && !self.sha256_hash.is_empty() {
                    ui.ctx().copy_text(self.sha256_hash.clone());
                    *toast = Some("Hash SHA-256 copiado!".into());
                }
            });
        });

        ui.add_space(6.0);
        ui.horizontal(|ui| {
            if procexp_action_btn(ui, "Verificar Assinatura", 140.0).clicked() && !self.path.is_empty() {
                self.is_signed = crate::native::verify_file_signature(&self.path);
                self.verified_label = if self.is_signed {
                    if !self.company_name.is_empty() {
                        format!("(Verificado) {}", self.company_name)
                    } else {
                        "(Verificado)".to_string()
                    }
                } else {
                    "Não verificado".to_string()
                };
                *toast = Some(
                    if self.is_signed {
                        "Assinatura digital válida!"
                    } else {
                        "Arquivo não possui assinatura digital válida."
                    }
                    .into(),
                );
            }
            if procexp_action_btn(ui, "Pesquisar Online", 130.0).clicked() {
                native::search_online(&self.name);
            }
        });
    }

    fn ui_virustotal_tab(&self, ui: &mut egui::Ui, vt: &crate::virustotal::VtScanner) {
        group_box(ui, "VirusTotal Scan", |ui| {
            kv_row(ui, "Arquivo:", &self.name, 120.0);
            kv_row(ui, "Hash SHA-256:", &self.sha256_hash, 120.0);
            ui.add_space(6.0);

            let vt_low = self.vt_status.to_lowercase();
            let (vt_color, vt_icon) = if self.vt_status.starts_with("0/") || vt_low.contains("limpo") {
                (theme::success_color(), "🛡")
            } else if vt_low.contains("ameaça") || vt_low.contains("detectado") || vt_low.contains("malicioso") {
                (Color32::from_rgb(0xff, 0x6b, 0x6b), "⚠")
            } else {
                (theme::text_dim(), "🔍")
            };

            ui.horizontal(|ui| {
                ui.label(egui::RichText::new("Status VT:").strong().size(12.5));
                ui.label(
                    egui::RichText::new(format!("{vt_icon}  {}", self.vt_status))
                        .color(vt_color)
                        .strong()
                        .size(12.5),
                );
            });

            if !self.sha256_hash.is_empty() && self.sha256_hash != "n/d" {
                ui.add_space(8.0);
                if procexp_action_btn(ui, "Ver Análise Completa no VirusTotal", 240.0).clicked() {
                    let url = format!("https://www.virustotal.com/gui/file/{}", self.sha256_hash);
                    let _ = native::run_command(&url);
                }
            }
        });

        if !vt.is_active() {
            ui.add_space(12.0);
            ui.label(
                egui::RichText::new(
                    "Dica: Para habilitar a consulta automática no VirusTotal, adicione sua chave de API gratuita na aba Configurações.",
                )
                .color(theme::text_dim())
                .size(11.5),
            );
        }
    }

    fn ui_strings_tab(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.label("Filtro:");
            ui.add(
                egui::TextEdit::singleline(&mut self.strings_filter)
                    .hint_text("Filtrar strings...")
                    .desired_width(200.0),
            );
            ui.add_space(4.0);
            if procexp_action_btn(ui, "Atualizar", 72.0).clicked() {
                self.strings_loaded = false;
            }
            ui.label(
                egui::RichText::new(format!("({} strings)", self.strings_list.len()))
                    .size(11.5)
                    .color(theme::text_dim()),
            );
        });
        ui.separator();

        if !self.strings_loaded {
            self.strings_list = extract_image_strings(&self.path);
            self.strings_loaded = true;
        }

        if self.strings_list.is_empty() {
            ui.add_space(30.0);
            ui.vertical_centered(|ui| {
                ui.label(
                    egui::RichText::new("Nenhuma string encontrada ou arquivo indisponível.")
                        .color(theme::text_dim()),
                );
            });
            return;
        }

        let q = self.strings_filter.trim().to_lowercase();
        let font = FontId::monospace(11.0);

        egui::ScrollArea::vertical()
            .id_salt("dll_strings_scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let filtered: Vec<&String> = self
                    .strings_list
                    .iter()
                    .filter(|s| q.is_empty() || s.to_lowercase().contains(&q))
                    .collect();

                ui.label(
                    egui::RichText::new(format!("Exibindo {} strings filtradas", filtered.len()))
                        .size(11.0)
                        .color(theme::text_dim()),
                );
                ui.add_space(4.0);

                for s in filtered.iter().take(2000) {
                    let row_resp =
                        ui.selectable_label(false, egui::RichText::new(*s).font(font.clone()));
                    if row_resp.clicked() {
                        ui.ctx().copy_text(s.to_string());
                    }
                }
            });
    }

    fn ui_sections_tab(&self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.label(
                egui::RichText::new(format!("Seções PE Encontradas: {}", self.sections.len()))
                    .strong()
                    .size(12.5),
            );
        });
        ui.separator();

        if self.sections.is_empty() {
            ui.add_space(30.0);
            ui.vertical_centered(|ui| {
                ui.label(
                    egui::RichText::new("Nenhuma seção PE legível no cabeçalho deste arquivo.")
                        .color(theme::text_dim()),
                );
            });
            return;
        }

        let font = FontId::monospace(11.5);
        egui::ScrollArea::vertical()
            .id_salt("dll_sections_scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                egui::Grid::new("dll_sections_grid")
                    .striped(true)
                    .min_col_width(70.0)
                    .max_col_width(240.0)
                    .show(ui, |ui| {
                        ui.label(egui::RichText::new("Seção").strong());
                        ui.label(egui::RichText::new("Endereço RVA").strong());
                        ui.label(egui::RichText::new("Tamanho Virtual").strong());
                        ui.label(egui::RichText::new("Tamanho no Disco").strong());
                        ui.label(egui::RichText::new("Características").strong());
                        ui.end_row();

                        for sec in &self.sections {
                            let sec_col = match sec.name.as_str() {
                                ".text" => Color32::from_rgb(0x40, 0xaa, 0xff),
                                ".rdata" => Color32::from_rgb(0x50, 0xc8, 0x78),
                                ".data" => Color32::from_rgb(0xff, 0xa5, 0x00),
                                ".reloc" => Color32::from_rgb(0xbb, 0x66, 0xff),
                                _ => theme::text_color(),
                            };
                            ui.label(
                                egui::RichText::new(&sec.name)
                                    .color(sec_col)
                                    .font(font.clone()),
                            );
                            ui.label(
                                egui::RichText::new(format!("0x{:08X}", sec.virtual_addr))
                                    .font(font.clone()),
                            );
                            ui.label(egui::RichText::new(fmt_kb(sec.virtual_size)).font(font.clone()));
                            ui.label(egui::RichText::new(fmt_kb(sec.raw_size)).font(font.clone()));
                            ui.label(
                                egui::RichText::new(&sec.permissions_str).font(font.clone()),
                            )
                            .on_hover_text(format!("Características PE: 0x{:08X}", sec.characteristics));
                            ui.end_row();
                        }
                    });
            });
    }
}

fn fmt_kb(bytes: u32) -> String {
    let kb = bytes as f32 / 1024.0;
    if kb >= 1024.0 {
        format!("{:.1} MB", kb / 1024.0)
    } else {
        format!("{:.0} KB", kb)
    }
}

pub fn parse_pe_sections(path: &str) -> Vec<PeSectionInfo> {
    use std::io::Read;
    let mut sections = Vec::new();
    let Ok(mut f) = std::fs::File::open(path) else {
        return sections;
    };
    let mut buf = vec![0u8; 4096];
    let Ok(n) = f.read(&mut buf) else {
        return sections;
    };
    if n < 64 || &buf[0..2] != b"MZ" {
        return sections;
    }
    let e_lfanew = u32::from_le_bytes([buf[60], buf[61], buf[62], buf[63]]) as usize;
    if e_lfanew + 24 > n || &buf[e_lfanew..e_lfanew + 4] != b"PE\0\0" {
        return sections;
    }
    let num_sections = u16::from_le_bytes([buf[e_lfanew + 6], buf[e_lfanew + 7]]) as usize;
    let size_of_opt_hdr = u16::from_le_bytes([buf[e_lfanew + 20], buf[e_lfanew + 21]]) as usize;
    let mut sec_offset = e_lfanew + 24 + size_of_opt_hdr;

    for _ in 0..num_sections {
        if sec_offset + 40 > n {
            break;
        }
        let raw_name = &buf[sec_offset..sec_offset + 8];
        let end = raw_name.iter().position(|&b| b == 0).unwrap_or(8);
        let name = String::from_utf8_lossy(&raw_name[..end]).trim().to_string();

        let virt_size = u32::from_le_bytes([
            buf[sec_offset + 8],
            buf[sec_offset + 9],
            buf[sec_offset + 10],
            buf[sec_offset + 11],
        ]);
        let virt_addr = u32::from_le_bytes([
            buf[sec_offset + 12],
            buf[sec_offset + 13],
            buf[sec_offset + 14],
            buf[sec_offset + 15],
        ]);
        let raw_size = u32::from_le_bytes([
            buf[sec_offset + 16],
            buf[sec_offset + 17],
            buf[sec_offset + 18],
            buf[sec_offset + 19],
        ]);
        let chars = u32::from_le_bytes([
            buf[sec_offset + 36],
            buf[sec_offset + 37],
            buf[sec_offset + 38],
            buf[sec_offset + 39],
        ]);

        let mut perms = Vec::new();
        if (chars & 0x20000000) != 0 { perms.push("Executável"); }
        if (chars & 0x40000000) != 0 { perms.push("Leitura"); }
        if (chars & 0x80000000) != 0 { perms.push("Gravação"); }
        if (chars & 0x00000020) != 0 { perms.push("Código"); }
        if (chars & 0x00000040) != 0 { perms.push("Dados"); }
        let perms_str = if perms.is_empty() { "-".to_string() } else { perms.join(" | ") };

        sections.push(PeSectionInfo {
            name,
            virtual_addr: virt_addr,
            virtual_size: virt_size,
            raw_size,
            characteristics: chars,
            permissions_str: perms_str,
        });

        sec_offset += 40;
    }

    sections
}

fn parse_pe_dll_mitigations(path: &str) -> (String, String, String) {
    use std::io::Read;
    let Ok(mut f) = std::fs::File::open(path) else {
        return ("n/a".into(), "n/a".into(), "n/a".into());
    };
    let mut buf = vec![0u8; 1024];
    let Ok(n) = f.read(&mut buf) else {
        return ("n/a".into(), "n/a".into(), "n/a".into());
    };
    if n < 64 || &buf[0..2] != b"MZ" {
        return ("n/a".into(), "n/a".into(), "n/a".into());
    }
    let e_lfanew = u32::from_le_bytes([buf[60], buf[61], buf[62], buf[63]]) as usize;
    if e_lfanew + 24 > n || &buf[e_lfanew..e_lfanew + 4] != b"PE\0\0" {
        return ("n/a".into(), "n/a".into(), "n/a".into());
    }
    let opt_hdr_offset = e_lfanew + 24;
    let dll_chars_offset = opt_hdr_offset + 70;
    if dll_chars_offset + 2 <= n {
        let chars = u16::from_le_bytes([buf[dll_chars_offset], buf[dll_chars_offset + 1]]);
        let aslr = if (chars & 0x0040) != 0 {
            if (chars & 0x0020) != 0 {
                "Habilitado (High Entropy 64-bit)".to_string()
            } else {
                "Habilitado (Dinâmico)".to_string()
            }
        } else {
            "Desabilitado".to_string()
        };
        let dep = if (chars & 0x0100) != 0 {
            "Habilitado (NX Compatível)".to_string()
        } else {
            "Desabilitado".to_string()
        };
        let cfg = if (chars & 0x4000) != 0 {
            "Habilitado (CFG)".to_string()
        } else {
            "Desabilitado".to_string()
        };
        (aslr, dep, cfg)
    } else {
        ("Habilitado".into(), "Habilitado".into(), "Desabilitado".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_fmt_duration_100ns() {
        assert_eq!(fmt_duration_100ns(0), "0:00:00.000");
        // 1 hour, 2 minutes, 3 seconds, 456 ms = 3723.456s
        let ticks = (3723 * 1000 + 456) * 10_000;
        assert_eq!(fmt_duration_100ns(ticks), "1:02:03.456");
    }

    #[test]
    fn test_extract_strings_from_bytes_ascii_and_utf16() {
        let mut data = Vec::new();
        data.extend_from_slice(b"\x00\x01HelloWorld123\x00\x02ab\x00\x00");
        for ch in "WideTest".encode_utf16() {
            data.extend_from_slice(&ch.to_le_bytes());
        }
        data.extend_from_slice(&[0, 0]);
        let mut out = Vec::new();
        extract_strings_from_bytes(&data, &mut out, 100, 4);
        assert!(out.iter().any(|s| s == "HelloWorld123"));
        assert!(out.iter().any(|s| s == "WideTest"));
        assert!(!out.iter().any(|s| s == "ab"));
    }

    #[test]
    fn test_parse_utf16_env_block() {
        let mut block: Vec<u16> = Vec::new();
        for entry in ["=C:=C:\\Windows", "PATH=C:\\Windows;C:\\Tools", "ALPHA=1=2"] {
            block.extend(entry.encode_utf16());
            block.push(0);
        }
        block.push(0);
        let parsed = parse_utf16_env_block(&block);
        assert_eq!(parsed.len(), 3);
        assert_eq!(parsed[0], ("=C:".to_string(), "C:\\Windows".to_string()));
        assert_eq!(parsed[1], ("ALPHA".to_string(), "1=2".to_string()));
        assert_eq!(parsed[2], ("PATH".to_string(), "C:\\Windows;C:\\Tools".to_string()));
    }
}
