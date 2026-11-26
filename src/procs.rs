use crate::gpu::Gpu;
use crate::native;
use crate::tabs::page_header;
use crate::theme::{self, BtnKind};
use eframe::egui::{self, Align2, Color32, FontId, Pos2, Rect, Sense, Stroke};
use std::collections::{HashMap, HashSet, VecDeque};
use windows::Win32::System::Threading::*;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum LowerPaneMode {
    None,
    Modules,
    Handles,
}

pub fn draw_mini_sparkline(
    painter: &egui::Painter,
    rect: Rect,
    history: &std::collections::VecDeque<f32>,
    color: Color32,
    min_max: f32,
) {
    if history.is_empty() {
        return;
    }
    let n = history.len();
    let step_x = rect.width() / (n.saturating_sub(1).max(1) as f32);
    let mut points: Vec<Pos2> = Vec::with_capacity(n);
    let mut max_val = min_max;
    for &v in history {
        if v > max_val {
            max_val = v;
        }
    }

    for (idx, &val) in history.iter().enumerate() {
        let x = rect.left() + (idx as f32) * step_x;
        let frac = (val / max_val).clamp(0.0, 1.0);
        let y = rect.bottom() - frac * (rect.height() - 3.0) - 1.5;
        points.push(Pos2::new(x, y));
    }

    if points.len() >= 2 {
        let fill = color.linear_multiply(0.20);
        let mut mesh = egui::Mesh::default();
        for pair in points.windows(2) {
            let (a, b) = (pair[0], pair[1]);
            let idx = mesh.vertices.len() as u32;
            mesh.colored_vertex(a, fill);
            mesh.colored_vertex(b, fill);
            mesh.colored_vertex(Pos2::new(b.x, rect.bottom()), fill);
            mesh.colored_vertex(Pos2::new(a.x, rect.bottom()), fill);
            mesh.add_triangle(idx, idx + 1, idx + 2);
            mesh.add_triangle(idx, idx + 2, idx + 3);
        }
        painter.add(egui::Shape::mesh(mesh));
    }

    for pair in points.windows(2) {
        painter.line_segment([pair[0], pair[1]], Stroke::new(1.2, color));
    }

    painter.line_segment(
        [Pos2::new(rect.left(), rect.bottom()), Pos2::new(rect.right(), rect.bottom())],
        Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 30)),
    );
}

#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub enum MetricDisplay {
    #[default]
    Percentage,
    Value,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ProcCategory {
    User,    // Sky blue / cyan (user interactive applications)
    Service, // Pink / magenta (svchost, services)
    System,  // Purple / violet (System, smss, csrss, lsass)
    Uwp,     // Teal / mint (Windows Store / UWP apps)
    Normal,
}

pub fn classify_proc(exe: &str, path: &str, pid: u32, is_service: bool) -> ProcCategory {
    let e = exe.to_lowercase();
    let p = path.to_lowercase();

    // 1. System / Protected / Kernel
    if pid <= 4
        || e == "system"
        || e == "registry"
        || e == "smss.exe"
        || e == "csrss.exe"
        || e == "wininit.exe"
        || e == "lsass.exe"
        || e == "winlogon.exe"
        || e == "fontdrvhost.exe"
        || e == "dwm.exe"
    {
        return ProcCategory::System;
    }

    // 2. Services
    if is_service
        || e == "svchost.exe"
        || e == "services.exe"
        || e == "spoolsv.exe"
        || e == "msmpeng.exe"
        || e == "sihost.exe"
        || e == "taskhostw.exe"
        || p.contains(r"\windows\system32\svchost.exe")
    {
        return ProcCategory::Service;
    }

    // 3. UWP / Windows Store Apps
    if p.contains("windowsapps")
        || e == "applicationframehost.exe"
        || e == "searchhost.exe"
        || e == "startmenuexperiencehost.exe"
        || e == "shellexperiencehost.exe"
        || e == "textinputhost.exe"
        || e == "lockapp.exe"
    {
        return ProcCategory::Uwp;
    }

    // 4. User Interactive Applications
    if p.contains(r"\users\")
        || p.contains(r"\program files")
        || p.contains(r"\program files (x86)")
        || p.contains(r"\appdata\")
        || e == "explorer.exe"
        || e == "taskmgr_rs.exe"
        || e == "cmd.exe"
        || e == "powershell.exe"
        || e == "pwsh.exe"
    {
        return ProcCategory::User;
    }

    ProcCategory::Normal
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ProcessSection {
    Apps,       // Aplicativos
    Background, // Processos em segundo plano
    Windows,    // Processos do Windows
}

pub fn classify_group_section(
    g: &Group,
    visible_pids: &HashSet<u32>,
    service_pids: &HashSet<u32>,
) -> ProcessSection {
    let has_visible_window = g.procs.iter().any(|p| visible_pids.contains(&p.pid));
    let exe_lower = g.exe.to_lowercase();
    let first_path_lower = g.procs.first().map(|p| p.path.to_lowercase()).unwrap_or_default();
    let is_service = g.procs.iter().any(|p| service_pids.contains(&p.pid));

    // Known interactive user desktop applications even if minimized to tray
    let is_known_app = exe_lower == "brave.exe"
        || exe_lower == "chrome.exe"
        || exe_lower == "msedge.exe"
        || exe_lower == "firefox.exe"
        || exe_lower == "code.exe"
        || exe_lower == "antigravity.exe"
        || exe_lower == "taskmgr_rs.exe"
        || exe_lower == "taskmgr.exe"
        || exe_lower == "windowsterminal.exe"
        || exe_lower == "discord.exe"
        || exe_lower == "spotify.exe"
        || exe_lower == "steam.exe"
        || exe_lower == "whatsapp.exe"
        || exe_lower == "telegram.exe"
        || exe_lower == "slack.exe"
        || exe_lower == "teams.exe"
        || exe_lower == "notepad.exe"
        || exe_lower == "calc.exe";

    if has_visible_window || (is_known_app && !is_service) {
        return ProcessSection::Apps;
    }

    // Windows Core System Processes and System Services
    let is_windows_core = exe_lower == "system"
        || exe_lower == "registry"
        || exe_lower == "smss.exe"
        || exe_lower == "csrss.exe"
        || exe_lower == "wininit.exe"
        || exe_lower == "services.exe"
        || exe_lower == "lsass.exe"
        || exe_lower == "winlogon.exe"
        || exe_lower == "dwm.exe"
        || exe_lower == "fontdrvhost.exe"
        || exe_lower == "sihost.exe"
        || exe_lower == "taskhostw.exe"
        || exe_lower == "audiodg.exe"
        || exe_lower == "spoolsv.exe"
        || exe_lower == "explorer.exe"
        || exe_lower == "ctfmon.exe"
        || exe_lower == "conhost.exe"
        || exe_lower == "securityhealthservice.exe"
        || exe_lower == "runtimebroker.exe"
        || exe_lower == "shellexperiencehost.exe"
        || exe_lower == "startmenuexperiencehost.exe"
        || exe_lower == "searchhost.exe"
        || g.procs.iter().any(|p| p.pid <= 4);

    let is_windows_service = (is_service || exe_lower == "svchost.exe")
        && (first_path_lower.contains(r"\windows\system32") || first_path_lower.contains(r"\windows\"));

    if is_windows_core || is_windows_service {
        return ProcessSection::Windows;
    }

    ProcessSection::Background
}

#[derive(Clone, Default)]
pub struct Proc {
    pub pid: u32,
    pub ppid: u32,
    pub exe: String,
    pub cmd: String,
    pub path: String,
    pub cpu: f32,
    pub mem: u64,
    pub disk: f32, // MB/s
    pub disk_read: f32,
    pub disk_write: f32,
    pub net: f32,  // Mbps
    pub gpu: f32,
    pub gpu_mem: u64,
    pub threads: u32,
    pub handles: u32,
    pub page_faults: u32,
    pub start_time: u64,
}

#[derive(Clone, Default)]
pub struct Group {
    exe: String,
    name: String,
    procs: Vec<Proc>,
    cpu: f32,
    mem: u64,
    disk: f32,
    disk_read: f32,
    disk_write: f32,
    net: f32,  // Mbps
    gpu: f32,
    gpu_mem: u64,
    threads: u32,
    handles: u32,
    page_faults: u32,
}

#[derive(Clone, PartialEq, Eq)]
enum Sel {
    Group(String),
    Pid(u32),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Key {
    Name,
    Exe,
    Pid,
    Cmd,
    Cpu,
    Mem,
    Disk,
    Net,
    Gpu,
    Vt,
}

enum Action {
    Select(Sel),
    Toggle(String),
    ToggleTree(u32),
    Kill(Vec<u32>),
    KillTree(u32),
    Suspend(u32),
    Resume(u32),
    Dump(u32, String),
    DumpFull(u32, String),
    Restart(u32, String, String),
    ExportCsv,
    Eco(Vec<u32>),
    SetPriority(Vec<u32>, PROCESS_CREATION_FLAGS, &'static str),
    SetIoPriority(Vec<u32>, u32, &'static str),
    SetMemoryPriority(Vec<u32>, u32, &'static str),
    SetAffinity(Vec<u32>, usize, &'static str),
    Open(String),
    Props(u32),
    SearchOnline(String),
    JumpDetails(u32),
}

pub struct ProcState {
    groups: Vec<Group>,
    expanded: HashSet<String>,
    sel: Option<Sel>,
    sort: Key,
    desc: bool,
    total_cpu: f32,
    total_mem_pct: f32,
    total_disk: f32,
    pub disk_active_pct: f32,
    pub net_total_mbps: f32,
    total_gpu: f32,
    total_gpu_mem: u64,
    total_mem: u64,
    efficient: HashSet<u32>,
    icons: HashMap<String, Option<egui::TextureHandle>>,
    generic_icon: Option<egui::TextureHandle>,
    pub col_widths: [f32; 10],
    pub w_name: f32,
    pub w_exe: f32,
    pub w_pid: f32,
    pub w_cmd: f32,
    pub w_vt: f32,
    pub w_cpu: f32,
    pub w_mem: f32,
    pub w_disk: f32,
    pub w_net: f32,
    pub w_gpu: f32,
    pub mem_display: MetricDisplay,
    pub disk_display: MetricDisplay,
    pub net_display: MetricDisplay,
    pub gpu_display: MetricDisplay,
    pub procexp_colors: bool,
    pub jump_to_pid: Option<u32>,
    pub open_props_pid: Option<u32>,
    pub open_dll_props: Option<native::ProcessModule>,
    service_pids: HashSet<u32>,
    last_svc_refresh: Option<std::time::Instant>,
    visible_pids: HashSet<u32>,
    last_visible_refresh: Option<std::time::Instant>,
    prev_other_io: HashMap<u32, u64>,
    pub section_apps_expanded: bool,
    pub section_bg_expanded: bool,
    pub section_win_expanded: bool,
    last_avail_w: f32,
    last_ncols: usize,

    // Professional Process Manager additions:
    pub tree_mode: bool,
    pub tree_collapsed: HashSet<u32>,
    pub suspended_pids: HashSet<u32>,
    pub lower_pane_mode: LowerPaneMode,
    pub show_modules_pane: bool,
    pub modules_pane_h: f32,
    pub table_scroll_x: f32,
    pub selected_proc_modules: Vec<native::ProcessModule>,
    pub last_module_fetch_pid: Option<u32>,
    pub module_sort_col: usize,
    pub module_sort_desc: bool,
    pub selected_proc_handles: Vec<native::ProcessHandleItem>,
    pub last_handle_fetch_pid: Option<u32>,
    pub find_handle_dialog_open: bool,
    pub find_handle_query: String,
    pub find_unified_results: Vec<native::UnifiedSearchResult>,
    pub all_raw_procs: Vec<Proc>,
    pub show_column_charts: bool,
    pub lower_pane_filter: String,
    pub show_disk_breakdown: bool,
    pub show_handles_col: bool,
    pub show_page_faults_col: bool,
    pub enable_high_usage_watchdog: bool,
    pub sustained_high_usage: HashMap<u32, std::time::Instant>,
    pub cached_thread_counts: HashMap<u32, u32>,
    pub last_thread_counts_refresh: Option<std::time::Instant>,
    pub proc_histories: HashMap<u32, [VecDeque<f32>; 5]>,
    pub group_histories: HashMap<String, [VecDeque<f32>; 5]>,
    pub initialized_pids: bool,
    pub known_pids: HashSet<u32>,
    pub new_pids: HashMap<u32, std::time::Instant>,
    pub dead_procs: HashMap<u32, (Proc, std::time::Instant)>,
}

impl Default for ProcState {
    fn default() -> Self {
        Self {
            groups: vec![],
            expanded: HashSet::new(),
            sel: None,
            sort: Key::Mem,
            desc: true,
            total_cpu: 0.0,
            total_mem_pct: 0.0,
            total_disk: 0.0,
            disk_active_pct: 0.0,
            net_total_mbps: 0.0,
            total_gpu: 0.0,
            total_gpu_mem: 0,
            total_mem: 1,
            efficient: HashSet::new(),
            icons: HashMap::new(),
            generic_icon: None,
            w_name: 220.0,
            w_exe: 115.0,
            w_pid: 56.0,
            w_cmd: 240.0,
            w_vt: 112.0,
            w_cpu: 76.0,
            w_mem: 86.0,
            w_disk: 78.0,
            w_net: 76.0,
            w_gpu: 76.0,
            // Column widths: [0: Nome, 1: Exe, 2: PID, 3: Cmd, 4: VirusTotal (when on) or CPU, ...]
            col_widths: [220.0, 115.0, 56.0, 240.0, 112.0, 76.0, 86.0, 78.0, 76.0, 76.0],
            mem_display: MetricDisplay::Percentage,
            disk_display: MetricDisplay::Percentage,
            net_display: MetricDisplay::Percentage,
            gpu_display: MetricDisplay::Percentage,
            procexp_colors: true,
            jump_to_pid: None,
            open_props_pid: None,
            open_dll_props: None,
            service_pids: HashSet::new(),
            last_svc_refresh: None,
            visible_pids: HashSet::new(),
            last_visible_refresh: None,
            prev_other_io: HashMap::new(),
            section_apps_expanded: true,
            section_bg_expanded: true,
            section_win_expanded: true,
            last_avail_w: 0.0,
            last_ncols: 0,

            tree_mode: false,
            tree_collapsed: HashSet::new(),
            suspended_pids: HashSet::new(),
            lower_pane_mode: LowerPaneMode::None,
            show_modules_pane: false,
            modules_pane_h: 220.0,
            table_scroll_x: 0.0,
            selected_proc_modules: Vec::new(),
            last_module_fetch_pid: None,
            module_sort_col: 0,
            module_sort_desc: false,
            selected_proc_handles: Vec::new(),
            last_handle_fetch_pid: None,
            find_handle_dialog_open: false,
            find_handle_query: String::new(),
            find_unified_results: Vec::new(),
            all_raw_procs: Vec::new(),
            show_column_charts: true,
            lower_pane_filter: String::new(),
            show_disk_breakdown: false,
            show_handles_col: false,
            show_page_faults_col: false,
            enable_high_usage_watchdog: true,
            sustained_high_usage: HashMap::new(),
            cached_thread_counts: HashMap::new(),
            last_thread_counts_refresh: None,
            proc_histories: HashMap::new(),
            group_histories: HashMap::new(),
            initialized_pids: false,
            known_pids: HashSet::new(),
            new_pids: HashMap::new(),
            dead_procs: HashMap::new(),
        }
    }
}

impl ProcState {
    pub fn update(&mut self, sys: &sysinfo::System, dt: f32, gpu: &Gpu, disk_active_pct: f32, net_mbps: f32) {
        let now = std::time::Instant::now();
        if self.last_svc_refresh.map(|t| t.elapsed().as_secs() >= 5).unwrap_or(true) {
            self.service_pids = native::list_services()
                .into_iter()
                .filter(|s| s.pid > 0)
                .map(|s| s.pid)
                .collect();
            self.last_svc_refresh = Some(now);
        }

        if self.last_visible_refresh.map(|t| t.elapsed().as_secs() >= 3).unwrap_or(true) {
            self.visible_pids = native::get_visible_window_pids();
            self.last_visible_refresh = Some(now);
        }

        let current_pids: HashSet<u32> = sys.processes().keys().map(|p| p.as_u32()).collect();
        if !self.initialized_pids {
            self.known_pids = current_pids.clone();
            self.initialized_pids = true;
        } else {
            for &pid in &current_pids {
                if !self.known_pids.contains(&pid) {
                    self.new_pids.insert(pid, now);
                    self.dead_procs.remove(&pid);
                }
            }
            for &old_pid in &self.known_pids {
                if !current_pids.contains(&old_pid)
                    && let Some(old_p) = self.all_raw_procs.iter().find(|p| p.pid == old_pid).cloned()
                {
                    let mut dead_p = old_p;
                    dead_p.cpu = 0.0;
                    dead_p.disk = 0.0;
                    dead_p.net = 0.0;
                    dead_p.gpu = 0.0;
                    self.dead_procs.insert(old_pid, (dead_p, now));
                }
            }
            self.known_pids = current_pids;
        }
        self.new_pids.retain(|_, t| now.duration_since(*t).as_secs_f32() < 2.5);
        self.dead_procs.retain(|_, (_, t)| now.duration_since(*t).as_secs_f32() < 2.0);

        let ncpu = sys.cpus().len().max(1) as f32;
        let mut map: HashMap<String, Group> = HashMap::new();
        let mut new_prev_io = HashMap::with_capacity(sys.processes().len());
        let mut raw_procs = Vec::with_capacity(sys.processes().len() + self.dead_procs.len());

        if self.last_thread_counts_refresh.map(|t| now.duration_since(t).as_secs_f32() >= 1.5).unwrap_or(true) {
            self.cached_thread_counts = native::get_processes_thread_counts();
            self.last_thread_counts_refresh = Some(now);
        }

        for (pid, p) in sys.processes() {
            let pid_u32 = pid.as_u32();
            let ppid_u32 = p.parent().map(|pp| pp.as_u32()).unwrap_or(0);
            let exe = p.name().to_string_lossy().to_string();
            let d = p.disk_usage();
            let proc_gpu = gpu.per_pid.get(&pid_u32).copied().unwrap_or(0.0);
            let proc_gpu_mem = gpu.per_pid_mem.get(&pid_u32).copied().unwrap_or(0);

            let other_io = native::get_process_other_io(pid_u32).unwrap_or(0);
            let proc_net = if let Some(&prev) = self.prev_other_io.get(&pid_u32) {
                let delta_bytes = other_io.saturating_sub(prev);
                (delta_bytes as f32 * 8.0) / 1_000_000.0 / dt.max(0.1)
            } else {
                0.0
            };
            new_prev_io.insert(pid_u32, other_io);

            let threads_count = self.cached_thread_counts.get(&pid_u32).copied().unwrap_or(1);
            let d_read = (d.read_bytes as f32) / 1_048_576.0 / dt.max(0.1);
            let d_write = (d.written_bytes as f32) / 1_048_576.0 / dt.max(0.1);
            let handles_count = if self.show_handles_col { native::get_process_handle_count(pid_u32) } else { 0 };
            let page_faults = if self.show_page_faults_col { native::get_process_page_faults(pid_u32) } else { 0 };
            let start_time = p.start_time();

            let proc = Proc {
                pid: pid_u32,
                ppid: ppid_u32,
                exe: exe.clone(),
                cmd: p.cmd().iter().map(|s| s.to_string_lossy()).collect::<Vec<_>>().join(" "),
                path: p.exe().map(|e| e.to_string_lossy().to_string()).unwrap_or_default(),
                cpu: p.cpu_usage() / ncpu,
                mem: p.memory(),
                disk: (d.read_bytes + d.written_bytes) as f32 / 1_048_576.0 / dt.max(0.1),
                disk_read: d_read,
                disk_write: d_write,
                net: proc_net,
                gpu: proc_gpu,
                gpu_mem: proc_gpu_mem,
                threads: threads_count,
                handles: handles_count,
                page_faults,
                start_time,
            };
            raw_procs.push(proc.clone());

            let g = map.entry(exe.clone()).or_insert_with(|| Group {
                name: exe.trim_end_matches(".exe").to_string(),
                exe,
                ..Default::default()
            });
            g.cpu += proc.cpu;
            g.mem += proc.mem;
            g.disk += proc.disk;
            g.disk_read += proc.disk_read;
            g.disk_write += proc.disk_write;
            g.net += proc.net;
            g.gpu += proc.gpu;
            g.gpu_mem += proc.gpu_mem;
            g.threads += proc.threads;
            g.handles += proc.handles;
            g.page_faults += proc.page_faults;
            g.procs.push(proc);
        }

        // Also include recently terminated processes (red diff highlight for 2.0s)
        for (dead_proc, _) in self.dead_procs.values() {
            raw_procs.push(dead_proc.clone());
            let exe = dead_proc.exe.clone();
            let g = map.entry(exe.clone()).or_insert_with(|| Group {
                name: exe.trim_end_matches(".exe").to_string(),
                exe,
                ..Default::default()
            });
            g.procs.push(dead_proc.clone());
        }

        self.prev_other_io = new_prev_io;
        self.all_raw_procs = raw_procs;
        self.total_mem = sys.total_memory().max(1);

        // Watchdog for sustained high resource consumption
        if self.enable_high_usage_watchdog {
            let total_mem = self.total_mem;
            for p in &self.all_raw_procs {
                let mem_pct = (p.mem as f32 / total_mem as f32) * 100.0;
                if p.cpu >= 85.0 || mem_pct >= 85.0 {
                    self.sustained_high_usage.entry(p.pid).or_insert(now);
                } else {
                    self.sustained_high_usage.remove(&p.pid);
                }
            }
        } else {
            self.sustained_high_usage.clear();
        }

        // Real-time sparkline ring buffers for all metrics (CPU, Mem, Disk, Net, GPU)
        for p in &self.all_raw_procs {
            let mem_mb = p.mem as f32 / 1024.0 / 1024.0;
            let vals = [p.cpu, mem_mb, p.disk, p.net, p.gpu];
            let entry = self.proc_histories.entry(p.pid).or_insert_with(|| {
                std::array::from_fn(|_| {
                    let mut d = VecDeque::with_capacity(16);
                    for _ in 0..16 { d.push_back(0.0); }
                    d
                })
            });
            for (idx, &v) in vals.iter().enumerate() {
                if entry[idx].len() >= 16 {
                    entry[idx].pop_front();
                }
                entry[idx].push_back(v);
            }
        }
        for g in map.values() {
            let mem_mb = g.mem as f32 / 1024.0 / 1024.0;
            let vals = [g.cpu, mem_mb, g.disk, g.net, g.gpu];
            let entry = self.group_histories.entry(g.exe.clone()).or_insert_with(|| {
                std::array::from_fn(|_| {
                    let mut d = VecDeque::with_capacity(16);
                    for _ in 0..16 { d.push_back(0.0); }
                    d
                })
            });
            for (idx, &v) in vals.iter().enumerate() {
                if entry[idx].len() >= 16 {
                    entry[idx].pop_front();
                }
                entry[idx].push_back(v);
            }
        }
        if self.proc_histories.len() > self.all_raw_procs.len() + 100 {
            let active_pids: HashSet<u32> = self.all_raw_procs.iter().map(|p| p.pid).collect();
            self.proc_histories.retain(|pid, _| active_pids.contains(pid));
        }

        let mut groups: Vec<Group> = map.into_values().collect();
        if self.group_histories.len() > groups.len() + 100 {
            let active_groups: HashSet<&str> = groups.iter().map(|g| g.exe.as_str()).collect();
            self.group_histories.retain(|k, _| active_groups.contains(k.as_str()));
        }
        if self.icons.len() > 300 {
            let active_groups: HashSet<&str> = groups.iter().map(|g| g.exe.as_str()).collect();
            self.icons.retain(|k, _| active_groups.contains(k.as_str()));
        }
        for g in &mut groups {
            g.procs.sort_by_key(|a| std::cmp::Reverse(a.mem));
            g.gpu = g.gpu.min(100.0);
        }
        self.total_cpu = groups.iter().map(|g| g.cpu).sum::<f32>().min(100.0);
        self.total_mem_pct = sys.used_memory() as f32 / self.total_mem as f32 * 100.0;
        self.total_disk = groups.iter().map(|g| g.disk).sum();
        self.disk_active_pct = disk_active_pct;
        self.net_total_mbps = net_mbps;
        self.total_gpu = gpu.total;
        self.total_gpu_mem = if gpu.dedicated_used_bytes > 0 {
            gpu.dedicated_used_bytes
        } else {
            groups.iter().map(|g| g.gpu_mem).sum()
        };
        self.groups = groups;
        self.resort();
    }

    fn resort(&mut self) {
        let (k, desc) = (self.sort, self.desc);
        self.groups.sort_by(|a, b| {
            let o = match k {
                Key::Name => native::cmp_ignore_ascii_case(&a.name, &b.name),
                Key::Exe => native::cmp_ignore_ascii_case(&a.exe, &b.exe),
                Key::Pid => a
                    .procs
                    .first()
                    .map(|p| p.pid)
                    .cmp(&b.procs.first().map(|p| p.pid)),
                Key::Cmd => a
                    .procs
                    .first()
                    .map(|p| p.cmd.as_str())
                    .cmp(&b.procs.first().map(|p| p.cmd.as_str())),
                Key::Cpu => a.cpu.partial_cmp(&b.cpu).unwrap_or(std::cmp::Ordering::Equal),
                Key::Mem => a.mem.cmp(&b.mem),
                Key::Disk => a.disk.partial_cmp(&b.disk).unwrap_or(std::cmp::Ordering::Equal),
                Key::Net => a.net.partial_cmp(&b.net).unwrap_or(std::cmp::Ordering::Equal),
                Key::Gpu => a.gpu.partial_cmp(&b.gpu).unwrap_or(std::cmp::Ordering::Equal),
                Key::Vt => native::cmp_ignore_ascii_case(&a.name, &b.name),
            };
            if desc { o.reverse() } else { o }
        });
        self.all_raw_procs.sort_by(|a, b| {
            let o = match k {
                Key::Name | Key::Exe | Key::Vt => native::cmp_ignore_ascii_case(&a.exe, &b.exe),
                Key::Pid => a.pid.cmp(&b.pid),
                Key::Cmd => a.cmd.cmp(&b.cmd),
                Key::Cpu => a.cpu.partial_cmp(&b.cpu).unwrap_or(std::cmp::Ordering::Equal),
                Key::Mem => a.mem.cmp(&b.mem),
                Key::Disk => a.disk.partial_cmp(&b.disk).unwrap_or(std::cmp::Ordering::Equal),
                Key::Net => a.net.partial_cmp(&b.net).unwrap_or(std::cmp::Ordering::Equal),
                Key::Gpu => a.gpu.partial_cmp(&b.gpu).unwrap_or(std::cmp::Ordering::Equal),
            };
            if desc { o.reverse() } else { o }
        });
    }

    pub fn get_raw_proc_metrics(&self) -> Vec<(u32, String, f32)> {
        self.all_raw_procs.iter().map(|p| (p.pid, p.exe.clone(), p.cpu)).collect()
    }

    pub fn total_disk_mbps(&self) -> f32 {
        self.total_disk
    }

    pub fn sel_pids(&self) -> Vec<u32> {
        match &self.sel {
            Some(Sel::Pid(p)) => vec![*p],
            Some(Sel::Group(e)) => self
                .groups
                .iter()
                .find(|g| &g.exe == e)
                .map(|g| g.procs.iter().map(|p| p.pid).collect())
                .unwrap_or_default(),
            None => vec![],
        }
    }

    pub fn sort_current_modules(&mut self, vt: &crate::virustotal::VtScanner) {
        let col = self.module_sort_col;
        let desc = self.module_sort_desc;
        self.selected_proc_modules.sort_by(|a, b| {
            let o = match col {
                0 => a.name.to_lowercase().cmp(&b.name.to_lowercase()),
                1 => {
                    let score_a = vt.get_result(&a.path).map(|r| r.sort_score()).unwrap_or(-1.0);
                    let score_b = vt.get_result(&b.path).map(|r| r.sort_score()).unwrap_or(-1.0);
                    score_a.partial_cmp(&score_b).unwrap_or(std::cmp::Ordering::Equal)
                }
                2 => a.base_addr.cmp(&b.base_addr),
                3 => a.size_bytes.cmp(&b.size_bytes),
                _ => a.path.to_lowercase().cmp(&b.path.to_lowercase()),
            };
            if desc { o.reverse() } else { o }
        });
    }

    /// Returns true when the user asked for "Executar nova tarefa".
    /// Opens the Find Handle / Locked File modal pre-populated for the dropped file or folder.
    pub fn open_find_handle_for(&mut self, query: &str) {
        let q = query.trim();
        if q.is_empty() {
            return;
        }
        self.find_handle_query = q.to_string();
        self.find_handle_dialog_open = true;
        let sys_pids: Vec<(u32, String)> = self
            .all_raw_procs
            .iter()
            .map(|p| (p.pid, p.exe.clone()))
            .collect();
        self.find_unified_results = native::search_handles_and_modules(q, &sys_pids);
    }

    pub fn ui(
        &mut self,
        ui: &mut egui::Ui,
        search: &str,
        toast: &mut Option<String>,
        vt: &mut crate::virustotal::VtScanner,
    ) -> bool {
        let mut actions: Vec<Action> = vec![];
        let mut new_task = false;
        let has_sel = self.sel.is_some();
        let sel_pids = self.sel_pids();
        let eco_on = !sel_pids.is_empty() && sel_pids.iter().all(|p| self.efficient.contains(p));

        // Keyboard shortcut: Delete kills selected process(es)
        if has_sel && ui.input(|i| i.key_pressed(egui::Key::Delete)) {
            actions.push(Action::Kill(sel_pids.clone()));
        }

        // Keyboard shortcut: Ctrl + D toggles DLL Modules pane
        if ui.input(|i| i.modifiers.command && i.key_pressed(egui::Key::D)) {
            if self.lower_pane_mode == LowerPaneMode::Modules {
                self.lower_pane_mode = LowerPaneMode::None;
                self.show_modules_pane = false;
            } else {
                self.lower_pane_mode = LowerPaneMode::Modules;
                self.show_modules_pane = true;
            }
        }

        // Keyboard shortcut: Ctrl + H toggles Open Handles pane
        if ui.input(|i| i.modifiers.command && i.key_pressed(egui::Key::H)) {
            if self.lower_pane_mode == LowerPaneMode::Handles {
                self.lower_pane_mode = LowerPaneMode::None;
                self.show_modules_pane = false;
            } else {
                self.lower_pane_mode = LowerPaneMode::Handles;
                self.show_modules_pane = true;
            }
        }

        // Keyboard shortcut: Ctrl + F opens Find Handle / File Lock / DLL dialog
        if ui.input(|i| i.modifiers.command && i.key_pressed(egui::Key::F)) {
            self.find_handle_dialog_open = true;
        }

        let mut mem_display = self.mem_display;
        let mut disk_display = self.disk_display;
        let mut net_display = self.net_display;
        let mut gpu_display = self.gpu_display;

        page_header(ui, "Processos", |ui| {
            ui.menu_button("•••", |ui| {
                ui.checkbox(&mut self.show_column_charts, "Exibir minigráficos nas colunas");
                ui.checkbox(&mut self.procexp_colors, "Cores do Process Explorer");
                if self.procexp_colors {
                    ui.separator();
                    ui.label(egui::RichText::new("Cores do Process Explorer:").strong().size(12.0));
                    ui.horizontal(|ui| {
                        let (r, _) = ui.allocate_exact_size(egui::vec2(12.0, 12.0), Sense::hover());
                        ui.painter().rect_filled(r, 2.0, Color32::from_rgb(0x40, 0xaa, 0xff));
                        ui.label(egui::RichText::new("Processo do usuário").size(11.5));
                    });
                    ui.horizontal(|ui| {
                        let (r, _) = ui.allocate_exact_size(egui::vec2(12.0, 12.0), Sense::hover());
                        ui.painter().rect_filled(r, 2.0, Color32::from_rgb(0xff, 0x69, 0xb4));
                        ui.label(egui::RichText::new("Serviço do Windows (svchost)").size(11.5));
                    });
                    ui.horizontal(|ui| {
                        let (r, _) = ui.allocate_exact_size(egui::vec2(12.0, 12.0), Sense::hover());
                        ui.painter().rect_filled(r, 2.0, Color32::from_rgb(0xbb, 0x66, 0xff));
                        ui.label(egui::RichText::new("Processo do sistema").size(11.5));
                    });
                    ui.horizontal(|ui| {
                        let (r, _) = ui.allocate_exact_size(egui::vec2(12.0, 12.0), Sense::hover());
                        ui.painter().rect_filled(r, 2.0, Color32::from_rgb(0x20, 0xdb, 0xb8));
                        ui.label(egui::RichText::new("Aplicativo da Loja / UWP").size(11.5));
                    });
                    ui.horizontal(|ui| {
                        let (r, _) = ui.allocate_exact_size(egui::vec2(12.0, 12.0), Sense::hover());
                        ui.painter().rect_filled(r, 2.0, Color32::from_rgb(0x50, 0xc8, 0x78));
                        ui.label(egui::RichText::new("Modo de eficiência").size(11.5));
                    });
                    }
                ui.separator();
                ui.label(egui::RichText::new("Métricas & Diagnóstico:").strong().size(12.0));
                ui.checkbox(&mut self.show_disk_breakdown, "Separar Disco em Leitura e Gravação");
                ui.checkbox(&mut self.enable_high_usage_watchdog, "Alerta de consumo sustentado (Watchdog)");
                ui.checkbox(&mut self.show_handles_col, "Contabilizar contagem de Handles");
                ui.checkbox(&mut self.show_page_faults_col, "Contabilizar Falhas de Página");
                ui.separator();
                resource_values_menu(ui, &mut mem_display, &mut disk_display, &mut net_display, &mut gpu_display);
            });
            ui.add_space(4.0);
            let tree_label = if self.tree_mode { "Modo Lista" } else { "Modo Árvore" };
            if theme::fluent_button_ex(
                ui,
                if self.tree_mode { "\u{E81E}" } else { "\u{F158}" },
                if self.tree_mode { Some(theme::ACCENT) } else { None },
                tree_label,
                true,
                if self.tree_mode { BtnKind::Primary } else { BtnKind::Normal },
            )
            .clicked()
            {
                self.tree_mode = !self.tree_mode;
            }

            let mod_active = self.lower_pane_mode == LowerPaneMode::Modules;
            if theme::fluent_button_ex(
                ui,
                "\u{E7C4}",
                if mod_active { Some(theme::ACCENT) } else { None },
                if mod_active { "Ocultar DLLs" } else { "Módulos [Ctrl+D]" },
                true,
                if mod_active { BtnKind::Primary } else { BtnKind::Normal },
            )
            .clicked()
            {
                if mod_active {
                    self.lower_pane_mode = LowerPaneMode::None;
                    self.show_modules_pane = false;
                } else {
                    self.lower_pane_mode = LowerPaneMode::Modules;
                    self.show_modules_pane = true;
                }
            }

            let hnd_active = self.lower_pane_mode == LowerPaneMode::Handles;
            if theme::fluent_button_ex(
                ui,
                "\u{E8B7}",
                if hnd_active { Some(theme::ACCENT) } else { None },
                if hnd_active { "Ocultar Handles" } else { "Handles [Ctrl+H]" },
                true,
                if hnd_active { BtnKind::Primary } else { BtnKind::Normal },
            )
            .clicked()
            {
                if hnd_active {
                    self.lower_pane_mode = LowerPaneMode::None;
                    self.show_modules_pane = false;
                } else {
                    self.lower_pane_mode = LowerPaneMode::Handles;
                    self.show_modules_pane = true;
                }
            }

            if theme::fluent_button_ex(
                ui,
                "\u{E721}",
                None,
                "Localizar [Ctrl+F]",
                true,
                BtnKind::Normal,
            )
            .clicked()
            {
                self.find_handle_dialog_open = true;
            }

            if theme::fluent_button_ex(
                ui,
                "\u{EDE1}",
                None,
                "Exportar CSV",
                true,
                BtnKind::Normal,
            )
            .clicked()
            {
                actions.push(Action::ExportCsv);
            }

            if theme::fluent_button_ex(
                ui,
                "\u{EC42}",
                Some(Color32::from_rgb(0x58, 0xd6, 0x8d)),
                if eco_on { "Desativar eficiência" } else { "Modo de eficiência" },
                has_sel,
                if eco_on { BtnKind::Eco } else { BtnKind::Normal },
            )
            .clicked()
            {
                actions.push(Action::Eco(sel_pids.clone()));
            }
            if theme::fluent_button_ex(
                ui,
                "\u{E711}",
                Some(Color32::from_rgb(0xff, 0x7b, 0x82)),
                "Finalizar tarefa",
                has_sel,
                BtnKind::Danger,
            )
            .clicked()
            {
                actions.push(Action::Kill(sel_pids.clone()));
            }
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
                new_task = true;
            }
        });

        let ncols = if vt.enabled { 10 } else { 9 };

        // Synchronize col_widths array from named column widths
        if vt.enabled {
            self.col_widths = [
                self.w_name, self.w_exe, self.w_pid, self.w_cmd,
                self.w_vt,
                self.w_cpu, self.w_mem, self.w_disk, self.w_net, self.w_gpu,
            ];
        } else {
            self.col_widths[0..9].copy_from_slice(&[
                self.w_name, self.w_exe, self.w_pid, self.w_cmd,
                self.w_cpu, self.w_mem, self.w_disk, self.w_net, self.w_gpu,
            ]);
        }

        // Enforce safe minimum column widths so headers and values never collide
        for (i, width) in self.col_widths.iter_mut().enumerate().take(ncols) {
            let min_w = match i {
                0 => 160.0, // Nome
                1 => 75.0,  // Nome do processo (Exe)
                2 => 50.0,  // PID
                3 => 85.0,  // Linha de comando (Cmd)
                4 if vt.enabled => 90.0, // VirusTotal (before resource values)
                _ => 70.0,  // Metrics (CPU, Memória, Disco, Rede, GPU)
            };
            if *width < min_w {
                *width = min_w;
            }
        }

        let avail_w = ui.available_width();
        let total_cols_w: f32 = (0..ncols).map(|i| self.col_widths[i]).sum();

        // Column 3 (Linha de comando) is the most expanded column, absorbing extra horizontal space
        // so resource values (CPU, Memória, Disco, Rede, GPU) stay docked flush to the right edge
        // while process info (Nome, Nome do processo, PID) remains on the left side,
        // and VirusTotal sits right before the values.
        if (self.last_avail_w - avail_w).abs() > 1.0 || self.last_ncols != ncols {
            let delta = avail_w - total_cols_w;
            if delta != 0.0 {
                self.col_widths[3] = (self.col_widths[3] + delta).max(85.0);
                self.w_cmd = self.col_widths[3];
            }
            self.last_avail_w = avail_w;
            self.last_ncols = ncols;
        }

        let mut xs = [0.0f32; 11];
        xs[0] = 0.0;
        for i in 0..ncols {
            xs[i + 1] = xs[i] + self.col_widths[i];
        }

        let table_w = xs[ncols].max(avail_w);
        let scroll_state = egui::scroll_area::State::load(ui.ctx(), ui.id().with("procs_table_scroll"));
        let scroll_x = scroll_state.map(|s| s.offset.x).unwrap_or(self.table_scroll_x);

        // Header container (60px height gives generous separation between top value and bottom column label)
        let (hrect, _) = ui.allocate_exact_size(egui::vec2(avail_w, 60.0), Sense::hover());
        let p_hdr = ui.painter().with_clip_rect(hrect);
        p_hdr.rect_filled(hrect, 0.0, theme::CONTENT_BG);

        // Column keys:
        // When vt.enabled: 0: Nome, 1: Exe, 2: PID, 3: Cmd, 4: VirusTotal, 5: CPU, 6: Mem, 7: Disk, 8: Net, 9: GPU
        // When !vt.enabled: 0: Nome, 1: Exe, 2: PID, 3: Cmd, 4: CPU, 5: Mem, 6: Disk, 7: Net, 8: GPU
        let keys: [Key; 10] = if vt.enabled {
            [
                Key::Name, Key::Exe, Key::Pid, Key::Cmd,
                Key::Vt,
                Key::Cpu, Key::Mem, Key::Disk, Key::Net, Key::Gpu,
            ]
        } else {
            [
                Key::Name, Key::Exe, Key::Pid, Key::Cmd,
                Key::Cpu, Key::Mem, Key::Disk, Key::Net, Key::Gpu,
                Key::Vt,
            ]
        };

        let mem_hdr_val = match mem_display {
            MetricDisplay::Percentage => format!("{:.0}%", self.total_mem_pct),
            MetricDisplay::Value => {
                let gb = (self.total_mem as f64 * (self.total_mem_pct as f64 / 100.0)) / 1_073_741_824.0;
                format!("{} GB", crate::i18n::fmt_decimal(gb, 1))
            }
        };

        let disk_hdr_val = match disk_display {
            MetricDisplay::Percentage => {
                let pct = self.disk_active_pct.max((self.total_disk * 5.0).min(100.0));
                format!("{:.0}%", pct)
            }
            MetricDisplay::Value => format!("{} MB/s", crate::i18n::fmt_decimal(self.total_disk as f64, 1)),
        };

        let net_hdr_val = match net_display {
            MetricDisplay::Percentage => {
                let pct = (self.net_total_mbps / 10.0).clamp(0.0, 100.0);
                format!("{:.0}%", pct)
            }
            MetricDisplay::Value => {
                if self.net_total_mbps >= 0.1 {
                    format!("{} Mbps", crate::i18n::fmt_decimal(self.net_total_mbps as f64, 1))
                } else {
                    "0 Mbps".to_string()
                }
            }
        };

        let gpu_hdr_val = match gpu_display {
            MetricDisplay::Percentage => format!("{:.0}%", self.total_gpu),
            MetricDisplay::Value => {
                let used_gb = self.total_gpu_mem as f64 / 1_073_741_824.0;
                format!("{} GB", crate::i18n::fmt_decimal(used_gb, 1))
            }
        };

        let metrics = [
            (format!("{:.0}%", self.total_cpu), crate::i18n::t("CPU")),
            (mem_hdr_val, crate::i18n::t("Memória")),
            (disk_hdr_val, crate::i18n::t("Disco")),
            (net_hdr_val, crate::i18n::t("Rede")),
            (gpu_hdr_val, crate::i18n::t("GPU")),
        ];

        let top_val_y = hrect.top() + 17.0;
        let bot_lbl_y = hrect.bottom() - 14.0;
        let font_hdr_val = FontId::proportional(14.0);
        let font_hdr_lbl = FontId::proportional(11.5);

        // Render header cells
        let metric_base = if vt.enabled { 5 } else { 4 };
        let h_x0 = hrect.left() - scroll_x;
        for i in 0..ncols {
            let r = Rect::from_min_max(
                Pos2::new(h_x0 + xs[i], hrect.top()),
                Pos2::new(h_x0 + xs[i + 1], hrect.bottom()),
            );
            let is_metric = i >= metric_base && i < metric_base + 5;
            let m_idx = if is_metric { i - metric_base } else { 999 };
            let sortable = true; // All columns, including Rede, are fully sortable
            let is_sorted = self.sort == keys[i];

            let click_r = Rect::from_min_max(
                Pos2::new(r.left() + (if i > 0 { 4.0 } else { 0.0 }), r.top()),
                Pos2::new(r.right() - 4.0, r.bottom()),
            );

            let resp = if click_r.intersects(hrect) {
                ui.interact(
                    click_r,
                    ui.id().with(("ph", i)),
                    if sortable { Sense::click() } else { Sense::hover() },
                )
            } else {
                ui.interact(
                    Rect::NOTHING,
                    ui.id().with(("ph", i)),
                    Sense::hover(),
                )
            };
            let btn_r = r.shrink2(egui::vec2(2.0, 3.0));
            if is_sorted {
                p_hdr.rect_filled(btn_r, 5.0, Color32::from_rgba_unmultiplied(96, 205, 255, 18));
                p_hdr.line_segment(
                    [
                        Pos2::new(btn_r.left() + 6.0, btn_r.bottom()),
                        Pos2::new(btn_r.right() - 6.0, btn_r.bottom()),
                    ],
                    Stroke::new(2.0, theme::ACCENT),
                );
            } else if sortable && resp.hovered() {
                p_hdr.rect_filled(btn_r, 5.0, theme::NAV_HOVER);
            } else if is_metric {
                // Subtle card tint for metric headers like Win11 Task Manager
                p_hdr.rect_filled(btn_r, 5.0, Color32::from_rgba_unmultiplied(255, 255, 255, 5));
            }

            if sortable && resp.clicked() {
                if self.sort == keys[i] {
                    self.desc = !self.desc;
                } else {
                    self.sort = keys[i];
                    self.desc = is_metric;
                }
                self.resort();
            }

            // Right-click context menu on column header for "Valores do recurso"
            resp.context_menu(|ui| {
                if is_metric {
                    match m_idx {
                        1 => {
                            ui.label(egui::RichText::new("Valores do recurso - Memória").strong());
                            ui.separator();
                            ui.radio_value(&mut mem_display, MetricDisplay::Percentage, "Porcentagem");
                            ui.radio_value(&mut mem_display, MetricDisplay::Value, "Valores");
                        }
                        2 => {
                            ui.label(egui::RichText::new("Valores do recurso - Disco").strong());
                            ui.separator();
                            ui.radio_value(&mut disk_display, MetricDisplay::Percentage, "Porcentagem");
                            ui.radio_value(&mut disk_display, MetricDisplay::Value, "Valores");
                        }
                        3 => {
                            ui.label(egui::RichText::new("Valores do recurso - Rede").strong());
                            ui.separator();
                            ui.radio_value(&mut net_display, MetricDisplay::Percentage, "Porcentagem");
                            ui.radio_value(&mut net_display, MetricDisplay::Value, "Valores");
                        }
                        4 => {
                            ui.label(egui::RichText::new("Valores do recurso - GPU").strong());
                            ui.separator();
                            ui.radio_value(&mut gpu_display, MetricDisplay::Percentage, "Porcentagem");
                            ui.radio_value(&mut gpu_display, MetricDisplay::Value, "Valores");
                        }
                        _ => {
                            resource_values_menu(
                                ui,
                                &mut mem_display,
                                &mut disk_display,
                                &mut net_display,
                                &mut gpu_display,
                            );
                        }
                    }
                } else {
                    resource_values_menu(
                        ui,
                        &mut mem_display,
                        &mut disk_display,
                        &mut net_display,
                        &mut gpu_display,
                    );
                }
            });

            let arrow = if is_sorted {
                if self.desc { "▾ " } else { "▴ " }
            } else {
                ""
            };

            let clip_r = r.shrink2(egui::vec2(4.0, 2.0));
            let p_cell = p_hdr.with_clip_rect(clip_r);
            let max_cell_w = (r.width() - 14.0).max(12.0);

            if is_metric {
                let (v, l) = &metrics[m_idx];
                let cx = r.right() - 8.0;
                let v_trunc = ellipsize(ui, v, &font_hdr_val, max_cell_w);
                let raw_lbl = format!("{arrow}{l}");
                let l_trunc = ellipsize(ui, &raw_lbl, &font_hdr_lbl, max_cell_w);

                // Top line: Large total percentage or resource value
                p_cell.text(
                    Pos2::new(cx, top_val_y),
                    Align2::RIGHT_CENTER,
                    v_trunc,
                    font_hdr_val.clone(),
                    theme::TEXT,
                );
                // Bottom line: Column name ("CPU", "Memória", "Disco", "Rede", "GPU") + sort arrow
                p_cell.text(
                    Pos2::new(cx, bot_lbl_y),
                    Align2::RIGHT_CENTER,
                    l_trunc,
                    font_hdr_lbl.clone(),
                    if is_sorted { theme::ACCENT } else { theme::TEXT_DIM },
                );
            } else {
                let title_str = crate::i18n::t(match i {
                    0 => "Nome",
                    1 => "Nome do processo",
                    2 => "PID",
                    3 => "Linha de comando",
                    4 if vt.enabled => "VirusTotal",
                    _ => "",
                });
                let raw_text = format!("{}{}", arrow, title_str);
                let text = ellipsize(ui, &raw_text, &font_hdr_lbl, max_cell_w);
                p_cell.text(
                    Pos2::new(r.left() + 10.0, bot_lbl_y),
                    Align2::LEFT_CENTER,
                    text,
                    font_hdr_lbl.clone(),
                    if is_sorted { theme::ACCENT } else { theme::TEXT_DIM },
                );
            }

            // Divider between columns
            p_hdr.line_segment(
                [Pos2::new(r.right(), hrect.top() + 6.0), Pos2::new(r.right(), hrect.bottom() - 6.0)],
                Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 26)),
            );
        }

        // Bottom border under header
        p_hdr.line_segment(
            [Pos2::new(hrect.left(), hrect.bottom()), Pos2::new(hrect.right(), hrect.bottom())],
            Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 28)),
        );

        // Draggable column resizing handles on header dividers for ALL columns
        for i in 0..(ncols.saturating_sub(1)) {
            let div_x = h_x0 + xs[i + 1];
            let handle_rect = Rect::from_min_max(
                Pos2::new(div_x - 4.0, hrect.top()),
                Pos2::new(div_x + 4.0, hrect.bottom()),
            );
            let handle_resp = if div_x >= hrect.left() - 4.0 && div_x <= hrect.right() + 4.0 {
                ui.interact(handle_rect, ui.id().with(("col_resize_handle", i)), Sense::drag())
            } else {
                ui.interact(Rect::NOTHING, ui.id().with(("col_resize_handle", i)), Sense::hover())
            };

            if handle_resp.hovered() || handle_resp.dragged() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
                p_hdr.line_segment(
                    [Pos2::new(div_x, hrect.top()), Pos2::new(div_x, hrect.bottom())],
                    Stroke::new(2.0, theme::ACCENT),
                );
            }

            if handle_resp.dragged() {
                let min_w = match i {
                    0 => 160.0,
                    1 => 75.0,
                    2 => 50.0,
                    3 => 85.0,
                    4 if vt.enabled => 90.0,
                    _ => 70.0,
                };
                self.col_widths[i] = (self.col_widths[i] + handle_resp.drag_delta().x).max(min_w);
                match i {
                    0 => self.w_name = self.col_widths[0],
                    1 => self.w_exe = self.col_widths[1],
                    2 => self.w_pid = self.col_widths[2],
                    3 => self.w_cmd = self.col_widths[3],
                    4 if vt.enabled => self.w_vt = self.col_widths[4],
                    _ => {
                        let m_idx = if vt.enabled { i.saturating_sub(5) } else { i.saturating_sub(4) };
                        match m_idx {
                            0 => self.w_cpu = self.col_widths[i],
                            1 => self.w_mem = self.col_widths[i],
                            2 => self.w_disk = self.col_widths[i],
                            3 => self.w_net = self.col_widths[i],
                            4 => self.w_gpu = self.col_widths[i],
                            _ => {}
                        }
                    }
                }
            }

            if handle_resp.double_clicked() {
                self.col_widths[i] = match i {
                    0 => 220.0,
                    1 => 115.0,
                    2 => 56.0,
                    3 => {
                        let other: f32 = (0..ncols).filter(|&k| k != 3).map(|k| self.col_widths[k]).sum();
                        (avail_w - other).max(85.0)
                    }
                    4 if vt.enabled => 112.0,
                    _ => {
                        let m_idx = if vt.enabled { i.saturating_sub(5) } else { i.saturating_sub(4) };
                        match m_idx {
                            0 => 76.0,
                            1 => 86.0,
                            2 => 78.0,
                            3 => 76.0,
                            4 => 76.0,
                            _ => 76.0,
                        }
                    }
                };
                match i {
                    0 => self.w_name = self.col_widths[0],
                    1 => self.w_exe = self.col_widths[1],
                    2 => self.w_pid = self.col_widths[2],
                    3 => self.w_cmd = self.col_widths[3],
                    4 if vt.enabled => self.w_vt = self.col_widths[4],
                    _ => {
                        let m_idx = if vt.enabled { i.saturating_sub(5) } else { i.saturating_sub(4) };
                        match m_idx {
                            0 => self.w_cpu = self.col_widths[i],
                            1 => self.w_mem = self.col_widths[i],
                            2 => self.w_disk = self.col_widths[i],
                            3 => self.w_net = self.col_widths[i],
                            4 => self.w_gpu = self.col_widths[i],
                            _ => {}
                        }
                    }
                }
            }
        }

        #[derive(Clone, Copy, Debug)]
        enum FlatRow {
            SectionHeader {
                section: ProcessSection,
                count: usize,
                expanded: bool,
                cpu: f32,
                mem: u64,
                disk: f32,
                net: f32,
                gpu: f32,
                gpu_mem: u64,
            },
            Item {
                gi: usize,
                pi: Option<usize>,
            },
            TreeItem {
                raw_idx: usize,
                depth: usize,
                has_children: bool,
                is_expanded: bool,
            },
        }

        let mut flat: Vec<FlatRow> = Vec::new();
        let q = search.to_lowercase();

        if self.tree_mode {
            // Build Process Tree (Parent -> Children)
            let mut pid_to_idx: HashMap<u32, usize> = HashMap::with_capacity(self.all_raw_procs.len());
            for (idx, p) in self.all_raw_procs.iter().enumerate() {
                pid_to_idx.insert(p.pid, idx);
            }

            let mut children_map: HashMap<u32, Vec<usize>> = HashMap::new();
            let mut root_indices: Vec<usize> = Vec::new();

            for (idx, p) in self.all_raw_procs.iter().enumerate() {
                if p.ppid > 0 && pid_to_idx.contains_key(&p.ppid) && p.ppid != p.pid {
                    children_map.entry(p.ppid).or_default().push(idx);
                } else {
                    root_indices.push(idx);
                }
            }

            fn build_tree_flat(
                idx: usize,
                depth: usize,
                procs: &[Proc],
                children_map: &HashMap<u32, Vec<usize>>,
                collapsed: &HashSet<u32>,
                q: &str,
                out: &mut Vec<FlatRow>,
            ) -> bool {
                let p = &procs[idx];
                let self_match = q.is_empty()
                    || p.exe.to_lowercase().contains(q)
                    || p.pid.to_string().contains(q)
                    || p.cmd.to_lowercase().contains(q);

                let mut child_matches = false;
                let children = children_map.get(&p.pid);
                let has_children = children.map(|c| !c.is_empty()).unwrap_or(false);
                let is_expanded = !collapsed.contains(&p.pid) || !q.is_empty();

                let mut sub_rows = Vec::new();
                if let Some(ch_list) = children {
                    for &ch_idx in ch_list {
                        if build_tree_flat(ch_idx, depth + 1, procs, children_map, collapsed, q, &mut sub_rows) {
                            child_matches = true;
                        }
                    }
                }

                if self_match || child_matches {
                    out.push(FlatRow::TreeItem {
                        raw_idx: idx,
                        depth,
                        has_children,
                        is_expanded,
                    });
                    if is_expanded || !q.is_empty() {
                        out.extend(sub_rows);
                    }
                    true
                } else {
                    false
                }
            }

            for root_idx in root_indices {
                build_tree_flat(
                    root_idx,
                    0,
                    &self.all_raw_procs,
                    &children_map,
                    &self.tree_collapsed,
                    &q,
                    &mut flat,
                );
            }
        } else {
            // Categorize groups into the 3 sections: Apps, Background, Windows
            let mut apps_indices = Vec::new();
            let mut bg_indices = Vec::new();
            let mut win_indices = Vec::new();

            for (gi, g) in self.groups.iter().enumerate() {
                if g.procs.is_empty() {
                    continue;
                }
                match classify_group_section(g, &self.visible_pids, &self.service_pids) {
                    ProcessSection::Apps => apps_indices.push(gi),
                    ProcessSection::Background => bg_indices.push(gi),
                    ProcessSection::Windows => win_indices.push(gi),
                }
            }

            let sections = [
                (ProcessSection::Apps, &apps_indices, self.section_apps_expanded),
                (ProcessSection::Background, &bg_indices, self.section_bg_expanded),
                (ProcessSection::Windows, &win_indices, self.section_win_expanded),
            ];

            for (sec, indices, is_expanded) in sections {
                let mut matching_indices = Vec::new();
                let mut sec_cpu = 0.0f32;
                let mut sec_mem = 0u64;
                let mut sec_disk = 0.0f32;
                let mut sec_net = 0.0f32;
                let mut sec_gpu = 0.0f32;
                let mut sec_gpu_mem = 0u64;

                for &gi in indices.iter() {
                    let g = &self.groups[gi];
                    sec_cpu += g.cpu;
                    sec_mem += g.mem;
                    sec_disk += g.disk;
                    sec_net += g.net;
                    sec_gpu += g.gpu;
                    sec_gpu_mem += g.gpu_mem;

                    let hit = q.is_empty()
                        || g.name.to_lowercase().contains(&q)
                        || g.procs.iter().any(|p| p.pid.to_string().contains(&q));
                    if hit {
                        matching_indices.push(gi);
                    }
                }

                if matching_indices.is_empty() && !q.is_empty() {
                    continue;
                }

                flat.push(FlatRow::SectionHeader {
                    section: sec,
                    count: matching_indices.len(),
                    expanded: is_expanded,
                    cpu: sec_cpu,
                    mem: sec_mem,
                    disk: sec_disk,
                    net: sec_net,
                    gpu: sec_gpu,
                    gpu_mem: sec_gpu_mem,
                });

                if is_expanded || !q.is_empty() {
                    for gi in matching_indices {
                        let g = &self.groups[gi];
                        flat.push(FlatRow::Item { gi, pi: None });
                        if g.procs.len() > 1 && self.expanded.contains(&g.exe) {
                            for pi in 0..g.procs.len() {
                                flat.push(FlatRow::Item { gi, pi: Some(pi) });
                            }
                        }
                    }
                }
            }
        }

        // Ensure generic process icon is loaded
        if self.generic_icon.is_none()
            && let Some((w, h, rgba)) = native::extract_generic_icon_rgba()
        {
            let color_img = egui::ColorImage::from_rgba_unmultiplied([w, h], &rgba);
            self.generic_icon = Some(ui.ctx().load_texture(
                "generic_proc_icon",
                color_img,
                egui::TextureOptions::LINEAR,
            ));
        }

        // Cache icons for visible processes & enqueue VirusTotal scans if enabled
        for row in &flat {
            match row {
                FlatRow::Item { gi, .. } => {
                    let g = &self.groups[*gi];
                    let Some(first_proc) = g.procs.first() else {
                        continue;
                    };
                    let path = &first_proc.path;
                    if vt.enabled && !path.is_empty() {
                        vt.enqueue_path(path);
                    }
                    if !self.icons.contains_key(&g.exe) {
                        let handle = if !path.is_empty() {
                            native::extract_icon_rgba(path).map(|(w, h, rgba)| {
                                let color_img = egui::ColorImage::from_rgba_unmultiplied([w, h], &rgba);
                                ui.ctx().load_texture(&g.exe, color_img, egui::TextureOptions::LINEAR)
                            })
                        } else {
                            None
                        };
                        self.icons.insert(g.exe.clone(), handle);
                    }
                }
                FlatRow::TreeItem { raw_idx, .. } => {
                    let p = &self.all_raw_procs[*raw_idx];
                    let path = &p.path;
                    if vt.enabled && !path.is_empty() {
                        vt.enqueue_path(path);
                    }
                    if !self.icons.contains_key(&p.exe) {
                        let handle = if !path.is_empty() {
                            native::extract_icon_rgba(path).map(|(w, h, rgba)| {
                                let color_img = egui::ColorImage::from_rgba_unmultiplied([w, h], &rgba);
                                ui.ctx().load_texture(&p.exe, color_img, egui::TextureOptions::LINEAR)
                            })
                        } else {
                            None
                        };
                        self.icons.insert(p.exe.clone(), handle);
                    }
                }
                _ => {}
            }
        }

        let total_mem = self.total_mem as f32;
        let font_normal = FontId::proportional(12.5);

        let total_avail_h = ui.available_height();
        let modules_pane_h = if self.show_modules_pane {
            self.modules_pane_h.clamp(100.0, (total_avail_h - 140.0).max(100.0))
        } else {
            0.0
        };
        let table_h = (total_avail_h - modules_pane_h - (if self.show_modules_pane { 10.0 } else { 0.0 })).max(60.0);

        let mut clicked_pid: Option<u32> = None;

        let scroll_out = egui::ScrollArea::both()
            .id_salt("procs_table_scroll")
            .max_height(table_h)
            .auto_shrink([false, false])
            .show_rows(ui, 35.0, flat.len(), |ui, range| {
                for i in range {
                    match flat[i] {
                        FlatRow::SectionHeader {
                            section,
                            count,
                            expanded,
                            cpu,
                            mem,
                            disk,
                            net,
                            gpu,
                            gpu_mem,
                        } => {
                            let (rect, resp) = ui.allocate_exact_size(egui::vec2(table_w, 35.0), Sense::click());
                            let p = ui.painter_at(rect);

                            if resp.clicked() {
                                match section {
                                    ProcessSection::Apps => self.section_apps_expanded = !self.section_apps_expanded,
                                    ProcessSection::Background => self.section_bg_expanded = !self.section_bg_expanded,
                                    ProcessSection::Windows => self.section_win_expanded = !self.section_win_expanded,
                                }
                            }

                            let row_rect = rect.shrink2(egui::vec2(2.0, 1.0));
                            let bg = if resp.hovered() {
                                Color32::from_rgba_unmultiplied(255, 255, 255, 14)
                            } else {
                                Color32::from_rgba_unmultiplied(255, 255, 255, 6)
                            };
                            p.rect_filled(row_rect, 4.0, bg);

                            // Divider line
                            p.line_segment(
                                [Pos2::new(rect.left(), rect.bottom()), Pos2::new(rect.left() + table_w, rect.bottom())],
                                Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 18)),
                            );

                            let y = rect.center().y;
                            let x0 = rect.left();

                            // Chevron
                            let arrow = if expanded { "▾" } else { "▸" };
                            p.text(
                                Pos2::new(x0 + 12.0, y),
                                Align2::LEFT_CENTER,
                                arrow,
                                FontId::proportional(13.0),
                                theme::TEXT_DIM,
                            );

                            // Title
                            let sec_title = match section {
                                ProcessSection::Apps => "Aplicativos",
                                ProcessSection::Background => "Processos em segundo plano",
                                ProcessSection::Windows => "Processos do Windows",
                            };
                            p.text(
                                Pos2::new(x0 + 30.0, y),
                                Align2::LEFT_CENTER,
                                format!("{sec_title} ({count})"),
                                FontId::proportional(12.5),
                                theme::TEXT,
                            );

                            // Display section aggregated values in right metric columns
                            let mem_pct = mem as f32 / total_mem * 100.0;
                            let mem_str = match mem_display {
                                MetricDisplay::Percentage => fmt_pct(mem_pct, "%"),
                                MetricDisplay::Value => {
                                    let mb = mem as f32 / 1_048_576.0;
                                    if mb >= 1024.0 {
                                        format!("{:.1} GB", mb / 1024.0).replace('.', ",")
                                    } else {
                                        format!("{:.0} MB", mb)
                                    }
                                }
                            };

                            let disk_str = match disk_display {
                                MetricDisplay::Percentage => {
                                    let pct = (disk / 20.0 * 100.0).clamp(0.0, 100.0);
                                    fmt_pct(pct, "%")
                                }
                                MetricDisplay::Value => {
                                    if disk >= 0.1 {
                                        format!("{:.1} MB/s", disk).replace('.', ",")
                                    } else {
                                        "0 MB/s".to_string()
                                    }
                                }
                            };

                            let net_str = match net_display {
                                MetricDisplay::Percentage => {
                                    let pct = if self.net_total_mbps > 0.05 {
                                        (net / self.net_total_mbps * 100.0).clamp(0.0, 100.0)
                                    } else {
                                        (net / 10.0 * 100.0).clamp(0.0, 100.0)
                                    };
                                    fmt_pct(pct, "%")
                                }
                                MetricDisplay::Value => {
                                    if net >= 0.1 {
                                        format!("{:.1} Mbps", net).replace('.', ",")
                                    } else {
                                        "0 Mbps".to_string()
                                    }
                                }
                            };

                            let gpu_str = match gpu_display {
                                MetricDisplay::Percentage => fmt_pct(gpu, "%"),
                                MetricDisplay::Value => {
                                    let mb = gpu_mem as f32 / 1_048_576.0;
                                    if mb >= 1024.0 {
                                        format!("{:.1} GB", mb / 1024.0).replace('.', ",")
                                    } else if mb >= 1.0 {
                                        format!("{:.0} MB", mb)
                                    } else {
                                        "0 MB".to_string()
                                    }
                                }
                            };

                            let sec_vals = [
                                fmt_pct(cpu, "%"),
                                mem_str,
                                disk_str,
                                net_str,
                                gpu_str,
                            ];
                            let metric_base_col = if vt.enabled { 5 } else { 4 };
                            for (m, text) in sec_vals.iter().enumerate() {
                                let col_idx = metric_base_col + m;
                                let cell = Rect::from_min_max(
                                    Pos2::new(x0 + xs[col_idx], rect.top()),
                                    Pos2::new(x0 + xs[col_idx + 1], rect.bottom()),
                                );
                                let clip_cell = cell.shrink2(egui::vec2(3.0, 1.0));
                                let p_cell = p.with_clip_rect(clip_cell);
                                p_cell.text(
                                    Pos2::new(cell.right() - 8.0, y),
                                    Align2::RIGHT_CENTER,
                                    text,
                                    FontId::proportional(11.5),
                                    theme::TEXT_DIM,
                                );
                            }
                        }
                        FlatRow::Item { .. } | FlatRow::TreeItem { .. } => {
                            let (label, exe, pid, cmd, cpu, mem, disk, disk_read, disk_write, net, gpu, gpu_mem, indent, sel_key, path, g_exe, all_pids, target_pid, expandable, is_tree_expanded, tree_pid) = match flat[i] {
                                FlatRow::SectionHeader { .. } => unreachable!(),
                                FlatRow::Item { gi, pi } => {
                                    let g = &self.groups[gi];
                                    let all_pids: Vec<u32> = g.procs.iter().map(|p| p.pid).collect();
                                    let g_exe = g.exe.clone();
                                    let first_path = g.procs.first().map(|p| p.path.clone()).unwrap_or_default();
                                    let (label, exe, pid, cmd, cpu, mem, disk, disk_read, disk_write, net, gpu, gpu_mem, indent, sel_key, path) = match pi {
                                        None if g.procs.len() > 1 => (
                                            format!("{} ({})", g.name, g.procs.len()),
                                            String::new(),
                                            String::new(),
                                            String::new(),
                                            g.cpu,
                                            g.mem,
                                            g.disk,
                                            g.disk_read,
                                            g.disk_write,
                                            g.net,
                                            g.gpu,
                                            g.gpu_mem,
                                            30.0,
                                            Sel::Group(g.exe.clone()),
                                            first_path,
                                        ),
                                        None => {
                                            let x = &g.procs[0];
                                            (
                                                g.name.clone(),
                                                x.exe.clone(),
                                                x.pid.to_string(),
                                                x.cmd.clone(),
                                                x.cpu,
                                                x.mem,
                                                x.disk,
                                                x.disk_read,
                                                x.disk_write,
                                                x.net,
                                                x.gpu,
                                                x.gpu_mem,
                                                30.0,
                                                Sel::Pid(x.pid),
                                                x.path.clone(),
                                            )
                                        }
                                        Some(k) => {
                                            let x = &g.procs[k];
                                            (
                                                g.name.clone(),
                                                x.exe.clone(),
                                                x.pid.to_string(),
                                                x.cmd.clone(),
                                                x.cpu,
                                                x.mem,
                                                x.disk,
                                                x.disk_read,
                                                x.disk_write,
                                                x.net,
                                                x.gpu,
                                                x.gpu_mem,
                                                48.0,
                                                Sel::Pid(x.pid),
                                                x.path.clone(),
                                            )
                                        }
                                    };
                                    let is_exp = self.expanded.contains(&g_exe);
                                    let exp = pi.is_none() && all_pids.len() > 1;
                                    let target_pid = if let Some(k) = pi {
                                        all_pids.get(k).copied().unwrap_or(0)
                                    } else {
                                        all_pids.first().copied().unwrap_or(0)
                                    };
                                    (
                                        label, exe, pid, cmd, cpu, mem, disk, disk_read, disk_write, net, gpu, gpu_mem, indent, sel_key, path,
                                        g_exe, all_pids, target_pid, exp, is_exp, None,
                                    )
                                }
                                FlatRow::TreeItem { raw_idx, depth, has_children, is_expanded } => {
                                    let x = &self.all_raw_procs[raw_idx];
                                    let indent = (depth as f32) * 18.0 + 30.0;
                                    let label = x.exe.trim_end_matches(".exe").to_string();
                                    (
                                        label,
                                        x.exe.clone(),
                                        x.pid.to_string(),
                                        x.cmd.clone(),
                                        x.cpu,
                                        x.mem,
                                        x.disk,
                                        x.disk_read,
                                        x.disk_write,
                                        x.net,
                                        x.gpu,
                                        x.gpu_mem,
                                        indent,
                                        Sel::Pid(x.pid),
                                        x.path.clone(),
                                        x.exe.clone(),
                                        vec![x.pid],
                                        x.pid,
                                        has_children,
                                        is_expanded,
                                        Some(x.pid),
                                    )
                                }
                            };

                    let (rect, resp) = ui.allocate_exact_size(egui::vec2(table_w, 35.0), Sense::click());
                    let p = ui.painter_at(rect);

                    let eco = self.efficient.contains(&target_pid);
                    let is_svc = self.service_pids.contains(&target_pid) || all_pids.iter().any(|p| self.service_pids.contains(p));
                    let cat = classify_proc(&g_exe, &path, target_pid, is_svc);
                    let is_dead = !all_pids.is_empty() && all_pids.iter().all(|p| self.dead_procs.contains_key(p));
                    let is_new = self.new_pids.contains_key(&target_pid) || all_pids.iter().any(|p| self.new_pids.contains_key(p));

                    let (cat_bg, cat_bar) = if is_dead {
                        (
                            Color32::from_rgba_unmultiplied(255, 65, 65, 60),
                            Some(Color32::from_rgb(255, 70, 70)),
                        )
                    } else if is_new {
                        (
                            Color32::from_rgba_unmultiplied(0, 230, 100, 48),
                            Some(Color32::from_rgb(0, 230, 100)),
                        )
                    } else if self.procexp_colors {
                        if eco {
                            (
                                Color32::from_rgba_unmultiplied(80, 200, 120, 24),
                                Some(Color32::from_rgb(0x50, 0xc8, 0x78)),
                            )
                        } else {
                            match cat {
                                ProcCategory::User => (
                                    Color32::from_rgba_unmultiplied(64, 160, 255, 22),
                                    Some(Color32::from_rgb(0x40, 0xaa, 0xff)),
                                ),
                                ProcCategory::Service => (
                                    Color32::from_rgba_unmultiplied(255, 105, 180, 24),
                                    Some(Color32::from_rgb(0xff, 0x69, 0xb4)),
                                ),
                                ProcCategory::System => (
                                    Color32::from_rgba_unmultiplied(187, 102, 255, 24),
                                    Some(Color32::from_rgb(0xbb, 0x66, 0xff)),
                                ),
                                ProcCategory::Uwp => (
                                    Color32::from_rgba_unmultiplied(32, 219, 184, 22),
                                    Some(Color32::from_rgb(0x20, 0xdb, 0xb8)),
                                ),
                                ProcCategory::Normal => (Color32::TRANSPARENT, None),
                            }
                        }
                    } else {
                        (Color32::TRANSPARENT, None)
                    };

                    let selected = self.sel.as_ref() == Some(&sel_key);
                    let row_rect = rect.shrink2(egui::vec2(2.0, 1.0));
                    if selected {
                        p.rect_filled(row_rect, 4.0, theme::NAV_SELECTED);
                        let bar = Rect::from_min_size(
                            row_rect.left_center() - egui::vec2(0.0, 8.0),
                            egui::vec2(3.0, 16.0),
                        );
                        p.rect_filled(bar, 1.5, theme::ACCENT);
                    } else if resp.hovered() {
                        p.rect_filled(row_rect, 4.0, theme::NAV_HOVER);
                        if let Some(bar_c) = cat_bar {
                            let bar = Rect::from_min_size(
                                row_rect.left_center() - egui::vec2(0.0, 7.0),
                                egui::vec2(2.5, 14.0),
                            );
                            p.rect_filled(bar, 1.25, bar_c);
                        }
                    } else {
                        if cat_bg != Color32::TRANSPARENT {
                            p.rect_filled(row_rect, 4.0, cat_bg);
                        }
                        if i % 2 == 1 {
                            p.rect_filled(
                                row_rect,
                                4.0,
                                Color32::from_rgba_unmultiplied(255, 255, 255, 10),
                            );
                        }
                        if let Some(bar_c) = cat_bar {
                            let bar = Rect::from_min_size(
                                row_rect.left_center() - egui::vec2(0.0, 7.0),
                                egui::vec2(2.5, 14.0),
                            );
                            p.rect_filled(bar, 1.25, bar_c);
                        }
                    }

                    // Horizontal bottom row divider line
                    p.line_segment(
                        [
                            Pos2::new(rect.left(), rect.bottom()),
                            Pos2::new(rect.left() + table_w, rect.bottom()),
                        ],
                        Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 15)),
                    );
                    let y = rect.center().y;
                    let x0 = rect.left();
                    if expandable {
                        let arrow = if is_tree_expanded { "▾" } else { "▸" };
                        p.text(
                            Pos2::new(x0 + indent - 16.0, y),
                            Align2::LEFT_CENTER,
                            arrow,
                            FontId::proportional(11.0),
                            theme::TEXT_DIM,
                        );
                    }
                    let is_suspended = target_pid > 0 && self.suspended_pids.contains(&target_pid);
                    let is_watchdog = target_pid > 0 && self.sustained_high_usage.contains_key(&target_pid);
                    let shown = if is_suspended {
                        format!("{label}  ⏸ (Suspenso)")
                    } else if is_watchdog {
                        format!("{label}  ⚠️ (Consumo Crítico)")
                    } else if eco {
                        format!("{label}  \u{EC42}")
                    } else {
                        label.clone()
                    };

                    // Paint program icon or generic process fallback icon
                    let icon_tex = self
                        .icons
                        .get(&g_exe)
                        .and_then(|opt| opt.as_ref())
                        .or(self.generic_icon.as_ref());
                    let icon_x = x0 + indent;
                    if let Some(tex) = icon_tex {
                        let icon_rect =
                            Rect::from_center_size(Pos2::new(icon_x + 9.0, y), egui::vec2(18.0, 18.0));
                        p.image(
                            tex.id(),
                            icon_rect,
                            Rect::from_min_max(Pos2::new(0.0, 0.0), Pos2::new(1.0, 1.0)),
                            Color32::WHITE,
                        );
                    }

                    // Column 0: Nome
                    {
                        let label_offset = indent + 24.0;
                        let col_w = self.col_widths[0];
                        let max_text_w = (col_w - label_offset - 8.0).max(10.0);
                        let cell_rect = Rect::from_min_max(
                            Pos2::new(x0 + xs[0], rect.top()),
                            Pos2::new(x0 + xs[1], rect.bottom()),
                        );
                        let truncated = ellipsize(ui, &shown, &font_normal, max_text_w);
                        let p_cell = ui.painter().with_clip_rect(cell_rect);
                        p_cell.text(
                            Pos2::new(x0 + xs[0] + label_offset, y),
                            Align2::LEFT_CENTER,
                            truncated,
                            font_normal.clone(),
                            theme::TEXT,
                        );
                        p.line_segment(
                            [
                                Pos2::new(cell_rect.right(), rect.top()),
                                Pos2::new(cell_rect.right(), rect.bottom()),
                            ],
                            Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 20)),
                        );
                    }

                    // Columns 1, 2, 3: Nome do processo, PID, Linha de comando
                    let info_cols: [(usize, &str, Color32); 3] = [
                        (1, &exe, theme::TEXT),
                        (2, &pid, theme::TEXT_DIM),
                        (3, &cmd, theme::TEXT_DIM),
                    ];
                    for &(col_idx, t, color) in &info_cols {
                        let col_w = self.col_widths[col_idx];
                        let max_text_w = (col_w - 18.0).max(10.0);
                        let cell_rect = Rect::from_min_max(
                            Pos2::new(x0 + xs[col_idx], rect.top()),
                            Pos2::new(x0 + xs[col_idx + 1], rect.bottom()),
                        );
                        let truncated = ellipsize(ui, t, &font_normal, max_text_w);
                        let p_cell = ui.painter().with_clip_rect(cell_rect);
                        p_cell.text(
                            Pos2::new(x0 + xs[col_idx] + 10.0, y),
                            Align2::LEFT_CENTER,
                            truncated,
                            font_normal.clone(),
                            color,
                        );
                        p.line_segment(
                            [
                                Pos2::new(cell_rect.right(), rect.top()),
                                Pos2::new(cell_rect.right(), rect.bottom()),
                            ],
                            Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 20)),
                        );

                        if col_idx == 2 && target_pid > 0 {
                            ui.interact(
                                cell_rect,
                                ui.id().with(("pid_tip", target_pid, i)),
                                Sense::hover(),
                            )
                            .on_hover_ui(|ui| {
                                if let Some(p_info) = self.all_raw_procs.iter().find(|p| p.pid == target_pid) {
                                    let uptime_str = if p_info.start_time > 0 {
                                        let now_secs = std::time::SystemTime::now()
                                            .duration_since(std::time::UNIX_EPOCH)
                                            .map(|d| d.as_secs())
                                            .unwrap_or(0);
                                        if now_secs >= p_info.start_time {
                                            let diff = now_secs - p_info.start_time;
                                            let h = diff / 3600;
                                            let m = (diff % 3600) / 60;
                                            let s = diff % 60;
                                            format!("{:02}:{:02}:{:02}", h, m, s)
                                        } else {
                                            "Recente".to_string()
                                        }
                                    } else {
                                        "-".to_string()
                                    };
                                    let tip = format!(
                                        "PID: {}\nThreads: {}\nHandles: {}\nFalhas de Página: {}\nTempo de Execução: {}",
                                        target_pid, p_info.threads, p_info.handles, p_info.page_faults, uptime_str
                                    );
                                    ui.label(egui::RichText::new(tip).monospace().size(11.5));
                                }
                            });
                        }

                        if col_idx == 3 && !t.is_empty() {
                            let tip = t.to_string();
                            ui.interact(
                                cell_rect,
                                ui.id().with(("cmd_tip", target_pid, i)),
                                Sense::hover(),
                            )
                            .on_hover_ui(move |ui| {
                                ui.label(egui::RichText::new(tip).monospace().size(11.5));
                            });
                        }
                    }

                    // Column 4 (Optional): VirusTotal scanner result (placed BEFORE resource values)
                    if vt.enabled {
                        let col_idx = 4;
                        let cell_rect = Rect::from_min_max(
                            Pos2::new(x0 + xs[col_idx], rect.top()),
                            Pos2::new(x0 + xs[col_idx + 1], rect.bottom()),
                        );
                        let (vt_text, vt_color, vt_sha): (String, Color32, Option<String>) =
                            match vt.get_result(&path) {
                                None | Some(crate::virustotal::VtScanResult::Queued) => {
                                    ("Aguardando...".to_string(), theme::TEXT_DIM, None)
                                }
                                Some(crate::virustotal::VtScanResult::Scanning) => (
                                    "Analisando...".to_string(),
                                    Color32::from_rgb(0xfc, 0xc4, 0x19),
                                    None,
                                ),
                                Some(crate::virustotal::VtScanResult::Clean {
                                    positives,
                                    total,
                                    sha256,
                                }) => (
                                    format!("{positives}/{total} Limpo"),
                                    Color32::from_rgb(0x58, 0xd6, 0x8d),
                                    Some(sha256),
                                ),
                                Some(crate::virustotal::VtScanResult::Detected {
                                    positives,
                                    total,
                                    sha256,
                                }) => (
                                    format!("{positives}/{total} Ameaça"),
                                    Color32::from_rgb(0xff, 0x6b, 0x6b),
                                    Some(sha256),
                                ),
                                Some(crate::virustotal::VtScanResult::NotFound { sha256 }) => {
                                    ("Não listado".to_string(), theme::TEXT_DIM, Some(sha256))
                                }
                                Some(crate::virustotal::VtScanResult::RateLimited) => (
                                    "Aguardando cota...".to_string(),
                                    Color32::from_rgb(0xfc, 0xc4, 0x19),
                                    None,
                                ),
                                Some(crate::virustotal::VtScanResult::Error(_)) => (
                                    "Erro API".to_string(),
                                    Color32::from_rgb(0xff, 0x6b, 0x6b),
                                    None,
                                ),
                            };
                        let max_text_w = (self.col_widths[col_idx] - 18.0).max(10.0);
                        let truncated = ellipsize(ui, &vt_text, &font_normal, max_text_w);
                        let p_cell = ui.painter().with_clip_rect(cell_rect);
                        let text_galley = p_cell.text(
                            Pos2::new(x0 + xs[col_idx] + 10.0, y),
                            Align2::LEFT_CENTER,
                            truncated,
                            font_normal.clone(),
                            vt_color,
                        );
                        if let Some(sha) = vt_sha {
                            let vt_resp = ui.interact(
                                cell_rect,
                                ui.id().with(("vt_proc_cell", pid, &path)),
                                Sense::click(),
                            );
                            if vt_resp.hovered() {
                                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                                p_cell.line_segment(
                                    [
                                        Pos2::new(text_galley.left(), text_galley.bottom() + 1.0),
                                        Pos2::new(text_galley.right(), text_galley.bottom() + 1.0),
                                    ],
                                    Stroke::new(1.0, vt_color),
                                );
                            }
                            if vt_resp
                                .on_hover_text(crate::i18n::tr3(
                                    "Clique para abrir o relatório no VirusTotal",
                                    "Click to open report on VirusTotal",
                                    "Haz clic para abrir el informe en VirusTotal",
                                ))
                                .clicked()
                            {
                                let url = format!("https://www.virustotal.com/gui/file/{sha}");
                                let _ = native::run_command(&url);
                            }
                        }
                        p.line_segment(
                            [
                                Pos2::new(cell_rect.right(), rect.top()),
                                Pos2::new(cell_rect.right(), rect.bottom()),
                            ],
                            Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 20)),
                        );
                    }

                    // Resource values: CPU, Memória, Disco, Rede, GPU (docked on the right side)
                    let mem_pct = mem as f32 / total_mem * 100.0;
                    let mem_text = match mem_display {
                        MetricDisplay::Percentage => fmt_pct(mem_pct, "%"),
                        MetricDisplay::Value => {
                            let mb = mem as f32 / 1_048_576.0;
                            if mb >= 0.1 {
                                format!("{:.1} MB", mb).replace('.', ",")
                            } else {
                                format!("{:.0} KB", mem as f32 / 1024.0)
                            }
                        }
                    };

                    let disk_text = if self.show_disk_breakdown {
                        format!("L:{:.1} G:{:.1}", disk_read, disk_write).replace('.', ",")
                    } else {
                        match disk_display {
                            MetricDisplay::Percentage => {
                                let pct = (disk / 20.0 * 100.0).clamp(0.0, 100.0);
                                fmt_pct(pct, "%")
                            }
                            MetricDisplay::Value => {
                                if disk >= 0.1 {
                                    format!("{:.1} MB/s", disk).replace('.', ",")
                                } else {
                                    "0 MB/s".to_string()
                                }
                            }
                        }
                    };

                    let net_text = match net_display {
                        MetricDisplay::Percentage => {
                            let pct = if self.net_total_mbps > 0.05 {
                                (net / self.net_total_mbps * 100.0).clamp(0.0, 100.0)
                            } else {
                                (net / 10.0 * 100.0).clamp(0.0, 100.0)
                            };
                            fmt_pct(pct, "%")
                        }
                        MetricDisplay::Value => {
                            if net >= 0.1 {
                                format!("{:.1} Mbps", net).replace('.', ",")
                            } else if net > 0.005 {
                                format!("{:.2} Mbps", net).replace('.', ",")
                            } else {
                                "0 Mbps".to_string()
                            }
                        }
                    };

                    let gpu_text = match gpu_display {
                        MetricDisplay::Percentage => fmt_pct(gpu, "%"),
                        MetricDisplay::Value => {
                            let mb = gpu_mem as f32 / 1_048_576.0;
                            if mb >= 1.0 {
                                format!("{:.1} MB", mb).replace('.', ",")
                            } else if mb >= 0.1 {
                                format!("{:.0} KB", gpu_mem as f32 / 1024.0)
                            } else {
                                "0 MB".to_string()
                            }
                        }
                    };

                    let vals: [(String, f32); 5] = [
                        (fmt_pct(cpu, "%"), cpu / 50.0),
                        (mem_text, mem_pct / 20.0),
                        (disk_text, disk / 10.0),
                        (net_text, net / 5.0),
                        (gpu_text, gpu / 50.0),
                    ];
                    let metric_base_col = if vt.enabled { 5 } else { 4 };
                    for (m, (text, heat)) in vals.iter().enumerate() {
                        let col_idx = metric_base_col + m;
                        let cell = Rect::from_min_max(
                            Pos2::new(x0 + xs[col_idx], rect.top()),
                            Pos2::new(x0 + xs[col_idx + 1], rect.bottom()),
                        );
                        let col = if *heat > 0.03 {
                            theme::lerp(theme::HEAT_BASE, theme::HEAT_MAX, *heat)
                        } else {
                            Color32::TRANSPARENT
                        };
                        if col != Color32::TRANSPARENT {
                            p.rect_filled(cell.shrink2(egui::vec2(2.0, 3.0)), 4.0, col);
                        }
                        let clip_cell = cell.shrink2(egui::vec2(3.0, 1.0));
                        let p_cell = p.with_clip_rect(clip_cell);

                        // Real-time mini sparklines for all metric columns (Windows 11 Fluent style)
                        if self.show_column_charts && cell.width() >= 64.0 {
                            let hist_opt = if matches!(sel_key, Sel::Group(_)) {
                                self.group_histories.get(&g_exe).map(|arr| &arr[m])
                            } else if target_pid > 0 {
                                self.proc_histories.get(&target_pid).map(|arr| &arr[m])
                            } else {
                                self.group_histories.get(&g_exe).map(|arr| &arr[m])
                            };
                            if let Some(hist) = hist_opt {
                                let (chart_color, min_max) = match m {
                                    0 => (theme::ACCENT, 15.0f32),                        // CPU: Cyan/Blue
                                    1 => (Color32::from_rgb(0xbb, 0x86, 0xfc), 50.0f32), // Mem: Purple/Violet
                                    2 => (Color32::from_rgb(0x20, 0xdb, 0xb8), 1.0f32),  // Disk: Emerald Green
                                    3 => (Color32::from_rgb(0xff, 0xa5, 0x00), 1.0f32),  // Net: Amber/Orange
                                    4 => (Color32::from_rgb(0xf5, 0xc5, 0x18), 15.0f32), // GPU: Yellow/Gold
                                    _ => (theme::ACCENT, 10.0f32),
                                };
                                let spark_w = 26.0f32;
                                let spark_h = 13.0f32;
                                let spark_rect = Rect::from_min_size(
                                    Pos2::new(cell.left() + 5.0, y - spark_h * 0.5),
                                    egui::vec2(spark_w, spark_h),
                                );
                                draw_mini_sparkline(&p_cell, spark_rect, hist, chart_color, min_max);
                            }
                        }

                        let max_val_w = if self.show_column_charts && cell.width() >= 64.0 {
                            (cell.width() - 36.0).max(10.0)
                        } else {
                            (cell.width() - 12.0).max(10.0)
                        };
                        let val_trunc = ellipsize(ui, text, &font_normal, max_val_w);
                        p_cell.text(
                            Pos2::new(cell.right() - 8.0, y),
                            Align2::RIGHT_CENTER,
                            val_trunc,
                            font_normal.clone(),
                            theme::TEXT,
                        );
                        p.line_segment(
                            [Pos2::new(cell.right(), rect.top()), Pos2::new(cell.right(), rect.bottom())],
                            Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 20)),
                        );
                    }

                    if resp.clicked() {
                        actions.push(Action::Select(sel_key.clone()));
                        if target_pid > 0 {
                            clicked_pid = Some(target_pid);
                        }
                        if expandable
                            && let Some(pos) = resp.interact_pointer_pos()
                            && pos.x < x0 + indent + 10.0
                        {
                            if let Some(t_pid) = tree_pid {
                                actions.push(Action::ToggleTree(t_pid));
                            } else {
                                actions.push(Action::Toggle(g_exe.clone()));
                            }
                        }
                    }
                    if resp.double_clicked() && expandable {
                        if let Some(t_pid) = tree_pid {
                            actions.push(Action::ToggleTree(t_pid));
                        } else {
                            actions.push(Action::Toggle(g_exe.clone()));
                        }
                    }
                    let pids: Vec<u32> = match &sel_key {
                        Sel::Pid(p) => vec![*p],
                        Sel::Group(_) => all_pids,
                    };
                    resp.context_menu(|ui| {
                        actions.push(Action::Select(sel_key.clone()));
                        if target_pid > 0 {
                            clicked_pid = Some(target_pid);
                        }
                        if expandable && ui.button("Expandir / recolher").clicked() {
                            if let Some(t_pid) = tree_pid {
                                actions.push(Action::ToggleTree(t_pid));
                            } else {
                                actions.push(Action::Toggle(g_exe.clone()));
                            }
                            ui.close();
                        }
                        if ui.button("\u{E711}  Finalizar tarefa").clicked() {
                            actions.push(Action::Kill(pids.clone()));
                            ui.close();
                        }
                        if target_pid > 0 && ui.button("❌  Finalizar árvore de processos").clicked() {
                            actions.push(Action::KillTree(target_pid));
                            ui.close();
                        }
                        if target_pid > 0 {
                            if self.suspended_pids.contains(&target_pid) {
                                if ui.button("▶  Retomar processo").clicked() {
                                    actions.push(Action::Resume(target_pid));
                                    ui.close();
                                }
                            } else {
                                if ui.button("⏸  Suspender processo").clicked() {
                                    actions.push(Action::Suspend(target_pid));
                                    ui.close();
                                }
                            }
                        }
                        if target_pid > 0 {
                            ui.menu_button("💾  Criar arquivo de despejo (Dump)", |ui| {
                                if ui.button("Minidump (rápido, ~2-10 MB)").clicked() {
                                    actions.push(Action::Dump(target_pid, g_exe.clone()));
                                    ui.close();
                                }
                                if ui.button("Full Dump (memória completa, depuração avançada)").clicked() {
                                    actions.push(Action::DumpFull(target_pid, g_exe.clone()));
                                    ui.close();
                                }
                            });
                        }
                        if target_pid > 0 && !path.is_empty() && ui.button("🔄  Reiniciar processo").clicked() {
                            actions.push(Action::Restart(target_pid, path.clone(), cmd.clone()));
                            ui.close();
                        }
                        if ui.button("\u{EC42}  Modo de eficiência").clicked() {
                            actions.push(Action::Eco(pids.clone()));
                            ui.close();
                        }
                        ui.menu_button("⚡  Definir prioridade de CPU", |ui| {
                            let opts = [
                                ("Tempo real", REALTIME_PRIORITY_CLASS),
                                ("Alta", HIGH_PRIORITY_CLASS),
                                ("Acima do normal", ABOVE_NORMAL_PRIORITY_CLASS),
                                ("Normal (Padrão)", NORMAL_PRIORITY_CLASS),
                                ("Abaixo do normal", BELOW_NORMAL_PRIORITY_CLASS),
                                ("Baixa (Ociosa)", IDLE_PRIORITY_CLASS),
                            ];
                            for (lbl, flag) in opts {
                                if ui.button(lbl).clicked() {
                                    actions.push(Action::SetPriority(pids.clone(), flag, lbl));
                                    ui.close();
                                }
                            }
                        });
                        ui.menu_button("💾  Definir prioridade de E/S (Disco)", |ui| {
                            let opts = [
                                ("Alta", 3u32),
                                ("Normal (Padrão)", 2u32),
                                ("Baixa", 1u32),
                                ("Muito Baixa (Background)", 0u32),
                            ];
                            for (lbl, val) in opts {
                                if ui.button(lbl).clicked() {
                                    actions.push(Action::SetIoPriority(pids.clone(), val, lbl));
                                    ui.close();
                                }
                            }
                        });
                        ui.menu_button("🧠  Definir prioridade de Memória", |ui| {
                            let opts = [
                                ("Normal (5 - Padrão)", 5u32),
                                ("Abaixo do Normal (4)", 4u32),
                                ("Média (3)", 3u32),
                                ("Baixa (2)", 2u32),
                                ("Muito Baixa (1)", 1u32),
                            ];
                            for (lbl, val) in opts {
                                if ui.button(lbl).clicked() {
                                    actions.push(Action::SetMemoryPriority(pids.clone(), val, lbl));
                                    ui.close();
                                }
                            }
                        });
                        ui.menu_button("⚙  Definir afinidade de CPU (Núcleos)", |ui| {
                            let topo = native::get_cpu_core_topology();
                            let all_mask = if topo.total_logical_cores >= 64 { usize::MAX } else { (1usize << topo.total_logical_cores) - 1 };
                            if ui.button(format!("Todos os Núcleos ({})", topo.total_logical_cores)).clicked() {
                                actions.push(Action::SetAffinity(pids.clone(), all_mask, "Todos os Núcleos"));
                                ui.close();
                            }
                            if topo.is_hybrid {
                                if ui.button("🚀  Apenas P-Cores (Desempenho)").clicked() {
                                    actions.push(Action::SetAffinity(pids.clone(), topo.p_core_mask, "Apenas P-Cores"));
                                    ui.close();
                                }
                                if ui.button("🌱  Apenas E-Cores (Eficiência)").clicked() {
                                    actions.push(Action::SetAffinity(pids.clone(), topo.e_core_mask, "Apenas E-Cores"));
                                    ui.close();
                                }
                            } else if topo.total_logical_cores >= 4 {
                                let half = topo.total_logical_cores / 2;
                                let half_mask = (1usize << half) - 1;
                                if ui.button(format!("Primeiros {} Cores", half)).clicked() {
                                    actions.push(Action::SetAffinity(pids.clone(), half_mask, "Primeiros Cores"));
                                    ui.close();
                                }
                            }
                        });
                        ui.separator();
                        if target_pid > 0 && ui.button("\u{EA37}  Ir para detalhes").clicked() {
                            actions.push(Action::JumpDetails(target_pid));
                            ui.close();
                        }
                        if !path.is_empty() && ui.button("\u{E8DA}  Abrir local do arquivo").clicked() {
                            actions.push(Action::Open(path.clone()));
                            ui.close();
                        }
                        if ui.button("\u{E721}  Pesquisar online").clicked() {
                            actions.push(Action::SearchOnline(format!("{} {}", g_exe, label)));
                            ui.close();
                        }
                        if target_pid > 0 && ui.button("\u{E946}  Propriedades").clicked() {
                            actions.push(Action::Props(target_pid));
                            ui.close();
                        }
                        ui.separator();
                        ui.label(egui::RichText::new(format!("Integridade: {}", native::get_process_integrity_level(target_pid))).color(theme::TEXT_DIM).size(11.0));
                        ui.separator();
                        resource_values_menu(
                            ui,
                            &mut mem_display,
                            &mut disk_display,
                            &mut net_display,
                            &mut gpu_display,
                        );
                    });
                }
            }
        }
    });
    self.table_scroll_x = scroll_out.state.offset.x;
        // Splitter / Resize Bar (draggable separator)
        let is_lower_pane_open = self.lower_pane_mode != LowerPaneMode::None || self.show_modules_pane;
        if is_lower_pane_open {
            let (splitter_rect, splitter_resp) = ui.allocate_exact_size(
                egui::vec2(ui.available_width(), 6.0),
                Sense::click_and_drag(),
            );
            if splitter_resp.hovered() || splitter_resp.dragged() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeVertical);
                ui.painter().rect_filled(splitter_rect, 1.0, theme::ACCENT);
            } else {
                ui.painter().line_segment(
                    [
                        Pos2::new(splitter_rect.left(), splitter_rect.center().y),
                        Pos2::new(splitter_rect.right(), splitter_rect.center().y),
                    ],
                    Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 25)),
                );
            }
            if splitter_resp.dragged() {
                let delta = splitter_resp.drag_delta().y;
                self.modules_pane_h = (self.modules_pane_h - delta).clamp(100.0, (total_avail_h - 140.0).max(100.0));
            }
        }

        // Lower Pane: Process Modules (DLLs) and Open Handles
        if is_lower_pane_open {
            if let Some(c_pid) = clicked_pid {
                self.sel = Some(Sel::Pid(c_pid));
            }
            let current_sel_pids = self.sel_pids();
            let sel_pid = current_sel_pids.first().copied();

            if let Some(spid) = sel_pid {
                if self.lower_pane_mode == LowerPaneMode::Modules || (self.lower_pane_mode == LowerPaneMode::None && self.show_modules_pane) {
                    if self.last_module_fetch_pid != Some(spid) {
                        self.selected_proc_modules = native::get_process_modules(spid);
                        if vt.is_active() {
                            for m in &self.selected_proc_modules {
                                if !m.path.is_empty() {
                                    vt.enqueue_path(&m.path);
                                }
                            }
                        }
                        self.sort_current_modules(vt);
                        self.last_module_fetch_pid = Some(spid);
                    }
                } else if self.lower_pane_mode == LowerPaneMode::Handles
                    && self.last_handle_fetch_pid != Some(spid)
                {
                    self.selected_proc_handles = native::get_process_handles(spid);
                    self.last_handle_fetch_pid = Some(spid);
                }
            } else {
                if self.last_module_fetch_pid.is_some() {
                    self.selected_proc_modules.clear();
                    self.last_module_fetch_pid = None;
                }
                if self.last_handle_fetch_pid.is_some() {
                    self.selected_proc_handles.clear();
                    self.last_handle_fetch_pid = None;
                }
            }

            let left_pad = 14.0f32;

            // Top title bar of lower pane
            let (hdr_rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 30.0), Sense::hover());
            let p_mhdr = ui.painter_at(hdr_rect);
            p_mhdr.rect_filled(hdr_rect, 4.0, Color32::from_rgba_unmultiplied(255, 255, 255, 12));

            let proc_name = sel_pid.and_then(|pid| {
                self.all_raw_procs.iter().find(|p| p.pid == pid).map(|p| p.exe.clone())
            }).unwrap_or_else(|| "Nenhum processo selecionado".to_string());

            let title = match sel_pid {
                Some(pid) => format!("Inspeção de {} — PID {}", proc_name, pid),
                None => "Selecione um processo acima para inspecionar módulos e handles".to_string(),
            };
            p_mhdr.text(
                Pos2::new(hdr_rect.left() + left_pad, hdr_rect.center().y),
                Align2::LEFT_CENTER,
                title,
                FontId::proportional(12.5),
                theme::TEXT,
            );

            // Tab Buttons in the Header (Modules vs Handles)
            let tab_modules_rect = Rect::from_min_size(
                Pos2::new(hdr_rect.left() + 320.0, hdr_rect.top() + 3.0),
                egui::vec2(140.0, 24.0),
            );
            let tab_handles_rect = Rect::from_min_size(
                Pos2::new(hdr_rect.left() + 466.0, hdr_rect.top() + 3.0),
                egui::vec2(146.0, 24.0),
            );

            let is_mod = self.lower_pane_mode == LowerPaneMode::Modules || (self.lower_pane_mode == LowerPaneMode::None && self.show_modules_pane);
            let is_hnd = self.lower_pane_mode == LowerPaneMode::Handles;

            let mod_resp = ui.interact(tab_modules_rect, ui.id().with("tab_lower_mod"), Sense::click());
            let hnd_resp = ui.interact(tab_handles_rect, ui.id().with("tab_lower_hnd"), Sense::click());

            if mod_resp.clicked() {
                self.lower_pane_mode = LowerPaneMode::Modules;
                self.show_modules_pane = true;
                if let Some(spid) = sel_pid {
                    self.selected_proc_modules = native::get_process_modules(spid);
                    if vt.is_active() {
                        for m in &self.selected_proc_modules {
                            if !m.path.is_empty() {
                                vt.enqueue_path(&m.path);
                            }
                        }
                    }
                    self.sort_current_modules(vt);
                    self.last_module_fetch_pid = Some(spid);
                }
            }
            if hnd_resp.clicked() {
                self.lower_pane_mode = LowerPaneMode::Handles;
                self.show_modules_pane = true;
                if let Some(spid) = sel_pid {
                    self.selected_proc_handles = native::get_process_handles(spid);
                    self.last_handle_fetch_pid = Some(spid);
                }
            }

            let filter_lower = self.lower_pane_filter.trim().to_lowercase();
            let filtered_modules_indices: Vec<usize> = self.selected_proc_modules
                .iter()
                .enumerate()
                .filter(|(_, m)| filter_lower.is_empty() || m.name.to_lowercase().contains(&filter_lower) || m.path.to_lowercase().contains(&filter_lower))
                .map(|(idx, _)| idx)
                .collect();

            let filtered_handles_indices: Vec<usize> = self.selected_proc_handles
                .iter()
                .enumerate()
                .filter(|(_, h)| filter_lower.is_empty() || h.name.to_lowercase().contains(&filter_lower) || h.type_name.to_lowercase().contains(&filter_lower) || h.access_str.to_lowercase().contains(&filter_lower))
                .map(|(idx, _)| idx)
                .collect();

            let p_ui = ui.painter();
            if is_mod {
                p_ui.rect_filled(tab_modules_rect, 4.0, theme::ACCENT.linear_multiply(0.25));
                p_ui.rect_stroke(tab_modules_rect, 4.0, Stroke::new(1.0, theme::ACCENT), egui::StrokeKind::Inside);
            }
            let mod_label = if !filter_lower.is_empty() {
                format!("\u{E7C4} DLLs ({}/{})", filtered_modules_indices.len(), self.selected_proc_modules.len())
            } else {
                format!("\u{E7C4} DLLs ({})", self.selected_proc_modules.len())
            };
            p_ui.text(
                tab_modules_rect.center(),
                Align2::CENTER_CENTER,
                mod_label,
                FontId::proportional(11.5),
                if is_mod { theme::ACCENT } else { theme::TEXT_DIM },
            );

            if is_hnd {
                p_ui.rect_filled(tab_handles_rect, 4.0, theme::ACCENT.linear_multiply(0.25));
                p_ui.rect_stroke(tab_handles_rect, 4.0, Stroke::new(1.0, theme::ACCENT), egui::StrokeKind::Inside);
            }
            let hnd_label = if !filter_lower.is_empty() {
                format!("\u{E8B7} Handles ({}/{})", filtered_handles_indices.len(), self.selected_proc_handles.len())
            } else {
                format!("\u{E8B7} Handles ({})", self.selected_proc_handles.len())
            };
            p_ui.text(
                tab_handles_rect.center(),
                Align2::CENTER_CENTER,
                hnd_label,
                FontId::proportional(11.5),
                if is_hnd { theme::ACCENT } else { theme::TEXT_DIM },
            );

            // Filter TextEdit in Header
            let filter_rect = Rect::from_min_size(
                Pos2::new(hdr_rect.right() - 250.0, hdr_rect.top() + 4.0),
                egui::vec2(215.0, 22.0),
            );
            let mut filter_ui = ui.new_child(egui::UiBuilder::new().max_rect(filter_rect));
            filter_ui.add(
                egui::TextEdit::singleline(&mut self.lower_pane_filter)
                    .hint_text("🔍 Filtrar DLLs / Handles...")
                    .desired_width(215.0)
            );

            // Close button on right side of header
            let close_rect = Rect::from_min_size(
                Pos2::new(hdr_rect.right() - 26.0, hdr_rect.top() + 3.0),
                egui::vec2(24.0, 24.0),
            );
            let close_resp = ui.interact(close_rect, ui.id().with("close_lower_pane"), Sense::click());
            if close_resp.hovered() {
                ui.painter().rect_filled(close_rect, 4.0, Color32::from_rgba_unmultiplied(255, 255, 255, 25));
            }
            ui.painter().text(
                close_rect.center(),
                Align2::CENTER_CENTER,
                "\u{E711}",
                FontId::proportional(12.0),
                theme::TEXT_DIM,
            );
            if close_resp.clicked() {
                self.lower_pane_mode = LowerPaneMode::None;
                self.show_modules_pane = false;
            }

            if sel_pid.is_none() {
                ui.add_space(16.0);
                ui.vertical_centered(|ui| {
                    ui.label(egui::RichText::new("Nenhum processo selecionado.").size(12.5).color(theme::TEXT_DIM));
                    ui.label(egui::RichText::new("Clique em uma linha de processo acima para ver todos os seus módulos e handles abertos.").size(11.5).color(theme::TEXT_DIM));
                });
            } else if is_mod {
                // RENDER MODULES TABLE
                if self.selected_proc_modules.is_empty() {
                    ui.add_space(16.0);
                    ui.vertical_centered(|ui| {
                        ui.label(egui::RichText::new("Nenhum módulo acessível para este processo (pode requerer privilégios de administrador ou ser um processo protegido).").size(12.0).color(theme::TEXT_DIM));
                    });
                } else {
                    let col_w_name = 200.0f32;
                    let col_w_vt = 130.0f32;
                    let col_w_base = 160.0f32;
                    let col_w_size = 90.0f32;
                    let table_w = ui.available_width().max(840.0);

                    // Columns header bar with sort support
                    let (cols_hdr_rect, _) = ui.allocate_exact_size(egui::vec2(table_w, 26.0), Sense::hover());
                    let p_chdr = ui.painter_at(cols_hdr_rect);
                    p_chdr.rect_filled(cols_hdr_rect, 0.0, Color32::from_rgba_unmultiplied(255, 255, 255, 6));
                    p_chdr.line_segment(
                        [Pos2::new(cols_hdr_rect.left(), cols_hdr_rect.bottom()), Pos2::new(cols_hdr_rect.right(), cols_hdr_rect.bottom())],
                        Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 20)),
                    );

                    let header_cols: [(&str, f32, usize); 5] = [
                        ("Nome do Módulo", col_w_name, 0),
                        ("VirusTotal", col_w_vt, 1),
                        ("Endereço Base", col_w_base, 2),
                        ("Tamanho", col_w_size, 3),
                        ("Caminho Completo", (table_w - left_pad - col_w_name - col_w_vt - col_w_base - col_w_size).max(180.0), 4),
                    ];

                    let mut hx = cols_hdr_rect.left() + left_pad;
                    let mut re_sort = false;
                    for (title, w, col_idx) in header_cols {
                        let col_rect = Rect::from_min_size(Pos2::new(hx, cols_hdr_rect.top()), egui::vec2(w, cols_hdr_rect.height()));
                        let resp = ui.interact(col_rect, ui.id().with(("mod_hdr_col", col_idx)), Sense::click());
                        if resp.hovered() {
                            p_chdr.rect_filled(col_rect, 2.0, Color32::from_rgba_unmultiplied(255, 255, 255, 12));
                        }
                        if resp.clicked() {
                            if self.module_sort_col == col_idx {
                                self.module_sort_desc = !self.module_sort_desc;
                            } else {
                                self.module_sort_col = col_idx;
                                self.module_sort_desc = false;
                            }
                            re_sort = true;
                        }

                        let title_text = if self.module_sort_col == col_idx {
                            let arrow = if self.module_sort_desc { " ▾" } else { " ▴" };
                            format!("{title}{arrow}")
                        } else {
                            title.to_string()
                        };
                        let text_color = if self.module_sort_col == col_idx { theme::ACCENT } else { theme::TEXT_DIM };
                        p_chdr.text(Pos2::new(hx, cols_hdr_rect.center().y), Align2::LEFT_CENTER, title_text, FontId::proportional(11.5), text_color);

                        hx += w;
                        if col_idx < 4 {
                            p_chdr.line_segment(
                                [Pos2::new(hx - 8.0, cols_hdr_rect.top() + 4.0), Pos2::new(hx - 8.0, cols_hdr_rect.bottom() - 4.0)],
                                Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 15)),
                            );
                        }
                    }

                    if re_sort {
                        self.sort_current_modules(vt);
                    }

                    let modules_scroll_h = (modules_pane_h - 30.0 - 26.0 - 10.0).max(60.0);
                    egui::ScrollArea::both()
                        .id_salt("modules_table_scroll")
                        .max_height(modules_scroll_h)
                        .auto_shrink([false, false])
                        .show_rows(ui, 24.0, filtered_modules_indices.len(), |ui, range| {
                            for r_idx in range {
                                let idx = filtered_modules_indices[r_idx];
                                let m = &self.selected_proc_modules[idx];
                                if vt.is_active() && !m.path.is_empty() {
                                    vt.enqueue_path(&m.path);
                                }
                                let (row_rect, row_resp) = ui.allocate_exact_size(egui::vec2(table_w, 24.0), Sense::click());
                                let p_row = ui.painter_at(row_rect);

                                if row_resp.hovered() {
                                    p_row.rect_filled(row_rect, 2.0, Color32::from_rgba_unmultiplied(255, 255, 255, 15));
                                } else if idx % 2 == 1 {
                                    p_row.rect_filled(row_rect, 0.0, Color32::from_rgba_unmultiplied(255, 255, 255, 4));
                                }

                                let mut rx = row_rect.left() + left_pad;
                                let font = FontId::proportional(11.5);

                                // 1. Module Name with [Externo] badge if loaded outside Windows
                                let is_external = !m.path.is_empty() && !m.path.to_lowercase().starts_with("c:\\windows");
                                let mod_display_name = if is_external {
                                    format!("{} [Externo]", m.name)
                                } else {
                                    m.name.clone()
                                };
                                let mod_color = if is_external {
                                    Color32::from_rgb(0xff, 0xc1, 0x07) // Amber/Yellow
                                } else {
                                    theme::TEXT
                                };

                                let clip1 = Rect::from_min_max(Pos2::new(rx, row_rect.top()), Pos2::new(rx + col_w_name - 12.0, row_rect.bottom()));
                                ui.painter().with_clip_rect(clip1).text(Pos2::new(rx, row_rect.center().y), Align2::LEFT_CENTER, &mod_display_name, font.clone(), mod_color);
                                rx += col_w_name;

                                // 2. VirusTotal
                                let (vt_text, vt_color, vt_sha) = if !vt.is_active() {
                                    ("Desativado".to_string(), theme::TEXT_DIM, None)
                                } else if m.path.is_empty() {
                                    ("-".to_string(), theme::TEXT_DIM, None)
                                } else {
                                    match vt.get_result(&m.path) {
                                        None | Some(crate::virustotal::VtScanResult::Queued) => {
                                            ("Aguardando...".to_string(), theme::TEXT_DIM, None)
                                        }
                                        Some(crate::virustotal::VtScanResult::Scanning) => {
                                            ("Analisando...".to_string(), Color32::from_rgb(0xfc, 0xc4, 0x19), None)
                                        }
                                        Some(crate::virustotal::VtScanResult::Clean { positives, total, sha256 }) => (
                                            format!("{positives}/{total} Limpo"),
                                            Color32::from_rgb(0x58, 0xd6, 0x8d),
                                            Some(sha256),
                                        ),
                                        Some(crate::virustotal::VtScanResult::Detected { positives, total, sha256 }) => (
                                            format!("{positives}/{total} Ameaça"),
                                            Color32::from_rgb(0xff, 0x6b, 0x6b),
                                            Some(sha256),
                                        ),
                                        Some(crate::virustotal::VtScanResult::NotFound { sha256 }) => {
                                            ("Não listado".to_string(), theme::TEXT_DIM, Some(sha256))
                                        }
                                        Some(crate::virustotal::VtScanResult::RateLimited) => {
                                            ("Aguardando cota...".to_string(), Color32::from_rgb(0xfc, 0xc4, 0x19), None)
                                        }
                                        Some(crate::virustotal::VtScanResult::Error(_)) => {
                                            ("Erro API".to_string(), Color32::from_rgb(0xff, 0x6b, 0x6b), None)
                                        }
                                    }
                                };
                                let clip_vt = Rect::from_min_max(Pos2::new(rx, row_rect.top()), Pos2::new(rx + col_w_vt - 12.0, row_rect.bottom()));
                                ui.painter().with_clip_rect(clip_vt).text(Pos2::new(rx, row_rect.center().y), Align2::LEFT_CENTER, &vt_text, font.clone(), vt_color);
                                rx += col_w_vt;

                                // 3. Base Address
                                let base_str = format!("0x{:016X}", m.base_addr);
                                let clip2 = Rect::from_min_max(Pos2::new(rx, row_rect.top()), Pos2::new(rx + col_w_base - 12.0, row_rect.bottom()));
                                ui.painter().with_clip_rect(clip2).text(Pos2::new(rx, row_rect.center().y), Align2::LEFT_CENTER, base_str, font.clone(), theme::TEXT_DIM);
                                rx += col_w_base;

                                // 4. Size
                                let kb = m.size_bytes as f32 / 1024.0;
                                let size_str = if kb >= 1024.0 { format!("{:.1} MB", kb / 1024.0) } else { format!("{:.0} KB", kb) };
                                let clip3 = Rect::from_min_max(Pos2::new(rx, row_rect.top()), Pos2::new(rx + col_w_size - 12.0, row_rect.bottom()));
                                ui.painter().with_clip_rect(clip3).text(Pos2::new(rx, row_rect.center().y), Align2::LEFT_CENTER, size_str, font.clone(), theme::TEXT);
                                rx += col_w_size;

                                // 5. Full Path
                                let clip4 = Rect::from_min_max(Pos2::new(rx, row_rect.top()), Pos2::new(row_rect.right() - 8.0, row_rect.bottom()));
                                ui.painter().with_clip_rect(clip4).text(Pos2::new(rx, row_rect.center().y), Align2::LEFT_CENTER, &m.path, font.clone(), theme::TEXT_DIM);

                                if row_resp.double_clicked() && !m.path.is_empty() {
                                    self.open_dll_props = Some(m.clone());
                                }
                                row_resp.context_menu(|ui| {
                                    if !m.path.is_empty() && ui.button("\u{E946}  Propriedades").clicked() {
                                        self.open_dll_props = Some(m.clone());
                                        ui.close();
                                    }
                                    if !m.path.is_empty() && ui.button("\u{E8DA}  Abrir local do arquivo").clicked() {
                                        native::open_location(&m.path);
                                        ui.close();
                                    }
                                    if let Some(sha) = &vt_sha
                                        && ui.button("🌐  Abrir no VirusTotal").clicked()
                                    {
                                        let url = format!("https://www.virustotal.com/gui/file/{}", sha);
                                        let _ = native::run_command(&url);
                                        ui.close();
                                    }
                                    if vt.is_active()
                                        && !m.path.is_empty()
                                        && ui.button("🛡  Reverificar no VirusTotal").clicked()
                                    {
                                        vt.enqueue_path(&m.path);
                                        ui.close();
                                    }
                                    ui.separator();
                                    if let Some(spid) = sel_pid {
                                        if ui.button("❌  Descarregar Módulo (FreeLibrary Remoto)").clicked() {
                                            match native::unload_process_module(spid, m.base_addr) {
                                                Ok(()) => {
                                                    *toast = Some(format!("Módulo {} descarregado com sucesso.", m.name));
                                                }
                                                Err(e) => {
                                                    *toast = Some(format!("Falha ao descarregar módulo: {e}"));
                                                }
                                            }
                                            ui.close();
                                        }
                                        ui.separator();
                                    }
                                    if ui.button("📋  Copiar caminho").clicked() {
                                        ui.ctx().copy_text(m.path.clone());
                                        ui.close();
                                    }
                                    if ui.button("📋  Copiar nome do módulo").clicked() {
                                        ui.ctx().copy_text(m.name.clone());
                                        ui.close();
                                    }
                                    if let Some(sha) = &vt_sha
                                        && ui.button("📋  Copiar Hash SHA-256").clicked()
                                    {
                                        ui.ctx().copy_text(sha.clone());
                                        ui.close();
                                    }
                                    if ui.button("\u{E721}  Pesquisar online").clicked() {
                                        native::search_online(&m.name);
                                        ui.close();
                                    }
                                });
                            }
                        });
                }
            } else {
                // RENDER HANDLES TABLE
                if self.selected_proc_handles.is_empty() {
                    ui.add_space(16.0);
                    ui.vertical_centered(|ui| {
                        ui.label(egui::RichText::new("Nenhum handle acessível para este processo (pode requerer privilégios de administrador ou ser um processo protegido).").size(12.0).color(theme::TEXT_DIM));
                    });
                } else {
                    let col_w_type = 130.0f32;
                    let col_w_access = 140.0f32;
                    let col_w_hval = 90.0f32;

                    let (cols_hdr_rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 26.0), Sense::hover());
                    let p_chdr = ui.painter_at(cols_hdr_rect);
                    p_chdr.rect_filled(cols_hdr_rect, 0.0, Color32::from_rgba_unmultiplied(255, 255, 255, 6));
                    p_chdr.line_segment(
                        [Pos2::new(cols_hdr_rect.left(), cols_hdr_rect.bottom()), Pos2::new(cols_hdr_rect.right(), cols_hdr_rect.bottom())],
                        Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 20)),
                    );

                    let mut cx = cols_hdr_rect.left() + left_pad;
                    p_chdr.text(Pos2::new(cx, cols_hdr_rect.center().y), Align2::LEFT_CENTER, "Tipo de Objeto", FontId::proportional(11.5), theme::TEXT_DIM);
                    cx += col_w_type;
                    p_chdr.line_segment([Pos2::new(cx - 8.0, cols_hdr_rect.top() + 4.0), Pos2::new(cx - 8.0, cols_hdr_rect.bottom() - 4.0)], Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 15)));

                    p_chdr.text(Pos2::new(cx, cols_hdr_rect.center().y), Align2::LEFT_CENTER, "Acesso Concedido", FontId::proportional(11.5), theme::TEXT_DIM);
                    cx += col_w_access;
                    p_chdr.line_segment([Pos2::new(cx - 8.0, cols_hdr_rect.top() + 4.0), Pos2::new(cx - 8.0, cols_hdr_rect.bottom() - 4.0)], Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 15)));

                    p_chdr.text(Pos2::new(cx, cols_hdr_rect.center().y), Align2::LEFT_CENTER, "Handle", FontId::proportional(11.5), theme::TEXT_DIM);
                    cx += col_w_hval;
                    p_chdr.line_segment([Pos2::new(cx - 8.0, cols_hdr_rect.top() + 4.0), Pos2::new(cx - 8.0, cols_hdr_rect.bottom() - 4.0)], Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 15)));

                    p_chdr.text(Pos2::new(cx, cols_hdr_rect.center().y), Align2::LEFT_CENTER, "Nome / Caminho do Objeto", FontId::proportional(11.5), theme::TEXT_DIM);

                    let handles_scroll_h = (modules_pane_h - 30.0 - 26.0 - 10.0).max(60.0);
                    let mut close_handle_req: Option<usize> = None;

                    egui::ScrollArea::both()
                        .id_salt("handles_table_scroll")
                        .max_height(handles_scroll_h)
                        .auto_shrink([false, false])
                        .show_rows(ui, 24.0, filtered_handles_indices.len(), |ui, range| {
                            for r_idx in range {
                                let idx = filtered_handles_indices[r_idx];
                                let h = &self.selected_proc_handles[idx];
                                let (row_rect, row_resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 24.0), Sense::click());
                                let p_row = ui.painter_at(row_rect);

                                if row_resp.hovered() {
                                    p_row.rect_filled(row_rect, 2.0, Color32::from_rgba_unmultiplied(255, 255, 255, 15));
                                } else if idx % 2 == 1 {
                                    p_row.rect_filled(row_rect, 0.0, Color32::from_rgba_unmultiplied(255, 255, 255, 4));
                                }

                                let mut rx = row_rect.left() + left_pad;
                                let font = FontId::proportional(11.5);

                                // Col 1: Tipo
                                let clip1 = Rect::from_min_max(Pos2::new(rx, row_rect.top()), Pos2::new(rx + col_w_type - 12.0, row_rect.bottom()));
                                let type_color = match h.type_name.as_str() {
                                    "File" => Color32::from_rgb(0x40, 0xaa, 0xff),
                                    "Key" => Color32::from_rgb(0x50, 0xc8, 0x78),
                                    "Mutant" => Color32::from_rgb(0xff, 0xa5, 0x00),
                                    "Event" => Color32::from_rgb(0xbb, 0x66, 0xff),
                                    "Section" => Color32::from_rgb(0x20, 0xdb, 0xb8),
                                    _ => theme::TEXT_DIM,
                                };
                                ui.painter().with_clip_rect(clip1).text(Pos2::new(rx, row_rect.center().y), Align2::LEFT_CENTER, &h.type_name, font.clone(), type_color);
                                rx += col_w_type;

                                // Col 2: Acesso Concedido
                                let clip_acc = Rect::from_min_max(Pos2::new(rx, row_rect.top()), Pos2::new(rx + col_w_access - 12.0, row_rect.bottom()));
                                let acc_color = if h.access_str.contains("Controle Total") {
                                    Color32::from_rgb(0xff, 0x6b, 0x6b)
                                } else if h.access_str.contains("Gravação") {
                                    Color32::from_rgb(0xff, 0xa5, 0x00)
                                } else if h.access_str.contains("Leitura") {
                                    Color32::from_rgb(0x58, 0xd6, 0x8d)
                                } else {
                                    theme::TEXT_DIM
                                };
                                ui.painter().with_clip_rect(clip_acc).text(Pos2::new(rx, row_rect.center().y), Align2::LEFT_CENTER, &h.access_str, font.clone(), acc_color);
                                let tip_acc = format!("Acesso: {} (Máscara: 0x{:08X})", h.access_str, h.granted_access);
                                ui.interact(clip_acc, ui.id().with(("h_acc_tip", idx)), Sense::hover())
                                    .on_hover_ui(move |ui| {
                                        ui.label(egui::RichText::new(tip_acc).size(11.0));
                                    });
                                rx += col_w_access;

                                // Col 3: Handle
                                let hval_str = format!("0x{:08X}", h.handle_val);
                                let clip2 = Rect::from_min_max(Pos2::new(rx, row_rect.top()), Pos2::new(rx + col_w_hval - 12.0, row_rect.bottom()));
                                ui.painter().with_clip_rect(clip2).text(Pos2::new(rx, row_rect.center().y), Align2::LEFT_CENTER, hval_str, font.clone(), theme::TEXT_DIM);
                                rx += col_w_hval;

                                // Col 4: Nome / Caminho
                                let clip3 = Rect::from_min_max(Pos2::new(rx, row_rect.top()), Pos2::new(row_rect.right() - 8.0, row_rect.bottom()));
                                ui.painter().with_clip_rect(clip3).text(Pos2::new(rx, row_rect.center().y), Align2::LEFT_CENTER, &h.name, font.clone(), theme::TEXT);

                                if row_resp.double_clicked() && !h.name.is_empty() && std::path::Path::new(&h.name).exists() {
                                    native::open_file_properties(&h.name);
                                }

                                row_resp.context_menu(|ui| {
                                    if ui.button("\u{E711}  Fechar Handle").clicked() {
                                        close_handle_req = Some(h.handle_val);
                                        ui.close();
                                    }
                                    ui.separator();
                                    if !h.name.is_empty() && std::path::Path::new(&h.name).exists() {
                                        if ui.button("\u{E946}  Propriedades").clicked() {
                                            native::open_file_properties(&h.name);
                                            ui.close();
                                        }
                                        if ui.button("\u{E8DA}  Abrir local do arquivo").clicked() {
                                            native::open_location(&h.name);
                                            ui.close();
                                        }
                                        ui.separator();
                                    }
                                    if !h.access_str.is_empty() && ui.button("📋  Copiar acesso concedido").clicked() {
                                        ui.ctx().copy_text(h.access_str.clone());
                                        ui.close();
                                    }
                                    if ui.button("📋  Copiar nome / caminho").clicked() {
                                        ui.ctx().copy_text(h.name.clone());
                                        ui.close();
                                    }
                                    if ui.button("📋  Copiar valor do Handle").clicked() {
                                        ui.ctx().copy_text(format!("0x{:X}", h.handle_val));
                                        ui.close();
                                    }
                                });
                            }
                        });

                    if let Some(hval) = close_handle_req
                        && let Some(spid) = sel_pid
                    {
                        match native::close_remote_handle(spid, hval) {
                            Ok(()) => {
                                self.selected_proc_handles.retain(|h| h.handle_val != hval);
                                *toast = Some(format!("Handle 0x{:X} fechado com sucesso", hval));
                            }
                            Err(e) => {
                                *toast = Some(format!("Erro ao fechar handle: {e}"));
                            }
                        }
                    }
                }
            }
        }

        // Modal Window: Localizar Handle, Arquivo Bloqueado ou DLL (Ctrl + F)
        if self.find_handle_dialog_open {
            let mut open = self.find_handle_dialog_open;
            egui::Window::new("Localizar Handle, Arquivo Bloqueado ou DLL (Ctrl + F)")
                .open(&mut open)
                .default_size([820.0, 480.0])
                .resizable(true)
                .show(ui.ctx(), |ui| {
                    ui.horizontal(|ui| {
                        ui.label(egui::RichText::new("Pesquisar:").strong());
                        let re = ui.add(
                            egui::TextEdit::singleline(&mut self.find_handle_query)
                                .hint_text("Nome do arquivo bloqueado, DLL, chave ou caminho (ex: lock.txt, kernel32, C:\\...)")
                                .desired_width(440.0)
                        );
                        let enter = re.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                        if (enter || ui.button("🔍 Pesquisar").clicked())
                            && !self.find_handle_query.trim().is_empty()
                        {
                            let sys_pids: Vec<(u32, String)> =
                                self.all_raw_procs.iter().map(|p| (p.pid, p.exe.clone())).collect();
                            self.find_unified_results =
                                native::search_handles_and_modules(self.find_handle_query.trim(), &sys_pids);
                        }
                        if ui.button("Limpar").clicked() {
                            self.find_handle_query.clear();
                            self.find_unified_results.clear();
                        }
                    });
                    ui.add_space(4.0);
                    ui.separator();
                    ui.horizontal(|ui| {
                        ui.label(egui::RichText::new(format!("Resultados encontrados: {}", self.find_unified_results.len())).strong());
                        if !self.find_unified_results.is_empty() {
                            ui.label(egui::RichText::new("• Clique com botão direito para Fechar Handle, Finalizar Processo ou Abrir Arquivo").size(11.0).color(theme::TEXT_DIM));
                        }
                    });
                    ui.add_space(4.0);

                    let mut handle_to_close: Option<(u32, usize)> = None;

                    egui::ScrollArea::vertical().show(ui, |ui| {
                        egui::Grid::new("find_handles_grid").striped(true).min_col_width(70.0).show(ui, |ui| {
                            ui.label(egui::RichText::new("Processo").strong());
                            ui.label(egui::RichText::new("PID").strong());
                            ui.label(egui::RichText::new("Tipo").strong());
                            ui.label(egui::RichText::new("Handle").strong());
                            ui.label(egui::RichText::new("Nome / Caminho do Objeto").strong());
                            ui.end_row();

                            for r in &self.find_unified_results {
                                if ui.selectable_label(false, &r.proc_name).clicked() {
                                    actions.push(Action::Select(Sel::Pid(r.pid)));
                                }
                                ui.label(r.pid.to_string());
                                let type_color = match r.item_type.as_str() {
                                    "Bloqueio de Arquivo (Lock)" => Color32::from_rgb(0xff, 0x6b, 0x6b),
                                    "Módulo (DLL)" => Color32::from_rgb(0x40, 0xaa, 0xff),
                                    "Arquivo" => Color32::from_rgb(0x58, 0xd6, 0x8d),
                                    "Chave do Registro" => Color32::from_rgb(0xff, 0xa5, 0x00),
                                    _ => theme::TEXT_DIM,
                                };
                                ui.colored_label(type_color, &r.item_type);

                                let h_str = r.handle_val.map(|h| format!("0x{:X}", h)).unwrap_or_else(|| "-".to_string());
                                ui.label(h_str);

                                let path_resp = ui.selectable_label(false, &r.path);
                                if path_resp.clicked() {
                                    actions.push(Action::Select(Sel::Pid(r.pid)));
                                }
                                if path_resp.double_clicked() && !r.path.is_empty() && std::path::Path::new(&r.path).exists() {
                                    if r.item_type == "Módulo (DLL)" {
                                        let name = std::path::Path::new(&r.path).file_name().and_then(|n| n.to_str()).unwrap_or(&r.name).to_string();
                                        self.open_dll_props = Some(native::ProcessModule {
                                            name,
                                            path: r.path.clone(),
                                            base_addr: 0,
                                            size_bytes: std::fs::metadata(&r.path).map(|md| md.len() as u32).unwrap_or(0),
                                        });
                                    } else {
                                        native::open_file_properties(&r.path);
                                    }
                                }
                                path_resp.context_menu(|ui| {
                                    if let Some(hval) = r.handle_val
                                        && ui.button("\u{E711}  Fechar Handle").clicked()
                                    {
                                        handle_to_close = Some((r.pid, hval));
                                        ui.close();
                                    }
                                    if ui.button("❌  Finalizar Processo").clicked() {
                                        actions.push(Action::Kill(vec![r.pid]));
                                        ui.close();
                                    }
                                    ui.separator();
                                    if !r.path.is_empty() && std::path::Path::new(&r.path).exists() {
                                        if ui.button("\u{E946}  Propriedades").clicked() {
                                            if r.item_type == "Módulo (DLL)" {
                                                let name = std::path::Path::new(&r.path).file_name().and_then(|n| n.to_str()).unwrap_or(&r.name).to_string();
                                                self.open_dll_props = Some(native::ProcessModule {
                                                    name,
                                                    path: r.path.clone(),
                                                    base_addr: 0,
                                                    size_bytes: std::fs::metadata(&r.path).map(|md| md.len() as u32).unwrap_or(0),
                                                });
                                            } else {
                                                native::open_file_properties(&r.path);
                                            }
                                            ui.close();
                                        }
                                        if ui.button("\u{E8DA}  Abrir local do arquivo").clicked() {
                                            native::open_location(&r.path);
                                            ui.close();
                                        }
                                        ui.separator();
                                    }
                                    if ui.button("📋  Copiar caminho").clicked() {
                                        ui.ctx().copy_text(r.path.clone());
                                        ui.close();
                                    }
                                    if ui.button("\u{EA37}  Selecionar processo").clicked() {
                                        actions.push(Action::Select(Sel::Pid(r.pid)));
                                        ui.close();
                                    }
                                });
                                ui.end_row();
                            }
                        });
                    });

                    if let Some((target_pid, hval)) = handle_to_close {
                        match native::close_remote_handle(target_pid, hval) {
                            Ok(()) => {
                                self.find_unified_results.retain(|item| item.handle_val != Some(hval));
                                *toast = Some(format!("Handle 0x{:X} no PID {} fechado com sucesso", hval, target_pid));
                            }
                            Err(e) => {
                                *toast = Some(format!("Erro ao fechar handle: {e}"));
                            }
                        }
                    }
                });
            self.find_handle_dialog_open = open;
        }

        self.mem_display = mem_display;
        self.disk_display = disk_display;
        self.net_display = net_display;
        self.gpu_display = gpu_display;

        for a in actions {
            match a {
                Action::Select(s) => self.sel = Some(s),
                Action::Toggle(e) => {
                    if !self.expanded.remove(&e) {
                        self.expanded.insert(e);
                    }
                }
                Action::ToggleTree(pid) => {
                    if !self.tree_collapsed.remove(&pid) {
                        self.tree_collapsed.insert(pid);
                    }
                }
                Action::Kill(pids) => {
                    let (mut ok, mut err) = (0, None);
                    for p in &pids {
                        match native::kill(*p) {
                            Ok(()) => ok += 1,
                            Err(e) => err = Some(e),
                        }
                    }
                    *toast = Some(match err {
                        None => format!("{ok} processo(s) finalizado(s)."),
                        Some(e) => format!("{ok} finalizado(s); falha: {e}"),
                    });
                }
                Action::KillTree(root_pid) => {
                    *toast = Some(match native::kill_process_tree(root_pid) {
                        Ok(count) => format!("Árvore finalizada: {count} processo(s) encerrado(s)."),
                        Err(e) => format!("Falha ao finalizar árvore: {e}"),
                    });
                }
                Action::Suspend(pid) => {
                    *toast = Some(match native::suspend_process(pid) {
                        Ok(()) => {
                            self.suspended_pids.insert(pid);
                            format!("Processo {pid} suspenso com sucesso.")
                        }
                        Err(e) => format!("Falha ao suspender {pid}: {e}"),
                    });
                }
                Action::Resume(pid) => {
                    *toast = Some(match native::resume_process(pid) {
                        Ok(()) => {
                            self.suspended_pids.remove(&pid);
                            format!("Processo {pid} retomado com sucesso.")
                        }
                        Err(e) => format!("Falha ao retomar {pid}: {e}"),
                    });
                }
                Action::Dump(pid, exe) => {
                    *toast = Some(match native::create_process_dump(pid, &exe) {
                        Ok(p) => format!("Arquivo de despejo criado: {p}"),
                        Err(e) => format!("Falha ao criar dump: {e}"),
                    });
                }
                Action::DumpFull(pid, exe) => {
                    *toast = Some(match native::create_process_dump_ex(pid, &exe, true) {
                        Ok(p) => format!("Arquivo de despejo completo criado: {p}"),
                        Err(e) => format!("Falha ao criar dump completo: {e}"),
                    });
                }
                Action::Restart(pid, path, cmd) => {
                    *toast = Some(match native::restart_process(pid, &path, &cmd) {
                        Ok(()) => format!("Processo {pid} reiniciado com sucesso."),
                        Err(e) => format!("Falha ao reiniciar processo: {e}"),
                    });
                }
                Action::ExportCsv => {
                    let desktop = std::env::var("USERPROFILE")
                        .map(|p| std::path::PathBuf::from(format!(r"{}\Desktop", p)))
                        .unwrap_or_else(|_| std::path::PathBuf::from("."));
                    let ts = std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map(|d| d.as_secs())
                        .unwrap_or(0);
                    let file_name = format!("processos_{ts}.csv");
                    let target_path = desktop.join(&file_name);
                    let mut content = String::from("PID;Processo;Linha de Comando;CPU (%);Memória (MB);Disco (MB/s);Rede (Mbps);GPU (%);Nível de Integridade;Caminho\n");
                    for p in &self.all_raw_procs {
                        let integrity = native::get_process_integrity_level(p.pid);
                        content.push_str(&format!(
                            "{};\"{}\";\"{}\";{:.1};{:.1};{:.2};{:.2};{:.1};\"{}\";\"{}\"\n",
                            p.pid,
                            p.exe.replace('"', "\"\""),
                            p.cmd.replace('"', "\"\""),
                            p.cpu,
                            p.mem as f32 / 1_048_576.0,
                            p.disk,
                            p.net,
                            p.gpu,
                            integrity,
                            p.path.replace('"', "\"\""),
                        ));
                    }
                    match std::fs::write(&target_path, content.as_bytes()) {
                        Ok(_) => *toast = Some(format!("Lista exportada: {}", target_path.display())),
                        Err(e) => *toast = Some(format!("Erro ao exportar CSV: {e}")),
                    }
                }
                Action::Eco(pids) => {
                    let on = !pids.iter().all(|p| self.efficient.contains(p));
                    let mut err = None;
                    for p in &pids {
                        match native::set_efficiency(*p, on) {
                            Ok(()) => {
                                if on {
                                    self.efficient.insert(*p);
                                } else {
                                    self.efficient.remove(p);
                                }
                            }
                            Err(e) => err = Some(e),
                        }
                    }
                    *toast = Some(match err {
                        None => format!("Modo de eficiência {}.", if on { "ativado" } else { "desativado" }),
                        Some(e) => format!("Modo de eficiência: {e}"),
                    });
                }
                Action::SetPriority(pids, flag, lbl) => {
                    let mut ok = 0;
                    for p in &pids {
                        if native::set_priority(*p, flag).is_ok() {
                            ok += 1;
                        }
                    }
                    *toast = Some(format!("Prioridade alterada para '{lbl}' em {ok} processo(s)."));
                }
                Action::SetIoPriority(pids, prio, lbl) => {
                    let mut ok = 0;
                    for p in &pids {
                        if native::set_process_io_priority(*p, prio).is_ok() {
                            ok += 1;
                        }
                    }
                    *toast = Some(format!("Prioridade de E/S (Disco) alterada para '{lbl}' em {ok} processo(s)."));
                }
                Action::SetMemoryPriority(pids, prio, lbl) => {
                    let mut ok = 0;
                    for p in &pids {
                        if native::set_process_memory_priority(*p, prio).is_ok() {
                            ok += 1;
                        }
                    }
                    *toast = Some(format!("Prioridade de Memória alterada para '{lbl}' em {ok} processo(s)."));
                }
                Action::SetAffinity(pids, mask, lbl) => {
                    let mut ok = 0;
                    for p in &pids {
                        if native::set_process_affinity(*p, mask).is_ok() {
                            ok += 1;
                        }
                    }
                    *toast = Some(format!("Afinidade de CPU definida ({lbl}) em {ok} processo(s)."));
                }
                Action::Open(p) => native::open_location(&p),
                Action::Props(pid) => self.open_props_pid = Some(pid),
                Action::SearchOnline(q) => native::search_online(&q),
                Action::JumpDetails(pid) => self.jump_to_pid = Some(pid),
            }
        }
        new_task
    }
}

fn resource_values_menu(
    ui: &mut egui::Ui,
    mem: &mut MetricDisplay,
    disk: &mut MetricDisplay,
    net: &mut MetricDisplay,
    gpu: &mut MetricDisplay,
) {
    use crate::i18n::{t, tr3};
    let pct_lbl = tr3("Porcentagem", "Percentage", "Porcentaje");
    let val_lbl = t("Valores");
    ui.label(egui::RichText::new(tr3("Valores do recurso", "Resource values", "Valores de recursos")).strong());
    ui.separator();
    ui.menu_button(t("Memória"), |ui| {
        ui.radio_value(mem, MetricDisplay::Percentage, pct_lbl);
        ui.radio_value(mem, MetricDisplay::Value, val_lbl);
    });
    ui.menu_button(t("Disco"), |ui| {
        ui.radio_value(disk, MetricDisplay::Percentage, pct_lbl);
        ui.radio_value(disk, MetricDisplay::Value, val_lbl);
    });
    ui.menu_button(t("Rede"), |ui| {
        ui.radio_value(net, MetricDisplay::Percentage, pct_lbl);
        ui.radio_value(net, MetricDisplay::Value, val_lbl);
    });
    ui.menu_button(t("GPU"), |ui| {
        ui.radio_value(gpu, MetricDisplay::Percentage, pct_lbl);
        ui.radio_value(gpu, MetricDisplay::Value, val_lbl);
    });
}

/// Fast single-pass truncation with ellipsis (`…`) if text exceeds `max_width`.
pub fn ellipsize(ui: &egui::Ui, text: &str, font: &FontId, max_width: f32) -> String {
    if text.is_empty() {
        return String::new();
    }
    // Fast heuristic: if string is short enough that even wide glyphs fit, skip layout
    if (text.len() as f32) * (font.size * 0.62) <= max_width {
        return text.to_string();
    }
    let painter = ui.painter();
    let full_galley = painter.layout_no_wrap(text.to_string(), font.clone(), Color32::WHITE);
    if full_galley.size().x <= max_width {
        return text.to_string();
    }

    let ellipsis = "…";
    let avail_w = max_width - font.size * 0.75;
    if avail_w <= 0.0 {
        return ellipsis.to_string();
    }

    // Use glyph positions from the already-computed galley when available
    if let Some(row) = full_galley.rows.first() {
        let mut take_chars = 0usize;
        for g in &row.glyphs {
            if g.pos.x + g.size().x <= avail_w {
                take_chars += 1;
            } else {
                break;
            }
        }
        let prefix: String = text.chars().take(take_chars).collect();
        return format!("{}{}", prefix, ellipsis);
    }

    text.to_string()
}

fn fmt_pct(v: f32, unit: &str) -> String {
    if v <= 0.04 {
        format!("0{unit}")
    } else if v < 10.0 {
        format!("{:.1}{unit}", v).replace('.', ",")
    } else {
        format!("{:.0}{unit}", v)
    }
}
