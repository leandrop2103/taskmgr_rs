//! Native Win32 Single Instance guard and System Tray icon with live CPU/RAM mini-bars.
//! Uses `CreateMutexW`, `Shell_NotifyIconW`, `TrackPopupMenu`, and GDI `CreateIconIndirect`
//! with zero external crate dependencies.

use std::ffi::c_void;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use windows::Win32::Foundation::{
    CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE, HINSTANCE, HWND, LPARAM, LRESULT,
    POINT, WPARAM,
};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateBitmap, CreateDIBSection, DIB_RGB_COLORS,
    DeleteObject, GetDC, HGDIOBJ, ReleaseDC,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::Shell::{
    NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_TIP, NIIF_WARNING, NIM_ADD, NIM_DELETE, NIM_MODIFY,
    NOTIFYICONDATAW, Shell_NotifyIconW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreateIconIndirect, CreatePopupMenu, CreateWindowExW, DefWindowProcW,
    DestroyIcon, DestroyMenu, DestroyWindow, DispatchMessageW, FindWindowW, GetCursorPos,
    GetMessageW, HICON, ICONINFO, MF_SEPARATOR, MF_STRING, MSG, PostMessageW, PostQuitMessage,
    RegisterClassW, SW_RESTORE, SW_SHOW, SetForegroundWindow, ShowWindow, TPM_BOTTOMALIGN,
    TPM_LEFTALIGN, TPM_RETURNCMD, TrackPopupMenu, TranslateMessage, WM_APP, WM_DESTROY,
    WM_LBUTTONDBLCLK, WM_LBUTTONUP, WM_RBUTTONUP, WNDCLASSW,
};
use windows::core::{PCWSTR, w};

// ---------------------------------------------------------------------------
// 1. Single Instance Guard
// ---------------------------------------------------------------------------

pub struct SingleInstanceGuard {
    handle: HANDLE,
}

impl SingleInstanceGuard {
    /// Attempts to acquire the named mutex. Returns `Some(guard)` if this is the primary
    /// instance, or `None` if another instance is already running (and brings it to front).
    pub fn acquire() -> Option<Self> {
        unsafe {
            let Ok(h) = CreateMutexW(None, false, w!("Local\\TaskMgrRs_SingleInstance_Mutex"))
            else {
                return Some(Self {
                    handle: HANDLE::default(),
                });
            };
            if GetLastError() == ERROR_ALREADY_EXISTS {
                let _ = CloseHandle(h);
                focus_existing_window();
                return None;
            }
            Some(Self { handle: h })
        }
    }
}

impl Drop for SingleInstanceGuard {
    fn drop(&mut self) {
        if !self.handle.is_invalid() && !self.handle.0.is_null() {
            unsafe {
                let _ = CloseHandle(self.handle);
            }
        }
    }
}

/// Attempts to locate and restore an existing TaskMgr Rs window.
pub fn focus_existing_window() {
    let titles = [
        "Gerenciador de Tarefas",
        "Task Manager",
        "Administrador de tareas",
    ];
    unsafe {
        for base in titles {
            let title = format!("{base} v{}", crate::updater::APP_VERSION);
            let wide: Vec<u16> = title.encode_utf16().chain(std::iter::once(0)).collect();
            if let Ok(hwnd) = FindWindowW(PCWSTR::null(), PCWSTR(wide.as_ptr()))
                && !hwnd.0.is_null()
            {
                let _ = ShowWindow(hwnd, SW_SHOW);
                let _ = ShowWindow(hwnd, SW_RESTORE);
                let _ = SetForegroundWindow(hwnd);
                return;
            }
        }
    }
}

// ---------------------------------------------------------------------------
// 2. Startup with Windows (HKCU\...\Run)
// ---------------------------------------------------------------------------

const RUN_SUBKEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const RUN_VALUE_NAME: &str = "TaskMgrRs";

pub fn is_autostart_enabled() -> bool {
    let hkcu = winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER);
    hkcu.open_subkey(RUN_SUBKEY)
        .ok()
        .and_then(|k| k.get_value::<String, _>(RUN_VALUE_NAME).ok())
        .map(|v| !v.trim().is_empty())
        .unwrap_or(false)
}

pub fn set_autostart_enabled(enable: bool, start_minimized: bool) -> Result<(), String> {
    let hkcu = winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER);
    let (key, _) = hkcu
        .create_subkey(RUN_SUBKEY)
        .map_err(|e| e.to_string())?;
    if enable {
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let val = if start_minimized {
            format!("\"{}\" --minimized", exe.display())
        } else {
            format!("\"{}\"", exe.display())
        };
        key.set_value(RUN_VALUE_NAME, &val)
            .map_err(|e| e.to_string())
    } else {
        let _ = key.delete_value(RUN_VALUE_NAME);
        Ok(())
    }
}

// ---------------------------------------------------------------------------
// 3. System Tray Icon with Dynamic CPU/RAM Mini-Bars
// ---------------------------------------------------------------------------

const WM_TRAYICON: u32 = WM_APP + 1;
const WM_TRAY_UPDATE: u32 = WM_APP + 2;
const WM_TRAY_SHUTDOWN: u32 = WM_APP + 3;
const WM_TRAY_NOTIFY: u32 = WM_APP + 4;

static TRAY_NOTIFY_BUF: OnceLock<std::sync::Mutex<Option<(String, String)>>> = OnceLock::new();

const CMD_SHOW: usize = 1001;
const CMD_MINI: usize = 1002;
const CMD_TRIM_RAM: usize = 1003;
const CMD_TOGGLE_PB: usize = 1004;
const CMD_QUIT: usize = 1005;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrayAction {
    ShowWindow,
    ToggleMini,
    TrimRam,
    ToggleProBalance,
    Quit,
}

static TRAY_SENDER: OnceLock<std::sync::Mutex<Option<Sender<TrayAction>>>> = OnceLock::new();
static TRAY_HWND: AtomicUsize = AtomicUsize::new(0);
// Packed: high 16 bits = cpu% (0..=100), low 16 bits = ram% (0..=100)
static TRAY_METRICS: AtomicU32 = AtomicU32::new(0);

pub struct TrayManager {
    rx: Receiver<TrayAction>,
    last_packed: u32,
}

impl TrayManager {
    pub fn start() -> Self {
        let (tx, rx) = mpsc::channel();
        let slot = TRAY_SENDER.get_or_init(|| std::sync::Mutex::new(None));
        if let Ok(mut guard) = slot.lock() {
            *guard = Some(tx);
        }

        std::thread::Builder::new()
            .name("taskmgr-tray".into())
            .spawn(run_tray_loop)
            .ok();

        Self {
            rx,
            last_packed: u32::MAX,
        }
    }

    /// Updates the dynamic tray icon and tooltip with current CPU and RAM percentages.
    pub fn update_metrics(&mut self, cpu_pct: f32, ram_pct: f32) {
        let cpu = cpu_pct.round().clamp(0.0, 100.0) as u32;
        let ram = ram_pct.round().clamp(0.0, 100.0) as u32;
        let packed = (cpu << 16) | ram;
        if packed == self.last_packed {
            return;
        }
        self.last_packed = packed;
        TRAY_METRICS.store(packed, Ordering::Release);
        let hwnd_raw = TRAY_HWND.load(Ordering::Acquire);
        if hwnd_raw != 0 {
            unsafe {
                let _ = PostMessageW(
                    Some(HWND(hwnd_raw as *mut c_void)),
                    WM_TRAY_UPDATE,
                    WPARAM(0),
                    LPARAM(0),
                );
            }
        }
    }

    pub fn poll_action(&self) -> Option<TrayAction> {
        self.rx.try_recv().ok()
    }

    /// Shows a native Windows tray balloon/toast notification (`NIF_INFO`).
    pub fn notify(&self, title: &str, message: &str) {
        let slot = TRAY_NOTIFY_BUF.get_or_init(|| std::sync::Mutex::new(None));
        if let Ok(mut g) = slot.lock() {
            *g = Some((title.to_string(), message.to_string()));
        }
        let hwnd_raw = TRAY_HWND.load(Ordering::Acquire);
        if hwnd_raw != 0 {
            unsafe {
                let _ = PostMessageW(
                    Some(HWND(hwnd_raw as *mut c_void)),
                    WM_TRAY_NOTIFY,
                    WPARAM(0),
                    LPARAM(0),
                );
            }
        }
    }

    pub fn shutdown(&self) {
        let hwnd_raw = TRAY_HWND.swap(0, Ordering::AcqRel);
        if hwnd_raw != 0 {
            unsafe {
                let _ = PostMessageW(
                    Some(HWND(hwnd_raw as *mut c_void)),
                    WM_TRAY_SHUTDOWN,
                    WPARAM(0),
                    LPARAM(0),
                );
            }
        }
    }
}

impl Drop for TrayManager {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn send_tray_action(act: TrayAction) {
    if let Some(slot) = TRAY_SENDER.get()
        && let Ok(guard) = slot.lock()
        && let Some(tx) = guard.as_ref()
    {
        let _ = tx.send(act);
    }
}

/// Creates a 16x16 dynamic Win32 HICON with two vertical live bars:
/// Left bar = CPU (cyan/amber/red), Right bar = RAM (purple/magenta/red).
unsafe fn create_dynamic_icon(cpu_pct: u32, ram_pct: u32) -> HICON {
    let w = 16i32;
    let h = 16i32;

    let bmi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w,
            biHeight: -h, // top-down DIB
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };

    let hdc = unsafe { GetDC(None) };
    let mut bits_ptr: *mut c_void = std::ptr::null_mut();
    let Ok(hbm_color) =
        (unsafe { CreateDIBSection(Some(hdc), &bmi, DIB_RGB_COLORS, &mut bits_ptr, None, 0) })
    else {
        unsafe { ReleaseDC(None, hdc) };
        return HICON::default();
    };
    unsafe { ReleaseDC(None, hdc) };

    if !bits_ptr.is_null() {
        let pixels = unsafe { std::slice::from_raw_parts_mut(bits_ptr as *mut u32, (w * h) as usize) };
        let bg = 0xFF1F_1F1Fu32; // ARGB dark surface
        let border = 0xFF45_4545u32;

        let cpu_color = if cpu_pct >= 85 {
            0xFFFF_5252u32
        } else if cpu_pct >= 60 {
            0xFFFF_C107u32
        } else {
            0xFF17_A5D6u32
        };
        let ram_color = if ram_pct >= 88 {
            0xFFFF_5252u32
        } else if ram_pct >= 70 {
            0xFFE0_40FBu32
        } else {
            0xFF9C_27B0u32
        };

        let cpu_rows = ((cpu_pct * 12) / 100).min(12) as i32;
        let ram_rows = ((ram_pct * 12) / 100).min(12) as i32;

        for y in 0..h {
            for x in 0..w {
                let idx = (y * w + x) as usize;
                let is_edge = x == 0 || y == 0 || x == w - 1 || y == h - 1;
                if is_edge {
                    pixels[idx] = border;
                } else {
                    let from_bottom = (h - 2) - y; // 0..13
                    let px = if (2..=6).contains(&x) && from_bottom < cpu_rows {
                        cpu_color
                    } else if (9..=13).contains(&x) && from_bottom < ram_rows {
                        ram_color
                    } else {
                        bg
                    };
                    pixels[idx] = px;
                }
            }
        }
    }

    let mask_bytes = [0u8; 32]; // 16x16 1bpp all-zero = fully opaque
    let hbm_mask = unsafe { CreateBitmap(w, h, 1, 1, Some(mask_bytes.as_ptr() as *const c_void)) };

    let icon_info = ICONINFO {
        fIcon: true.into(),
        xHotspot: 0,
        yHotspot: 0,
        hbmMask: hbm_mask,
        hbmColor: hbm_color,
    };
    let hicon = unsafe { CreateIconIndirect(&icon_info).unwrap_or_default() };
    unsafe {
        let _ = DeleteObject(HGDIOBJ(hbm_color.0));
        let _ = DeleteObject(HGDIOBJ(hbm_mask.0));
    }
    hicon
}

fn fill_tip(buf: &mut [u16; 128], text: &str) {
    buf.fill(0);
    for (i, ch) in text.encode_utf16().take(127).enumerate() {
        buf[i] = ch;
    }
}

unsafe fn show_context_menu(hwnd: HWND) {
    let Ok(hmenu) = (unsafe { CreatePopupMenu() }) else {
        return;
    };
    let items: [(usize, &str); 5] = [
        (CMD_SHOW, crate::i18n::tr3("Abrir TaskMgr Rs", "Open TaskMgr Rs", "Abrir TaskMgr Rs")),
        (CMD_MINI, crate::i18n::tr3("Alternar Mini-Monitor", "Toggle Mini-Monitor", "Alternar Mini-Monitor")),
        (CMD_TRIM_RAM, crate::i18n::tr3("Limpar Memória RAM Agora", "Clean RAM Memory Now", "Limpiar Memoria RAM Ahora")),
        (CMD_TOGGLE_PB, crate::i18n::tr3("Ativar / Pausar ProBalance", "Toggle ProBalance", "Activar / Pausar ProBalance")),
        (CMD_QUIT, crate::i18n::tr3("Sair", "Exit", "Salir")),
    ];

    unsafe {
        for (idx, (id, label)) in items.iter().enumerate() {
            if idx == 4 {
                let _ = AppendMenuW(hmenu, MF_SEPARATOR, 0, PCWSTR::null());
            }
            let wide: Vec<u16> = label.encode_utf16().chain(std::iter::once(0)).collect();
            let _ = AppendMenuW(hmenu, MF_STRING, *id, PCWSTR(wide.as_ptr()));
        }

        let mut pt = POINT::default();
        let _ = GetCursorPos(&mut pt);
        let _ = SetForegroundWindow(hwnd);
        let cmd = TrackPopupMenu(
            hmenu,
            TPM_LEFTALIGN | TPM_BOTTOMALIGN | TPM_RETURNCMD,
            pt.x,
            pt.y,
            None,
            hwnd,
            None,
        );
        let _ = DestroyMenu(hmenu);

        match cmd.0 as usize {
            CMD_SHOW => send_tray_action(TrayAction::ShowWindow),
            CMD_MINI => send_tray_action(TrayAction::ToggleMini),
            CMD_TRIM_RAM => send_tray_action(TrayAction::TrimRam),
            CMD_TOGGLE_PB => send_tray_action(TrayAction::ToggleProBalance),
            CMD_QUIT => send_tray_action(TrayAction::Quit),
            _ => {}
        }
    }
}

static CURRENT_HICON: AtomicUsize = AtomicUsize::new(0);

unsafe extern "system" fn tray_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_TRAYICON => {
            let ev = (lparam.0 & 0xFFFF) as u32;
            match ev {
                WM_LBUTTONUP | WM_LBUTTONDBLCLK => {
                    send_tray_action(TrayAction::ShowWindow);
                }
                WM_RBUTTONUP => unsafe {
                    show_context_menu(hwnd);
                },
                _ => {}
            }
            LRESULT(0)
        }
        WM_TRAY_UPDATE => unsafe {
            let packed = TRAY_METRICS.load(Ordering::Acquire);
            let cpu = (packed >> 16) & 0xFFFF;
            let ram = packed & 0xFFFF;
            let new_icon = create_dynamic_icon(cpu, ram);
            if !new_icon.0.is_null() {
                let mut nid = NOTIFYICONDATAW {
                    cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
                    hWnd: hwnd,
                    uID: 1,
                    uFlags: NIF_ICON | NIF_TIP,
                    hIcon: new_icon,
                    ..Default::default()
                };
                fill_tip(
                    &mut nid.szTip,
                    &format!("TaskMgr Rs — CPU: {cpu}% | RAM: {ram}%"),
                );
                let _ = Shell_NotifyIconW(NIM_MODIFY, &nid);
                let old = CURRENT_HICON.swap(new_icon.0 as usize, Ordering::AcqRel);
                if old != 0 {
                    let _ = DestroyIcon(HICON(old as *mut c_void));
                }
            }
            LRESULT(0)
        },
        WM_TRAY_NOTIFY => unsafe {
            if let Some(slot) = TRAY_NOTIFY_BUF.get()
                && let Ok(mut g) = slot.lock()
                && let Some((title, body)) = g.take()
            {
                let mut nid = NOTIFYICONDATAW {
                    cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
                    hWnd: hwnd,
                    uID: 1,
                    uFlags: NIF_INFO,
                    dwInfoFlags: NIIF_WARNING,
                    ..Default::default()
                };
                for (i, ch) in title.encode_utf16().take(63).enumerate() {
                    nid.szInfoTitle[i] = ch;
                }
                for (i, ch) in body.encode_utf16().take(255).enumerate() {
                    nid.szInfo[i] = ch;
                }
                let _ = Shell_NotifyIconW(NIM_MODIFY, &nid);
            }
            LRESULT(0)
        },
        WM_TRAY_SHUTDOWN => unsafe {
            let nid = NOTIFYICONDATAW {
                cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
                hWnd: hwnd,
                uID: 1,
                ..Default::default()
            };
            let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
            let old = CURRENT_HICON.swap(0, Ordering::AcqRel);
            if old != 0 {
                let _ = DestroyIcon(HICON(old as *mut c_void));
            }
            let _ = DestroyWindow(hwnd);
            LRESULT(0)
        },
        WM_DESTROY => unsafe {
            PostQuitMessage(0);
            LRESULT(0)
        },
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

fn run_tray_loop() {
    unsafe {
        let hinst: HINSTANCE = GetModuleHandleW(None).unwrap_or_default().into();
        let class_name = w!("TaskMgrRsTrayClass");
        let wc = WNDCLASSW {
            lpfnWndProc: Some(tray_wnd_proc),
            hInstance: hinst,
            lpszClassName: class_name,
            ..Default::default()
        };
        let _ = RegisterClassW(&wc);

        let Ok(hwnd) = CreateWindowExW(
            Default::default(),
            class_name,
            w!("TaskMgrRsTray"),
            Default::default(),
            0,
            0,
            0,
            0,
            None,
            None,
            Some(hinst),
            None,
        ) else {
            return;
        };

        TRAY_HWND.store(hwnd.0 as usize, Ordering::Release);

        let initial_icon = create_dynamic_icon(0, 0);
        CURRENT_HICON.store(initial_icon.0 as usize, Ordering::Release);
        let mut nid = NOTIFYICONDATAW {
            cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: hwnd,
            uID: 1,
            uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP,
            uCallbackMessage: WM_TRAYICON,
            hIcon: initial_icon,
            ..Default::default()
        };
        fill_tip(&mut nid.szTip, "TaskMgr Rs");
        let _ = Shell_NotifyIconW(NIM_ADD, &nid);

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}
