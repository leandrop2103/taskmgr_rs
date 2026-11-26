//! Sysinternals Autoruns clone tabs for Windows Task Manager:
//! 1. Logon Tab (`Tab::Logon`):
//!    Inspects all major logon autostart entry points:
//!    - HKCU\SOFTWARE\Microsoft\Windows\CurrentVersion\Run
//!    - HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\Run
//!    - HKCU\SOFTWARE\Microsoft\Windows\CurrentVersion\RunOnce
//!    - HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\RunOnce
//!    - HKLM\SOFTWARE\Wow6432Node\Microsoft\Windows\CurrentVersion\Run
//!    - HKLM\SOFTWARE\Wow6432Node\Microsoft\Windows\CurrentVersion\RunOnce
//!    - HKLM\SOFTWARE\Microsoft\Active Setup\Installed Components
//!    - HKLM\SOFTWARE\Wow6432Node\Microsoft\Active Setup\Installed Components
//!    - HKLM\SYSTEM\CurrentControlSet\Control\SafeBoot\AlternateShell
//!    - HKLM\SOFTWARE\Microsoft\Windows NT\CurrentVersion\Winlogon
//!    - HKCU\SOFTWARE\Microsoft\Windows NT\CurrentVersion\Winlogon
//!    - User & Common Startup Folders
//!
//! 2. Scheduled Tasks Tab (`Tab::ScheduledTasks`):
//!    Inspects and manages all Windows Scheduled Tasks from `C:\Windows\System32\Tasks`.
//!
//! Replicates Sysinternals Autoruns UI, highlighting missing files in yellow and unsigned
//! binaries in dark crimson/red, with checkboxes to enable/disable items and bottom detail panel.

use crate::native;
use crate::procexp_props::query_pe_version_info;
use crate::tabs::extract_exe_path;
use crate::theme;
use crate::virustotal::VtScanner;
use eframe::egui::{self, Color32, FontId, Pos2, Rect, Sense, Stroke};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use windows::Win32::Foundation::{FILETIME, SYSTEMTIME};
use winreg::enums::*;
use winreg::{HKEY, RegKey};

unsafe extern "system" {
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

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum EntryLocationType {
    RegistryHkcu,
    RegistryHklm,
    StartupFolder,
    ScheduledTask,
}

#[derive(Clone, Debug)]
pub struct AutorunItem {
    pub id: String,
    pub entry_name: String,
    pub description: String,
    pub publisher: String,
    pub is_verified: bool,
    pub image_path: String,
    pub raw_command: String,
    pub file_missing: bool,
    pub file_size_str: String,
    pub file_version: String,
    pub timestamp_str: String,
    pub enabled: bool,
    pub location_type: EntryLocationType,
    pub location_path: String,
    pub registry_value_name: String,
}

#[derive(Clone, Debug)]
pub struct AutorunGroup {
    pub location: String,
    pub items: Vec<AutorunItem>,
}

fn format_system_time(st: std::time::SystemTime) -> String {
    let Ok(dur) = st.duration_since(std::time::UNIX_EPOCH) else {
        return "n/a".to_string();
    };
    let secs = dur.as_secs();
    let ft_val = (secs + 11644473600) * 10_000_000;
    let ft = FILETIME {
        dwLowDateTime: (ft_val & 0xFFFFFFFF) as u32,
        dwHighDateTime: (ft_val >> 32) as u32,
    };
    unsafe {
        let mut utc_st = SYSTEMTIME::default();
        let mut loc_st = SYSTEMTIME::default();
        if FileTimeToSystemTime(&ft, &mut utc_st) != 0
            && SystemTimeToTzSpecificLocalTime(std::ptr::null(), &utc_st, &mut loc_st) != 0
        {
            return format!(
                "{} {} {:02} {:02}:{:02}:{:02} {}",
                crate::i18n::day_short(loc_st.wDayOfWeek),
                crate::i18n::month_short(loc_st.wMonth),
                loc_st.wDay,
                loc_st.wHour,
                loc_st.wMinute,
                loc_st.wSecond,
                loc_st.wYear
            );
        }
    }
    "n/a".to_string()
}

fn format_file_size(bytes: u64) -> String {
    if bytes < 1024 {
        format!("{bytes} B")
    } else if bytes < 1_048_576 {
        format!("{:.3} K", bytes as f64 / 1024.0)
    } else {
        format!("{:.2} MB", bytes as f64 / 1_048_576.0)
    }
}

fn inspect_file(
    raw_cmd: &str,
    fallback_name: &str,
) -> (
    String, // clean image path
    String, // description
    String, // publisher (formatted)
    bool,   // is_verified
    bool,   // file_missing
    String, // file_size_str
    String, // file_version
    String, // timestamp_str
) {
    let image_path = extract_exe_path(raw_cmd);
    if image_path.is_empty() {
        return (
            String::new(),
            String::new(),
            "(Não verificado)".to_string(),
            false,
            false,
            "-".to_string(),
            "n/a".to_string(),
            "-".to_string(),
        );
    }

    let mut resolved_path = image_path.clone();
    let mut p = PathBuf::from(&resolved_path);
    if !p.exists()
        && let Ok(sysroot) = std::env::var("SystemRoot")
    {
        let s1 = Path::new(&sysroot).join("System32").join(&image_path);
        if s1.exists() {
            resolved_path = s1.to_string_lossy().to_string();
            p = s1;
        } else {
            let s2 = Path::new(&sysroot).join(&image_path);
            if s2.exists() {
                resolved_path = s2.to_string_lossy().to_string();
                p = s2;
            }
        }
    }

    if !p.exists() {
        return (
            resolved_path,
            String::new(),
            "(Não verificado)".to_string(),
            false,
            true, // missing
            "-".to_string(),
            "n/a".to_string(),
            "-".to_string(),
        );
    }

    let (desc, company, ver) = query_pe_version_info(&resolved_path, fallback_name);
    let is_verified = native::verify_file_signature(&resolved_path);

    let pub_str = if is_verified {
        if company.trim().is_empty() {
            "(Verificado)".to_string()
        } else {
            format!("(Verificado) {}", company.trim())
        }
    } else if company.trim().is_empty() {
        "(Não verificado)".to_string()
    } else {
        format!("(Não verificado) {}", company.trim())
    };

    let meta = std::fs::metadata(&resolved_path).ok();
    let size_str = meta
        .as_ref()
        .map(|m| format_file_size(m.len()))
        .unwrap_or_else(|| "-".to_string());
    let time_str = meta
        .and_then(|m| m.modified().ok())
        .map(format_system_time)
        .unwrap_or_else(|| "-".to_string());

    (
        resolved_path,
        desc,
        pub_str,
        is_verified,
        false,
        size_str,
        ver,
        time_str,
    )
}

fn open_regedit_at_key(key_path: &str) {
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    if let Ok(regedit_key) =
        hkcu.open_subkey_with_flags(r"Software\Microsoft\Windows\CurrentVersion\Applets\Regedit", KEY_WRITE)
    {
        let full_nav = format!("Computer\\{key_path}");
        let _ = regedit_key.set_value("LastKey", &full_nav);
    }
    let _ = std::process::Command::new("regedit.exe").spawn();
}

// ============================================================================
// 1. LOGON TAB
// ============================================================================

pub fn is_microsoft_entry(publisher: &str, image_path: &str) -> bool {
    let pub_lower = publisher.to_lowercase();
    let img_lower = image_path.to_lowercase();
    pub_lower.contains("microsoft")
        || pub_lower.contains("windows")
        || img_lower.contains(r"\windows\system32")
        || img_lower.contains(r"\windows\syswow64")
        || img_lower.contains(r"\microsoft shared")
        || img_lower.contains(r"\windows defender")
}

pub struct LogonState {
    pub groups: Vec<AutorunGroup>,
    pub filter: String,
    pub selected_id: Option<String>,
    pub icon_cache: HashMap<String, Option<egui::TextureHandle>>,
    pub col_widths: [f32; 6],
    pub loaded: bool,
    pub is_loading: Arc<AtomicBool>,
    pub pending_groups: Arc<Mutex<Option<Vec<AutorunGroup>>>>,
    pub last_reload: Option<std::time::Instant>,
    pub hide_microsoft: bool,
}

impl Default for LogonState {
    fn default() -> Self {
        Self {
            groups: Vec::new(),
            filter: String::new(),
            selected_id: None,
            icon_cache: HashMap::new(),
            col_widths: [340.0, 260.0, 200.0, 360.0, 170.0, 110.0],
            loaded: false,
            is_loading: Arc::new(AtomicBool::new(false)),
            pending_groups: Arc::new(Mutex::new(None)),
            last_reload: None,
            hide_microsoft: false,
        }
    }
}

impl LogonState {
    pub fn reload(&mut self) {
        if self.is_loading.load(Ordering::SeqCst) {
            return;
        }
        self.is_loading.store(true, Ordering::SeqCst);
        let is_loading = Arc::clone(&self.is_loading);
        let pending = Arc::clone(&self.pending_groups);
        std::thread::spawn(move || {
            let groups = load_logon_groups();
            if let Ok(mut lock) = pending.lock() {
                *lock = Some(groups);
            }
            is_loading.store(false, Ordering::SeqCst);
        });
    }

    pub fn toggle_item_enabled(&mut self, item_id: &str) -> Result<(), String> {
        for group in &mut self.groups {
            for item in &mut group.items {
                if item.id == item_id {
                    let target_enabled = !item.enabled;
                    match item.location_type {
                        EntryLocationType::RegistryHkcu | EntryLocationType::RegistryHklm => {
                            let root = if item.location_type == EntryLocationType::RegistryHkcu {
                                HKEY_CURRENT_USER
                            } else {
                                HKEY_LOCAL_MACHINE
                            };
                            let base_hive = RegKey::predef(root);
                            let sub_rel = item
                                .location_path
                                .strip_prefix("HKCU\\")
                                .or_else(|| item.location_path.strip_prefix("HKLM\\"))
                                .unwrap_or(&item.location_path);

                            let base_key = base_hive
                                .open_subkey_with_flags(sub_rel, KEY_ALL_ACCESS)
                                .map_err(|e| format!("Falha ao acessar chave do Registro: {e}"))?;

                            let disabled_sub = format!("{sub_rel}\\AutorunsDisabled");

                            if target_enabled {
                                // Move from AutorunsDisabled back to base_key
                                let dis_key = base_hive
                                    .open_subkey_with_flags(&disabled_sub, KEY_ALL_ACCESS)
                                    .map_err(|e| format!("Falha ao acessar AutorunsDisabled: {e}"))?;
                                let val: String = dis_key
                                    .get_value(&item.registry_value_name)
                                    .map_err(|e| format!("Valor não encontrado: {e}"))?;
                                base_key
                                    .set_value(&item.registry_value_name, &val)
                                    .map_err(|e| format!("Falha ao restaurar valor: {e}"))?;
                                let _ = dis_key.delete_value(&item.registry_value_name);
                            } else {
                                // Move from base_key into AutorunsDisabled
                                let (dis_key, _) = base_hive
                                    .create_subkey(&disabled_sub)
                                    .map_err(|e| format!("Falha ao criar subchave AutorunsDisabled: {e}"))?;
                                dis_key
                                    .set_value(&item.registry_value_name, &item.raw_command)
                                    .map_err(|e| format!("Falha ao mover para AutorunsDisabled: {e}"))?;
                                let _ = base_key.delete_value(&item.registry_value_name);
                            }
                        }
                        EntryLocationType::StartupFolder => {
                            let p = Path::new(&item.raw_command);
                            if let Some(parent) = p.parent() {
                                let dis_dir = parent.join("AutorunsDisabled");
                                if target_enabled {
                                    let candidate = dis_dir.join(p.file_name().unwrap_or_default());
                                    if candidate.exists() {
                                        let _ = std::fs::rename(&candidate, p);
                                    }
                                } else {
                                    let _ = std::fs::create_dir_all(&dis_dir);
                                    let candidate = dis_dir.join(p.file_name().unwrap_or_default());
                                    let _ = std::fs::rename(p, &candidate);
                                }
                            }
                        }
                        _ => {}
                    }
                    item.enabled = target_enabled;
                    return Ok(());
                }
            }
        }
        Err("Item não encontrado".into())
    }

    pub fn delete_item(&mut self, item_id: &str) -> Result<(), String> {
        let mut found = false;
        for group in &mut self.groups {
            if let Some(idx) = group.items.iter().position(|it| it.id == item_id) {
                let item = &group.items[idx];
                match item.location_type {
                    EntryLocationType::RegistryHkcu | EntryLocationType::RegistryHklm => {
                        let root = if item.location_type == EntryLocationType::RegistryHkcu {
                            HKEY_CURRENT_USER
                        } else {
                            HKEY_LOCAL_MACHINE
                        };
                        let base_hive = RegKey::predef(root);
                        let sub_rel = item
                            .location_path
                            .strip_prefix("HKCU\\")
                            .or_else(|| item.location_path.strip_prefix("HKLM\\"))
                            .unwrap_or(&item.location_path);

                        if let Ok(k) = base_hive.open_subkey_with_flags(sub_rel, KEY_SET_VALUE) {
                            let _ = k.delete_value(&item.registry_value_name);
                        }
                        let disabled_sub = format!("{sub_rel}\\AutorunsDisabled");
                        if let Ok(dk) = base_hive.open_subkey_with_flags(&disabled_sub, KEY_SET_VALUE) {
                            let _ = dk.delete_value(&item.registry_value_name);
                        }
                    }
                    EntryLocationType::StartupFolder => {
                        let _ = std::fs::remove_file(&item.raw_command);
                    }
                    _ => {}
                }
                group.items.remove(idx);
                found = true;
                break;
            }
        }
        if found {
            if self.selected_id.as_deref() == Some(item_id) {
                self.selected_id = None;
            }
            Ok(())
        } else {
            Err("Item não encontrado".into())
        }
    }
}

fn calc_col_xs(widths: &[f32; 6]) -> [f32; 7] {
    let mut xs = [0.0f32; 7];
    let mut acc = 0.0;
    for (i, &w) in widths.iter().enumerate() {
        xs[i] = acc;
        acc += w;
    }
    xs[6] = acc;
    xs
}

fn render_autoruns_header(
    ui: &mut egui::Ui,
    titles: [&str; 6],
    col_widths: &mut [f32; 6],
    table_w: f32,
    xs: &[f32; 7],
) {
    let header_h = 28.0;
    let (hdr_rect, _) = ui.allocate_exact_size(
        egui::vec2(table_w, header_h),
        Sense::hover(),
    );
    ui.painter().rect_filled(hdr_rect, 0.0, theme::title_bg());
    ui.painter().line_segment(
        [hdr_rect.left_bottom(), hdr_rect.right_bottom()],
        Stroke::new(1.0, theme::grid_line()),
    );

    let default_widths = [340.0, 260.0, 200.0, 360.0, 170.0, 110.0];

    for i in 0..6 {
        let col_x = hdr_rect.left() + xs[i];
        let col_w = col_widths[i];
        let cell_rect = Rect::from_min_max(
            Pos2::new(col_x, hdr_rect.top()),
            Pos2::new(col_x + col_w, hdr_rect.bottom()),
        );

        let p_hdr = ui.painter().with_clip_rect(cell_rect.shrink2(egui::vec2(4.0, 0.0)));
        p_hdr.text(
            Pos2::new(col_x + 8.0, hdr_rect.center().y),
            egui::Align2::LEFT_CENTER,
            crate::i18n::t_dyn(titles[i]).as_ref(),
            FontId::proportional(12.0),
            theme::text_dim(),
        );

        if i < 5 {
            let div_x = col_x + col_w;
            let sep_rect = Rect::from_min_max(
                Pos2::new(div_x - 4.0, hdr_rect.top()),
                Pos2::new(div_x + 4.0, hdr_rect.bottom()),
            );
            let handle_resp = ui.allocate_rect(sep_rect, Sense::click_and_drag());
            if handle_resp.hovered() || handle_resp.dragged() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
                ui.painter().line_segment(
                    [Pos2::new(div_x, hdr_rect.top()), Pos2::new(div_x, hdr_rect.bottom())],
                    Stroke::new(2.0, theme::accent_color()),
                );
            } else {
                ui.painter().line_segment(
                    [Pos2::new(div_x, hdr_rect.top() + 4.0), Pos2::new(div_x, hdr_rect.bottom() - 4.0)],
                    Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 20)),
                );
            }

            if handle_resp.dragged() {
                col_widths[i] = (col_widths[i] + handle_resp.drag_delta().x).max(60.0);
            }
            if handle_resp.double_clicked() {
                col_widths[i] = default_widths[i];
            }
        }
    }
}

#[derive(Default)]
struct AutorunRowActions {
    toggle: Option<String>,
    run_cmd: Option<String>,
    open_loc: Option<String>,
    open_reg: Option<String>,
    delete: Option<String>,
}

struct AutorunRowLayout<'a> {
    is_selected: bool,
    table_w: f32,
    xs: &'a [f32; 7],
    is_scheduled_task: bool,
}

fn render_autorun_item_row(
    ui: &mut egui::Ui,
    item: &AutorunItem,
    layout: AutorunRowLayout<'_>,
    icon_tex: Option<&egui::TextureHandle>,
    vt: &mut VtScanner,
    actions: &mut AutorunRowActions,
) -> (bool, egui::Response) {
    let AutorunRowLayout {
        is_selected,
        table_w,
        xs,
        is_scheduled_task,
    } = layout;
    let toggle_target = &mut actions.toggle;
    let run_cmd_target = &mut actions.run_cmd;
    let open_loc_target = &mut actions.open_loc;
    let open_reg_target = &mut actions.open_reg;
    let delete_target = &mut actions.delete;
    let row_h = 24.0;
    let (row_rect, row_resp) = ui.allocate_exact_size(
        egui::vec2(table_w, row_h),
        Sense::click(),
    );

    let light = theme::is_light_theme();
    let row_bg = if is_selected {
        if light {
            Color32::from_rgba_unmultiplied(0, 103, 192, 42)
        } else {
            Color32::from_rgba_unmultiplied(0, 120, 212, 110)
        }
    } else if item.file_missing {
        if light {
            Color32::from_rgb(0xff, 0xf4, 0xce)
        } else {
            Color32::from_rgba_unmultiplied(120, 100, 10, 100)
        }
    } else if !item.is_verified {
        if light {
            Color32::from_rgb(0xfd, 0xe7, 0xe9)
        } else {
            Color32::from_rgba_unmultiplied(110, 25, 25, 100)
        }
    } else if row_resp.hovered() {
        theme::nav_hover()
    } else {
        Color32::TRANSPARENT
    };

    if row_bg != Color32::TRANSPARENT {
        ui.painter().rect_filled(row_rect, 2.0, row_bg);
    }
    if is_selected {
        ui.painter().rect_stroke(
            row_rect,
            2.0,
            Stroke::new(1.0, theme::accent_color()),
            egui::StrokeKind::Inside,
        );
    }

    // Context menu on right click
    row_resp.context_menu(|ui| {
        if is_scheduled_task {
            if ui.button("Executar tarefa agora").clicked() {
                *run_cmd_target = Some(item.id.clone());
                ui.close();
            }
            let en_label = if item.enabled { "Desativar tarefa" } else { "Ativar tarefa" };
            if ui.button(en_label).clicked() {
                *toggle_target = Some(item.id.clone());
                ui.close();
            }
            if !item.image_path.is_empty() && ui.button("Abrir local do arquivo").clicked() {
                *open_loc_target = Some(item.image_path.clone());
                ui.close();
            }
            if vt.is_active() && !item.image_path.is_empty() && ui.button("Verificar no VirusTotal").clicked() {
                vt.enqueue_path(&item.image_path);
                ui.close();
            }
            if !item.raw_command.is_empty() && ui.button("Copiar comando").clicked() {
                ui.ctx().copy_text(item.raw_command.clone());
                ui.close();
            }
            ui.separator();
            if ui.button("\u{E74D}  Excluir tarefa agendada  (Del / Ctrl+D)").clicked() {
                *delete_target = Some(item.id.clone());
                ui.close();
            }
        } else {
            let en_label = if item.enabled { "Desativar" } else { "Ativar" };
            if ui.button(en_label).clicked() {
                *toggle_target = Some(item.id.clone());
                ui.close();
            }
            if !item.raw_command.is_empty() && ui.button("Executar").clicked() {
                *run_cmd_target = Some(item.raw_command.clone());
                ui.close();
            }
            if !item.image_path.is_empty() && ui.button("Abrir local do arquivo").clicked() {
                *open_loc_target = Some(item.image_path.clone());
                ui.close();
            }
            if matches!(
                item.location_type,
                EntryLocationType::RegistryHkcu | EntryLocationType::RegistryHklm
            ) && ui.button("Abrir no Editor do Registro").clicked()
            {
                *open_reg_target = Some(item.location_path.clone());
                ui.close();
            }
            if vt.is_active() && !item.image_path.is_empty() && ui.button("Verificar no VirusTotal").clicked() {
                vt.enqueue_path(&item.image_path);
                ui.close();
            }
            if !item.image_path.is_empty() && ui.button("Copiar caminho").clicked() {
                ui.ctx().copy_text(item.image_path.clone());
                ui.close();
            }
            ui.separator();
            if ui.button("\u{E74D}  Excluir entrada  (Del / Ctrl+D)").clicked() {
                *delete_target = Some(item.id.clone());
                ui.close();
            }
        }
    });

    // Checkbox at left of Col 0
    let chk_rect = Rect::from_min_size(
        Pos2::new(row_rect.left() + xs[0] + 14.0, row_rect.center().y - 7.0),
        egui::vec2(14.0, 14.0),
    );
    let chk_resp = ui.allocate_rect(chk_rect, Sense::click());
    ui.painter().rect_stroke(
        chk_rect,
        2.0,
        Stroke::new(1.0, theme::text_dim()),
        egui::StrokeKind::Inside,
    );
    if item.enabled {
        ui.painter().rect_filled(chk_rect.shrink(2.0), 1.0, theme::accent_color());
        ui.painter().text(
            chk_rect.center(),
            egui::Align2::CENTER_CENTER,
            "\u{E73E}",
            FontId::proportional(11.0),
            Color32::WHITE,
        );
    }
    if chk_resp.clicked() {
        *toggle_target = Some(item.id.clone());
    }

    // App Icon at Col 0
    let icon_rect = Rect::from_min_size(
        Pos2::new(row_rect.left() + xs[0] + 36.0, row_rect.center().y - 8.0),
        egui::vec2(16.0, 16.0),
    );
    if let Some(tex) = icon_tex {
        ui.painter().image(
            tex.id(),
            icon_rect,
            Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
            Color32::WHITE,
        );
    } else {
        ui.painter().text(
            icon_rect.center(),
            egui::Align2::CENTER_CENTER,
            "\u{E756}",
            FontId::proportional(13.0),
            theme::text_dim(),
        );
    }

    let (entry_color, desc_color, pub_color, path_color) = if item.file_missing {
        if light {
            (
                Color32::from_rgb(0x5c, 0x43, 0x00),
                Color32::from_rgb(0x6e, 0x52, 0x00),
                Color32::from_rgb(0x7a, 0x59, 0x00),
                Color32::from_rgb(0x5c, 0x43, 0x00),
            )
        } else {
            (
                Color32::from_rgb(250, 220, 85),
                Color32::from_rgb(220, 200, 90),
                Color32::from_rgb(230, 200, 80),
                Color32::from_rgb(255, 230, 100),
            )
        }
    } else if !item.is_verified {
        if light {
            (
                Color32::from_rgb(0x7a, 0x11, 0x11),
                Color32::from_rgb(0x6b, 0x1d, 0x1d),
                Color32::from_rgb(0x9e, 0x15, 0x15),
                Color32::from_rgb(0x6b, 0x1d, 0x1d),
            )
        } else {
            (
                Color32::from_rgb(255, 140, 140),
                Color32::from_rgb(220, 170, 170),
                Color32::from_rgb(255, 110, 110),
                Color32::from_rgb(230, 180, 180),
            )
        }
    } else {
        (
            theme::text_color(),
            theme::text_dim(),
            theme::text_color(),
            theme::text_dim(),
        )
    };

    let font_main = FontId::proportional(12.0);
    let font_sub = FontId::proportional(11.5);

    // 0. Entry Name (clipped strictly to Col 0)
    let cr0 = Rect::from_min_max(
        Pos2::new(row_rect.left() + xs[0], row_rect.top()),
        Pos2::new(row_rect.left() + xs[1], row_rect.bottom()),
    );
    let p0 = ui.painter().with_clip_rect(cr0.shrink2(egui::vec2(2.0, 0.0)));
    let text0 = crate::procs::ellipsize(ui, &item.entry_name, &font_main, (cr0.width() - 62.0).max(10.0));
    p0.text(
        Pos2::new(cr0.left() + 58.0, row_rect.center().y),
        egui::Align2::LEFT_CENTER,
        &text0,
        font_main.clone(),
        entry_color,
    );

    // 1. Description (clipped strictly to Col 1)
    let cr1 = Rect::from_min_max(
        Pos2::new(row_rect.left() + xs[1], row_rect.top()),
        Pos2::new(row_rect.left() + xs[2], row_rect.bottom()),
    );
    let p1 = ui.painter().with_clip_rect(cr1.shrink2(egui::vec2(2.0, 0.0)));
    let text1 = crate::procs::ellipsize(ui, &item.description, &font_main, (cr1.width() - 14.0).max(10.0));
    p1.text(
        Pos2::new(cr1.left() + 8.0, row_rect.center().y),
        egui::Align2::LEFT_CENTER,
        &text1,
        font_main.clone(),
        desc_color,
    );

    // 2. Publisher (clipped strictly to Col 2)
    let cr2 = Rect::from_min_max(
        Pos2::new(row_rect.left() + xs[2], row_rect.top()),
        Pos2::new(row_rect.left() + xs[3], row_rect.bottom()),
    );
    let p2 = ui.painter().with_clip_rect(cr2.shrink2(egui::vec2(2.0, 0.0)));
    let text2 = crate::procs::ellipsize(ui, &item.publisher, &font_main, (cr2.width() - 14.0).max(10.0));
    p2.text(
        Pos2::new(cr2.left() + 8.0, row_rect.center().y),
        egui::Align2::LEFT_CENTER,
        &text2,
        font_main.clone(),
        pub_color,
    );

    // 3. Image Path (clipped strictly to Col 3)
    let cr3 = Rect::from_min_max(
        Pos2::new(row_rect.left() + xs[3], row_rect.top()),
        Pos2::new(row_rect.left() + xs[4], row_rect.bottom()),
    );
    let path_display = if item.file_missing {
        format!("Arquivo não encontrado: {}", item.image_path)
    } else {
        item.image_path.clone()
    };
    let p3 = ui.painter().with_clip_rect(cr3.shrink2(egui::vec2(2.0, 0.0)));
    let text3 = crate::procs::ellipsize(ui, &path_display, &font_sub, (cr3.width() - 14.0).max(10.0));
    p3.text(
        Pos2::new(cr3.left() + 8.0, row_rect.center().y),
        egui::Align2::LEFT_CENTER,
        &text3,
        font_sub.clone(),
        path_color,
    );

    // 4. Timestamp (clipped strictly to Col 4)
    let cr4 = Rect::from_min_max(
        Pos2::new(row_rect.left() + xs[4], row_rect.top()),
        Pos2::new(row_rect.left() + xs[5], row_rect.bottom()),
    );
    let p4 = ui.painter().with_clip_rect(cr4.shrink2(egui::vec2(2.0, 0.0)));
    let text4 = crate::procs::ellipsize(ui, &item.timestamp_str, &font_sub, (cr4.width() - 14.0).max(10.0));
    p4.text(
        Pos2::new(cr4.left() + 8.0, row_rect.center().y),
        egui::Align2::LEFT_CENTER,
        &text4,
        font_sub.clone(),
        theme::text_dim(),
    );

    // 5. VirusTotal (clipped strictly to Col 5, clickable to open VirusTotal report)
    let cr5 = Rect::from_min_max(
        Pos2::new(row_rect.left() + xs[5], row_rect.top()),
        Pos2::new(row_rect.left() + xs[6], row_rect.bottom()),
    );
    let (vt_text, vt_color, vt_sha): (String, Color32, Option<String>) =
        if !item.image_path.is_empty() && !item.file_missing {
            if vt.is_active() {
                vt.enqueue_path(&item.image_path);
            }
            if let Some(r) = vt.get_result(&item.image_path) {
                let color = match &r {
                    crate::virustotal::VtScanResult::Clean { .. } => Color32::from_rgb(46, 204, 113),
                    crate::virustotal::VtScanResult::Detected { .. } => Color32::from_rgb(231, 76, 60),
                    crate::virustotal::VtScanResult::Scanning | crate::virustotal::VtScanResult::Queued => theme::accent_color(),
                    _ => theme::text_dim(),
                };
                let sha = r.sha256().map(str::to_string);
                (r.display_text(), color, sha)
            } else if vt.is_active() {
                ("Na fila...".to_string(), theme::accent_color(), None)
            } else {
                ("-".to_string(), theme::text_dim(), None)
            }
        } else {
            ("-".to_string(), theme::text_dim(), None)
        };
    let p5 = ui.painter().with_clip_rect(cr5.shrink2(egui::vec2(2.0, 0.0)));
    let text5 = crate::procs::ellipsize(ui, &vt_text, &font_sub, (cr5.width() - 14.0).max(10.0));
    let vt_galley = p5.text(
        Pos2::new(cr5.left() + 8.0, row_rect.center().y),
        egui::Align2::LEFT_CENTER,
        &text5,
        font_sub,
        vt_color,
    );
    if let Some(sha) = vt_sha {
        let vt_resp = ui.interact(cr5, ui.id().with(("vt_ar_cell", &item.id)), Sense::click());
        if vt_resp.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            p5.line_segment(
                [
                    Pos2::new(vt_galley.left(), vt_galley.bottom() + 1.0),
                    Pos2::new(vt_galley.right(), vt_galley.bottom() + 1.0),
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

    // Vertical separator gridlines between columns
    for &x in &xs[1..6] {
        let div_x = row_rect.left() + x;
        ui.painter().line_segment(
            [Pos2::new(div_x, row_rect.top()), Pos2::new(div_x, row_rect.bottom())],
            Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 10)),
        );
    }

    // Horizontal bottom line
    ui.painter().line_segment(
        [Pos2::new(row_rect.left(), row_rect.bottom()), Pos2::new(row_rect.left() + table_w, row_rect.bottom())],
        Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 8)),
    );

    (row_resp.clicked(), row_resp)
}

impl LogonState {
    pub fn ui(
        &mut self,
        ui: &mut egui::Ui,
        global_search: &str,
        toast: &mut Option<String>,
        vt: &mut VtScanner,
    ) {
        if let Ok(mut lock) = self.pending_groups.try_lock()
            && let Some(new_groups) = lock.take()
        {
            self.groups = new_groups;
            self.loaded = true;
            self.last_reload = Some(std::time::Instant::now());
        }

        if !self.loaded {
            if !self.is_loading.load(Ordering::SeqCst) {
                self.reload();
            }
            ui.vertical_centered(|ui| {
                ui.add_space(80.0);
                ui.spinner();
                ui.add_space(10.0);
                ui.label(
                    egui::RichText::new("Carregando entradas de Logon...")
                        .size(14.0)
                        .color(theme::text_dim()),
                );
            });
            return;
        }

        let mut icon_cache = std::mem::take(&mut self.icon_cache);

        let effective_search = if !self.filter.trim().is_empty() {
            self.filter.trim().to_lowercase()
        } else {
            global_search.trim().to_lowercase()
        };

        let mut row_actions = AutorunRowActions::default();

        // Shortcut Ctrl+Shift+M toggles hide Microsoft entries (avoids conflict with global Ctrl+M Mini-Monitor)
        if ui.input(|i| (i.modifiers.ctrl || i.modifiers.command) && i.modifiers.shift && i.key_pressed(egui::Key::M)) {
            self.hide_microsoft = !self.hide_microsoft;
            *toast = Some(if self.hide_microsoft {
                crate::i18n::t("Ocultar Microsoft: Ativado").into()
            } else {
                crate::i18n::t("Ocultar Microsoft: Desativado").into()
            });
        }

        // Shortcut Delete or Ctrl+D to delete selected logon entry
        if let Some(it) = self.selected_item()
            && ui.input(|i| i.key_pressed(egui::Key::Delete) || (i.modifiers.command && i.key_pressed(egui::Key::D)))
        {
            row_actions.delete = Some(it.id.clone());
        }

        // Top Toolbar
        ui.horizontal(|ui| {
            ui.add_space(4.0);
            let search_edit = egui::TextEdit::singleline(&mut self.filter)
                .hint_text("Filtrar entradas de logon...")
                .desired_width(240.0);
            ui.add(search_edit);
            if !self.filter.is_empty() && theme::fluent_button(ui, "\u{E711}", "", true).clicked() {
                self.filter.clear();
            }

            ui.add_space(8.0);
            if theme::fluent_button(ui, "\u{E72C}", "Atualizar", true).clicked() {
                self.reload();
                *toast = Some("Entradas de logon atualizadas".into());
            }

            let ms_btn = theme::fluent_button_ex(
                ui,
                "\u{E71E}",
                if self.hide_microsoft { Some(theme::accent_color()) } else { None },
                if self.hide_microsoft { "Ocultar Microsoft [Ativo]" } else { "Ocultar Microsoft [Ctrl+Shift+M]" },
                true,
                if self.hide_microsoft { theme::BtnKind::Primary } else { theme::BtnKind::Normal },
            );
            if ms_btn.clicked() {
                self.hide_microsoft = !self.hide_microsoft;
            }

            let sel_item = self.selected_item();

            if theme::fluent_button(
                ui,
                "\u{E895}",
                "Verificar VirusTotal",
                true,
            )
            .clicked()
            {
                if !vt.is_active() && !vt.api_key.trim().is_empty() {
                    vt.set_enabled(true);
                    vt.validate_api_key();
                }
                if vt.is_active() {
                    let mut count = 0;
                    for group in &self.groups {
                        for item in &group.items {
                            if !item.image_path.is_empty() && !item.file_missing {
                                vt.enqueue_path(&item.image_path);
                                count += 1;
                            }
                        }
                    }
                    *toast = Some(format!("{count} arquivos enviados para análise no VirusTotal"));
                } else {
                    *toast = Some("Configure sua chave de API nas Configurações para habilitar o VirusTotal".into());
                }
            }

            if let Some(it) = sel_item {
                if theme::fluent_button_ex(
                    ui,
                    "\u{E74D}",
                    Some(Color32::from_rgb(0xff, 0x7b, 0x82)),
                    "Excluir [Del]",
                    true,
                    theme::BtnKind::Danger,
                )
                .clicked()
                {
                    row_actions.delete = Some(it.id.clone());
                }
                let is_reg = matches!(
                    it.location_type,
                    EntryLocationType::RegistryHkcu | EntryLocationType::RegistryHklm
                );
                if is_reg && theme::fluent_button(ui, "\u{E70F}", "Editor do Registro", true).clicked() {
                    open_regedit_at_key(&it.location_path);
                }
                if !it.image_path.is_empty()
                    && theme::fluent_button(ui, "\u{E8DA}", "Abrir Local", true).clicked()
                {
                    native::open_location(&it.image_path);
                }
            }
        });

        ui.add_space(6.0);

        // Calculate selected item for bottom panel before borrowing in ScrollArea
        let selected_item_snapshot = self.selected_item().cloned();

        let available_h = ui.available_height();
        let bottom_panel_h = if selected_item_snapshot.is_some() { 96.0 } else { 0.0 };
        let table_h = (available_h - bottom_panel_h - 4.0).max(120.0);

        let table_w: f32 = self.col_widths.iter().sum::<f32>().max(ui.available_width());
        let xs = calc_col_xs(&self.col_widths);

        // Fixed Table Header + Synchronized Scrolling
        egui::ScrollArea::horizontal()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.set_min_width(table_w);

                // 1. PINNED TABLE HEADER (Stays fixed at the top!)
                render_autoruns_header(
                    ui,
                    [
                        "Entrada do Autorun",
                        "Descrição",
                        "Fornecedor",
                        "Caminho da Imagem",
                        "Data/Hora",
                        "VirusTotal",
                    ],
                    &mut self.col_widths,
                    table_w,
                    &xs,
                );

                ui.add_space(2.0);

                // 2. SCROLLABLE ROWS AREA (Only rows scroll vertically!)
                let rows_area_h = (table_h - 30.0).max(60.0);
                egui::ScrollArea::vertical()
                    .max_height(rows_area_h)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.set_min_width(table_w);

                        for group in &self.groups {
                            let matching_items: Vec<&AutorunItem> = group
                                .items
                                .iter()
                                .filter(|it| {
                                    if self.hide_microsoft && is_microsoft_entry(&it.publisher, &it.image_path) {
                                        return false;
                                    }
                                    if effective_search.is_empty() {
                                        true
                                    } else {
                                        it.entry_name.to_lowercase().contains(&effective_search)
                                            || it.description.to_lowercase().contains(&effective_search)
                                            || it.publisher.to_lowercase().contains(&effective_search)
                                            || it.image_path.to_lowercase().contains(&effective_search)
                                    }
                                })
                                .collect();

                            if matching_items.is_empty() && !effective_search.is_empty() {
                                continue;
                            }

                            // Purple Group Banner Header (Sysinternals Autoruns style)
                            let banner_h = 24.0;
                            let (banner_rect, _) = ui.allocate_exact_size(
                                egui::vec2(table_w, banner_h),
                                Sense::hover(),
                            );
                            ui.painter().rect_filled(
                                banner_rect,
                                2.0,
                                Color32::from_rgb(52, 38, 76),
                            );
                            ui.painter().rect_stroke(
                                banner_rect,
                                2.0,
                                Stroke::new(1.0, Color32::from_rgb(86, 64, 126)),
                                egui::StrokeKind::Inside,
                            );

                            let icon_glyph = if group.location.starts_with("HK") {
                                "\u{E8B7}" // Registry icon
                            } else {
                                "\u{ED43}" // Folder icon
                            };

                            ui.painter().text(
                                Pos2::new(banner_rect.left() + 8.0, banner_rect.center().y),
                                egui::Align2::LEFT_CENTER,
                                icon_glyph,
                                FontId::proportional(13.0),
                                Color32::from_rgb(200, 185, 235),
                            );
                            ui.painter().text(
                                Pos2::new(banner_rect.left() + 26.0, banner_rect.center().y),
                                egui::Align2::LEFT_CENTER,
                                &group.location,
                                FontId::proportional(12.0),
                                Color32::from_rgb(240, 235, 255),
                            );

                            // Items under this group
                            for item in matching_items {
                                let is_selected = self.selected_id.as_deref() == Some(&item.id);
                                let icon_tex = get_cached_icon(&mut icon_cache, &item.image_path, ui.ctx());
                                let (clicked, _) = render_autorun_item_row(
                                    ui,
                                    item,
                                    AutorunRowLayout {
                                        is_selected,
                                        table_w,
                                        xs: &xs,
                                        is_scheduled_task: false,
                                    },
                                    icon_tex.as_ref(),
                                    vt,
                                    &mut row_actions,
                                );
                                if clicked {
                                    self.selected_id = Some(item.id.clone());
                                }
                            }
                        }
                    });
            });

        let AutorunRowActions {
            toggle: toggle_target,
            run_cmd: run_cmd_target,
            open_loc: open_loc_target,
            open_reg: open_reg_target,
            delete: delete_target,
        } = row_actions;

        // Handle context actions outside of borrow
        if let Some(id) = toggle_target {
            if let Err(e) = self.toggle_item_enabled(&id) {
                *toast = Some(format!("Erro ao alterar item: {e}"));
            } else {
                *toast = Some("Status do item alterado".into());
            }
        }
        if let Some(id) = delete_target {
            if let Err(e) = self.delete_item(&id) {
                *toast = Some(format!("Erro ao excluir: {e}"));
            } else {
                *toast = Some("Entrada excluída".into());
            }
        }
        if let Some(cmd) = run_cmd_target {
            let msg = match native::run_command_ex(&cmd, false) {
                Ok(()) => format!("Executado: {cmd}"),
                Err(e) => format!("Falha ao executar: {e}"),
            };
            *toast = Some(msg);
        }
        if let Some(loc) = open_loc_target {
            native::open_location(&loc);
        }
        if let Some(reg) = open_reg_target {
            open_regedit_at_key(&reg);
        }

        // Bottom Detail Panel (Autoruns style)
        if let Some(item) = selected_item_snapshot {
            ui.add_space(4.0);
            let sel_icon = get_cached_icon(&mut icon_cache, &item.image_path, ui.ctx());
            render_autorun_bottom_panel(ui, &item, sel_icon, vt);
        }
        self.icon_cache = icon_cache;
    }

    fn selected_item(&self) -> Option<&AutorunItem> {
        let sel_id = self.selected_id.as_deref()?;
        for group in &self.groups {
            for it in &group.items {
                if it.id == sel_id {
                    return Some(it);
                }
            }
        }
        None
    }
}

// ============================================================================
// 2. SCHEDULED TASKS TAB
// ============================================================================

pub struct ScheduledTasksState {
    pub tasks: Vec<AutorunItem>,
    pub filter: String,
    pub selected_id: Option<String>,
    pub icon_cache: HashMap<String, Option<egui::TextureHandle>>,
    pub col_widths: [f32; 6],
    pub loaded: bool,
    pub is_loading: Arc<AtomicBool>,
    pub pending_tasks: Arc<Mutex<Option<Vec<AutorunItem>>>>,
    pub last_reload: Option<std::time::Instant>,
    pub hide_microsoft: bool,
}

impl Default for ScheduledTasksState {
    fn default() -> Self {
        Self {
            tasks: Vec::new(),
            filter: String::new(),
            selected_id: None,
            icon_cache: HashMap::new(),
            col_widths: [340.0, 260.0, 200.0, 360.0, 170.0, 110.0],
            loaded: false,
            is_loading: Arc::new(AtomicBool::new(false)),
            pending_tasks: Arc::new(Mutex::new(None)),
            last_reload: None,
            hide_microsoft: false,
        }
    }
}

impl ScheduledTasksState {
    pub fn reload(&mut self) {
        if self.is_loading.load(Ordering::SeqCst) {
            return;
        }
        self.is_loading.store(true, Ordering::SeqCst);
        let is_loading = Arc::clone(&self.is_loading);
        let pending = Arc::clone(&self.pending_tasks);
        std::thread::spawn(move || {
            let tasks = load_scheduled_tasks();
            if let Ok(mut lock) = pending.lock() {
                *lock = Some(tasks);
            }
            is_loading.store(false, Ordering::SeqCst);
        });
    }

    pub fn toggle_task_enabled(&mut self, item_id: &str) -> Result<(), String> {
        let Some(it) = self.tasks.iter_mut().find(|t| t.id == item_id) else {
            return Err("Tarefa não encontrada".into());
        };
        let target_enabled = !it.enabled;
        let flag = if target_enabled { "/ENABLE" } else { "/DISABLE" };

        let out = std::process::Command::new("schtasks.exe")
            .args(["/Change", "/TN", &it.entry_name, flag])
            .output()
            .map_err(|e| format!("Falha ao executar schtasks: {e}"))?;

        if out.status.success() {
            it.enabled = target_enabled;
            Ok(())
        } else {
            let err = String::from_utf8_lossy(&out.stderr);
            Err(format!("Acesso negado ou erro ao alterar tarefa: {err}"))
        }
    }

    pub fn run_task_now(&self, item_id: &str) -> Result<(), String> {
        let Some(it) = self.tasks.iter().find(|t| t.id == item_id) else {
            return Err("Tarefa não encontrada".into());
        };
        let out = std::process::Command::new("schtasks.exe")
            .args(["/Run", "/TN", &it.entry_name])
            .output()
            .map_err(|e| format!("Falha ao executar schtasks /Run: {e}"))?;

        if out.status.success() {
            Ok(())
        } else {
            let err = String::from_utf8_lossy(&out.stderr);
            Err(format!("Falha ao iniciar tarefa: {err}"))
        }
    }

    pub fn delete_task(&mut self, item_id: &str) -> Result<(), String> {
        let Some(it) = self.tasks.iter().find(|t| t.id == item_id) else {
            return Err("Tarefa não encontrada".into());
        };
        let out = std::process::Command::new("schtasks.exe")
            .args(["/Delete", "/TN", &it.entry_name, "/F"])
            .output()
            .map_err(|e| format!("Falha ao executar schtasks /Delete: {e}"))?;

        if out.status.success() {
            self.tasks.retain(|t| t.id != item_id);
            if self.selected_id.as_deref() == Some(item_id) {
                self.selected_id = None;
            }
            Ok(())
        } else {
            let err = String::from_utf8_lossy(&out.stderr);
            Err(format!("Acesso negado ou erro ao excluir tarefa: {err}"))
        }
    }

    pub fn ui(
        &mut self,
        ui: &mut egui::Ui,
        global_search: &str,
        toast: &mut Option<String>,
        vt: &mut VtScanner,
    ) {
        if let Ok(mut lock) = self.pending_tasks.try_lock()
            && let Some(new_tasks) = lock.take()
        {
            self.tasks = new_tasks;
            self.loaded = true;
            self.last_reload = Some(std::time::Instant::now());
        }

        if !self.loaded {
            if !self.is_loading.load(Ordering::SeqCst) {
                self.reload();
            }
            ui.vertical_centered(|ui| {
                ui.add_space(80.0);
                ui.spinner();
                ui.add_space(10.0);
                ui.label(
                    egui::RichText::new("Carregando tarefas agendadas...")
                        .size(14.0)
                        .color(theme::text_dim()),
                );
            });
            return;
        }

        let mut icon_cache = std::mem::take(&mut self.icon_cache);

        let effective_search = if !self.filter.trim().is_empty() {
            self.filter.trim().to_lowercase()
        } else {
            global_search.trim().to_lowercase()
        };

        let mut row_actions = AutorunRowActions::default();

        // Shortcut Ctrl+Shift+M toggles hide Microsoft entries (avoids conflict with global Ctrl+M Mini-Monitor)
        if ui.input(|i| (i.modifiers.ctrl || i.modifiers.command) && i.modifiers.shift && i.key_pressed(egui::Key::M)) {
            self.hide_microsoft = !self.hide_microsoft;
            *toast = Some(if self.hide_microsoft {
                crate::i18n::t("Ocultar Microsoft: Ativado").into()
            } else {
                crate::i18n::t("Ocultar Microsoft: Desativado").into()
            });
        }

        // Shortcut Delete or Ctrl+D to delete selected scheduled task
        if let Some(it) = self.selected_item()
            && ui.input(|i| i.key_pressed(egui::Key::Delete) || (i.modifiers.command && i.key_pressed(egui::Key::D)))
        {
            row_actions.delete = Some(it.id.clone());
        }

        // Top Toolbar
        ui.horizontal(|ui| {
            ui.add_space(4.0);
            let search_edit = egui::TextEdit::singleline(&mut self.filter)
                .hint_text("Filtrar tarefas agendadas...")
                .desired_width(240.0);
            ui.add(search_edit);
            if !self.filter.is_empty() && theme::fluent_button(ui, "\u{E711}", "", true).clicked() {
                self.filter.clear();
            }

            ui.add_space(8.0);
            if theme::fluent_button(ui, "\u{E72C}", "Atualizar", true).clicked() {
                self.reload();
                *toast = Some("Tarefas agendadas atualizadas".into());
            }

            let ms_btn = theme::fluent_button_ex(
                ui,
                "\u{E71E}",
                if self.hide_microsoft { Some(theme::accent_color()) } else { None },
                if self.hide_microsoft { "Ocultar Microsoft [Ativo]" } else { "Ocultar Microsoft [Ctrl+Shift+M]" },
                true,
                if self.hide_microsoft { theme::BtnKind::Primary } else { theme::BtnKind::Normal },
            );
            if ms_btn.clicked() {
                self.hide_microsoft = !self.hide_microsoft;
            }

            let sel_task = self.selected_item();
            if let Some(it) = sel_task.as_ref() {
                if theme::fluent_button(ui, "\u{E768}", "Executar Agora", true).clicked() {
                    row_actions.run_cmd = Some(it.id.clone());
                }

                if theme::fluent_button_ex(
                    ui,
                    "\u{E74D}",
                    Some(Color32::from_rgb(0xff, 0x7b, 0x82)),
                    "Excluir Tarefa [Del]",
                    true,
                    theme::BtnKind::Danger,
                )
                .clicked()
                {
                    row_actions.delete = Some(it.id.clone());
                }
            }

            if theme::fluent_button(
                ui,
                "\u{E895}",
                "Verificar VirusTotal",
                true,
            )
            .clicked()
            {
                if !vt.is_active() && !vt.api_key.trim().is_empty() {
                    vt.set_enabled(true);
                    vt.validate_api_key();
                }
                if vt.is_active() {
                    let mut count = 0;
                    for t in &self.tasks {
                        if !t.image_path.is_empty() && !t.file_missing {
                            vt.enqueue_path(&t.image_path);
                            count += 1;
                        }
                    }
                    *toast = Some(format!("{count} executáveis de tarefas enviados para o VirusTotal"));
                } else {
                    *toast = Some("Configure sua chave de API nas Configurações para habilitar o VirusTotal".into());
                }
            }

            if let Some(it) = sel_task.as_ref()
                && !it.image_path.is_empty()
                && theme::fluent_button(ui, "\u{E8DA}", "Abrir Local", true).clicked()
            {
                native::open_location(&it.image_path);
            }
        });

        ui.add_space(6.0);

        let selected_item_snapshot = self.selected_item().cloned();

        let available_h = ui.available_height();
        let bottom_panel_h = if selected_item_snapshot.is_some() { 96.0 } else { 0.0 };
        let table_h = (available_h - bottom_panel_h - 4.0).max(120.0);

        let table_w: f32 = self.col_widths.iter().sum::<f32>().max(ui.available_width());
        let xs = calc_col_xs(&self.col_widths);

        // Fixed Table Header + Synchronized Scrolling
        egui::ScrollArea::horizontal()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.set_min_width(table_w);

                // 1. PINNED TABLE HEADER (Stays fixed at the top!)
                render_autoruns_header(
                    ui,
                    [
                        "Entrada do Agendador (Task Scheduler)",
                        "Descrição",
                        "Fornecedor",
                        "Caminho da Imagem",
                        "Data/Hora",
                        "VirusTotal",
                    ],
                    &mut self.col_widths,
                    table_w,
                    &xs,
                );

                ui.add_space(2.0);

                // 2. SCROLLABLE ROWS AREA (Only rows scroll vertically!)
                let rows_area_h = (table_h - 30.0).max(60.0);
                egui::ScrollArea::vertical()
                    .max_height(rows_area_h)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.set_min_width(table_w);

                        // Purple Group Banner (Autoruns style)
                        let banner_h = 24.0;
                        let (banner_rect, _) = ui.allocate_exact_size(
                            egui::vec2(table_w, banner_h),
                            Sense::hover(),
                        );
                        ui.painter().rect_filled(banner_rect, 2.0, Color32::from_rgb(52, 38, 76));
                        ui.painter().rect_stroke(
                            banner_rect,
                            2.0,
                            Stroke::new(1.0, Color32::from_rgb(86, 64, 126)),
                            egui::StrokeKind::Inside,
                        );
                        ui.painter().text(
                            Pos2::new(banner_rect.left() + 8.0, banner_rect.center().y),
                            egui::Align2::LEFT_CENTER,
                            "\u{E787}",
                            FontId::proportional(13.0),
                            Color32::from_rgb(200, 185, 235),
                        );
                        ui.painter().text(
                            Pos2::new(banner_rect.left() + 26.0, banner_rect.center().y),
                            egui::Align2::LEFT_CENTER,
                            "Agendador de Tarefas (Task Scheduler)",
                            FontId::proportional(12.0),
                            Color32::from_rgb(240, 235, 255),
                        );

                        // Filter tasks
                        let filtered_tasks: Vec<&AutorunItem> = self
                            .tasks
                            .iter()
                            .filter(|t| {
                                if self.hide_microsoft && is_microsoft_entry(&t.publisher, &t.image_path) {
                                    return false;
                                }
                                if effective_search.is_empty() {
                                    true
                                } else {
                                    t.entry_name.to_lowercase().contains(&effective_search)
                                        || t.description.to_lowercase().contains(&effective_search)
                                        || t.publisher.to_lowercase().contains(&effective_search)
                                        || t.image_path.to_lowercase().contains(&effective_search)
                                }
                            })
                            .collect();

                        for item in filtered_tasks {
                            let is_selected = self.selected_id.as_deref() == Some(&item.id);
                            let icon_tex = get_cached_icon(&mut icon_cache, &item.image_path, ui.ctx());
                            let (clicked, _) = render_autorun_item_row(
                                ui,
                                item,
                                AutorunRowLayout {
                                    is_selected,
                                    table_w,
                                    xs: &xs,
                                    is_scheduled_task: true,
                                },
                                icon_tex.as_ref(),
                                vt,
                                &mut row_actions,
                            );
                            if clicked {
                                self.selected_id = Some(item.id.clone());
                            }
                        }
                    });
            });

        let AutorunRowActions {
            toggle: toggle_target,
            run_cmd: run_task_target,
            open_loc: open_loc_target,
            delete: delete_target,
            ..
        } = row_actions;

        if let Some(id) = toggle_target {
            if let Err(e) = self.toggle_task_enabled(&id) {
                *toast = Some(format!("Erro ao alterar tarefa: {e}"));
            } else {
                *toast = Some("Status da tarefa agendada alterado".into());
            }
        }
        if let Some(id) = run_task_target {
            if let Err(e) = self.run_task_now(&id) {
                *toast = Some(format!("Erro ao iniciar tarefa: {e}"));
            } else {
                *toast = Some("Tarefa agendada iniciada com sucesso".into());
            }
        }
        if let Some(loc) = open_loc_target {
            native::open_location(&loc);
        }
        if let Some(id) = delete_target {
            if let Err(e) = self.delete_task(&id) {
                *toast = Some(format!("Erro ao excluir tarefa agendada: {e}"));
            } else {
                *toast = Some("Tarefa agendada excluída com sucesso".into());
            }
        }

        // Bottom Detail Panel
        if let Some(item) = selected_item_snapshot {
            ui.add_space(4.0);
            let sel_icon = get_cached_icon(&mut icon_cache, &item.image_path, ui.ctx());
            render_autorun_bottom_panel(ui, &item, sel_icon, vt);
        }
        self.icon_cache = icon_cache;
    }

    fn selected_item(&self) -> Option<&AutorunItem> {
        let sel_id = self.selected_id.as_deref()?;
        self.tasks.iter().find(|t| t.id == sel_id)
    }
}

fn get_cached_icon(
    cache: &mut HashMap<String, Option<egui::TextureHandle>>,
    path: &str,
    ctx: &egui::Context,
) -> Option<egui::TextureHandle> {
    if path.is_empty() {
        return None;
    }
    if let Some(handle) = cache.get(path) {
        return handle.clone();
    }
    let handle = native::extract_icon_rgba(path).map(|(w, h, rgba)| {
        let img = egui::ColorImage::from_rgba_unmultiplied([w, h], &rgba);
        ctx.load_texture(format!("autorun_icon_{path}"), img, egui::TextureOptions::LINEAR)
    });
    cache.insert(path.to_string(), handle.clone());
    handle
}

// ============================================================================
// SHARED BOTTOM DETAIL PANEL (Sysinternals Autoruns style)
// ============================================================================

fn render_autorun_bottom_panel(
    ui: &mut egui::Ui,
    item: &AutorunItem,
    icon_tex: Option<egui::TextureHandle>,
    vt: &mut VtScanner,
) {
    let panel_h = 92.0;
    let (panel_rect, _) = ui.allocate_exact_size(
        egui::vec2(ui.available_width(), panel_h),
        Sense::hover(),
    );
    ui.painter().rect_filled(panel_rect, 4.0, theme::title_bg());
    ui.painter().rect_stroke(
        panel_rect,
        4.0,
        Stroke::new(1.0, theme::grid_line()),
        egui::StrokeKind::Inside,
    );

    // Large 32x32 Icon at left
    let icon_rect = Rect::from_min_size(
        Pos2::new(panel_rect.left() + 12.0, panel_rect.top() + 12.0),
        egui::vec2(32.0, 32.0),
    );
    if let Some(tex) = icon_tex {
        ui.painter().image(
            tex.id(),
            icon_rect,
            Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
            Color32::WHITE,
        );
    } else {
        ui.painter().text(
            icon_rect.center(),
            egui::Align2::CENTER_CENTER,
            "\u{E756}",
            FontId::proportional(26.0),
            theme::text_dim(),
        );
    }

    // Left info block
    let left_x = panel_rect.left() + 54.0;
    let top_y = panel_rect.top() + 10.0;

    // Line 1: Entry Name
    ui.painter().text(
        Pos2::new(left_x, top_y),
        egui::Align2::LEFT_TOP,
        &item.entry_name,
        FontId::proportional(13.0),
        theme::text_color(),
    );

    // Line 2: Description
    let desc_str = if item.description.is_empty() {
        item.entry_name.clone()
    } else {
        item.description.clone()
    };
    ui.painter().text(
        Pos2::new(left_x, top_y + 18.0),
        egui::Align2::LEFT_TOP,
        &desc_str,
        FontId::proportional(12.0),
        theme::text_dim(),
    );

    // Line 3: Publisher
    let pub_color = if item.is_verified {
        theme::accent_color()
    } else {
        Color32::from_rgb(255, 120, 120)
    };
    ui.painter().text(
        Pos2::new(left_x, top_y + 36.0),
        egui::Align2::LEFT_TOP,
        &item.publisher,
        FontId::proportional(12.0),
        pub_color,
    );

    // Line 4: Path
    let path_str = if item.file_missing {
        format!("Arquivo não encontrado: {}", item.image_path)
    } else {
        item.image_path.clone()
    };
    let path_color = if item.file_missing {
        Color32::from_rgb(250, 220, 85)
    } else {
        theme::text_dim()
    };
    ui.painter().text(
        Pos2::new(left_x, top_y + 54.0),
        egui::Align2::LEFT_TOP,
        &path_str,
        FontId::proportional(11.5),
        path_color,
    );

    // Right info block (Size, Date, Version, VT)
    let right_x = (panel_rect.right() - 260.0).max(panel_rect.center().x + 60.0);

    // Size
    ui.painter().text(
        Pos2::new(right_x, top_y),
        egui::Align2::LEFT_TOP,
        format!("Tamanho:  {}", item.file_size_str),
        FontId::proportional(11.5),
        theme::text_color(),
    );

    // Time
    ui.painter().text(
        Pos2::new(right_x, top_y + 18.0),
        egui::Align2::LEFT_TOP,
        format!("Data:        {}", item.timestamp_str),
        FontId::proportional(11.5),
        theme::text_color(),
    );

    // Version
    ui.painter().text(
        Pos2::new(right_x, top_y + 36.0),
        egui::Align2::LEFT_TOP,
        format!("Versão:    {}", item.file_version),
        FontId::proportional(11.5),
        theme::text_color(),
    );

    // VirusTotal
    let vt_status = if !item.image_path.is_empty() && !item.file_missing {
        if let Some(r) = vt.get_result(&item.image_path) {
            r.display_text()
        } else {
            "Não verificado no VT".to_string()
        }
    } else {
        "-".to_string()
    };
    ui.painter().text(
        Pos2::new(right_x, top_y + 54.0),
        egui::Align2::LEFT_TOP,
        format!("VT:           {vt_status}"),
        FontId::proportional(11.5),
        theme::text_dim(),
    );
}

// ============================================================================
// DATA LOADERS
// ============================================================================

fn load_logon_groups() -> Vec<AutorunGroup> {
    let mut groups = Vec::new();

    // 1. Standard Registry Run / RunOnce locations
    let reg_targets: [(EntryLocationType, HKEY, &str, &str); 6] = [
        (
            EntryLocationType::RegistryHkcu,
            HKEY_CURRENT_USER,
            r"SOFTWARE\Microsoft\Windows\CurrentVersion\Run",
            "HKCU\\SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Run",
        ),
        (
            EntryLocationType::RegistryHklm,
            HKEY_LOCAL_MACHINE,
            r"SOFTWARE\Microsoft\Windows\CurrentVersion\Run",
            "HKLM\\SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Run",
        ),
        (
            EntryLocationType::RegistryHkcu,
            HKEY_CURRENT_USER,
            r"SOFTWARE\Microsoft\Windows\CurrentVersion\RunOnce",
            "HKCU\\SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\RunOnce",
        ),
        (
            EntryLocationType::RegistryHklm,
            HKEY_LOCAL_MACHINE,
            r"SOFTWARE\Microsoft\Windows\CurrentVersion\RunOnce",
            "HKLM\\SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\RunOnce",
        ),
        (
            EntryLocationType::RegistryHklm,
            HKEY_LOCAL_MACHINE,
            r"SOFTWARE\Wow6432Node\Microsoft\Windows\CurrentVersion\Run",
            "HKLM\\SOFTWARE\\Wow6432Node\\Microsoft\\Windows\\CurrentVersion\\Run",
        ),
        (
            EntryLocationType::RegistryHklm,
            HKEY_LOCAL_MACHINE,
            r"SOFTWARE\Wow6432Node\Microsoft\Windows\CurrentVersion\RunOnce",
            "HKLM\\SOFTWARE\\Wow6432Node\\Microsoft\\Windows\\CurrentVersion\\RunOnce",
        ),
    ];

    for (loc_type, root, subkey_rel, disp_label) in reg_targets {
        let items = load_reg_run_items(loc_type, root, subkey_rel, disp_label);
        if !items.is_empty() {
            groups.push(AutorunGroup {
                location: disp_label.to_string(),
                items,
            });
        }
    }

    // 2. SafeBoot AlternateShell
    {
        let items = load_safeboot_alternateshell();
        if !items.is_empty() {
            groups.push(AutorunGroup {
                location: "HKLM\\SYSTEM\\CurrentControlSet\\Control\\SafeBoot\\AlternateShell".to_string(),
                items,
            });
        }
    }

    // 3. Active Setup: Installed Components (Native & Wow6432Node)
    let active_setup_targets: [(HKEY, &str, &str); 2] = [
        (
            HKEY_LOCAL_MACHINE,
            r"SOFTWARE\Microsoft\Active Setup\Installed Components",
            "HKLM\\SOFTWARE\\Microsoft\\Active Setup\\Installed Components",
        ),
        (
            HKEY_LOCAL_MACHINE,
            r"SOFTWARE\Wow6432Node\Microsoft\Active Setup\Installed Components",
            "HKLM\\SOFTWARE\\Wow6432Node\\Microsoft\\Active Setup\\Installed Components",
        ),
    ];
    for (root, subkey_rel, disp_label) in active_setup_targets {
        let items = load_active_setup_items(root, subkey_rel, disp_label);
        if !items.is_empty() {
            groups.push(AutorunGroup {
                location: disp_label.to_string(),
                items,
            });
        }
    }

    // 4. Winlogon: Shell and Userinit
    {
        let items = load_winlogon_items();
        if !items.is_empty() {
            groups.push(AutorunGroup {
                location: "HKLM\\SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion\\Winlogon".to_string(),
                items,
            });
        }
    }

    // 5. User and Common Startup Folders
    let mut startup_folders = Vec::new();
    if let Ok(appdata) = std::env::var("APPDATA") {
        let user_start = PathBuf::from(appdata)
            .join(r"Microsoft\Windows\Start Menu\Programs\Startup");
        if user_start.exists() {
            startup_folders.push(user_start);
        }
    }
    if let Ok(progdata) = std::env::var("ProgramData") {
        let common_start = PathBuf::from(progdata)
            .join(r"Microsoft\Windows\Start Menu\Programs\Startup");
        if common_start.exists() {
            startup_folders.push(common_start);
        }
    }

    for folder in startup_folders {
        let folder_str = folder.to_string_lossy().to_string();
        let items = load_startup_folder_items(&folder);
        if !items.is_empty() {
            groups.push(AutorunGroup {
                location: folder_str,
                items,
            });
        }
    }

    groups
}

fn load_reg_run_items(
    loc_type: EntryLocationType,
    root: HKEY,
    subkey_rel: &str,
    disp_label: &str,
) -> Vec<AutorunItem> {
    let mut items = Vec::new();
    let base_hive = RegKey::predef(root);

    // Active enabled entries
    if let Ok(key) = base_hive.open_subkey_with_flags(subkey_rel, KEY_READ) {
        for (name, val) in key.enum_values().flatten() {
            let raw_cmd = val.to_string();
            let (image_path, desc, pub_str, is_verified, missing, size_str, ver, time_str) =
                inspect_file(&raw_cmd, &name);

            items.push(AutorunItem {
                id: format!("{disp_label}::{name}"),
                entry_name: name.clone(),
                description: desc,
                publisher: pub_str,
                is_verified,
                image_path,
                raw_command: raw_cmd,
                file_missing: missing,
                file_size_str: size_str,
                file_version: ver,
                timestamp_str: time_str,
                enabled: true,
                location_type: loc_type,
                location_path: disp_label.to_string(),
                registry_value_name: name,
            });
        }
    }

    // Disabled entries under AutorunsDisabled subkey
    let dis_sub = format!("{subkey_rel}\\AutorunsDisabled");
    if let Ok(dis_key) = base_hive.open_subkey_with_flags(&dis_sub, KEY_READ) {
        for (name, val) in dis_key.enum_values().flatten() {
            let raw_cmd = val.to_string();
            let (image_path, desc, pub_str, is_verified, missing, size_str, ver, time_str) =
                inspect_file(&raw_cmd, &name);

            items.push(AutorunItem {
                id: format!("{disp_label}::DISABLED::{name}"),
                entry_name: name.clone(),
                description: desc,
                publisher: pub_str,
                is_verified,
                image_path,
                raw_command: raw_cmd,
                file_missing: missing,
                file_size_str: size_str,
                file_version: ver,
                timestamp_str: time_str,
                enabled: false,
                location_type: loc_type,
                location_path: disp_label.to_string(),
                registry_value_name: name,
            });
        }
    }

    items.sort_by(|a, b| native::cmp_ignore_ascii_case(&a.entry_name, &b.entry_name));
    items
}

fn load_safeboot_alternateshell() -> Vec<AutorunItem> {
    let mut items = Vec::new();
    let hklm = RegKey::predef(HKEY_LOCAL_MACHINE);
    if let Ok(k) = hklm.open_subkey_with_flags(r"SYSTEM\CurrentControlSet\Control\SafeBoot", KEY_READ)
        && let Ok(alt) = k.get_value::<String, _>("AlternateShell")
    {
        let (image_path, desc, pub_str, is_verified, missing, size_str, ver, time_str) =
            inspect_file(&alt, "cmd.exe");
        items.push(AutorunItem {
            id: "SafeBoot::AlternateShell".into(),
            entry_name: alt.clone(),
            description: desc,
            publisher: pub_str,
            is_verified,
            image_path,
            raw_command: alt,
            file_missing: missing,
            file_size_str: size_str,
            file_version: ver,
            timestamp_str: time_str,
            enabled: true,
            location_type: EntryLocationType::RegistryHklm,
            location_path: "HKLM\\SYSTEM\\CurrentControlSet\\Control\\SafeBoot\\AlternateShell".into(),
            registry_value_name: "AlternateShell".into(),
        });
    }
    items
}

fn load_active_setup_items(root: HKEY, subkey_rel: &str, disp_label: &str) -> Vec<AutorunItem> {
    let mut items = Vec::new();
    let base_hive = RegKey::predef(root);
    if let Ok(parent_key) = base_hive.open_subkey_with_flags(subkey_rel, KEY_READ) {
        for sub_name in parent_key.enum_keys().flatten() {
            if let Ok(child) = parent_key.open_subkey_with_flags(&sub_name, KEY_READ)
                && let Ok(stub_path) = child.get_value::<String, _>("StubPath")
            {
                if stub_path.trim().is_empty() {
                    continue;
                }
                let def_name: String = child.get_value("").unwrap_or_else(|_| {
                    child.get_value("ComponentID").unwrap_or_else(|_| sub_name.clone())
                });
                let clean_name = if def_name.trim().is_empty() {
                    sub_name.clone()
                } else {
                    def_name
                };

                let (image_path, desc, pub_str, is_verified, missing, size_str, ver, time_str) =
                    inspect_file(&stub_path, &clean_name);

                items.push(AutorunItem {
                    id: format!("{disp_label}::{sub_name}"),
                    entry_name: clean_name,
                    description: desc,
                    publisher: pub_str,
                    is_verified,
                    image_path,
                    raw_command: stub_path,
                    file_missing: missing,
                    file_size_str: size_str,
                    file_version: ver,
                    timestamp_str: time_str,
                    enabled: true,
                    location_type: EntryLocationType::RegistryHklm,
                    location_path: disp_label.to_string(),
                    registry_value_name: sub_name,
                });
            }
        }
    }
    items.sort_by(|a, b| native::cmp_ignore_ascii_case(&a.entry_name, &b.entry_name));
    items
}

fn load_winlogon_items() -> Vec<AutorunItem> {
    let mut items = Vec::new();
    let hklm = RegKey::predef(HKEY_LOCAL_MACHINE);
    if let Ok(key) = hklm.open_subkey_with_flags(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\Winlogon", KEY_READ) {
        for val_name in ["Shell", "Userinit", "Taskman", "AppSetup"] {
            if let Ok(cmd) = key.get_value::<String, _>(val_name) {
                if cmd.trim().is_empty() {
                    continue;
                }
                let (image_path, desc, pub_str, is_verified, missing, size_str, ver, time_str) =
                    inspect_file(&cmd, val_name);
                items.push(AutorunItem {
                    id: format!("Winlogon::{val_name}"),
                    entry_name: val_name.to_string(),
                    description: desc,
                    publisher: pub_str,
                    is_verified,
                    image_path,
                    raw_command: cmd,
                    file_missing: missing,
                    file_size_str: size_str,
                    file_version: ver,
                    timestamp_str: time_str,
                    enabled: true,
                    location_type: EntryLocationType::RegistryHklm,
                    location_path: "HKLM\\SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion\\Winlogon".into(),
                    registry_value_name: val_name.to_string(),
                });
            }
        }
    }
    items
}

fn load_startup_folder_items(folder: &Path) -> Vec<AutorunItem> {
    let mut items = Vec::new();
    let folder_str = folder.to_string_lossy().to_string();

    let scan_dir = |dir: &Path, is_enabled: bool, out: &mut Vec<AutorunItem>| {
        let Ok(rd) = std::fs::read_dir(dir) else { return };
        for entry in rd.flatten() {
            let p = entry.path();
            if p.is_file() {
                let fname = entry.file_name().to_string_lossy().to_string();
                if fname.eq_ignore_ascii_case("desktop.ini") {
                    continue;
                }
                let full_path_str = p.to_string_lossy().to_string();
                let (image_path, desc, pub_str, is_verified, missing, size_str, ver, time_str) =
                    inspect_file(&full_path_str, &fname);

                out.push(AutorunItem {
                    id: format!("{folder_str}::{fname}"),
                    entry_name: fname.clone(),
                    description: desc,
                    publisher: pub_str,
                    is_verified,
                    image_path: if image_path.is_empty() { full_path_str.clone() } else { image_path },
                    raw_command: full_path_str,
                    file_missing: missing,
                    file_size_str: size_str,
                    file_version: ver,
                    timestamp_str: time_str,
                    enabled: is_enabled,
                    location_type: EntryLocationType::StartupFolder,
                    location_path: folder_str.clone(),
                    registry_value_name: fname,
                });
            }
        }
    };

    scan_dir(folder, true, &mut items);
    let dis_dir = folder.join("AutorunsDisabled");
    if dis_dir.exists() {
        scan_dir(&dis_dir, false, &mut items);
    }

    items.sort_by(|a, b| native::cmp_ignore_ascii_case(&a.entry_name, &b.entry_name));
    items
}

// ============================================================================
// SCHEDULED TASKS LOADER (from C:\Windows\System32\Tasks)
// ============================================================================

fn load_scheduled_tasks() -> Vec<AutorunItem> {
    let mut items = Vec::new();
    let root = Path::new(r"C:\Windows\System32\Tasks");
    if root.exists() {
        scan_task_dir_recursive(root, "", &mut items);
    }
    items.sort_by(|a, b| native::cmp_ignore_ascii_case(&a.entry_name, &b.entry_name));
    items
}

fn scan_task_dir_recursive(dir: &Path, rel_prefix: &str, out: &mut Vec<AutorunItem>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let p = entry.path();
        let fname = entry.file_name().to_string_lossy().to_string();
        if p.is_dir() {
            let next_prefix = format!(r"{rel_prefix}\{fname}");
            scan_task_dir_recursive(&p, &next_prefix, out);
        } else if p.is_file() {
            let task_name = format!(r"{rel_prefix}\{fname}");
            if let Some(item) = parse_task_xml_file(&p, &task_name) {
                out.push(item);
            }
        }
    }
}

fn parse_task_xml_file(path: &Path, task_name: &str) -> Option<AutorunItem> {
    let bytes = std::fs::read(path).ok()?;
    let xml_str = if bytes.len() >= 2 && bytes[0] == 0xFF && bytes[1] == 0xFE {
        // UTF-16LE with BOM
        let u16s: Vec<u16> = bytes[2..]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|&c| u16::from_le_bytes(c))
            .collect();
        String::from_utf16_lossy(&u16s)
    } else if bytes.len() >= 2 && bytes[1] == 0x00 {
        // UTF-16LE without BOM
        let u16s: Vec<u16> = bytes
            .as_chunks::<2>()
            .0
            .iter()
            .map(|&c| u16::from_le_bytes(c))
            .collect();
        String::from_utf16_lossy(&u16s)
    } else {
        String::from_utf8_lossy(&bytes).to_string()
    };

    // Extract Description
    let desc = extract_tag_value(&xml_str, "Description")
        .or_else(|| extract_tag_value(&xml_str, "Author"))
        .unwrap_or_default();

    // Extract Command
    let command = extract_tag_value(&xml_str, "Command").unwrap_or_default();
    let arguments = extract_tag_value(&xml_str, "Arguments").unwrap_or_default();
    let raw_cmd = if arguments.is_empty() {
        command.clone()
    } else {
        format!("{command} {arguments}")
    };

    // Extract Enabled
    let enabled = if let Some(en_str) = extract_tag_value(&xml_str, "Enabled") {
        !en_str.trim().eq_ignore_ascii_case("false")
    } else {
        true
    };

    let (image_path, pe_desc, pub_str, is_verified, missing, size_str, ver, time_str) =
        inspect_file(&raw_cmd, task_name);

    let final_desc = if !desc.trim().is_empty() {
        desc
    } else {
        pe_desc
    };

    Some(AutorunItem {
        id: format!("Task::{task_name}"),
        entry_name: task_name.to_string(),
        description: final_desc,
        publisher: pub_str,
        is_verified,
        image_path,
        raw_command: raw_cmd,
        file_missing: missing,
        file_size_str: size_str,
        file_version: ver,
        timestamp_str: time_str,
        enabled,
        location_type: EntryLocationType::ScheduledTask,
        location_path: "Agendador de Tarefas".into(),
        registry_value_name: task_name.to_string(),
    })
}

fn extract_tag_value(xml: &str, tag: &str) -> Option<String> {
    let open_tag = format!("<{tag}>");
    let close_tag = format!("</{tag}>");
    let start_idx = xml.find(&open_tag)?;
    let val_start = start_idx + open_tag.len();
    let end_idx = xml[val_start..].find(&close_tag)?;
    let raw_val = &xml[val_start..val_start + end_idx];
    Some(raw_val.trim().to_string())
}
