//! Windows Reliability Monitor (`perfmon /rel`) native clone with Fluent Design UI.
//! Queries real Windows Reliability Analysis Component (RAC) data via CIM/WMI:
//! - `Win32_ReliabilityStabilityMetrics` (SystemStabilityIndex 1.0..=10.0)
//! - `Win32_ReliabilityRecords` (Application Failures, Windows Failures, Misc Failures, Warnings, Information)
//!
//! Features:
//! - View by Days or Weeks
//! - Interactive 1..10 Stability Index graph aligned with the 5 official event tracks
//! - Clickable date columns with Critical / Warning / Informational breakdown
//! - Technical Details modal (copy to clipboard + search solution online)
//! - View All Problem Reports modal + Save Reliability History to XML

use crate::i18n::{self, t};
use crate::theme::{self, BtnKind};
use eframe::egui::{self, Align2, Color32, FontId, Mesh, Pos2, Rect, Sense, Stroke, epaint::Vertex};
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::sync::{Arc, Mutex};

// ---------------------------------------------------------------------------
// Data Model
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ReliabilityViewMode {
    Days,
    Weeks,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum EventCategory {
    AppFailure,
    WindowsFailure,
    MiscFailure,
    Warning,
    Information,
}

impl EventCategory {
    pub fn is_critical(self) -> bool {
        matches!(
            self,
            EventCategory::AppFailure | EventCategory::WindowsFailure | EventCategory::MiscFailure
        )
    }

    pub fn track_index(self) -> usize {
        match self {
            EventCategory::AppFailure => 0,
            EventCategory::WindowsFailure => 1,
            EventCategory::MiscFailure => 2,
            EventCategory::Warning => 3,
            EventCategory::Information => 4,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            EventCategory::AppFailure => i18n::tr3("Falhas de aplicativo", "Application failures", "Errores de aplicación"),
            EventCategory::WindowsFailure => i18n::tr3("Falhas do Windows", "Windows failures", "Errores de Windows"),
            EventCategory::MiscFailure => i18n::tr3("Falhas diversas", "Miscellaneous failures", "Otros errores"),
            EventCategory::Warning => i18n::tr3("Avisos", "Warnings", "Advertencias"),
            EventCategory::Information => i18n::tr3("Informações", "Information", "Información"),
        }
    }
}

#[derive(Clone, Debug)]
pub struct StabilityMetricPoint {
    pub date_key: String, // "YYYY-MM-DD"
    pub timestamp: String,
    pub index: f32, // 1.0..=10.0
}

#[derive(Clone, Debug)]
pub struct ReliabilityRecord {
    pub date_key: String,  // "YYYY-MM-DD"
    pub timestamp: String, // "YYYY-MM-DD HH:MM:SS"
    pub source_name: String,
    pub product_name: String,
    pub event_id: u32,
    pub summary: String,
    pub message: String,
    pub logfile: String,
    pub category: EventCategory,
}

#[derive(Clone, Debug)]
pub struct TimeBucket {
    pub label: String,      // "25/11" or "Sem 48"
    pub full_label: String, // "25/11/2026" or "Semana 48 (2026)"
    pub stability: f32,     // 1.0..=10.0
    pub counts: [usize; 5], // [AppFail, WinFail, MiscFail, Warn, Info]
    pub records: Vec<ReliabilityRecord>,
}

#[derive(Clone, Debug)]
pub struct BsodEvent {
    pub timestamp: String,
    pub stop_code: String,
    pub stop_name: String,
    pub message: String,
}

#[derive(Clone, Debug)]
pub struct MinidumpFile {
    pub file_name: String,
    pub full_path: String,
    pub size_kb: u64,
    pub modified: String,
    pub stop_code: Option<String>,
    pub stop_name: Option<String>,
}

#[derive(Clone, Default)]
struct ReliabilitySnapshot {
    metrics: Vec<StabilityMetricPoint>,
    records: Vec<ReliabilityRecord>,
    bsod_events: Vec<BsodEvent>,
    minidumps: Vec<MinidumpFile>,
    error: Option<String>,
    loaded: bool,
    loading: bool,
}

pub struct ReliabilityState {
    shared: Arc<Mutex<ReliabilitySnapshot>>,
    pub view_mode: ReliabilityViewMode,
    pub buckets: Vec<TimeBucket>,
    pub selected_bucket_idx: Option<usize>,
    pub critical_expanded: bool,
    pub warnings_expanded: bool,
    pub info_expanded: bool,
    pub bsod_expanded: bool,
    pub selected_detail: Option<ReliabilityRecord>,
    pub selected_bsod_solution: Option<(String, String, String)>, // (stop_code, stop_name, message)
    pub show_all_problems: bool,
    pub all_problems_filter: String,
    pub initialized: bool,
    last_snapshot_len: usize,
    last_view_mode: ReliabilityViewMode,
}

impl Default for ReliabilityState {
    fn default() -> Self {
        Self {
            shared: Arc::new(Mutex::new(ReliabilitySnapshot::default())),
            view_mode: ReliabilityViewMode::Days,
            buckets: Vec::new(),
            selected_bucket_idx: None,
            critical_expanded: true,
            warnings_expanded: true,
            info_expanded: true,
            bsod_expanded: true,
            selected_detail: None,
            selected_bsod_solution: None,
            show_all_problems: false,
            all_problems_filter: String::new(),
            initialized: false,
            last_snapshot_len: usize::MAX,
            last_view_mode: ReliabilityViewMode::Days,
        }
    }
}

// ---------------------------------------------------------------------------
// Classification & Parsing
// ---------------------------------------------------------------------------

pub fn classify_record(source: &str, event_id: u32, message: &str) -> EventCategory {
    let src = source.to_ascii_lowercase();
    let msg = message.to_ascii_lowercase();

    // Windows OS / Kernel / Shutdown failures
    if src.contains("bugcheck")
        || src.contains("kernel-power")
        || (src.contains("eventlog") && event_id == 6008)
        || src.contains("wer-systemerrorreporting")
        || msg.contains("desligamento anterior do sistema")
        || msg.contains("previous system shutdown")
        || msg.contains("was unexpected")
        || msg.contains("foi inesperado")
    {
        return EventCategory::WindowsFailure;
    }

    // Application crashes / hangs
    if src.contains("application error")
        || src.contains("application hang")
        || src.contains(".net runtime")
        || (src.contains("windows error reporting")
            && (msg.contains("appcrash")
                || msg.contains("apphang")
                || msg.contains("stopped working")
                || msg.contains("parou de funcionar")
                || msg.contains("stopped interacting")
                || msg.contains("deixou de interagir")))
    {
        return EventCategory::AppFailure;
    }

    // Windows Update
    if src.contains("windowsupdateclient") {
        return match event_id {
            20 | 25 => EventCategory::Warning,
            19 | 43 | 44 => EventCategory::Information,
            _ if msg.contains("falha") || msg.contains("fail") || msg.contains("error") => {
                EventCategory::Warning
            }
            _ => EventCategory::Information,
        };
    }

    // MSI / Application Installer
    if src.contains("msiinstaller") || src.contains("setup") {
        if msg.contains("falha") || msg.contains("failed") || msg.contains("error") {
            return EventCategory::Warning;
        }
        return EventCategory::Information;
    }

    // Warnings (driver, hardware, WER generic)
    if src.contains("driver")
        || src.contains("windows error reporting")
        || msg.contains("aviso")
        || msg.contains("warning")
    {
        return EventCategory::Warning;
    }

    // Remaining critical/error keywords
    if msg.contains("erro")
        || msg.contains("error")
        || msg.contains("falha")
        || msg.contains("fail")
        || msg.contains("crash")
    {
        return EventCategory::MiscFailure;
    }

    EventCategory::Information
}

fn summarize_record(source: &str, product: &str, category: EventCategory, message: &str) -> String {
    let first_line = message
        .lines()
        .next()
        .map(str::trim)
        .unwrap_or("")
        .chars()
        .take(96)
        .collect::<String>();
    if !first_line.is_empty() {
        return first_line;
    }
    match category {
        EventCategory::AppFailure => format!("{product}: Parou de funcionar"),
        EventCategory::WindowsFailure => format!("{source}: Encerramento inesperado do Windows"),
        EventCategory::MiscFailure => format!("{source}: Falha registrada"),
        EventCategory::Warning => format!("{product}: Aviso de configuração/atualização"),
        EventCategory::Information => format!("{product}: Evento informativo"),
    }
}

/// Computes ISO-like week bucket key `"YYYY-Www"` from `"YYYY-MM-DD"`.
fn week_key_from_date(date_key: &str) -> (String, String, String) {
    let parts: Vec<u32> = date_key.split('-').filter_map(|p| p.parse().ok()).collect();
    if parts.len() != 3 {
        return (date_key.to_string(), date_key.to_string(), date_key.to_string());
    }
    let (y, m, d) = (parts[0], parts[1], parts[2]);
    let days_before_month = [0u32, 31, 59, 90, 120, 151, 181, 212, 243, 273, 304, 334];
    let leap = (y.is_multiple_of(4) && !y.is_multiple_of(100)) || y.is_multiple_of(400);
    let mut doy = days_before_month.get((m.saturating_sub(1)) as usize).copied().unwrap_or(0) + d;
    if leap && m > 2 {
        doy += 1;
    }
    let week = ((doy.saturating_sub(1)) / 7) + 1;
    let key = format!("{y:04}-W{week:02}");
    let short = format!("S{week:02}");
    let full = format!("{} {week:02} ({y})", i18n::tr3("Semana", "Week", "Semana"));
    (key, short, full)
}

fn format_short_day(date_key: &str) -> (String, String) {
    let parts: Vec<&str> = date_key.split('-').collect();
    if parts.len() == 3 {
        (
            format!("{}/{}", parts[2], parts[1]),
            format!("{}/{}/{}", parts[2], parts[1], parts[0]),
        )
    } else {
        (date_key.to_string(), date_key.to_string())
    }
}

pub fn build_buckets(
    metrics: &[StabilityMetricPoint],
    records: &[ReliabilityRecord],
    mode: ReliabilityViewMode,
) -> Vec<TimeBucket> {
    let mut map: BTreeMap<String, (String, String, Vec<f32>, Vec<ReliabilityRecord>)> = BTreeMap::new();

    for m in metrics {
        let (k, short, full) = match mode {
            ReliabilityViewMode::Days => {
                let (s, f) = format_short_day(&m.date_key);
                (m.date_key.clone(), s, f)
            }
            ReliabilityViewMode::Weeks => week_key_from_date(&m.date_key),
        };
        let entry = map
            .entry(k)
            .or_insert_with(|| (short, full, Vec::new(), Vec::new()));
        entry.2.push(m.index.clamp(1.0, 10.0));
    }

    for r in records {
        let (k, short, full) = match mode {
            ReliabilityViewMode::Days => {
                let (s, f) = format_short_day(&r.date_key);
                (r.date_key.clone(), s, f)
            }
            ReliabilityViewMode::Weeks => week_key_from_date(&r.date_key),
        };
        let entry = map
            .entry(k)
            .or_insert_with(|| (short, full, Vec::new(), Vec::new()));
        entry.3.push(r.clone());
    }

    let mut last_known_stability = 10.0f32;
    let mut buckets = Vec::with_capacity(map.len());
    for (_key, (label, full_label, scores, mut recs)) in map {
        let stability = if !scores.is_empty() {
            // Average or latest metric for that bucket
            let avg = scores.iter().sum::<f32>() / (scores.len() as f32);
            last_known_stability = avg;
            avg
        } else {
            last_known_stability
        };
        let mut counts = [0usize; 5];
        for r in &recs {
            counts[r.category.track_index()] += 1;
        }
        // Newest events first inside each bucket
        recs.sort_by(|a, b| b.timestamp.cmp(&a.timestamp));
        buckets.push(TimeBucket {
            label,
            full_label,
            stability,
            counts,
            records: recs,
        });
    }
    buckets
}

pub fn decode_bugcheck_code(code: &str) -> &'static str {
    let clean = code
        .trim()
        .trim_start_matches("0x")
        .trim_start_matches("0X")
        .trim_start_matches('0')
        .to_ascii_uppercase();
    match clean.as_str() {
        "A" => "IRQL_NOT_LESS_OR_EQUAL",
        "1A" => "MEMORY_MANAGEMENT",
        "1E" => "KMODE_EXCEPTION_NOT_HANDLED",
        "24" => "NTFS_FILE_SYSTEM",
        "3B" => "SYSTEM_SERVICE_EXCEPTION",
        "4E" => "PFN_LIST_CORRUPT",
        "50" => "PAGE_FAULT_IN_NONPAGED_AREA",
        "7A" => "KERNEL_DATA_INPAGE_ERROR",
        "7B" => "INACCESSIBLE_BOOT_DEVICE",
        "7E" => "SYSTEM_THREAD_EXCEPTION_NOT_HANDLED",
        "7F" => "UNEXPECTED_KERNEL_MODE_TRAP",
        "9F" => "DRIVER_POWER_STATE_FAILURE",
        "C2" => "BAD_POOL_CALLER",
        "D1" => "DRIVER_IRQL_NOT_LESS_OR_EQUAL",
        "EF" => "CRITICAL_PROCESS_DIED",
        "F4" => "CRITICAL_OBJECT_TERMINATION",
        "101" => "CLOCK_WATCHDOG_TIMEOUT",
        "109" => "CRITICAL_STRUCTURE_CORRUPTION",
        "116" => "VIDEO_TDR_FAILURE",
        "119" => "VIDEO_SCHEDULER_INTERNAL_ERROR",
        "124" => "WHEA_UNCORRECTABLE_ERROR",
        "133" => "DPC_WATCHDOG_VIOLATION",
        "139" => "KERNEL_SECURITY_CHECK_FAILURE",
        "154" => "UNEXPECTED_STORE_EXCEPTION",
        _ => "BUGCHECK_STOP_CODE",
    }
}

/// Returns `(cause_and_solution, microsoft_docs_url)` for a Windows BugCheck Stop Code.
pub fn bsod_solution_info(code: &str) -> (&'static str, &'static str) {
    let clean = code
        .trim()
        .trim_start_matches("0x")
        .trim_start_matches("0X")
        .trim_start_matches('0')
        .to_ascii_uppercase();
    match clean.as_str() {
        "A" => (
            "Driver de kernel acessou memória paginada em IRQL elevado.\n• Atualize drivers de rede, vídeo e chipset.\n• Execute 'sfc /scannow' e o Diagnóstico de Memória do Windows (mdsched.exe).\n• Desative temporariamente overclock de RAM/XMP.",
            "https://learn.microsoft.com/en-us/windows-hardware/drivers/debugger/bug-check-0xa--irql-not-less-or-equal",
        ),
        "1A" => (
            "Erro grave no gerenciador de memória física/virtual.\n• Execute o Diagnóstico de Memória do Windows (mdsched.exe) ou MemTest86.\n• Verifique os pentes de RAM e desative perfis XMP instáveis.\n• Atualize a BIOS/UEFI e verifique o disco com 'chkdsk /f'.",
            "https://learn.microsoft.com/en-us/windows-hardware/drivers/debugger/bug-check-0x1a--memory-management",
        ),
        "1E" => (
            "Exceção não tratada em modo kernel (geralmente driver incompatível ou corrupção).\n• Atualize ou reverta drivers instalados recentemente.\n• Verifique espaço livre no disco do sistema e atualize a BIOS.",
            "https://learn.microsoft.com/en-us/windows-hardware/drivers/debugger/bug-check-0x1e--kmode-exception-not-handled",
        ),
        "24" => (
            "Falha no sistema de arquivos NTFS (disco ou cabo SATA/NVMe).\n• Execute 'chkdsk C: /f /r' no Prompt como Administrador.\n• Verifique a saúde S.M.A.R.T. do disco na aba 'Saúde & Limpeza'.",
            "https://learn.microsoft.com/en-us/windows-hardware/drivers/debugger/bug-check-0x24--ntfs-file-system",
        ),
        "3B" => (
            "Exceção ao alternar de código de usuário para privilegiado (frequentemente driver de vídeo ou antivírus).\n• Faça instalação limpa do driver da GPU (NVIDIA/AMD/Intel).\n• Execute 'DISM /Online /Cleanup-Image /RestoreHealth' e 'sfc /scannow'.",
            "https://learn.microsoft.com/en-us/windows-hardware/drivers/debugger/bug-check-0x3b--system-service-exception",
        ),
        "50" => (
            "Acesso a memória do sistema inválida ou não paginada.\n• Teste a memória RAM (mdsched.exe) e o SSD/HDD (chkdsk /f).\n• Remova antivírus de terceiros conflitantes ou drivers antigos.",
            "https://learn.microsoft.com/en-us/windows-hardware/drivers/debugger/bug-check-0x50--page-fault-in-nonpaged-area",
        ),
        "7E" => (
            "Thread do sistema gerou uma exceção não capturada.\n• Atualize drivers de vídeo, áudio e placa-mãe.\n• Verifique espaço em disco e atualizações pendentes do Windows Update.",
            "https://learn.microsoft.com/en-us/windows-hardware/drivers/debugger/bug-check-0x7e--system-thread-exception-not-handled",
        ),
        "9F" => (
            "Driver não completou a transição de estado de energia (suspensão/hibernação).\n• Atualize drivers de chipset, GPU, Wi-Fi e controladores USB.\n• Desative a 'Inicialização Rápida' no Painel de Controle de Energia.",
            "https://learn.microsoft.com/en-us/windows-hardware/drivers/debugger/bug-check-0x9f--driver-power-state-failure",
        ),
        "D1" => (
            "Driver tentou acessar endereço de memória paginável em IRQL muito alto.\n• Atualize drivers de placa de rede (Realtek/Intel), Wi-Fi, VPN ou placa de vídeo.\n• Desinstale softwares de controle RGB/hardware antigos.",
            "https://learn.microsoft.com/en-us/windows-hardware/drivers/debugger/bug-check-0xd1--driver-irql-not-less-or-equal",
        ),
        "EF" => (
            "Um processo crítico do Windows (csrss, wininit, lsass, services) foi encerrado inesperadamente.\n• Execute 'DISM /Online /Cleanup-Image /RestoreHealth' e 'sfc /scannow'.\n• Verifique integridade do SSD/NVMe e faça varredura contra malware.",
            "https://learn.microsoft.com/en-us/windows-hardware/drivers/debugger/bug-check-0xef--critical-process-died",
        ),
        "101" => (
            "Um núcleo do processador deixou de responder a interrupções de clock.\n• Remova overclock/undervolt da CPU e atualize a BIOS da placa-mãe.\n• Verifique temperatura do processador e alimentação da fonte.",
            "https://learn.microsoft.com/en-us/windows-hardware/drivers/debugger/bug-check-0x101--clock-watchdog-timeout",
        ),
        "116" => (
            "A placa de vídeo (GPU) travou e não conseguiu se recuperar após reset do driver (TDR).\n• Reinstale o driver da GPU de forma limpa (DDU).\n• Verifique temperaturas da GPU, cabos PCIe da fonte e remova overclock de vídeo.",
            "https://learn.microsoft.com/en-us/windows-hardware/drivers/debugger/bug-check-0x116--video-tdr-failure",
        ),
        "124" => (
            "Erro fatal de hardware reportado pela CPU/PCIe (WHEA).\n• Remova qualquer overclock/undervolt de CPU/RAM imediatamente.\n• Atualize a BIOS/UEFI, verifique superaquecimento e teste fonte/memória.",
            "https://learn.microsoft.com/en-us/windows-hardware/drivers/debugger/bug-check-0x124--whea-uncorrectable-error",
        ),
        "133" => (
            "Uma rotina DPC do kernel demorou tempo demais para concluir.\n• Atualize drivers de armazenamento (NVMe/SATA AHCI), rede e placa de vídeo.\n• Verifique firmware do SSD.",
            "https://learn.microsoft.com/en-us/windows-hardware/drivers/debugger/bug-check-0x133--dpc-watchdog-violation",
        ),
        "139" => (
            "O kernel detectou corrupção em estrutura crítica de segurança (stack/list).\n• Atualize todos os drivers de dispositivos e o Windows Update.\n• Execute 'sfc /scannow' e teste os módulos de RAM.",
            "https://learn.microsoft.com/en-us/windows-hardware/drivers/debugger/bug-check-0x139--kernel-security-check-failure",
        ),
        "154" => (
            "Exceção inesperada no componente de armazenamento/cache de memória do kernel.\n• Verifique a saúde S.M.A.R.T. do SSD/HDD e execute 'chkdsk /f'.\n• Atualize o driver do controlador SATA/NVMe.",
            "https://learn.microsoft.com/en-us/windows-hardware/drivers/debugger/bug-check-0x154--unexpected-store-exception",
        ),
        _ => (
            "Erro crítico de parada do kernel do Windows (BugCheck).\n• Instale todas as atualizações do Windows Update e atualize drivers recentes.\n• Execute 'DISM /Online /Cleanup-Image /RestoreHealth' e 'sfc /scannow'.\n• Consulte o guia oficial da Microsoft para solução passo a passo.",
            "https://support.microsoft.com/windows/resolving-blue-screen-errors-in-windows-60b01860-58f2-be66-7516-5c45a66ae3c6",
        ),
    }
}

/// Parses a Windows Kernel Minidump (`PAGEDU64` / `PAGEDUMP`) header to extract its BugCheck Stop Code.
pub fn parse_minidump_stop_code(bytes: &[u8]) -> Option<(String, String)> {
    if bytes.len() < 0x40 {
        return None;
    }
    let sig = &bytes[0..8];
    if sig == b"PAGEDU64" || sig == b"PAGEDUMP" {
        let code = u32::from_le_bytes([bytes[0x38], bytes[0x39], bytes[0x3A], bytes[0x3B]]);
        if code != 0 {
            let hex = format!("0x{code:08X}");
            let name = decode_bugcheck_code(&hex).to_string();
            return Some((hex, name));
        }
    }
    None
}

fn extract_stop_code(msg: &str) -> String {
    for tok in msg.split(|c: char| !c.is_ascii_alphanumeric() && c != 'x' && c != 'X') {
        if (tok.starts_with("0x") || tok.starts_with("0X")) && tok.len() >= 4 && tok.len() <= 10 {
            return tok.to_string();
        }
    }
    "0x00000000".to_string()
}

fn scan_minidump_files() -> Vec<MinidumpFile> {
    let win_dir = std::env::var("WINDIR").unwrap_or_else(|_| r"C:\Windows".to_string());
    let dirs = [
        std::path::PathBuf::from(format!(r"{win_dir}\Minidump")),
        crate::mesa::get_mesa_dir().join("test_dumps"),
    ];
    let mut out = Vec::new();
    for dir in dirs {
        let Ok(rd) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in rd.flatten() {
            let p = entry.path();
            if !p.extension().map(|e| e.eq_ignore_ascii_case("dmp")).unwrap_or(false) {
                continue;
            }
            let size_kb = entry.metadata().map(|m| m.len().div_ceil(1024)).unwrap_or(0);
            let modified = entry
                .metadata()
                .and_then(|m| m.modified())
                .ok()
                .and_then(|st| st.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| {
                    let days = d.as_secs() / 86400;
                    format!("{}d atrás", secs_now_days().saturating_sub(days))
                })
                .unwrap_or_else(|| "—".to_string());

            let (stop_code, stop_name) = if let Ok(mut f) = std::fs::File::open(&p) {
                use std::io::Read;
                let mut hdr = [0u8; 64];
                if f.read_exact(&mut hdr).is_ok() {
                    match parse_minidump_stop_code(&hdr) {
                        Some((c, n)) => (Some(c), Some(n)),
                        None => (None, None),
                    }
                } else {
                    (None, None)
                }
            } else {
                (None, None)
            };

            out.push(MinidumpFile {
                file_name: entry.file_name().to_string_lossy().into_owned(),
                full_path: p.to_string_lossy().into_owned(),
                size_kb,
                modified,
                stop_code,
                stop_name,
            });
        }
    }
    out.sort_by(|a, b| b.file_name.cmp(&a.file_name));
    out
}

fn secs_now_days() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() / 86400)
        .unwrap_or(0)
}

fn parse_cim_output(raw: &str) -> (Vec<StabilityMetricPoint>, Vec<ReliabilityRecord>, Vec<BsodEvent>) {
    let mut metrics = Vec::new();
    let mut records = Vec::new();
    let mut bsods = Vec::new();

    for line in raw.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        if let Some(rest) = line.strip_prefix("M\t") {
            let parts: Vec<&str> = rest.split('\t').collect();
            if parts.len() >= 2 {
                let ts = parts[0].trim().to_string();
                let date_key = ts.get(0..10).unwrap_or(&ts).to_string();
                if let Ok(idx) = parts[1].trim().replace(',', ".").parse::<f32>() {
                    metrics.push(StabilityMetricPoint {
                        date_key,
                        timestamp: ts,
                        index: idx.clamp(1.0, 10.0),
                    });
                }
            }
        } else if let Some(rest) = line.strip_prefix("B\t") {
            let parts: Vec<&str> = rest.splitn(2, '\t').collect();
            if parts.len() >= 2 {
                let ts = parts[0].trim().to_string();
                let msg = parts[1].replace("\\n", "\n").trim().to_string();
                let code = extract_stop_code(&msg);
                let name = decode_bugcheck_code(&code).to_string();
                bsods.push(BsodEvent {
                    timestamp: ts,
                    stop_code: code,
                    stop_name: name,
                    message: msg,
                });
            }
        } else if let Some(rest) = line.strip_prefix("R\t") {
            let parts: Vec<&str> = rest.splitn(6, '\t').collect();
            if parts.len() >= 6 {
                let ts = parts[0].trim().to_string();
                let date_key = ts.get(0..10).unwrap_or(&ts).to_string();
                let source = parts[1].trim().to_string();
                let event_id = parts[2].trim().parse::<u32>().unwrap_or(0);
                let product = if parts[3].trim().is_empty() {
                    source.clone()
                } else {
                    parts[3].trim().to_string()
                };
                let logfile = parts[4].trim().to_string();
                let message = parts[5].replace("\\n", "\n").trim().to_string();
                let category = classify_record(&source, event_id, &message);
                let summary = summarize_record(&source, &product, category, &message);
                records.push(ReliabilityRecord {
                    date_key,
                    timestamp: ts,
                    source_name: source,
                    product_name: product,
                    event_id,
                    summary,
                    message,
                    logfile,
                    category,
                });
            }
        }
    }
    (metrics, records, bsods)
}

type ReliabilityFetchResult = Result<
    (
        Vec<StabilityMetricPoint>,
        Vec<ReliabilityRecord>,
        Vec<BsodEvent>,
        Vec<MinidumpFile>,
    ),
    String,
>;

fn fetch_windows_reliability_data() -> ReliabilityFetchResult {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    let ps_script = r#"
[Console]::OutputEncoding = [System.Text.Encoding]::UTF8
$inv = [System.Globalization.CultureInfo]::InvariantCulture
try {
    Get-CimInstance -ClassName Win32_ReliabilityStabilityMetrics -ErrorAction SilentlyContinue |
      Sort-Object TimeGenerated |
      ForEach-Object {
        if ($_.TimeGenerated -and $null -ne $_.SystemStabilityIndex) {
          $ts = $_.TimeGenerated.ToString('yyyy-MM-dd HH:mm:ss', $inv)
          $val = ([double]$_.SystemStabilityIndex).ToString('0.###', $inv)
          Write-Output "M`t$ts`t$val"
        }
      }
    Get-CimInstance -ClassName Win32_ReliabilityRecords -ErrorAction SilentlyContinue |
      Select-Object -First 600 |
      ForEach-Object {
        if ($_.TimeGenerated) {
          $ts = $_.TimeGenerated.ToString('yyyy-MM-dd HH:mm:ss', $inv)
          $src = if ($_.SourceName) { $_.SourceName -replace '[\r\n\t]+',' ' } else { 'Windows' }
          $eid = if ($null -ne $_.EventIdentifier) { $_.EventIdentifier } else { 0 }
          $prd = if ($_.ProductName) { $_.ProductName -replace '[\r\n\t]+',' ' } else { '' }
          $log = if ($_.Logfile) { $_.Logfile -replace '[\r\n\t]+',' ' } else { 'Application' }
          $msg = if ($_.Message) { ($_.Message -replace '\r?\n','\n') -replace '\t',' ' } else { '' }
          Write-Output "R`t$ts`t$src`t$eid`t$prd`t$log`t$msg"
        }
      }
    Get-WinEvent -FilterHashtable @{LogName='System'; ProviderName='Microsoft-Windows-WER-SystemErrorReporting','BugCheck'; Id=1001} -MaxEvents 30 -ErrorAction SilentlyContinue |
      ForEach-Object {
        $ts = $_.TimeCreated.ToString('yyyy-MM-dd HH:mm:ss', $inv)
        $msg = if ($_.Message) { ($_.Message -replace '\r?\n','\n') -replace '\t',' ' } else { '' }
        Write-Output "B`t$ts`t$msg"
      }
} catch {
    Write-Error $_.Exception.Message
}
"#;

    let output = std::process::Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-Command", ps_script])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|e| format!("Falha ao consultar WMI/CIM: {e}"))?;

    let stdout = String::from_utf8_lossy(&output.stdout);
    let (metrics, records, bsods) = parse_cim_output(&stdout);
    let minidumps = scan_minidump_files();
    if metrics.is_empty() && records.is_empty() && bsods.is_empty() && !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(format!("Erro ao consultar Monitor de Confiabilidade: {}", stderr.trim()));
    }
    Ok((metrics, records, bsods, minidumps))
}

fn xml_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            _ => out.push(c),
        }
    }
    out
}

// ---------------------------------------------------------------------------
// State Methods & UI
// ---------------------------------------------------------------------------

impl ReliabilityState {
    pub fn reload(&mut self) {
        self.initialized = true;
        {
            let mut st = self.shared.lock().unwrap_or_else(|e| e.into_inner());
            if st.loading {
                return;
            }
            st.loading = true;
            st.error = None;
        }
        let shared = Arc::clone(&self.shared);
        std::thread::Builder::new()
            .name("taskmgr-reliability".into())
            .spawn(move || {
                let res = fetch_windows_reliability_data();
                let mut st = shared.lock().unwrap_or_else(|e| e.into_inner());
                st.loading = false;
                st.loaded = true;
                match res {
                    Ok((metrics, records, bsods, minidumps)) => {
                        st.metrics = metrics;
                        st.records = records;
                        st.bsod_events = bsods;
                        st.minidumps = minidumps;
                        st.error = None;
                    }
                    Err(e) => {
                        st.error = Some(e);
                    }
                }
            })
            .ok();
    }

    pub fn save_history_xml(&self) -> Result<String, String> {
        let st = self.shared.lock().unwrap_or_else(|e| e.into_inner());
        let lt = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
        let stamp = format!(
            "{:04}{:02}{:02}_{:02}{:02}{:02}",
            lt.wYear, lt.wMonth, lt.wDay, lt.wHour, lt.wMinute, lt.wSecond
        );

        let mut xml = String::with_capacity(16_384);
        xml.push_str("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<ReliabilityHistory>\n  <StabilityMetrics>\n");
        for m in &st.metrics {
            let _ = writeln!(
                xml,
                "    <Metric TimeGenerated=\"{}\" SystemStabilityIndex=\"{:.3}\" />",
                xml_escape(&m.timestamp),
                m.index
            );
        }
        xml.push_str("  </StabilityMetrics>\n  <ReliabilityRecords>\n");
        for r in &st.records {
            let _ = writeln!(
                xml,
                "    <Record TimeGenerated=\"{}\" Source=\"{}\" Product=\"{}\" EventId=\"{}\" Category=\"{:?}\">\n      <Message>{}</Message>\n    </Record>",
                xml_escape(&r.timestamp),
                xml_escape(&r.source_name),
                xml_escape(&r.product_name),
                r.event_id,
                r.category,
                xml_escape(&r.message),
            );
        }
        xml.push_str("  </ReliabilityRecords>\n</ReliabilityHistory>\n");

        let dir = crate::mesa::get_mesa_dir().join("reports");
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let path = dir.join(format!("reliability_history_{stamp}.xml"));
        std::fs::write(&path, xml).map_err(|e| e.to_string())?;
        Ok(path.to_string_lossy().into_owned())
    }

    fn sync_buckets(&mut self) {
        let st = self.shared.lock().unwrap_or_else(|e| e.into_inner());
        let sig = st.metrics.len().wrapping_mul(31) ^ st.records.len();
        if sig != self.last_snapshot_len || self.view_mode != self.last_view_mode {
            self.buckets = build_buckets(&st.metrics, &st.records, self.view_mode);
            self.last_snapshot_len = sig;
            self.last_view_mode = self.view_mode;
            if !self.buckets.is_empty() {
                self.selected_bucket_idx = Some(self.buckets.len() - 1);
            } else {
                self.selected_bucket_idx = None;
            }
        }
    }

    pub fn ui(&mut self, ui: &mut egui::Ui, global_search: &str, toast: &mut Option<String>) {
        if !self.initialized {
            self.reload();
        }
        self.sync_buckets();

        let (loading, err_msg, total_records) = {
            let st = self.shared.lock().unwrap_or_else(|e| e.into_inner());
            (st.loading, st.error.clone(), st.records.len())
        };

        // Top Header Bar (matches perfmon /rel controls in Fluent Design)
        egui::Frame::new()
            .fill(theme::title_bg())
            .inner_margin(egui::Margin::symmetric(16, 10))
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        egui::RichText::new(i18n::tr3(
                            "Monitor de Confiabilidade",
                            "Reliability Monitor",
                            "Monitor de confiabilidad",
                        ))
                        .size(18.0)
                        .strong(),
                    );
                    ui.add_space(16.0);
                    ui.label(
                        egui::RichText::new(i18n::tr3("Exibir por:", "View by:", "Ver por:"))
                            .size(12.5)
                            .color(theme::text_dim()),
                    );
                    ui.selectable_value(
                        &mut self.view_mode,
                        ReliabilityViewMode::Days,
                        i18n::tr3("Dias", "Days", "Días"),
                    );
                    ui.selectable_value(
                        &mut self.view_mode,
                        ReliabilityViewMode::Weeks,
                        i18n::tr3("Semanas", "Weeks", "Semanas"),
                    );

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if theme::fluent_button_ex(
                            ui,
                            "\u{E72C}",
                            Some(theme::accent_color()),
                            if loading { "Carregando..." } else { "Atualizar" },
                            !loading,
                            BtnKind::Primary,
                        )
                        .clicked()
                        {
                            self.reload();
                        }
                        if theme::fluent_button(
                            ui,
                            "\u{E74E}",
                            i18n::tr3("Salvar histórico (XML)", "Save history (XML)", "Guardar historial (XML)"),
                            total_records > 0,
                        )
                        .clicked()
                        {
                            match self.save_history_xml() {
                                Ok(p) => *toast = Some(format!("XML: {p}")),
                                Err(e) => *toast = Some(format!("Erro: {e}")),
                            }
                        }
                        if theme::fluent_button(
                            ui,
                            "\u{E8F1}",
                            i18n::tr3("Todos os relatórios", "All problem reports", "Todos los informes"),
                            total_records > 0,
                        )
                        .clicked()
                        {
                            self.show_all_problems = true;
                        }
                        if theme::fluent_button(
                            ui,
                            "\u{E946}",
                            i18n::tr3("Verificar soluções", "Check for solutions", "Buscar soluciones"),
                            true,
                        )
                        .clicked()
                        {
                            let _ = crate::native::run_command("control /name Microsoft.ActionCenter /page pageReliabilityView");
                        }
                    });
                });
            });

        if loading && self.buckets.is_empty() {
            ui.add_space(40.0);
            ui.vertical_centered(|ui| {
                ui.spinner();
                ui.add_space(8.0);
                ui.label(
                    egui::RichText::new(i18n::tr3(
                        "Consultando histórico de confiabilidade do Windows (WMI/RAC)...",
                        "Querying Windows Reliability History (WMI/RAC)...",
                        "Consultando historial de confiabilidad de Windows (WMI/RAC)...",
                    ))
                    .size(13.5)
                    .color(theme::accent_color()),
                );
            });
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(200));
            return;
        }

        if let Some(err) = err_msg {
            ui.add_space(16.0);
            ui.horizontal(|ui| {
                ui.add_space(16.0);
                ui.label(egui::RichText::new(err).color(theme::danger_color()));
            });
            return;
        }

        if self.buckets.is_empty() {
            ui.add_space(32.0);
            ui.vertical_centered(|ui| {
                ui.label(
                    egui::RichText::new(i18n::tr3(
                        "Nenhum registro de confiabilidade encontrado no Windows (RAC).",
                        "No Windows Reliability (RAC) records found.",
                        "No se encontraron registros de confiabilidad de Windows (RAC).",
                    ))
                    .size(13.5)
                    .color(theme::text_dim()),
                );
            });
            return;
        }

        // Main Split: Top = Stability Graph + 5 Event Tracks | Bottom = Details of Selected Day/Week
        egui::ScrollArea::vertical()
            .id_salt("reliability_main_vscroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.add_space(8.0);
                self.ui_graph_and_tracks(ui);
                ui.add_space(12.0);
                self.ui_selected_details(ui, global_search);
                ui.add_space(12.0);
                self.ui_bsod_inspector(ui, toast);
                ui.add_space(16.0);
            });

        // Technical Details Modal
        self.ui_technical_details_modal(ui.ctx(), toast);

        // BSOD Solution Modal
        self.ui_bsod_solution_modal(ui.ctx(), toast);

        // View All Problem Reports Modal
        self.ui_all_problems_modal(ui.ctx());
    }

    fn ui_graph_and_tracks(&mut self, ui: &mut egui::Ui) {
        let label_col_w = 185.0f32;
        let date_hdr_h = 26.0f32;
        let graph_h = 150.0f32;
        let track_h = 26.0f32;
        let total_h = date_hdr_h + graph_h + track_h * 5.0;

        let n = self.buckets.len();
        let avail_w = (ui.available_width() - 32.0).max(500.0);
        let plot_avail_w = (avail_w - label_col_w).max(300.0);
        let col_w = (plot_avail_w / (n.max(1) as f32)).clamp(46.0, 82.0);
        let content_w = (col_w * n as f32).max(plot_avail_w);

        let sel_idx = self.selected_bucket_idx.unwrap_or(n.saturating_sub(1));
        let sel_score = self.buckets.get(sel_idx).map(|b| b.stability).unwrap_or(10.0);

        ui.horizontal(|ui| {
            ui.add_space(16.0);
            egui::Frame::new()
                .fill(theme::panel_bg())
                .corner_radius(8.0)
                .stroke(Stroke::new(1.0, theme::grid_line()))
                .inner_margin(egui::Margin::same(0))
                .show(ui, |ui| {
                    ui.set_min_width(avail_w);
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 0.0;

                        // LEFT FIXED COLUMN: Stability Index badge + Y-axis (1..10) + 5 Track Labels
                        let (left_rect, _) = ui.allocate_exact_size(
                            egui::vec2(label_col_w, total_h),
                            Sense::hover(),
                        );
                        let lp = ui.painter_at(left_rect);
                        lp.rect_filled(left_rect, 0.0, theme::title_bg());

                        // Top-left header cell: Stability Index value
                        let score_col = if sel_score >= 7.5 {
                            theme::success_color()
                        } else if sel_score >= 4.5 {
                            Color32::from_rgb(0xfc, 0xc4, 0x19)
                        } else {
                            Color32::from_rgb(0xff, 0x6b, 0x6b)
                        };
                        lp.text(
                            Pos2::new(left_rect.left() + 12.0, left_rect.top() + date_hdr_h * 0.5),
                            Align2::LEFT_CENTER,
                            format!(
                                "{}: {:.2}",
                                i18n::tr3("Índice", "Index", "Índice"),
                                sel_score
                            ),
                            FontId::proportional(12.5),
                            score_col,
                        );
                        lp.line_segment(
                            [
                                Pos2::new(left_rect.left(), left_rect.top() + date_hdr_h),
                                Pos2::new(left_rect.right(), left_rect.top() + date_hdr_h),
                            ],
                            Stroke::new(1.0, theme::grid_line()),
                        );

                        // Y-axis ticks (10, 8, 6, 4, 2, 1) aligned to graph_h
                        let graph_top = left_rect.top() + date_hdr_h + 10.0;
                        let graph_bot = left_rect.top() + date_hdr_h + graph_h - 10.0;
                        for val in [10u32, 8, 6, 4, 2, 1] {
                            let frac = (10.0 - val as f32) / 9.0;
                            let y = graph_top + frac * (graph_bot - graph_top);
                            lp.text(
                                Pos2::new(left_rect.right() - 10.0, y),
                                Align2::RIGHT_CENTER,
                                val.to_string(),
                                FontId::monospace(10.5),
                                theme::text_dim(),
                            );
                        }
                        lp.text(
                            Pos2::new(left_rect.left() + 12.0, graph_top + (graph_bot - graph_top) * 0.5),
                            Align2::LEFT_CENTER,
                            i18n::tr3("Estabilidade\n(1 a 10)", "Stability\n(1 to 10)", "Estabilidad\n(1 a 10)"),
                            FontId::proportional(11.5),
                            theme::text_dim(),
                        );

                        // 5 Track Labels
                        let tracks = [
                            EventCategory::AppFailure,
                            EventCategory::WindowsFailure,
                            EventCategory::MiscFailure,
                            EventCategory::Warning,
                            EventCategory::Information,
                        ];
                        let tracks_top = left_rect.top() + date_hdr_h + graph_h;
                        for (ti, cat) in tracks.iter().enumerate() {
                            let y0 = tracks_top + ti as f32 * track_h;
                            lp.line_segment(
                                [Pos2::new(left_rect.left(), y0), Pos2::new(left_rect.right(), y0)],
                                Stroke::new(1.0, theme::grid_line()),
                            );
                            lp.text(
                                Pos2::new(left_rect.left() + 12.0, y0 + track_h * 0.5),
                                Align2::LEFT_CENTER,
                                cat.label(),
                                FontId::proportional(11.5),
                                theme::text_color(),
                            );
                        }
                        // Right divider of label column
                        lp.line_segment(
                            [left_rect.right_top(), left_rect.right_bottom()],
                            Stroke::new(1.0, theme::grid_line()),
                        );

                        // RIGHT SCROLLABLE TIMELINE (Graph + 5 Aligned Tracks)
                        egui::ScrollArea::horizontal()
                            .id_salt("reliability_timeline_hscroll")
                            .max_width(plot_avail_w)
                            .stick_to_right(true)
                            .show(ui, |ui| {
                                let (rect, resp) = ui.allocate_exact_size(
                                    egui::vec2(content_w, total_h),
                                    Sense::click(),
                                );
                                let p = ui.painter_at(rect);

                                // Click selects date column
                                if resp.clicked()
                                    && let Some(pos) = resp.interact_pointer_pos()
                                {
                                    let rel_x = (pos.x - rect.left()).max(0.0);
                                    let col = ((rel_x / col_w) as usize).min(n.saturating_sub(1));
                                    self.selected_bucket_idx = Some(col);
                                }

                                let sel = self.selected_bucket_idx.unwrap_or(n.saturating_sub(1));

                                // Selected column highlight strip (exact perfmon /rel blue vertical band)
                                let sel_x0 = rect.left() + sel as f32 * col_w;
                                let sel_rect = Rect::from_min_size(
                                    Pos2::new(sel_x0, rect.top()),
                                    egui::vec2(col_w, total_h),
                                );
                                p.rect_filled(
                                    sel_rect,
                                    0.0,
                                    Color32::from_rgba_unmultiplied(0x60, 0xcd, 0xff, 26),
                                );
                                p.rect_stroke(
                                    sel_rect,
                                    0.0,
                                    Stroke::new(1.0, Color32::from_rgba_unmultiplied(0x60, 0xcd, 0xff, 110)),
                                    egui::StrokeKind::Inside,
                                );

                                // Date header row
                                let hdr_bot = rect.top() + date_hdr_h;
                                p.line_segment(
                                    [Pos2::new(rect.left(), hdr_bot), Pos2::new(rect.right(), hdr_bot)],
                                    Stroke::new(1.0, theme::grid_line()),
                                );
                                for (i, b) in self.buckets.iter().enumerate() {
                                    let cx = rect.left() + (i as f32 + 0.5) * col_w;
                                    let x_edge = rect.left() + i as f32 * col_w;
                                    if i > 0 {
                                        p.line_segment(
                                            [Pos2::new(x_edge, rect.top()), Pos2::new(x_edge, rect.bottom())],
                                            Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 14)),
                                        );
                                    }
                                    p.text(
                                        Pos2::new(cx, rect.top() + date_hdr_h * 0.5),
                                        Align2::CENTER_CENTER,
                                        &b.label,
                                        FontId::monospace(11.0),
                                        if i == sel { theme::accent_color() } else { theme::text_dim() },
                                    );
                                }

                                // Horizontal grid lines for 10, 8, 6, 4, 2, 1
                                let g_top = hdr_bot + 10.0;
                                let g_bot = hdr_bot + graph_h - 10.0;
                                for val in [10u32, 8, 6, 4, 2, 1] {
                                    let frac = (10.0 - val as f32) / 9.0;
                                    let y = g_top + frac * (g_bot - g_top);
                                    p.line_segment(
                                        [Pos2::new(rect.left(), y), Pos2::new(rect.right(), y)],
                                        Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 18)),
                                    );
                                }

                                // Stability Index curve points
                                let pts: Vec<Pos2> = self
                                    .buckets
                                    .iter()
                                    .enumerate()
                                    .map(|(i, b)| {
                                        let cx = rect.left() + (i as f32 + 0.5) * col_w;
                                        let frac = (10.0 - b.stability.clamp(1.0, 10.0)) / 9.0;
                                        let y = g_top + frac * (g_bot - g_top);
                                        Pos2::new(cx, y)
                                    })
                                    .collect();

                                // Translucent quad-strip fill under stability curve
                                if pts.len() >= 2 {
                                    let fill_top = Color32::from_rgba_unmultiplied(0x17, 0xa5, 0xd6, 65);
                                    let fill_bot = Color32::from_rgba_unmultiplied(0x17, 0xa5, 0xd6, 8);
                                    let mut mesh = Mesh::default();
                                    for pt in &pts {
                                        mesh.vertices.push(Vertex {
                                            pos: *pt,
                                            uv: egui::pos2(0.0, 0.0),
                                            color: fill_top,
                                        });
                                        mesh.vertices.push(Vertex {
                                            pos: Pos2::new(pt.x, g_bot),
                                            uv: egui::pos2(0.0, 0.0),
                                            color: fill_bot,
                                        });
                                    }
                                    for i in 0..(pts.len() - 1) {
                                        let a = (i * 2) as u32;
                                        mesh.indices.extend_from_slice(&[a, a + 1, a + 2, a + 1, a + 3, a + 2]);
                                    }
                                    p.add(egui::Shape::mesh(mesh));
                                    p.add(egui::Shape::line(pts.clone(), Stroke::new(2.2, theme::accent_color())));
                                }

                                // Curve nodes
                                for (i, pt) in pts.iter().enumerate() {
                                    let r = if i == sel { 4.5 } else { 3.0 };
                                    let fill = if i == sel { Color32::WHITE } else { theme::accent_color() };
                                    p.circle_filled(*pt, r, fill);
                                    p.circle_stroke(*pt, r, Stroke::new(1.2, Color32::from_rgb(0x00, 0x5a, 0x9e)));
                                }

                                // 5 Event Track Rows
                                let tracks_y0 = hdr_bot + graph_h;
                                for ti in 0..5 {
                                    let y0 = tracks_y0 + ti as f32 * track_h;
                                    let cy = y0 + track_h * 0.5;
                                    p.line_segment(
                                        [Pos2::new(rect.left(), y0), Pos2::new(rect.right(), y0)],
                                        Stroke::new(1.0, theme::grid_line()),
                                    );
                                    for (i, b) in self.buckets.iter().enumerate() {
                                        let cnt = b.counts[ti];
                                        if cnt == 0 {
                                            continue;
                                        }
                                        let cx = rect.left() + (i as f32 + 0.5) * col_w;
                                        draw_reliability_badge(&p, Pos2::new(cx, cy), ti, cnt);
                                    }
                                }
                            });
                    });
                });
        });
    }

    fn ui_selected_details(&mut self, ui: &mut egui::Ui, global_search: &str) {
        let Some(idx) = self.selected_bucket_idx else {
            return;
        };
        let Some(bucket) = self.buckets.get(idx).cloned() else {
            return;
        };

        let q = global_search.trim().to_ascii_lowercase();
        let filtered: Vec<&ReliabilityRecord> = bucket
            .records
            .iter()
            .filter(|r| {
                q.is_empty()
                    || r.product_name.to_ascii_lowercase().contains(&q)
                    || r.source_name.to_ascii_lowercase().contains(&q)
                    || r.summary.to_ascii_lowercase().contains(&q)
                    || r.message.to_ascii_lowercase().contains(&q)
            })
            .collect();

        let criticals: Vec<&ReliabilityRecord> = filtered.iter().copied().filter(|r| r.category.is_critical()).collect();
        let warnings: Vec<&ReliabilityRecord> = filtered.iter().copied().filter(|r| r.category == EventCategory::Warning).collect();
        let infos: Vec<&ReliabilityRecord> = filtered.iter().copied().filter(|r| r.category == EventCategory::Information).collect();

        let avail_w = (ui.available_width() - 32.0).max(500.0);

        ui.horizontal(|ui| {
            ui.add_space(16.0);
            ui.vertical(|ui| {
                ui.set_min_width(avail_w);
                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new(format!(
                            "{}: {}  —  {}: {:.2} / 10",
                            i18n::tr3("Detalhes da Confiabilidade", "Reliability Details", "Detalles de confiabilidad"),
                            bucket.full_label,
                            i18n::tr3("Índice", "Index", "Índice"),
                            bucket.stability,
                        ))
                        .size(14.5)
                        .strong()
                        .color(theme::accent_color()),
                    );
                });
                ui.add_space(8.0);

                // Section 1: Critical Events
                self.render_detail_section(
                    ui,
                    avail_w,
                    i18n::tr3("Eventos críticos", "Critical events", "Eventos críticos"),
                    Color32::from_rgb(0xff, 0x5c, 0x5c),
                    "✖",
                    &criticals,
                    true,
                );
                ui.add_space(8.0);

                // Section 2: Warnings
                self.render_detail_section(
                    ui,
                    avail_w,
                    i18n::tr3("Avisos", "Warnings", "Advertencias"),
                    Color32::from_rgb(0xfc, 0xc4, 0x19),
                    "⚠",
                    &warnings,
                    false,
                );
                ui.add_space(8.0);

                // Section 3: Informational Events
                self.render_detail_section(
                    ui,
                    avail_w,
                    i18n::tr3("Eventos informativos", "Informational events", "Eventos informativos"),
                    Color32::from_rgb(0x60, 0xcd, 0xff),
                    "ℹ",
                    &infos,
                    false,
                );
            });
        });
    }

    #[allow(clippy::too_many_arguments)]
    fn render_detail_section(
        &mut self,
        ui: &mut egui::Ui,
        width: f32,
        title: &str,
        accent: Color32,
        badge: &str,
        rows: &[&ReliabilityRecord],
        is_crit: bool,
    ) {
        let expanded = if is_crit {
            &mut self.critical_expanded
        } else if badge == "⚠" {
            &mut self.warnings_expanded
        } else {
            &mut self.info_expanded
        };

        egui::Frame::new()
            .fill(theme::panel_bg())
            .corner_radius(6.0)
            .stroke(Stroke::new(1.0, theme::grid_line()))
            .inner_margin(egui::Margin::symmetric(12, 8))
            .show(ui, |ui| {
                ui.set_min_width(width - 24.0);
                ui.horizontal(|ui| {
                    let arrow = if *expanded { "▾" } else { "▸" };
                    if ui
                        .add(
                            egui::Button::new(
                                egui::RichText::new(format!("{arrow}  {badge} {title} ({})", rows.len()))
                                    .strong()
                                    .size(13.0)
                                    .color(accent),
                            )
                            .frame(false),
                        )
                        .clicked()
                    {
                        *expanded = !*expanded;
                    }
                });

                if !*expanded {
                    return;
                }

                if rows.is_empty() {
                    ui.label(
                        egui::RichText::new(i18n::tr3(
                            "Nenhum evento nesta categoria para o período selecionado.",
                            "No events in this category for the selected period.",
                            "No hay eventos en esta categoría para el período seleccionado.",
                        ))
                        .size(11.5)
                        .color(theme::text_dim()),
                    );
                    return;
                }

                ui.add_space(4.0);
                let font = FontId::proportional(12.0);
                let mut open_rec: Option<ReliabilityRecord> = None;

                egui::Grid::new(format!("rel_sec_{title}"))
                    .striped(true)
                    .min_col_width(90.0)
                    .spacing([12.0, 4.0])
                    .show(ui, |ui| {
                        ui.label(egui::RichText::new(i18n::tr3("Origem", "Source", "Origen")).strong().size(12.0));
                        ui.label(egui::RichText::new(i18n::tr3("Resumo", "Summary", "Resumen")).strong().size(12.0));
                        ui.label(egui::RichText::new(i18n::tr3("Data", "Date", "Fecha")).strong().size(12.0));
                        ui.label(egui::RichText::new(i18n::tr3("Ação", "Action", "Acción")).strong().size(12.0));
                        ui.end_row();

                        for r in rows.iter().take(60) {
                            let src_t = crate::procs::ellipsize(ui, &r.product_name, &font, 180.0);
                            let sum_t = crate::procs::ellipsize(ui, &r.summary, &font, (width - 520.0).max(160.0));
                            ui.label(egui::RichText::new(src_t).size(12.0)).on_hover_text(&r.product_name);
                            ui.label(egui::RichText::new(sum_t).size(12.0).color(theme::text_dim()))
                                .on_hover_text(&r.summary);
                            ui.label(egui::RichText::new(&r.timestamp).monospace().size(11.0).color(theme::text_dim()));
                            if ui
                                .link(i18n::tr3(
                                    "Exibir detalhes técnicos",
                                    "View technical details",
                                    "Ver detalles técnicos",
                                ))
                                .clicked()
                            {
                                open_rec = Some((*r).clone());
                            }
                            ui.end_row();
                        }
                    });

                if let Some(rec) = open_rec {
                    self.selected_detail = Some(rec);
                }
            });
    }

    fn ui_technical_details_modal(&mut self, ctx: &egui::Context, toast: &mut Option<String>) {
        let Some(rec) = self.selected_detail.clone() else {
            return;
        };
        let mut open = true;
        egui::Window::new(i18n::tr3(
            "Detalhes Técnicos do Problema",
            "Problem Technical Details",
            "Detalles Técnicos del Problema",
        ))
        .open(&mut open)
        .default_size([620.0, 440.0])
        .resizable(true)
        .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
        .show(ctx, |ui| {
            egui::Grid::new("rel_tech_kv")
                .min_col_width(120.0)
                .spacing([10.0, 5.0])
                .show(ui, |ui| {
                    ui.label(egui::RichText::new(i18n::tr3("Origem:", "Source:", "Origen:")).strong());
                    ui.label(&rec.product_name);
                    ui.end_row();

                    ui.label(egui::RichText::new(i18n::tr3("Provedor:", "Provider:", "Proveedor:")).strong());
                    ui.label(&rec.source_name);
                    ui.end_row();

                    ui.label(egui::RichText::new(i18n::tr3("Categoria:", "Category:", "Categoría:")).strong());
                    ui.label(rec.category.label());
                    ui.end_row();

                    ui.label(egui::RichText::new(i18n::tr3("Data/Hora:", "Timestamp:", "Fecha/Hora:")).strong());
                    ui.label(egui::RichText::new(&rec.timestamp).monospace());
                    ui.end_row();

                    ui.label(egui::RichText::new("Event ID / Log:").strong());
                    ui.label(egui::RichText::new(format!("{} ({})", rec.event_id, rec.logfile)).monospace());
                    ui.end_row();
                });

            ui.add_space(8.0);
            ui.label(
                egui::RichText::new(i18n::tr3("Descrição Técnica", "Technical Description", "Descripción Técnica"))
                    .strong()
                    .color(theme::accent_color()),
            );
            ui.separator();

            egui::ScrollArea::vertical()
                .max_height(210.0)
                .show(ui, |ui| {
                    let mut text = rec.message.clone();
                    ui.add(
                        egui::TextEdit::multiline(&mut text)
                            .font(FontId::monospace(11.5))
                            .desired_width(f32::INFINITY)
                            .interactive(false),
                    );
                });

            ui.add_space(10.0);
            ui.horizontal(|ui| {
                if theme::fluent_button(
                    ui,
                    "\u{E8C8}",
                    i18n::tr3("Copiar para área de transferência", "Copy to clipboard", "Copiar al portapapeles"),
                    true,
                )
                .clicked()
                {
                    let full = format!(
                        "Origem: {}\nProvedor: {}\nData: {}\nEvent ID: {} ({})\nResumo: {}\n\n{}",
                        rec.product_name, rec.source_name, rec.timestamp, rec.event_id, rec.logfile, rec.summary, rec.message
                    );
                    ctx.copy_text(full);
                    *toast = Some(i18n::tr3("Detalhes copiados!", "Details copied!", "¡Detalles copiados!").into());
                }
                if theme::fluent_button_ex(
                    ui,
                    "\u{E721}",
                    Some(theme::accent_color()),
                    i18n::tr3("Pesquisar solução online", "Search solution online", "Buscar solución en línea"),
                    true,
                    BtnKind::Primary,
                )
                .clicked()
                {
                    crate::native::search_online(&format!(
                        "{} {} event {} windows",
                        rec.product_name, rec.source_name, rec.event_id
                    ));
                }
            });
        });

        if !open {
            self.selected_detail = None;
        }
    }

    fn ui_all_problems_modal(&mut self, ctx: &egui::Context) {
        if !self.show_all_problems {
            return;
        }
        let records: Vec<ReliabilityRecord> = {
            let st = self.shared.lock().unwrap_or_else(|e| e.into_inner());
            st.records
                .iter()
                .filter(|r| r.category.is_critical() || r.category == EventCategory::Warning)
                .cloned()
                .collect()
        };

        let mut open = true;
        let mut pick_detail: Option<ReliabilityRecord> = None;

        egui::Window::new(i18n::tr3(
            "Todos os Relatórios de Problemas",
            "All Problem Reports",
            "Todos los Informes de Problemas",
        ))
        .open(&mut open)
        .default_size([760.0, 480.0])
        .resizable(true)
        .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
        .show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.label(t("Filtro:"));
                ui.add(
                    egui::TextEdit::singleline(&mut self.all_problems_filter)
                        .desired_width(280.0)
                        .hint_text("App, erro, Event ID..."),
                );
                ui.label(
                    egui::RichText::new(format!("({} registros)", records.len()))
                        .size(11.5)
                        .color(theme::text_dim()),
                );
            });
            ui.separator();

            let q = self.all_problems_filter.trim().to_ascii_lowercase();
            let font = FontId::proportional(11.5);
            egui::ScrollArea::vertical().show(ui, |ui| {
                egui::Grid::new("rel_all_probs_grid")
                    .striped(true)
                    .spacing([10.0, 4.0])
                    .show(ui, |ui| {
                        ui.label(egui::RichText::new(i18n::tr3("Origem", "Source", "Origen")).strong());
                        ui.label(egui::RichText::new(i18n::tr3("Categoria", "Category", "Categoría")).strong());
                        ui.label(egui::RichText::new(i18n::tr3("Resumo", "Summary", "Resumen")).strong());
                        ui.label(egui::RichText::new(i18n::tr3("Data", "Date", "Fecha")).strong());
                        ui.label(egui::RichText::new(i18n::tr3("Detalhes", "Details", "Detalles")).strong());
                        ui.end_row();

                        for r in &records {
                            if !q.is_empty()
                                && !r.product_name.to_ascii_lowercase().contains(&q)
                                && !r.summary.to_ascii_lowercase().contains(&q)
                                && !r.event_id.to_string().contains(&q)
                            {
                                continue;
                            }
                            let col = if r.category.is_critical() {
                                Color32::from_rgb(0xff, 0x6b, 0x6b)
                            } else {
                                Color32::from_rgb(0xfc, 0xc4, 0x19)
                            };
                            ui.label(crate::procs::ellipsize(ui, &r.product_name, &font, 140.0));
                            ui.label(egui::RichText::new(r.category.label()).color(col).size(11.5));
                            ui.label(crate::procs::ellipsize(ui, &r.summary, &font, 230.0));
                            ui.label(egui::RichText::new(&r.timestamp).monospace().size(11.0).color(theme::text_dim()));
                            if ui.link(i18n::tr3("Abrir", "Open", "Abrir")).clicked() {
                                pick_detail = Some(r.clone());
                            }
                            ui.end_row();
                        }
                    });
            });
        });

        self.show_all_problems = open;
        if let Some(d) = pick_detail {
            self.selected_detail = Some(d);
        }
    }

    fn ui_bsod_inspector(&mut self, ui: &mut egui::Ui, toast: &mut Option<String>) {
        let (bsods, dumps) = {
            let st = self.shared.lock().unwrap_or_else(|e| e.into_inner());
            (st.bsod_events.clone(), st.minidumps.clone())
        };
        let avail_w = (ui.available_width() - 32.0).max(500.0);
        let win_dir = std::env::var("WINDIR").unwrap_or_else(|_| r"C:\Windows".to_string());
        let dump_dir = format!(r"{win_dir}\Minidump");
        let mut open_sol: Option<(String, String, String)> = None;

        ui.horizontal(|ui| {
            ui.add_space(16.0);
            egui::Frame::new()
                .fill(theme::panel_bg())
                .corner_radius(6.0)
                .stroke(Stroke::new(1.0, theme::grid_line()))
                .inner_margin(egui::Margin::symmetric(12, 8))
                .show(ui, |ui| {
                    ui.vertical(|ui| {
                        ui.set_min_width(avail_w - 24.0);
                        ui.horizontal(|ui| {
                            let arrow = if self.bsod_expanded { "▾" } else { "▸" };
                            if ui
                                .add(
                                    egui::Button::new(
                                        egui::RichText::new(format!(
                                            "{arrow}  ✖ {} ({} BSODs | {} Minidumps)",
                                            i18n::tr3(
                                                "Inspetor de Telas Azuis (BSOD & Crash Dumps)",
                                                "Blue Screen Inspector (BSOD & Crash Dumps)",
                                                "Inspector de Pantallas Azules (BSOD & Minidumps)",
                                            ),
                                            bsods.len(),
                                            dumps.len(),
                                        ))
                                        .strong()
                                        .size(13.0)
                                        .color(Color32::from_rgb(0x60, 0xcd, 0xff)),
                                    )
                                    .frame(false),
                                )
                                .clicked()
                            {
                                self.bsod_expanded = !self.bsod_expanded;
                            }
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if ui
                                    .link(i18n::tr3(
                                        "Guia Oficial Microsoft",
                                        "Official Microsoft Guide",
                                        "Guía Oficial Microsoft",
                                    ))
                                    .clicked()
                                {
                                    let _ = crate::native::run_command(
                                        "https://support.microsoft.com/windows/resolving-blue-screen-errors-in-windows-60b01860-58f2-be66-7516-5c45a66ae3c6",
                                    );
                                }
                                ui.label("•");
                                if ui
                                    .link(i18n::tr3(
                                        "Abrir pasta Minidump",
                                        "Open Minidump folder",
                                        "Abrir carpeta Minidump",
                                    ))
                                    .clicked()
                                {
                                    let _ = crate::native::run_command(&dump_dir);
                                }
                            });
                        });

                        if !self.bsod_expanded {
                            return;
                        }

                        ui.add_space(6.0);

                        if bsods.is_empty() && dumps.is_empty() {
                            ui.label(
                                egui::RichText::new(i18n::tr3(
                                    "✓ Nenhuma Tela Azul (BugCheck) ou arquivo .dmp encontrado neste sistema.",
                                    "✓ No Blue Screens (BugCheck) or .dmp crash dumps found on this system.",
                                    "✓ No se encontraron Pantallas Azules (BugCheck) ni archivos .dmp.",
                                ))
                                .size(11.5)
                                .color(theme::success_color()),
                            );
                            return;
                        }

                        if !bsods.is_empty() {
                            egui::Grid::new("rel_bsod_events_grid")
                                .striped(true)
                                .min_col_width(90.0)
                                .spacing([12.0, 4.0])
                                .show(ui, |ui| {
                                    ui.label(egui::RichText::new(i18n::tr3("Data/Hora", "Timestamp", "Fecha/Hora")).strong().size(12.0));
                                    ui.label(egui::RichText::new("Stop Code").strong().size(12.0));
                                    ui.label(egui::RichText::new(i18n::tr3("Causa / Nome", "BugCheck Name", "Causa")).strong().size(12.0));
                                    ui.label(egui::RichText::new(i18n::tr3("Ação", "Action", "Acción")).strong().size(12.0));
                                    ui.end_row();

                                    for b in bsods.iter().take(15) {
                                        ui.label(egui::RichText::new(&b.timestamp).monospace().size(11.0).color(theme::text_dim()));
                                        ui.label(egui::RichText::new(&b.stop_code).monospace().strong().size(11.5).color(theme::danger_color()));
                                        ui.label(egui::RichText::new(&b.stop_name).size(12.0)).on_hover_text(&b.message);
                                        ui.horizontal(|ui| {
                                            if ui
                                                .link(i18n::tr3("Ver solução", "View solution", "Ver solución"))
                                                .clicked()
                                            {
                                                open_sol = Some((
                                                    b.stop_code.clone(),
                                                    b.stop_name.clone(),
                                                    b.message.clone(),
                                                ));
                                            }
                                            ui.label("•");
                                            if ui.link(i18n::tr3("Microsoft Docs", "Microsoft Docs", "Microsoft Docs")).clicked() {
                                                let (_, url) = bsod_solution_info(&b.stop_code);
                                                let _ = crate::native::run_command(url);
                                            }
                                            ui.label("•");
                                            if ui.link(i18n::tr3("Copiar", "Copy", "Copiar")).clicked() {
                                                ui.ctx().copy_text(format!(
                                                    "BSOD {} | {} ({})\n{}",
                                                    b.timestamp, b.stop_code, b.stop_name, b.message
                                                ));
                                                *toast = Some("BSOD copiado para a área de transferência.".into());
                                            }
                                        });
                                        ui.end_row();
                                    }
                                });
                        }

                        if !dumps.is_empty() {
                            ui.add_space(8.0);
                            ui.label(
                                egui::RichText::new(i18n::tr3(
                                    "Arquivos Crash Dump (.dmp) analisados:",
                                    "Analyzed Crash Dump (.dmp) files:",
                                    "Archivos Crash Dump (.dmp) analizados:",
                                ))
                                .size(12.0)
                                .strong()
                                .color(theme::accent_color()),
                            );
                            ui.add_space(4.0);
                            egui::Grid::new("rel_bsod_dumps_grid")
                                .striped(true)
                                .min_col_width(90.0)
                                .spacing([12.0, 4.0])
                                .show(ui, |ui| {
                                    ui.label(egui::RichText::new(i18n::tr3("Arquivo .dmp", "Dump File", "Archivo .dmp")).strong().size(12.0));
                                    ui.label(egui::RichText::new("Stop Code").strong().size(12.0));
                                    ui.label(egui::RichText::new(i18n::tr3("Tamanho / Idade", "Size / Age", "Tamaño / Edad")).strong().size(12.0));
                                    ui.label(egui::RichText::new(i18n::tr3("Ação", "Action", "Acción")).strong().size(12.0));
                                    ui.end_row();

                                    for d in dumps.iter().take(12) {
                                        let sc = d.stop_code.as_deref().unwrap_or("—");
                                        let sn = d.stop_name.as_deref().unwrap_or("Kernel Dump");
                                        ui.label(egui::RichText::new(&d.file_name).monospace().size(11.5))
                                            .on_hover_text(&d.full_path);
                                        ui.label(
                                            egui::RichText::new(format!("{sc} ({sn})"))
                                                .monospace()
                                                .size(11.0)
                                                .color(if d.stop_code.is_some() { theme::danger_color() } else { theme::text_dim() }),
                                        );
                                        ui.label(
                                            egui::RichText::new(format!("{} KB • {}", d.size_kb, d.modified))
                                                .size(11.0)
                                                .color(theme::text_dim()),
                                        );
                                        ui.horizontal(|ui| {
                                            if let Some(code) = &d.stop_code
                                                && ui.link(i18n::tr3("Ver solução", "View solution", "Ver solución")).clicked()
                                            {
                                                open_sol = Some((
                                                    code.clone(),
                                                    sn.to_string(),
                                                    format!("Dump analisado: {}", d.full_path),
                                                ));
                                            }
                                            if ui.link(i18n::tr3("Abrir local", "Reveal", "Abrir ubicación")).clicked() {
                                                crate::native::open_location(&d.full_path);
                                            }
                                        });
                                        ui.end_row();
                                    }
                                });
                        }
                    });
                });
        });

        if let Some(s) = open_sol {
            self.selected_bsod_solution = Some(s);
        }
    }

    fn ui_bsod_solution_modal(&mut self, ctx: &egui::Context, toast: &mut Option<String>) {
        let Some((code, name, msg)) = self.selected_bsod_solution.clone() else {
            return;
        };
        let (solution_text, ms_url) = bsod_solution_info(&code);
        let mut open = true;
        egui::Window::new(format!(
            "{} — {code} ({name})",
            i18n::tr3("Solução Recomendada para BSOD", "Recommended BSOD Solution", "Solución Recomendada para BSOD")
        ))
        .open(&mut open)
        .default_size([620.0, 420.0])
        .resizable(true)
        .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
        .show(ctx, |ui| {
            ui.label(
                egui::RichText::new(format!("{code} — {name}"))
                    .size(15.0)
                    .strong()
                    .color(theme::danger_color()),
            );
            ui.add_space(6.0);
            ui.label(
                egui::RichText::new(i18n::tr3(
                    "Causa provável e passos recomendados (Microsoft):",
                    "Probable cause & recommended steps (Microsoft):",
                    "Causa probable y pasos recomendados (Microsoft):",
                ))
                .strong()
                .color(theme::accent_color()),
            );
            ui.add_space(4.0);
            egui::Frame::new()
                .fill(theme::content_bg())
                .corner_radius(6.0)
                .inner_margin(egui::Margin::symmetric(12, 10))
                .show(ui, |ui| {
                    ui.label(egui::RichText::new(solution_text).size(12.5));
                });

            if !msg.is_empty() {
                ui.add_space(8.0);
                ui.label(egui::RichText::new(i18n::tr3("Registro técnico:", "Technical log:", "Registro técnico:")).strong());
                egui::ScrollArea::vertical().max_height(110.0).show(ui, |ui| {
                    let mut m = msg.clone();
                    ui.add(
                        egui::TextEdit::multiline(&mut m)
                            .font(FontId::monospace(11.0))
                            .desired_width(f32::INFINITY)
                            .interactive(false),
                    );
                });
            }

            ui.add_space(10.0);
            ui.horizontal_wrapped(|ui| {
                if theme::fluent_button_ex(
                    ui,
                    "\u{E774}",
                    Some(theme::accent_color()),
                    i18n::tr3("Abrir Documentação Microsoft", "Open Microsoft Docs", "Abrir Documentación Microsoft"),
                    true,
                    BtnKind::Primary,
                )
                .clicked()
                {
                    let _ = crate::native::run_command(ms_url);
                }
                if theme::fluent_button(
                    ui,
                    "\u{E946}",
                    i18n::tr3("Guia Geral BSOD Microsoft", "Microsoft General BSOD Guide", "Guía General BSOD Microsoft"),
                    true,
                )
                .clicked()
                {
                    let _ = crate::native::run_command(
                        "https://support.microsoft.com/windows/resolving-blue-screen-errors-in-windows-60b01860-58f2-be66-7516-5c45a66ae3c6",
                    );
                }
                if theme::fluent_button(ui, "\u{E8C8}", i18n::tr3("Copiar", "Copy", "Copiar"), true).clicked() {
                    ctx.copy_text(format!("{code} ({name})\n\n{solution_text}\n\nDocs: {ms_url}"));
                    *toast = Some("Solução copiada para a área de transferência.".into());
                }
            });
        });

        if !open {
            self.selected_bsod_solution = None;
        }
    }
}

/// Draws the official Reliability Monitor icons in the 5 track rows:
/// 0..=2 -> Red Circle with X (Critical), 3 -> Yellow Triangle with ! (Warning), 4 -> Blue Circle with i (Info).
fn draw_reliability_badge(p: &egui::Painter, center: Pos2, track_idx: usize, count: usize) {
    match track_idx {
        0..=2 => {
            p.circle_filled(center, 7.5, Color32::from_rgb(0xd9, 0x38, 0x3a));
            p.text(
                center,
                Align2::CENTER_CENTER,
                "×",
                FontId::proportional(11.5),
                Color32::WHITE,
            );
        }
        3 => {
            let tri = vec![
                Pos2::new(center.x, center.y - 7.5),
                Pos2::new(center.x + 8.0, center.y + 6.5),
                Pos2::new(center.x - 8.0, center.y + 6.5),
            ];
            p.add(egui::Shape::convex_polygon(
                tri,
                Color32::from_rgb(0xf2, 0xb7, 0x05),
                Stroke::NONE,
            ));
            p.text(
                Pos2::new(center.x, center.y + 1.5),
                Align2::CENTER_CENTER,
                "!",
                FontId::proportional(10.5),
                Color32::BLACK,
            );
        }
        _ => {
            p.circle_filled(center, 7.5, Color32::from_rgb(0x1e, 0x88, 0xe5));
            p.text(
                center,
                Align2::CENTER_CENTER,
                "i",
                FontId::proportional(10.5),
                Color32::WHITE,
            );
        }
    }

    if count > 1 {
        let label = if count > 9 {
            "9+".to_string()
        } else {
            count.to_string()
        };
        p.text(
            Pos2::new(center.x + 12.0, center.y + 1.0),
            Align2::LEFT_CENTER,
            label,
            FontId::monospace(9.5),
            theme::text_dim(),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_classify_reliability_events() {
        assert_eq!(
            classify_record("Application Error", 1000, "Faulting application"),
            EventCategory::AppFailure
        );
        assert_eq!(
            classify_record("EventLog", 6008, "The previous system shutdown was unexpected"),
            EventCategory::WindowsFailure
        );
        assert_eq!(
            classify_record("Microsoft-Windows-WindowsUpdateClient", 19, "Installation Successful"),
            EventCategory::Information
        );
        assert_eq!(
            classify_record("Microsoft-Windows-WindowsUpdateClient", 20, "Installation Failure"),
            EventCategory::Warning
        );
        assert_eq!(
            classify_record("MsiInstaller", 1035, "Windows Installer reconfigured the product"),
            EventCategory::Information
        );
    }

    #[test]
    fn test_parse_and_bucket_days_and_weeks() {
        let raw = "\
M\t2026-11-24 10:00:00\t8.500\n\
M\t2026-11-25 10:00:00\t6.250\n\
R\t2026-11-25 11:00:00\tApplication Error\t1000\tDemoApp\tApplication\tFaulting module demo.dll\n\
R\t2026-11-25 11:05:00\tMsiInstaller\t1035\tOffice\tApplication\tReconfigured successfully\n";

        let (metrics, records, bsods) = parse_cim_output(raw);
        assert_eq!(metrics.len(), 2);
        assert_eq!(records.len(), 2);
        assert!(bsods.is_empty());
        assert_eq!(decode_bugcheck_code("0x0000000A"), "IRQL_NOT_LESS_OR_EQUAL");
        assert_eq!(decode_bugcheck_code("0x000000EF"), "CRITICAL_PROCESS_DIED");
        assert_eq!(decode_bugcheck_code("0x00000133"), "DPC_WATCHDOG_VIOLATION");

        let mut fake_dmp = vec![0u8; 64];
        fake_dmp[0..8].copy_from_slice(b"PAGEDU64");
        fake_dmp[0x38..0x3C].copy_from_slice(&0x000000D1u32.to_le_bytes());
        assert_eq!(
            parse_minidump_stop_code(&fake_dmp),
            Some(("0x000000D1".to_string(), "DRIVER_IRQL_NOT_LESS_OR_EQUAL".to_string()))
        );
        let (sol, url) = bsod_solution_info("0x000000D1");
        assert!(!sol.is_empty());
        assert!(url.contains("learn.microsoft.com"));

        let days = build_buckets(&metrics, &records, ReliabilityViewMode::Days);
        assert_eq!(days.len(), 2);
        assert_eq!(days[1].label, "25/11");
        assert!((days[1].stability - 6.25).abs() < 0.01);
        assert_eq!(days[1].counts[0], 1); // 1 AppFailure
        assert_eq!(days[1].counts[4], 1); // 1 Information

        let weeks = build_buckets(&metrics, &records, ReliabilityViewMode::Weeks);
        assert_eq!(weeks.len(), 1);
        assert_eq!(weeks[0].records.len(), 2);
    }
}
