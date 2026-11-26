//! Hardware Health & Maintenance module:
//! 1. SSD/HDD S.M.A.R.T. health, temperature, wear level, power-on hours & errors (CIM/Storage)
//! 2. Battery health (Design vs Full Charged capacity %) & AC/DC status
//! 3. Quick Windows Power Plan switcher (Power Saver / Balanced / High Performance) via `powrprof.dll`
//! 4. Safe Temporary Files & Cache Cleaner (%TEMP%, Windows\Temp, Update Cache, Minidumps, Recycle Bin)

use crate::i18n;
use crate::theme::{self, BtnKind};
use eframe::egui::{self, Color32, FontId, Stroke};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

// ---------------------------------------------------------------------------
// 1. Windows Power Plans (powrprof.dll)
// ---------------------------------------------------------------------------

#[repr(C)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct WinGuid {
    data1: u32,
    data2: u16,
    data3: u16,
    data4: [u8; 8],
}

const GUID_POWER_SAVER: WinGuid = WinGuid {
    data1: 0xa1841308,
    data2: 0x3541,
    data3: 0x4fab,
    data4: [0xbc, 0x81, 0xf7, 0x15, 0x56, 0xf2, 0x0b, 0x4a],
};
const GUID_BALANCED: WinGuid = WinGuid {
    data1: 0x381b4222,
    data2: 0xf694,
    data3: 0x41f0,
    data4: [0x96, 0x85, 0xff, 0x5b, 0xb2, 0x60, 0xdf, 0x2e],
};
const GUID_HIGH_PERF: WinGuid = WinGuid {
    data1: 0x8c5e7fda,
    data2: 0xe8bf,
    data3: 0x4a96,
    data4: [0x9a, 0x85, 0xa6, 0xe2, 0x3a, 0x8c, 0x63, 0x5c],
};

#[link(name = "powrprof")]
unsafe extern "system" {
    fn PowerGetActiveScheme(
        user_root_power_key: *mut std::ffi::c_void,
        active_policy_guid: *mut *mut WinGuid,
    ) -> u32;
    fn PowerSetActiveScheme(
        user_root_power_key: *mut std::ffi::c_void,
        scheme_guid: *const WinGuid,
    ) -> u32;
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PowerPlanKind {
    PowerSaver,
    Balanced,
    HighPerformance,
    Custom,
}

pub fn get_active_power_plan() -> PowerPlanKind {
    unsafe {
        let mut ptr: *mut WinGuid = std::ptr::null_mut();
        if PowerGetActiveScheme(std::ptr::null_mut(), &mut ptr) == 0 && !ptr.is_null() {
            let g = *ptr;
            let _ = windows::Win32::Foundation::LocalFree(Some(
                windows::Win32::Foundation::HLOCAL(ptr as *mut std::ffi::c_void),
            ));
            if g == GUID_POWER_SAVER {
                return PowerPlanKind::PowerSaver;
            }
            if g == GUID_BALANCED {
                return PowerPlanKind::Balanced;
            }
            if g == GUID_HIGH_PERF {
                return PowerPlanKind::HighPerformance;
            }
        }
    }
    PowerPlanKind::Custom
}

pub fn set_active_power_plan(kind: PowerPlanKind) -> Result<(), String> {
    let guid = match kind {
        PowerPlanKind::PowerSaver => &GUID_POWER_SAVER,
        PowerPlanKind::Balanced => &GUID_BALANCED,
        PowerPlanKind::HighPerformance => &GUID_HIGH_PERF,
        PowerPlanKind::Custom => return Ok(()),
    };
    let rc = unsafe { PowerSetActiveScheme(std::ptr::null_mut(), guid) };
    if rc == 0 {
        Ok(())
    } else {
        Err(format!("PowerSetActiveScheme erro {rc}"))
    }
}

// ---------------------------------------------------------------------------
// 2. S.M.A.R.T. Disk & Battery Data Structures
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
pub struct DiskSmartInfo {
    pub friendly_name: String,
    pub media_type: String,
    pub health_status: String,
    pub temp_c: Option<i32>,
    pub wear_pct: Option<u32>,
    pub power_on_hours: Option<u64>,
    pub read_errors: u64,
    pub write_errors: u64,
}

#[derive(Clone, Debug, Default)]
pub struct BatteryInfo {
    pub present: bool,
    pub charge_pct: u32,
    pub on_ac: bool,
    pub design_mwh: u64,
    pub full_charge_mwh: u64,
    pub health_pct: Option<f32>,
}

#[derive(Clone, Debug)]
pub struct CleanTarget {
    pub label_pt: &'static str,
    pub label_en: &'static str,
    pub label_es: &'static str,
    pub paths: Vec<PathBuf>,
    pub is_recycle_bin: bool,
    pub browser_process: Option<&'static str>,
    pub enabled: bool,
    pub bytes: u64,
    pub files: usize,
}

impl CleanTarget {
    pub fn label(&self) -> &'static str {
        i18n::tr3(self.label_pt, self.label_en, self.label_es)
    }
}

#[derive(Clone, Default)]
struct HwSnapshot {
    disks: Vec<DiskSmartInfo>,
    battery: BatteryInfo,
    thermal_c: Option<f32>,
    loading: bool,
    loaded: bool,
}

type TempScanSlot = Arc<Mutex<Option<Vec<(u64, usize)>>>>;
type FolderScanSlot = Arc<Mutex<Option<Vec<(String, PathBuf, u64)>>>>;

pub struct HardwareHealthState {
    shared: Arc<Mutex<HwSnapshot>>,
    pub active_plan: PowerPlanKind,
    pub clean_targets: Vec<CleanTarget>,
    clean_scan_shared: TempScanSlot,
    pub scanning_temp: bool,
    pub last_clean_msg: Option<String>,
    pub browser_notice: Option<String>,
    pub confirm_close_browsers: Option<Vec<(&'static str, String)>>, // (exe_name, label)
    pub folder_scan_root: String,
    pub folder_results: Vec<(String, PathBuf, u64)>,
    folder_scan_shared: FolderScanSlot,
    pub scanning_folders: bool,
    pub initialized: bool,
}

fn chromium_cache_paths(local_app: &Path, rel_user_data: &str) -> Vec<PathBuf> {
    let base = local_app.join(rel_user_data).join("Default");
    vec![
        base.join("Cache").join("Cache_Data"),
        base.join("Cache"),
        base.join("Code Cache"),
        base.join("GPUCache"),
    ]
}

fn firefox_cache_paths(local_app: &Path) -> Vec<PathBuf> {
    let profiles_dir = local_app.join("Mozilla").join("Firefox").join("Profiles");
    let mut out = Vec::new();
    if let Ok(rd) = std::fs::read_dir(&profiles_dir) {
        for entry in rd.flatten() {
            let cache2 = entry.path().join("cache2");
            if cache2.is_dir() {
                out.push(cache2);
            }
        }
    }
    out
}

fn find_pids_by_exe(exe_name: &str) -> Vec<u32> {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
        TH32CS_SNAPPROCESS,
    };

    let mut pids = Vec::new();
    unsafe {
        let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return pids;
        };
        let mut pe = PROCESSENTRY32W {
            dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        if Process32FirstW(snap, &mut pe).is_ok() {
            loop {
                let len = pe
                    .szExeFile
                    .iter()
                    .position(|&c| c == 0)
                    .unwrap_or(pe.szExeFile.len());
                let name = String::from_utf16_lossy(&pe.szExeFile[..len]);
                if name.eq_ignore_ascii_case(exe_name) {
                    pids.push(pe.th32ProcessID);
                }
                if Process32NextW(snap, &mut pe).is_err() {
                    break;
                }
            }
        }
        let _ = CloseHandle(snap);
    }
    pids
}

fn is_browser_running(exe_name: &str) -> bool {
    !find_pids_by_exe(exe_name).is_empty()
}

fn close_browser_processes(exe_name: &str) {
    for pid in find_pids_by_exe(exe_name) {
        let _ = crate::native::kill(pid);
    }
}

impl Default for HardwareHealthState {
    fn default() -> Self {
        let user_temp = std::env::temp_dir();
        let win_dir = std::env::var("WINDIR").unwrap_or_else(|_| r"C:\Windows".to_string());
        let local_app = std::env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(r"C:\Users\Default\AppData\Local"));

        let clean_targets = vec![
            CleanTarget {
                label_pt: "Temporários do Usuário (%TEMP%)",
                label_en: "User Temp Files (%TEMP%)",
                label_es: "Temporales de Usuario (%TEMP%)",
                paths: vec![user_temp],
                is_recycle_bin: false,
                browser_process: None,
                enabled: true,
                bytes: 0,
                files: 0,
            },
            CleanTarget {
                label_pt: "Temporários do Windows (C:\\Windows\\Temp)",
                label_en: "Windows Temp (C:\\Windows\\Temp)",
                label_es: "Temporales de Windows (C:\\Windows\\Temp)",
                paths: vec![PathBuf::from(format!(r"{win_dir}\Temp"))],
                is_recycle_bin: false,
                browser_process: None,
                enabled: true,
                bytes: 0,
                files: 0,
            },
            CleanTarget {
                label_pt: "Arquivos de Otimização de Entrega do Windows (Delivery Optimization)",
                label_en: "Windows Delivery Optimization Files",
                label_es: "Archivos de Optimización de Distribución de Windows",
                paths: vec![
                    PathBuf::from(format!(
                        r"{win_dir}\ServiceProfiles\NetworkService\AppData\Local\Microsoft\Windows\DeliveryOptimization\Cache"
                    )),
                    PathBuf::from(format!(r"{win_dir}\SoftwareDistribution\DeliveryOptimization")),
                ],
                is_recycle_bin: false,
                browser_process: None,
                enabled: false,
                bytes: 0,
                files: 0,
            },
            CleanTarget {
                label_pt: "Cache do Windows Update (SoftwareDistribution\\Download)",
                label_en: "Windows Update Cache (SoftwareDistribution\\Download)",
                label_es: "Caché de Windows Update (SoftwareDistribution\\Download)",
                paths: vec![PathBuf::from(format!(r"{win_dir}\SoftwareDistribution\Download"))],
                is_recycle_bin: false,
                browser_process: None,
                enabled: false,
                bytes: 0,
                files: 0,
            },
            CleanTarget {
                label_pt: "Dumps Antigos de BSOD (C:\\Windows\\Minidump)",
                label_en: "Old BSOD Crash Dumps (C:\\Windows\\Minidump)",
                label_es: "Volcados BSOD Antiguos (C:\\Windows\\Minidump)",
                paths: vec![PathBuf::from(format!(r"{win_dir}\Minidump"))],
                is_recycle_bin: false,
                browser_process: None,
                enabled: false,
                bytes: 0,
                files: 0,
            },
            CleanTarget {
                label_pt: "Esvaziar Lixeira do Windows",
                label_en: "Empty Windows Recycle Bin",
                label_es: "Vaciar Papelera de Reciclaje",
                paths: Vec::new(),
                is_recycle_bin: true,
                browser_process: None,
                enabled: false,
                bytes: 0,
                files: 0,
            },
            // Browser caches
            CleanTarget {
                label_pt: "Cache do Google Chrome",
                label_en: "Google Chrome Cache",
                label_es: "Caché de Google Chrome",
                paths: chromium_cache_paths(&local_app, r"Google\Chrome\User Data"),
                is_recycle_bin: false,
                browser_process: Some("chrome.exe"),
                enabled: false,
                bytes: 0,
                files: 0,
            },
            CleanTarget {
                label_pt: "Cache do Microsoft Edge",
                label_en: "Microsoft Edge Cache",
                label_es: "Caché de Microsoft Edge",
                paths: chromium_cache_paths(&local_app, r"Microsoft\Edge\User Data"),
                is_recycle_bin: false,
                browser_process: Some("msedge.exe"),
                enabled: false,
                bytes: 0,
                files: 0,
            },
            CleanTarget {
                label_pt: "Cache do Mozilla Firefox",
                label_en: "Mozilla Firefox Cache",
                label_es: "Caché de Mozilla Firefox",
                paths: firefox_cache_paths(&local_app),
                is_recycle_bin: false,
                browser_process: Some("firefox.exe"),
                enabled: false,
                bytes: 0,
                files: 0,
            },
            CleanTarget {
                label_pt: "Cache do Brave",
                label_en: "Brave Browser Cache",
                label_es: "Caché de Brave",
                paths: chromium_cache_paths(&local_app, r"BraveSoftware\Brave-Browser\User Data"),
                is_recycle_bin: false,
                browser_process: Some("brave.exe"),
                enabled: false,
                bytes: 0,
                files: 0,
            },
            CleanTarget {
                label_pt: "Cache do Vivaldi",
                label_en: "Vivaldi Browser Cache",
                label_es: "Caché de Vivaldi",
                paths: chromium_cache_paths(&local_app, r"Vivaldi\User Data"),
                is_recycle_bin: false,
                browser_process: Some("vivaldi.exe"),
                enabled: false,
                bytes: 0,
                files: 0,
            },
        ];

        Self {
            shared: Arc::new(Mutex::new(HwSnapshot::default())),
            active_plan: get_active_power_plan(),
            clean_targets,
            clean_scan_shared: Arc::new(Mutex::new(None)),
            scanning_temp: false,
            last_clean_msg: None,
            browser_notice: None,
            confirm_close_browsers: None,
            folder_scan_root: std::env::var("USERPROFILE").unwrap_or_else(|_| r"C:\Users".to_string()),
            folder_results: Vec::new(),
            folder_scan_shared: Arc::new(Mutex::new(None)),
            scanning_folders: false,
            initialized: false,
        }
    }
}

fn dir_size_limited(dir: &Path, depth: usize) -> (u64, usize) {
    if depth > 4 || !dir.is_dir() {
        return (0, 0);
    }
    let mut bytes = 0u64;
    let mut files = 0usize;
    let Ok(rd) = std::fs::read_dir(dir) else {
        return (0, 0);
    };
    for entry in rd.flatten() {
        let p = entry.path();
        if let Ok(meta) = entry.metadata() {
            if meta.is_file() {
                bytes = bytes.saturating_add(meta.len());
                files += 1;
            } else if meta.is_dir() {
                let (b, f) = dir_size_limited(&p, depth + 1);
                bytes = bytes.saturating_add(b);
                files += f;
            }
        }
    }
    (bytes, files)
}

fn clean_dir_safe(dir: &Path) -> (u64, usize) {
    let mut freed = 0u64;
    let mut removed = 0usize;
    let Ok(rd) = std::fs::read_dir(dir) else {
        return (0, 0);
    };
    for entry in rd.flatten() {
        let p = entry.path();
        if let Ok(meta) = entry.metadata() {
            if meta.is_file() {
                let len = meta.len();
                if std::fs::remove_file(&p).is_ok() {
                    freed = freed.saturating_add(len);
                    removed += 1;
                }
            } else if meta.is_dir() {
                let (b, f) = dir_size_limited(&p, 0);
                if std::fs::remove_dir_all(&p).is_ok() {
                    freed = freed.saturating_add(b);
                    removed += f;
                }
            }
        }
    }
    (freed, removed)
}

fn fetch_hw_health_snapshot() -> (Vec<DiskSmartInfo>, BatteryInfo, Option<f32>) {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    let ps = r#"
[Console]::OutputEncoding = [System.Text.Encoding]::UTF8
try {
    Get-PhysicalDisk -ErrorAction SilentlyContinue | ForEach-Object {
        $rel = $_ | Get-StorageReliabilityCounter -ErrorAction SilentlyContinue
        $name = ($_.FriendlyName -replace '[\r\n\t]+',' ')
        $media = if ($_.MediaType) { $_.MediaType.ToString() } else { 'Unknown' }
        $health = if ($_.HealthStatus) { $_.HealthStatus.ToString() } else { 'Unknown' }
        $temp = if ($rel -and $null -ne $rel.Temperature -and $rel.Temperature -gt 0) { $rel.Temperature } else { '' }
        $wear = if ($rel -and $null -ne $rel.Wear) { $rel.Wear } else { '' }
        $poh = if ($rel -and $null -ne $rel.PowerOnHours) { $rel.PowerOnHours } else { '' }
        $re = if ($rel -and $null -ne $rel.ReadErrorsTotal) { $rel.ReadErrorsTotal } else { 0 }
        $we = if ($rel -and $null -ne $rel.WriteErrorsTotal) { $rel.WriteErrorsTotal } else { 0 }
        Write-Output "D`t$name`t$media`t$health`t$temp`t$wear`t$poh`t$re`t$we"
    }
} catch {}
try {
    $bat = Get-CimInstance -ClassName Win32_Battery -ErrorAction SilentlyContinue | Select-Object -First 1
    if ($bat) {
        $pct = if ($null -ne $bat.EstimatedChargeRemaining) { $bat.EstimatedChargeRemaining } else { 0 }
        $ac = if ($bat.BatteryStatus -eq 2 -or $bat.BatteryStatus -eq 6 -or $bat.BatteryStatus -eq 7 -or $bat.BatteryStatus -eq 8) { 1 } else { 0 }
        $static = Get-CimInstance -Namespace root\wmi -ClassName BatteryStaticData -ErrorAction SilentlyContinue | Select-Object -First 1
        $full = Get-CimInstance -Namespace root\wmi -ClassName BatteryFullChargedCapacity -ErrorAction SilentlyContinue | Select-Object -First 1
        $des = if ($static -and $static.DesignedCapacity) { $static.DesignedCapacity } else { 0 }
        $fc = if ($full -and $full.FullChargedCapacity) { $full.FullChargedCapacity } else { 0 }
        Write-Output "B`t1`t$pct`t$ac`t$des`t$fc"
    }
} catch {}
try {
    $tz = Get-CimInstance -Namespace root\wmi -ClassName MSAcpi_ThermalZoneTemperature -ErrorAction SilentlyContinue | Select-Object -First 1
    if ($tz -and $tz.CurrentTemperature -gt 2000) {
        $c = [math]::Round(($tz.CurrentTemperature / 10.0) - 273.15, 1)
        Write-Output "T`t$c"
    }
} catch {}
"#;

    let mut disks = Vec::new();
    let mut battery = BatteryInfo::default();
    let mut thermal_c = None;

    if let Ok(out) = std::process::Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-Command", ps])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
    {
        let stdout = String::from_utf8_lossy(&out.stdout);
        for line in stdout.lines() {
            if let Some(rest) = line.strip_prefix("D\t") {
                let p: Vec<&str> = rest.split('\t').collect();
                if p.len() >= 8 {
                    disks.push(DiskSmartInfo {
                        friendly_name: p[0].trim().to_string(),
                        media_type: p[1].trim().to_string(),
                        health_status: p[2].trim().to_string(),
                        temp_c: p[3].trim().parse::<i32>().ok(),
                        wear_pct: p[4].trim().parse::<u32>().ok(),
                        power_on_hours: p[5].trim().parse::<u64>().ok(),
                        read_errors: p[6].trim().parse::<u64>().unwrap_or(0),
                        write_errors: p[7].trim().parse::<u64>().unwrap_or(0),
                    });
                }
            } else if let Some(rest) = line.strip_prefix("B\t") {
                let p: Vec<&str> = rest.split('\t').collect();
                if p.len() >= 5 && p[0].trim() == "1" {
                    let design = p[3].trim().parse::<u64>().unwrap_or(0);
                    let full = p[4].trim().parse::<u64>().unwrap_or(0);
                    let health_pct = if design > 0 && full > 0 {
                        Some(((full as f32 / design as f32) * 100.0).clamp(0.0, 100.0))
                    } else {
                        None
                    };
                    battery = BatteryInfo {
                        present: true,
                        charge_pct: p[1].trim().parse::<u32>().unwrap_or(0),
                        on_ac: p[2].trim() == "1",
                        design_mwh: design,
                        full_charge_mwh: full,
                        health_pct,
                    };
                }
            } else if let Some(rest) = line.strip_prefix("T\t") {
                thermal_c = rest.trim().replace(',', ".").parse::<f32>().ok();
            }
        }
    }
    (disks, battery, thermal_c)
}

pub fn fmt_bytes_mb(bytes: u64) -> String {
    if bytes >= 1_073_741_824 {
        format!("{:.2} GB", bytes as f64 / 1_073_741_824.0)
    } else if bytes >= 1_048_576 {
        format!("{:.1} MB", bytes as f64 / 1_048_576.0)
    } else if bytes >= 1024 {
        format!("{:.0} KB", bytes as f64 / 1024.0)
    } else {
        format!("{bytes} B")
    }
}

impl HardwareHealthState {
    pub fn reload(&mut self) {
        self.initialized = true;
        self.active_plan = get_active_power_plan();
        {
            let mut st = self.shared.lock().unwrap_or_else(|e| e.into_inner());
            if st.loading {
                return;
            }
            st.loading = true;
        }
        let shared = Arc::clone(&self.shared);
        std::thread::Builder::new()
            .name("taskmgr-hw-health".into())
            .spawn(move || {
                let (disks, battery, thermal_c) = fetch_hw_health_snapshot();
                let mut st = shared.lock().unwrap_or_else(|e| e.into_inner());
                st.disks = disks;
                st.battery = battery;
                st.thermal_c = thermal_c;
                st.loading = false;
                st.loaded = true;
            })
            .ok();
        self.scan_temp_sizes();
    }

    pub fn scan_temp_sizes(&mut self) {
        if self.scanning_temp {
            return;
        }
        self.scanning_temp = true;
        let paths_per_target: Vec<Vec<PathBuf>> = self.clean_targets.iter().map(|t| t.paths.clone()).collect();
        let slot = Arc::clone(&self.clean_scan_shared);
        std::thread::Builder::new()
            .name("taskmgr-temp-scan".into())
            .spawn(move || {
                let sizes: Vec<(u64, usize)> = paths_per_target
                    .iter()
                    .map(|dirs| {
                        let mut tb = 0u64;
                        let mut tf = 0usize;
                        for dir in dirs {
                            let (b, f) = dir_size_limited(dir, 0);
                            tb = tb.saturating_add(b);
                            tf += f;
                        }
                        (tb, tf)
                    })
                    .collect();
                if let Ok(mut g) = slot.lock() {
                    *g = Some(sizes);
                }
            })
            .ok();
    }

    fn running_selected_browsers(&self) -> Vec<(&'static str, String)> {
        self.clean_targets
            .iter()
            .filter_map(|t| {
                if t.enabled
                    && let Some(exe) = t.browser_process
                    && is_browser_running(exe)
                {
                    return Some((exe, t.label().to_string()));
                }
                None
            })
            .collect()
    }

    fn run_cleanup(&mut self, close_running_browsers: bool) -> String {
        if close_running_browsers {
            let mut closed_any = false;
            for target in &self.clean_targets {
                if target.enabled
                    && let Some(exe) = target.browser_process
                    && is_browser_running(exe)
                {
                    close_browser_processes(exe);
                    closed_any = true;
                }
            }
            if closed_any {
                std::thread::sleep(std::time::Duration::from_millis(450));
            }
        }

        let mut total_freed = 0u64;
        let mut total_files = 0usize;
        for target in &self.clean_targets {
            if !target.enabled {
                continue;
            }
            if target.is_recycle_bin {
                unsafe {
                    use windows::Win32::UI::Shell::{
                        SHERB_NOCONFIRMATION, SHERB_NOPROGRESSUI, SHERB_NOSOUND, SHEmptyRecycleBinW,
                    };
                    let _ = SHEmptyRecycleBinW(
                        None,
                        windows::core::PCWSTR::null(),
                        SHERB_NOCONFIRMATION | SHERB_NOPROGRESSUI | SHERB_NOSOUND,
                    );
                }
            } else {
                for dir in &target.paths {
                    let (b, f) = clean_dir_safe(dir);
                    total_freed = total_freed.saturating_add(b);
                    total_files += f;
                }
            }
        }
        self.scan_temp_sizes();
        format!(
            "{}: {} ({total_files} {})",
            i18n::tr3("Limpeza concluída", "Cleanup complete", "Limpieza completada"),
            fmt_bytes_mb(total_freed),
            i18n::tr3("arquivos removidos", "files removed", "archivos eliminados"),
        )
    }

    pub fn scan_largest_folders(&mut self) {
        if self.scanning_folders {
            return;
        }
        let root = PathBuf::from(self.folder_scan_root.trim());
        if !root.is_dir() {
            return;
        }
        self.scanning_folders = true;
        let slot = Arc::clone(&self.folder_scan_shared);
        std::thread::Builder::new()
            .name("taskmgr-folder-scan".into())
            .spawn(move || {
                let mut rows: Vec<(String, PathBuf, u64)> = Vec::new();
                if let Ok(rd) = std::fs::read_dir(&root) {
                    for entry in rd.flatten() {
                        let p = entry.path();
                        let name = entry.file_name().to_string_lossy().into_owned();
                        if p.is_dir() {
                            let (bytes, _) = dir_size_limited(&p, 0);
                            rows.push((name, p, bytes));
                        } else if let Ok(meta) = entry.metadata() {
                            rows.push((name, p, meta.len()));
                        }
                    }
                }
                rows.sort_by_key(|r| std::cmp::Reverse(r.2));
                rows.truncate(15);
                if let Ok(mut g) = slot.lock() {
                    *g = Some(rows);
                }
            })
            .ok();
    }

    pub fn ui(&mut self, ui: &mut egui::Ui, toast: &mut Option<String>) {
        if !self.initialized {
            self.reload();
        }
        if let Ok(mut g) = self.clean_scan_shared.lock()
            && let Some(sizes) = g.take()
        {
            for (t, (b, f)) in self.clean_targets.iter_mut().zip(sizes) {
                t.bytes = b;
                t.files = f;
            }
            self.scanning_temp = false;
        }
        if let Ok(mut g) = self.folder_scan_shared.lock()
            && let Some(rows) = g.take()
        {
            self.folder_results = rows;
            self.scanning_folders = false;
        }

        let snap = self.shared.lock().unwrap_or_else(|e| e.into_inner()).clone();

        // Header
        egui::Frame::new()
            .fill(theme::title_bg())
            .inner_margin(egui::Margin::symmetric(16, 10))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new(i18n::tr3(
                            "Saúde de Hardware, Energia & Limpeza",
                            "Hardware Health, Power & Disk Cleanup",
                            "Salud de Hardware, Energía y Limpieza",
                        ))
                        .size(18.0)
                        .strong(),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if theme::fluent_button_ex(
                            ui,
                            "\u{E72C}",
                            Some(theme::accent_color()),
                            if snap.loading { "Consultando..." } else { "Atualizar" },
                            !snap.loading,
                            BtnKind::Primary,
                        )
                        .clicked()
                        {
                            self.reload();
                        }
                    });
                });
            });

        egui::ScrollArea::vertical()
            .id_salt("hw_health_scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.add_space(10.0);
                let avail_w = (ui.available_width() - 32.0).max(520.0);
                ui.horizontal(|ui| {
                    ui.add_space(16.0);
                    ui.vertical(|ui| {
                        ui.set_min_width(avail_w);

                        // Card 1: S.M.A.R.T. Disks & Thermal
                        egui::Frame::new()
                            .fill(theme::panel_bg())
                            .corner_radius(8.0)
                            .stroke(Stroke::new(1.0, theme::grid_line()))
                            .inner_margin(egui::Margin::symmetric(16, 12))
                            .show(ui, |ui| {
                                ui.set_min_width(avail_w - 32.0);
                                ui.horizontal(|ui| {
                                    ui.label(
                                        egui::RichText::new(i18n::tr3(
                                            "Saúde dos Discos (S.M.A.R.T. — SSD / NVMe / HDD)",
                                            "Drive Health (S.M.A.R.T. — SSD / NVMe / HDD)",
                                            "Salud de Discos (S.M.A.R.T. — SSD / NVMe / HDD)",
                                        ))
                                        .size(14.5)
                                        .strong()
                                        .color(theme::accent_color()),
                                    );
                                    if let Some(tc) = snap.thermal_c {
                                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                            ui.label(
                                                egui::RichText::new(format!("🌡 Zona Térmica ACPI: {tc:.1} °C"))
                                                    .size(12.0)
                                                    .color(if tc >= 80.0 { theme::danger_color() } else { theme::text_dim() }),
                                            );
                                        });
                                    }
                                });
                                ui.add_space(6.0);
                                if snap.loading && snap.disks.is_empty() {
                                    ui.horizontal(|ui| {
                                        ui.spinner();
                                        ui.label(i18n::tr3("Lendo contadores S.M.A.R.T...", "Reading S.M.A.R.T. counters...", "Leyendo contadores S.M.A.R.T..."));
                                    });
                                } else if snap.disks.is_empty() {
                                    ui.label(
                                        egui::RichText::new(i18n::tr3(
                                            "Execute como Administrador para ler os contadores S.M.A.R.T. dos discos.",
                                            "Run as Administrator to read S.M.A.R.T. drive telemetry.",
                                            "Ejecuta como Administrador para leer los contadores S.M.A.R.T.",
                                        ))
                                        .color(theme::text_dim()),
                                    );
                                } else {
                                    egui::Grid::new("smart_disks_grid")
                                        .striped(true)
                                        .spacing([14.0, 5.0])
                                        .show(ui, |ui| {
                                            ui.label(egui::RichText::new(i18n::tr3("Disco", "Drive", "Disco")).strong());
                                            ui.label(egui::RichText::new(i18n::tr3("Tipo", "Type", "Tipo")).strong());
                                            ui.label(egui::RichText::new(i18n::tr3("Saúde", "Health", "Salud")).strong());
                                            ui.label(egui::RichText::new(i18n::tr3("Temp.", "Temp.", "Temp.")).strong());
                                            ui.label(egui::RichText::new(i18n::tr3("Desgaste", "Wear", "Desgaste")).strong());
                                            ui.label(egui::RichText::new(i18n::tr3("Horas Ligado", "Power-On Hrs", "Horas Enc.")).strong());
                                            ui.label(egui::RichText::new(i18n::tr3("Erros R/W", "R/W Errors", "Errores R/W")).strong());
                                            ui.end_row();

                                            for d in &snap.disks {
                                                let h_col = if d.health_status.eq_ignore_ascii_case("Healthy") {
                                                    theme::success_color()
                                                } else {
                                                    theme::danger_color()
                                                };
                                                let t_str = d.temp_c.map(|t| format!("{t} °C")).unwrap_or_else(|| "—".into());
                                                let t_col = match d.temp_c {
                                                    Some(t) if t >= 60 => theme::danger_color(),
                                                    Some(t) if t >= 50 => Color32::from_rgb(0xfc, 0xc4, 0x19),
                                                    _ => theme::text_color(),
                                                };
                                                let wear_str = d.wear_pct.map(|w| format!("{w}%")).unwrap_or_else(|| "—".into());
                                                let poh_str = d.power_on_hours.map(|h| format!("{h} h")).unwrap_or_else(|| "—".into());

                                                ui.label(&d.friendly_name);
                                                ui.label(egui::RichText::new(&d.media_type).color(theme::text_dim()));
                                                ui.label(egui::RichText::new(&d.health_status).color(h_col).strong());
                                                ui.label(egui::RichText::new(t_str).monospace().color(t_col));
                                                ui.label(egui::RichText::new(wear_str).monospace());
                                                ui.label(egui::RichText::new(poh_str).monospace().color(theme::text_dim()));
                                                ui.label(egui::RichText::new(format!("{} / {}", d.read_errors, d.write_errors)).monospace());
                                                ui.end_row();
                                            }
                                        });
                                }
                            });

                        ui.add_space(12.0);

                        // Card 2: Power Plan Switcher & Battery Health
                        egui::Frame::new()
                            .fill(theme::panel_bg())
                            .corner_radius(8.0)
                            .stroke(Stroke::new(1.0, theme::grid_line()))
                            .inner_margin(egui::Margin::symmetric(16, 12))
                            .show(ui, |ui| {
                                ui.set_min_width(avail_w - 32.0);
                                ui.label(
                                    egui::RichText::new(i18n::tr3(
                                        "Plano de Energia do Windows & Saúde da Bateria",
                                        "Windows Power Plan & Battery Health",
                                        "Plan de Energía de Windows y Salud de Batería",
                                    ))
                                    .size(14.5)
                                    .strong()
                                    .color(theme::accent_color()),
                                );
                                ui.add_space(8.0);
                                ui.horizontal_wrapped(|ui| {
                                    ui.label(i18n::tr3("Plano ativo:", "Active plan:", "Plan activo:"));
                                    let plans = [
                                        (PowerPlanKind::PowerSaver, i18n::tr3("Economia de Energia", "Power Saver", "Ahorro de Energía")),
                                        (PowerPlanKind::Balanced, i18n::tr3("Equilibrado", "Balanced", "Equilibrado")),
                                        (PowerPlanKind::HighPerformance, i18n::tr3("Alto Desempenho", "High Performance", "Alto Rendimiento")),
                                    ];
                                    for (kind, lbl) in plans {
                                        let active = self.active_plan == kind;
                                        if theme::fluent_button_ex(
                                            ui,
                                            if active { "\u{E73E}" } else { "\u{E945}" },
                                            Some(if active { theme::success_color() } else { theme::accent_color() }),
                                            lbl,
                                            true,
                                            if active { BtnKind::Eco } else { BtnKind::Normal },
                                        )
                                        .clicked()
                                        {
                                            match set_active_power_plan(kind) {
                                                Ok(()) => {
                                                    self.active_plan = kind;
                                                    *toast = Some(format!("Plano de energia alterado para: {lbl}"));
                                                }
                                                Err(e) => *toast = Some(e),
                                            }
                                        }
                                    }
                                });

                                ui.add_space(10.0);
                                ui.separator();
                                ui.add_space(6.0);
                                if snap.battery.present {
                                    let health_txt = snap
                                        .battery
                                        .health_pct
                                        .map(|h| format!("{h:.1}% ({} / {} mWh)", snap.battery.full_charge_mwh, snap.battery.design_mwh))
                                        .unwrap_or_else(|| "N/D".into());
                                    let ac_txt = if snap.battery.on_ac { "AC / Carregando" } else { "Bateria" };
                                    ui.horizontal_wrapped(|ui| {
                                        ui.label(
                                            egui::RichText::new(format!(
                                                "🔋 Carga: {}% ({ac_txt})  |  Saúde da Bateria: {health_txt}",
                                                snap.battery.charge_pct
                                            ))
                                            .size(12.5)
                                            .strong(),
                                        );
                                        if theme::fluent_button(
                                            ui,
                                            "\u{E9F9}",
                                            i18n::tr3("Gerar Relatório de Bateria", "Generate Battery Report", "Generar Informe de Batería"),
                                            true,
                                        )
                                        .clicked()
                                        {
                                            let out = crate::mesa::get_mesa_dir().join("battery-report.html");
                                            let out_s = out.to_string_lossy().into_owned();
                                            let _ = std::process::Command::new("powercfg")
                                                .args(["/batteryreport", "/output", &out_s])
                                                .status();
                                            let _ = crate::native::run_command(&out_s);
                                            *toast = Some(format!("Battery Report: {out_s}"));
                                        }
                                    });
                                } else {
                                    ui.label(
                                        egui::RichText::new(i18n::tr3(
                                            "Computador Desktop (nenhuma bateria detectada).",
                                            "Desktop PC (no battery detected).",
                                            "PC de escritorio (sin batería detectada).",
                                        ))
                                        .size(12.0)
                                        .color(theme::text_dim()),
                                    );
                                }
                            });

                        ui.add_space(12.0);

                        // Card 3: Safe Temp & Cache Cleaner
                        egui::Frame::new()
                            .fill(theme::panel_bg())
                            .corner_radius(8.0)
                            .stroke(Stroke::new(1.0, theme::grid_line()))
                            .inner_margin(egui::Margin::symmetric(16, 12))
                            .show(ui, |ui| {
                                ui.set_min_width(avail_w - 32.0);
                                ui.horizontal(|ui| {
                                    ui.label(
                                        egui::RichText::new(i18n::tr3(
                                            "Limpador Seguro de Cache e Arquivos Temporários",
                                            "Safe Cache & Temporary Files Cleaner",
                                            "Limpiador Seguro de Caché y Archivos Temporales",
                                        ))
                                        .size(14.5)
                                        .strong()
                                        .color(theme::accent_color()),
                                    );
                                    if self.scanning_temp {
                                        ui.spinner();
                                    }
                                });
                                ui.add_space(6.0);

                                let mut selected_bytes = 0u64;
                                let mut browser_header_shown = false;
                                let mut new_browser_notice: Option<String> = None;

                                for target in &mut self.clean_targets {
                                    if target.browser_process.is_some() && !browser_header_shown {
                                        browser_header_shown = true;
                                        ui.add_space(6.0);
                                        ui.separator();
                                        ui.add_space(4.0);
                                        ui.label(
                                            egui::RichText::new(i18n::tr3(
                                                "Cache de Navegadores (Chrome, Edge, Firefox, Brave e Vivaldi)",
                                                "Browser Caches (Chrome, Edge, Firefox, Brave & Vivaldi)",
                                                "Caché de Navegadores (Chrome, Edge, Firefox, Brave y Vivaldi)",
                                            ))
                                            .size(12.5)
                                            .strong()
                                            .color(theme::text_dim()),
                                        );
                                        ui.add_space(2.0);
                                    }

                                    let running = target
                                        .browser_process
                                        .map(is_browser_running)
                                        .unwrap_or(false);

                                    ui.horizontal(|ui| {
                                        let lbl = target.label();
                                        let resp = ui.checkbox(&mut target.enabled, lbl);
                                        if resp.changed()
                                            && target.enabled
                                            && running
                                            && let Some(exe) = target.browser_process
                                        {
                                            new_browser_notice = Some(format!(
                                                "{} ({exe}) {}",
                                                lbl,
                                                i18n::tr3(
                                                    "está aberto no momento. O navegador será fechado automaticamente ao clicar em limpar para liberar os arquivos de cache.",
                                                    "is currently running. The browser will be closed automatically when cleaning starts so its cache can be cleared.",
                                                    "está abierto en este momento. Se cerrará automáticamente al iniciar la limpieza para borrar su caché.",
                                                )
                                            ));
                                        }
                                        if running {
                                            ui.label(
                                                egui::RichText::new(i18n::tr3(
                                                    "(Em uso — será fechado)",
                                                    "(Running — will be closed)",
                                                    "(En uso — se cerrará)",
                                                ))
                                                .size(11.0)
                                                .color(Color32::from_rgb(0xff, 0xb7, 0x4d)),
                                            );
                                        }
                                        if !target.is_recycle_bin {
                                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                                ui.label(
                                                    egui::RichText::new(format!(
                                                        "{} ({} arq.)",
                                                        fmt_bytes_mb(target.bytes),
                                                        target.files
                                                    ))
                                                    .font(FontId::monospace(11.5))
                                                    .color(theme::text_dim()),
                                                );
                                            });
                                            if target.enabled {
                                                selected_bytes = selected_bytes.saturating_add(target.bytes);
                                            }
                                        }
                                    });
                                }

                                if let Some(msg) = new_browser_notice {
                                    self.browser_notice = Some(msg);
                                }

                                ui.add_space(8.0);
                                ui.horizontal(|ui| {
                                    if theme::fluent_button_ex(
                                        ui,
                                        "\u{E74D}",
                                        Some(Color32::from_rgb(0xff, 0x98, 0x00)),
                                        &format!(
                                            "{} (~{})",
                                            i18n::tr3("Limpar Selecionados Agora", "Clean Selected Now", "Limpiar Seleccionados"),
                                            fmt_bytes_mb(selected_bytes)
                                        ),
                                        self.clean_targets.iter().any(|t| t.enabled),
                                        BtnKind::Primary,
                                    )
                                    .clicked()
                                    {
                                        let running_list = self.running_selected_browsers();
                                        if !running_list.is_empty() {
                                            self.confirm_close_browsers = Some(running_list);
                                        } else {
                                            let msg = self.run_cleanup(false);
                                            self.last_clean_msg = Some(msg.clone());
                                            *toast = Some(msg);
                                        }
                                    }
                                    if theme::fluent_button(
                                        ui,
                                        "\u{E72C}",
                                        i18n::tr3("Recalcular", "Rescan", "Recalcular"),
                                        !self.scanning_temp,
                                    )
                                    .clicked()
                                    {
                                        self.scan_temp_sizes();
                                    }
                                });

                                if let Some(msg) = &self.last_clean_msg {
                                    ui.add_space(4.0);
                                    ui.label(
                                        egui::RichText::new(format!("✓ {msg}"))
                                            .size(12.0)
                                            .color(theme::success_color()),
                                    );
                                }
                            });

                        ui.add_space(12.0);

                        // Card 4: Windows Quick Repair Tools (closes the BSOD diagnostic loop)
                        egui::Frame::new()
                            .fill(theme::panel_bg())
                            .corner_radius(8.0)
                            .stroke(Stroke::new(1.0, theme::grid_line()))
                            .inner_margin(egui::Margin::symmetric(16, 12))
                            .show(ui, |ui| {
                                ui.set_min_width(avail_w - 32.0);
                                ui.label(
                                    egui::RichText::new(i18n::tr3(
                                        "Ferramentas de Reparo Rápido do Windows (SFC / DISM / RAM / Rede)",
                                        "Windows Quick Repair Tools (SFC / DISM / RAM / Network)",
                                        "Herramientas de Reparación Rápida de Windows (SFC / DISM / RAM / Red)",
                                    ))
                                    .size(14.5)
                                    .strong()
                                    .color(theme::accent_color()),
                                );
                                ui.label(
                                    egui::RichText::new(i18n::tr3(
                                        "Execute os comandos oficiais recomendados pela Microsoft para corrigir arquivos corrompidos, BSODs e falhas de rede.",
                                        "Run official Microsoft repair commands to fix corrupted system files, BSODs, and network issues.",
                                        "Ejecuta los comandos oficiales de Microsoft para reparar archivos corruptos, BSOD y fallos de red.",
                                    ))
                                    .size(12.0)
                                    .color(theme::text_dim()),
                                );
                                ui.add_space(8.0);
                                ui.horizontal_wrapped(|ui| {
                                    if theme::fluent_button_ex(
                                        ui,
                                        "\u{E90F}",
                                        Some(theme::accent_color()),
                                        "SFC (sfc /scannow)",
                                        true,
                                        BtnKind::Primary,
                                    )
                                    .clicked()
                                    {
                                        let _ = crate::native::run_command_ex("cmd.exe /k sfc /scannow", true);
                                        *toast = Some("Iniciado: sfc /scannow (terminal elevado).".into());
                                    }
                                    if theme::fluent_button(
                                        ui,
                                        "\u{E770}",
                                        "DISM (/RestoreHealth)",
                                        true,
                                    )
                                    .clicked()
                                    {
                                        let _ = crate::native::run_command_ex(
                                            "cmd.exe /k DISM /Online /Cleanup-Image /RestoreHealth",
                                            true,
                                        );
                                        *toast = Some("Iniciado: DISM /RestoreHealth (terminal elevado).".into());
                                    }
                                    if theme::fluent_button(
                                        ui,
                                        "\u{E964}",
                                        i18n::tr3("Diagnóstico de RAM (mdsched)", "RAM Diagnostic (mdsched)", "Diagnóstico de RAM (mdsched)"),
                                        true,
                                    )
                                    .clicked()
                                    {
                                        let _ = crate::native::run_command_ex("mdsched.exe", true);
                                        *toast = Some("Aberto: Diagnóstico de Memória do Windows.".into());
                                    }
                                    if theme::fluent_button(
                                        ui,
                                        "\u{E774}",
                                        i18n::tr3("Resetar Rede (Winsock + DNS)", "Reset Network (Winsock + DNS)", "Restablecer Red (Winsock + DNS)"),
                                        true,
                                    )
                                    .clicked()
                                    {
                                        let _ = crate::native::run_command_ex(
                                            "cmd.exe /k netsh winsock reset & netsh int ip reset & ipconfig /flushdns",
                                            true,
                                        );
                                        *toast = Some("Executado Reset de Rede (Winsock + IP + Flush DNS).".into());
                                    }
                                });
                            });

                        ui.add_space(12.0);

                        // Card 5: Top 15 Largest Folders Analyzer (Mini TreeSize)
                        egui::Frame::new()
                            .fill(theme::panel_bg())
                            .corner_radius(8.0)
                            .stroke(Stroke::new(1.0, theme::grid_line()))
                            .inner_margin(egui::Margin::symmetric(16, 12))
                            .show(ui, |ui| {
                                ui.set_min_width(avail_w - 32.0);
                                ui.horizontal(|ui| {
                                    ui.label(
                                        egui::RichText::new(i18n::tr3(
                                            "Analisador de Espaço por Pasta (Top 15 Maiores Pastas)",
                                            "Folder Space Analyzer (Top 15 Largest Folders)",
                                            "Analizador de Espacio por Carpeta (Top 15 Más Grandes)",
                                        ))
                                        .size(14.5)
                                        .strong()
                                        .color(theme::accent_color()),
                                    );
                                    if self.scanning_folders {
                                        ui.spinner();
                                    }
                                });
                                ui.add_space(6.0);
                                ui.horizontal_wrapped(|ui| {
                                    ui.add(
                                        egui::TextEdit::singleline(&mut self.folder_scan_root)
                                            .desired_width(260.0)
                                            .hint_text(r"C:\Users"),
                                    );
                                    if theme::fluent_button_ex(
                                        ui,
                                        "\u{E721}",
                                        Some(theme::accent_color()),
                                        if self.scanning_folders { "Analisando..." } else { "Analisar Pasta" },
                                        !self.scanning_folders,
                                        BtnKind::Primary,
                                    )
                                    .clicked()
                                    {
                                        self.scan_largest_folders();
                                    }
                                    for preset in [r"C:\", r"C:\Users", r"C:\Program Files", r"C:\ProgramData"] {
                                        if ui.small_button(preset).clicked() {
                                            self.folder_scan_root = preset.to_string();
                                            self.scan_largest_folders();
                                        }
                                    }
                                });

                                if !self.folder_results.is_empty() {
                                    ui.add_space(8.0);
                                    let max_b = self.folder_results.first().map(|r| r.2).unwrap_or(1).max(1);
                                    for (name, path, bytes) in &self.folder_results {
                                        let frac = (*bytes as f32 / max_b as f32).clamp(0.02, 1.0);
                                        ui.horizontal(|ui| {
                                            let bar_w = 130.0;
                                            let (bar_rect, _) = ui.allocate_exact_size(
                                                egui::vec2(bar_w, 14.0),
                                                egui::Sense::hover(),
                                            );
                                            ui.painter().rect_filled(
                                                bar_rect,
                                                3.0,
                                                Color32::from_rgba_unmultiplied(128, 128, 128, 40),
                                            );
                                            let fill_rect = egui::Rect::from_min_size(
                                                bar_rect.min,
                                                egui::vec2(bar_w * frac, 14.0),
                                            );
                                            ui.painter().rect_filled(fill_rect, 3.0, theme::accent_color());
                                            ui.label(
                                                egui::RichText::new(format!("{:>9}", fmt_bytes_mb(*bytes)))
                                                    .font(FontId::monospace(11.5))
                                                    .strong(),
                                            );
                                            let path_s = path.to_string_lossy().into_owned();
                                            if ui.link(name).on_hover_text(&path_s).clicked() {
                                                let _ = crate::native::run_command(&path_s);
                                            }
                                        });
                                    }
                                }
                            });
                    });
                });
                ui.add_space(16.0);
            });

        // Immediate warning dialog when checking a browser that is currently running
        if let Some(notice) = self.browser_notice.clone() {
            let mut open = true;
            egui::Window::new(i18n::tr3(
                "Aviso: Navegador em Uso",
                "Warning: Browser Running",
                "Aviso: Navegador en Uso",
            ))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ui.ctx(), |ui| {
                ui.set_max_width(440.0);
                ui.label(egui::RichText::new(notice).size(12.5));
                ui.add_space(10.0);
                if theme::fluent_button_ex(ui, "\u{E73E}", None, "Entendi", true, BtnKind::Primary).clicked() {
                    self.browser_notice = None;
                }
            });
            if !open {
                self.browser_notice = None;
            }
        }

        // Confirmation dialog before closing running browsers and cleaning caches
        if let Some(list) = self.confirm_close_browsers.clone() {
            let mut open = true;
            let mut proceed = false;
            let mut cancel = false;
            egui::Window::new(i18n::tr3(
                "Fechar Navegadores para Limpeza",
                "Close Browsers to Clean Cache",
                "Cerrar Navegadores para Limpieza",
            ))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ui.ctx(), |ui| {
                ui.set_max_width(460.0);
                ui.label(
                    egui::RichText::new(i18n::tr3(
                        "Os seguintes navegadores estão em uso e serão fechados automaticamente para que o cache possa ser limpo:",
                        "The following browsers are currently running and will be closed automatically to clear their caches:",
                        "Los siguientes navegadores están en uso y se cerrarán automáticamente para limpiar su caché:",
                    ))
                    .size(12.5),
                );
                ui.add_space(6.0);
                for (exe, lbl) in &list {
                    ui.label(
                        egui::RichText::new(format!("• {lbl} ({exe})"))
                            .strong()
                            .color(Color32::from_rgb(0xff, 0xb7, 0x4d)),
                    );
                }
                ui.add_space(12.0);
                ui.horizontal(|ui| {
                    if theme::fluent_button_ex(
                        ui,
                        "\u{E74D}",
                        None,
                        i18n::tr3("Fechar Navegadores e Limpar", "Close Browsers & Clean", "Cerrar Navegadores y Limpiar"),
                        true,
                        BtnKind::Danger,
                    )
                    .clicked()
                    {
                        proceed = true;
                    }
                    if theme::fluent_button(ui, "\u{E711}", "Cancelar", true).clicked() {
                        cancel = true;
                    }
                });
            });
            if proceed {
                self.confirm_close_browsers = None;
                let msg = self.run_cleanup(true);
                self.last_clean_msg = Some(msg.clone());
                *toast = Some(msg);
            } else if cancel || !open {
                self.confirm_close_browsers = None;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_fmt_bytes_mb() {
        assert_eq!(fmt_bytes_mb(512), "512 B");
        assert_eq!(fmt_bytes_mb(2048), "2 KB");
        assert_eq!(fmt_bytes_mb(5 * 1_048_576), "5.0 MB");
        assert_eq!(fmt_bytes_mb(2 * 1_073_741_824), "2.00 GB");
    }
}
