//! Automatic GitHub release updater using native Win32 WinInet APIs.
//! Checks `https://api.github.com/repos/leandrop2103/taskmgr_rs/releases/latest` (with fallback) in a background thread,
//! downloads the compiled `taskmgr_rs.exe` asset when a newer version is available, swaps the binary,
//! and allows immediate restart.

use std::sync::{Arc, Mutex};
use windows::Win32::Networking::WinInet::*;
use windows::core::{HSTRING, PCWSTR};

pub const GITHUB_REPO: &str = "leandrop2103/taskmgr_rs";
pub const FALLBACK_REPOS: &[&str] = &["leandrop2103/taskmgr_rs", "lpl2103/taskmgr_rs"];
pub const APP_VERSION: &str = env!("APP_VERSION");

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UpdateStatus {
    Idle,
    Checking,
    UpToDate,
    UpdateAvailable {
        version: String,
        download_url: String,
    },
    Downloading {
        version: String,
    },
    ReadyToRestart {
        version: String,
    },
    Error(String),
}

#[derive(Clone)]
pub struct Updater {
    pub status: Arc<Mutex<UpdateStatus>>,
    pub auto_download: bool,
}

impl Default for Updater {
    fn default() -> Self {
        cleanup_old_binary();
        let u = Self {
            status: Arc::new(Mutex::new(UpdateStatus::Idle)),
            auto_download: true,
        };
        u.check_for_updates(true);
        u
    }
}

pub fn parse_version(v: &str) -> (u32, u32, u32) {
    let clean = v.trim().trim_start_matches(['v', 'V']);
    let mut parts = clean.split('.').map(|s| s.parse::<u32>().unwrap_or(0));
    (
        parts.next().unwrap_or(0),
        parts.next().unwrap_or(0),
        parts.next().unwrap_or(0),
    )
}

pub fn cleanup_old_binary() {
    if let Ok(exe) = std::env::current_exe() {
        let old = exe.with_extension("old.exe");
        if old.exists() {
            let _ = std::fs::remove_file(&old);
        }
        let tmp = exe.with_extension("update.exe");
        if tmp.exists() {
            let _ = std::fs::remove_file(&tmp);
        }
    }
}

impl Updater {
    pub fn current_status(&self) -> UpdateStatus {
        self.status
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    pub fn check_for_updates(&self, auto_install: bool) {
        let status_arc = Arc::clone(&self.status);
        {
            let mut st = status_arc.lock().unwrap_or_else(|e| e.into_inner());
            if matches!(*st, UpdateStatus::Checking | UpdateStatus::Downloading { .. }) {
                return;
            }
            *st = UpdateStatus::Checking;
        }

        std::thread::spawn(move || {
            let mut last_err = String::new();
            let mut release_found = false;

            for &repo in FALLBACK_REPOS {
                let api_url = format!("https://api.github.com/repos/{repo}/releases/latest");
                match http_get_bytes(&api_url) {
                    Ok(bytes) => {
                        let body = String::from_utf8_lossy(&bytes);
                        if let Some((tag, dl_url)) = extract_release_info(&body) {
                            release_found = true;
                            let remote_v = parse_version(&tag);
                            let local_v = parse_version(APP_VERSION);
                            let clean_ver = tag.trim_start_matches(['v', 'V']).to_string();

                            if remote_v > local_v {
                                if auto_install && !dl_url.is_empty() {
                                    {
                                        let mut st = status_arc.lock().unwrap_or_else(|e| e.into_inner());
                                        *st = UpdateStatus::Downloading {
                                            version: clean_ver.clone(),
                                        };
                                    }
                                    match download_and_replace(&dl_url) {
                                        Ok(()) => {
                                            let mut st = status_arc.lock().unwrap_or_else(|e| e.into_inner());
                                            *st = UpdateStatus::ReadyToRestart { version: clean_ver };
                                        }
                                        Err(e) => {
                                            let mut st = status_arc.lock().unwrap_or_else(|e| e.into_inner());
                                            *st = UpdateStatus::Error(e);
                                        }
                                    }
                                } else {
                                    let mut st = status_arc.lock().unwrap_or_else(|e| e.into_inner());
                                    *st = UpdateStatus::UpdateAvailable {
                                        version: clean_ver,
                                        download_url: dl_url,
                                    };
                                }
                            } else {
                                let mut st = status_arc.lock().unwrap_or_else(|e| e.into_inner());
                                *st = UpdateStatus::UpToDate;
                            }
                            break;
                        }
                    }
                    Err(e) => {
                        last_err = e;
                    }
                }
            }

            if !release_found {
                let mut st = status_arc.lock().unwrap_or_else(|e| e.into_inner());
                if !last_err.is_empty() {
                    *st = UpdateStatus::Error(last_err);
                } else {
                    *st = UpdateStatus::UpToDate;
                }
            }
        });
    }

    pub fn trigger_download(&self, version: String, download_url: String) {
        let status_arc = Arc::clone(&self.status);
        {
            let mut st = status_arc.lock().unwrap_or_else(|e| e.into_inner());
            *st = UpdateStatus::Downloading {
                version: version.clone(),
            };
        }
        std::thread::spawn(move || match download_and_replace(&download_url) {
            Ok(()) => {
                let mut st = status_arc.lock().unwrap_or_else(|e| e.into_inner());
                *st = UpdateStatus::ReadyToRestart { version };
            }
            Err(e) => {
                let mut st = status_arc.lock().unwrap_or_else(|e| e.into_inner());
                *st = UpdateStatus::Error(e);
            }
        });
    }

    pub fn restart_into_new_version() {
        if let Ok(exe) = std::env::current_exe() {
            let _ = crate::native::run_command(&format!("\"{}\"", exe.display()));
            std::process::exit(0);
        }
    }
}

fn extract_json_string<'a>(json: &'a str, key: &str) -> Option<&'a str> {
    let pattern = format!("\"{}\"", key);
    let pos = json.find(&pattern)?;
    let after_key = &json[pos + pattern.len()..];
    let colon = after_key.find(':')?;
    let after_colon = after_key[colon + 1..].trim_start();
    let after_quote = after_colon.strip_prefix('"')?;
    let end_quote = after_quote.find('"')?;
    Some(&after_quote[..end_quote])
}

fn extract_release_info(json: &str) -> Option<(String, String)> {
    let tag = extract_json_string(json, "tag_name")?.to_string();
    // Find browser_download_url ending with .exe if present
    let mut dl_url = String::new();
    let mut search_slice = json;
    while let Some(pos) = search_slice.find("\"browser_download_url\"") {
        let sub = &search_slice[pos..];
        if let Some(url) = extract_json_string(sub, "browser_download_url")
            && (url.ends_with(".exe") || dl_url.is_empty())
        {
            dl_url = url.to_string();
            if url.ends_with(".exe") {
                break;
            }
        }
        search_slice = &sub[22..];
    }
    Some((tag, dl_url))
}

fn parse_sha256sums_for_file(sums_content: &str, filename: &str) -> Option<String> {
    let target = filename.to_ascii_lowercase();
    for line in sums_content.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let mut parts = trimmed.split_whitespace();
        let hash = parts.next()?;
        let name = parts.next()?.trim_start_matches('*').to_ascii_lowercase();
        if hash.len() == 64 && hash.chars().all(|c| c.is_ascii_hexdigit()) && name == target {
            return Some(hash.to_ascii_lowercase());
        }
    }
    None
}

fn verify_optional_sha256(exe_url: &str, bytes: &[u8]) -> Result<(), String> {
    let Some((base_url, filename)) = exe_url.rsplit_once('/') else {
        return Ok(());
    };
    let sums_url = format!("{base_url}/SHA256SUMS.txt");
    let Ok(sums_bytes) = http_get_bytes(&sums_url) else {
        // Older releases without SHA256SUMS.txt still pass basic PE validation.
        return Ok(());
    };
    let sums_text = String::from_utf8_lossy(&sums_bytes);
    if let Some(expected) = parse_sha256sums_for_file(&sums_text, filename) {
        let actual = crate::virustotal::sha256_bytes(bytes);
        if !actual.eq_ignore_ascii_case(&expected) {
            return Err(format!(
                "Falha de integridade SHA-256 na atualização (esperado {expected}, obtido {actual})."
            ));
        }
    }
    Ok(())
}

fn download_and_replace(url: &str) -> Result<(), String> {
    let bytes = http_get_bytes(url)?;
    if bytes.len() < 64 * 1024 || &bytes[0..2] != b"MZ" {
        return Err("Arquivo baixado inválido ou incompleto.".to_string());
    }
    verify_optional_sha256(url, &bytes)?;

    let current_exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let tmp_exe = current_exe.with_extension("update.exe");
    let old_exe = current_exe.with_extension("old.exe");

    std::fs::write(&tmp_exe, &bytes).map_err(|e| format!("Erro ao gravar atualização: {e}"))?;

    if old_exe.exists() {
        let _ = std::fs::remove_file(&old_exe);
    }

    std::fs::rename(&current_exe, &old_exe)
        .map_err(|e| format!("Erro ao renomear executável atual: {e}"))?;

    if let Err(e) = std::fs::rename(&tmp_exe, &current_exe) {
        // Rollback if moving new exe into place failed
        let _ = std::fs::rename(&old_exe, &current_exe);
        return Err(format!("Erro ao aplicar atualização: {e}"));
    }

    Ok(())
}

pub fn http_get_bytes(url: &str) -> Result<Vec<u8>, String> {
    unsafe {
        let agent = HSTRING::from(format!("taskmgr_rs/{}", APP_VERSION));
        let h_inet = InternetOpenW(
            PCWSTR(agent.as_ptr()),
            INTERNET_OPEN_TYPE_PRECONFIG.0,
            PCWSTR::null(),
            PCWSTR::null(),
            0,
        );
        if h_inet.is_null() {
            return Err("Falha ao inicializar WinInet.".to_string());
        }

        let url_h = HSTRING::from(url);
        let headers = HSTRING::from("Accept: application/vnd.github+json\r\nUser-Agent: taskmgr_rs\r\n");
        let flags = INTERNET_FLAG_RELOAD
            | INTERNET_FLAG_NO_CACHE_WRITE
            | INTERNET_FLAG_SECURE
            | INTERNET_FLAG_KEEP_CONNECTION;

        let h_url = InternetOpenUrlW(
            h_inet,
            PCWSTR(url_h.as_ptr()),
            Some(&*headers),
            flags,
            None,
        );
        if h_url.is_null() {
            let _ = InternetCloseHandle(h_inet);
            return Err("Não foi possível conectar ao servidor.".to_string());
        }

        let mut status_code: u32 = 0;
        let mut status_len: u32 = std::mem::size_of::<u32>() as u32;
        if HttpQueryInfoW(
            h_url,
            HTTP_QUERY_STATUS_CODE | HTTP_QUERY_FLAG_NUMBER,
            Some(&mut status_code as *mut u32 as *mut std::ffi::c_void),
            &mut status_len,
            None,
        )
        .is_ok()
            && !(200..300).contains(&status_code)
        {
            let _ = InternetCloseHandle(h_url);
            let _ = InternetCloseHandle(h_inet);
            return Err(format!("Servidor retornou erro HTTP {status_code}."));
        }

        let mut out = Vec::new();
        let mut buf = [0u8; 16384];
        loop {
            let mut read = 0u32;
            let ok = InternetReadFile(
                h_url,
                buf.as_mut_ptr() as *mut std::ffi::c_void,
                buf.len() as u32,
                &mut read,
            );
            if ok.is_err() {
                let _ = InternetCloseHandle(h_url);
                let _ = InternetCloseHandle(h_inet);
                return Err("Erro durante a leitura de dados da rede.".to_string());
            }
            if read == 0 {
                break;
            }
            out.extend_from_slice(&buf[..read as usize]);
        }

        let _ = InternetCloseHandle(h_url);
        let _ = InternetCloseHandle(h_inet);
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_version() {
        assert_eq!(parse_version("v1.2.3"), (1, 2, 3));
        assert_eq!(parse_version("V10.0.15"), (10, 0, 15));
        assert_eq!(parse_version("1.1.13"), (1, 1, 13));
        assert_eq!(parse_version("invalid"), (0, 0, 0));
        assert!(parse_version("v1.1.14") > parse_version("1.1.13"));
    }

    #[test]
    fn test_extract_release_info() {
        let json = r#"{
            "tag_name": "v1.2.0",
            "assets": [
                {"browser_download_url": "https://example.com/checksums.txt"},
                {"browser_download_url": "https://example.com/taskmgr_rs.exe"}
            ]
        }"#;
        let (tag, url) = extract_release_info(json).expect("release info");
        assert_eq!(tag, "v1.2.0");
        assert_eq!(url, "https://example.com/taskmgr_rs.exe");
    }

    #[test]
    fn test_extract_release_info_missing_tag() {
        assert!(extract_release_info(r#"{"message": "Not Found"}"#).is_none());
    }
}
