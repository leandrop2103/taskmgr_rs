//! Generic table widget plus the secondary tabs: App history, Startup, Users,
//! Details, Services and Settings.

use crate::native::{self, Svc, SvcAction, SvcState};
use crate::theme::{self, BtnKind};
use crate::updater::{APP_VERSION, GITHUB_REPO, UpdateStatus, Updater};
use eframe::egui::{self, Align2, Color32, FontId, Pos2, Rect, Sense, Stroke};
use std::collections::HashMap;
use sysinfo::System;
use windows::Win32::System::Threading::{
    ABOVE_NORMAL_PRIORITY_CLASS, BELOW_NORMAL_PRIORITY_CLASS, HIGH_PRIORITY_CLASS,
    IDLE_PRIORITY_CLASS, NORMAL_PRIORITY_CLASS, REALTIME_PRIORITY_CLASS,
};
use winreg::RegKey;
use winreg::enums::*;

// ---------------------------------------------------------------- table ----

pub struct Cell {
    pub t: String,
    pub n: f64,
    pub heat: f32,
    pub color: Option<Color32>,
}

pub fn txt(t: impl Into<String>) -> Cell {
    Cell {
        t: t.into(),
        n: 0.0,
        heat: 0.0,
        color: None,
    }
}
pub fn col_txt(t: impl Into<String>, color: Color32) -> Cell {
    Cell {
        t: t.into(),
        n: 0.0,
        heat: 0.0,
        color: Some(color),
    }
}
pub fn num(t: impl Into<String>, n: f64, heat: f32) -> Cell {
    Cell {
        t: t.into(),
        n,
        heat,
        color: None,
    }
}

pub struct Col {
    pub title: &'static str,
    pub w: f32,
    pub right: bool,
    pub numeric: bool,
}
pub fn col(title: &'static str, w: f32) -> Col {
    Col {
        title,
        w,
        right: false,
        numeric: false,
    }
}
pub fn ncol(title: &'static str, w: f32) -> Col {
    Col {
        title,
        w,
        right: true,
        numeric: true,
    }
}

pub struct TRow {
    pub id: String,
    pub icon: Option<egui::TextureId>,
    pub cells: Vec<Cell>,
}

pub struct Table {
    pub sort: usize,
    pub desc: bool,
    pub selected: Option<String>,
    pub col_widths: Vec<f32>,
}

impl Default for Table {
    fn default() -> Self {
        Self::new(0, false)
    }
}

impl Table {
    pub fn new(sort: usize, desc: bool) -> Self {
        Self {
            sort,
            desc,
            selected: None,
            col_widths: Vec::new(),
        }
    }

    pub fn show(&mut self, ui: &mut egui::Ui, cols: &[Col], rows: Vec<TRow>) {
        self.show_with_menu(ui, cols, rows, |_, _| {});
    }

    pub fn show_with_menu(
        &mut self,
        ui: &mut egui::Ui,
        cols: &[Col],
        mut rows: Vec<TRow>,
        mut on_context_menu: impl FnMut(&mut egui::Ui, &str),
    ) {
        if cols.is_empty() {
            return;
        }

        let avail_w = ui.available_width();
        let sum: f32 = cols.iter().map(|c| c.w).sum::<f32>().max(1.0);
        let curr_total: f32 = self.col_widths.iter().sum();
        if self.col_widths.len() != cols.len() || (curr_total - avail_w).abs() > 25.0 {
            let total = if avail_w > 100.0 { avail_w } else { 800.0 };
            self.col_widths = cols
                .iter()
                .map(|c| ((c.w / sum) * total).max(52.0))
                .collect();
        }

        let mut xs = Vec::with_capacity(self.col_widths.len() + 1);
        let mut acc = 0.0f32;
        xs.push(acc);
        for w in &self.col_widths {
            acc += *w;
            xs.push(acc);
        }
        let total_cols_w = acc;
        let table_w = total_cols_w.max(avail_w);

        // Header container
        let (hrect, _) = ui.allocate_exact_size(egui::vec2(table_w, 36.0), Sense::hover());
        let p_hdr = ui.painter_at(hrect);
        p_hdr.rect_filled(hrect, 0.0, theme::CONTENT_BG);

        let font_normal = FontId::proportional(12.5);
        let font_header = FontId::proportional(12.0);

        for (i, c) in cols.iter().enumerate() {
            let r = Rect::from_min_max(
                Pos2::new(hrect.left() + xs[i], hrect.top()),
                Pos2::new(hrect.left() + xs[i + 1], hrect.bottom()),
            );

            let click_r = Rect::from_min_max(
                Pos2::new(r.left() + (if i > 0 { 4.0 } else { 0.0 }), r.top()),
                Pos2::new(r.right() - 4.0, r.bottom()),
            );

            let resp = ui.interact(click_r, ui.id().with(("th", i)), Sense::click());
            let is_sorted = self.sort == i;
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
            } else if resp.hovered() {
                p_hdr.rect_filled(btn_r, 5.0, theme::NAV_HOVER);
            }

            if resp.clicked() {
                if self.sort == i {
                    self.desc = !self.desc;
                } else {
                    self.sort = i;
                    self.desc = c.numeric;
                }
            }

            let arrow = if is_sorted {
                if self.desc { " ▾" } else { " ▴" }
            } else {
                ""
            };
            let raw_title = format!("{}{}", crate::i18n::t(c.title), arrow);
            let max_hdr_w = (r.width() - 16.0).max(10.0);
            let title_text = crate::procs::ellipsize(ui, &raw_title, &font_header, max_hdr_w);

            let (pos, al) = if c.right {
                (Pos2::new(r.right() - 8.0, r.center().y), Align2::RIGHT_CENTER)
            } else {
                (Pos2::new(r.left() + 12.0, r.center().y), Align2::LEFT_CENTER)
            };

            let p_clip = ui.painter().with_clip_rect(r.shrink2(egui::vec2(4.0, 0.0)));
            p_clip.text(
                pos,
                al,
                title_text,
                font_header.clone(),
                if is_sorted { theme::ACCENT } else { theme::TEXT_DIM },
            );

            // Divider between columns
            p_hdr.line_segment(
                [Pos2::new(r.right(), hrect.top() + 6.0), Pos2::new(r.right(), hrect.bottom() - 6.0)],
                Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 26)),
            );
        }

        // Bottom border under header
        p_hdr.line_segment(
            [Pos2::new(hrect.left(), hrect.bottom()), Pos2::new(hrect.left() + table_w, hrect.bottom())],
            Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 28)),
        );

        // Draggable column resizing handles on header dividers
        let num_cols = cols.len();
        for i in 0..num_cols {
            let div_x = hrect.left() + xs[i + 1];
            let handle_rect = Rect::from_min_max(
                Pos2::new(div_x - 4.0, hrect.top()),
                Pos2::new(div_x + 4.0, hrect.bottom()),
            );
            let handle_resp = ui.interact(handle_rect, ui.id().with(("th_resize_handle", i)), Sense::drag());

            if handle_resp.hovered() || handle_resp.dragged() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
                p_hdr.line_segment(
                    [Pos2::new(div_x, hrect.top()), Pos2::new(div_x, hrect.bottom())],
                    Stroke::new(2.0, theme::ACCENT),
                );
            }

            if handle_resp.dragged() {
                let min_w = 50.0;
                self.col_widths[i] = (self.col_widths[i] + handle_resp.drag_delta().x).max(min_w);
            }

            if handle_resp.double_clicked() {
                self.col_widths[i] = ((cols[i].w / sum) * avail_w.max(800.0)).max(52.0);
            }
        }

        let sc = self.sort.min(cols.len().saturating_sub(1));
        let numeric = cols.get(sc).map(|c| c.numeric).unwrap_or(false);
        rows.sort_by(|a, b| {
            if sc >= a.cells.len() || sc >= b.cells.len() {
                return std::cmp::Ordering::Equal;
            }
            let o = if numeric {
                a.cells[sc]
                    .n
                    .partial_cmp(&b.cells[sc].n)
                    .unwrap_or(std::cmp::Ordering::Equal)
            } else {
                native::cmp_ignore_ascii_case(&a.cells[sc].t, &b.cells[sc].t)
            };
            if self.desc { o.reverse() } else { o }
        });

        let mut new_selected: Option<String> = None;

        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show_rows(ui, 34.0, rows.len(), |ui, range| {
                for i in range {
                    let row = &rows[i];
                    let (rect, resp) = ui.allocate_exact_size(egui::vec2(table_w, 34.0), Sense::click());
                    let p = ui.painter_at(rect);
                    let sel = self.selected.as_deref() == Some(row.id.as_str());
                    let row_rect = rect.shrink2(egui::vec2(2.0, 1.0));
                    if sel {
                        p.rect_filled(row_rect, 4.0, theme::NAV_SELECTED);
                        let bar = Rect::from_min_size(
                            row_rect.left_center() - egui::vec2(0.0, 7.0),
                            egui::vec2(3.0, 14.0),
                        );
                        p.rect_filled(bar, 1.5, theme::ACCENT);
                    } else if resp.hovered() {
                        p.rect_filled(row_rect, 4.0, theme::NAV_HOVER);
                    } else if i % 2 == 1 {
                        p.rect_filled(
                            row_rect,
                            4.0,
                            Color32::from_rgba_unmultiplied(255, 255, 255, 10),
                        );
                    }

                    // Horizontal bottom row divider line
                    p.line_segment(
                        [
                            Pos2::new(rect.left(), rect.bottom()),
                            Pos2::new(rect.left() + table_w, rect.bottom()),
                        ],
                        Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 15)),
                    );

                    if resp.clicked() {
                        new_selected = Some(row.id.clone());
                    }

                    let row_id = row.id.clone();
                    resp.context_menu(|ui| {
                        new_selected = Some(row_id.clone());
                        on_context_menu(ui, &row_id);
                    });

                    for (c, cell) in row.cells.iter().enumerate() {
                        if c >= cols.len() {
                            break;
                        }
                        let cr = Rect::from_min_max(
                            Pos2::new(rect.left() + xs[c], rect.top()),
                            Pos2::new(rect.left() + xs[c + 1], rect.bottom()),
                        );
                        if cols[c].numeric && cell.heat > 0.03 {
                            let col = theme::lerp(theme::HEAT_BASE, theme::HEAT_MAX, cell.heat);
                            p.rect_filled(cr.shrink2(egui::vec2(2.0, 2.0)), 4.0, col);
                        }

                        let has_icon = c == 0 && row.icon.is_some();
                        if let (true, Some(tex_id)) = (has_icon, row.icon) {
                            let icon_rect = Rect::from_center_size(
                                Pos2::new(cr.left() + 19.0, cr.center().y),
                                egui::vec2(18.0, 18.0),
                            );
                            p.image(
                                tex_id,
                                icon_rect,
                                Rect::from_min_max(Pos2::new(0.0, 0.0), Pos2::new(1.0, 1.0)),
                                Color32::WHITE,
                            );
                        }

                        let left_pad = if has_icon { 34.0 } else { 12.0 };
                        let max_w = (cr.width() - left_pad - 8.0).max(10.0);
                        let truncated = crate::procs::ellipsize(ui, &cell.t, &font_normal, max_w);

                        let (pos, al) = if cols[c].right {
                            (Pos2::new(cr.right() - 8.0, cr.center().y), Align2::RIGHT_CENTER)
                        } else {
                            (Pos2::new(cr.left() + left_pad, cr.center().y), Align2::LEFT_CENTER)
                        };

                        let p_cell = ui.painter().with_clip_rect(cr.shrink2(egui::vec2(2.0, 0.0)));
                        let text_color = cell.color.unwrap_or(theme::TEXT);
                        p_cell.text(pos, al, truncated, font_normal.clone(), text_color);

                        // Vertical cell divider
                        p.line_segment(
                            [Pos2::new(cr.right(), rect.top()), Pos2::new(cr.right(), rect.bottom())],
                            Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 20)),
                        );
                    }
                }
            });

        if let Some(s) = new_selected {
            self.selected = Some(s);
        }
    }
}

pub fn page_header(ui: &mut egui::Ui, title: &str, right: impl FnOnce(&mut egui::Ui)) {
    let title = crate::i18n::t_dyn(title);
    let title = title.as_ref();
    ui.add_space(6.0);
    let avail_w = ui.available_width();
    if avail_w < 820.0 {
        ui.horizontal(|ui| {
            ui.add_space(14.0);
            ui.label(egui::RichText::new(title).size(18.0).strong());
        });
        ui.add_space(2.0);
        ui.horizontal_wrapped(|ui| {
            ui.add_space(14.0);
            right(ui);
        });
    } else {
        ui.horizontal(|ui| {
            ui.add_space(16.0);
            ui.label(egui::RichText::new(title).size(18.0).strong());
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.add_space(16.0);
                right(ui);
            });
        });
    }
    ui.add_space(6.0);
}

fn fmt_mem(b: u64) -> String {
    let mb = b as f64 / 1_048_576.0;
    if mb >= 1024.0 {
        format!("{} GB", crate::i18n::fmt_decimal(mb / 1024.0, 1))
    } else {
        format!("{} MB", crate::i18n::fmt_decimal(mb, 1))
    }
}

fn fmt_pct(v: f32) -> String {
    if v <= 0.04 {
        "0%".into()
    } else if v < 10.0 {
        crate::i18n::fmt_pct_1(v)
    } else {
        format!("{:.0}%", v)
    }
}

// -------------------------------------------------------------- history ----

#[derive(Default)]
pub struct HistoryState {
    map: HashMap<String, (f64, u64)>, // exe -> (cpu seconds, disk bytes)
    table: Option<Table>,
}

impl HistoryState {
    pub fn update(&mut self, sys: &System, dt: f32) {
        for p in sys.processes().values() {
            let e = self
                .map
                .entry(p.name().to_string_lossy().to_string())
                .or_default();
            e.0 += p.cpu_usage() as f64 / 100.0 * dt as f64;
            let d = p.disk_usage();
            e.1 += d.read_bytes + d.written_bytes;
        }
    }

    pub fn ui(&mut self, ui: &mut egui::Ui, search: &str) {
        let mut clear = false;
        page_header(ui, "Histórico de aplicativos", |ui| {
            if theme::fluent_button(ui, "\u{E74D}", "Limpar histórico de uso", !self.map.is_empty()).clicked() {
                clear = true;
            }
            ui.add_space(8.0);
            ui.label(egui::RichText::new("Uso acumulado de recursos").size(12.0).color(theme::TEXT_DIM));
        });
        if clear {
            self.map.clear();
        }
        let table = self.table.get_or_insert_with(|| Table::new(1, true));
        let q = search.to_lowercase();
        let rows = self
            .map
            .iter()
            .filter(|(k, v)| (q.is_empty() || k.to_lowercase().contains(&q)) && (v.0 > 0.0 || v.1 > 0))
            .map(|(k, v)| TRow {
                id: k.clone(),
                icon: None,
                cells: vec![
                    txt(k.trim_end_matches(".exe")),
                    num(
                        format!(
                            "{}:{:02}:{:02}",
                            (v.0 as u64) / 3600,
                            (v.0 as u64) % 3600 / 60,
                            (v.0 as u64) % 60
                        ),
                        v.0,
                        (v.0 as f32 / 120.0).clamp(0.0, 1.0),
                    ),
                    num(
                        fmt_mem(v.1),
                        v.1 as f64,
                        (v.1 as f32 / (500.0 * 1_048_576.0)).clamp(0.0, 1.0),
                    ),
                ],
            })
            .collect();
        table.show_with_menu(
            ui,
            &[col("Nome", 4.0), ncol("Tempo de CPU", 1.5), ncol("E/S de disco", 1.5)],
            rows,
            |ui, row_id| {
                if ui.button("\u{E721}  Pesquisar online").clicked() {
                    native::search_online(row_id);
                    ui.close();
                }
            },
        );
    }
}

// -------------------------------------------------------------- startup ----

#[derive(Clone)]
pub enum StartupKind {
    Registry {
        hive: isize, // 0 = HKCU, 1 = HKLM
        subkey: &'static str,
        approved: &'static str,
        value_name: String,
    },
    Folder {
        hive: isize,
        file_name: String,
    },
    UwpTask {
        pkg_family: String,
        task_id: String,
    },
}

#[derive(Clone)]
pub struct StartupItem {
    pub id: String,
    pub name: String,
    pub publisher: String,
    pub command: String,
    pub icon_path: String,
    pub scope: &'static str,
    pub enabled: bool,
    pub kind: StartupKind,
}

const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const RUN_ONCE: &str = r"Software\Microsoft\Windows\CurrentVersion\RunOnce";
const RUN_WOW64: &str = r"Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Run";
const RUN_ONCE_WOW64: &str = r"Software\WOW6432Node\Microsoft\Windows\CurrentVersion\RunOnce";
const APPROVED_RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";
const APPROVED_RUN32: &str =
    r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run32";
const APPROVED_FOLDER: &str =
    r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\StartupFolder";
const UWP_SYS_APPDATA: &str =
    r"Software\Classes\Local Settings\Software\Microsoft\Windows\CurrentVersion\AppModel\SystemAppData";
const UWP_REPO_PACKAGES: &str =
    r"Software\Classes\Local Settings\Software\Microsoft\Windows\CurrentVersion\AppModel\Repository\Packages";

fn hive(h: isize) -> RegKey {
    RegKey::predef(if h == 0 {
        HKEY_CURRENT_USER
    } else {
        HKEY_LOCAL_MACHINE
    })
}

fn is_enabled(h: isize, approved: &str, name: &str) -> bool {
    hive(h)
        .open_subkey(approved)
        .and_then(|k| k.get_raw_value(name))
        .map(|v| {
            // In Windows StartupApproved: 0x02 or 0x06 = enabled, 0x03 or odd = disabled
            v.bytes.first().map(|b| *b % 2 == 0).unwrap_or(true)
        })
        .unwrap_or(true)
}

fn expand_env_vars(s: &str) -> String {
    let mut out = s.to_string();
    for var in [
        "ProgramFiles(x86)",
        "ProgramFiles",
        "ProgramW6432",
        "LOCALAPPDATA",
        "APPDATA",
        "ProgramData",
        "SystemRoot",
        "windir",
        "USERPROFILE",
    ] {
        let token = format!("%{var}%");
        if out.to_ascii_lowercase().contains(&token.to_ascii_lowercase())
            && let Ok(val) = std::env::var(var)
        {
            let low_out = out.to_ascii_lowercase();
            let low_tok = token.to_ascii_lowercase();
            if let Some(idx) = low_out.find(&low_tok) {
                out.replace_range(idx..idx + token.len(), &val);
            }
        }
    }
    out
}

pub fn extract_exe_path(cmd: &str) -> String {
    let expanded = expand_env_vars(cmd.trim());
    let trimmed = expanded.trim();
    if let Some(rest) = trimmed.strip_prefix('"')
        && let Some(end_q) = rest.find('"')
    {
        return rest[..end_q].to_string();
    }
    // Check for unquoted path with spaces ending in .exe / .bat / .cmd / .lnk
    let lower = trimmed.to_ascii_lowercase();
    for ext in [".exe", ".lnk", ".bat", ".cmd"] {
        if let Some(pos) = lower.find(ext) {
            let candidate = &trimmed[..pos + ext.len()];
            return candidate.trim().to_string();
        }
    }
    if let Some((first, _)) = trimmed.split_once(char::is_whitespace) {
        first.to_string()
    } else {
        trimmed.to_string()
    }
}

fn friendly_uwp_name(pkg_family: &str, task_id: &str) -> String {
    let base = pkg_family.split('_').next().unwrap_or(pkg_family);
    let low = base.to_ascii_lowercase();
    if low.contains("whatsapp") {
        return "WhatsApp".to_string();
    }
    if low.contains("windowsterminal") {
        return "Terminal do Windows".to_string();
    }
    if low.contains("commandpalette") {
        return "Paleta de Comandos (PowerToys)".to_string();
    }
    if low.contains("microsoftpcmanager") {
        return "Microsoft PC Manager".to_string();
    }
    if low.contains("microsoft.todos") {
        return "Microsoft To Do".to_string();
    }
    if low.contains("devhome") {
        return "Dev Home".to_string();
    }
    if low.contains("yourphone") {
        return "Vincular ao Celular (Phone Link)".to_string();
    }
    if low.contains("crossdevice") {
        return "Experiências entre Dispositivos".to_string();
    }
    if low.starts_with("files") {
        return "Files App".to_string();
    }
    if low.contains("spotify") {
        return "Spotify".to_string();
    }
    if low.contains("msteams") || low.contains("teams") {
        return "Microsoft Teams".to_string();
    }
    // Strip vendor prefix like "5319275A." or "Microsoft."
    let cleaned = if let Some((_, rest)) = base.rsplit_once('.') {
        rest
    } else {
        base
    };
    if !cleaned.is_empty() {
        cleaned.to_string()
    } else {
        task_id.to_string()
    }
}

/// Resolves a UWP PackageFamilyName to `(display_name, publisher, exe_path)` via `AppModel\Repository\Packages`.
fn resolve_uwp_package(pkg_family: &str, task_id: &str) -> (String, String, String) {
    let family_prefix = pkg_family.split('_').next().unwrap_or(pkg_family);
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let mut root_folder = String::new();
    if let Ok(pkgs_key) = hkcu.open_subkey(UWP_REPO_PACKAGES) {
        for sub_name in pkgs_key.enum_keys().flatten() {
            if sub_name.starts_with(&format!("{family_prefix}_"))
                && let Ok(sub) = pkgs_key.open_subkey(&sub_name)
            {
                let rf: String = sub.get_value("PackageRootFolder").unwrap_or_default();
                if !rf.is_empty() {
                    root_folder = rf;
                    break;
                }
            }
        }
    }

    let mut exe_path = String::new();
    if !root_folder.is_empty() {
        // Parse AppxManifest.xml for Executable="...exe"
        let manifest_path = format!(r"{root_folder}\AppxManifest.xml");
        if let Ok(xml) = std::fs::read_to_string(&manifest_path)
            && let Some(idx) = xml.find("Executable=\"")
        {
            let rest = &xml[idx + 12..];
            if let Some(end_q) = rest.find('"') {
                let rel_exe = &rest[..end_q];
                let candidate = format!(r"{root_folder}\{rel_exe}");
                if std::path::Path::new(&candidate).exists() {
                    exe_path = candidate;
                }
            }
        }
        // Fallback: search top-level .exe in root_folder
        if exe_path.is_empty()
            && let Ok(rd) = std::fs::read_dir(&root_folder)
        {
            for entry in rd.flatten() {
                let p = entry.path();
                if p.extension()
                    .map(|e| e.eq_ignore_ascii_case("exe"))
                    .unwrap_or(false)
                {
                    exe_path = p.to_string_lossy().to_string();
                    break;
                }
            }
        }
    }

    let (pe_desc, pe_company, _) = if !exe_path.is_empty() {
        crate::procexp_props::query_pe_version_info(&exe_path, task_id)
    } else {
        (String::new(), String::new(), String::new())
    };

    let display_name = if !pe_desc.trim().is_empty() {
        pe_desc
    } else {
        friendly_uwp_name(pkg_family, task_id)
    };
    let publisher = if !pe_company.trim().is_empty() {
        pe_company
    } else if pkg_family.to_ascii_lowercase().contains("microsoft") {
        "Microsoft Corporation".to_string()
    } else {
        String::new()
    };

    (display_name, publisher, exe_path)
}

pub fn load_startup() -> Vec<StartupItem> {
    let mut out = vec![];
    let mut seen_ids = std::collections::HashSet::new();

    // 1. Classic 64-bit & 32-bit (WOW6432Node) Run and RunOnce keys in HKCU and HKLM
    let reg_sources: [(isize, &str, &'static str, &'static str); 8] = [
        (0, RUN, APPROVED_RUN, "Usuário (Registro)"),
        (1, RUN, APPROVED_RUN, "Sistema (HKLM)"),
        (0, RUN_WOW64, APPROVED_RUN32, "Usuário (32-bit)"),
        (1, RUN_WOW64, APPROVED_RUN32, "Sistema (WOW64)"),
        (0, RUN_ONCE, APPROVED_RUN, "Usuário (RunOnce)"),
        (1, RUN_ONCE, APPROVED_RUN, "Sistema (RunOnce)"),
        (0, RUN_ONCE_WOW64, APPROVED_RUN32, "Usuário (RunOnce 32)"),
        (1, RUN_ONCE_WOW64, APPROVED_RUN32, "Sistema (RunOnce 32)"),
    ];

    for (h, subkey_path, approved_path, scope_lbl) in reg_sources {
        if let Ok(k) = hive(h).open_subkey(subkey_path) {
            for (val_name, _) in k.enum_values().flatten() {
                if val_name.trim().is_empty() {
                    continue;
                }
                let command: String = k.get_value(&val_name).unwrap_or_default();
                if command.trim().is_empty() {
                    continue;
                }
                let dedup_key = format!("{h}:{}", val_name.to_lowercase());
                if !seen_ids.insert(dedup_key) {
                    continue;
                }
                let exe_path = extract_exe_path(&command);
                let (pe_desc, pe_company, _) = if !exe_path.is_empty() {
                    crate::procexp_props::query_pe_version_info(&exe_path, &val_name)
                } else {
                    (String::new(), String::new(), String::new())
                };
                let display_name = if !pe_desc.trim().is_empty() {
                    pe_desc
                } else {
                    val_name.clone()
                };
                out.push(StartupItem {
                    id: format!("{h}:{subkey_path}:{val_name}"),
                    enabled: is_enabled(h, approved_path, &val_name),
                    name: display_name,
                    publisher: pe_company,
                    command,
                    icon_path: exe_path,
                    scope: scope_lbl,
                    kind: StartupKind::Registry {
                        hive: h,
                        subkey: subkey_path,
                        approved: approved_path,
                        value_name: val_name,
                    },
                });
            }
        }
    }

    // 2. Startup Folders (User APPDATA & Common ProgramData)
    let dirs = [
        (
            0isize,
            "Pasta Inicializar (Usuário)",
            std::env::var("APPDATA")
                .map(|a| format!(r"{a}\Microsoft\Windows\Start Menu\Programs\Startup")),
        ),
        (
            1isize,
            "Pasta Inicializar (Sistema)",
            std::env::var("ProgramData")
                .map(|a| format!(r"{a}\Microsoft\Windows\Start Menu\Programs\Startup")),
        ),
    ];
    for (h, scope_lbl, d) in dirs {
        let Ok(d) = d else { continue };
        let Ok(rd) = std::fs::read_dir(&d) else { continue };
        for e in rd.flatten() {
            let file = e.file_name().to_string_lossy().to_string();
            if file.eq_ignore_ascii_case("desktop.ini") {
                continue;
            }
            let full_path = e.path().to_string_lossy().to_string();
            let clean_name = file
                .rsplit_once('.')
                .map(|x| x.0.to_string())
                .unwrap_or_else(|| file.clone());
            out.push(StartupItem {
                id: format!("{h}:folder:{file}"),
                enabled: is_enabled(h, APPROVED_FOLDER, &file),
                name: clean_name,
                publisher: String::new(),
                command: full_path.clone(),
                icon_path: full_path,
                scope: scope_lbl,
                kind: StartupKind::Folder {
                    hive: h,
                    file_name: file,
                },
            });
        }
    }

    // 3. UWP / Microsoft Store StartupTask apps (SystemAppData)
    // This is where Windows 11 Task Manager gets WhatsApp, Terminal, Spotify, Files, Teams, PowerToys CommandPalette, DevHome, Phone Link, etc.
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    if let Ok(sys_appdata) = hkcu.open_subkey(UWP_SYS_APPDATA) {
        for pkg_family in sys_appdata.enum_keys().flatten() {
            let Ok(pkg_key) = sys_appdata.open_subkey(&pkg_family) else {
                continue;
            };
            for task_id in pkg_key.enum_keys().flatten() {
                // Skip non-StartupTask internal subkeys
                if matches!(
                    task_id.as_str(),
                    "PersistedStorageItemTable" | "PSR" | "Schemas" | " SplashScreen" | "SplashScreen"
                ) {
                    continue;
                }
                let Ok(task_key) = pkg_key.open_subkey(&task_id) else {
                    continue;
                };
                // A valid StartupTask subkey has a DWORD `State` value (0, 1 = disabled; 2 = enabled)
                let Ok(state_val) = task_key.get_value::<u32, _>("State") else {
                    continue;
                };
                let enabled = state_val == 2;
                let (display_name, publisher, exe_path) = resolve_uwp_package(&pkg_family, &task_id);
                let cmd_display = if !exe_path.is_empty() {
                    exe_path.clone()
                } else {
                    format!("UWP: {pkg_family} ({task_id})")
                };
                out.push(StartupItem {
                    id: format!("uwp:{pkg_family}:{task_id}"),
                    enabled,
                    name: display_name,
                    publisher,
                    command: cmd_display,
                    icon_path: exe_path,
                    scope: "Aplicativo UWP / Loja",
                    kind: StartupKind::UwpTask {
                        pkg_family: pkg_family.clone(),
                        task_id,
                    },
                });
            }
        }
    }

    out
}

fn set_startup_enabled(item: &StartupItem, enable: bool) -> Result<(), String> {
    match &item.kind {
        StartupKind::Registry {
            hive: h,
            approved,
            value_name,
            ..
        } => {
            if value_name.trim().is_empty() {
                return Err("Nome do item de inicialização inválido.".into());
            }
            let (key, _) = hive(*h)
                .create_subkey_with_flags(approved, KEY_SET_VALUE | KEY_READ)
                .map_err(|e| e.to_string())?;
            let mut data = vec![0u8; 12];
            data[0] = if enable { 2 } else { 3 };
            key.set_raw_value(
                value_name,
                &winreg::RegValue {
                    bytes: data,
                    vtype: REG_BINARY,
                },
            )
            .map_err(|e| e.to_string())
        }
        StartupKind::Folder { hive: h, file_name } => {
            if file_name.trim().is_empty() {
                return Err("Arquivo de inicialização inválido.".into());
            }
            let (key, _) = hive(*h)
                .create_subkey_with_flags(APPROVED_FOLDER, KEY_SET_VALUE | KEY_READ)
                .map_err(|e| e.to_string())?;
            let mut data = vec![0u8; 12];
            data[0] = if enable { 2 } else { 3 };
            key.set_raw_value(
                file_name,
                &winreg::RegValue {
                    bytes: data,
                    vtype: REG_BINARY,
                },
            )
            .map_err(|e| e.to_string())
        }
        StartupKind::UwpTask {
            pkg_family,
            task_id,
        } => {
            let subkey_path = format!(r"{UWP_SYS_APPDATA}\{pkg_family}\{task_id}");
            let hkcu = RegKey::predef(HKEY_CURRENT_USER);
            let key = hkcu
                .open_subkey_with_flags(&subkey_path, KEY_SET_VALUE | KEY_READ)
                .map_err(|e| e.to_string())?;
            let new_state: u32 = if enable { 2 } else { 1 };
            key.set_value("State", &new_state)
                .map_err(|e| e.to_string())?;
            let user_enabled: u32 = if enable { 1 } else { 0 };
            let _ = key.set_value("UserEnabledStartupOnce", &user_enabled);
            Ok(())
        }
    }
}

fn delete_startup_item(item: &StartupItem) -> Result<(), String> {
    match &item.kind {
        StartupKind::Registry {
            hive: h,
            subkey,
            approved,
            value_name,
        } => {
            let k = hive(*h)
                .open_subkey_with_flags(subkey, winreg::enums::KEY_SET_VALUE)
                .map_err(|e| e.to_string())?;
            let _ = k.delete_value(value_name);
            if let Ok(appr_key) = hive(*h).open_subkey_with_flags(approved, winreg::enums::KEY_SET_VALUE) {
                let _ = appr_key.delete_value(value_name);
            }
            Ok(())
        }
        StartupKind::Folder { .. } => {
            if !item.command.is_empty() && std::path::Path::new(&item.command).exists() {
                std::fs::remove_file(&item.command)
                    .map_err(|e| format!("Falha ao remover arquivo de inicialização: {e}"))?;
            }
            Ok(())
        }
        StartupKind::UwpTask {
            pkg_family,
            task_id,
        } => {
            let subkey_path = format!(r"{UWP_SYS_APPDATA}\{pkg_family}\{task_id}");
            let hkcu = RegKey::predef(HKEY_CURRENT_USER);
            if let Ok(key) = hkcu.open_subkey_with_flags(&subkey_path, winreg::enums::KEY_SET_VALUE | winreg::enums::KEY_READ) {
                let _ = key.set_value("State", &1u32);
                let _ = key.set_value("UserEnabledStartupOnce", &0u32);
            }
            Ok(())
        }
    }
}

pub struct StartupState {
    items: Vec<StartupItem>,
    table: Table,
    icons: HashMap<String, Option<egui::TextureHandle>>,
    generic_icon: Option<egui::TextureHandle>,
}

impl Default for StartupState {
    fn default() -> Self {
        Self {
            items: vec![],
            table: Table::new(0, false),
            icons: HashMap::new(),
            generic_icon: None,
        }
    }
}

impl StartupState {
    pub fn reload(&mut self) {
        self.items = load_startup();
    }

    pub fn ui(&mut self, ui: &mut egui::Ui, search: &str, toast: &mut Option<String>) {
        // Ensure generic fallback icon is loaded
        if self.generic_icon.is_none()
            && let Some((w, h, rgba)) = native::extract_generic_icon_rgba()
        {
            let color_img = egui::ColorImage::from_rgba_unmultiplied([w, h], &rgba);
            self.generic_icon = Some(ui.ctx().load_texture(
                "startup_generic_icon",
                color_img,
                egui::TextureOptions::LINEAR,
            ));
        }

        // Load and cache icons for all startup items
        for item in &self.items {
            if !self.icons.contains_key(&item.id) {
                let handle = if !item.icon_path.is_empty() {
                    native::extract_icon_rgba(&item.icon_path).map(|(w, h, rgba)| {
                        let color_img = egui::ColorImage::from_rgba_unmultiplied([w, h], &rgba);
                        ui.ctx().load_texture(
                            format!("startup_icon_{}", item.id),
                            color_img,
                            egui::TextureOptions::LINEAR,
                        )
                    })
                } else {
                    None
                };
                self.icons.insert(item.id.clone(), handle);
            }
        }

        let sel = self
            .table
            .selected
            .clone()
            .and_then(|id| self.items.iter().find(|i| i.id == id).cloned());
        let mut toggle_action: Option<StartupItem> = None;
        let mut delete_action: Option<StartupItem> = None;

        // Shortcut Delete or Ctrl+D to delete selected startup application
        if let Some(s) = &sel
            && ui.input(|i| i.key_pressed(egui::Key::Delete) || (i.modifiers.command && i.key_pressed(egui::Key::D)))
        {
            delete_action = Some(s.clone());
        }

        page_header(ui, "Aplicativos de inicialização", |ui| {
            let (icon, label, kind) = match &sel {
                Some(i) if i.enabled => ("\u{E711}", "Desabilitar", BtnKind::Danger),
                _ => ("\u{E73E}", "Habilitar", BtnKind::Primary),
            };
            if theme::fluent_button_ex(ui, icon, None, label, sel.is_some(), kind).clicked() {
                toggle_action = sel.clone();
            }
            if let Some(s) = &sel {
                if theme::fluent_button_ex(
                    ui,
                    "\u{E74D}",
                    Some(Color32::from_rgb(0xff, 0x7b, 0x82)),
                    "Excluir [Del]",
                    true,
                    BtnKind::Danger,
                )
                .clicked()
                {
                    delete_action = Some(s.clone());
                }
                let exe_p = if !s.icon_path.is_empty() {
                    s.icon_path.clone()
                } else {
                    extract_exe_path(&s.command)
                };
                if theme::fluent_button(ui, "\u{E8DA}", "Abrir local do arquivo", !exe_p.is_empty()).clicked() {
                    native::open_location(&exe_p);
                }
            }
        });

        let q = search.to_lowercase();
        let rows = self
            .items
            .iter()
            .filter(|i| {
                q.is_empty()
                    || i.name.to_lowercase().contains(&q)
                    || i.publisher.to_lowercase().contains(&q)
                    || i.command.to_lowercase().contains(&q)
            })
            .map(|i| {
                let impact = if !i.enabled {
                    "Nenhum"
                } else if matches!(i.kind, StartupKind::Registry { hive: 1, .. }) {
                    "Médio"
                } else {
                    "Baixo"
                };
                let icon_tex_id = self
                    .icons
                    .get(&i.id)
                    .and_then(|opt| opt.as_ref())
                    .or(self.generic_icon.as_ref())
                    .map(|t| t.id());
                let (status_text, status_color) = if i.enabled {
                    ("Habilitado", Color32::from_rgb(0x58, 0xd6, 0x8d))
                } else {
                    ("Desabilitado", Color32::from_rgb(0xff, 0x6b, 0x6b))
                };
                TRow {
                    id: i.id.clone(),
                    icon: icon_tex_id,
                    cells: vec![
                        txt(&i.name),
                        txt(if i.publisher.is_empty() {
                            "—"
                        } else {
                            &i.publisher
                        }),
                        col_txt(status_text, status_color),
                        txt(impact),
                        txt(i.scope),
                        txt(&i.command),
                    ],
                }
            })
            .collect();

        let items_snapshot = self.items.clone();
        self.table.show_with_menu(
            ui,
            &[
                col("Nome", 2.3),
                col("Fornecedor", 1.5),
                col("Status", 1.1),
                col("Impacto na inicialização", 1.4),
                col("Origem", 1.4),
                col("Comando / Caminho", 3.5),
            ],
            rows,
            |ui, row_id| {
                if let Some(it) = items_snapshot.iter().find(|x| x.id == row_id) {
                    let lbl = if it.enabled {
                        "\u{E711}  Desabilitar"
                    } else {
                        "\u{E73E}  Habilitar"
                    };
                    if ui.button(lbl).clicked() {
                        toggle_action = Some(it.clone());
                        ui.close();
                    }
                    ui.separator();
                    let exe_p = if !it.icon_path.is_empty() {
                        it.icon_path.clone()
                    } else {
                        extract_exe_path(&it.command)
                    };
                    if !exe_p.is_empty() && ui.button("\u{E8DA}  Abrir local do arquivo").clicked() {
                        native::open_location(&exe_p);
                        ui.close();
                    }
                    if ui.button("\u{E721}  Pesquisar online").clicked() {
                        native::search_online(&it.name);
                        ui.close();
                    }
                    if !exe_p.is_empty() && ui.button("\u{E946}  Propriedades").clicked() {
                        native::open_file_properties(&exe_p);
                        ui.close();
                    }
                    ui.separator();
                    if ui.button("\u{E74D}  Excluir da inicialização  (Del / Ctrl+D)").clicked() {
                        delete_action = Some(it.clone());
                        ui.close();
                    }
                }
            },
        );

        if let Some(i) = toggle_action {
            match set_startup_enabled(&i, !i.enabled) {
                Ok(()) => {
                    *toast = Some(format!(
                        "{} {}.",
                        i.name,
                        if i.enabled { "desabilitado" } else { "habilitado" }
                    ))
                }
                Err(e) => *toast = Some(format!("Falha: {e}")),
            }
            self.reload();
        }

        if let Some(i) = delete_action {
            match delete_startup_item(&i) {
                Ok(()) => {
                    *toast = Some(format!("'{}' removido da inicialização com sucesso.", i.name));
                    self.table.selected = None;
                }
                Err(e) => *toast = Some(format!("Falha ao excluir da inicialização: {e}")),
            }
            self.reload();
        }
    }
}

// ---------------------------------------------------------------- users ----

pub struct UsersState {
    table: Table,
}
impl Default for UsersState {
    fn default() -> Self {
        Self {
            table: Table::new(0, false),
        }
    }
}

impl UsersState {
    pub fn ui(&mut self, ui: &mut egui::Ui, sys: &System, users: &sysinfo::Users, dt: f32) {
        let _ = dt;
        page_header(ui, "Usuários", |_| {});
        let ncpu = sys.cpus().len().max(1) as f32;
        let total_mem = sys.total_memory().max(1) as f32;
        let mut map: HashMap<String, (f32, u64, usize)> = HashMap::new();
        for p in sys.processes().values() {
            let name = p
                .user_id()
                .and_then(|u| users.get_user_by_id(u))
                .map(|u| u.name().to_string())
                .unwrap_or_else(|| "Sistema".into());
            let e = map.entry(name).or_default();
            e.0 += p.cpu_usage() / ncpu;
            e.1 += p.memory();
            e.2 += 1;
        }
        let rows = map
            .into_iter()
            .map(|(k, v)| TRow {
                id: k.clone(),
                icon: None,
                cells: vec![
                    txt(format!("{k} ({} processos)", v.2)),
                    txt("Ativo"),
                    num(fmt_pct(v.0), v.0 as f64, v.0 / 50.0),
                    num(fmt_mem(v.1), v.1 as f64, v.1 as f32 / total_mem * 4.0),
                ],
            })
            .collect();
        self.table.show(
            ui,
            &[
                col("Usuário", 4.0),
                col("Status", 1.5),
                ncol("CPU", 1.0),
                ncol("Memória", 1.2),
            ],
            rows,
        );
    }
}

// -------------------------------------------------------------- details ----

pub struct DetailsState {
    table: Table,
    pub open_props_pid: Option<u32>,
}
impl Default for DetailsState {
    fn default() -> Self {
        Self {
            table: Table::new(1, false),
            open_props_pid: None,
        }
    }
}

impl DetailsState {
    pub fn select_pid(&mut self, pid: u32) {
        self.table.selected = Some(pid.to_string());
    }

    pub fn ui(
        &mut self,
        ui: &mut egui::Ui,
        sys: &System,
        users: &sysinfo::Users,
        search: &str,
        toast: &mut Option<String>,
    ) {
        let sel_pid: Option<u32> = self.table.selected.as_ref().and_then(|s| s.parse().ok());
        let mut kill_pid: Option<u32> = None;

        if let Some(pid) = sel_pid
            && ui.input(|i| i.key_pressed(egui::Key::Delete))
        {
            kill_pid = Some(pid);
        }

        page_header(ui, "Detalhes", |ui| {
            if theme::fluent_button_ex(
                ui,
                "\u{E711}",
                Some(Color32::from_rgb(0xff, 0x7b, 0x82)),
                "Finalizar tarefa",
                sel_pid.is_some(),
                BtnKind::Danger,
            )
            .clicked()
            {
                kill_pid = sel_pid;
            }
        });

        let ncpu = sys.cpus().len().max(1) as f32;
        let total_mem = sys.total_memory().max(1) as f32;
        let q = search.to_lowercase();

        let mut proc_info_map: HashMap<String, (u32, String, String)> = HashMap::new();
        let rows = sys
            .processes()
            .iter()
            .filter(|(pid, p)| {
                q.is_empty()
                    || p.name().to_string_lossy().to_lowercase().contains(&q)
                    || pid.as_u32().to_string().contains(&q)
            })
            .map(|(pid, p)| {
                let pid_u = pid.as_u32();
                let pid_s = pid_u.to_string();
                let name_s = p.name().to_string_lossy().to_string();
                let exe_s = p.exe().map(|e| e.to_string_lossy().to_string()).unwrap_or_default();
                proc_info_map.insert(pid_s.clone(), (pid_u, name_s.clone(), exe_s.clone()));
                let cpu = p.cpu_usage() / ncpu;
                TRow {
                    id: pid_s.clone(),
                    icon: None,
                    cells: vec![
                        txt(name_s),
                        num(pid_s, pid_u as f64, 0.0),
                        txt("Em execução"),
                        txt(
                            p.user_id()
                                .and_then(|u| users.get_user_by_id(u))
                                .map(|u| u.name().to_string())
                                .unwrap_or_else(|| "SISTEMA".into()),
                        ),
                        num(fmt_pct(cpu), cpu as f64, cpu / 50.0),
                        num(
                            fmt_mem(p.memory()),
                            p.memory() as f64,
                            p.memory() as f32 / total_mem * 4.0,
                        ),
                        txt(exe_s),
                    ],
                }
            })
            .collect();

        let mut prio_change: Option<(u32, windows::Win32::System::Threading::PROCESS_CREATION_FLAGS, &'static str)> = None;
        let mut io_change: Option<(u32, u32, &'static str)> = None;
        let mut mem_change: Option<(u32, u32, &'static str)> = None;
        let mut aff_change: Option<(u32, usize, &'static str)> = None;
        let mut eco_change: Option<u32> = None;
        let mut props_pid: Option<u32> = None;
        let mut kill_tree_pid: Option<u32> = None;
        let mut dump_proc: Option<(u32, String)> = None;
        let mut suspend_pid: Option<u32> = None;
        let mut resume_pid: Option<u32> = None;

        self.table.show_with_menu(
            ui,
            &[
                col("Nome", 2.2),
                ncol("PID", 0.8),
                col("Status", 1.1),
                col("Nome de usuário", 1.6),
                ncol("CPU", 0.8),
                ncol("Memória", 1.1),
                col("Caminho", 4.0),
            ],
            rows,
            |ui, row_id| {
                if let Some((pid, name, exe_path)) = proc_info_map.get(row_id) {
                    ui.label(egui::RichText::new(format!("{name} (PID {pid})")).strong());
                    ui.separator();
                    if ui.button("\u{E711}  Finalizar tarefa").clicked() {
                        kill_pid = Some(*pid);
                        ui.close();
                    }
                    if ui.button("❌  Finalizar árvore de processos").clicked() {
                        kill_tree_pid = Some(*pid);
                        ui.close();
                    }
                    if ui.button("⏸  Suspender processo").clicked() {
                        suspend_pid = Some(*pid);
                        ui.close();
                    }
                    if ui.button("▶  Retomar processo").clicked() {
                        resume_pid = Some(*pid);
                        ui.close();
                    }
                    if ui.button("💾  Criar arquivo de despejo (Dump)").clicked() {
                        dump_proc = Some((*pid, name.clone()));
                        ui.close();
                    }
                    if ui.button("\u{EC42}  Modo de eficiência").clicked() {
                        eco_change = Some(*pid);
                        ui.close();
                    }
                    ui.menu_button("Definir prioridade", |ui| {
                        let opts = [
                            ("Tempo real", REALTIME_PRIORITY_CLASS),
                            ("Alta", HIGH_PRIORITY_CLASS),
                            ("Acima do normal", ABOVE_NORMAL_PRIORITY_CLASS),
                            ("Normal", NORMAL_PRIORITY_CLASS),
                            ("Abaixo do normal", BELOW_NORMAL_PRIORITY_CLASS),
                            ("Baixa", IDLE_PRIORITY_CLASS),
                        ];
                        for (lbl, flag) in opts {
                            if ui.button(lbl).clicked() {
                                prio_change = Some((*pid, flag, lbl));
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
                                io_change = Some((*pid, val, lbl));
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
                                mem_change = Some((*pid, val, lbl));
                                ui.close();
                            }
                        }
                    });
                    ui.menu_button("⚙  Definir afinidade de CPU (Núcleos)", |ui| {
                        let topo = native::get_cpu_core_topology();
                        let all_mask = if topo.total_logical_cores >= 64 { usize::MAX } else { (1usize << topo.total_logical_cores) - 1 };
                        if ui.button(format!("Todos os Núcleos ({})", topo.total_logical_cores)).clicked() {
                            aff_change = Some((*pid, all_mask, "Todos os Núcleos"));
                            ui.close();
                        }
                        if topo.is_hybrid {
                            if ui.button("🚀  Apenas P-Cores (Desempenho)").clicked() {
                                aff_change = Some((*pid, topo.p_core_mask, "Apenas P-Cores"));
                                ui.close();
                            }
                            if ui.button("🌱  Apenas E-Cores (Eficiência)").clicked() {
                                aff_change = Some((*pid, topo.e_core_mask, "Apenas E-Cores"));
                                ui.close();
                            }
                        } else if topo.total_logical_cores >= 4 {
                            let half = topo.total_logical_cores / 2;
                            let half_mask = (1usize << half) - 1;
                            if ui.button(format!("Primeiros {} Cores", half)).clicked() {
                                aff_change = Some((*pid, half_mask, "Primeiros Cores"));
                                ui.close();
                            }
                        }
                    });
                    ui.separator();
                    if !exe_path.is_empty() && ui.button("\u{E8DA}  Abrir local do arquivo").clicked() {
                        native::open_location(exe_path);
                        ui.close();
                    }
                    if ui.button("\u{E721}  Pesquisar online").clicked() {
                        native::search_online(name);
                        ui.close();
                    }
                    if ui.button("\u{E946}  Propriedades").clicked() {
                        props_pid = Some(*pid);
                        ui.close();
                    }
                }
            },
        );

        if let Some(pid) = props_pid {
            self.open_props_pid = Some(pid);
        }
        if let Some(pid) = kill_pid {
            *toast = Some(match native::kill(pid) {
                Ok(()) => format!("Processo {pid} finalizado."),
                Err(e) => format!("Não foi possível finalizar {pid}: {e}"),
            });
        }
        if let Some(pid) = kill_tree_pid {
            *toast = Some(match native::kill_process_tree(pid) {
                Ok(c) => format!("Árvore finalizada: {c} processo(s) encerrado(s)."),
                Err(e) => format!("Falha ao finalizar árvore: {e}"),
            });
        }
        if let Some(pid) = suspend_pid {
            *toast = Some(match native::suspend_process(pid) {
                Ok(()) => format!("Processo {pid} suspenso com sucesso."),
                Err(e) => format!("Falha ao suspender {pid}: {e}"),
            });
        }
        if let Some(pid) = resume_pid {
            *toast = Some(match native::resume_process(pid) {
                Ok(()) => format!("Processo {pid} retomado com sucesso."),
                Err(e) => format!("Falha ao retomar {pid}: {e}"),
            });
        }
        if let Some((pid, exe)) = dump_proc {
            *toast = Some(match native::create_process_dump(pid, &exe) {
                Ok(p) => format!("Arquivo de despejo criado: {p}"),
                Err(e) => format!("Falha ao criar dump: {e}"),
            });
        }
        if let Some((pid, flag, lbl)) = prio_change {
            *toast = Some(match native::set_priority(pid, flag) {
                Ok(()) => format!("Prioridade do PID {pid} alterada para {lbl}."),
                Err(e) => format!("Falha ao definir prioridade do PID {pid}: {e}"),
            });
        }
        if let Some((pid, val, lbl)) = io_change {
            *toast = Some(match native::set_process_io_priority(pid, val) {
                Ok(()) => format!("Prioridade de E/S do PID {pid} alterada para {lbl}."),
                Err(e) => format!("Falha ao definir prioridade de E/S do PID {pid}: {e}"),
            });
        }
        if let Some((pid, val, lbl)) = mem_change {
            *toast = Some(match native::set_process_memory_priority(pid, val) {
                Ok(()) => format!("Prioridade de Memória do PID {pid} alterada para {lbl}."),
                Err(e) => format!("Falha ao definir prioridade de Memória do PID {pid}: {e}"),
            });
        }
        if let Some((pid, mask, lbl)) = aff_change {
            *toast = Some(match native::set_process_affinity(pid, mask) {
                Ok(()) => format!("Afinidade do PID {pid} definida: {lbl}."),
                Err(e) => format!("Falha ao definir afinidade do PID {pid}: {e}"),
            });
        }
        if let Some(pid) = eco_change {
            *toast = Some(match native::set_efficiency(pid, true) {
                Ok(()) => format!("Modo de eficiência ativado no PID {pid}."),
                Err(e) => format!("Modo de eficiência no PID {pid}: {e}"),
            });
        }
    }
}

// ------------------------------------------------------------- services ----

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum SvcCol {
    Name,
    Pid,
    Display,
    Status,
    Group,
}

pub struct ServicesState {
    pub items: Vec<Svc>,
    pub last: Option<std::time::Instant>,
    pub selected: Option<String>,
    pub sort: SvcCol,
    pub desc: bool,
    pub col_widths: [f32; 5],
    pub jump_to_pid: Option<u32>,
}

impl Default for ServicesState {
    fn default() -> Self {
        Self {
            items: vec![],
            last: None,
            selected: None,
            sort: SvcCol::Name,
            desc: false,
            col_widths: [180.0, 75.0, 360.0, 110.0, 180.0],
            jump_to_pid: None,
        }
    }
}

impl ServicesState {
    pub fn reload(&mut self) {
        self.items = native::list_services();
        self.last = Some(std::time::Instant::now());
        self.resort();
    }

    fn resort(&mut self) {
        let (k, desc) = (self.sort, self.desc);
        self.items.sort_by(|a, b| {
            let o = match k {
                SvcCol::Name => native::cmp_ignore_ascii_case(&a.name, &b.name),
                SvcCol::Pid => {
                    if a.pid == 0 && b.pid > 0 {
                        std::cmp::Ordering::Greater
                    } else if a.pid > 0 && b.pid == 0 {
                        std::cmp::Ordering::Less
                    } else {
                        a.pid.cmp(&b.pid)
                    }
                }
                SvcCol::Display => native::cmp_ignore_ascii_case(&a.display, &b.display),
                SvcCol::Status => a.state.cmp(&b.state),
                SvcCol::Group => native::cmp_ignore_ascii_case(&a.group, &b.group),
            };
            if desc { o.reverse() } else { o }
        });
    }

    pub fn ui(&mut self, ui: &mut egui::Ui, search: &str, toast: &mut Option<String>) {
        if self.last.map(|t| t.elapsed().as_secs() >= 3).unwrap_or(true) {
            self.reload();
        }

        let sel_name = self.selected.clone();
        let sel_svc = sel_name
            .as_ref()
            .and_then(|name| self.items.iter().find(|s| &s.name == name).cloned());
        let has_sel = sel_svc.is_some();
        let is_running = sel_svc.as_ref().map(|s| s.running).unwrap_or(false);

        let mut act: Option<(String, SvcAction)> = None;

        page_header(ui, "Serviços", |ui| {
            ui.horizontal(|ui| {
                if theme::fluent_button(ui, "\u{E713}", "Abrir Serviços", true)
                    .on_hover_text("Abrir o console de Serviços do Windows (services.msc)")
                    .clicked()
                {
                    let _ = native::run_command("services.msc");
                }
                ui.add_space(4.0);
                if theme::fluent_button(ui, "\u{E72C}", "Reiniciar", has_sel && is_running).clicked()
                    && let Some(s) = &sel_svc
                {
                    act = Some((s.name.clone(), SvcAction::Restart));
                }
                if theme::fluent_button_ex(
                    ui,
                    "\u{E71A}",
                    Some(Color32::from_rgb(0xff, 0x7b, 0x82)),
                    "Parar",
                    has_sel && is_running,
                    BtnKind::Danger,
                )
                .clicked()
                    && let Some(s) = &sel_svc
                {
                    act = Some((s.name.clone(), SvcAction::Stop));
                }
                if theme::fluent_button_ex(
                    ui,
                    "\u{E768}",
                    Some(Color32::from_rgb(0x58, 0xd6, 0x8d)),
                    "Iniciar",
                    has_sel && !is_running,
                    BtnKind::Eco,
                )
                .clicked()
                    && let Some(s) = &sel_svc
                {
                    act = Some((s.name.clone(), SvcAction::Start));
                }
            });
        });

        let mut xs = [0.0f32; 6];
        xs[0] = 0.0;
        for i in 0..5 {
            xs[i + 1] = xs[i] + self.col_widths[i];
        }
        let table_w = xs[5].max(ui.available_width());

        // Header container
        let (hrect, _) = ui.allocate_exact_size(egui::vec2(table_w, 36.0), Sense::hover());
        let p_hdr = ui.painter_at(hrect);
        p_hdr.rect_filled(hrect, 0.0, theme::CONTENT_BG);

        let cols = [
            ("Nome", SvcCol::Name),
            ("PID", SvcCol::Pid),
            ("Descrição", SvcCol::Display),
            ("Status", SvcCol::Status),
            ("Grupo", SvcCol::Group),
        ];

        for i in 0..5 {
            let r = Rect::from_min_max(
                Pos2::new(hrect.left() + xs[i], hrect.top()),
                Pos2::new(hrect.left() + xs[i + 1], hrect.bottom()),
            );
            let is_sorted = self.sort == cols[i].1;

            let click_r = Rect::from_min_max(
                Pos2::new(r.left() + (if i > 0 { 4.0 } else { 0.0 }), r.top()),
                Pos2::new(r.right() - 4.0, r.bottom()),
            );

            let resp = ui.interact(click_r, ui.id().with(("svch", i)), Sense::click());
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
            } else if resp.hovered() {
                p_hdr.rect_filled(btn_r, 5.0, theme::NAV_HOVER);
            }

            if resp.clicked() {
                if self.sort == cols[i].1 {
                    self.desc = !self.desc;
                } else {
                    self.sort = cols[i].1;
                    self.desc = false;
                }
                self.resort();
            }

            let arrow = if is_sorted {
                if self.desc { " ▾" } else { " ▴" }
            } else {
                ""
            };
            let title_text = format!("{}{arrow}", cols[i].0);
            let p_cell = p_hdr.with_clip_rect(r);
            p_cell.text(
                Pos2::new(r.left() + 12.0, r.center().y),
                Align2::LEFT_CENTER,
                title_text,
                FontId::proportional(12.0),
                if is_sorted { theme::ACCENT } else { theme::TEXT_DIM },
            );

            p_hdr.line_segment(
                [Pos2::new(r.right(), hrect.top() + 6.0), Pos2::new(r.right(), hrect.bottom() - 6.0)],
                Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 26)),
            );
        }

        p_hdr.line_segment(
            [Pos2::new(hrect.left(), hrect.bottom()), Pos2::new(hrect.left() + table_w, hrect.bottom())],
            Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 28)),
        );

        for i in 0..4 {
            let div_x = hrect.left() + xs[i + 1];
            let handle_rect = Rect::from_min_max(
                Pos2::new(div_x - 4.0, hrect.top()),
                Pos2::new(div_x + 4.0, hrect.bottom()),
            );
            let handle_resp = ui.interact(handle_rect, ui.id().with(("svc_col_resize", i)), Sense::drag());

            if handle_resp.hovered() || handle_resp.dragged() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
                p_hdr.line_segment(
                    [Pos2::new(div_x, hrect.top()), Pos2::new(div_x, hrect.bottom())],
                    Stroke::new(2.0, theme::ACCENT),
                );
            }

            if handle_resp.dragged() {
                let min_w = match i {
                    0 => 80.0,
                    1 => 45.0,
                    2 => 100.0,
                    3 => 70.0,
                    _ => 70.0,
                };
                self.col_widths[i] = (self.col_widths[i] + handle_resp.drag_delta().x).max(min_w);
            }

            if handle_resp.double_clicked() {
                self.col_widths[i] = match i {
                    0 => 180.0,
                    1 => 75.0,
                    2 => 360.0,
                    3 => 110.0,
                    _ => 180.0,
                };
            }
        }

        let q = search.to_lowercase();
        let font_normal = FontId::proportional(12.5);

        let filtered: Vec<usize> = self
            .items
            .iter()
            .enumerate()
            .filter(|(_, s)| {
                q.is_empty()
                    || s.name.to_lowercase().contains(&q)
                    || s.display.to_lowercase().contains(&q)
                    || s.group.to_lowercase().contains(&q)
                    || (s.pid > 0 && s.pid.to_string().contains(&q))
            })
            .map(|(i, _)| i)
            .collect();

        let mut row_act: Option<(String, SvcAction)> = None;
        let mut row_jump: Option<u32> = None;
        let mut row_select: Option<String> = None;

        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show_rows(ui, 34.0, filtered.len(), |ui, range| {
                for idx in range {
                    let s = &self.items[filtered[idx]];
                    let (rect, resp) = ui.allocate_exact_size(egui::vec2(table_w, 34.0), Sense::click());
                    let p = ui.painter_at(rect);
                    let sel = self.selected.as_deref() == Some(&s.name);

                    let row_rect = rect.shrink2(egui::vec2(2.0, 1.0));
                    if sel {
                        p.rect_filled(row_rect, 4.0, theme::NAV_SELECTED);
                        let bar = Rect::from_min_size(
                            row_rect.left_center() - egui::vec2(0.0, 7.0),
                            egui::vec2(3.0, 14.0),
                        );
                        p.rect_filled(bar, 1.5, theme::ACCENT);
                    } else if resp.hovered() {
                        p.rect_filled(row_rect, 4.0, theme::NAV_HOVER);
                    } else if idx % 2 == 1 {
                        p.rect_filled(
                            row_rect,
                            4.0,
                            Color32::from_rgba_unmultiplied(255, 255, 255, 10),
                        );
                    }

                    p.line_segment(
                        [
                            Pos2::new(rect.left(), rect.bottom()),
                            Pos2::new(rect.left() + table_w, rect.bottom()),
                        ],
                        Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 15)),
                    );

                    if resp.clicked() {
                        row_select = Some(s.name.clone());
                    }

                    if resp.double_clicked() {
                        let _ = native::run_command("services.msc");
                    }

                    let s_name = s.name.clone();
                    let s_running = s.running;
                    let s_pid = s.pid;

                    resp.context_menu(|ui| {
                        ui.label(egui::RichText::new(&s_name).strong());
                        ui.separator();
                        if ui.add_enabled(!s_running, egui::Button::new("\u{E768} Iniciar")).clicked() {
                            row_act = Some((s_name.clone(), SvcAction::Start));
                            ui.close();
                        }
                        if ui.add_enabled(s_running, egui::Button::new("\u{E71A} Parar")).clicked() {
                            row_act = Some((s_name.clone(), SvcAction::Stop));
                            ui.close();
                        }
                        if ui.add_enabled(s_running, egui::Button::new("\u{E72C} Reiniciar")).clicked() {
                            row_act = Some((s_name.clone(), SvcAction::Restart));
                            ui.close();
                        }
                        ui.separator();
                        if ui.button("\u{E713} Abrir Serviços").clicked() {
                            let _ = native::run_command("services.msc");
                            ui.close();
                        }
                        if ui.button("\u{E721} Pesquisar online").clicked() {
                            native::search_online(&format!("{} windows service", s_name));
                            ui.close();
                        }
                        if ui.add_enabled(s_pid > 0, egui::Button::new("\u{EA37} Ir para detalhes")).clicked() {
                            row_jump = Some(s_pid);
                            ui.close();
                        }
                    });

                    let pid_str = if s.pid > 0 { s.pid.to_string() } else { String::new() };
                    let (status_str, status_color) = match s.state {
                        SvcState::Running => ("Em execução", Color32::from_rgb(0x58, 0xd6, 0x8d)),
                        SvcState::Paused => ("Pausado", Color32::from_rgb(0xfc, 0xc4, 0x19)),
                        SvcState::Stopped => ("Parado", Color32::from_rgb(0xff, 0x6b, 0x6b)),
                    };

                    let cells: [(&str, Color32); 5] = [
                        (&s.name, theme::TEXT),
                        (&pid_str, theme::TEXT_DIM),
                        (&s.display, theme::TEXT),
                        (status_str, status_color),
                        (&s.group, theme::TEXT_DIM),
                    ];

                    let y = rect.center().y;
                    let x0 = rect.left();

                    for (c, (txt, color)) in cells.iter().enumerate() {
                        let cell_rect = Rect::from_min_max(
                            Pos2::new(x0 + xs[c], rect.top()),
                            Pos2::new(x0 + xs[c + 1], rect.bottom()),
                        );
                        let max_w = (cell_rect.width() - 20.0).max(10.0);
                        let truncated = crate::procs::ellipsize(ui, txt, &font_normal, max_w);
                        let p_cell = ui.painter().with_clip_rect(cell_rect);
                        p_cell.text(
                            Pos2::new(cell_rect.left() + 12.0, y),
                            Align2::LEFT_CENTER,
                            truncated,
                            font_normal.clone(),
                            *color,
                        );

                        p.line_segment(
                            [Pos2::new(cell_rect.right(), rect.top()), Pos2::new(cell_rect.right(), rect.bottom())],
                            Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 20)),
                        );
                    }
                }
            });

        if let Some(name) = row_select {
            self.selected = Some(name);
        }
        if let Some(pid) = row_jump {
            self.jump_to_pid = Some(pid);
        }
        if let Some((name, a)) = act.or(row_act) {
            *toast = Some(format!("Serviço {name}: executando operação..."));
            std::thread::spawn(move || {
                let _ = native::service_control(&name, a);
            });
            self.last = None;
        }
    }
}

// ------------------------------------------------------------- settings ----

pub struct Settings {
    pub interval_ms: u64,
    pub always_on_top: bool,
    pub paused: bool,
    pub taskmgr_replaced: bool,
    pub show_shortcuts_dialog: bool,
    pub lang_pref: crate::i18n::LangPref,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            interval_ms: 1000,
            always_on_top: false,
            paused: false,
            taskmgr_replaced: native::is_taskmgr_replaced(),
            show_shortcuts_dialog: false,
            lang_pref: crate::i18n::load_lang_pref(),
        }
    }
}

pub fn settings_ui(
    ui: &mut egui::Ui,
    s: &mut Settings,
    updater: &mut Updater,
    vt: &mut crate::virustotal::VtScanner,
    probalance: &mut crate::lasso::ProBalanceEngine,
    rules_engine: &mut crate::lasso::ProcessRulesEngine,
) {
    use crate::i18n::{self, LangPref, t};
    page_header(ui, "Configurações", |_| {});
    egui::ScrollArea::vertical().show(ui, |ui| {
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.add_space(16.0);
            ui.vertical(|ui| {
                let card_w = (ui.available_width() - 32.0).min(720.0);

                // Card 0: Idioma e Região (i18n / l10n)
                egui::Frame::new()
                    .fill(theme::PANEL_BG)
                    .corner_radius(8.0)
                    .stroke(Stroke::new(1.0, theme::GRID_LINE))
                    .inner_margin(egui::Margin::symmetric(16, 14))
                    .show(ui, |ui| {
                        ui.set_min_width(card_w);
                        ui.label(egui::RichText::new(t("Idioma e Região (i18n / l10n)")).size(14.5).strong());
                        ui.label(
                            egui::RichText::new(t(
                                "Escolha o idioma da interface ou use a detecção automática baseada na localização do Windows.",
                            ))
                            .size(12.0)
                            .color(theme::TEXT_DIM),
                        );
                        ui.add_space(8.0);
                        let prev_pref = s.lang_pref;
                        ui.horizontal_wrapped(|ui| {
                            ui.selectable_value(&mut s.lang_pref, LangPref::Auto, t("Automático (Localização do PC)"));
                            ui.selectable_value(&mut s.lang_pref, LangPref::PtBr, "Português (Brasil)");
                            ui.selectable_value(&mut s.lang_pref, LangPref::EnUs, "English (US)");
                            ui.selectable_value(&mut s.lang_pref, LangPref::EsEs, "Español");
                        });
                        if s.lang_pref != prev_pref {
                            i18n::apply_pref(s.lang_pref, true);
                        }
                        ui.add_space(6.0);
                        let country = i18n::detected_country_code().unwrap_or("--");
                        let locale = i18n::detected_locale_name().unwrap_or("--");
                        let active_lang = i18n::current_lang();
                        let active_name = active_lang.native_name();
                        let active_code = active_lang.code();
                        let detected_name = i18n::detected_system_lang().native_name();
                        let region_info = match active_lang {
                            i18n::Lang::PtBr => format!(
                                "Localização detectada: {country} ({locale}) → {detected_name} | Idioma ativo: {active_name} [{active_code}]"
                            ),
                            i18n::Lang::EnUs => format!(
                                "Detected location: {country} ({locale}) → {detected_name} | Active language: {active_name} [{active_code}]"
                            ),
                            i18n::Lang::EsEs => format!(
                                "Ubicación detectada: {country} ({locale}) → {detected_name} | Idioma activo: {active_name} [{active_code}]"
                            ),
                        };
                        ui.label(egui::RichText::new(region_info).size(11.5).color(theme::ACCENT));
                    });

                ui.add_space(12.0);

                // Card 1: Velocidade de atualização
                egui::Frame::new()
                    .fill(theme::PANEL_BG)
                    .corner_radius(8.0)
                    .stroke(Stroke::new(1.0, theme::GRID_LINE))
                    .inner_margin(egui::Margin::symmetric(16, 14))
                    .show(ui, |ui| {
                        ui.set_min_width(card_w);
                        ui.label(egui::RichText::new(t("Velocidade de atualização em tempo real")).size(14.5).strong());
                        ui.label(
                            egui::RichText::new(t("Escolha a frequência de atualização dos contadores do sistema"))
                                .size(12.0)
                                .color(theme::TEXT_DIM),
                        );
                        ui.add_space(8.0);
                        ui.horizontal(|ui| {
                            ui.selectable_value(&mut s.interval_ms, 500, t("Alta (0,5s)"));
                            ui.selectable_value(&mut s.interval_ms, 1000, t("Normal (1,0s)"));
                            ui.selectable_value(&mut s.interval_ms, 4000, t("Baixa (4,0s)"));
                            ui.add_space(12.0);
                            ui.checkbox(&mut s.paused, t("Pausar atualizações"));
                        });
                    });

                ui.add_space(12.0);

                // Card 2: Gerenciamento de janelas e Sistema
                egui::Frame::new()
                    .fill(theme::PANEL_BG)
                    .corner_radius(8.0)
                    .stroke(Stroke::new(1.0, theme::GRID_LINE))
                    .inner_margin(egui::Margin::symmetric(16, 14))
                    .show(ui, |ui| {
                        ui.set_min_width(card_w);
                        ui.label(egui::RichText::new(t("Gerenciamento de janelas e Sistema")).size(14.5).strong());
                        ui.add_space(6.0);
                        ui.checkbox(&mut s.always_on_top, t("Sempre visível (Manter sobre outras janelas)"));
                        ui.add_space(8.0);

                        let mut replaced = s.taskmgr_replaced;
                        if ui.checkbox(&mut replaced, t("Substituir o Gerenciador de Tarefas padrão do Windows (Ctrl + Shift + Esc)")).changed() {
                            match native::set_taskmgr_replaced(replaced) {
                                Ok(()) => {
                                    s.taskmgr_replaced = replaced;
                                }
                                Err(e) => {
                                    s.taskmgr_replaced = native::is_taskmgr_replaced();
                                    eprintln!("Erro ao alterar IFEO: {e}");
                                }
                            }
                        }
                        if s.taskmgr_replaced {
                            ui.label(
                                egui::RichText::new(t("✓ TaskMgr Rs está configurado como o Gerenciador de Tarefas padrão."))
                                    .size(11.5)
                                    .color(Color32::from_rgb(0x58, 0xd6, 0x8d)),
                            );
                        }
                    });

                ui.add_space(12.0);

                // Card 3: Otimizações de Desempenho e ProBalance (Process Lasso)
                egui::Frame::new()
                    .fill(theme::PANEL_BG)
                    .corner_radius(8.0)
                    .stroke(Stroke::new(1.0, theme::GRID_LINE))
                    .inner_margin(egui::Margin::symmetric(16, 14))
                    .show(ui, |ui| {
                        ui.set_min_width(card_w);
                        ui.label(
                            egui::RichText::new(t("Otimizações de Desempenho & ProBalance (Process Lasso)"))
                                .size(14.5)
                                .strong(),
                        );
                        ui.label(
                            egui::RichText::new(t(
                                "Evita congelamentos e travamentos atenuando automaticamente o uso de CPU de processos em segundo plano quando a máquina estiver sob carga pesada.",
                            ))
                            .size(12.0)
                            .color(theme::TEXT_DIM),
                        );
                        ui.add_space(8.0);
                        ui.checkbox(
                            &mut probalance.enabled,
                            t("Habilitar ProBalance (Atenuação dinâmica de processos invasores)"),
                        );
                        ui.add_space(6.0);
                        ui.horizontal(|ui| {
                            ui.label(t("Limite de ativação de CPU:"));
                            ui.add(egui::Slider::new(&mut probalance.cpu_threshold, 20.0..=95.0).suffix("%"));
                        });
                        ui.add_space(8.0);
                        let pb_stats = match i18n::current_lang() {
                            i18n::Lang::PtBr => format!(
                                "Atenuações ativas no momento: {} processo(s) | Regras persistentes salvas: {} processo(s)",
                                probalance.active_throttles.len(),
                                rules_engine.rules.len(),
                            ),
                            i18n::Lang::EnUs => format!(
                                "Active throttles: {} process(es) | Saved persistent rules: {} process(es)",
                                probalance.active_throttles.len(),
                                rules_engine.rules.len(),
                            ),
                            i18n::Lang::EsEs => format!(
                                "Limitaciones activas: {} proceso(s) | Reglas persistentes guardadas: {} proceso(s)",
                                probalance.active_throttles.len(),
                                rules_engine.rules.len(),
                            ),
                        };
                        ui.label(
                            egui::RichText::new(pb_stats)
                                .size(11.5)
                                .color(theme::ACCENT),
                        );
                        if !rules_engine.rules.is_empty() {
                            ui.add_space(6.0);
                            if theme::fluent_button(ui, "\u{E74D}", "Limpar Regras Salvas", true).clicked() {
                                rules_engine.rules.clear();
                                rules_engine.save();
                            }
                        }
                        ui.add_space(8.0);
                        ui.separator();
                        ui.add_space(6.0);
                        ui.label(
                            egui::RichText::new(t("SmartTrim — Otimização de Memória RAM"))
                                .size(13.0)
                                .strong(),
                        );
                        ui.label(
                            egui::RichText::new(t(
                                "Esvazia os conjuntos de trabalho (Working Sets) de processos em segundo plano liberando memória física imediatamente sem fechá-los.",
                            ))
                            .size(12.0)
                            .color(theme::TEXT_DIM),
                        );
                        ui.add_space(6.0);
                        if theme::fluent_button(ui, "\u{E74D}", "Executar Limpeza de RAM Agora", true).clicked() {
                            let (trimmed, _) = native::flush_system_working_sets();
                            probalance.add_log(format!("SmartTrim: {trimmed} processos/processes."));
                        }
                    });

                ui.add_space(12.0);

                // Card 4: Scanner VirusTotal
                egui::Frame::new()
                    .fill(theme::PANEL_BG)
                    .corner_radius(8.0)
                    .stroke(Stroke::new(1.0, theme::GRID_LINE))
                    .inner_margin(egui::Margin::symmetric(16, 14))
                    .show(ui, |ui| {
                        ui.set_min_width(card_w);
                        ui.label(
                            egui::RichText::new(t("Scanner VirusTotal (Reputação de Processos)"))
                                .size(14.5)
                                .strong(),
                        );
                        ui.label(
                            egui::RichText::new(t(
                                "Calcula o hash SHA-256 dos executáveis em segundo plano e consulta sua reputação na API v3 do VirusTotal sem enviar o arquivo binário.",
                            ))
                            .size(12.0)
                            .color(theme::TEXT_DIM),
                        );
                        ui.add_space(8.0);
                        let mut enabled = vt.enabled;
                        if ui
                            .checkbox(
                                &mut enabled,
                                t("Habilitar verificação com VirusTotal (Processos, Logon e Tarefas Agendadas)"),
                            )
                            .changed()
                        {
                            vt.set_enabled(enabled);
                        }
                        ui.add_space(6.0);
                        ui.horizontal(|ui| {
                            ui.label(t("Chave de API (VirusTotal API Key):"));
                            let mut key = vt.api_key.clone();
                            let resp = ui.add(
                                egui::TextEdit::singleline(&mut key)
                                    .password(true)
                                    .hint_text(t("Insira sua chave VirusTotal API v3..."))
                                    .desired_width(260.0),
                            );
                            if resp.changed() {
                                vt.set_api_key(key);
                            }
                            if theme::fluent_button(
                                ui,
                                "\u{E8FB}",
                                "Validar Chave",
                                !vt.api_key.trim().is_empty(),
                            )
                            .clicked()
                            {
                                vt.set_enabled(true);
                                vt.validate_api_key();
                            }
                        });
                        match vt.current_key_status() {
                            crate::virustotal::VtKeyStatus::Untested => {
                                ui.label(
                                    egui::RichText::new(t("Chave não validada."))
                                        .size(11.5)
                                        .color(theme::TEXT_DIM),
                                );
                            }
                            crate::virustotal::VtKeyStatus::Validating => {
                                ui.label(
                                    egui::RichText::new(t("⏳ Validando chave junto ao VirusTotal..."))
                                        .size(11.5)
                                        .color(theme::ACCENT),
                                );
                            }
                            crate::virustotal::VtKeyStatus::Valid => {
                                ui.label(
                                    egui::RichText::new(t("✓ Chave de API válida e ativa!"))
                                        .size(11.5)
                                        .color(Color32::from_rgb(0x58, 0xd6, 0x8d)),
                                );
                            }
                            crate::virustotal::VtKeyStatus::Invalid(err) => {
                                ui.label(
                                    egui::RichText::new(format!("✗ {err}"))
                                        .size(11.5)
                                        .color(Color32::from_rgb(0xff, 0x6b, 0x6b)),
                                );
                            }
                        }
                    });

                ui.add_space(12.0);

                // Card 5: Atualizador Automático & Sobre
                egui::Frame::new()
                    .fill(theme::PANEL_BG)
                    .corner_radius(8.0)
                    .stroke(Stroke::new(1.0, theme::GRID_LINE))
                    .inner_margin(egui::Margin::symmetric(16, 14))
                    .show(ui, |ui| {
                        ui.set_min_width(card_w);
                        ui.horizontal(|ui| {
                            ui.label(
                                egui::RichText::new(format!("{} — v{}", t("Gerenciador de Tarefas (Rust)"), APP_VERSION))
                                    .size(15.0)
                                    .strong()
                                    .color(theme::ACCENT),
                            );
                        });
                        ui.add_space(4.0);
                        ui.label(
                            egui::RichText::new(format!(
                                "{}: https://github.com/{}",
                                i18n::tr3("Repositório de atualização automática", "Auto-update repository", "Repositorio de actualización automática"),
                                GITHUB_REPO
                            ))
                            .size(12.0)
                            .color(theme::TEXT_DIM),
                        );
                        ui.add_space(8.0);
                        ui.checkbox(
                            &mut updater.auto_download,
                            t("Baixar e aplicar automaticamente novas versões compiladas do GitHub"),
                        );
                        ui.add_space(8.0);

                        let st = updater.current_status();
                        ui.horizontal(|ui| {
                            if theme::fluent_button_ex(
                                ui,
                                "\u{E72C}",
                                Some(theme::ACCENT),
                                "Verificar atualizações agora",
                                !matches!(st, UpdateStatus::Checking | UpdateStatus::Downloading { .. }),
                                BtnKind::Primary,
                            )
                            .clicked()
                            {
                                updater.check_for_updates(updater.auto_download);
                            }

                            if theme::fluent_button(ui, "\u{E774}", "Abrir GitHub", true).clicked() {
                                let _ = native::run_command(&format!("https://github.com/{}", GITHUB_REPO));
                            }
                        });

                        ui.add_space(8.0);
                        match st {
                            UpdateStatus::Idle => {}
                            UpdateStatus::Checking => {
                                ui.label(
                                    egui::RichText::new(t("Consultando última versão no GitHub Releases..."))
                                        .color(theme::ACCENT),
                                );
                            }
                            UpdateStatus::UpToDate => {
                                let msg = match i18n::current_lang() {
                                    i18n::Lang::PtBr => format!("✓ Você já está executando a versão mais recente (v{APP_VERSION})."),
                                    i18n::Lang::EnUs => format!("✓ You are already running the latest version (v{APP_VERSION})."),
                                    i18n::Lang::EsEs => format!("✓ Ya estás ejecutando la última versión (v{APP_VERSION})."),
                                };
                                ui.label(
                                    egui::RichText::new(msg)
                                        .color(Color32::from_rgb(0x58, 0xd6, 0x8d)),
                                );
                            }
                            UpdateStatus::UpdateAvailable {
                                version,
                                download_url,
                            } => {
                                ui.horizontal(|ui| {
                                    ui.label(
                                        egui::RichText::new(format!(
                                            "{}: v{version}",
                                            i18n::tr3("Nova versão disponível", "New version available", "Nueva versión disponible")
                                        ))
                                        .strong()
                                        .color(theme::ACCENT),
                                    );
                                    if !download_url.is_empty()
                                        && theme::fluent_button_ex(
                                            ui,
                                            "\u{E896}",
                                            None,
                                            "Baixar e instalar",
                                            true,
                                            BtnKind::Eco,
                                        )
                                        .clicked()
                                    {
                                        updater.trigger_download(version, download_url);
                                    }
                                });
                            }
                            UpdateStatus::Downloading { version } => {
                                ui.label(
                                    egui::RichText::new(format!(
                                        "⬇ {} v{version}...",
                                        i18n::tr3("Baixando versão", "Downloading version", "Descargando versión")
                                    ))
                                    .color(theme::ACCENT),
                                );
                            }
                            UpdateStatus::ReadyToRestart { version } => {
                                ui.horizontal(|ui| {
                                    ui.label(
                                        egui::RichText::new(format!(
                                            "✓ v{version} {}",
                                            i18n::tr3("instalada com sucesso!", "installed successfully!", "¡instalada correctamente!")
                                        ))
                                        .strong()
                                        .color(Color32::from_rgb(0x58, 0xd6, 0x8d)),
                                    );
                                    if theme::fluent_button_ex(
                                        ui,
                                        "\u{E72C}",
                                        None,
                                        "Reiniciar agora",
                                        true,
                                        BtnKind::Eco,
                                    )
                                    .clicked()
                                    {
                                        Updater::restart_into_new_version();
                                    }
                                });
                            }
                            UpdateStatus::Error(e) => {
                                ui.label(egui::RichText::new(e).color(theme::TEXT_DIM));
                            }
                        }
                    });

                ui.add_space(12.0);

                // Card: Atalhos de Teclado
                egui::Frame::new()
                    .fill(theme::PANEL_BG)
                    .corner_radius(8.0)
                    .stroke(Stroke::new(1.0, theme::GRID_LINE))
                    .inner_margin(egui::Margin::symmetric(16, 14))
                    .show(ui, |ui| {
                        ui.set_min_width(card_w);
                        ui.label(
                            egui::RichText::new(t("Atalhos de Teclado Rápidos"))
                                .size(14.5)
                                .strong(),
                        );
                        ui.label(
                            egui::RichText::new(t(
                                "Visualize todos os atalhos de teclado disponíveis no TaskMgr Rs para navegar entre abas e gerenciar processos com velocidade máxima.",
                            ))
                            .size(12.0)
                            .color(theme::TEXT_DIM),
                        );
                        ui.add_space(8.0);
                        if theme::fluent_button_ex(
                            ui,
                            "\u{E765}",
                            Some(theme::ACCENT),
                            "Ver Atalhos de Teclado",
                            true,
                            BtnKind::Primary,
                        )
                        .clicked()
                        {
                            s.show_shortcuts_dialog = true;
                        }
                    });

                ui.add_space(12.0);

                // Card: Compatibilidade com Hardware Antigo (Mesa3D)
                egui::Frame::new()
                    .fill(theme::PANEL_BG)
                    .corner_radius(8.0)
                    .stroke(Stroke::new(1.0, theme::GRID_LINE))
                    .inner_margin(egui::Margin::symmetric(16, 14))
                    .show(ui, |ui| {
                        ui.set_min_width(card_w);
                        ui.label(
                            egui::RichText::new(t("Compatibilidade com Hardware Antigo (Mesa3D Software Rendering)"))
                                .size(14.5)
                                .strong(),
                        );
                        ui.label(
                            egui::RichText::new(t(
                                "Permite executar o TaskMgr Rs em computadores com placas de vídeo antigas ou máquinas virtuais sem suporte a OpenGL 3.3/DirectX 12, renderizando a interface via CPU.",
                            ))
                            .size(12.0)
                            .color(theme::TEXT_DIM),
                        );
                        ui.add_space(8.0);
                        let installed = crate::mesa::is_mesa_installed();
                        let dir = crate::mesa::get_mesa_dir();
                        if installed {
                            ui.label(
                                egui::RichText::new(format!(
                                    "✓ Mesa3D: {}",
                                    dir.display()
                                ))
                                .size(12.0)
                                .color(Color32::from_rgb(0x58, 0xd6, 0x8d)),
                            );
                            ui.add_space(6.0);
                            if theme::fluent_button(ui, "\u{E74D}", "Remover Bibliotecas Mesa3D", true).clicked() {
                                let _ = std::fs::remove_file(dir.join("opengl32.dll"));
                                let _ = std::fs::remove_file(dir.join("libgallium_wgl.dll"));
                                let _ = std::fs::remove_file(dir.join("dxil.dll"));
                            }
                        } else {
                            ui.label(
                                egui::RichText::new(t(
                                    "Aceleração nativa por GPU ativa. Bibliotecas de compatibilidade Mesa3D não estão instaladas.",
                                ))
                                .size(12.0)
                                .color(theme::TEXT_DIM),
                            );
                            ui.add_space(6.0);
                            let downloading = crate::mesa::is_downloading();
                            let btn_label = if downloading {
                                "Baixando Mesa3D..."
                            } else {
                                "Baixar e Configurar Mesa3D (~65 MB)"
                            };
                            if theme::fluent_button_ex(
                                ui,
                                "\u{E896}",
                                Some(theme::ACCENT),
                                btn_label,
                                !downloading,
                                BtnKind::Primary,
                            )
                            .clicked()
                            {
                                let _ = crate::mesa::start_background_download();
                            }
                        }
                    });
            });
        });
    });

    if s.show_shortcuts_dialog {
        shortcuts_modal_dialog(ui.ctx(), &mut s.show_shortcuts_dialog);
    }
}

pub fn shortcuts_modal_dialog(ctx: &egui::Context, open: &mut bool) {
    use crate::i18n::t;
    let mut is_open = *open;
    egui::Window::new(t("Atalhos de Teclado — Gerenciador de Tarefas"))
        .open(&mut is_open)
        .default_size([680.0, 520.0])
        .resizable(true)
        .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
        .show(ctx, |ui| {
            ui.add_space(4.0);
            ui.label(
                egui::RichText::new(t("Atalhos rápidos para produtividade e inspeção de sistema:"))
                    .size(13.0)
                    .color(theme::TEXT_DIM),
            );
            ui.add_space(6.0);

            egui::ScrollArea::vertical().show(ui, |ui| {
                let sections: [(&str, &[(&str, &str)]); 5] = [
                    (
                        "Navegação Rápida entre Abas",
                        &[
                            ("Ctrl + 1", "Aba Processos"),
                            ("Ctrl + 2", "Aba Desempenho"),
                            ("Ctrl + 3", "Aba Memória (ResMon)"),
                            ("Ctrl + 4", "Aba Disco (ResMon)"),
                            ("Ctrl + 5", "Aba Rede (ResMon)"),
                            ("Ctrl + 6", "Aba Histórico de Aplicativos"),
                            ("Ctrl + 7", "Aba Aplicativos de Inicialização"),
                            ("Ctrl + 8", "Aba Usuários"),
                            ("Ctrl + 9", "Aba Detalhes"),
                            ("Ctrl + 0 / Ctrl + ,", "Aba Configurações"),
                        ],
                    ),
                    (
                        "Processos e Diagnóstico",
                        &[
                            ("Ctrl + D", "Alternar painel inferior de Módulos (DLLs carregadas)"),
                            ("Ctrl + H", "Alternar painel inferior de Handles Abertos"),
                            ("Ctrl + F", "Localizar Handle, Arquivo Bloqueado (Lock) ou DLL"),
                            ("Delete", "Finalizar o processo ou tarefa atualmente selecionada"),
                            ("Ctrl + N", "Criar nova tarefa (Executar...)"),
                        ],
                    ),
                    (
                        "Aba Desempenho",
                        &[
                            ("Ctrl + L", "Alternar entre Gráfico Geral e Visão por Processadores Lógicos"),
                        ],
                    ),
                    (
                        "Inicialização e Tarefas Agendadas",
                        &[
                            ("Ctrl + Shift + M", "Alternar filtro 'Ocultar Microsoft' em Logon / Tarefas Agendadas"),
                            ("Delete / Ctrl + D", "Excluir tarefa agendada ou aplicativo de inicialização selecionado"),
                        ],
                    ),
                    (
                        "Geral, Widget e Sistema",
                        &[
                            ("Ctrl + M", "Alternar Modo Mini-Monitor Flutuante (Always-on-Top Widget)"),
                            ("F5", "Atualizar todos os contadores e dados do sistema"),
                            ("F1", "Abrir esta tela de Atalhos de Teclado"),
                            ("Ctrl + Shift + Esc", "Abrir o Gerenciador de Tarefas"),
                        ],
                    ),
                ];

                for (sec_title, rows) in sections {
                    ui.add_space(8.0);
                    ui.label(
                        egui::RichText::new(t(sec_title))
                            .size(13.5)
                            .strong()
                            .color(theme::ACCENT),
                    );
                    ui.separator();
                    egui::Grid::new(sec_title)
                        .striped(true)
                        .min_col_width(180.0)
                        .show(ui, |ui| {
                            for &(keys, desc) in rows {
                                ui.horizontal(|ui| {
                                    let parts: Vec<&str> = keys.split(" / ").collect();
                                    for (p_idx, &p) in parts.iter().enumerate() {
                                        if p_idx > 0 {
                                            ui.label(egui::RichText::new(t("ou")).size(11.0).color(theme::TEXT_DIM));
                                        }
                                        let subparts: Vec<&str> = p.split(" + ").collect();
                                        for &sub in &subparts {
                                            let (badge_rect, _) = ui.allocate_exact_size(
                                                egui::vec2((sub.len() as f32 * 7.5 + 14.0).max(28.0), 20.0),
                                                Sense::hover(),
                                            );
                                            ui.painter().rect_filled(
                                                badge_rect,
                                                4.0,
                                                Color32::from_rgba_unmultiplied(255, 255, 255, 18),
                                            );
                                            ui.painter().rect_stroke(
                                                badge_rect,
                                                4.0,
                                                Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 40)),
                                                egui::StrokeKind::Inside,
                                            );
                                            ui.painter().text(
                                                badge_rect.center(),
                                                Align2::CENTER_CENTER,
                                                sub,
                                                FontId::monospace(11.0),
                                                theme::TEXT,
                                            );
                                        }
                                    }
                                });
                                ui.label(egui::RichText::new(t(desc)).size(12.5));
                                ui.end_row();
                            }
                        });
                }
                ui.add_space(16.0);
            });
        });
    *open = is_open;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_extract_exe_path() {
        assert_eq!(
            extract_exe_path(r#""C:\Program Files\My App\app.exe" --minimized"#),
            r"C:\Program Files\My App\app.exe"
        );
        assert_eq!(
            extract_exe_path(r"C:\Tools\helper.exe /silent"),
            r"C:\Tools\helper.exe"
        );
        assert_eq!(
            extract_exe_path(r"C:\Scripts\run.bat arg1"),
            r"C:\Scripts\run.bat"
        );
    }

    #[test]
    fn test_friendly_uwp_name() {
        assert_eq!(
            friendly_uwp_name("5319275A.WhatsAppDesktop_cv1g1gvanyjgm", "App"),
            "WhatsApp"
        );
        assert_eq!(
            friendly_uwp_name("Microsoft.WindowsTerminal_8wekyb3d8bbwe", "wt"),
            "Terminal do Windows"
        );
        assert_eq!(
            friendly_uwp_name("Contoso.CustomTool_12345", "Fallback"),
            "CustomTool"
        );
    }
}
