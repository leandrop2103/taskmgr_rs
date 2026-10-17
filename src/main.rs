#![windows_subsystem = "windows"]

mod autoruns;
mod gpu;
mod native;
mod perf;
mod procexp_props;
mod procs;
mod resmon;
mod tabs;
mod theme;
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
    const ALL: [(Tab, &'static str, &'static str); 11] = [
        (Tab::Processes, "\u{EDA2}", "Processos"),
        (Tab::Performance, "\u{E9D9}", "Desempenho"),
        (Tab::ResmonMemory, "\u{E964}", "Memória (ResMon)"),
        (Tab::ResmonDisk, "\u{EDA4}", "Disco (ResMon)"),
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
}

impl App {
    fn new(cc: &eframe::CreationContext<'_>) -> Self {
        theme::apply(&cc.egui_ctx);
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
            settings: tabs::Settings::default(),
            updater: Updater::default(),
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
        };
        app.refresh();
        app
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
        self.procs
            .update(&self.sys, self.last_dt, &self.gpu, disk_act, net_mbps);
        self.history.update(&self.sys, self.last_dt);
        self.resmon_mem.update(&self.sys);
        self.resmon_disk.update(&self.sys, &self.disks, disk_act);
    }

    fn set_toast(&mut self, t: Option<String>) {
        if t.is_some() {
            self.toast = t;
            self.toast_at = Instant::now();
        }
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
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

        // Global keyboard shortcuts: F1 (Help/Shortcuts), F5 (Refresh), Ctrl+N (New Task), Ctrl+1..9 (Tabs)
        if ui.input(|i| i.key_pressed(egui::Key::F1)) {
            self.settings.show_shortcuts_dialog = true;
        }
        if ui.input(|i| i.key_pressed(egui::Key::F5)) {
            self.refresh();
            match self.tab {
                Tab::Startup => self.startup.reload(),
                Tab::Services => self.services.reload(),
                Tab::Logon => self.logon.reload(),
                Tab::ScheduledTasks => self.scheduled_tasks.reload(),
                _ => {}
            }
            self.set_toast(Some("Dados atualizados com sucesso (F5)".into()));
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
            else if i.key_pressed(egui::Key::Num5) { Some(Tab::History) }
            else if i.key_pressed(egui::Key::Num6) { Some(Tab::Startup) }
            else if i.key_pressed(egui::Key::Num7) { Some(Tab::Users) }
            else if i.key_pressed(egui::Key::Num8) { Some(Tab::Details) }
            else if i.key_pressed(egui::Key::Num9) { Some(Tab::Services) }
            else if i.key_pressed(egui::Key::Num0) || i.key_pressed(egui::Key::Comma) { Some(Tab::Settings) }
            else { None }
        });

        if let Some(new_tab) = tab_num {
            self.tab = new_tab;
            match new_tab {
                Tab::Startup => self.startup.reload(),
                Tab::Services => self.services.reload(),
                Tab::Logon => {
                    if !self.logon.loaded {
                        self.logon.reload();
                    }
                }
                Tab::ScheduledTasks => {
                    if !self.scheduled_tasks.loaded {
                        self.scheduled_tasks.reload();
                    }
                }
                _ => {}
            }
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

        egui::Panel::top("title")
            .exact_size(46.0)
            .frame(
                egui::Frame::new()
                    .fill(theme::TITLE_BG)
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
                        egui::RichText::new("Gerenciador de Tarefas")
                            .size(13.0)
                            .strong()
                            .color(theme::TEXT),
                    );
                    ui.label(
                        egui::RichText::new(format!("v{}", APP_VERSION))
                            .size(11.0)
                            .color(theme::ACCENT),
                    );

                    let avail = ui.available_width();
                    let box_w = 360.0f32.min((avail - 220.0).max(160.0));
                    let pad = ((avail - box_w - 160.0) / 2.0).max(8.0);
                    ui.add_space(pad);

                    ui.add_sized(
                        [box_w, 30.0],
                        egui::TextEdit::singleline(&mut self.search)
                            .hint_text("\u{E721}  Digite um nome, editor ou PID para pesquisar")
                            .margin(egui::Margin::symmetric(10, 6)),
                    );

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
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
                                        .color(theme::ACCENT),
                                );
                            }
                            _ => {}
                        }
                    });
                });
            });

        if self.toast.is_some() && self.toast_at.elapsed() > Duration::from_secs(5) {
            self.toast = None;
        }
        if let Some(t) = &self.toast {
            egui::Panel::bottom("toast")
                .exact_size(28.0)
                .frame(
                    egui::Frame::new()
                        .fill(theme::PANEL_BG)
                        .inner_margin(egui::Margin::symmetric(14, 5)),
                )
                .show(ui, |ui| {
                    ui.label(egui::RichText::new(t).size(12.0).color(theme::ACCENT));
                });
        }

        let mut toggle_sidebar = false;
        let sidebar_w = if self.sidebar_open { 240.0 } else { 48.0 };
        let nav_id = if self.sidebar_open { "nav_expanded" } else { "nav_collapsed" };
        egui::Panel::left(nav_id)
            .exact_size(sidebar_w)
            .resizable(false)
            .frame(egui::Frame::new().fill(theme::TITLE_BG).inner_margin(4.0))
            .show(ui, |ui| {
                if nav_button(ui, "\u{E700}", "", false, self.sidebar_open).clicked() {
                    toggle_sidebar = true;
                }
                ui.add_space(4.0);
                for (t, icon, label) in Tab::ALL {
                    if nav_button(ui, icon, label, self.tab == t, self.sidebar_open).clicked() {
                        self.tab = t;
                        match t {
                            Tab::Startup => self.startup.reload(),
                            Tab::Services => self.services.reload(),
                            Tab::Logon => {
                                if !self.logon.loaded {
                                    self.logon.reload();
                                }
                            }
                            Tab::ScheduledTasks => {
                                if !self.scheduled_tasks.loaded {
                                    self.scheduled_tasks.reload();
                                }
                            }
                            _ => {}
                        }
                    }
                }
                ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
                    if nav_button(
                        ui,
                        "\u{E713}",
                        "Configurações",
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
            .frame(egui::Frame::new().fill(theme::CONTENT_BG))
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
                Tab::ResmonMemory => self.resmon_mem.ui(ui, &self.search),
                Tab::ResmonDisk => self.resmon_disk.ui(ui, &self.search),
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
                    tabs::settings_ui(ui, &mut self.settings, &mut self.updater, &mut self.vt)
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
                    ui.label(
                        "Digite o nome de um programa, pasta, documento ou recurso da Internet e o Windows o abrirá para você.",
                    );
                    ui.add_space(6.0);
                    let r = ui.add(
                        egui::TextEdit::singleline(text)
                            .desired_width(380.0)
                            .hint_text("Abrir: ex. cmd.exe, powershell, notepad"),
                    );
                    r.request_focus();
                    let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    ui.add_space(6.0);
                    ui.checkbox(
                        &mut self.new_task_admin,
                        "Criar esta tarefa com privilégios administrativos",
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
            theme::NAV_SELECTED
        } else {
            theme::NAV_HOVER
        };
        ui.painter().rect_filled(pill_rect, 6.0, fill);
    }
    if selected {
        let bar = egui::Rect::from_min_size(
            egui::pos2(pill_rect.left(), pill_rect.center().y - 10.0),
            egui::vec2(3.5, 20.0),
        );
        ui.painter().rect_filled(bar, 2.0, theme::ACCENT);
    }
    ui.painter().text(
        egui::pos2(pill_rect.left() + 20.0, pill_rect.center().y),
        egui::Align2::CENTER_CENTER,
        icon,
        egui::FontId::proportional(20.0),
        if selected { theme::ACCENT } else { theme::TEXT },
    );
    if wide && !label.is_empty() {
        ui.painter().text(
            egui::pos2(pill_rect.left() + 46.0, pill_rect.center().y),
            egui::Align2::LEFT_CENTER,
            label,
            egui::FontId::proportional(13.5),
            theme::TEXT,
        );
    }
    resp
}

fn main() -> eframe::Result {
    std::panic::set_hook(Box::new(|info| {
        let msg = format!("PANIC: {info}\nBacktrace: {:?}", std::backtrace::Backtrace::capture());
        let _ = std::fs::write("d:\\rust\\taskmgr\\crash.log", msg);
    }));

    native::enable_debug_privilege();
    let mut viewport = egui::ViewportBuilder::default()
        .with_inner_size([1080.0, 680.0])
        .with_min_inner_size([720.0, 440.0])
        .with_title(format!("Gerenciador de Tarefas v{}", APP_VERSION));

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
        Box::new(|cc| Ok(Box::new(App::new(cc)))),
    );
    if let Err(ref e) = res {
        let _ = std::fs::write("d:\\rust\\taskmgr\\crash.log", format!("run_native error: {e:?}"));
    }
    res
}
