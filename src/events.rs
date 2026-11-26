//! Real-time Process Lifecycle Event Monitor (Timeline).
//! Tracks process creation (with PID, PPID, exe, path, command line, user, risk flag)
//! and termination (with lifetime duration) across refresh ticks, with CSV export.

use crate::i18n::{self, t};
use crate::theme::{self, BtnKind};
use eframe::egui::{self, Align2, Color32, FontId, Pos2, Rect, Sense, Stroke};
use std::collections::{HashMap, VecDeque};
use std::time::Instant;
use sysinfo::System;

const MAX_EVENTS: usize = 500;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum EventKind {
    Started,
    Exited,
}

#[derive(Clone, Debug)]
pub struct ProcessEvent {
    pub timestamp: String,
    pub kind: EventKind,
    pub pid: u32,
    pub ppid: u32,
    pub name: String,
    pub path: String,
    pub cmdline: String,
    pub duration_secs: Option<u64>,
    pub suspicious_path: bool,
}

#[derive(Clone)]
struct TrackedProc {
    name: String,
    ppid: u32,
    path: String,
    cmdline: String,
    first_seen: Instant,
    suspicious_path: bool,
}

pub struct ProcessEventsState {
    pub events: VecDeque<ProcessEvent>,
    tracked: HashMap<u32, TrackedProc>,
    initialized: bool,
    pub filter: String,
    pub only_suspicious: bool,
    pub show_started: bool,
    pub show_exited: bool,
    pub paused: bool,
    pub selected_idx: Option<usize>,
    pub open_props_pid: Option<u32>,
}

impl Default for ProcessEventsState {
    fn default() -> Self {
        Self {
            events: VecDeque::with_capacity(MAX_EVENTS),
            tracked: HashMap::new(),
            initialized: false,
            filter: String::new(),
            only_suspicious: false,
            show_started: true,
            show_exited: true,
            paused: false,
            selected_idx: None,
            open_props_pid: None,
        }
    }
}

/// Returns `true` if the executable runs from a commonly abused temporary/user-writable directory.
pub fn is_suspicious_exec_path(path: &str) -> bool {
    if path.is_empty() {
        return false;
    }
    let low = path.to_ascii_lowercase();
    low.contains(r"\appdata\local\temp\")
        || low.contains(r"\windows\temp\")
        || low.contains(r"\users\public\")
        || low.contains(r"\downloads\")
}

fn current_hms() -> String {
    unsafe {
        let st = windows::Win32::System::SystemInformation::GetLocalTime();
        format!("{:02}:{:02}:{:02}", st.wHour, st.wMinute, st.wSecond)
    }
}

impl ProcessEventsState {
    /// Updates process lifecycle events and returns the name/path of a newly launched
    /// process from a sensitive directory (`%TEMP%`, `Downloads`, `Users\Public`) if detected.
    pub fn update(&mut self, sys: &System) -> Option<String> {
        if self.paused {
            return None;
        }
        let now = Instant::now();
        let ts = current_hms();
        let mut suspicious_alert: Option<String> = None;

        let mut current_pids: HashMap<u32, TrackedProc> = HashMap::with_capacity(sys.processes().len());
        for (&pid_s, p) in sys.processes() {
            let pid = pid_s.as_u32();
            if pid <= 4 {
                continue;
            }
            let name = p.name().to_string_lossy().into_owned();
            let ppid = p.parent().map(|pp| pp.as_u32()).unwrap_or(0);
            let path = p
                .exe()
                .map(|e| e.to_string_lossy().into_owned())
                .unwrap_or_default();
            let cmdline = p
                .cmd()
                .iter()
                .map(|a| a.to_string_lossy())
                .collect::<Vec<_>>()
                .join(" ");
            let suspicious_path = is_suspicious_exec_path(&path);

            current_pids.insert(
                pid,
                TrackedProc {
                    name,
                    ppid,
                    path,
                    cmdline,
                    first_seen: now,
                    suspicious_path,
                },
            );
        }

        if !self.initialized {
            self.tracked = current_pids;
            self.initialized = true;
            return None;
        }

        // Detect newly started processes
        for (&pid, info) in &current_pids {
            if !self.tracked.contains_key(&pid) {
                if info.suspicious_path && suspicious_alert.is_none() {
                    suspicious_alert = Some(format!("{} (PID {pid}) — {}", info.name, info.path));
                }
                self.push_event(ProcessEvent {
                    timestamp: ts.clone(),
                    kind: EventKind::Started,
                    pid,
                    ppid: info.ppid,
                    name: info.name.clone(),
                    path: info.path.clone(),
                    cmdline: info.cmdline.clone(),
                    duration_secs: None,
                    suspicious_path: info.suspicious_path,
                });
                self.tracked.insert(pid, info.clone());
            }
        }

        // Detect terminated processes
        let exited: Vec<u32> = self
            .tracked
            .keys()
            .copied()
            .filter(|pid| !current_pids.contains_key(pid))
            .collect();

        for pid in exited {
            if let Some(old) = self.tracked.remove(&pid) {
                self.push_event(ProcessEvent {
                    timestamp: ts.clone(),
                    kind: EventKind::Exited,
                    pid,
                    ppid: old.ppid,
                    name: old.name,
                    path: old.path,
                    cmdline: old.cmdline,
                    duration_secs: Some(old.first_seen.elapsed().as_secs()),
                    suspicious_path: old.suspicious_path,
                });
            }
        }
        suspicious_alert
    }

    fn push_event(&mut self, ev: ProcessEvent) {
        if self.events.len() >= MAX_EVENTS {
            self.events.pop_back();
        }
        self.events.push_front(ev);
    }

    pub fn export_csv(&self) -> Result<String, String> {
        let dir = crate::mesa::get_mesa_dir();
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("process_events.csv");
        let mut out = String::from("Timestamp,Event,PID,PPID,Name,DurationSecs,SuspiciousPath,Path,CommandLine\n");
        for ev in &self.events {
            let kind = match ev.kind {
                EventKind::Started => "STARTED",
                EventKind::Exited => "EXITED",
            };
            let dur = ev
                .duration_secs
                .map(|d| d.to_string())
                .unwrap_or_default();
            let esc = |s: &str| format!("\"{}\"", s.replace('"', "\"\""));
            out.push_str(&format!(
                "{},{},{},{},{},{},{},{},{}\n",
                ev.timestamp,
                kind,
                ev.pid,
                ev.ppid,
                esc(&ev.name),
                dur,
                ev.suspicious_path,
                esc(&ev.path),
                esc(&ev.cmdline),
            ));
        }
        std::fs::write(&path, out).map_err(|e| e.to_string())?;
        Ok(path.to_string_lossy().into_owned())
    }

    pub fn ui(&mut self, ui: &mut egui::Ui, global_search: &str, toast: &mut Option<String>) {
        self.open_props_pid = None;

        // Top command bar
        egui::Frame::new()
            .fill(theme::title_bg())
            .inner_margin(egui::Margin::symmetric(16, 10))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new(i18n::tr3(
                            "Eventos de Processos (Timeline)",
                            "Process Events (Timeline)",
                            "Eventos de Procesos (Línea de Tiempo)",
                        ))
                        .size(18.0)
                        .strong(),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if theme::fluent_button(ui, "\u{E74D}", "Limpar", !self.events.is_empty()).clicked() {
                            self.events.clear();
                            self.selected_idx = None;
                        }
                        if theme::fluent_button(ui, "\u{E74E}", "Exportar CSV", !self.events.is_empty()).clicked() {
                            match self.export_csv() {
                                Ok(p) => *toast = Some(format!("CSV: {p}")),
                                Err(e) => *toast = Some(format!("Erro: {e}")),
                            }
                        }
                        let pause_lbl = if self.paused {
                            i18n::tr3("Retomar Captura", "Resume Capture", "Reanudar Captura")
                        } else {
                            i18n::tr3("Pausar Captura", "Pause Capture", "Pausar Captura")
                        };
                        if theme::fluent_button_ex(
                            ui,
                            if self.paused { "\u{E768}" } else { "\u{E769}" },
                            Some(theme::accent_color()),
                            pause_lbl,
                            true,
                            if self.paused { BtnKind::Eco } else { BtnKind::Normal },
                        )
                        .clicked()
                        {
                            self.paused = !self.paused;
                        }
                    });
                });
            });

        // Filter bar
        egui::Frame::new()
            .fill(theme::panel_bg())
            .inner_margin(egui::Margin::symmetric(16, 8))
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.checkbox(
                        &mut self.show_started,
                        i18n::tr3("Iniciados", "Started", "Iniciados"),
                    );
                    ui.checkbox(
                        &mut self.show_exited,
                        i18n::tr3("Encerrados", "Exited", "Finalizados"),
                    );
                    ui.checkbox(
                        &mut self.only_suspicious,
                        i18n::tr3(
                            "Apenas caminhos sensíveis (Temp/Downloads)",
                            "Sensitive paths only (Temp/Downloads)",
                            "Solo rutas sensibles (Temp/Descargas)",
                        ),
                    );
                    ui.add_space(12.0);
                    ui.label(t("Filtro:"));
                    ui.add(
                        egui::TextEdit::singleline(&mut self.filter)
                            .desired_width(220.0)
                            .hint_text("PID, nome, cmdline..."),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(
                            egui::RichText::new(format!(
                                "{} {} / {MAX_EVENTS}",
                                self.events.len(),
                                i18n::tr3("eventos", "events", "eventos")
                            ))
                            .size(11.5)
                            .color(theme::text_dim()),
                        );
                    });
                });
            });

        let q1 = global_search.trim().to_ascii_lowercase();
        let q2 = self.filter.trim().to_ascii_lowercase();

        let filtered: Vec<usize> = self
            .events
            .iter()
            .enumerate()
            .filter(|(_, ev)| {
                if ev.kind == EventKind::Started && !self.show_started {
                    return false;
                }
                if ev.kind == EventKind::Exited && !self.show_exited {
                    return false;
                }
                if self.only_suspicious && !ev.suspicious_path {
                    return false;
                }
                let matches_q = |q: &str| {
                    q.is_empty()
                        || ev.name.to_ascii_lowercase().contains(q)
                        || ev.path.to_ascii_lowercase().contains(q)
                        || ev.cmdline.to_ascii_lowercase().contains(q)
                        || ev.pid.to_string().contains(q)
                };
                matches_q(&q1) && matches_q(&q2)
            })
            .map(|(i, _)| i)
            .collect();

        // Column headers
        let avail_w = ui.available_width().max(700.0);
        let widths = [74.0, 92.0, 64.0, 64.0, 170.0, 74.0, (avail_w - 538.0).max(160.0)];
        let mut xs = [0.0f32; 8];
        for i in 0..7 {
            xs[i + 1] = xs[i] + widths[i];
        }
        let headers = [
            i18n::tr3("Hora", "Time", "Hora"),
            i18n::tr3("Evento", "Event", "Evento"),
            "PID",
            "PPID",
            t("Nome"),
            i18n::tr3("Duração", "Duration", "Duración"),
            i18n::tr3("Linha de Comando / Caminho", "Command Line / Path", "Línea de Comandos / Ruta"),
        ];

        let (hdr_rect, _) = ui.allocate_exact_size(egui::vec2(avail_w, 26.0), Sense::hover());
        let hp = ui.painter_at(hdr_rect);
        hp.rect_filled(hdr_rect, 0.0, theme::panel_bg());
        let font_hdr = FontId::proportional(12.0);
        for (c, title) in headers.iter().enumerate() {
            hp.text(
                Pos2::new(hdr_rect.left() + xs[c] + 8.0, hdr_rect.center().y),
                Align2::LEFT_CENTER,
                *title,
                font_hdr.clone(),
                theme::text_dim(),
            );
        }
        hp.line_segment(
            [hdr_rect.left_bottom(), hdr_rect.right_bottom()],
            Stroke::new(1.0, theme::grid_line()),
        );

        let font_row = FontId::proportional(12.0);
        let font_mono = FontId::monospace(11.5);

        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show_rows(ui, 24.0, filtered.len(), |ui, range| {
                for row_pos in range {
                    let ev_idx = filtered[row_pos];
                    let ev = &self.events[ev_idx];
                    let (rect, resp) =
                        ui.allocate_exact_size(egui::vec2(avail_w, 24.0), Sense::click());
                    let selected = self.selected_idx == Some(ev_idx);
                    let bg = if selected {
                        theme::nav_selected()
                    } else if ev.suspicious_path {
                        Color32::from_rgba_unmultiplied(0xff, 0x98, 0x00, 22)
                    } else if resp.hovered() {
                        theme::nav_hover()
                    } else if row_pos % 2 == 1 {
                        Color32::from_rgba_unmultiplied(255, 255, 255, 4)
                    } else {
                        Color32::TRANSPARENT
                    };
                    let p = ui.painter_at(rect);
                    p.rect_filled(rect, 0.0, bg);

                    if resp.clicked() {
                        self.selected_idx = Some(ev_idx);
                    }
                    if resp.double_clicked() && ev.kind == EventKind::Started {
                        self.open_props_pid = Some(ev.pid);
                    }

                    let (ev_lbl, ev_col) = match ev.kind {
                        EventKind::Started => (
                            i18n::tr3("● Iniciado", "● Started", "● Iniciado"),
                            theme::success_color(),
                        ),
                        EventKind::Exited => (
                            i18n::tr3("■ Encerrado", "■ Exited", "■ Finalizado"),
                            Color32::from_rgb(0xff, 0x6b, 0x6b),
                        ),
                    };
                    let dur_str = ev
                        .duration_secs
                        .map(|s| format!("{s}s"))
                        .unwrap_or_else(|| "—".to_string());
                    let detail = if !ev.cmdline.is_empty() {
                        ev.cmdline.as_str()
                    } else {
                        ev.path.as_str()
                    };
                    let name_col = if ev.suspicious_path {
                        Color32::from_rgb(0xff, 0xb7, 0x4d)
                    } else {
                        theme::text_color()
                    };

                    let cells: [(&str, Color32, bool); 7] = [
                        (&ev.timestamp, theme::text_dim(), true),
                        (ev_lbl, ev_col, false),
                        (&ev.pid.to_string(), theme::text_dim(), true),
                        (&ev.ppid.to_string(), theme::text_dim(), true),
                        (&ev.name, name_col, false),
                        (&dur_str, theme::text_dim(), true),
                        (detail, theme::text_dim(), false),
                    ];
                    let y = rect.center().y;
                    let x0 = rect.left();
                    for (c, (txt, col, mono)) in cells.iter().enumerate() {
                        let cell_rect = Rect::from_min_max(
                            Pos2::new(x0 + xs[c], rect.top()),
                            Pos2::new(x0 + xs[c + 1], rect.bottom()),
                        );
                        let f = if *mono { &font_mono } else { &font_row };
                        let trunc = crate::procs::ellipsize(ui, txt, f, (cell_rect.width() - 12.0).max(10.0));
                        ui.painter().with_clip_rect(cell_rect).text(
                            Pos2::new(cell_rect.left() + 8.0, y),
                            Align2::LEFT_CENTER,
                            trunc,
                            f.clone(),
                            *col,
                        );
                    }

                    let ev_path = ev.path.clone();
                    let ev_cmd = ev.cmdline.clone();
                    let ev_pid = ev.pid;
                    let ev_kind = ev.kind;
                    resp.context_menu(|ui| {
                        if ev_kind == EventKind::Started
                            && ui.button(t("Propriedades do Processo")).clicked()
                        {
                            self.open_props_pid = Some(ev_pid);
                            ui.close();
                        }
                        if !ev_path.is_empty() && ui.button(t("Abrir local do arquivo")).clicked() {
                            crate::native::open_location(&ev_path);
                            ui.close();
                        }
                        if !ev_cmd.is_empty() && ui.button(t("Copiar linha de comando")).clicked() {
                            ui.ctx().copy_text(ev_cmd.clone());
                            ui.close();
                        }
                    });
                }
            });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_suspicious_path_detection() {
        assert!(is_suspicious_exec_path(r"C:\Users\Joao\AppData\Local\Temp\dropper.exe"));
        assert!(is_suspicious_exec_path(r"C:\Users\Public\payload.exe"));
        assert!(is_suspicious_exec_path(r"C:\Users\Joao\Downloads\setup.exe"));
        assert!(!is_suspicious_exec_path(r"C:\Windows\System32\svchost.exe"));
        assert!(!is_suspicious_exec_path(r"C:\Program Files\Rust\cargo.exe"));
        assert!(!is_suspicious_exec_path(""));
    }
}
