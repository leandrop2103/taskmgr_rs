//! Thin wrappers over the Win32 APIs used by the app (Windows 10 and 11).

use std::ffi::c_void;
use windows::Win32::Foundation::{CloseHandle, ERROR_MORE_DATA, HANDLE, HMODULE};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::Services::*;
use windows::Win32::System::Threading::*;
use windows::core::{BOOL, HSTRING, PCWSTR, w};

unsafe extern "system" {
    fn FreeLibrary(hLibModule: HMODULE) -> BOOL;
    #[allow(dead_code)]
    fn GetProcessAffinityMask(
        hProcess: HANDLE,
        lpProcessAffinityMask: *mut usize,
        lpSystemAffinityMask: *mut usize,
    ) -> BOOL;
    fn SetProcessAffinityMask(
        hProcess: HANDLE,
        dwProcessAffinityMask: usize,
    ) -> BOOL;
    fn EmptyWorkingSet(hProcess: HANDLE) -> BOOL;
    fn GetForegroundWindow() -> windows::Win32::Foundation::HWND;
    fn GetWindowThreadProcessId(hWnd: windows::Win32::Foundation::HWND, lpdwProcessId: *mut u32) -> u32;
    fn GetLogicalProcessorInformationEx(
        RelationshipType: u32,
        Buffer: *mut u8,
        ReturnedLength: *mut u32,
    ) -> BOOL;
}

pub fn kill(pid: u32) -> Result<(), String> {
    unsafe {
        let h = OpenProcess(PROCESS_TERMINATE, false, pid).map_err(|e| e.to_string())?;
        let r = TerminateProcess(h, 1).map_err(|e| e.to_string());
        let _ = CloseHandle(h);
        r
    }
}

/// Efficiency mode: idle priority class + EcoQoS execution-speed throttling.
pub fn set_efficiency(pid: u32, on: bool) -> Result<(), String> {
    unsafe {
        let h = OpenProcess(PROCESS_SET_INFORMATION, false, pid).map_err(|e| e.to_string())?;
        let state = PROCESS_POWER_THROTTLING_STATE {
            Version: PROCESS_POWER_THROTTLING_CURRENT_VERSION,
            ControlMask: PROCESS_POWER_THROTTLING_EXECUTION_SPEED,
            StateMask: if on { PROCESS_POWER_THROTTLING_EXECUTION_SPEED } else { 0 },
        };
        let r1 = SetProcessInformation(
            h,
            ProcessPowerThrottling,
            &state as *const _ as *const c_void,
            std::mem::size_of::<PROCESS_POWER_THROTTLING_STATE>() as u32,
        );
        let r2 = SetPriorityClass(h, if on { IDLE_PRIORITY_CLASS } else { NORMAL_PRIORITY_CLASS });
        let _ = CloseHandle(h);
        r1.and(r2).map_err(|e| e.to_string())
    }
}

pub fn set_priority(pid: u32, class: PROCESS_CREATION_FLAGS) -> Result<(), String> {
    unsafe {
        let h = OpenProcess(PROCESS_SET_INFORMATION, false, pid).map_err(|e| e.to_string())?;
        let r = SetPriorityClass(h, class).map_err(|e| e.to_string());
        let _ = CloseHandle(h);
        r
    }
}

pub fn get_priority(pid: u32) -> Result<PROCESS_CREATION_FLAGS, String> {
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).map_err(|e| e.to_string())?;
        let pri = GetPriorityClass(h);
        let _ = CloseHandle(h);
        if pri == 0 {
            Err("Falha ao obter prioridade".into())
        } else {
            Ok(PROCESS_CREATION_FLAGS(pri))
        }
    }
}

#[allow(dead_code)]
pub fn get_process_affinity(pid: u32) -> Result<(usize, usize), String> {
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_INFORMATION, false, pid)
            .or_else(|_| OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid))
            .map_err(|e| e.to_string())?;
        let mut proc_mask = 0usize;
        let mut sys_mask = 0usize;
        let ok = GetProcessAffinityMask(h, &mut proc_mask, &mut sys_mask);
        let _ = CloseHandle(h);
        if ok.as_bool() {
            Ok((proc_mask, sys_mask))
        } else {
            Err("Falha ao consultar afinidade de CPU".into())
        }
    }
}

pub fn set_process_affinity(pid: u32, mask: usize) -> Result<(), String> {
    unsafe {
        let h = OpenProcess(PROCESS_SET_INFORMATION, false, pid).map_err(|e| e.to_string())?;
        let ok = SetProcessAffinityMask(h, mask);
        let _ = CloseHandle(h);
        if ok.as_bool() {
            Ok(())
        } else {
            Err("Falha ao definir afinidade de CPU".into())
        }
    }
}

#[allow(dead_code)]
pub fn get_process_io_priority(pid: u32) -> Option<u32> {
    unsafe {
        let Ok(h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
            return None;
        };
        let Ok(ntdll) = windows::Win32::System::LibraryLoader::GetModuleHandleA(windows::core::s!("ntdll.dll")) else {
            let _ = CloseHandle(h);
            return None;
        };
        let Some(proc) = windows::Win32::System::LibraryLoader::GetProcAddress(ntdll, windows::core::s!("NtQueryInformationProcess")) else {
            let _ = CloseHandle(h);
            return None;
        };
        type NtQueryInformationProcessFn = unsafe extern "system" fn(HANDLE, u32, *mut c_void, u32, *mut u32) -> i32;
        let query_fn: NtQueryInformationProcessFn = std::mem::transmute(proc);
        let mut io_priority = 2u32; // Normal
        let mut ret_len = 0u32;
        let status = query_fn(h, 33, &mut io_priority as *mut _ as *mut c_void, 4, &mut ret_len);
        let _ = CloseHandle(h);
        if status >= 0 {
            Some(io_priority)
        } else {
            None
        }
    }
}

pub fn set_process_io_priority(pid: u32, io_priority: u32) -> Result<(), String> {
    unsafe {
        let h = OpenProcess(PROCESS_SET_INFORMATION, false, pid).map_err(|e| e.to_string())?;
        let ntdll = windows::Win32::System::LibraryLoader::GetModuleHandleA(windows::core::s!("ntdll.dll"))
            .map_err(|e| {
                let _ = CloseHandle(h);
                e.to_string()
            })?;
        let Some(proc) = windows::Win32::System::LibraryLoader::GetProcAddress(ntdll, windows::core::s!("NtSetInformationProcess")) else {
            let _ = CloseHandle(h);
            return Err("NtSetInformationProcess não encontrado".into());
        };
        type NtSetInformationProcessFn = unsafe extern "system" fn(HANDLE, u32, *const c_void, u32) -> i32;
        let set_fn: NtSetInformationProcessFn = std::mem::transmute(proc);
        let status = set_fn(h, 33, &io_priority as *const _ as *const c_void, 4);
        let _ = CloseHandle(h);
        if status >= 0 {
            Ok(())
        } else {
            Err(format!("Falha ao definir Prioridade de E/S (código 0x{:08X})", status as u32))
        }
    }
}

pub fn set_process_memory_priority(pid: u32, mem_priority: u32) -> Result<(), String> {
    unsafe {
        let h = OpenProcess(PROCESS_SET_INFORMATION, false, pid).map_err(|e| e.to_string())?;
        let ntdll = windows::Win32::System::LibraryLoader::GetModuleHandleA(windows::core::s!("ntdll.dll"))
            .map_err(|e| {
                let _ = CloseHandle(h);
                e.to_string()
            })?;
        let Some(proc) = windows::Win32::System::LibraryLoader::GetProcAddress(ntdll, windows::core::s!("NtSetInformationProcess")) else {
            let _ = CloseHandle(h);
            return Err("NtSetInformationProcess não encontrado".into());
        };
        type NtSetInformationProcessFn = unsafe extern "system" fn(HANDLE, u32, *const c_void, u32) -> i32;
        let set_fn: NtSetInformationProcessFn = std::mem::transmute(proc);
        let status = set_fn(h, 39, &mem_priority as *const _ as *const c_void, 4); // ProcessPagePriority = 39
        let _ = CloseHandle(h);
        if status >= 0 {
            Ok(())
        } else {
            Err(format!("Falha ao definir Prioridade de Memória (código 0x{:08X})", status as u32))
        }
    }
}

pub fn get_foreground_process_id() -> u32 {
    unsafe {
        let hwnd = GetForegroundWindow();
        if hwnd.is_invalid() || hwnd.0.is_null() {
            return 0;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, &mut pid);
        pid
    }
}

pub fn flush_system_working_sets() -> (usize, u64) {
    let mut procs_trimmed = 0usize;
    unsafe {
        let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return (0, 0);
        };
        let mut entry = PROCESSENTRY32W {
            dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        if Process32FirstW(snap, &mut entry).is_ok() {
            loop {
                let pid = entry.th32ProcessID;
                if pid > 4 {
                    if let Ok(h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SET_QUOTA, false, pid) {
                        if EmptyWorkingSet(h).as_bool() {
                            procs_trimmed += 1;
                        }
                        let _ = CloseHandle(h);
                    }
                }
                if Process32NextW(snap, &mut entry).is_err() {
                    break;
                }
            }
        }
        let _ = CloseHandle(snap);
    }
    (procs_trimmed, 0)
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct GROUP_AFFINITY_INFO {
    mask: usize,
    group: u16,
    reserved: [u16; 3],
}

#[repr(C)]
#[derive(Clone, Copy)]
struct PROCESSOR_RELATIONSHIP_INFO {
    flags: u8,
    efficiency_class: u8,
    reserved: [u8; 20],
    group_count: u16,
    group_mask: [GROUP_AFFINITY_INFO; 1],
}

#[repr(C)]
struct SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX_INFO {
    relationship: u32,
    size: u32,
    processor: PROCESSOR_RELATIONSHIP_INFO,
}

pub fn get_cpu_core_topology() -> crate::lasso::CpuCoreTopology {
    let num_cpus = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(8)
        .min(64);
    let all_mask = if num_cpus >= 64 { usize::MAX } else { (1usize << num_cpus) - 1 };

    let mut topo = crate::lasso::CpuCoreTopology {
        total_logical_cores: num_cpus,
        p_core_mask: all_mask,
        e_core_mask: 0,
        is_hybrid: false,
    };

    unsafe {
        let mut len = 0u32;
        let _ = GetLogicalProcessorInformationEx(0, std::ptr::null_mut(), &mut len); // 0 = RelationProcessorCore
        if len == 0 {
            return topo;
        }

        let mut buf = vec![0u8; len as usize];
        if GetLogicalProcessorInformationEx(0, buf.as_mut_ptr(), &mut len).as_bool() {
            let mut offset = 0usize;
            let mut core_infos: Vec<(u8, usize)> = Vec::new();
            while offset + std::mem::size_of::<SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX_INFO>() <= len as usize {
                let info = &*(buf.as_ptr().add(offset) as *const SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX_INFO);
                if info.relationship == 0 && info.processor.group_count > 0 {
                    let eff = info.processor.efficiency_class;
                    let mask = info.processor.group_mask[0].mask;
                    core_infos.push((eff, mask));
                }
                if info.size == 0 {
                    break;
                }
                offset += info.size as usize;
            }

            if !core_infos.is_empty() {
                let min_eff = core_infos.iter().map(|(e, _)| *e).min().unwrap_or(0);
                let max_eff = core_infos.iter().map(|(e, _)| *e).max().unwrap_or(0);
                if max_eff > min_eff {
                    // Hybrid architecture (e.g. Intel 12th-14th Gen or AMD hybrid)
                    let mut p_mask = 0usize;
                    let mut e_mask = 0usize;
                    for (eff, mask) in core_infos {
                        if eff == max_eff {
                            p_mask |= mask;
                        } else {
                            e_mask |= mask;
                        }
                    }
                    if p_mask > 0 && e_mask > 0 {
                        topo.p_core_mask = p_mask;
                        topo.e_core_mask = e_mask;
                        topo.is_hybrid = true;
                    }
                }
            }
        }
    }

    topo
}

pub fn suspend_process(pid: u32) -> Result<(), String> {
    unsafe {
        let h = OpenProcess(PROCESS_SUSPEND_RESUME, false, pid).map_err(|e| e.to_string())?;
        type NtSuspendProcessFn = unsafe extern "system" fn(windows::Win32::Foundation::HANDLE) -> i32;
        let ntdll = windows::Win32::System::LibraryLoader::GetModuleHandleA(windows::core::s!("ntdll.dll"))
            .map_err(|e| e.to_string())?;
        let proc = windows::Win32::System::LibraryLoader::GetProcAddress(ntdll, windows::core::s!("NtSuspendProcess"));
        let res = if let Some(p) = proc {
            let func: NtSuspendProcessFn = std::mem::transmute(p);
            let status = func(h);
            if status >= 0 {
                Ok(())
            } else {
                Err(format!("NtSuspendProcess falhou com status: 0x{:08X}", status as u32))
            }
        } else {
            Err("NtSuspendProcess não encontrado em ntdll.dll".into())
        };
        let _ = CloseHandle(h);
        res
    }
}

pub fn resume_process(pid: u32) -> Result<(), String> {
    unsafe {
        let h = OpenProcess(PROCESS_SUSPEND_RESUME, false, pid).map_err(|e| e.to_string())?;
        type NtResumeProcessFn = unsafe extern "system" fn(windows::Win32::Foundation::HANDLE) -> i32;
        let ntdll = windows::Win32::System::LibraryLoader::GetModuleHandleA(windows::core::s!("ntdll.dll"))
            .map_err(|e| e.to_string())?;
        let proc = windows::Win32::System::LibraryLoader::GetProcAddress(ntdll, windows::core::s!("NtResumeProcess"));
        let res = if let Some(p) = proc {
            let func: NtResumeProcessFn = std::mem::transmute(p);
            let status = func(h);
            if status >= 0 {
                Ok(())
            } else {
                Err(format!("NtResumeProcess falhou com status: 0x{:08X}", status as u32))
            }
        } else {
            Err("NtResumeProcess não encontrado em ntdll.dll".into())
        };
        let _ = CloseHandle(h);
        res
    }
}

pub fn kill_process_tree(root_pid: u32) -> Result<usize, String> {
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0).map_err(|e| e.to_string())?;
        let mut entry = PROCESSENTRY32W {
            dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut children_map: std::collections::HashMap<u32, Vec<u32>> = std::collections::HashMap::new();
        if Process32FirstW(snap, &mut entry).is_ok() {
            loop {
                children_map.entry(entry.th32ParentProcessID).or_default().push(entry.th32ProcessID);
                if Process32NextW(snap, &mut entry).is_err() {
                    break;
                }
            }
        }
        let _ = CloseHandle(snap);

        let mut to_kill = Vec::new();
        let mut queue = std::collections::VecDeque::new();
        queue.push_back(root_pid);
        while let Some(pid) = queue.pop_front() {
            to_kill.push(pid);
            if let Some(children) = children_map.get(&pid) {
                for &child in children {
                    queue.push_back(child);
                }
            }
        }

        let mut killed = 0;
        for &pid in to_kill.iter().rev() {
            if let Ok(h) = OpenProcess(PROCESS_TERMINATE, false, pid) {
                if TerminateProcess(h, 1).is_ok() {
                    killed += 1;
                }
                let _ = CloseHandle(h);
            }
        }
        Ok(killed)
    }
}

pub fn create_process_dump(pid: u32, exe_name: &str) -> Result<String, String> {
    create_process_dump_ex(pid, exe_name, false)
}

pub fn create_process_dump_ex(pid: u32, exe_name: &str, full_dump: bool) -> Result<String, String> {
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::Storage::FileSystem::{CreateFileW, FILE_GENERIC_WRITE, FILE_SHARE_READ, CREATE_ALWAYS, FILE_ATTRIBUTE_NORMAL};

    let desktop_dir = std::env::var("USERPROFILE")
        .map(|p| format!("{}\\Desktop", p))
        .unwrap_or_else(|_| "C:\\".to_string());
    let kind_tag = if full_dump { "full" } else { "mini" };
    let filename = format!("{}_{}_{}_{}.dmp", exe_name.trim_end_matches(".exe"), pid, kind_tag, std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0));
    let full_path = format!("{}\\{}", desktop_dir, filename);

    unsafe {
        let h_proc = OpenProcess(PROCESS_QUERY_INFORMATION | PROCESS_VM_READ, false, pid)
            .map_err(|e| format!("Não foi possível abrir processo para leitura de dump: {e}"))?;

        let wide_path: Vec<u16> = full_path.encode_utf16().chain(std::iter::once(0)).collect();
        let h_file = CreateFileW(
            windows::core::PCWSTR(wide_path.as_ptr()),
            FILE_GENERIC_WRITE.0,
            FILE_SHARE_READ,
            None,
            CREATE_ALWAYS,
            FILE_ATTRIBUTE_NORMAL,
            None,
        ).map_err(|e| {
            let _ = CloseHandle(h_proc);
            format!("Não foi possível criar arquivo de dump: {e}")
        })?;

        let dbghelp = windows::Win32::System::LibraryLoader::LoadLibraryA(windows::core::s!("dbghelp.dll"))
            .map_err(|e| {
                let _ = CloseHandle(h_file);
                let _ = CloseHandle(h_proc);
                format!("dbghelp.dll não encontrado: {e}")
            })?;

        type MiniDumpWriteDumpFn = unsafe extern "system" fn(
            HANDLE,
            u32,
            HANDLE,
            u32,
            *const c_void,
            *const c_void,
            *const c_void,
        ) -> windows::core::BOOL;

        let proc_addr = windows::Win32::System::LibraryLoader::GetProcAddress(dbghelp, windows::core::s!("MiniDumpWriteDump"));
        let res = if let Some(f) = proc_addr {
            let func: MiniDumpWriteDumpFn = std::mem::transmute(f);
            let dump_type: u32 = if full_dump { 0x00000002 } else { 0x00000000 | 0x00000001 };
            let ok = func(h_proc, pid, h_file, dump_type, std::ptr::null(), std::ptr::null(), std::ptr::null());
            if ok.as_bool() {
                Ok(full_path.clone())
            } else {
                Err("Falha na chamada MiniDumpWriteDump".into())
            }
        } else {
            Err("Função MiniDumpWriteDump não encontrada em dbghelp.dll".into())
        };

        let _ = FreeLibrary(dbghelp);
        let _ = CloseHandle(h_file);
        let _ = CloseHandle(h_proc);
        res
    }
}

pub fn is_taskmgr_replaced() -> bool {
    use winreg::RegKey;
    use winreg::enums::HKEY_LOCAL_MACHINE;
    RegKey::predef(HKEY_LOCAL_MACHINE)
        .open_subkey(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\Image File Execution Options\taskmgr.exe")
        .and_then(|k| k.get_value::<String, _>("Debugger"))
        .is_ok()
}

pub fn set_taskmgr_replaced(enable: bool) -> Result<(), String> {
    use winreg::RegKey;
    use winreg::enums::HKEY_LOCAL_MACHINE;
    let ifeo = RegKey::predef(HKEY_LOCAL_MACHINE)
        .open_subkey_with_flags(
            r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\Image File Execution Options",
            winreg::enums::KEY_ALL_ACCESS,
        )
        .map_err(|e| format!("Requer privilégios de Administrador para alterar o Registro: {e}"))?;

    if enable {
        let (key, _) = ifeo.create_subkey("taskmgr.exe")
            .map_err(|e| format!("Erro ao criar chave taskmgr.exe: {e}"))?;
        let current_exe = std::env::current_exe()
            .map_err(|e| format!("Erro ao obter caminho do executável: {e}"))?;

        // CRITICAL: In Windows Image File Execution Options (IFEO), the debugger executable
        // CANNOT be named "taskmgr.exe" (case-insensitive). If the debugger is named "taskmgr.exe",
        // Windows intercepts the debugger itself in an infinite recursion loop, failing with:
        // "A área de dados transferida para uma chamada do sistema é muito pequena." (ERROR_INSUFFICIENT_BUFFER).
        let file_name = current_exe
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or_default();

        let target_exe = if file_name.eq_ignore_ascii_case("taskmgr.exe") {
            let parent = current_exe.parent().unwrap_or(std::path::Path::new("."));
            let companion = parent.join("taskmgr_rs.exe");
            if std::fs::copy(&current_exe, &companion).is_ok() {
                companion
            } else {
                let local_app_data = std::env::var("LOCALAPPDATA")
                    .map(std::path::PathBuf::from)
                    .unwrap_or_else(|_| std::env::temp_dir());
                let app_dir = local_app_data.join("TaskmgrRs");
                let _ = std::fs::create_dir_all(&app_dir);
                let fallback = app_dir.join("taskmgr_rs.exe");
                let _ = std::fs::copy(&current_exe, &fallback);
                fallback
            }
        } else {
            current_exe
        };

        let val = format!("\"{}\"", target_exe.to_string_lossy());
        key.set_value("Debugger", &val)
            .map_err(|e| format!("Erro ao gravar Debugger: {e}"))?;
    } else {
        let _ = ifeo.delete_subkey_all("taskmgr.exe");
    }
    Ok(())
}

pub fn enable_debug_privilege() {
    use windows::Win32::Security::{
        AdjustTokenPrivileges, LookupPrivilegeValueW, LUID_AND_ATTRIBUTES, SE_PRIVILEGE_ENABLED,
        TOKEN_ADJUST_PRIVILEGES, TOKEN_PRIVILEGES, TOKEN_QUERY,
    };
    use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
    unsafe {
        let mut token = HANDLE::default();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_ADJUST_PRIVILEGES | TOKEN_QUERY, &mut token).is_ok() {
            let wide_name: Vec<u16> = "SeDebugPrivilege".encode_utf16().chain(std::iter::once(0)).collect();
            let mut luid = windows::Win32::Foundation::LUID::default();
            if LookupPrivilegeValueW(None, PCWSTR(wide_name.as_ptr()), &mut luid).is_ok() {
                let tp = TOKEN_PRIVILEGES {
                    PrivilegeCount: 1,
                    Privileges: [LUID_AND_ATTRIBUTES {
                        Luid: luid,
                        Attributes: SE_PRIVILEGE_ENABLED,
                    }],
                };
                let _ = AdjustTokenPrivileges(token, false, Some(&tp), 0, None, None);
            }
            let _ = CloseHandle(token);
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct ProcessModule {
    pub name: String,
    pub path: String,
    pub base_addr: usize,
    pub size_bytes: u32,
}

pub fn get_process_modules(pid: u32) -> Vec<ProcessModule> {
    use windows::Win32::System::Diagnostics::ToolHelp::{
        MODULEENTRY32W, Module32FirstW, Module32NextW, TH32CS_SNAPMODULE, TH32CS_SNAPMODULE32,
    };
    use windows::Win32::System::ProcessStatus::{
        EnumProcessModulesEx, GetModuleFileNameExW, GetModuleInformation, LIST_MODULES_ALL, MODULEINFO,
    };
    use windows::Win32::Foundation::HMODULE;

    let mut modules = Vec::new();
    if pid <= 4 {
        return modules;
    }

    unsafe {
        // 1. Try ToolHelp snapshot: first with standard TH32CS_SNAPMODULE, then fallback to combined
        let snap_res = CreateToolhelp32Snapshot(TH32CS_SNAPMODULE, pid)
            .or_else(|_| CreateToolhelp32Snapshot(TH32CS_SNAPMODULE | TH32CS_SNAPMODULE32, pid));

        if let Ok(snap) = snap_res {
            let mut me = MODULEENTRY32W {
                dwSize: std::mem::size_of::<MODULEENTRY32W>() as u32,
                ..Default::default()
            };
            if Module32FirstW(snap, &mut me).is_ok() {
                loop {
                    let name = String::from_utf16_lossy(&me.szModule);
                    let name = name.trim_matches(char::from(0)).to_string();
                    let path = String::from_utf16_lossy(&me.szExePath);
                    let path = path.trim_matches(char::from(0)).to_string();
                    modules.push(ProcessModule {
                        name,
                        path,
                        base_addr: me.modBaseAddr as usize,
                        size_bytes: me.modBaseSize,
                    });
                    if Module32NextW(snap, &mut me).is_err() {
                        break;
                    }
                }
            }
            let _ = CloseHandle(snap);
        }

        // 2. PSAPI fallback if Toolhelp returned 0 modules
        if modules.is_empty() {
            let flags = PROCESS_QUERY_INFORMATION | PROCESS_VM_READ;
            if let Ok(h_proc) = OpenProcess(flags, false, pid) {
                let mut h_mods = [HMODULE::default(); 1024];
                let mut cb_needed = 0u32;
                if EnumProcessModulesEx(
                    h_proc,
                    h_mods.as_mut_ptr(),
                    (h_mods.len() * std::mem::size_of::<HMODULE>()) as u32,
                    &mut cb_needed,
                    LIST_MODULES_ALL,
                ).is_ok() {
                    let count = (cb_needed as usize / std::mem::size_of::<HMODULE>()).min(h_mods.len());
                    for &hm in &h_mods[..count] {
                        if hm.is_invalid() || hm.0.is_null() {
                            continue;
                        }
                        let mut path_buf = [0u16; 1024];
                        let len = GetModuleFileNameExW(Some(h_proc), Some(hm), &mut path_buf);
                        let path = if len > 0 {
                            String::from_utf16_lossy(&path_buf[..len as usize])
                        } else {
                            String::new()
                        };
                        let name = std::path::Path::new(&path)
                            .file_name()
                            .map(|f| f.to_string_lossy().to_string())
                            .unwrap_or_else(|| format!("0x{:016X}", hm.0 as usize));

                        let mut mi = MODULEINFO::default();
                        let (base_addr, size_bytes) = if GetModuleInformation(h_proc, hm, &mut mi, std::mem::size_of::<MODULEINFO>() as u32).is_ok() {
                            (mi.lpBaseOfDll as usize, mi.SizeOfImage)
                        } else {
                            (hm.0 as usize, 0)
                        };
                        modules.push(ProcessModule {
                            name,
                            path,
                            base_addr,
                            size_bytes,
                        });
                    }
                }
                let _ = CloseHandle(h_proc);
            }
        }
    }
    modules
}

#[derive(Clone, Debug)]
pub struct ModuleSearchResult {
    pub pid: u32,
    pub proc_name: String,
    pub module_name: String,
    pub path: String,
}

pub fn search_modules_across_processes(query: &str, sys_pids: &[(u32, String)]) -> Vec<ModuleSearchResult> {
    let q = query.to_lowercase();
    let mut results = Vec::new();
    for &(pid, ref proc_name) in sys_pids {
        if pid <= 4 {
            continue;
        }
        let mods = get_process_modules(pid);
        for m in mods {
            if m.name.to_lowercase().contains(&q) || m.path.to_lowercase().contains(&q) {
                results.push(ModuleSearchResult {
                    pid,
                    proc_name: proc_name.clone(),
                    module_name: m.name,
                    path: m.path,
                });
            }
        }
    }
    results
}

pub fn get_process_integrity_level(pid: u32) -> String {
    use windows::Win32::Security::{GetTokenInformation, TOKEN_QUERY, TokenIntegrityLevel, TOKEN_MANDATORY_LABEL};
    use windows::Win32::Foundation::HANDLE;
    unsafe {
        let Ok(h_proc) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
            return "Médio".into();
        };
        let mut token = HANDLE::default();
        let Ok(_) = windows::Win32::System::Threading::OpenProcessToken(h_proc, TOKEN_QUERY, &mut token) else {
            let _ = CloseHandle(h_proc);
            return "Médio".into();
        };

        let mut len = 0u32;
        let _ = GetTokenInformation(token, TokenIntegrityLevel, None, 0, &mut len);
        let res = if len > 0 {
            let mut buf = vec![0u8; len as usize];
            if GetTokenInformation(token, TokenIntegrityLevel, Some(buf.as_mut_ptr() as *mut c_void), len, &mut len).is_ok() {
                let label = &*(buf.as_ptr() as *const TOKEN_MANDATORY_LABEL);
                let count_ptr = windows::Win32::Security::GetSidSubAuthorityCount(label.Label.Sid);
                if !count_ptr.is_null() && *count_ptr > 0 {
                    let sub_auth = windows::Win32::Security::GetSidSubAuthority(label.Label.Sid, (*count_ptr as u32) - 1);
                    if !sub_auth.is_null() {
                        let rid = *sub_auth;
                        if rid < 0x2000 {
                            "Untrusted".to_string()
                        } else if rid < 0x3000 {
                            "Baixo (Sandbox)".to_string()
                        } else if rid < 0x4000 {
                            "Médio".to_string()
                        } else if rid < 0x5000 {
                            "Alto (Admin)".to_string()
                        } else {
                            "Sistema".to_string()
                        }
                    } else {
                        "Médio".to_string()
                    }
                } else {
                    "Médio".to_string()
                }
            } else {
                "Médio".to_string()
            }
        } else {
            "Médio".to_string()
        };
        let _ = CloseHandle(token);
        let _ = CloseHandle(h_proc);
        res
    }
}

pub fn total_threads() -> u32 {
    unsafe {
        let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return 0;
        };
        let mut e = PROCESSENTRY32W {
            dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut total = 0;
        if Process32FirstW(snap, &mut e).is_ok() {
            loop {
                total += e.cntThreads;
                if Process32NextW(snap, &mut e).is_err() {
                    break;
                }
            }
        }
        let _ = CloseHandle(snap);
        total
    }
}

#[allow(dead_code)]
pub fn total_handles(_pids: impl IntoIterator<Item = u32>) -> u32 {
    get_performance_info().handle_count
}

#[derive(Clone, Copy)]
pub struct CpuCaches {
    pub l1_kb: u32,
    pub l2_kb: u32,
    pub l3_kb: u32,
    pub sockets: u32,
    pub physical_cores: u32,
    pub virt_enabled: bool,
}

impl Default for CpuCaches {
    fn default() -> Self {
        Self {
            l1_kb: 256,
            l2_kb: 1024,
            l3_kb: 8192,
            sockets: 1,
            physical_cores: 4,
            virt_enabled: true,
        }
    }
}

pub fn get_cpu_caches() -> CpuCaches {
    use windows::Win32::System::SystemInformation::*;
    let mut caches = CpuCaches::default();
    unsafe {
        caches.virt_enabled = IsProcessorFeaturePresent(PF_VIRT_FIRMWARE_ENABLED).as_bool();
        let mut len = 0u32;
        let _ = GetLogicalProcessorInformation(None, &mut len);
        if len > 0 {
            let elem_size = std::mem::size_of::<SYSTEM_LOGICAL_PROCESSOR_INFORMATION>();
            let count = (len as usize).div_ceil(elem_size);
            let mut buf = vec![SYSTEM_LOGICAL_PROCESSOR_INFORMATION::default(); count];
            let mut actual_len = (count * elem_size) as u32;
            if GetLogicalProcessorInformation(Some(buf.as_mut_ptr()), &mut actual_len).is_ok() {
                let valid_count = (actual_len as usize) / elem_size;
                let mut l1 = 0u32;
                let mut l2 = 0u32;
                let mut l3 = 0u32;
                let mut sockets = 0u32;
                let mut cores = 0u32;
                for it in &buf[..valid_count.min(buf.len())] {
                    if it.Relationship == RelationCache {
                        let c = it.Anonymous.Cache;
                        match c.Level {
                            1 => l1 += c.Size / 1024,
                            2 => l2 += c.Size / 1024,
                            3 => l3 += c.Size / 1024,
                            _ => {}
                        }
                    } else if it.Relationship == RelationProcessorPackage {
                        sockets += 1;
                    } else if it.Relationship == RelationProcessorCore {
                        cores += 1;
                    }
                }
                if l1 > 0 {
                    caches.l1_kb = l1;
                }
                if l2 > 0 {
                    caches.l2_kb = l2;
                }
                if l3 > 0 {
                    caches.l3_kb = l3;
                }
                if sockets > 0 {
                    caches.sockets = sockets;
                }
                if cores > 0 {
                    caches.physical_cores = cores;
                }
            }
        }
    }
    caches
}

#[derive(Clone, Default)]
pub struct RamHardwareInfo {
    pub speed_mhz: u32,
    pub slots_used: u32,
    pub slots_total: u32,
    pub form_factor: String,
    pub hardware_reserved_bytes: u64,
}

pub fn get_ram_hardware_info(usable_bytes: u64) -> RamHardwareInfo {
    let mut info = RamHardwareInfo {
        speed_mhz: 1333,
        slots_used: 2,
        slots_total: 4,
        form_factor: "DIMM".into(),
        hardware_reserved_bytes: 52 * 1024 * 1024,
    };

    unsafe {
        let mut kb = 0u64;
        if windows::Win32::System::SystemInformation::GetPhysicallyInstalledSystemMemory(&mut kb).is_ok() {
            let total_installed = kb * 1024;
            if total_installed > usable_bytes {
                info.hardware_reserved_bytes = total_installed - usable_bytes;
            }
        }
    }

    unsafe {
        use windows::Win32::System::SystemInformation::{FIRMWARE_TABLE_PROVIDER, GetSystemFirmwareTable};
        let sig = FIRMWARE_TABLE_PROVIDER(0x52534D42); // 'RSMB'
        let size = GetSystemFirmwareTable(sig, 0, None);
        if size > 0 {
            let mut buf = vec![0u8; size as usize];
            if GetSystemFirmwareTable(sig, 0, Some(&mut buf)) == size && buf.len() > 8 {
                let smbios_data = &buf[8..];
                let mut offset = 0;
                let mut speed = 0u32;
                let mut slots_used = 0u32;
                let mut slots_total = 0u32;
                let mut form_factor = "DIMM".to_string();

                while offset + 4 <= smbios_data.len() {
                    let header_type = smbios_data[offset];
                    let header_len = smbios_data[offset + 1] as usize;
                    if header_len < 4 || offset + header_len > smbios_data.len() {
                        break;
                    }
                    if header_type == 127 {
                        break;
                    }
                    if header_type == 17 && header_len >= 0x10 && offset + 0x0E < smbios_data.len() {
                        slots_total += 1;
                        let mem_sz = u16::from_le_bytes([smbios_data[offset + 0x0C], smbios_data[offset + 0x0D]]);
                        if mem_sz > 0 && mem_sz != 0xFFFF {
                            slots_used += 1;
                        }
                        let ff = smbios_data[offset + 0x0E];
                        if ff == 0x09 {
                            form_factor = "SODIMM".into();
                        } else if ff == 0x08 {
                            form_factor = "DIMM".into();
                        }
                        if header_len >= 0x17 && offset + 0x16 < smbios_data.len() {
                            let sp = u16::from_le_bytes([smbios_data[offset + 0x15], smbios_data[offset + 0x16]]);
                            if sp > 0 && sp != 0xFFFF {
                                speed = sp as u32;
                            }
                        }
                    }

                    let mut next_offset = offset + header_len;
                    while next_offset + 1 < smbios_data.len() {
                        if smbios_data[next_offset] == 0 && smbios_data[next_offset + 1] == 0 {
                            next_offset += 2;
                            break;
                        }
                        next_offset += 1;
                    }
                    if next_offset <= offset {
                        break;
                    }
                    offset = next_offset;
                }

                if speed > 0 {
                    info.speed_mhz = speed;
                }
                if slots_total > 0 {
                    info.slots_total = slots_total;
                    info.slots_used = slots_used.max(1);
                }
                info.form_factor = form_factor;
            }
        }
    }

    info
}

#[derive(Default, Clone, Copy)]
#[allow(dead_code)]
pub struct WinPerfInfo {
    pub commit_total_bytes: u64,
    pub commit_limit_bytes: u64,
    pub paged_pool_bytes: u64,
    pub nonpaged_pool_bytes: u64,
    pub system_cache_bytes: u64,
    pub handle_count: u32,
    pub process_count: u32,
    pub thread_count: u32,
}

#[derive(Default, Clone, Copy, Debug)]
pub struct WinGlobalMemory {
    pub total_phys: u64,
    pub avail_phys: u64,
    pub in_use_phys: u64,
    #[allow(dead_code)]
    pub memory_load: u32,
}

pub fn get_global_memory_status() -> WinGlobalMemory {
    use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    unsafe {
        let mut ms = MEMORYSTATUSEX {
            dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32,
            ..Default::default()
        };
        if GlobalMemoryStatusEx(&mut ms).is_ok() {
            WinGlobalMemory {
                total_phys: ms.ullTotalPhys,
                avail_phys: ms.ullAvailPhys,
                in_use_phys: ms.ullTotalPhys.saturating_sub(ms.ullAvailPhys),
                memory_load: ms.dwMemoryLoad,
            }
        } else {
            WinGlobalMemory::default()
        }
    }
}

pub fn get_process_other_io(pid: u32) -> Option<u64> {
    use windows::Win32::System::Threading::{OpenProcess, GetProcessIoCounters, PROCESS_QUERY_LIMITED_INFORMATION, IO_COUNTERS};
    use windows::Win32::Foundation::CloseHandle;
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut io = IO_COUNTERS::default();
        let ok = GetProcessIoCounters(handle, &mut io).is_ok();
        let _ = CloseHandle(handle);
        if ok {
            Some(io.OtherTransferCount)
        } else {
            None
        }
    }
}

pub fn get_visible_window_pids() -> std::collections::HashSet<u32> {
    use windows::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetWindowTextLengthW, GetWindowThreadProcessId, IsWindowVisible,
    };
    use windows::Win32::Foundation::{HWND, LPARAM};
    use windows::core::BOOL;
    let mut pids = std::collections::HashSet::new();
    unsafe extern "system" fn enum_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
        unsafe {
            if IsWindowVisible(hwnd).as_bool() && GetWindowTextLengthW(hwnd) > 0 {
                let mut pid = 0u32;
                GetWindowThreadProcessId(hwnd, Some(&mut pid));
                if pid > 0 {
                    let set = &mut *(lparam.0 as *mut std::collections::HashSet<u32>);
                    set.insert(pid);
                }
            }
            BOOL(1)
        }
    }
    unsafe {
        let ptr = &mut pids as *mut std::collections::HashSet<u32>;
        let _ = EnumWindows(Some(enum_proc), LPARAM(ptr as isize));
    }
    pids
}

pub fn get_performance_info() -> WinPerfInfo {
    use windows::Win32::System::ProcessStatus::*;
    unsafe {
        let mut pi = PERFORMANCE_INFORMATION {
            cb: std::mem::size_of::<PERFORMANCE_INFORMATION>() as u32,
            ..Default::default()
        };
        if GetPerformanceInfo(&mut pi, std::mem::size_of::<PERFORMANCE_INFORMATION>() as u32).is_ok() {
            let page = pi.PageSize as u64;
            WinPerfInfo {
                commit_total_bytes: pi.CommitTotal as u64 * page,
                commit_limit_bytes: pi.CommitLimit as u64 * page,
                paged_pool_bytes: pi.KernelPaged as u64 * page,
                nonpaged_pool_bytes: pi.KernelNonpaged as u64 * page,
                system_cache_bytes: pi.SystemCache as u64 * page,
                handle_count: pi.HandleCount,
                process_count: pi.ProcessCount,
                thread_count: pi.ThreadCount,
            }
        } else {
            WinPerfInfo::default()
        }
    }
}

#[derive(Clone, Default, Debug)]
#[allow(dead_code)]
pub struct PhysicalDiskInfo {
    pub index: usize,
    pub friendly_name: String,
    pub bus_type: String,
}

pub fn query_physical_disks() -> Vec<PhysicalDiskInfo> {
    use winreg::RegKey;
    use winreg::enums::HKEY_LOCAL_MACHINE;

    let mut result = Vec::new();
    let Ok(enum_key) = RegKey::predef(HKEY_LOCAL_MACHINE).open_subkey(r"SYSTEM\CurrentControlSet\Services\disk\Enum") else {
        return result;
    };

    let count: u32 = enum_key.get_value("Count").unwrap_or(0);
    for i in 0..count {
        let val_name = i.to_string();
        let Ok(dev_path) = enum_key.get_value::<String, _>(&val_name) else {
            continue;
        };

        let bus = if dev_path.starts_with("USB") {
            "USB"
        } else if dev_path.starts_with("IDE") {
            "ATA"
        } else if dev_path.starts_with("SCSI") {
            "SATA"
        } else if dev_path.to_uppercase().contains("NVME") {
            "NVMe"
        } else {
            "ATA"
        };

        let subpath = format!(r"SYSTEM\CurrentControlSet\Enum\{}", dev_path);
        let mut friendly = String::new();
        if let Ok(dev_key) = RegKey::predef(HKEY_LOCAL_MACHINE).open_subkey(&subpath) {
            friendly = dev_key.get_value::<String, _>("FriendlyName").unwrap_or_default();
            if friendly.is_empty() {
                friendly = dev_key.get_value::<String, _>("DeviceDesc").unwrap_or_default();
            }
        }

        if friendly.is_empty() {
            friendly = format!("Disco {}", i);
        }

        result.push(PhysicalDiskInfo {
            index: i as usize,
            friendly_name: friendly,
            bus_type: bus.to_string(),
        });
    }

    result
}

/// Queries the exact hardware model name and bus type (`NVMe`, `SATA`, `USB`, `RAID`, etc.)
/// for a specific volume mount point (`C:`, `D:`) via `IOCTL_STORAGE_QUERY_PROPERTY`.
pub fn query_volume_hw_info(drive_letter: &str) -> Option<(String, String)> {
    use windows::Win32::Storage::FileSystem::*;
    use windows::Win32::System::IO::DeviceIoControl;

    let clean = drive_letter.trim_end_matches('\\');
    let path = if clean.starts_with(r"\\.\") {
        clean.to_string()
    } else {
        format!(r"\\.\{}", clean)
    };
    let wide: Vec<u16> = path.encode_utf16().chain(std::iter::once(0)).collect();

    unsafe {
        let handle = CreateFileW(
            PCWSTR(wide.as_ptr()),
            0,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            None,
            OPEN_EXISTING,
            FILE_FLAGS_AND_ATTRIBUTES(0),
            None,
        )
        .ok()?;

        const IOCTL_STORAGE_QUERY_PROPERTY: u32 = 0x002D1400;
        // STORAGE_PROPERTY_QUERY: PropertyId = 0 (StorageDeviceProperty), QueryType = 0 (PropertyStandardQuery)
        let query = [0u32; 3];
        let mut out_buf = [0u8; 512];
        let mut returned = 0u32;

        let res = DeviceIoControl(
            handle,
            IOCTL_STORAGE_QUERY_PROPERTY,
            Some(query.as_ptr() as *const c_void),
            std::mem::size_of_val(&query) as u32,
            Some(out_buf.as_mut_ptr() as *mut c_void),
            out_buf.len() as u32,
            Some(&mut returned),
            None,
        );
        let _ = CloseHandle(handle);

        if res.is_err() || (returned as usize) < 36 {
            return None;
        }

        let read_u32 = |off: usize| -> u32 {
            let mut b = [0u8; 4];
            b.copy_from_slice(&out_buf[off..off + 4]);
            u32::from_le_bytes(b)
        };
        let read_cstr = |off: usize| -> String {
            if off == 0 || off >= (returned as usize).min(out_buf.len()) {
                return String::new();
            }
            let slice = &out_buf[off..(returned as usize).min(out_buf.len())];
            let end = slice.iter().position(|&b| b == 0).unwrap_or(slice.len());
            String::from_utf8_lossy(&slice[..end]).trim().to_string()
        };

        let vendor = read_cstr(read_u32(12) as usize);
        let product = read_cstr(read_u32(16) as usize);
        let bus_type_code = out_buf[28];
        let bus = match bus_type_code {
            0x07 => "USB",
            0x08 => "RAID",
            0x0B => "SATA",
            0x11 => "NVMe",
            0x03 => "ATA",
            0x0A => "SAS",
            0x0F => "Virtual",
            _ => "SATA",
        }
        .to_string();

        let model = if !vendor.is_empty() && !product.to_lowercase().starts_with(&vendor.to_lowercase()) {
            format!("{} {}", vendor, product).trim().to_string()
        } else {
            product
        };

        if model.is_empty() {
            None
        } else {
            Some((model, bus))
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct DiskIoSample {
    pub read_bytes: u64,
    pub write_bytes: u64,
    pub read_time_100ns: u64,
    pub write_time_100ns: u64,
    pub idle_time_100ns: u64,
    pub read_count: u32,
    pub write_count: u32,
    pub query_time_100ns: u64,
}

/// Queries per-disk performance counters directly via IOCTL_DISK_PERFORMANCE.
/// Works for both primary and secondary drives without requiring admin privileges.
pub fn query_disk_performance(drive_letter: &str) -> Option<DiskIoSample> {
    use windows::Win32::Storage::FileSystem::*;
    use windows::Win32::System::IO::DeviceIoControl;

    let clean = drive_letter.trim_end_matches('\\');
    let path = if clean.starts_with(r"\\.\") {
        clean.to_string()
    } else {
        format!(r"\\.\{}", clean)
    };
    let wide: Vec<u16> = path.encode_utf16().chain(std::iter::once(0)).collect();

    unsafe {
        let handle = CreateFileW(
            PCWSTR(wide.as_ptr()),
            0,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            None,
            OPEN_EXISTING,
            FILE_FLAGS_AND_ATTRIBUTES(0),
            None,
        )
        .ok()?;

        const IOCTL_DISK_PERFORMANCE: u32 = 0x00070020;
        let mut aligned_buf = [0u64; 16]; // 128 bytes, 8-byte aligned
        let mut bytes_returned = 0u32;

        let res = DeviceIoControl(
            handle,
            IOCTL_DISK_PERFORMANCE,
            None,
            0,
            Some(aligned_buf.as_mut_ptr() as *mut c_void),
            std::mem::size_of_val(&aligned_buf) as u32,
            Some(&mut bytes_returned),
            None,
        );

        let _ = CloseHandle(handle);

        if res.is_ok() && bytes_returned >= 68 {
            let buf: &[u8; 128] = std::mem::transmute(&aligned_buf);
            let read_u64 = |off: usize| -> u64 {
                let mut b = [0u8; 8];
                b.copy_from_slice(&buf[off..off + 8]);
                u64::from_le_bytes(b)
            };
            let read_u32 = |off: usize| -> u32 {
                let mut b = [0u8; 4];
                b.copy_from_slice(&buf[off..off + 4]);
                u32::from_le_bytes(b)
            };

            Some(DiskIoSample {
                read_bytes: read_u64(0),
                write_bytes: read_u64(8),
                read_time_100ns: read_u64(16),
                write_time_100ns: read_u64(24),
                idle_time_100ns: read_u64(32),
                read_count: read_u32(40),
                write_count: read_u32(44),
                query_time_100ns: read_u64(56),
            })
        } else {
            None
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum SvcState {
    Running,
    Paused,
    Stopped,
}

#[derive(Clone)]
pub struct Svc {
    pub name: String,
    pub display: String,
    pub pid: u32,
    pub running: bool,
    pub state: SvcState,
    pub group: String,
}

pub fn list_services() -> Vec<Svc> {
    use std::collections::HashMap;
    use std::sync::Mutex;
    use winreg::RegKey;
    use winreg::enums::HKEY_LOCAL_MACHINE;

    // Cache service groups since they rarely if ever change
    static GROUP_CACHE: Mutex<Option<HashMap<String, String>>> = Mutex::new(None);
    let mut cache = GROUP_CACHE.lock().unwrap_or_else(|e| e.into_inner());
    let group_map = cache.get_or_insert_with(|| {
        let mut map = HashMap::new();
        if let Ok(services_key) = RegKey::predef(HKEY_LOCAL_MACHINE).open_subkey(r"SYSTEM\CurrentControlSet\Services") {
            for name in services_key.enum_keys().filter_map(|r| r.ok()) {
                if let Ok(sub) = services_key.open_subkey(&name) {
                    if let Ok(grp) = sub.get_value::<String, _>("Group") {
                        let trimmed = grp.trim();
                        if !trimmed.is_empty() {
                            map.insert(name.to_lowercase(), trimmed.to_string());
                            continue;
                        }
                    }
                    if let Ok(img) = sub.get_value::<String, _>("ImagePath") {
                        if let Some((_, rest)) = img.split_once("-k ") {
                            let grp = rest.split_whitespace().next().unwrap_or("");
                            if !grp.is_empty() {
                                map.insert(name.to_lowercase(), grp.to_string());
                            }
                        }
                    }
                }
            }
        }
        map
    });

    let mut out = vec![];
    let scm = match unsafe { OpenSCManagerW(None, None, SC_MANAGER_ENUMERATE_SERVICE) } {
        Ok(s) => s,
        Err(_) => return out,
    };
    unsafe {
        let mut resume = 0u32;
        loop {
            let mut needed = 0u32;
            let mut count = 0u32;
            let _ = EnumServicesStatusExW(
                scm,
                SC_ENUM_PROCESS_INFO,
                SERVICE_WIN32,
                SERVICE_STATE_ALL,
                None,
                &mut needed,
                &mut count,
                Some(&mut resume),
                PCWSTR::null(),
            );

            if needed == 0 {
                break;
            }

            let u64_count = (needed as usize).div_ceil(8);
            let mut buf = vec![0u64; u64_count];
            let byte_slice = std::slice::from_raw_parts_mut(buf.as_mut_ptr() as *mut u8, needed as usize);

            let r = EnumServicesStatusExW(
                scm,
                SC_ENUM_PROCESS_INFO,
                SERVICE_WIN32,
                SERVICE_STATE_ALL,
                Some(byte_slice),
                &mut needed,
                &mut count,
                Some(&mut resume),
                PCWSTR::null(),
            );

            let is_more_data = matches!(&r, Err(e) if e.code() == ERROR_MORE_DATA.to_hresult());
            if r.is_err() && !is_more_data {
                break;
            }

            let max_items = (buf.len() * 8) / std::mem::size_of::<ENUM_SERVICE_STATUS_PROCESSW>();
            let safe_count = (count as usize).min(max_items);
            let items = std::slice::from_raw_parts(
                buf.as_ptr() as *const ENUM_SERVICE_STATUS_PROCESSW,
                safe_count,
            );
            for s in items {
                let name = if s.lpServiceName.is_null() {
                    String::new()
                } else {
                    s.lpServiceName.to_string().unwrap_or_default()
                };
                let display = if s.lpDisplayName.is_null() {
                    String::new()
                } else {
                    s.lpDisplayName.to_string().unwrap_or_default()
                };
                let group = group_map.get(&name.to_lowercase()).cloned().unwrap_or_default();
                let st = s.ServiceStatusProcess.dwCurrentState;
                let state = if st == SERVICE_RUNNING
                    || st == SERVICE_START_PENDING
                    || st == SERVICE_CONTINUE_PENDING
                {
                    SvcState::Running
                } else if st == SERVICE_PAUSED || st == SERVICE_PAUSE_PENDING {
                    SvcState::Paused
                } else {
                    SvcState::Stopped
                };
                out.push(Svc {
                    name,
                    display,
                    pid: s.ServiceStatusProcess.dwProcessId,
                    running: state == SvcState::Running,
                    state,
                    group,
                });
            }
            if !is_more_data {
                break;
            }
        }
        let _ = CloseServiceHandle(scm);
    }
    out
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum SvcAction {
    Start,
    Stop,
    Restart,
}

pub fn service_control(name: &str, action: SvcAction) -> Result<(), String> {
    match action {
        SvcAction::Start => unsafe {
            let scm = OpenSCManagerW(None, None, SC_MANAGER_CONNECT).map_err(|e| e.to_string())?;
            let svc = match OpenServiceW(scm, &HSTRING::from(name), SERVICE_START) {
                Ok(s) => s,
                Err(e) => {
                    let _ = CloseServiceHandle(scm);
                    return Err(e.to_string());
                }
            };
            let r = StartServiceW(svc, None).map_err(|e| e.to_string());
            let _ = CloseServiceHandle(svc);
            let _ = CloseServiceHandle(scm);
            r
        },
        SvcAction::Stop => unsafe {
            let scm = OpenSCManagerW(None, None, SC_MANAGER_CONNECT).map_err(|e| e.to_string())?;
            let svc = match OpenServiceW(scm, &HSTRING::from(name), SERVICE_STOP) {
                Ok(s) => s,
                Err(e) => {
                    let _ = CloseServiceHandle(scm);
                    return Err(e.to_string());
                }
            };
            let mut st = SERVICE_STATUS::default();
            let r = ControlService(svc, SERVICE_CONTROL_STOP, &mut st).map_err(|e| e.to_string());
            let _ = CloseServiceHandle(svc);
            let _ = CloseServiceHandle(scm);
            r
        },
        SvcAction::Restart => unsafe {
            let scm = OpenSCManagerW(None, None, SC_MANAGER_CONNECT).map_err(|e| e.to_string())?;
            let svc = match OpenServiceW(
                scm,
                &HSTRING::from(name),
                SERVICE_STOP | SERVICE_START | SERVICE_QUERY_STATUS,
            ) {
                Ok(s) => s,
                Err(e) => {
                    let _ = CloseServiceHandle(scm);
                    return Err(e.to_string());
                }
            };
            let mut st = SERVICE_STATUS::default();
            let _ = ControlService(svc, SERVICE_CONTROL_STOP, &mut st);
            for _ in 0..15 {
                if QueryServiceStatus(svc, &mut st).is_ok() && st.dwCurrentState == SERVICE_STOPPED {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(80));
            }
            let r = StartServiceW(svc, None).map_err(|e| e.to_string());
            let _ = CloseServiceHandle(svc);
            let _ = CloseServiceHandle(scm);
            r
        },
    }
}

/// Run a command line using Win32 `ShellExecuteW` (like the Windows Run dialog, immune to cmd.exe injection).
pub fn run_command(cmdline: &str) -> Result<(), String> {
    run_command_ex(cmdline, false)
}

pub fn run_command_ex(cmdline: &str, as_admin: bool) -> Result<(), String> {
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

    let trimmed = cmdline.trim();
    if trimmed.is_empty() {
        return Ok(());
    }

    let (file, params) = if let Some(rest) = trimmed.strip_prefix('"') {
        if let Some(end_q) = rest.find('"') {
            (&rest[..end_q], rest[end_q + 1..].trim_start())
        } else {
            (rest, "")
        }
    } else if std::path::Path::new(trimmed).exists()
        || trimmed.starts_with("http://")
        || trimmed.starts_with("https://")
    {
        (trimmed, "")
    } else if let Some((f, p)) = trimmed.split_once(char::is_whitespace) {
        (f, p.trim_start())
    } else {
        (trimmed, "")
    };

    let file_h = HSTRING::from(file);
    let params_h = HSTRING::from(params);
    let params_pcwstr = if params.is_empty() {
        PCWSTR::null()
    } else {
        PCWSTR(params_h.as_ptr())
    };
    let verb = if as_admin { w!("runas") } else { w!("open") };

    unsafe {
        let inst = ShellExecuteW(
            None,
            verb,
            &file_h,
            params_pcwstr,
            PCWSTR::null(),
            SW_SHOWNORMAL,
        );
        if (inst.0 as isize) <= 32 {
            Err(format!("Código de erro do sistema: {}", inst.0 as isize))
        } else {
            Ok(())
        }
    }
}

pub fn search_online(query: &str) {
    let encoded: String = query
        .trim()
        .bytes()
        .flat_map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' => vec![b as char],
            b' ' => vec!['+'],
            _ => format!("%{:02X}", b).chars().collect(),
        })
        .collect();
    if !encoded.is_empty() {
        let url = format!("https://www.bing.com/search?q={encoded}");
        let _ = run_command(&url);
    }
}

pub fn open_location(path: &str) {
    use std::os::windows::process::CommandExt;
    let clean = path.trim().replace('"', "");
    if clean.is_empty() {
        return;
    }
    let _ = std::process::Command::new("explorer.exe")
        .raw_arg(format!("/select,\"{clean}\""))
        .spawn();
}

pub fn open_file_properties(path: &str) {
    use windows::Win32::UI::Shell::{SEE_MASK_INVOKEIDLIST, SHELLEXECUTEINFOW, ShellExecuteExW};
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOW;

    let clean = path.trim().trim_matches('"');
    if clean.is_empty() {
        return;
    }
    let file_h = HSTRING::from(clean);
    unsafe {
        let mut sei = SHELLEXECUTEINFOW {
            cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
            fMask: SEE_MASK_INVOKEIDLIST,
            lpVerb: w!("properties"),
            lpFile: PCWSTR(file_h.as_ptr()),
            nShow: SW_SHOW.0,
            ..Default::default()
        };
        let _ = ShellExecuteExW(&mut sei);
    }
}

/// Converts a Win32 HICON to RGBA pixels safely.
unsafe fn hicon_to_rgba(
    hicon: windows::Win32::UI::WindowsAndMessaging::HICON,
) -> Option<(usize, usize, Vec<u8>)> {
    use windows::Win32::Graphics::Gdi::*;
    use windows::Win32::UI::WindowsAndMessaging::*;

    unsafe {
        let mut icon_info = ICONINFO::default();
        if GetIconInfo(hicon, &mut icon_info).is_err() {
            let _ = DestroyIcon(hicon);
            return None;
        }

        if icon_info.hbmColor.is_invalid() {
            if !icon_info.hbmMask.is_invalid() {
                let _ = DeleteObject(HGDIOBJ(icon_info.hbmMask.0));
            }
            let _ = DestroyIcon(hicon);
            return None;
        }

        let hdc = CreateCompatibleDC(None);
        if hdc.is_invalid() {
            let _ = DeleteObject(HGDIOBJ(icon_info.hbmColor.0));
            if !icon_info.hbmMask.is_invalid() {
                let _ = DeleteObject(HGDIOBJ(icon_info.hbmMask.0));
            }
            let _ = DestroyIcon(hicon);
            return None;
        }

        let mut bm = BITMAP::default();
        let got_obj = GetObjectW(
            HGDIOBJ(icon_info.hbmColor.0),
            std::mem::size_of::<BITMAP>() as i32,
            Some(&mut bm as *mut _ as *mut c_void),
        );
        let w = if got_obj != 0 && bm.bmWidth > 0 {
            (bm.bmWidth as usize).min(256)
        } else {
            16
        };
        let h = if got_obj != 0 && bm.bmHeight > 0 {
            (bm.bmHeight as usize).min(256)
        } else {
            16
        };

        let mut bi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w as i32,
                biHeight: -(h as i32), // top-down
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };

        let mut buf = vec![0u8; w * h * 4];
        let lines = GetDIBits(
            hdc,
            icon_info.hbmColor,
            0,
            h as u32,
            Some(buf.as_mut_ptr() as *mut c_void),
            &mut bi,
            DIB_RGB_COLORS,
        );

        let _ = DeleteDC(hdc);
        if !icon_info.hbmColor.is_invalid() {
            let _ = DeleteObject(HGDIOBJ(icon_info.hbmColor.0));
        }
        if !icon_info.hbmMask.is_invalid() {
            let _ = DeleteObject(HGDIOBJ(icon_info.hbmMask.0));
        }
        let _ = DestroyIcon(hicon);

        if lines == 0 {
            return None;
        }

        // Win32 DIB is BGRA, convert to RGBA
        let mut has_alpha = false;
        for chunk in buf.chunks_exact_mut(4) {
            chunk.swap(0, 2); // B <-> R
            if chunk[3] > 0 {
                has_alpha = true;
            }
        }
        if !has_alpha {
            for chunk in buf.chunks_exact_mut(4) {
                if chunk[0] != 0 || chunk[1] != 0 || chunk[2] != 0 {
                    chunk[3] = 255;
                }
            }
        }

        Some((w, h, buf))
    }
}

/// Extracts the 16x16 or 32x32 icon of an executable or file path, returning RGBA pixels (width, height, bytes).
pub fn extract_icon_rgba(path: &str) -> Option<(usize, usize, Vec<u8>)> {
    use windows::Win32::UI::Shell::*;

    unsafe {
        let wide: Vec<u16> = path.encode_utf16().chain(std::iter::once(0)).collect();
        let mut shfi = SHFILEINFOW::default();
        let res = SHGetFileInfoW(
            PCWSTR(wide.as_ptr()),
            windows::Win32::Storage::FileSystem::FILE_FLAGS_AND_ATTRIBUTES(0),
            Some(&mut shfi),
            std::mem::size_of::<SHFILEINFOW>() as u32,
            SHGFI_ICON | SHGFI_SMALLICON,
        );
        if res == 0 || shfi.hIcon.is_invalid() {
            return None;
        }
        hicon_to_rgba(shfi.hIcon)
    }
}

/// Extracts the official generic Windows application/executable icon.
pub fn extract_generic_icon_rgba() -> Option<(usize, usize, Vec<u8>)> {
    use windows::Win32::Storage::FileSystem::*;
    use windows::Win32::UI::Shell::*;

    unsafe {
        let wide: Vec<u16> = ".exe".encode_utf16().chain(std::iter::once(0)).collect();
        let mut shfi = SHFILEINFOW::default();
        let res = SHGetFileInfoW(
            PCWSTR(wide.as_ptr()),
            FILE_FLAGS_AND_ATTRIBUTES(FILE_ATTRIBUTE_NORMAL.0),
            Some(&mut shfi),
            std::mem::size_of::<SHFILEINFOW>() as u32,
            SHGFI_ICON | SHGFI_SMALLICON | SHGFI_USEFILEATTRIBUTES,
        );
        if res != 0 && !shfi.hIcon.is_invalid() {
            if let Some(r) = hicon_to_rgba(shfi.hIcon) {
                return Some(r);
            }
        }
    }
    fallback_generic_icon_rgba()
}

/// Generates a crisp Fluent-style generic application window icon (24x24 RGBA) as a fallback.
pub fn fallback_generic_icon_rgba() -> Option<(usize, usize, Vec<u8>)> {
    let size = 24;
    let mut buf = vec![0u8; size * size * 4];
    for y in 0..size {
        for x in 0..size {
            let idx = (y * size + x) * 4;
            if x >= 2 && x <= 21 && y >= 2 && y <= 21 {
                if (x == 2 && y == 2) || (x == 21 && y == 2) || (x == 2 && y == 21) || (x == 21 && y == 21) {
                    continue;
                }
                if y <= 7 {
                    buf[idx] = 0x00;
                    buf[idx + 1] = 0x78;
                    buf[idx + 2] = 0xd4;
                    buf[idx + 3] = 0xff;
                } else if x == 2 || x == 21 || y == 21 {
                    buf[idx] = 0x50;
                    buf[idx + 1] = 0x50;
                    buf[idx + 2] = 0x50;
                    buf[idx + 3] = 0xff;
                } else {
                    buf[idx] = 0x2d;
                    buf[idx + 1] = 0x2d;
                    buf[idx + 2] = 0x2d;
                    buf[idx + 3] = 0xff;
                }
            }
        }
    }
    Some((size, size, buf))
}

#[repr(C)]
struct WINTRUST_FILE_INFO {
    cb_struct: u32,
    pcwsz_file_path: *const u16,
    h_file: windows::Win32::Foundation::HANDLE,
    pg_known_subject: *const std::ffi::c_void,
}

#[repr(C)]
struct WINTRUST_DATA {
    cb_struct: u32,
    p_policy_callback_data: *mut std::ffi::c_void,
    p_sip_client_data: *mut std::ffi::c_void,
    dw_ui_choice: u32,
    fdw_revocation_checks: u32,
    dw_union_choice: u32,
    p_file: *mut WINTRUST_FILE_INFO,
    dw_state_action: u32,
    h_wvt_state_data: windows::Win32::Foundation::HANDLE,
    pwsz_url_reference: *mut u16,
    dw_prov_flags: u32,
    dw_ui_context: u32,
    p_signature_settings: *mut std::ffi::c_void,
}

/// Verifies whether the specified executable or DLL has a valid digital signature (Authenticode).
pub fn verify_file_signature(path: &str) -> bool {
    use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
    use windows::core::{s, PCWSTR};

    if path.is_empty() || !std::path::Path::new(path).exists() {
        return false;
    }

    unsafe {
        let wintrust_wide: Vec<u16> = "wintrust.dll\0".encode_utf16().collect();
        let Ok(h_mod) = LoadLibraryW(PCWSTR(wintrust_wide.as_ptr())) else {
            return false;
        };
        let Some(proc) = GetProcAddress(h_mod, s!("WinVerifyTrust")) else {
            let _ = FreeLibrary(h_mod);
            return false;
        };
        type WinVerifyTrustFn = unsafe extern "system" fn(
            hwnd: isize,
            action_id: *const [u8; 16],
            data: *mut WINTRUST_DATA,
        ) -> i32;
        let win_verify_trust: WinVerifyTrustFn = std::mem::transmute(proc);

        let wide_path: Vec<u16> = path.encode_utf16().chain(std::iter::once(0)).collect();
        let mut file_info = WINTRUST_FILE_INFO {
            cb_struct: std::mem::size_of::<WINTRUST_FILE_INFO>() as u32,
            pcwsz_file_path: wide_path.as_ptr(),
            h_file: windows::Win32::Foundation::HANDLE::default(),
            pg_known_subject: std::ptr::null(),
        };

        let mut data = WINTRUST_DATA {
            cb_struct: std::mem::size_of::<WINTRUST_DATA>() as u32,
            p_policy_callback_data: std::ptr::null_mut(),
            p_sip_client_data: std::ptr::null_mut(),
            dw_ui_choice: 2, // WTD_UI_NONE
            fdw_revocation_checks: 0, // WTD_REVOKE_NONE
            dw_union_choice: 1, // WTD_CHOICE_FILE
            p_file: &mut file_info,
            dw_state_action: 0,
            h_wvt_state_data: windows::Win32::Foundation::HANDLE::default(),
            pwsz_url_reference: std::ptr::null_mut(),
            dw_prov_flags: 0x00000080 | 0x00000100 | 0x00001000,
            dw_ui_context: 0,
            p_signature_settings: std::ptr::null_mut(),
        };

        // WINTRUST_ACTION_GENERIC_VERIFY_V2 = {00aac56b-cd44-11d0-8cc2-00c04fc295ee}
        let action_guid: [u8; 16] = [
            0x6b, 0xc5, 0xaa, 0x00, 0x44, 0xcd, 0xd0, 0x11, 0x8c, 0xc2, 0x00, 0xc0, 0x4f, 0xc2, 0x95, 0xee,
        ];

        let status = win_verify_trust(0, &action_guid, &mut data);
        let _ = FreeLibrary(h_mod);
        status == 0
    }
}

#[derive(Clone, Debug)]
pub struct ProcessHandleItem {
    pub handle_val: usize,
    pub type_name: String,
    pub name: String,
    pub granted_access: u32,
    pub access_str: String,
}

pub fn decode_granted_access(access: u32, type_name: &str) -> String {
    if access == 0x1F0FFF || access == 0x1FFFFF || access == 0x1F01FF || access == 0xF003F || access == 0x1F0003 {
        return "Controle Total".to_string();
    }
    match type_name {
        "File" => {
            let r = access & 0x80000000 != 0 || access & 0x0001 != 0 || access & 0x0080 != 0;
            let w = access & 0x40000000 != 0 || access & 0x0002 != 0 || access & 0x0004 != 0;
            let d = access & 0x00010000 != 0;
            if r && w {
                "Leitura/Gravação".to_string()
            } else if r {
                "Leitura".to_string()
            } else if w {
                "Gravação".to_string()
            } else if d {
                "Exclusão".to_string()
            } else {
                "Consulta".to_string()
            }
        }
        "Key" => {
            let r = access & 0x20019 != 0 || access & 0x0001 != 0;
            let w = access & 0x20006 != 0 || access & 0x0002 != 0;
            if r && w {
                "Leitura/Gravação".to_string()
            } else if r {
                "Leitura".to_string()
            } else if w {
                "Gravação".to_string()
            } else {
                "Consulta".to_string()
            }
        }
        "Section" => {
            let r = access & 0x0004 != 0;
            let w = access & 0x0002 != 0;
            let e = access & 0x0008 != 0;
            if r && w {
                "Mapeamento R/W".to_string()
            } else if r {
                "Mapeamento Leitura".to_string()
            } else if w {
                "Mapeamento Gravação".to_string()
            } else if e {
                "Execução".to_string()
            } else {
                "Acesso a Seção".to_string()
            }
        }
        "Mutant" | "Event" | "Semaphore" => {
            if access & 0x00100000 != 0 {
                "Sincronização".to_string()
            } else if access & 0x0002 != 0 {
                "Modificação".to_string()
            } else {
                "Consulta".to_string()
            }
        }
        "Process" => {
            let term = access & 0x0001 != 0;
            let vm_r = access & 0x0010 != 0;
            let vm_w = access & 0x0020 != 0;
            if term && vm_r && vm_w {
                "Acesso Total".to_string()
            } else if term {
                "Finalização".to_string()
            } else if vm_r {
                "Leitura de Memória".to_string()
            } else {
                "Consulta".to_string()
            }
        }
        "Thread" => {
            if access & 0x0002 != 0 {
                "Suspender/Retomar".to_string()
            } else if access & 0x0001 != 0 {
                "Finalização".to_string()
            } else {
                "Sincronização".to_string()
            }
        }
        _ => {
            if access & 0x00100000 != 0 {
                "Sincronização".to_string()
            } else {
                "Consulta".to_string()
            }
        }
    }
}

#[derive(Clone, Debug)]
pub struct UnifiedSearchResult {
    pub pid: u32,
    pub proc_name: String,
    pub item_type: String, // "DLL", "Arquivo", "Chave", "Handle"
    pub handle_val: Option<usize>,
    #[allow(dead_code)]
    pub name: String,
    pub path: String,
}

#[repr(C)]
struct UNICODE_STRING {
    length: u16,
    maximum_length: u16,
    buffer: *mut u16,
}

#[repr(C)]
struct SYSTEM_HANDLE_TABLE_ENTRY_INFO_EX {
    object: *mut c_void,
    unique_process_id: usize,
    handle_value: usize,
    granted_access: u32,
    creator_back_trace_index: u16,
    object_type_index: u16,
    handle_attributes: u32,
    reserved: u32,
}

#[repr(C)]
struct SYSTEM_HANDLE_INFORMATION_EX {
    number_of_handles: usize,
    reserved: usize,
}

/// Enumerate all open handles (files, registry keys, synchronization objects, etc.) for a specific PID.
pub fn get_process_handles(pid: u32) -> Vec<ProcessHandleItem> {
    use windows::Win32::Foundation::{CloseHandle, DuplicateHandle, DUPLICATE_SAME_ACCESS, HANDLE};
    use windows::Win32::Storage::FileSystem::{GetFileType, FILE_TYPE_DISK, FILE_NAME_NORMALIZED};
    use windows::Win32::System::LibraryLoader::{GetModuleHandleA, GetProcAddress};
    use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcess, PROCESS_DUP_HANDLE};
    use windows::core::s;

    let mut result = Vec::new();
    if pid <= 4 {
        return result;
    }

    unsafe {
        let Ok(ntdll) = GetModuleHandleA(s!("ntdll.dll")) else {
            return result;
        };
        let Some(ntqsi) = GetProcAddress(ntdll, s!("NtQuerySystemInformation")) else {
            return result;
        };
        let Some(ntqo) = GetProcAddress(ntdll, s!("NtQueryObject")) else {
            return result;
        };

        type NtQuerySystemInformationFn = unsafe extern "system" fn(u32, *mut c_void, u32, *mut u32) -> i32;
        type NtQueryObjectFn = unsafe extern "system" fn(HANDLE, u32, *mut c_void, u32, *mut u32) -> i32;

        let query_system_info: NtQuerySystemInformationFn = std::mem::transmute(ntqsi);
        let query_object: NtQueryObjectFn = std::mem::transmute(ntqo);

        // SystemExtendedHandleInformation = 64
        let mut buf_size = 1024 * 1024 * 2; // 2MB start
        let mut buf: Vec<u8> = vec![0; buf_size];
        let mut needed = 0u32;

        loop {
            let status = query_system_info(64, buf.as_mut_ptr() as *mut c_void, buf_size as u32, &mut needed);
            if status == 0 {
                break;
            } else if (status as u32) == 0xC0000004 && buf_size < 32 * 1024 * 1024 {
                // STATUS_INFO_LENGTH_MISMATCH
                buf_size = ((needed as usize) + 65536).max(buf_size * 2);
                buf.resize(buf_size, 0);
            } else {
                return result;
            }
        }

        let snap = &*(buf.as_ptr() as *const SYSTEM_HANDLE_INFORMATION_EX);
        let count = snap.number_of_handles;
        let hdr_size = std::mem::size_of::<SYSTEM_HANDLE_INFORMATION_EX>();
        let entry_size = std::mem::size_of::<SYSTEM_HANDLE_TABLE_ENTRY_INFO_EX>();
        if buf.len() < hdr_size {
            return result;
        }
        let max_possible = (buf.len() - hdr_size) / entry_size;
        let safe_count = count.min(max_possible);
        let entries_ptr = buf.as_ptr().add(hdr_size) as *const SYSTEM_HANDLE_TABLE_ENTRY_INFO_EX;

        let Ok(h_proc) = OpenProcess(PROCESS_DUP_HANDLE, false, pid) else {
            return result;
        };
        let current_proc = GetCurrentProcess();

        let entries = std::slice::from_raw_parts(entries_ptr, safe_count);
        let mut type_buf = vec![0u8; 4096];
        let mut name_buf = vec![0u8; 8192];
        let mut path_buf = [0u16; 1024];

        for entry in entries {
            if entry.unique_process_id != (pid as usize) {
                continue;
            }

            let mut dup_h = HANDLE::default();
            let dup_ok = DuplicateHandle(
                h_proc,
                HANDLE(entry.handle_value as *mut c_void),
                current_proc,
                &mut dup_h,
                0,
                false,
                DUPLICATE_SAME_ACCESS,
            );

            if dup_ok.is_err() || dup_h.is_invalid() || dup_h.0.is_null() {
                continue;
            }

            // 1. Query Object Type Name (ObjectTypeInformation = 2)
            let mut ret_len = 0u32;
            let type_status = query_object(
                dup_h,
                2,
                type_buf.as_mut_ptr() as *mut c_void,
                type_buf.len() as u32,
                &mut ret_len,
            );

            let type_name = if type_status == 0 {
                let ustr = &*(type_buf.as_ptr() as *const UNICODE_STRING);
                if !ustr.buffer.is_null() && ustr.length > 0 {
                    let slice = std::slice::from_raw_parts(ustr.buffer, (ustr.length / 2) as usize);
                    String::from_utf16_lossy(slice)
                } else {
                    "Desconhecido".to_string()
                }
            } else {
                "Desconhecido".to_string()
            };

            // 2. Query Object Name safely
            let mut name = String::new();
            if type_name == "File" {
                let ftype = GetFileType(dup_h);
                if ftype == FILE_TYPE_DISK {
                    // Safe Win32 call, avoids hanging on named pipes!
                    let len = windows::Win32::Storage::FileSystem::GetFinalPathNameByHandleW(
                        dup_h,
                        &mut path_buf,
                        FILE_NAME_NORMALIZED,
                    );
                    if len > 0 && (len as usize) < path_buf.len() {
                        let mut p = String::from_utf16_lossy(&path_buf[..len as usize]);
                        if let Some(stripped) = p.strip_prefix(r"\\?\") {
                            p = stripped.to_string();
                        }
                        name = p;
                    }
                } else if ftype.0 == 3 {
                    // FILE_TYPE_PIPE
                    name = "Named Pipe / Comunicação IPC".to_string();
                } else if ftype.0 == 2 {
                    // FILE_TYPE_CHAR
                    name = "Console / Comunicação Serial".to_string();
                }
            } else if type_name == "Key" {
                let name_status = query_object(
                    dup_h,
                    1,
                    name_buf.as_mut_ptr() as *mut c_void,
                    name_buf.len() as u32,
                    &mut ret_len,
                );
                if name_status == 0 {
                    let ustr = &*(name_buf.as_ptr() as *const UNICODE_STRING);
                    if !ustr.buffer.is_null() && ustr.length > 0 {
                        let slice = std::slice::from_raw_parts(ustr.buffer, (ustr.length / 2) as usize);
                        let raw = String::from_utf16_lossy(slice);
                        if let Some(sub) = raw.strip_prefix(r"\REGISTRY\MACHINE\") {
                            name = format!("HKLM\\{sub}");
                        } else if let Some(sub) = raw.strip_prefix(r"\REGISTRY\USER\") {
                            name = format!("HKCU\\{sub}");
                        } else {
                            name = raw;
                        }
                    }
                }
            } else if !type_name.is_empty() && type_name != "Desconhecido" {
                let name_status = query_object(
                    dup_h,
                    1,
                    name_buf.as_mut_ptr() as *mut c_void,
                    name_buf.len() as u32,
                    &mut ret_len,
                );
                if name_status == 0 {
                    let ustr = &*(name_buf.as_ptr() as *const UNICODE_STRING);
                    if !ustr.buffer.is_null() && ustr.length > 0 {
                        let slice = std::slice::from_raw_parts(ustr.buffer, (ustr.length / 2) as usize);
                        name = String::from_utf16_lossy(slice);
                    }
                }
            }

            let _ = CloseHandle(dup_h);

            let access_str = decode_granted_access(entry.granted_access, &type_name);
            result.push(ProcessHandleItem {
                handle_val: entry.handle_value,
                type_name,
                name,
                granted_access: entry.granted_access,
                access_str,
            });
        }

        let _ = CloseHandle(h_proc);
    }

    result.sort_by(|a, b| a.type_name.cmp(&b.type_name).then(a.name.cmp(&b.name)));
    result
}

/// Close a handle inside a target remote process (Process Explorer "Close Handle" feature).
pub fn close_remote_handle(pid: u32, handle_val: usize) -> Result<(), String> {
    use windows::Win32::Foundation::{CloseHandle, DuplicateHandle, DUPLICATE_CLOSE_SOURCE, HANDLE};
    use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcess, PROCESS_DUP_HANDLE};

    unsafe {
        let h_proc = OpenProcess(PROCESS_DUP_HANDLE, false, pid)
            .map_err(|e| format!("Falha ao abrir processo {pid}: {e}"))?;
        let mut dup_h = HANDLE::default();
        let res = DuplicateHandle(
            h_proc,
            HANDLE(handle_val as *mut c_void),
            GetCurrentProcess(),
            &mut dup_h,
            0,
            false,
            DUPLICATE_CLOSE_SOURCE,
        );
        if res.is_ok() && !dup_h.is_invalid() && !dup_h.0.is_null() {
            let _ = CloseHandle(dup_h);
        }
        let _ = CloseHandle(h_proc);
        res.map_err(|e| format!("Falha ao fechar handle remoto: {e}"))
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
struct RM_UNIQUE_PROCESS {
    dw_process_id: u32,
    process_start_time: windows::Win32::Foundation::FILETIME,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct RM_PROCESS_INFO {
    process: RM_UNIQUE_PROCESS,
    str_app_name: [u16; 256],
    str_service_short_name: [u16; 64],
    application_type: u32,
    app_status: u32,
    ts_session_id: u32,
    b_restartable: i32,
}

/// Uses the Windows Restart Manager API (rstrtmgr.dll) to detect processes locking a specific file on disk.
pub fn find_processes_locking_file(file_path: &str) -> Vec<(u32, String)> {
    use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
    use windows::core::{s, PCWSTR};

    let mut results = Vec::new();
    if file_path.is_empty() {
        return results;
    }

    unsafe {
        let rstrtmgr_wide: Vec<u16> = "rstrtmgr.dll\0".encode_utf16().collect();
        let Ok(h_mod) = LoadLibraryW(PCWSTR(rstrtmgr_wide.as_ptr())) else {
            return results;
        };

        let Some(p_start) = GetProcAddress(h_mod, s!("RmStartSession")) else {
            let _ = FreeLibrary(h_mod);
            return results;
        };
        let Some(p_reg) = GetProcAddress(h_mod, s!("RmRegisterResources")) else {
            let _ = FreeLibrary(h_mod);
            return results;
        };
        let Some(p_list) = GetProcAddress(h_mod, s!("RmGetList")) else {
            let _ = FreeLibrary(h_mod);
            return results;
        };
        let Some(p_end) = GetProcAddress(h_mod, s!("RmEndSession")) else {
            let _ = FreeLibrary(h_mod);
            return results;
        };

        type RmStartSessionFn = unsafe extern "system" fn(*mut u32, u32, *mut u16) -> u32;
        type RmRegisterResourcesFn = unsafe extern "system" fn(u32, u32, *const *const u16, u32, *const c_void, u32, *const c_void) -> u32;
        type RmGetListFn = unsafe extern "system" fn(u32, *mut u32, *mut u32, *mut RM_PROCESS_INFO, *mut u32) -> u32;
        type RmEndSessionFn = unsafe extern "system" fn(u32) -> u32;

        let rm_start: RmStartSessionFn = std::mem::transmute(p_start);
        let rm_register: RmRegisterResourcesFn = std::mem::transmute(p_reg);
        let rm_get_list: RmGetListFn = std::mem::transmute(p_list);
        let rm_end: RmEndSessionFn = std::mem::transmute(p_end);

        let mut session_handle = 0u32;
        let mut session_key = [0u16; 32];
        if rm_start(&mut session_handle, 0, session_key.as_mut_ptr()) != 0 {
            let _ = FreeLibrary(h_mod);
            return results;
        }

        let wide_path: Vec<u16> = file_path.encode_utf16().chain(std::iter::once(0)).collect();
        let file_ptrs = [wide_path.as_ptr()];
        if rm_register(session_handle, 1, file_ptrs.as_ptr(), 0, std::ptr::null(), 0, std::ptr::null()) == 0 {
            let mut proc_info_needed = 0u32;
            let mut proc_info_count = 0u32;
            let mut reboot_reasons = 0u32;

            // First call gets count
            let _ = rm_get_list(session_handle, &mut proc_info_needed, &mut proc_info_count, std::ptr::null_mut(), &mut reboot_reasons);
            if proc_info_needed > 0 {
                let mut proc_infos: Vec<RM_PROCESS_INFO> = vec![std::mem::zeroed(); proc_info_needed as usize];
                proc_info_count = proc_info_needed;
                if rm_get_list(session_handle, &mut proc_info_needed, &mut proc_info_count, proc_infos.as_mut_ptr(), &mut reboot_reasons) == 0 {
                    for pi in &proc_infos[..proc_info_count as usize] {
                        let name_len = pi.str_app_name.iter().position(|&c| c == 0).unwrap_or(pi.str_app_name.len());
                        let app_name = String::from_utf16_lossy(&pi.str_app_name[..name_len]);
                        results.push((pi.process.dw_process_id, app_name));
                    }
                }
            }
        }

        let _ = rm_end(session_handle);
        let _ = FreeLibrary(h_mod);
    }

    results
}

/// Unified search across DLL modules and open handles (File Lock Finder / Find Handle or DLL).
pub fn search_handles_and_modules(
    query: &str,
    sys_pids: &[(u32, String)],
) -> Vec<UnifiedSearchResult> {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return Vec::new();
    }

    let mut results = Vec::new();

    // 1. If it's a specific file path on disk, invoke Restart Manager for instant lock detection
    if std::path::Path::new(query.trim()).exists() {
        let locking = find_processes_locking_file(query.trim());
        for (pid, app_name) in locking {
            let proc_name = sys_pids.iter().find(|p| p.0 == pid).map(|p| p.1.clone()).unwrap_or(app_name);
            results.push(UnifiedSearchResult {
                pid,
                proc_name,
                item_type: "Bloqueio de Arquivo (Lock)".to_string(),
                handle_val: None,
                name: std::path::Path::new(query.trim()).file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or_default(),
                path: query.trim().to_string(),
            });
        }
    }

    // 2. Search loaded DLL modules
    let mod_results = search_modules_across_processes(&q, sys_pids);
    for m in mod_results {
        results.push(UnifiedSearchResult {
            pid: m.pid,
            proc_name: m.proc_name,
            item_type: "Módulo (DLL)".to_string(),
            handle_val: None,
            name: m.module_name,
            path: m.path,
        });
    }

    // 3. Search open handles for top active processes
    for &(pid, ref proc_name) in sys_pids {
        if pid <= 4 {
            continue;
        }
        let handles = get_process_handles(pid);
        for h in handles {
            if !h.name.is_empty() && (h.name.to_lowercase().contains(&q) || h.type_name.to_lowercase().contains(&q)) {
                let badge = match h.type_name.as_str() {
                    "File" => "Arquivo",
                    "Key" => "Chave do Registro",
                    "Mutant" => "Mutex",
                    "Event" => "Evento",
                    "Section" => "Seção de Memória",
                    other => other,
                };
                results.push(UnifiedSearchResult {
                    pid,
                    proc_name: proc_name.clone(),
                    item_type: badge.to_string(),
                    handle_val: Some(h.handle_val),
                    name: if h.name.len() > 60 {
                        std::path::Path::new(&h.name)
                            .file_name()
                            .map(|s| s.to_string_lossy().to_string())
                            .unwrap_or_else(|| h.name.clone())
                    } else {
                        h.name.clone()
                    },
                    path: h.name,
                });
            }
        }
    }

    results
}

// ============================================================================
// RAM OPTIMIZER (EmptyWorkingSet & NtSetSystemInformation Standby Purge)
// ============================================================================

#[link(name = "kernel32")]
unsafe extern "system" {
    fn K32EmptyWorkingSet(h_process: HANDLE) -> i32;
    fn K32EnumDeviceDrivers(lp_image_base: *mut *mut c_void, cb: u32, lpcb_needed: *mut u32) -> i32;
    fn K32GetDeviceDriverBaseNameW(image_base: *mut c_void, lp_base_name: *mut u16, n_size: u32) -> u32;
    fn K32GetDeviceDriverFileNameW(image_base: *mut c_void, lp_filename: *mut u16, n_size: u32) -> u32;
}

#[link(name = "powrprof")]
unsafe extern "system" {
    fn PowerGetActiveScheme(user_root_power_key: *mut c_void, active_policy_guid: *mut *mut windows::core::GUID) -> u32;
    fn PowerSetActiveScheme(user_root_power_key: *mut c_void, policy_guid: *const windows::core::GUID) -> u32;
    fn PowerEnumerate(
        root_power_key: *mut c_void,
        scheme_guid: *const windows::core::GUID,
        subgroup_of_power_settings_guid: *const windows::core::GUID,
        access_flags: u32,
        index: u32,
        buffer: *mut u8,
        buffer_size: *mut u32,
    ) -> u32;
    fn PowerReadFriendlyName(
        root_power_key: *mut c_void,
        scheme_guid: *const windows::core::GUID,
        subgroup_of_power_settings_guid: *const windows::core::GUID,
        power_setting_guid: *const windows::core::GUID,
        buffer: *mut u8,
        buffer_size: *mut u32,
    ) -> u32;
}

#[link(name = "dnsapi")]
unsafe extern "system" {
    fn DnsFlushResolverCache() -> i32;
}

fn enable_privilege(priv_name: &str) -> bool {
    use windows::Win32::Security::{
        AdjustTokenPrivileges, LookupPrivilegeValueW, LUID_AND_ATTRIBUTES, SE_PRIVILEGE_ENABLED,
        TOKEN_ADJUST_PRIVILEGES, TOKEN_PRIVILEGES, TOKEN_QUERY,
    };
    use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

    unsafe {
        let mut h_token = HANDLE::default();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_ADJUST_PRIVILEGES | TOKEN_QUERY, &mut h_token).is_err() {
            return false;
        }
        let mut luid = windows::Win32::Foundation::LUID::default();
        let wide: Vec<u16> = priv_name.encode_utf16().chain(std::iter::once(0)).collect();
        if LookupPrivilegeValueW(PCWSTR::null(), PCWSTR(wide.as_ptr()), &mut luid).is_err() {
            let _ = CloseHandle(h_token);
            return false;
        }
        let tp = TOKEN_PRIVILEGES {
            PrivilegeCount: 1,
            Privileges: [LUID_AND_ATTRIBUTES {
                Luid: luid,
                Attributes: SE_PRIVILEGE_ENABLED,
            }],
        };
        let ok = AdjustTokenPrivileges(h_token, false, Some(&tp), 0, None, None).is_ok();
        let _ = CloseHandle(h_token);
        ok
    }
}

/// Empty the working set of a single process by PID.
pub fn empty_process_working_set(pid: u32) -> bool {
    use windows::Win32::System::Threading::PROCESS_SET_QUOTA;
    if pid <= 4 {
        return false;
    }
    unsafe {
        let Ok(h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SET_QUOTA, false, pid) else {
            return false;
        };
        let ok = K32EmptyWorkingSet(h) != 0;
        let _ = CloseHandle(h);
        ok
    }
}

/// Optimize system RAM by emptying process working sets and optionally purging standby list.
/// Returns (freed_mb, processes_trimmed_count).
pub fn optimize_system_memory(pids: &[u32], purge_standby: bool) -> (u64, usize) {
    let before_avail = get_global_memory_status().avail_phys;

    let _ = enable_privilege("SeIncreaseQuotaPrivilege");
    let _ = enable_privilege("SeProfileSingleProcessPrivilege");

    let mut count = 0usize;
    for &pid in pids {
        if empty_process_working_set(pid) {
            count += 1;
        }
    }

    if purge_standby {
        unsafe {
            let ntdll = windows::Win32::System::LibraryLoader::GetModuleHandleW(windows::core::w!("ntdll.dll"));
            if let Ok(h_mod) = ntdll {
                if let Some(proc_addr) = windows::Win32::System::LibraryLoader::GetProcAddress(
                    h_mod,
                    windows::core::s!("NtSetSystemInformation"),
                ) {
                    type NtSetSystemInformationFn = unsafe extern "system" fn(u32, *const c_void, u32) -> i32;
                    let nt_set_sys_info: NtSetSystemInformationFn = std::mem::transmute(proc_addr);
                    // 80 = SystemMemoryListInformation
                    // 2 = MemoryEmptyWorkingSets, 3 = MemoryFlushModifiedList, 4 = MemoryPurgeStandbyList
                    let cmd_empty_ws: u32 = 2;
                    let _ = nt_set_sys_info(80, &cmd_empty_ws as *const u32 as *const c_void, 4);
                    let cmd_flush_mod: u32 = 3;
                    let _ = nt_set_sys_info(80, &cmd_flush_mod as *const u32 as *const c_void, 4);
                    let cmd_purge_standby: u32 = 4;
                    let _ = nt_set_sys_info(80, &cmd_purge_standby as *const u32 as *const c_void, 4);
                }
            }
        }
    }

    let after_avail = get_global_memory_status().avail_phys;
    let freed_mb = after_avail.saturating_sub(before_avail) / (1024 * 1024);
    (freed_mb, count)
}

// ============================================================================
// KERNEL DRIVERS ENUMERATION
// ============================================================================

#[derive(Clone)]
pub struct KernelDriverInfo {
    pub name: String,
    pub base_addr: usize,
    pub path: String,
}

pub fn list_kernel_drivers() -> Vec<KernelDriverInfo> {
    let mut out = Vec::new();
    unsafe {
        let mut needed = 0u32;
        let _ = K32EnumDeviceDrivers(std::ptr::null_mut(), 0, &mut needed);
        if needed == 0 {
            return out;
        }
        let count = (needed as usize) / std::mem::size_of::<*mut c_void>();
        let mut bases: Vec<*mut c_void> = vec![std::ptr::null_mut(); count + 32];
        let cb = (bases.len() * std::mem::size_of::<*mut c_void>()) as u32;
        if K32EnumDeviceDrivers(bases.as_mut_ptr(), cb, &mut needed) == 0 {
            return out;
        }
        let actual_count = (needed as usize) / std::mem::size_of::<*mut c_void>();
        let mut name_buf = [0u16; 260];
        let mut path_buf = [0u16; 520];

        for &base in bases.iter().take(actual_count) {
            if base.is_null() {
                continue;
            }
            let n_len = K32GetDeviceDriverBaseNameW(base, name_buf.as_mut_ptr(), name_buf.len() as u32) as usize;
            let p_len = K32GetDeviceDriverFileNameW(base, path_buf.as_mut_ptr(), path_buf.len() as u32) as usize;

            let name = if n_len > 0 {
                String::from_utf16_lossy(&name_buf[..n_len.min(name_buf.len())])
            } else {
                String::from("Desconhecido")
            };
            let mut path = if p_len > 0 {
                String::from_utf16_lossy(&path_buf[..p_len.min(path_buf.len())])
            } else {
                String::new()
            };
            if path.starts_with(r"\SystemRoot\") {
                path = path.replacen(r"\SystemRoot\", r"C:\Windows\", 1);
            } else if path.starts_with(r"\??\") {
                path = path.replacen(r"\??\", "", 1);
            }

            out.push(KernelDriverInfo {
                name,
                base_addr: base as usize,
                path,
            });
        }
    }
    out
}

// ============================================================================
// WINDOWS POWER PLANS (powrprof.dll)
// ============================================================================

#[derive(Clone)]
pub struct PowerPlanInfo {
    pub guid: windows::core::GUID,
    pub name: String,
    pub active: bool,
}

pub fn list_power_plans() -> Vec<PowerPlanInfo> {
    let mut plans = Vec::new();
    unsafe {
        let mut active_ptr: *mut windows::core::GUID = std::ptr::null_mut();
        let active_guid = if PowerGetActiveScheme(std::ptr::null_mut(), &mut active_ptr) == 0 && !active_ptr.is_null() {
            let g = *active_ptr;
            let _ = windows::Win32::Foundation::LocalFree(Some(windows::Win32::Foundation::HLOCAL(active_ptr as *mut c_void)));
            Some(g)
        } else {
            None
        };

        let mut index = 0u32;
        loop {
            let mut guid = windows::core::GUID::zeroed();
            let mut sz = std::mem::size_of::<windows::core::GUID>() as u32;
            // ACCESS_SCHEME = 16
            let res = PowerEnumerate(
                std::ptr::null_mut(),
                std::ptr::null(),
                std::ptr::null(),
                16,
                index,
                &mut guid as *mut _ as *mut u8,
                &mut sz,
            );
            if res != 0 {
                break;
            }
            index += 1;

            let mut name_sz = 0u32;
            let _ = PowerReadFriendlyName(
                std::ptr::null_mut(),
                &guid,
                std::ptr::null(),
                std::ptr::null(),
                std::ptr::null_mut(),
                &mut name_sz,
            );
            let name = if name_sz >= 2 {
                let mut buf = vec![0u8; name_sz as usize];
                if PowerReadFriendlyName(
                    std::ptr::null_mut(),
                    &guid,
                    std::ptr::null(),
                    std::ptr::null(),
                    buf.as_mut_ptr(),
                    &mut name_sz,
                ) == 0
                {
                    let u16_slice = std::slice::from_raw_parts(buf.as_ptr() as *const u16, (name_sz as usize) / 2);
                    let end = u16_slice.iter().position(|&c| c == 0).unwrap_or(u16_slice.len());
                    String::from_utf16_lossy(&u16_slice[..end])
                } else {
                    format!("{:?}", guid)
                }
            } else {
                format!("{:?}", guid)
            };

            let is_active = active_guid.map(|ag| ag == guid).unwrap_or(false);
            plans.push(PowerPlanInfo {
                guid,
                name,
                active: is_active,
            });
        }
    }
    plans
}

pub fn set_active_power_plan(guid: &windows::core::GUID) -> bool {
    unsafe { PowerSetActiveScheme(std::ptr::null_mut(), guid) == 0 }
}

// ============================================================================
// NETWORK UTILITIES (Flush DNS & Hosts File Inspector)
// ============================================================================

pub fn flush_dns_cache() -> bool {
    unsafe { DnsFlushResolverCache() != 0 }
}

#[derive(Clone)]
pub struct HostsEntry {
    pub ip: String,
    pub host: String,
    pub enabled: bool,
    pub comment: String,
}

pub fn read_hosts_file() -> Vec<HostsEntry> {
    let path = r"C:\Windows\System32\drivers\etc\hosts";
    let Ok(content) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    let mut entries = Vec::new();
    for raw_line in content.lines() {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        // Skip pure documentation comment lines at top of standard Windows hosts file
        if line.starts_with('#') {
            let uncommented = line.trim_start_matches('#').trim();
            let mut parts = uncommented.split_whitespace();
            if let (Some(ip), Some(host)) = (parts.next(), parts.next()) {
                if (ip.contains('.') || ip.contains(':')) && !ip.starts_with(|c: char| c.is_alphabetic()) {
                    let comment = parts.collect::<Vec<_>>().join(" ");
                    entries.push(HostsEntry {
                        ip: ip.to_string(),
                        host: host.to_string(),
                        enabled: false,
                        comment,
                    });
                }
            }
            continue;
        }

        let (main_part, comment) = match line.split_once('#') {
            Some((m, c)) => (m.trim(), c.trim().to_string()),
            None => (line, String::new()),
        };
        let mut parts = main_part.split_whitespace();
        if let (Some(ip), Some(host)) = (parts.next(), parts.next()) {
            entries.push(HostsEntry {
                ip: ip.to_string(),
                host: host.to_string(),
                enabled: true,
                comment,
            });
        }
    }
    entries
}
/// Unload a loaded module remotely by invoking FreeLibrary via CreateRemoteThread.
pub fn unload_process_module(pid: u32, base_addr: usize) -> Result<(), String> {
    use windows::Win32::System::Threading::{
        OpenProcess, CreateRemoteThread, WaitForSingleObject,
        PROCESS_CREATE_THREAD, PROCESS_QUERY_INFORMATION, PROCESS_VM_OPERATION,
    };
    use windows::Win32::System::LibraryLoader::{GetModuleHandleA, GetProcAddress};
    use windows::core::s;

    unsafe {
        let h_proc = OpenProcess(
            PROCESS_CREATE_THREAD | PROCESS_QUERY_INFORMATION | PROCESS_VM_OPERATION,
            false,
            pid,
        ).map_err(|e| format!("Acesso negado ao processo (PID {pid}): {e}"))?;

        let k32 = GetModuleHandleA(s!("kernel32.dll"))
            .map_err(|e| {
                let _ = CloseHandle(h_proc);
                format!("Falha ao obter kernel32.dll: {e}")
            })?;

        let free_lib_addr = GetProcAddress(k32, s!("FreeLibrary"));
        let Some(free_lib_addr) = free_lib_addr else {
            let _ = CloseHandle(h_proc);
            return Err("FreeLibrary não encontrado em kernel32.dll".into());
        };

        type ThreadStartRoutine = unsafe extern "system" fn(*mut c_void) -> u32;
        let routine: ThreadStartRoutine = std::mem::transmute(free_lib_addr);

        let h_thread = CreateRemoteThread(
            h_proc,
            None,
            0,
            Some(routine),
            Some(base_addr as *mut c_void),
            0,
            None,
        ).map_err(|e| {
            let _ = CloseHandle(h_proc);
            format!("Falha ao criar thread remota: {e}")
        })?;

        let _ = WaitForSingleObject(h_thread, 2000);
        let _ = CloseHandle(h_thread);
        let _ = CloseHandle(h_proc);
        Ok(())
    }
}

/// Inject a DLL into a target process using VirtualAllocEx + WriteProcessMemory + CreateRemoteThread.
pub fn inject_dll_to_process(pid: u32, dll_path: &str) -> Result<(), String> {
    use windows::Win32::System::Threading::{
        OpenProcess, CreateRemoteThread, WaitForSingleObject,
        PROCESS_CREATE_THREAD, PROCESS_QUERY_INFORMATION, PROCESS_VM_OPERATION, PROCESS_VM_WRITE, PROCESS_VM_READ,
    };
    use windows::Win32::System::Memory::{VirtualAllocEx, VirtualFreeEx, MEM_COMMIT, MEM_RESERVE, MEM_RELEASE, PAGE_READWRITE};
    use windows::Win32::System::Diagnostics::Debug::WriteProcessMemory;
    use windows::Win32::System::LibraryLoader::{GetModuleHandleA, GetProcAddress};
    use windows::core::s;

    let path_w: Vec<u16> = dll_path.encode_utf16().chain(std::iter::once(0)).collect();
    let size_bytes = path_w.len() * 2;

    unsafe {
        let h_proc = OpenProcess(
            PROCESS_CREATE_THREAD | PROCESS_QUERY_INFORMATION | PROCESS_VM_OPERATION | PROCESS_VM_WRITE | PROCESS_VM_READ,
            false,
            pid,
        ).map_err(|e| format!("Acesso negado ao processo (PID {pid}): {e}"))?;

        let remote_mem = VirtualAllocEx(
            h_proc,
            None,
            size_bytes,
            MEM_COMMIT | MEM_RESERVE,
            PAGE_READWRITE,
        );
        if remote_mem.is_null() {
            let _ = CloseHandle(h_proc);
            return Err("Falha ao alocar memória remota no processo".into());
        }

        let mut written: usize = 0;
        let wr_ok = WriteProcessMemory(
            h_proc,
            remote_mem,
            path_w.as_ptr() as *const c_void,
            size_bytes,
            Some(&mut written),
        );
        if wr_ok.is_err() {
            let _ = VirtualFreeEx(h_proc, remote_mem, 0, MEM_RELEASE);
            let _ = CloseHandle(h_proc);
            return Err("Falha ao escrever caminho da DLL na memória do processo".into());
        }

        let k32 = GetModuleHandleA(s!("kernel32.dll"))
            .map_err(|e| {
                let _ = VirtualFreeEx(h_proc, remote_mem, 0, MEM_RELEASE);
                let _ = CloseHandle(h_proc);
                format!("Falha ao obter kernel32.dll: {e}")
            })?;

        let load_lib_addr = GetProcAddress(k32, s!("LoadLibraryW"));
        let Some(load_lib_addr) = load_lib_addr else {
            let _ = VirtualFreeEx(h_proc, remote_mem, 0, MEM_RELEASE);
            let _ = CloseHandle(h_proc);
            return Err("LoadLibraryW não encontrado em kernel32.dll".into());
        };

        type ThreadStartRoutine = unsafe extern "system" fn(*mut c_void) -> u32;
        let routine: ThreadStartRoutine = std::mem::transmute(load_lib_addr);

        let h_thread = CreateRemoteThread(
            h_proc,
            None,
            0,
            Some(routine),
            Some(remote_mem),
            0,
            None,
        ).map_err(|e| {
            let _ = VirtualFreeEx(h_proc, remote_mem, 0, MEM_RELEASE);
            let _ = CloseHandle(h_proc);
            format!("Falha ao criar thread remota: {e}")
        })?;

        let _ = WaitForSingleObject(h_thread, 3000);
        let _ = CloseHandle(h_thread);
        let _ = VirtualFreeEx(h_proc, remote_mem, 0, MEM_RELEASE);
        let _ = CloseHandle(h_proc);
        Ok(())
    }
}

/// Restart a process with the same executable or command line.
pub fn restart_process(pid: u32, exe_path: &str, cmdline: &str) -> Result<(), String> {
    let target = if !cmdline.trim().is_empty() { cmdline.trim() } else { exe_path.trim() };
    if target.is_empty() {
        return Err("Caminho do processo desconhecido".into());
    }
    let _ = kill(pid);
    std::thread::sleep(std::time::Duration::from_millis(250));
    run_command_ex(target, false)
}

/// Returns a map of PID -> Thread Count for all active processes in a single snapshot.
pub fn get_processes_thread_counts() -> std::collections::HashMap<u32, u32> {
    use std::collections::HashMap;
    use windows::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
    };

    let mut map = HashMap::new();
    unsafe {
        if let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) {
            let mut pe = PROCESSENTRY32W {
                dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
                ..Default::default()
            };
            if Process32FirstW(snap, &mut pe).is_ok() {
                loop {
                    map.insert(pe.th32ProcessID, pe.cntThreads);
                    if Process32NextW(snap, &mut pe).is_err() {
                        break;
                    }
                }
            }
            let _ = CloseHandle(snap);
        }
    }
    map
}

/// Query handle count for a single process.
pub fn get_process_handle_count(pid: u32) -> u32 {
    use windows::Win32::System::Threading::{OpenProcess, GetProcessHandleCount, PROCESS_QUERY_LIMITED_INFORMATION};
    unsafe {
        if let Ok(h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) {
            let mut count = 0u32;
            let _ = GetProcessHandleCount(h, &mut count);
            let _ = CloseHandle(h);
            count
        } else {
            0
        }
    }
}

/// Query page fault count for a single process.
pub fn get_process_page_faults(pid: u32) -> u32 {
    use windows::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};
    use windows::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
    unsafe {
        if let Ok(h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) {
            let mut pmc = std::mem::zeroed::<PROCESS_MEMORY_COUNTERS>();
            pmc.cb = std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32;
            let ok = GetProcessMemoryInfo(h, &mut pmc, pmc.cb);
            let _ = CloseHandle(h);
            if ok.is_ok() {
                pmc.PageFaultCount
            } else {
                0
            }
        } else {
            0
        }
    }
}

/// Native Open File Dialog to pick a .dll file using GetOpenFileNameW.
pub fn pick_dll_file() -> Option<String> {
    use windows::Win32::System::LibraryLoader::{LoadLibraryA, GetProcAddress, GetModuleHandleA};
    use windows::core::s;

    unsafe {
        let comdlg32 = LoadLibraryA(s!("comdlg32.dll")).ok()?;
        #[repr(C)]
        struct OpenFileNameW {
            l_struct_size: u32,
            hwnd_owner: usize,
            h_instance: usize,
            lpstr_filter: *const u16,
            lpstr_custom_filter: *mut u16,
            n_max_cust_filter: u32,
            n_filter_index: u32,
            lpstr_file: *mut u16,
            n_max_file: u32,
            lpstr_file_title: *mut u16,
            n_max_file_title: u32,
            lpstr_initial_dir: *const u16,
            lpstr_title: *const u16,
            flags: u32,
            n_file_offset: u16,
            n_file_extension: u16,
            lpstr_def_ext: *const u16,
            l_cust_data: usize,
            lpfn_hook: usize,
            lp_template_name: *const u16,
            pv_reserved: usize,
            dw_reserved: u32,
            flags_ex: u32,
        }

        type GetOpenFileNameWFn = unsafe extern "system" fn(*mut OpenFileNameW) -> windows::core::BOOL;
        let proc = GetProcAddress(comdlg32, s!("GetOpenFileNameW"));
        let res = if let Some(p) = proc {
            let func: GetOpenFileNameWFn = std::mem::transmute(p);
            let mut filter: Vec<u16> = Vec::new();
            for s in ["DLL Files (*.dll)\0*.dll\0All Files (*.*)\0*.*\0\0"] {
                filter.extend(s.encode_utf16());
            }

            let mut file_buf = vec![0u16; 2048];
            let title: Vec<u16> = "Selecionar DLL para Injeção\0".encode_utf16().collect();

            let mut ofn: OpenFileNameW = std::mem::zeroed();
            ofn.l_struct_size = std::mem::size_of::<OpenFileNameW>() as u32;
            ofn.lpstr_filter = filter.as_ptr();
            ofn.lpstr_file = file_buf.as_mut_ptr();
            ofn.n_max_file = file_buf.len() as u32;
            ofn.lpstr_title = title.as_ptr();
            ofn.flags = 0x00000800 | 0x00001000 | 0x00000004; // OFN_PATHMUSTEXIST | OFN_FILEMUSTEXIST | OFN_HIDEREADONLY

            let ok = func(&mut ofn);
            if ok.as_bool() {
                let len = file_buf.iter().position(|&c| c == 0).unwrap_or(file_buf.len());
                Some(String::from_utf16_lossy(&file_buf[..len]))
            } else {
                None
            }
        } else {
            None
        };
        if let Ok(k32) = GetModuleHandleA(s!("kernel32.dll")) {
            if let Some(free_p) = GetProcAddress(k32, s!("FreeLibrary")) {
                let free_fn: unsafe extern "system" fn(windows::Win32::Foundation::HMODULE) -> windows::core::BOOL = std::mem::transmute(free_p);
                let _ = free_fn(comdlg32);
            }
        }
        res
    }
}

