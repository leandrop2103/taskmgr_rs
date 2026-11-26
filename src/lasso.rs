//! Process Lasso-inspired features for Windows Task Manager:
//! 1. ProBalance (Process Balance): Dynamically mitigates CPU hogs in the background by temporarily
//!    lowering their priority class to preserve system responsiveness and eliminate stutter.
//! 2. SmartTrim & Flush RAM: Working set trimming across background processes to reclaim active memory.
//! 3. P-Core vs E-Core CPU Affinity Presets: Identifies Intel & AMD hybrid architectures and allows 1-click
//!    routing to Performance Cores or Efficiency Cores.
//! 4. I/O Priority (Disk) & Memory Priority (Page Priority) management via native NT system calls.
//! 5. Persistent Process Rules: Automatically reapplies priority, affinity, I/O priority, and efficiency
//!    settings whenever configured processes launch (%APPDATA%\TaskMgrRs\process_rules.tsv).
//! 6. Game / High-Performance Power Profile Automation.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::PathBuf;
use std::time::{Duration, Instant};
use windows::Win32::System::Threading::*;

// ---------------------------------------------------------------------------
// 1. CPU Topology & P-Core / E-Core Presets
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
pub struct CpuCoreTopology {
    pub total_logical_cores: usize,
    pub p_core_mask: usize,
    pub e_core_mask: usize,
    pub is_hybrid: bool,
}

impl Default for CpuCoreTopology {
    fn default() -> Self {
        let num_cpus = std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(8)
            .min(64);
        let all_mask = if num_cpus >= 64 { usize::MAX } else { (1usize << num_cpus) - 1 };
        Self {
            total_logical_cores: num_cpus,
            p_core_mask: all_mask,
            e_core_mask: 0,
            is_hybrid: false,
        }
    }
}

// ---------------------------------------------------------------------------
// 2. I/O & Memory Priority Definitions
// ---------------------------------------------------------------------------

#[allow(dead_code)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum IoPriority {
    VeryLow = 0,
    Low = 1,
    Normal = 2,
    High = 3,
}

#[allow(dead_code)]
impl IoPriority {
    pub fn label(self) -> &'static str {
        crate::i18n::t(match self {
            IoPriority::VeryLow => "Muito Baixa (Ociosa)",
            IoPriority::Low => "Baixa",
            IoPriority::Normal => "Normal (Padrão)",
            IoPriority::High => "Alta",
        })
    }

    pub fn from_u32(v: u32) -> Self {
        match v {
            0 => IoPriority::VeryLow,
            1 => IoPriority::Low,
            3 => IoPriority::High,
            _ => IoPriority::Normal,
        }
    }
}

#[allow(dead_code)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum MemoryPriority {
    VeryLow = 1,
    Low = 2,
    Medium = 3,
    BelowNormal = 4,
    Normal = 5,
}

#[allow(dead_code)]
impl MemoryPriority {
    pub fn label(self) -> &'static str {
        crate::i18n::t(match self {
            MemoryPriority::VeryLow => "Muito Baixa (1)",
            MemoryPriority::Low => "Baixa (2)",
            MemoryPriority::Medium => "Média (3)",
            MemoryPriority::BelowNormal => "Abaixo do Normal (4)",
            MemoryPriority::Normal => "Normal (5 - Padrão)",
        })
    }

    pub fn from_u32(v: u32) -> Self {
        match v {
            1 => MemoryPriority::VeryLow,
            2 => MemoryPriority::Low,
            3 => MemoryPriority::Medium,
            4 => MemoryPriority::BelowNormal,
            _ => MemoryPriority::Normal,
        }
    }
}

// ---------------------------------------------------------------------------
// 3. Persistent Process Rules
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, Default)]
pub struct ProcessRule {
    pub exe_name: String,
    pub priority: Option<u32>,        // Raw Windows priority class
    pub io_priority: Option<u32>,     // 0=VeryLow, 1=Low, 2=Normal, 3=High
    pub affinity: Option<usize>,      // Bitmask
    pub efficiency: Option<bool>,     // EcoQoS
    pub game_power: Option<bool>,     // Switch to High Performance power plan
    pub max_instances: Option<usize>, // Instance Balancer limit (1..=64)
}

pub struct ProcessRulesEngine {
    pub rules: HashMap<String, ProcessRule>,
    config_path: PathBuf,
}

impl Default for ProcessRulesEngine {
    fn default() -> Self {
        let config_path = get_rules_path();
        let rules = load_rules(&config_path);
        Self { rules, config_path }
    }
}

impl ProcessRulesEngine {
    pub fn get_rule(&self, exe: &str) -> Option<&ProcessRule> {
        self.rules.get(&exe.to_lowercase())
    }

    pub fn set_rule(&mut self, rule: ProcessRule) {
        let key = rule.exe_name.to_lowercase();
        self.rules.insert(key, rule);
        self.save();
    }

    pub fn remove_rule(&mut self, exe: &str) {
        if self.rules.remove(&exe.to_lowercase()).is_some() {
            self.save();
        }
    }

    pub fn save(&self) {
        save_rules(&self.config_path, &self.rules);
    }

    /// Automatically applies saved rules to newly discovered process PIDs.
    pub fn apply_to_process(&self, pid: u32, exe_name: &str) {
        if let Some(rule) = self.get_rule(exe_name) {
            if let Some(prio) = rule.priority {
                let _ = crate::native::set_priority(pid, PROCESS_CREATION_FLAGS(prio));
            }
            if let Some(io_prio) = rule.io_priority {
                let _ = crate::native::set_process_io_priority(pid, io_prio);
            }
            if let Some(aff) = rule.affinity {
                let _ = crate::native::set_process_affinity(pid, aff);
            }
            if let Some(eco) = rule.efficiency {
                let _ = crate::native::set_efficiency(pid, eco);
            }
        }
    }

    /// Enforces `max_instances` rules by terminating excess (newest) PIDs of limited executables.
    pub fn enforce_instance_limits(&self, raw_procs: &[(u32, String, f32)]) -> Option<String> {
        let mut by_exe: HashMap<String, Vec<u32>> = HashMap::new();
        for (pid, exe, _) in raw_procs {
            let key = exe.to_lowercase();
            if self.rules.get(&key).and_then(|r| r.max_instances).is_some() {
                by_exe.entry(key).or_default().push(*pid);
            }
        }
        let mut msg = None;
        for (key, mut pids) in by_exe {
            if let Some(limit) = self.rules.get(&key).and_then(|r| r.max_instances)
                && pids.len() > limit
            {
                pids.sort_unstable();
                for &excess_pid in &pids[limit..] {
                    let _ = crate::native::kill(excess_pid);
                    msg = Some(format!(
                        "Instance Balancer: {key} (PID {excess_pid}) encerrado (limite: {limit})."
                    ));
                }
            }
        }
        msg
    }
}

// ---------------------------------------------------------------------------
// 3b. Game / High-Performance Power Profile Automation (powrprof.dll)
// ---------------------------------------------------------------------------

#[repr(C)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct WinGuid {
    data1: u32,
    data2: u16,
    data3: u16,
    data4: [u8; 8],
}

// Windows built-in High Performance scheme: 8c5e7fda-e8bf-4a96-9a85-a6e23a8c635c
const GUID_HIGH_PERFORMANCE: WinGuid = WinGuid {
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

pub struct GamePowerManager {
    pub enabled: bool,
    previous_scheme: Option<WinGuid>,
    pub active_game_exe: Option<String>,
}

impl Default for GamePowerManager {
    fn default() -> Self {
        Self {
            enabled: true,
            previous_scheme: None,
            active_game_exe: None,
        }
    }
}

impl GamePowerManager {
    /// Automatically switches to High Performance when any process with `game_power = true`
    /// is running, and restores the user's previous power plan once it exits.
    pub fn tick(
        &mut self,
        raw_procs: &[(u32, String, f32)],
        rules: &ProcessRulesEngine,
    ) -> Option<String> {
        if !self.enabled {
            return self.restore_if_active();
        }

        let running_game = raw_procs.iter().find_map(|(_, exe, _)| {
            rules
                .get_rule(exe)
                .filter(|r| r.game_power == Some(true))
                .map(|_| exe.clone())
        });

        match (running_game, self.active_game_exe.is_some()) {
            (Some(game_exe), false) => {
                unsafe {
                    let mut cur_ptr: *mut WinGuid = std::ptr::null_mut();
                    if PowerGetActiveScheme(std::ptr::null_mut(), &mut cur_ptr) == 0
                        && !cur_ptr.is_null()
                    {
                        let cur = *cur_ptr;
                        let _ = windows::Win32::Foundation::LocalFree(Some(
                            windows::Win32::Foundation::HLOCAL(cur_ptr as *mut std::ffi::c_void),
                        ));
                        if cur != GUID_HIGH_PERFORMANCE
                            && PowerSetActiveScheme(std::ptr::null_mut(), &GUID_HIGH_PERFORMANCE) == 0
                        {
                            self.previous_scheme = Some(cur);
                            self.active_game_exe = Some(game_exe.clone());
                            return Some(format!(
                                "Modo Jogo ativado ({game_exe}): Plano de Energia → Alto Desempenho."
                            ));
                        }
                    }
                }
                None
            }
            (None, true) => self.restore_if_active(),
            _ => None,
        }
    }

    pub fn restore_if_active(&mut self) -> Option<String> {
        if let Some(prev) = self.previous_scheme.take() {
            let exe = self.active_game_exe.take().unwrap_or_default();
            unsafe {
                let _ = PowerSetActiveScheme(std::ptr::null_mut(), &prev);
            }
            return Some(format!(
                "Modo Jogo encerrado ({exe}): Plano de Energia restaurado."
            ));
        }
        self.active_game_exe = None;
        None
    }
}

impl Drop for GamePowerManager {
    fn drop(&mut self) {
        let _ = self.restore_if_active();
    }
}

fn get_rules_path() -> PathBuf {
    let base = std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\ProgramData"));
    let dir = base.join("TaskMgrRs");
    let _ = fs::create_dir_all(&dir);
    dir.join("process_rules.tsv")
}

fn load_rules(path: &PathBuf) -> HashMap<String, ProcessRule> {
    let mut map = HashMap::new();
    let Ok(content) = fs::read_to_string(path) else {
        return map;
    };
    for line in content.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let parts: Vec<&str> = line.split('\t').collect();
        if parts.is_empty() {
            continue;
        }
        let exe_name = parts[0].trim().to_string();
        if exe_name.is_empty() {
            continue;
        }
        let mut rule = ProcessRule {
            exe_name: exe_name.clone(),
            priority: None,
            io_priority: None,
            affinity: None,
            efficiency: None,
            game_power: None,
            max_instances: None,
        };
        for field in &parts[1..] {
            if let Some((k, v)) = field.split_once('=') {
                match k.trim() {
                    "prio" => rule.priority = v.trim().parse::<u32>().ok(),
                    "io" => rule.io_priority = v.trim().parse::<u32>().ok(),
                    "aff" => rule.affinity = v.trim().parse::<usize>().ok(),
                    "eco" => rule.efficiency = v.trim().parse::<bool>().ok(),
                    "game" => rule.game_power = v.trim().parse::<bool>().ok(),
                    "max" => rule.max_instances = v.trim().parse::<usize>().ok().filter(|&n| n >= 1),
                    _ => {}
                }
            }
        }
        map.insert(exe_name.to_lowercase(), rule);
    }
    map
}

fn save_rules(path: &PathBuf, map: &HashMap<String, ProcessRule>) {
    let mut out = String::from("# TaskMgrRs Process Lasso Rules\n# exe\tprio\tio\taff\teco\tgame\n");
    for rule in map.values() {
        let mut line = rule.exe_name.clone();
        if let Some(prio) = rule.priority {
            line.push_str(&format!("\tprio={prio}"));
        }
        if let Some(io) = rule.io_priority {
            line.push_str(&format!("\tio={io}"));
        }
        if let Some(aff) = rule.affinity {
            line.push_str(&format!("\taff={aff}"));
        }
        if let Some(eco) = rule.efficiency {
            line.push_str(&format!("\teco={eco}"));
        }
        if let Some(game) = rule.game_power {
            line.push_str(&format!("\tgame={game}"));
        }
        if let Some(max_inst) = rule.max_instances {
            line.push_str(&format!("\tmax={max_inst}"));
        }
        line.push('\n');
        out.push_str(&line);
    }
    let _ = fs::write(path, out);
}

// ---------------------------------------------------------------------------
// 4. ProBalance Engine (Process Balance Algorithm)
// ---------------------------------------------------------------------------

pub struct ProBalanceThrottle {
    pub original_priority: PROCESS_CREATION_FLAGS,
    pub throttled_at: Instant,
    pub exe_name: String,
}

pub struct ProBalanceEngine {
    pub enabled: bool,
    pub cpu_threshold: f32, // Default: 70.0%
    pub active_throttles: HashMap<u32, ProBalanceThrottle>,
    pub events_log: Vec<String>,
    exempt_names: HashSet<&'static str>,
}

impl Default for ProBalanceEngine {
    fn default() -> Self {
        let mut exempt = HashSet::new();
        exempt.insert("taskmgr.exe");
        exempt.insert("taskmgr_rs.exe");
        exempt.insert("dwm.exe");
        exempt.insert("explorer.exe");
        exempt.insert("csrss.exe");
        exempt.insert("services.exe");
        exempt.insert("lsass.exe");
        exempt.insert("system");
        exempt.insert("registry");
        Self {
            enabled: true,
            cpu_threshold: 70.0,
            active_throttles: HashMap::new(),
            events_log: Vec::new(),
            exempt_names: exempt,
        }
    }
}

impl ProBalanceEngine {
    /// Evaluates active processes and automatically mitigates runaway background CPU consumers.
    pub fn tick(
        &mut self,
        raw_procs: &[(u32, String, f32)], // (PID, exe_name, cpu_percent)
        foreground_pid: u32,
    ) -> Option<String> {
        if !self.enabled {
            if !self.active_throttles.is_empty() {
                // Restore all before disabling
                for (&pid, throttle) in &self.active_throttles {
                    let _ = crate::native::set_priority(pid, throttle.original_priority);
                }
                self.active_throttles.clear();
            }
            return None;
        }

        let mut toast_message: Option<String> = None;
        let active_pids_set: HashSet<u32> = raw_procs.iter().map(|p| p.0).collect();

        // 1. Check for processes that can be unthrottled (load dropped below 30% or process died)
        let mut to_restore = Vec::new();
        for (&pid, throttle) in &self.active_throttles {
            if !active_pids_set.contains(&pid) {
                to_restore.push((pid, throttle.original_priority, throttle.exe_name.clone(), true));
                continue;
            }
            if let Some((_, _, cpu)) = raw_procs.iter().find(|p| p.0 == pid)
                && *cpu < 30.0
                && throttle.throttled_at.elapsed() > Duration::from_secs(3)
            {
                to_restore.push((pid, throttle.original_priority, throttle.exe_name.clone(), false));
            }
        }

        for (pid, orig_prio, exe_name, died) in to_restore {
            if !died {
                let _ = crate::native::set_priority(pid, orig_prio);
                let msg = format!("ProBalance: Prioridade de {exe_name} (PID {pid}) restaurada ao normal.");
                self.add_log(msg.clone());
            }
            self.active_throttles.remove(&pid);
        }

        // 2. Scan for background processes consuming excessive CPU
        for &(pid, ref exe_name, cpu) in raw_procs {
            if pid <= 4 || pid == foreground_pid {
                continue;
            }
            let exe_low = exe_name.to_lowercase();
            if self.exempt_names.contains(exe_low.as_str()) {
                continue;
            }
            if cpu >= self.cpu_threshold && !self.active_throttles.contains_key(&pid) {
                // Process is hogging CPU in the background!
                if let Ok(orig_prio) = crate::native::get_priority(pid) {
                    // Only throttle if currently Normal or Higher
                    if (orig_prio == NORMAL_PRIORITY_CLASS
                        || orig_prio == ABOVE_NORMAL_PRIORITY_CLASS
                        || orig_prio == HIGH_PRIORITY_CLASS)
                        && crate::native::set_priority(pid, BELOW_NORMAL_PRIORITY_CLASS).is_ok()
                    {
                        let msg = format!(
                            "ProBalance ativado: {exe_name} (PID {pid}, CPU {:.0}%) ajustado para 'Abaixo do normal'.",
                            cpu
                        );
                        self.add_log(msg.clone());
                        toast_message = Some(msg);
                        self.active_throttles.insert(
                            pid,
                            ProBalanceThrottle {
                                original_priority: orig_prio,
                                throttled_at: Instant::now(),
                                exe_name: exe_name.clone(),
                            },
                        );
                    }
                }
            }
        }

        toast_message
    }

    pub fn add_log(&mut self, entry: String) {
        if self.events_log.len() >= 50 {
            self.events_log.remove(0);
        }
        self.events_log.push(entry);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_priorities_from_u32() {
        assert_eq!(IoPriority::from_u32(0), IoPriority::VeryLow);
        assert_eq!(IoPriority::from_u32(1), IoPriority::Low);
        assert_eq!(IoPriority::from_u32(2), IoPriority::Normal);
        assert_eq!(IoPriority::from_u32(3), IoPriority::High);
        assert_eq!(IoPriority::from_u32(99), IoPriority::Normal);

        assert_eq!(MemoryPriority::from_u32(1), MemoryPriority::VeryLow);
        assert_eq!(MemoryPriority::from_u32(5), MemoryPriority::Normal);
        assert_eq!(MemoryPriority::from_u32(99), MemoryPriority::Normal);
    }

    #[test]
    fn test_rules_tsv_round_trip() {
        let tmp = std::env::temp_dir().join(format!("taskmgr_rules_test_{}.tsv", std::process::id()));
        let mut map = HashMap::new();
        map.insert(
            "demo.exe".to_string(),
            ProcessRule {
                exe_name: "Demo.exe".to_string(),
                priority: Some(0x20),
                io_priority: Some(1),
                affinity: Some(0b1111),
                efficiency: Some(true),
                game_power: Some(false),
                max_instances: Some(2),
            },
        );
        save_rules(&tmp, &map);
        let loaded = load_rules(&tmp);
        let _ = fs::remove_file(&tmp);

        let r = loaded.get("demo.exe").expect("loaded rule");
        assert_eq!(r.exe_name, "Demo.exe");
        assert_eq!(r.priority, Some(0x20));
        assert_eq!(r.io_priority, Some(1));
        assert_eq!(r.affinity, Some(0b1111));
        assert_eq!(r.efficiency, Some(true));
        assert_eq!(r.game_power, Some(false));
        assert_eq!(r.max_instances, Some(2));
    }

    #[test]
    fn test_probalance_log_cap() {
        let mut pb = ProBalanceEngine::default();
        for i in 0..75 {
            pb.add_log(format!("event {i}"));
        }
        assert_eq!(pb.events_log.len(), 50);
        assert_eq!(pb.events_log.first().map(String::as_str), Some("event 25"));
        assert_eq!(pb.events_log.last().map(String::as_str), Some("event 74"));
    }
}
