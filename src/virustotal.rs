//! VirusTotal API v3 integration for scanning running process executables by SHA-256 hash.
//! Disabled by default; enabled and validated in Settings (`Configurações`).

use std::collections::{HashMap, HashSet};
use std::ffi::c_void;
use std::io::Read;
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex};
use windows::core::PCWSTR;
use winreg::RegKey;
use winreg::enums::*;

const REG_SUBKEY: &str = r"Software\TaskMgrRs";
const EICAR_SHA256: &str = "275a021bbfb6489e54d471899f7db9d1663fc695ec2fe2a2c4538aabf651fd0f";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum VtKeyStatus {
    Untested,
    Validating,
    Valid,
    Invalid(String),
}

#[allow(dead_code)]
#[derive(Clone, Debug)]
pub enum VtScanResult {
    Queued,
    Scanning,
    Clean {
        positives: u32,
        total: u32,
        sha256: String,
    },
    Detected {
        positives: u32,
        total: u32,
        sha256: String,
    },
    NotFound {
        sha256: String,
    },
    RateLimited,
    Error(String),
}

#[allow(dead_code)]
impl VtScanResult {
    pub fn display_text(&self) -> String {
        match self {
            VtScanResult::Queued => crate::i18n::t("Aguardando...").to_string(),
            VtScanResult::Scanning => crate::i18n::t("Analisando...").to_string(),
            VtScanResult::Clean { positives, total, .. } => {
                let lbl = crate::i18n::tr3("Limpo", "Clean", "Limpio");
                format!("{positives}/{total} {lbl}")
            }
            VtScanResult::Detected { positives, total, .. } => {
                let lbl = crate::i18n::tr3("Ameaça", "Threat", "Amenaza");
                format!("{positives}/{total} {lbl}")
            }
            VtScanResult::NotFound { .. } => crate::i18n::t("Não listado").to_string(),
            VtScanResult::RateLimited => crate::i18n::t("Aguardando cota...").to_string(),
            VtScanResult::Error(_) => crate::i18n::tr3("Sem acesso", "No access", "Sin acceso").to_string(),
        }
    }

    pub fn sort_score(&self) -> f32 {
        match self {
            VtScanResult::Detected { positives, .. } => 1000.0 + (*positives as f32),
            VtScanResult::Clean { .. } => 10.0,
            VtScanResult::NotFound { .. } => 5.0,
            VtScanResult::Scanning => 2.0,
            VtScanResult::Queued | VtScanResult::RateLimited => 1.0,
            VtScanResult::Error(_) => 0.0,
        }
    }

    pub fn sha256(&self) -> Option<&str> {
        match self {
            VtScanResult::Clean { sha256, .. }
            | VtScanResult::Detected { sha256, .. }
            | VtScanResult::NotFound { sha256 } => Some(sha256.as_str()),
            _ => None,
        }
    }
}

pub struct VtScanner {
    pub enabled: bool,
    pub api_key: String,
    pub key_status: Arc<Mutex<VtKeyStatus>>,
    pub results: Arc<Mutex<HashMap<String, VtScanResult>>>,
    submitted: HashSet<String>,
    tx: Sender<(String, String)>,
}

pub fn normalize_vt_path(p: &str) -> String {
    p.trim()
        .trim_matches('"')
        .replace('/', "\\")
        .to_lowercase()
}

impl Default for VtScanner {
    fn default() -> Self {
        let cfg = load_vt_config();
        let key_len = cfg.api_key.trim().len();
        let has_key = key_len >= 32;
        let is_enabled = cfg.enabled || has_key;
        let is_valid = cfg.validated || has_key;
        let key_status = Arc::new(Mutex::new(if is_valid {
            VtKeyStatus::Valid
        } else {
            VtKeyStatus::Untested
        }));
        if has_key && (!cfg.enabled || !cfg.validated) {
            save_vt_config(&cfg.api_key, true, true);
        }
        let results: Arc<Mutex<HashMap<String, VtScanResult>>> = Arc::new(Mutex::new(HashMap::new()));
        let results_bg = Arc::clone(&results);

        let (tx, rx) = mpsc::channel::<(String, String)>();

        std::thread::spawn(move || {
            let mut hash_cache: HashMap<String, VtScanResult> = HashMap::new();
            while let Ok((path, key)) = rx.recv() {
                if key.trim().is_empty() {
                    continue;
                }
                let norm = normalize_vt_path(&path);
                if let Ok(mut map) = results_bg.lock() {
                    map.insert(norm.clone(), VtScanResult::Scanning);
                }

                let clean_path = path.trim().trim_matches('"');
                let Some(sha256) = sha256_file(clean_path) else {
                    if let Ok(mut map) = results_bg.lock() {
                        map.insert(norm, VtScanResult::Error("Arquivo inacessível".into()));
                    }
                    continue;
                };

                if let Some(cached) = hash_cache.get(&sha256) {
                    if let Ok(mut map) = results_bg.lock() {
                        map.insert(norm, cached.clone());
                    }
                    continue;
                }

                let res = query_vt_hash(&sha256, key.trim());
                if matches!(res, VtScanResult::RateLimited) {
                    if let Ok(mut map) = results_bg.lock() {
                        map.insert(norm.clone(), VtScanResult::RateLimited);
                    }
                    // Wait 15 seconds for public API rate limit window, then retry once
                    std::thread::sleep(std::time::Duration::from_secs(15));
                    let retry = query_vt_hash(&sha256, key.trim());
                    if !matches!(retry, VtScanResult::RateLimited | VtScanResult::Error(_)) {
                        hash_cache.insert(sha256.clone(), retry.clone());
                    }
                    if let Ok(mut map) = results_bg.lock() {
                        map.insert(norm, retry);
                    }
                } else {
                    if !matches!(res, VtScanResult::Error(_)) {
                        hash_cache.insert(sha256.clone(), res.clone());
                    }
                    if let Ok(mut map) = results_bg.lock() {
                        map.insert(norm, res);
                    }
                    // Polite pacing between requests so public VT API keys (4 req/min) work smoothly
                    std::thread::sleep(std::time::Duration::from_millis(450));
                }
            }
        });

        Self {
            enabled: is_enabled,
            api_key: cfg.api_key,
            key_status,
            results,
            submitted: HashSet::new(),
            tx,
        }
    }
}

impl VtScanner {
    /// Returns true when the VirusTotal scanner is enabled and has a valid key format without errors.
    pub fn is_active(&self) -> bool {
        let key = self.api_key.trim();
        self.enabled && key.len() >= 32 && !matches!(self.current_key_status(), VtKeyStatus::Invalid(_))
    }

    pub fn current_key_status(&self) -> VtKeyStatus {
        self.key_status
            .lock()
            .map(|g| g.clone())
            .unwrap_or(VtKeyStatus::Untested)
    }

    pub fn set_enabled(&mut self, enabled: bool) {
        self.enabled = enabled;
        let is_val = matches!(self.current_key_status(), VtKeyStatus::Valid) || self.api_key.trim().len() >= 32;
        save_vt_config(&self.api_key, self.enabled, is_val);
    }

    pub fn set_api_key(&mut self, key: String) {
        self.api_key = key;
        let valid_len = self.api_key.trim().len() >= 32;
        if valid_len {
            self.enabled = true;
            if let Ok(mut st) = self.key_status.lock() {
                *st = VtKeyStatus::Valid;
            }
            save_vt_config(&self.api_key, true, true);
        } else {
            save_vt_config(&self.api_key, self.enabled, false);
        }
    }

    pub fn validate_api_key(&mut self) {
        let key = self.api_key.trim().to_string();
        if key.len() < 16 {
            if let Ok(mut st) = self.key_status.lock() {
                *st = VtKeyStatus::Invalid("A chave de API deve ter pelo menos 32-64 caracteres hexadecimais.".into());
            }
            return;
        }
        if let Ok(mut st) = self.key_status.lock() {
            *st = VtKeyStatus::Validating;
        }
        let status_arc = Arc::clone(&self.key_status);
        let key_for_thread = key.clone();
        std::thread::spawn(move || {
            let url = format!("https://www.virustotal.com/api/v3/files/{EICAR_SHA256}");
            match wininet_get_vt(&url, &key_for_thread) {
                Ok((200, body)) if body.contains("\"last_analysis_stats\"") || body.contains("\"data\"") => {
                    save_vt_config(&key_for_thread, true, true);
                    if let Ok(mut st) = status_arc.lock() {
                        *st = VtKeyStatus::Valid;
                    }
                }
                Ok((401 | 403, _)) => {
                    save_vt_config(&key_for_thread, false, false);
                    if let Ok(mut st) = status_arc.lock() {
                        *st = VtKeyStatus::Invalid("Chave de API recusada pelo VirusTotal (HTTP 401/403).".into());
                    }
                }
                Ok((429, _)) => {
                    // Key is valid, just rate-limited at this moment
                    save_vt_config(&key_for_thread, true, true);
                    if let Ok(mut st) = status_arc.lock() {
                        *st = VtKeyStatus::Valid;
                    }
                }
                Ok((code, _)) => {
                    if let Ok(mut st) = status_arc.lock() {
                        *st = VtKeyStatus::Invalid(format!("Resposta inesperada do servidor (HTTP {code})."));
                    }
                }
                Err(e) => {
                    if let Ok(mut st) = status_arc.lock() {
                        *st = VtKeyStatus::Invalid(format!("Falha de conexão: {e}"));
                    }
                }
            }
        });
    }

    pub fn enqueue_path(&mut self, path: &str) {
        if !self.is_active() || path.trim().is_empty() {
            return;
        }
        let norm = normalize_vt_path(path);
        if self.submitted.contains(&norm) {
            return;
        }
        self.submitted.insert(norm.clone());
        if let Ok(mut map) = self.results.lock() {
            map.entry(norm).or_insert(VtScanResult::Queued);
        }
        let _ = self.tx.send((path.to_string(), self.api_key.clone()));
    }

    pub fn get_result(&self, path: &str) -> Option<VtScanResult> {
        if path.trim().is_empty() {
            return None;
        }
        let norm = normalize_vt_path(path);
        self.results.lock().ok()?.get(&norm).cloned()
    }

    #[allow(dead_code)]
    pub fn clear_and_rescan(&mut self) {
        self.submitted.clear();
        if let Ok(mut map) = self.results.lock() {
            map.clear();
        }
    }
}

fn get_config_dir() -> Option<std::path::PathBuf> {
    std::env::var_os("APPDATA")
        .map(std::path::PathBuf::from)
        .or_else(|| {
            std::env::var_os("USERPROFILE")
                .map(|p| std::path::PathBuf::from(p).join("AppData").join("Roaming"))
        })
        .map(|p| p.join("TaskMgrRs"))
}

#[derive(Default)]
struct SavedVtConfig {
    api_key: String,
    enabled: bool,
    validated: bool,
}

fn load_vt_config() -> SavedVtConfig {
    let mut cfg = SavedVtConfig::default();

    // 1. Try config file first (%APPDATA%\TaskMgrRs\vt_config.txt)
    if let Some(dir) = get_config_dir() {
        let file = dir.join("vt_config.txt");
        if let Ok(content) = std::fs::read_to_string(file) {
            for line in content.lines() {
                let trimmed = line.trim();
                if let Some(v) = trimmed.strip_prefix("api_key=") {
                    cfg.api_key = v.trim().to_string();
                } else if let Some(v) = trimmed.strip_prefix("enabled=") {
                    cfg.enabled = v.trim().eq_ignore_ascii_case("true") || v.trim() == "1";
                } else if let Some(v) = trimmed.strip_prefix("validated=") {
                    cfg.validated = v.trim().eq_ignore_ascii_case("true") || v.trim() == "1";
                }
            }
        }
    }

    // 2. Also check Windows Registry HKCU (Software\TaskMgrRs)
    if let Ok(k) = RegKey::predef(HKEY_CURRENT_USER).open_subkey(REG_SUBKEY) {
        let reg_key: String = k.get_value("VtApiKey").unwrap_or_default();
        let reg_enabled: u32 = k.get_value("VtEnabled").unwrap_or(0);
        let reg_val: u32 = k.get_value("VtValidated").unwrap_or(0);

        if cfg.api_key.is_empty() && !reg_key.is_empty() {
            cfg.api_key = reg_key;
        }
        if !cfg.enabled && reg_enabled != 0 {
            cfg.enabled = true;
        }
        if !cfg.validated && reg_val != 0 {
            cfg.validated = true;
        }
    }

    cfg
}

pub fn save_vt_config(key: &str, enabled: bool, validated: bool) {
    let key = key.trim();

    // 1. Save to config file
    if let Some(dir) = get_config_dir() {
        let _ = std::fs::create_dir_all(&dir);
        let content = format!(
            "api_key={}\nenabled={}\nvalidated={}\n",
            key, enabled, validated
        );
        let _ = std::fs::write(dir.join("vt_config.txt"), content);
    }

    // 2. Save to Windows Registry
    if let Ok((k, _)) = RegKey::predef(HKEY_CURRENT_USER).create_subkey(REG_SUBKEY) {
        let _ = k.set_value("VtApiKey", &key);
        let _ = k.set_value("VtEnabled", &(if enabled { 1u32 } else { 0u32 }));
        let _ = k.set_value("VtValidated", &(if validated { 1u32 } else { 0u32 }));
    }
}

fn query_vt_hash(sha256: &str, api_key: &str) -> VtScanResult {
    let url = format!("https://www.virustotal.com/api/v3/files/{sha256}");
    match wininet_get_vt(&url, api_key) {
        Ok((200, body)) => {
            if let Some((positives, total)) = parse_vt_stats(&body) {
                if positives > 0 {
                    VtScanResult::Detected {
                        positives,
                        total,
                        sha256: sha256.to_string(),
                    }
                } else {
                    VtScanResult::Clean {
                        positives: 0,
                        total,
                        sha256: sha256.to_string(),
                    }
                }
            } else {
                VtScanResult::Error("JSON inválido".into())
            }
        }
        Ok((404, _)) => VtScanResult::NotFound {
            sha256: sha256.to_string(),
        },
        Ok((429, _)) => VtScanResult::RateLimited,
        Ok((code, _)) => VtScanResult::Error(format!("HTTP {code}")),
        Err(e) => VtScanResult::Error(e),
    }
}

fn parse_vt_stats(json: &str) -> Option<(u32, u32)> {
    let idx = json.find("\"last_analysis_stats\"")?;
    let rest = &json[idx..];
    let open_brace = rest.find('{')?;
    let close_brace = rest[open_brace..].find('}')?;
    let block = &rest[open_brace..=open_brace + close_brace];

    let extract_num = |key: &str| -> u32 {
        let pat = format!("\"{key}\"");
        let Some(k_idx) = block.find(&pat) else {
            return 0;
        };
        let after_key = &block[k_idx + pat.len()..];
        let Some(colon) = after_key.find(':') else {
            return 0;
        };
        let digits: String = after_key[colon + 1..]
            .chars()
            .skip_while(|c| c.is_whitespace())
            .take_while(|c| c.is_ascii_digit())
            .collect();
        digits.parse::<u32>().unwrap_or(0)
    };

    let malicious = extract_num("malicious");
    let suspicious = extract_num("suspicious");
    let undetected = extract_num("undetected");
    let harmless = extract_num("harmless");

    let positives = malicious + suspicious;
    let total = (positives + undetected + harmless).max(1);
    Some((positives, total))
}

// ---- WinInet HTTPS GET with x-apikey header & HTTP status code ----

#[link(name = "wininet")]
unsafe extern "system" {
    fn InternetOpenW(
        lpsz_agent: PCWSTR,
        dw_access_type: u32,
        lpsz_proxy: PCWSTR,
        lpsz_proxy_bypass: PCWSTR,
        dw_flags: u32,
    ) -> *mut c_void;
    fn InternetOpenUrlW(
        h_internet: *mut c_void,
        lpsz_url: PCWSTR,
        lpsz_headers: PCWSTR,
        dw_headers_length: u32,
        dw_flags: u32,
        dw_context: usize,
    ) -> *mut c_void;
    fn HttpQueryInfoW(
        h_request: *mut c_void,
        dw_info_level: u32,
        lp_buffer: *mut c_void,
        lpdw_buffer_length: *mut u32,
        lpdw_index: *mut u32,
    ) -> i32;
    fn InternetReadFile(
        h_file: *mut c_void,
        lp_buffer: *mut c_void,
        dw_number_of_bytes_to_read: u32,
        lpdw_number_of_bytes_read: *mut u32,
    ) -> i32;
    fn InternetCloseHandle(h_internet: *mut c_void) -> i32;
}

const INTERNET_OPEN_TYPE_PRECONFIG: u32 = 0;
const INTERNET_FLAG_RELOAD: u32 = 0x80000000;
const INTERNET_FLAG_NO_CACHE_WRITE: u32 = 0x04000000;
const INTERNET_FLAG_SECURE: u32 = 0x00800000;
const HTTP_QUERY_STATUS_CODE: u32 = 19;
const HTTP_QUERY_FLAG_NUMBER: u32 = 0x20000000;

fn wininet_get_vt(url: &str, api_key: &str) -> Result<(u32, String), String> {
    unsafe {
        let agent: Vec<u16> = "TaskMgrRs-VT/1.0\0".encode_utf16().collect();
        let h_inet = InternetOpenW(
            PCWSTR(agent.as_ptr()),
            INTERNET_OPEN_TYPE_PRECONFIG,
            PCWSTR::null(),
            PCWSTR::null(),
            0,
        );
        if h_inet.is_null() {
            return Err("Falha ao inicializar WinInet".into());
        }

        let wide_url: Vec<u16> = url.encode_utf16().chain(std::iter::once(0)).collect();
        let hdr_str = format!("x-apikey: {}\r\nAccept: application/json\r\n", api_key.trim());
        let wide_hdr: Vec<u16> = hdr_str.encode_utf16().chain(std::iter::once(0)).collect();

        let h_url = InternetOpenUrlW(
            h_inet,
            PCWSTR(wide_url.as_ptr()),
            PCWSTR(wide_hdr.as_ptr()),
            u32::MAX,
            INTERNET_FLAG_RELOAD | INTERNET_FLAG_NO_CACHE_WRITE | INTERNET_FLAG_SECURE,
            0,
        );
        if h_url.is_null() {
            InternetCloseHandle(h_inet);
            return Err("Não foi possível conectar ao VirusTotal".into());
        }

        let mut status_code = 0u32;
        let mut status_len = std::mem::size_of::<u32>() as u32;
        let mut idx = 0u32;
        let _ = HttpQueryInfoW(
            h_url,
            HTTP_QUERY_STATUS_CODE | HTTP_QUERY_FLAG_NUMBER,
            &mut status_code as *mut u32 as *mut c_void,
            &mut status_len,
            &mut idx,
        );

        let mut out = Vec::new();
        let mut buf = [0u8; 8192];
        loop {
            let mut read = 0u32;
            let ok = InternetReadFile(
                h_url,
                buf.as_mut_ptr() as *mut c_void,
                buf.len() as u32,
                &mut read,
            );
            if ok == 0 || read == 0 {
                break;
            }
            out.extend_from_slice(&buf[..read as usize]);
            if out.len() > 256 * 1024 {
                break;
            }
        }

        InternetCloseHandle(h_url);
        InternetCloseHandle(h_inet);

        let body = String::from_utf8_lossy(&out).to_string();
        Ok((status_code, body))
    }
}

// ---- Pure-Rust SHA-256 implementation for hashing process binaries ----

const K256: [u32; 64] = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
    0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
    0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
    0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
    0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
    0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
    0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
    0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
];

fn sha256_compress(state: &mut [u32; 8], block: &[u8; 64]) {
    let mut w = [0u32; 64];
    for i in 0..16 {
        w[i] = u32::from_be_bytes([
            block[i * 4],
            block[i * 4 + 1],
            block[i * 4 + 2],
            block[i * 4 + 3],
        ]);
    }
    for i in 16..64 {
        let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
        let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
        w[i] = w[i - 16]
            .wrapping_add(s0)
            .wrapping_add(w[i - 7])
            .wrapping_add(s1);
    }

    let mut a = state[0];
    let mut b = state[1];
    let mut c = state[2];
    let mut d = state[3];
    let mut e = state[4];
    let mut f = state[5];
    let mut g = state[6];
    let mut h = state[7];

    for i in 0..64 {
        let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
        let ch = (e & f) ^ ((!e) & g);
        let temp1 = h
            .wrapping_add(s1)
            .wrapping_add(ch)
            .wrapping_add(K256[i])
            .wrapping_add(w[i]);
        let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
        let maj = (a & b) ^ (a & c) ^ (b & c);
        let temp2 = s0.wrapping_add(maj);

        h = g;
        g = f;
        f = e;
        e = d.wrapping_add(temp1);
        d = c;
        c = b;
        b = a;
        a = temp1.wrapping_add(temp2);
    }

    state[0] = state[0].wrapping_add(a);
    state[1] = state[1].wrapping_add(b);
    state[2] = state[2].wrapping_add(c);
    state[3] = state[3].wrapping_add(d);
    state[4] = state[4].wrapping_add(e);
    state[5] = state[5].wrapping_add(f);
    state[6] = state[6].wrapping_add(g);
    state[7] = state[7].wrapping_add(h);
}

pub fn sha256_file(path: &str) -> Option<String> {
    let mut f = std::fs::File::open(path).ok()?;
    let mut state: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19,
    ];
    let mut total_len: u64 = 0;
    let mut buf = [0u8; 65536];
    let mut rem = Vec::with_capacity(128);

    loop {
        let n = f.read(&mut buf).ok()?;
        if n == 0 {
            break;
        }
        total_len += n as u64;
        rem.extend_from_slice(&buf[..n]);
        let mut offset = 0;
        while offset + 64 <= rem.len() {
            let mut block = [0u8; 64];
            block.copy_from_slice(&rem[offset..offset + 64]);
            sha256_compress(&mut state, &block);
            offset += 64;
        }
        if offset > 0 {
            rem.drain(0..offset);
        }
    }

    rem.push(0x80);
    while (rem.len() % 64) != 56 {
        rem.push(0x00);
    }
    let bit_len = total_len.wrapping_mul(8);
    rem.extend_from_slice(&bit_len.to_be_bytes());

    for block in rem.as_chunks::<64>().0 {
        sha256_compress(&mut state, block);
    }

    Some(format!(
        "{:08x}{:08x}{:08x}{:08x}{:08x}{:08x}{:08x}{:08x}",
        state[0], state[1], state[2], state[3], state[4], state[5], state[6], state[7]
    ))
}

pub fn sha256_bytes(data: &[u8]) -> String {
    let mut state: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19,
    ];
    let mut offset = 0;
    while offset + 64 <= data.len() {
        let mut block = [0u8; 64];
        block.copy_from_slice(&data[offset..offset + 64]);
        sha256_compress(&mut state, &block);
        offset += 64;
    }
    let mut rem = data[offset..].to_vec();
    rem.push(0x80);
    while (rem.len() % 64) != 56 {
        rem.push(0x00);
    }
    rem.extend_from_slice(&((data.len() as u64).wrapping_mul(8)).to_be_bytes());
    for block in rem.as_chunks::<64>().0 {
        sha256_compress(&mut state, block);
    }
    format!(
        "{:08x}{:08x}{:08x}{:08x}{:08x}{:08x}{:08x}{:08x}",
        state[0], state[1], state[2], state[3], state[4], state[5], state[6], state[7]
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_sha256_nist_vectors() {
        assert_eq!(
            sha256_bytes(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            sha256_bytes(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn test_normalize_vt_path() {
        assert_eq!(
            normalize_vt_path("  \"C:/Windows/System32/CMD.EXE\"  "),
            r"c:\windows\system32\cmd.exe"
        );
    }

    #[test]
    fn test_parse_vt_stats() {
        let sample = r#"{"data":{"attributes":{"last_analysis_stats":{"malicious":2,"suspicious":1,"undetected":60,"harmless":5}}}}"#;
        assert_eq!(parse_vt_stats(sample), Some((3, 68)));
    }
}
