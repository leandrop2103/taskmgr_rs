#![windows_subsystem = "windows"]

mod autoruns;
mod config;
mod events;
mod gpu;
mod hw_health;
mod i18n;
mod lasso;
mod mesa;
mod native;
mod perf;
mod procexp_props;
mod procs;
mod reliability;
mod report;
mod resmon;
mod tabs;
mod theme;
mod tray;
mod updater;
mod virustotal;

use eframe::egui;
use std::time::{Duration, Instant};
use theme::BtnKind;
use updater::{APP_VERSION, UpdateStatus, Updater};
use virustotal::VtScanner;

const APP_ICON_RGBA: &[u8] = include_bytes!("../assets/app_icon_64.rgba");

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    Processes,
    Performance,
    ResmonMemory,
    ResmonDisk,
    ResmonNetwork,
    Reliability,
    Hardware,
    Events,
    History,
    Startup,
    Users,
    Details,
    Services,
    Logon,
    ScheduledTasks,
    Settings,
}

impl Tab {
    const ALL: [(Tab, &'static str, &'static str); 15] = [
        (Tab::Processes, "\u{EDA2}", "Processos"),
        (Tab::Performance, "\u{E9D9}", "Desempenho"),
        (Tab::ResmonMemory, "\u{E964}", "Memória (ResMon)"),
        (Tab::ResmonDisk, "\u{EDA4}", "Disco (ResMon)"),
        (Tab::ResmonNetwork, "\u{E774}", "Rede (ResMon)"),
        (Tab::Reliability, "\u{E95E}", "Confiabilidade"),
        (Tab::Hardware, "\u{E950}", "Saúde & Limpeza"),
        (Tab::Events, "\u{E9D5}", "Eventos de Processos"),
        (Tab::History, "\u{E81C}", "Histórico de aplicativos"),
        (Tab::Startup, "\u{F156}", "Aplicativos de inicialização"),
        (Tab::Users, "\u{E716}", "Usuários"),
        (Tab::Details, "\u{EA37}", "Detalhes"),
        (Tab::Services, "\u{EA86}", "Serviços"),
        (Tab::Logon, "\u{E77B}", "Logon"),
        (Tab::ScheduledTasks, "\u{E787}", "Tarefas Agendadas"),
    ];
}

pub struct App {
    tab: Tab,
    sidebar_open: bool,
    search: String,
    sys: sysinfo::System,
    users: sysinfo::Users,
    disks: sysinfo::Disks,
    nets: sysinfo::Networks,
    gpu: gpu::Gpu,
    last_refresh: Instant,
    last_dt: f32,
    procs: procs::ProcState,
    perf: perf::PerfState,
    history: tabs::HistoryState,
    startup: tabs::StartupState,
    users_tab: tabs::UsersState,
    details: tabs::DetailsState,
    services: tabs::ServicesState,
    logon: autoruns::LogonState,
    scheduled_tasks: autoruns::ScheduledTasksState,
    settings: tabs::Settings,
    updater: Updater,
    vt: VtScanner,
    app_icon_tex: Option<egui::TextureHandle>,
    on_top_applied: bool,
    toast: Option<String>,
    toast_at: Instant,
    new_task: Option<String>,
    new_task_admin: bool,
    props_win: Option<procexp_props::ProcPropsWindow>,
    dll_props_win: Option<procexp_props::DllPropsWindow>,
    resmon_mem: resmon::ResmonMemoryState,
    resmon_disk: resmon::ResmonDiskState,
    resmon_net: resmon::ResmonNetworkState,
    reliability: reliability::ReliabilityState,
    hw_health: hw_health::HardwareHealthState,
    events: events::ProcessEventsState,
    picking_window: bool,
    picking_armed: bool,
    mini_mode: bool,
    saved_window_size: Option<egui::Vec2>,
    pub probalance: lasso::ProBalanceEngine,
    pub rules_engine: lasso::ProcessRulesEngine,
    game_power: lasso::GamePowerManager,
    tray: tray::TrayManager,
    last_ram_alert: Option<Instant>,
    last_suspicious_alert: Option<Instant>,
    allow_quit: bool,
    applied_theme: config::ThemeMode,
    start_hidden_pending: bool,
    last_lang: i18n::Lang,
}

impl App {
    fn new(cc: &eframe::CreationContext<'_>, start_minimized_arg: bool) -> Self {
        let cfg = config::load();
        theme::apply(&cc.egui_ctx);
        theme::apply_visuals(&cc.egui_ctx, cfg.theme_mode);
        let app_icon_tex = if APP_ICON_RGBA.len() == 64 * 64 * 4 {
            let img = egui::ColorImage::from_rgba_unmultiplied([64, 64], APP_ICON_RGBA);
            Some(
                cc.egui_ctx
                    .load_texture("ferris_app_icon", img, egui::TextureOptions::LINEAR),
            )
        } else {
            None
        };

        let mut sys = sysinfo::System::new_all();
        sys.refresh_all();
        let mut startup = tabs::StartupState::default();
        startup.reload();
        let gpu = gpu::Gpu::new();
        let mut logon = autoruns::LogonState::default();
        logon.reload();
        let mut scheduled_tasks = autoruns::ScheduledTasksState::default();
        scheduled_tasks.reload();
        let settings = tabs::Settings::from_config(&cfg);
        let mut probalance = lasso::ProBalanceEngine::default();
        probalance.enabled = cfg.probalance_enabled;
        probalance.cpu_threshold = cfg.probalance_threshold;
        let mut game_power = lasso::GamePowerManager::default();
        game_power.enabled = cfg.game_mode_enabled;
        let updater = Updater {
            auto_download: cfg.auto_download_updates,
            ..Default::default()
        };
        let tray = tray::TrayManager::start();

        let mut app = Self {
            tab: Tab::Processes,
            sidebar_open: false,
            search: String::new(),
            sys,
            users: sysinfo::Users::new_with_refreshed_list(),
            disks: sysinfo::Disks::new_with_refreshed_list(),
            nets: sysinfo::Networks::new_with_refreshed_list(),
            gpu,
            last_refresh: Instant::now(),
            last_dt: 1.0,
            procs: procs::ProcState::default(),
            perf: perf::PerfState::default(),
            history: tabs::HistoryState::default(),
            startup,
            users_tab: tabs::UsersState::default(),
            details: tabs::DetailsState::default(),
            services: tabs::ServicesState::default(),
            logon,
            scheduled_tasks,
            settings,
            updater,
            vt: VtScanner::default(),
            app_icon_tex,
            on_top_applied: false,
            toast: None,
            toast_at: Instant::now(),
            new_task: None,
            new_task_admin: true,
            props_win: None,
            dll_props_win: None,
            resmon_mem: resmon::ResmonMemoryState::default(),
            resmon_disk: resmon::ResmonDiskState::default(),
            resmon_net: resmon::ResmonNetworkState::default(),
            reliability: reliability::ReliabilityState::default(),
            hw_health: hw_health::HardwareHealthState::default(),
            events: events::ProcessEventsState::default(),
            picking_window: false,
            picking_armed: false,
            mini_mode: false,
            saved_window_size: None,
            probalance,
            rules_engine: lasso::ProcessRulesEngine::default(),
            game_power,
            tray,
            last_ram_alert: None,
            last_suspicious_alert: None,
            allow_quit: false,
            applied_theme: cfg.theme_mode,
            start_hidden_pending: start_minimized_arg || cfg.start_minimized,
            last_lang: i18n::current_lang(),
        };
        app.refresh();
        app
    }

    fn save_current_config(&self, ctx: &egui::Context) {
        let cur_sz = ctx.input(|i| i.viewport().inner_rect.map(|r| r.size()));
        let (w, h) = match cur_sz {
            Some(sz) if sz.x >= 640.0 && sz.y >= 420.0 && !self.mini_mode => (sz.x, sz.y),
            _ => (1080.0, 680.0),
        };
        let cfg = config::AppConfig {
            interval_ms: self.settings.interval_ms,
            always_on_top: self.settings.always_on_top,
            minimize_to_tray: self.settings.minimize_to_tray,
            start_minimized: self.settings.start_minimized,
            theme_mode: self.settings.theme_mode,
            probalance_enabled: self.probalance.enabled,
            probalance_threshold: self.probalance.cpu_threshold,
            game_mode_enabled: self.settings.game_mode_enabled,
            auto_download_updates: self.updater.auto_download,
            window_width: w,
            window_height: h,
            default_tab: 0,
        };
        config::save(&cfg);
    }

    fn toggle_mini_mode(&mut self, ctx: &egui::Context) {
        self.mini_mode = !self.mini_mode;
        if self.mini_mode {
            let cur_size = ctx.input(|i| i.viewport().inner_rect.map(|r| r.size()));
            if let Some(sz) = cur_size
                && sz.x > 500.0
                && sz.y > 350.0
            {
                self.saved_window_size = Some(sz);
            }
            ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(egui::vec2(370.0, 290.0)));
            ctx.send_viewport_cmd(egui::ViewportCommand::WindowLevel(egui::WindowLevel::AlwaysOnTop));
        } else {
            let restore = self.saved_window_size.unwrap_or(egui::vec2(1080.0, 680.0));
            ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(restore));
            ctx.send_viewport_cmd(egui::ViewportCommand::WindowLevel(if self.settings.always_on_top {
                egui::WindowLevel::AlwaysOnTop
            } else {
                egui::WindowLevel::Normal
            }));
        }
    }

    fn refresh(&mut self) {
        use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, UpdateKind};
        self.last_dt = self.last_refresh.elapsed().as_secs_f32().max(0.1);
        self.last_refresh = Instant::now();
        self.sys.refresh_cpu_all();
        self.sys.refresh_memory();
        self.sys.refresh_processes_specifics(
            ProcessesToUpdate::All,
            true,
            ProcessRefreshKind::nothing()
                .with_cpu()
                .with_memory()
                .with_disk_usage()
                .with_cmd(UpdateKind::OnlyIfNotSet)
                .with_exe(UpdateKind::OnlyIfNotSet)
                .with_user(UpdateKind::OnlyIfNotSet),
        );
        self.disks.refresh(true);
        self.nets.refresh(true);
        self.gpu.update();
        self.perf
            .push(&self.sys, &self.disks, &self.nets, &self.gpu, self.last_dt);
        let disk_act = self.perf.max_disk_active_pct();
        let net_mbps = self.perf.total_net_mbps();
        let (net_rx_bps, net_tx_bps) = self.perf.total_net_rx_tx_bps();
        self.procs
            .update(&self.sys, self.last_dt, &self.gpu, disk_act, net_mbps);
        self.history.update(&self.sys, self.last_dt);
        if self.tab == Tab::ResmonMemory {
            self.resmon_mem.update(&self.sys);
        } else {
            self.resmon_mem.update_charts_only();
        }
        if self.tab == Tab::ResmonDisk {
            self.resmon_disk.update(&self.sys, &self.disks, disk_act);
        } else {
            let total_disk_bps = (self.procs.total_disk_mbps() * 1_048_576.0).max(0.0) as u64;
            self.resmon_disk.update_charts_only(disk_act, total_disk_bps);
        }
        if self.tab == Tab::ResmonNetwork {
            self.resmon_net.update(&self.sys, net_rx_bps, net_tx_bps);
        } else {
            self.resmon_net.update_charts_only(net_rx_bps, net_tx_bps);
        }

        let fg_pid = native::get_foreground_process_id();
        let raw_procs = self.procs.get_raw_proc_metrics();
        if let Some(msg) = self.probalance.tick(&raw_procs, fg_pid) {
            self.set_toast(Some(msg));
        }
        if !self.rules_engine.rules.is_empty() {
            for (pid, exe, _) in &raw_procs {
                self.rules_engine.apply_to_process(*pid, exe);
            }
            if let Some(msg) = self.rules_engine.enforce_instance_limits(&raw_procs) {
                self.set_toast(Some(msg));
            }
        }
        self.game_power.enabled = self.settings.game_mode_enabled;
        if let Some(msg) = self.game_power.tick(&raw_procs, &self.rules_engine) {
            self.set_toast(Some(msg));
        }
        if let Some(suspicious_desc) = self.events.update(&self.sys) {
            let can_notify = self
                .last_suspicious_alert
                .map(|t| t.elapsed() >= Duration::from_secs(120))
                .unwrap_or(true);
            if can_notify {
                self.last_suspicious_alert = Some(Instant::now());
                self.tray.notify(
                    i18n::tr3(
                        "TaskMgr Rs — Processo em Caminho Sensível",
                        "TaskMgr Rs — Process in Sensitive Path",
                        "TaskMgr Rs — Proceso en Ruta Sensible",
                    ),
                    &suspicious_desc,
                );
            }
        }

        let cpu_pct = self.sys.global_cpu_usage();
        let ram_pct = if self.sys.total_memory() > 0 {
            (self.sys.used_memory() as f32 / self.sys.total_memory() as f32) * 100.0
        } else {
            0.0
        };
        if ram_pct >= 90.0 {
            let can_notify = self
                .last_ram_alert
                .map(|t| t.elapsed() >= Duration::from_secs(300))
                .unwrap_or(true);
            if can_notify {
                self.last_ram_alert = Some(Instant::now());
                self.tray.notify(
                    i18n::tr3(
                        "TaskMgr Rs — Alerta de Memória RAM",
                        "TaskMgr Rs — High RAM Usage Alert",
                        "TaskMgr Rs — Alerta de Memoria RAM",
                    ),
                    &format!(
                        "{} {:.0}%.",
                        i18n::tr3(
                            "Uso de RAM elevado:",
                            "High RAM usage:",
                            "Uso elevado de RAM:"
                        ),
                        ram_pct
                    ),
                );
            }
        }
        self.tray.update_metrics(cpu_pct, ram_pct);
    }

    fn select_tab(&mut self, tab: Tab) {
        self.tab = tab;
        match tab {
            Tab::Startup => self.startup.reload(),
            Tab::Services => self.services.reload(),
            Tab::Logon if !self.logon.loaded => self.logon.reload(),
            Tab::ScheduledTasks if !self.scheduled_tasks.loaded => self.scheduled_tasks.reload(),
            Tab::ResmonMemory => self.resmon_mem.update(&self.sys),
            Tab::ResmonDisk => {
                let disk_act = self.perf.max_disk_active_pct();
                self.resmon_disk.update(&self.sys, &self.disks, disk_act);
            }
            Tab::ResmonNetwork => {
                let (rx, tx) = self.perf.total_net_rx_tx_bps();
                self.resmon_net.update(&self.sys, rx, tx);
            }
            Tab::Reliability if !self.reliability.initialized => self.reliability.reload(),
            Tab::Hardware if !self.hw_health.initialized => self.hw_health.reload(),
            _ => {}
        }
    }

    fn set_toast(&mut self, t: Option<String>) {
        if t.is_some() {
            self.toast = t;
            self.toast_at = Instant::now();
        }
    }

    fn ui_mini_monitor(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let mut exit_mini = false;
        let mut optimize_ram = false;

        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(theme::content_bg())
                    .inner_margin(egui::Margin::symmetric(12, 10)),
            )
            .show(ui, |ui| {
                // Header bar
                ui.horizontal(|ui| {
                    if let Some(tex) = &self.app_icon_tex {
                        let (r, _) = ui.allocate_exact_size(egui::vec2(18.0, 18.0), egui::Sense::hover());
                        ui.painter().image(
                            tex.id(),
                            r,
                            egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                            egui::Color32::WHITE,
                        );
                    }
                    ui.label(
                        egui::RichText::new(i18n::t("Mini-Monitor"))
                            .size(13.0)
                            .strong()
                            .color(theme::text_color()),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if theme::action_button(ui, "\u{E740}", "Expandir", BtnKind::Accent, true)
                            .on_hover_text(i18n::t("Voltar ao modo completo (Ctrl + M)"))
                            .clicked()
                        {
                            exit_mini = true;
                        }
                        if theme::action_button(ui, "\u{E945}", "Otimizar RAM", BtnKind::Default, true)
                            .on_hover_text(i18n::t("Esvaziar Working Sets e limpar Cache Standby"))
                            .clicked()
                        {
                            optimize_ram = true;
                        }
                    });
                });

                ui.add_space(6.0);
                ui.separator();
                ui.add_space(6.0);

                let cpu_pct = self.sys.global_cpu_usage();
                let mem_total = self.sys.total_memory().max(1);
                let mem_used = self.sys.used_memory();
                let mem_pct = (mem_used as f32 / mem_total as f32) * 100.0;
                let mem_gb = mem_used as f32 / 1_073_741_824.0;
                let mem_tot_gb = mem_total as f32 / 1_073_741_824.0;
                let disk_pct = self.perf.max_disk_active_pct();
                let (rx_bps, tx_bps) = self.perf.total_net_rx_tx_bps();
                let net_kb = (rx_bps + tx_bps) as f32 / 1024.0;
                let gpu_pct = self.gpu.total;

                type MiniRow<'a> = (&'static str, String, f32, egui::Color32, Option<&'a std::collections::VecDeque<f32>>);
                let rows: [MiniRow<'_>; 5] = [
                    (
                        "CPU",
                        format!("{:.0}%", cpu_pct),
                        cpu_pct,
                        theme::CPU_COLOR,
                        Some(self.perf.cpu_history()),
                    ),
                    (
                        "RAM",
                        format!("{:.0}% ({:.1}/{:.0} GB)", mem_pct, mem_gb, mem_tot_gb),
                        mem_pct,
                        theme::MEM_COLOR,
                        Some(self.perf.mem_history()),
                    ),
                    (
                        "Disco",
                        format!("{:.0}% Ativo", disk_pct),
                        disk_pct,
                        theme::DISK_COLOR,
                        None,
                    ),
                    (
                        "Rede",
                        if net_kb >= 1024.0 {
                            format!("{:.1} MB/s", net_kb / 1024.0)
                        } else {
                            format!("{:.0} KB/s", net_kb)
                        },
                        (net_kb / 5120.0 * 100.0).clamp(0.0, 100.0),
                        theme::NET_COLOR,
                        None,
                    ),
                    (
                        "GPU",
                        format!("{:.0}%", gpu_pct),
                        gpu_pct,
                        theme::GPU_COLOR,
                        Some(self.perf.gpu_history()),
                    ),
                ];

                for (label, val_str, pct, color, hist_opt) in rows {
                    let avail_w = ui.available_width();
                    let (rect, _) = ui.allocate_exact_size(egui::vec2(avail_w, 34.0), egui::Sense::hover());
                    let p = ui.painter_at(rect);

                    p.rect_filled(rect, 5.0, theme::panel_bg());
                    p.rect_stroke(
                        rect,
                        5.0,
                        egui::Stroke::new(1.0, theme::grid_line()),
                        egui::StrokeKind::Inside,
                    );

                    // Left label & value
                    p.text(
                        egui::pos2(rect.left() + 10.0, rect.center().y),
                        egui::Align2::LEFT_CENTER,
                        label,
                        egui::FontId::proportional(12.5),
                        color,
                    );
                    p.text(
                        egui::pos2(rect.left() + 58.0, rect.center().y),
                        egui::Align2::LEFT_CENTER,
                        &val_str,
                        egui::FontId::proportional(12.0),
                        theme::text_color(),
                    );

                    // Right sparkline or progress bar
                    let bar_rect = egui::Rect::from_min_max(
                        egui::pos2((rect.right() - 125.0).max(rect.left() + 165.0), rect.top() + 5.0),
                        egui::pos2(rect.right() - 8.0, rect.bottom() - 5.0),
                    );
                    if let Some(hist) = hist_opt {
                        procs::draw_mini_sparkline(&p, bar_rect, hist, color, 100.0);
                    } else {
                        p.rect_filled(bar_rect, 3.0, egui::Color32::from_rgba_unmultiplied(255, 255, 255, 12));
                        let fill_w = bar_rect.width() * (pct / 100.0).clamp(0.0, 1.0);
                        if fill_w > 1.0 {
                            let fill_r = egui::Rect::from_min_size(bar_rect.min, egui::vec2(fill_w, bar_rect.height()));
                            p.rect_filled(fill_r, 3.0, color.linear_multiply(0.65));
                        }
                    }

                    ui.add_space(4.0);
                }

                if let Some(t) = &self.toast {
                    ui.add_space(2.0);
                    ui.label(egui::RichText::new(t).size(11.0).color(theme::accent_color()));
                }
            });

        if optimize_ram {
            let pids: Vec<u32> = self.sys.processes().keys().map(|p| p.as_u32()).collect();
            let (freed_mb, count) = native::optimize_system_memory(&pids, true);
            let msg = match i18n::current_lang() {
                i18n::Lang::PtBr => format!("RAM otimizada: ~{freed_mb} MB liberados ({count} processos)"),
                i18n::Lang::EnUs => format!("RAM optimized: ~{freed_mb} MB freed ({count} processes)"),
                i18n::Lang::EsEs => format!("RAM optimizada: ~{freed_mb} MB liberados ({count} procesos)"),
            };
            self.set_toast(Some(msg));
        }
        if exit_mini {
            self.toggle_mini_mode(ctx);
        }
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();

        if self.start_hidden_pending {
            self.start_hidden_pending = false;
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
        }

        // Handle System Tray events
        while let Some(act) = self.tray.poll_action() {
            match act {
                tray::TrayAction::ShowWindow => {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
                    ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
                    ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                }
                tray::TrayAction::ToggleMini => {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
                    self.toggle_mini_mode(&ctx);
                }
                tray::TrayAction::TrimRam => {
                    let (count, freed_mb) = native::flush_system_working_sets();
                    self.set_toast(Some(format!("SmartTrim: ~{freed_mb} MB ({count} procs)")));
                }
                tray::TrayAction::ToggleProBalance => {
                    self.probalance.enabled = !self.probalance.enabled;
                    self.settings.dirty = true;
                }
                tray::TrayAction::Quit => {
                    self.save_current_config(&ctx);
                    self.allow_quit = true;
                    self.tray.shutdown();
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            }
        }

        // Intercept window close to minimize to tray when enabled
        if ctx.input(|i| i.viewport().close_requested()) {
            self.save_current_config(&ctx);
            if self.settings.minimize_to_tray && !self.allow_quit {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
            } else {
                self.tray.shutdown();
            }
        }

        if self.settings.theme_mode != self.applied_theme {
            self.applied_theme = self.settings.theme_mode;
            theme::apply_visuals(&ctx, self.applied_theme);
        }
        if self.settings.dirty {
            self.settings.dirty = false;
            self.save_current_config(&ctx);
        }
        if self.settings.want_export_report {
            self.settings.want_export_report = false;
            match report::generate_html_report(
                &self.sys,
                &self.events.events,
                &self.resmon_net.tcp_conns,
                &self.startup.items,
            ) {
                Ok(path) => {
                    let _ = native::run_command(&path);
                    self.set_toast(Some(format!("Relatório salvo: {path}")));
                }
                Err(e) => {
                    self.set_toast(Some(format!("Erro ao gerar relatório: {e}")));
                }
            }
        }

        // Global Drag & Drop File Unlocker (File Locksmith)
        let dropped = ctx.input(|i| i.raw.dropped_files.clone());
        if let Some(first) = dropped.first() {
            let path = first.path();
            let target = path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| path.to_string_lossy().into_owned());
            self.tab = Tab::Processes;
            self.procs.open_find_handle_for(&target);
            self.set_toast(Some(format!(
                "🔓 File Unlocker: buscando processos travando '{target}'..."
            )));
        }

        // Process Explorer-style Window Finder (Mira de Janela)
        if self.picking_window {
            ctx.request_repaint_after(Duration::from_millis(40));
            if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                self.picking_window = false;
                self.picking_armed = false;
                self.set_toast(Some("Mira de janela cancelada.".into()));
            } else {
                let lbtn = native::is_left_mouse_button_down();
                if !self.picking_armed && !lbtn {
                    self.picking_armed = true;
                } else if self.picking_armed
                    && lbtn
                    && let Some((pid, win_title)) = native::get_window_process_at_cursor()
                    && pid != std::process::id()
                {
                    self.picking_window = false;
                    self.picking_armed = false;
                    self.details.select_pid(pid);
                    self.tab = Tab::Details;
                    ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                    let label = if win_title.is_empty() {
                        format!("PID {pid}")
                    } else {
                        format!("'{win_title}' (PID {pid})")
                    };
                    self.set_toast(Some(format!("🎯 Janela capturada: {label}")));
                }
            }
        }

        let cur_lang = i18n::current_lang();
        if cur_lang != self.last_lang {
            self.last_lang = cur_lang;
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(format!(
                "{} v{}",
                i18n::t("Gerenciador de Tarefas"),
                APP_VERSION
            )));
        }
        let interval = Duration::from_millis(self.settings.interval_ms);
        if !self.settings.paused && self.last_refresh.elapsed() >= interval {
            self.refresh();
        }
        if !self.settings.paused {
            let next_in = interval
                .saturating_sub(self.last_refresh.elapsed())
                .max(Duration::from_millis(100));
            ctx.request_repaint_after(next_in);
        }

        // Global keyboard shortcuts: F1 (Help/Shortcuts), F5 (Refresh), Ctrl+N (New Task), Ctrl+M (Mini-Monitor), Ctrl+1..9 (Tabs)
        if ui.input(|i| i.key_pressed(egui::Key::F1)) {
            self.settings.show_shortcuts_dialog = true;
        }
        if ui.input(|i| (i.modifiers.ctrl || i.modifiers.command) && !i.modifiers.shift && i.key_pressed(egui::Key::M)) {
            self.toggle_mini_mode(&ctx);
        }
        if self.mini_mode {
            if self.toast.is_some() && self.toast_at.elapsed() > Duration::from_secs(5) {
                self.toast = None;
            }
            self.ui_mini_monitor(ui, &ctx);
            return;
        }

        if ui.input(|i| i.key_pressed(egui::Key::F5)) {
            self.refresh();
            match self.tab {
                Tab::Startup => self.startup.reload(),
                Tab::Services => self.services.reload(),
                Tab::Logon => self.logon.reload(),
                Tab::ScheduledTasks => self.scheduled_tasks.reload(),
                Tab::Reliability => self.reliability.reload(),
                Tab::Hardware => self.hw_health.reload(),
                _ => {}
            }
            self.set_toast(Some(i18n::t("Dados atualizados com sucesso (F5)").into()));
        }
        if ui.input(|i| (i.modifiers.ctrl || i.modifiers.command) && i.key_pressed(egui::Key::N)) {
            self.new_task = Some(String::new());
        }

        let tab_num = ui.input(|i| {
            if !(i.modifiers.ctrl || i.modifiers.command) {
                return None;
            }
            if i.key_pressed(egui::Key::Num1) { Some(Tab::Processes) }
            else if i.key_pressed(egui::Key::Num2) { Some(Tab::Performance) }
            else if i.key_pressed(egui::Key::Num3) { Some(Tab::ResmonMemory) }
            else if i.key_pressed(egui::Key::Num4) { Some(Tab::ResmonDisk) }
            else if i.key_pressed(egui::Key::Num5) { Some(Tab::ResmonNetwork) }
            else if i.key_pressed(egui::Key::Num6) { Some(Tab::History) }
            else if i.key_pressed(egui::Key::Num7) { Some(Tab::Startup) }
            else if i.key_pressed(egui::Key::Num8) { Some(Tab::Users) }
            else if i.key_pressed(egui::Key::Num9) { Some(Tab::Details) }
            else if i.key_pressed(egui::Key::Num0) || i.key_pressed(egui::Key::Comma) { Some(Tab::Settings) }
            else { None }
        });

        if let Some(new_tab) = tab_num {
            self.select_tab(new_tab);
        }

        if self.settings.always_on_top != self.on_top_applied {
            self.on_top_applied = self.settings.always_on_top;
            ctx.send_viewport_cmd(egui::ViewportCommand::WindowLevel(if self.on_top_applied {
                egui::WindowLevel::AlwaysOnTop
            } else {
                egui::WindowLevel::Normal
            }));
        }

        let upd_state = self.updater.current_status();
        let mut trigger_mini = false;

        egui::Panel::top("title")
            .exact_size(46.0)
            .frame(
                egui::Frame::new()
                    .fill(theme::title_bg())
                    .inner_margin(egui::Margin::symmetric(14, 7)),
            )
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    if let Some(tex) = &self.app_icon_tex {
                        let (r, _) = ui.allocate_exact_size(egui::vec2(22.0, 22.0), egui::Sense::hover());
                        ui.painter().image(
                            tex.id(),
                            r,
                            egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                            egui::Color32::WHITE,
                        );
                        ui.add_space(4.0);
                    }
                    ui.label(
                        egui::RichText::new(i18n::t("Gerenciador de Tarefas"))
                            .size(13.0)
                            .strong()
                            .color(theme::text_color()),
                    );
                    ui.label(
                        egui::RichText::new(format!("v{}", APP_VERSION))
                            .size(11.0)
                            .color(theme::accent_color()),
                    );

                    let avail = ui.available_width();
                    let box_w = 360.0f32.min((avail - 260.0).max(150.0));
                    let pad = ((avail - box_w - 200.0) / 2.0).max(8.0);
                    ui.add_space(pad);

                    ui.add_sized(
                        [box_w, 30.0],
                        egui::TextEdit::singleline(&mut self.search)
                            .hint_text(i18n::t("\u{E721}  Digite um nome, editor ou PID para pesquisar"))
                            .margin(egui::Margin::symmetric(10, 6)),
                    );

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if theme::action_button(ui, "\u{E73F}", "Mini-Monitor", BtnKind::Subtle, true)
                            .on_hover_text(i18n::t("Alternar para o Modo Mini-Monitor Flutuante Always-on-Top (Ctrl + M)"))
                            .clicked()
                        {
                            trigger_mini = true;
                        }

                        let pick_kind = if self.picking_window { BtnKind::Accent } else { BtnKind::Subtle };
                        let pick_lbl = if self.picking_window {
                            i18n::tr3("Clique na janela...", "Click window...", "Clic en ventana...")
                        } else {
                            i18n::tr3("Mira", "Find Window", "Mira")
                        };
                        if theme::action_button(ui, "\u{E81D}", pick_lbl, pick_kind, true)
                            .on_hover_text(i18n::tr3(
                                "Mira de Janela: clique aqui e depois clique em qualquer janela aberta para identificar o processo dono dela (ESC cancela)",
                                "Window Finder: click here then click any open window to identify its owning process (ESC cancels)",
                                "Buscador de ventanas: haz clic aquí y luego en cualquier ventana para identificar su proceso (ESC cancela)",
                            ))
                            .clicked()
                        {
                            self.picking_window = !self.picking_window;
                            self.picking_armed = false;
                            if self.picking_window {
                                self.set_toast(Some(
                                    i18n::tr3(
                                        "🎯 Mira ativa: clique em qualquer janela na tela para identificar o processo (ESC cancela).",
                                        "🎯 Window Finder active: click any window on screen to identify its process (ESC cancels).",
                                        "🎯 Mira activa: haz clic en cualquier ventana para identificar su proceso (ESC cancela).",
                                    )
                                    .into(),
                                ));
                            }
                        }

                        let pin_icon = if self.settings.always_on_top { "\u{E840}" } else { "\u{E718}" };
                        let pin_label = if self.settings.always_on_top { "Fixado" } else { "Fixar" };
                        let pin_tooltip = if self.settings.always_on_top {
                            i18n::t("Desafixar da tela (Janela sempre visível: Ativado)")
                        } else {
                            i18n::t("Fixar no topo (Janela sempre visível / Always on Top)")
                        };
                        let pin_kind = if self.settings.always_on_top { BtnKind::Accent } else { BtnKind::Subtle };
                        if theme::action_button(ui, pin_icon, pin_label, pin_kind, true)
                            .on_hover_text(pin_tooltip)
                            .clicked()
                        {
                            self.settings.always_on_top = !self.settings.always_on_top;
                            let status = if self.settings.always_on_top {
                                i18n::t("Ativado")
                            } else {
                                i18n::t("Desativado")
                            };
                            self.set_toast(Some(format!("Always on Top: {status}.")));
                        }

                        if theme::action_button(ui, "\u{E74D}", "Limpar RAM", BtnKind::Subtle, true)
                            .on_hover_text(i18n::t("SmartTrim: Esvaziar Working Sets e otimizar memória de processos em segundo plano"))
                            .clicked()
                        {
                            let mem_before = self.sys.used_memory();
                            let (trimmed, _) = native::flush_system_working_sets();
                            self.sys.refresh_memory();
                            let mem_after = self.sys.used_memory();
                            let freed_mb = if mem_before > mem_after {
                                (mem_before - mem_after) as f64 / 1_048_576.0
                            } else {
                                0.0
                            };
                            let freed_s = i18n::fmt_decimal(freed_mb, 1);
                            let msg = match i18n::current_lang() {
                                i18n::Lang::PtBr => format!("SmartTrim: {trimmed} processos otimizados. {freed_s} MB liberados!"),
                                i18n::Lang::EnUs => format!("SmartTrim: {trimmed} processes trimmed. {freed_s} MB freed!"),
                                i18n::Lang::EsEs => format!("SmartTrim: {trimmed} procesos optimizados. ¡{freed_s} MB liberados!"),
                            };
                            self.set_toast(Some(msg));
                        }

                        match &upd_state {
                            UpdateStatus::ReadyToRestart { version } => {
                                if theme::fluent_button_ex(
                                    ui,
                                    "\u{E72C}",
                                    None,
                                    &format!("Reiniciar (v{version})"),
                                    true,
                                    BtnKind::Eco,
                                )
                                .clicked()
                                {
                                    Updater::restart_into_new_version();
                                }
                            }
                            UpdateStatus::UpdateAvailable {
                                version,
                                download_url,
                            } => {
                                if theme::fluent_button_ex(
                                    ui,
                                    "\u{E896}",
                                    None,
                                    &format!("Atualizar v{version}"),
                                    true,
                                    BtnKind::Primary,
                                )
                                .clicked()
                                {
                                    self.updater
                                        .trigger_download(version.clone(), download_url.clone());
                                }
                            }
                            UpdateStatus::Downloading { version } => {
                                ui.label(
                                    egui::RichText::new(format!("⬇ Atualizando v{version}..."))
                                        .size(11.5)
                                        .color(theme::accent_color()),
                                );
                            }
                            _ => {}
                        }
                    });
                });
            });

        if trigger_mini {
            self.toggle_mini_mode(&ctx);
            return;
        }

        if self.toast.is_some() && self.toast_at.elapsed() > Duration::from_secs(5) {
            self.toast = None;
        }
        if let Some(t) = &self.toast {
            egui::Panel::bottom("toast")
                .exact_size(28.0)
                .frame(
                    egui::Frame::new()
                        .fill(theme::panel_bg())
                        .inner_margin(egui::Margin::symmetric(14, 5)),
                )
                .show(ui, |ui| {
                    ui.label(egui::RichText::new(t).size(12.0).color(theme::accent_color()));
                });
        }

        let mut toggle_sidebar = false;
        let sidebar_w = if self.sidebar_open { 240.0 } else { 48.0 };
        let nav_id = if self.sidebar_open { "nav_expanded" } else { "nav_collapsed" };
        egui::Panel::left(nav_id)
            .exact_size(sidebar_w)
            .resizable(false)
            .frame(egui::Frame::new().fill(theme::title_bg()).inner_margin(4.0))
            .show(ui, |ui| {
                let menu_lbl = if self.sidebar_open {
                    ""
                } else {
                    i18n::tr3("Expandir navegação", "Expand navigation", "Expandir navegación")
                };
                if nav_button(ui, "\u{E700}", menu_lbl, false, self.sidebar_open).clicked() {
                    toggle_sidebar = true;
                }
                ui.add_space(4.0);
                for (t, icon, label) in Tab::ALL {
                    if nav_button(ui, icon, i18n::t(label), self.tab == t, self.sidebar_open).clicked() {
                        self.select_tab(t);
                    }
                }
                ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
                    if nav_button(
                        ui,
                        "\u{E713}",
                        i18n::t("Configurações"),
                        self.tab == Tab::Settings,
                        self.sidebar_open,
                    )
                    .clicked()
                    {
                        self.tab = Tab::Settings;
                    }
                });
            });

        if toggle_sidebar {
            self.sidebar_open = !self.sidebar_open;
            ui.ctx().request_repaint();
        }

        let mut toast: Option<String> = None;
        let mut want_new_task = false;
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(theme::content_bg()))
            .show(ui, |ui| match self.tab {
                Tab::Processes => {
                    want_new_task = self.procs.ui(ui, &self.search, &mut toast, &mut self.vt);
                    if let Some(pid) = self.procs.jump_to_pid.take() {
                        self.details.select_pid(pid);
                        self.tab = Tab::Details;
                    }
                    if let Some(pid) = self.procs.open_props_pid.take() {
                        self.props_win = Some(procexp_props::ProcPropsWindow::open_for(
                            pid, &self.sys, &ctx,
                        ));
                    }
                    if let Some(m) = self.procs.open_dll_props.take() {
                        self.dll_props_win = Some(procexp_props::DllPropsWindow::open_for(
                            &m, &ctx,
                        ));
                    }
                }
                Tab::Performance => self.perf.ui(ui, &self.sys, &self.gpu, &mut want_new_task),
                Tab::ResmonMemory => {
                    self.resmon_mem.ui(ui, &self.search, &mut toast);
                    if let Some(pid) = self.resmon_mem.open_props_pid.take() {
                        self.props_win = Some(procexp_props::ProcPropsWindow::open_for(
                            pid, &self.sys, &ctx,
                        ));
                    }
                }
                Tab::ResmonDisk => {
                    self.resmon_disk.ui(ui, &self.search, &mut toast);
                    if let Some(pid) = self.resmon_disk.open_props_pid.take() {
                        self.props_win = Some(procexp_props::ProcPropsWindow::open_for(
                            pid, &self.sys, &ctx,
                        ));
                    }
                }
                Tab::ResmonNetwork => {
                    self.resmon_net.ui(ui, &self.search, &mut toast);
                    if let Some(pid) = self.resmon_net.open_props_pid.take() {
                        self.props_win = Some(procexp_props::ProcPropsWindow::open_for(
                            pid, &self.sys, &ctx,
                        ));
                    }
                }
                Tab::Reliability => {
                    self.reliability.ui(ui, &self.search, &mut toast);
                }
                Tab::Hardware => {
                    self.hw_health.ui(ui, &mut toast);
                }
                Tab::Events => {
                    self.events.ui(ui, &self.search, &mut toast);
                    if let Some(pid) = self.events.open_props_pid.take() {
                        self.props_win = Some(procexp_props::ProcPropsWindow::open_for(
                            pid, &self.sys, &ctx,
                        ));
                    }
                }
                Tab::History => self.history.ui(ui, &self.search),
                Tab::Startup => self.startup.ui(ui, &self.search, &mut toast),
                Tab::Users => self.users_tab.ui(ui, &self.sys, &self.users, self.last_dt),
                Tab::Details => {
                    self.details.ui(ui, &self.sys, &self.users, &self.search, &mut toast);
                    if let Some(pid) = self.details.open_props_pid.take() {
                        self.props_win = Some(procexp_props::ProcPropsWindow::open_for(
                            pid, &self.sys, &ctx,
                        ));
                    }
                }
                Tab::Services => {
                    self.services.ui(ui, &self.search, &mut toast);
                    if let Some(pid) = self.services.jump_to_pid.take() {
                        self.details.select_pid(pid);
                        self.tab = Tab::Details;
                    }
                }
                Tab::Logon => self.logon.ui(ui, &self.search, &mut toast, &mut self.vt),
                Tab::ScheduledTasks => {
                    self.scheduled_tasks.ui(ui, &self.search, &mut toast, &mut self.vt)
                }
                Tab::Settings => {
                    tabs::settings_ui(
                        ui,
                        &mut self.settings,
                        &mut self.updater,
                        &mut self.vt,
                        &mut self.probalance,
                        &mut self.rules_engine,
                    )
                }
            });

        if let Some(w) = &mut self.props_win {
            w.ui(&ctx, &self.sys, &self.gpu, &mut self.vt, &mut toast);
            if !w.open {
                self.props_win = None;
            }
        }

        if let Some(w) = &mut self.dll_props_win {
            w.ui(&ctx, &mut self.vt, &mut toast);
            if !w.open {
                self.dll_props_win = None;
            }
        }

        if self.settings.show_shortcuts_dialog {
            tabs::shortcuts_modal_dialog(&ctx, &mut self.settings.show_shortcuts_dialog);
        }

        // Visual Drop Overlay when hovering files over window
        if ctx.input(|i| !i.raw.hovered_files.is_empty()) {
            let screen = ctx.content_rect();
            let painter = ctx.layer_painter(egui::LayerId::new(
                egui::Order::Foreground,
                egui::Id::new("drop_unlocker_overlay"),
            ));
            painter.rect_filled(
                screen,
                0.0,
                egui::Color32::from_rgba_unmultiplied(0x00, 0x33, 0x66, 170),
            );
            painter.text(
                screen.center(),
                egui::Align2::CENTER_CENTER,
                i18n::tr3(
                    "🔓 Solte o arquivo ou pasta para localizar processos que o estão bloqueando",
                    "🔓 Drop file or folder to find processes locking it",
                    "🔓 Suelta el archivo o carpeta para encontrar los procesos que lo bloquean",
                ),
                egui::FontId::proportional(18.0),
                egui::Color32::WHITE,
            );
        }

        self.set_toast(toast);
        if want_new_task {
            self.new_task = Some(String::new());
        }

        let mut close = false;
        let mut run: Option<(String, bool)> = None;
        if let Some(text) = &mut self.new_task {
            egui::Window::new("Criar nova tarefa")
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                .show(&ctx, |ui| {
                    ui.add_space(4.0);
                    ui.label(i18n::t(
                        "Digite o nome de um programa, pasta, documento ou recurso da Internet e o Windows o abrirá para você.",
                    ));
                    ui.add_space(6.0);
                    let r = ui.add(
                        egui::TextEdit::singleline(text)
                            .desired_width(380.0)
                            .hint_text(i18n::tr3(
                                "Abrir: ex. cmd.exe, powershell, notepad",
                                "Open: e.g. cmd.exe, powershell, notepad",
                                "Abrir: ej. cmd.exe, powershell, notepad",
                            )),
                    );
                    r.request_focus();
                    let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    ui.add_space(6.0);
                    ui.checkbox(
                        &mut self.new_task_admin,
                        i18n::t("Criar esta tarefa com privilégios administrativos."),
                    );
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        if theme::fluent_button_ex(ui, "\u{E73E}", None, "OK", true, BtnKind::Primary).clicked()
                            || enter
                        {
                            run = Some((text.clone(), self.new_task_admin));
                        }
                        if theme::fluent_button(ui, "\u{E711}", "Cancelar", true).clicked() {
                            close = true;
                        }
                    });
                });
        }
        if let Some((cmd, as_admin)) = run {
            if !cmd.trim().is_empty() {
                let msg = match native::run_command_ex(cmd.trim(), as_admin) {
                    Ok(()) => format!("Executado: {}", cmd.trim()),
                    Err(e) => format!("Falha ao executar: {e}"),
                };
                self.set_toast(Some(msg));
            }
            close = true;
        }
        if close {
            self.new_task = None;
        }
    }
}

fn nav_button(ui: &mut egui::Ui, icon: &str, label: &str, selected: bool, wide: bool) -> egui::Response {
    let w = if wide { ui.available_width() } else { 42.0 };
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(w, 40.0), egui::Sense::click());
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    let pill_rect = rect.shrink2(egui::vec2(3.0, 2.0));
    if selected || resp.hovered() {
        let fill = if selected {
            theme::nav_selected()
        } else {
            theme::nav_hover()
        };
        ui.painter().rect_filled(pill_rect, 6.0, fill);
    }
    if selected {
        let bar = egui::Rect::from_min_size(
            egui::pos2(pill_rect.left(), pill_rect.center().y - 10.0),
            egui::vec2(3.5, 20.0),
        );
        ui.painter().rect_filled(bar, 2.0, theme::accent_color());
    }
    ui.painter().text(
        egui::pos2(pill_rect.left() + 20.0, pill_rect.center().y),
        egui::Align2::CENTER_CENTER,
        icon,
        egui::FontId::proportional(20.0),
        if selected { theme::accent_color() } else { theme::text_color() },
    );
    if wide && !label.is_empty() {
        ui.painter().text(
            egui::pos2(pill_rect.left() + 46.0, pill_rect.center().y),
            egui::Align2::LEFT_CENTER,
            label,
            egui::FontId::proportional(13.5),
            theme::text_color(),
        );
    } else if !wide && resp.hovered() && !label.is_empty() {
        let font = egui::FontId::proportional(12.5);
        let tip_painter = ui.ctx().layer_painter(egui::LayerId::new(
            egui::Order::Tooltip,
            egui::Id::new("nav_collapsed_tooltip"),
        ));
        let galley = tip_painter.layout_no_wrap(label.to_owned(), font, theme::text_color());
        let pad_x = 10.0;
        let pad_y = 6.0;
        let tip_size = egui::vec2(galley.size().x + pad_x * 2.0, galley.size().y + pad_y * 2.0);
        let tip_pos = egui::pos2(rect.right() + 8.0, rect.center().y - tip_size.y * 0.5);
        let tip_rect = egui::Rect::from_min_size(tip_pos, tip_size);

        // Subtle drop shadow + Fluent popup card
        tip_painter.rect_filled(
            tip_rect.translate(egui::vec2(0.0, 2.0)),
            6.0,
            egui::Color32::from_rgba_unmultiplied(0, 0, 0, 100),
        );
        tip_painter.rect_filled(tip_rect, 6.0, theme::panel_bg());
        tip_painter.rect_stroke(
            tip_rect,
            6.0,
            egui::Stroke::new(
                1.0,
                if selected {
                    theme::accent_color()
                } else {
                    theme::grid_line()
                },
            ),
            egui::StrokeKind::Inside,
        );
        tip_painter.galley(
            egui::pos2(tip_rect.left() + pad_x, tip_rect.top() + pad_y),
            galley,
            theme::text_color(),
        );
    }
    resp
}

fn write_crash_log(msg: &str) {
    let dir = mesa::get_mesa_dir();
    let path = if std::fs::create_dir_all(&dir).is_ok() {
        dir.join("crash.log")
    } else {
        std::path::PathBuf::from("crash.log")
    };
    if std::fs::write(&path, msg).is_err() {
        let _ = std::fs::write("crash.log", msg);
    }
}

fn main() -> eframe::Result {
    // Initialize i18n/l10n from saved preference or automatic Windows location detection
    let _ = i18n::init();

    // Ensure Single Instance (focuses already running window if present)
    let Some(_single_instance) = tray::SingleInstanceGuard::acquire() else {
        return Ok(());
    };

    // If Mesa3D is installed or requested, activate it before graphics initialization
    let args: Vec<String> = std::env::args().collect();
    let force_mesa = args.iter().any(|a| a == "--mesa" || a == "--software-render");
    let start_minimized_arg = args.iter().any(|a| a == "--minimized" || a == "--tray");
    if force_mesa || mesa::is_mesa_installed() {
        let _ = mesa::apply_mesa_dll_directory();
    }

    std::panic::set_hook(Box::new(|info| {
        let msg = format!("PANIC: {info}\nBacktrace: {:?}", std::backtrace::Backtrace::capture());
        write_crash_log(&msg);
    }));

    native::enable_debug_privilege();
    let saved_cfg = config::load();
    let mut viewport = egui::ViewportBuilder::default()
        .with_inner_size([saved_cfg.window_width, saved_cfg.window_height])
        .with_min_inner_size([340.0, 240.0])
        .with_title(format!("{} v{}", i18n::t("Gerenciador de Tarefas"), APP_VERSION));

    if APP_ICON_RGBA.len() == 64 * 64 * 4 {
        viewport = viewport.with_icon(std::sync::Arc::new(egui::IconData {
            rgba: APP_ICON_RGBA.to_vec(),
            width: 64,
            height: 64,
        }));
    }

    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };
    let res = eframe::run_native(
        "Gerenciador de Tarefas",
        options,
        Box::new(move |cc| Ok(Box::new(App::new(cc, start_minimized_arg)))),
    );
    if let Err(ref e) = res {
        let err_str = format!("{e:?}");
        write_crash_log(&format!("run_native error: {err_str}"));

        // If Mesa3D is not installed yet and opening failed, prompt user to download Mesa3D
        if !mesa::is_mesa_installed() {
            use windows::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONQUESTION, MB_YESNO, IDYES, MB_ICONINFORMATION, MB_OK, MB_ICONERROR};
            use windows::core::w;

            let prompt = format!(
                "O Gerenciador de Tarefas não conseguiu inicializar a placa de vídeo:\n{}\n\nSeu computador pode ter hardware antigo ou drivers básicos que não suportam OpenGL 3.3 / DirectX 12.\n\nDeseja baixar e configurar automaticamente as bibliotecas de renderização por software (Mesa3D) para AppData\\Local\\taskmgr?\n(O aplicativo será reiniciado em seguida)",
                err_str
            );
            let prompt_w: Vec<u16> = prompt.encode_utf16().chain(std::iter::once(0)).collect();

            let choice = unsafe {
                MessageBoxW(
                    None,
                    windows::core::PCWSTR(prompt_w.as_ptr()),
                    w!("Compatibilidade de Vídeo (Mesa3D) — TaskMgr Rs"),
                    MB_YESNO | MB_ICONQUESTION,
                )
            };

            if choice == IDYES {
                match mesa::download_mesa_dlls(|_, _| {}) {
                    Ok(()) => {
                        let _ = mesa::apply_mesa_dll_directory();
                        unsafe {
                            MessageBoxW(
                                None,
                                w!("Bibliotecas Mesa3D instaladas com sucesso!\nO Gerenciador de Tarefas será reiniciado agora."),
                                w!("Sucesso"),
                                MB_OK | MB_ICONINFORMATION,
                            );
                        }
                        if let Ok(exe) = std::env::current_exe() {
                            let _ = native::run_command(&format!("\"{}\"", exe.display()));
                        }
                    }
                    Err(download_err) => {
                        let err_w: Vec<u16> = format!("Falha ao baixar arquivos Mesa3D:\n{download_err}").encode_utf16().chain(std::iter::once(0)).collect();
                        unsafe {
                            MessageBoxW(
                                None,
                                windows::core::PCWSTR(err_w.as_ptr()),
                                w!("Erro no Download"),
                                MB_OK | MB_ICONERROR,
                            );
                        }
                    }
                }
            }
        }
    }
    res
}
