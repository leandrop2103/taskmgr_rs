//! Fallback module for older hardware, virtual machines, or systems with broken GPU drivers.
//! Downloads and sets up Mesa3D OpenGL software rasterization DLLs:
//! 1. `dxil.dll`
//! 2. `libgallium_wgl.dll`
//! 3. `opengl32.dll`
//!
//! Stores them in `%LOCALAPPDATA%\taskmgr` and injects the directory into Windows DLL search order
//! using `SetDllDirectoryW` and `PATH`.

use std::os::windows::ffi::OsStrExt;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use windows::core::{BOOL, PCWSTR};

static MESA_DOWNLOADING: AtomicBool = AtomicBool::new(false);

pub fn is_downloading() -> bool {
    MESA_DOWNLOADING.load(Ordering::Acquire)
}

/// Starts Mesa3D download in a background thread if no download is currently active.
/// Returns `true` if a new download started, `false` if one is already in progress.
pub fn start_background_download() -> bool {
    if MESA_DOWNLOADING
        .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
        .is_err()
    {
        return false;
    }
    std::thread::spawn(|| {
        struct ResetGuard;
        impl Drop for ResetGuard {
            fn drop(&mut self) {
                MESA_DOWNLOADING.store(false, Ordering::Release);
            }
        }
        let _guard = ResetGuard;
        if download_mesa_dlls(|_, _| {}).is_ok() {
            let _ = apply_mesa_dll_directory();
        }
    });
    true
}

unsafe extern "system" {
    fn SetDllDirectoryW(lpPathName: PCWSTR) -> BOOL;
}

pub const MESA_FILES: [(&str, &str, u64, &str); 3] = [
    (
        "opengl32.dll",
        "https://github.com/leandrop2103/acesso_remoto_dist/releases/download/v1.0.0/opengl32.dll",
        139_264,
        "bf9453838bf1ed553eac02b38c2014f2199be417ada8850b297c65326f8cbdca",
    ),
    (
        "dxil.dll",
        "https://github.com/leandrop2103/acesso_remoto_dist/releases/download/v1.0.0/dxil.dll",
        3_831_600,
        "feb57253eff0a622561e29b44cedbe86b89fc9a5bc8dc00fa2f98fafd712c2d8",
    ),
    (
        "libgallium_wgl.dll",
        "https://github.com/leandrop2103/acesso_remoto_dist/releases/download/v1.0.0/libgallium_wgl.dll",
        61_582_336,
        "78163c9a5fe4336424ffd935bd640dc7306f2c081d21024c8f0373e4e5d8114b",
    ),
];

/// Returns `%LOCALAPPDATA%\taskmgr` with fallback to `%APPDATA%\Local\taskmgr`.
pub fn get_mesa_dir() -> PathBuf {
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        PathBuf::from(local).join("taskmgr")
    } else if let Some(appdata) = std::env::var_os("APPDATA") {
        PathBuf::from(appdata).join("Local").join("taskmgr")
    } else {
        PathBuf::from(r"C:\ProgramData\taskmgr")
    }
}

/// Checks if all 3 Mesa3D software rendering DLLs are installed and valid.
pub fn is_mesa_installed() -> bool {
    let dir = get_mesa_dir();
    let opengl = dir.join("opengl32.dll");
    let dxil = dir.join("dxil.dll");
    let gallium = dir.join("libgallium_wgl.dll");

    opengl.is_file()
        && dxil.is_file()
        && gallium.is_file()
        && std::fs::metadata(&opengl).map(|m| m.len() > 100_000).unwrap_or(false)
        && std::fs::metadata(&dxil).map(|m| m.len() > 3_000_000).unwrap_or(false)
        && std::fs::metadata(&gallium).map(|m| m.len() > 50_000_000).unwrap_or(false)
}

/// Applies the Mesa3D folder to Windows DLL search directory and prepends to PATH.
pub fn apply_mesa_dll_directory() -> bool {
    let dir = get_mesa_dir();
    if !dir.is_dir() {
        return false;
    }

    // Prepend to process PATH
    if let Some(curr_path) = std::env::var_os("PATH") {
        let mut new_path = dir.as_os_str().to_os_string();
        new_path.push(";");
        new_path.push(curr_path);
        unsafe {
            std::env::set_var("PATH", new_path);
        }
    }

    // SetDllDirectoryW ensures SetDllDirectory search takes precedence before System32
    let wide: Vec<u16> = dir.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
    unsafe {
        SetDllDirectoryW(PCWSTR(wide.as_ptr())).as_bool()
    }
}

/// Downloads the 3 Mesa3D software rendering DLLs using native WinInet.
pub fn download_mesa_dlls<F: Fn(f32, &str)>(progress_cb: F) -> Result<(), String> {
    let dir = get_mesa_dir();
    std::fs::create_dir_all(&dir).map_err(|e| format!("Erro ao criar diretório {}: {e}", dir.display()))?;

    let total_bytes: u64 = MESA_FILES.iter().map(|f| f.2).sum();
    let mut downloaded_bytes: u64 = 0;

    for &(file_name, url, expected_size, expected_sha256) in &MESA_FILES {
        let target_path = dir.join(file_name);
        if target_path.is_file() && std::fs::metadata(&target_path).map(|m| m.len() >= expected_size).unwrap_or(false) {
            downloaded_bytes += expected_size;
            progress_cb(downloaded_bytes as f32 / total_bytes as f32, file_name);
            continue;
        }

        progress_cb(downloaded_bytes as f32 / total_bytes as f32, file_name);

        let bytes = crate::updater::http_get_bytes(url)?;
        if (bytes.len() as u64) < (expected_size / 2) {
            return Err(format!("Download incompleto do arquivo {file_name} ({} bytes recebidos)", bytes.len()));
        }

        let actual_sha = crate::virustotal::sha256_bytes(&bytes);
        if !actual_sha.eq_ignore_ascii_case(expected_sha256) {
            return Err(format!(
                "Falha de integridade SHA-256 em {file_name} (esperado {expected_sha256}, recebido {actual_sha})"
            ));
        }

        let tmp_path = dir.join(format!("{file_name}.tmp"));
        std::fs::write(&tmp_path, &bytes).map_err(|e| format!("Erro ao salvar {file_name}: {e}"))?;

        if target_path.exists() {
            let _ = std::fs::remove_file(&target_path);
        }
        std::fs::rename(&tmp_path, &target_path).map_err(|e| format!("Erro ao renomear {file_name}: {e}"))?;

        downloaded_bytes += expected_size;
        progress_cb(downloaded_bytes as f32 / total_bytes as f32, file_name);
    }

    Ok(())
}
