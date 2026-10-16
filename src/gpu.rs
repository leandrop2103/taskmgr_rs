//! GPU utilisation and memory counters via PDH (Windows 10 1709+ / Windows 11).

use std::collections::HashMap;
use windows::Win32::System::Performance::*;
use windows::core::w;

pub struct Gpu {
    query: PDH_HQUERY,
    counter: PDH_HCOUNTER,
    ded_mem_counter: PDH_HCOUNTER,
    shared_mem_counter: PDH_HCOUNTER,
    proc_mem_counter: PDH_HCOUNTER,
    has_ded_mem: bool,
    has_shared_mem: bool,
    has_proc_mem: bool,
    pub ok: bool,
    pub total: f32,
    pub per_pid: HashMap<u32, f32>,
    pub per_pid_mem: HashMap<u32, u64>,
    pub per_engine: HashMap<String, f32>,
    pub dedicated_used_bytes: u64,
    pub shared_used_bytes: u64,
    pub name: String,
    pub driver_version: String,
    pub driver_date: String,
    pub memory_bytes: u64,
    pub directx_version: String,
    pub location: String,
}

impl Gpu {
    pub fn new() -> Self {
        let (name, driver_version, driver_date, memory_bytes, directx_version, location) = query_gpu_info();
        let mut g = Gpu {
            query: PDH_HQUERY::default(),
            counter: PDH_HCOUNTER::default(),
            ded_mem_counter: PDH_HCOUNTER::default(),
            shared_mem_counter: PDH_HCOUNTER::default(),
            proc_mem_counter: PDH_HCOUNTER::default(),
            has_ded_mem: false,
            has_shared_mem: false,
            has_proc_mem: false,
            ok: false,
            total: 0.0,
            per_pid: HashMap::new(),
            per_pid_mem: HashMap::new(),
            per_engine: HashMap::new(),
            dedicated_used_bytes: 0,
            shared_used_bytes: 0,
            name,
            driver_version,
            driver_date,
            memory_bytes,
            directx_version,
            location,
        };
        unsafe {
            if PdhOpenQueryW(None, 0, &mut g.query) == 0 {
                if PdhAddEnglishCounterW(
                    g.query,
                    w!("\\GPU Engine(*)\\Utilization Percentage"),
                    0,
                    &mut g.counter,
                ) == 0
                {
                    g.ok = true;
                    g.has_ded_mem = PdhAddEnglishCounterW(
                        g.query,
                        w!("\\GPU Adapter Memory(*)\\Dedicated Usage"),
                        0,
                        &mut g.ded_mem_counter,
                    ) == 0;
                    g.has_shared_mem = PdhAddEnglishCounterW(
                        g.query,
                        w!("\\GPU Adapter Memory(*)\\Shared Usage"),
                        0,
                        &mut g.shared_mem_counter,
                    ) == 0;
                    g.has_proc_mem = PdhAddEnglishCounterW(
                        g.query,
                        w!("\\GPU Process Memory(*)\\Local Usage"),
                        0,
                        &mut g.proc_mem_counter,
                    ) == 0;
                    let _ = PdhCollectQueryData(g.query);
                } else {
                    let _ = PdhCloseQuery(g.query);
                    g.query = PDH_HQUERY::default();
                }
            }
        }
        g
    }

    pub fn update(&mut self) {
        if !self.ok {
            return;
        }
        unsafe {
            if PdhCollectQueryData(self.query) != 0 {
                return;
            }

            // 1. GPU Engine Utilization Percentage
            if let Some(items) = read_counter_array(self.counter) {
                let mut per_pid: HashMap<u32, f32> = HashMap::new();
                let mut per_type: HashMap<String, f32> = HashMap::new();
                for (name, v) in items {
                    let val = (v as f32).max(0.0);
                    if !val.is_finite() {
                        continue;
                    }
                    if let Some(rest) = name.strip_prefix("pid_") {
                        if let Some(pid) = rest.split('_').next().and_then(|s| s.parse::<u32>().ok()) {
                            *per_pid.entry(pid).or_default() += val;
                        }
                    }
                    if let Some(t) = name.rsplit("engtype_").next() {
                        *per_type.entry(t.to_string()).or_default() += val;
                    }
                }
                for v in per_pid.values_mut() {
                    *v = v.min(100.0);
                }
                for v in per_type.values_mut() {
                    *v = v.min(100.0);
                }
                self.total = per_type.values().copied().fold(0.0, f32::max).min(100.0);
                self.per_pid = per_pid;
                self.per_engine = per_type;
            }

            // 2. GPU Adapter Dedicated Memory Usage
            if self.has_ded_mem {
                if let Some(items) = read_counter_array(self.ded_mem_counter) {
                    let max_ded = items
                        .into_iter()
                        .map(|(_, v)| v.max(0.0) as u64)
                        .max()
                        .unwrap_or(0);
                    if max_ded > 0 {
                        self.dedicated_used_bytes = max_ded;
                    }
                }
            }

            // 3. GPU Adapter Shared Memory Usage
            if self.has_shared_mem {
                if let Some(items) = read_counter_array(self.shared_mem_counter) {
                    let max_sh = items
                        .into_iter()
                        .map(|(_, v)| v.max(0.0) as u64)
                        .max()
                        .unwrap_or(0);
                    self.shared_used_bytes = max_sh;
                }
            }

            // 4. Per-Process GPU Local Memory Usage
            if self.has_proc_mem {
                if let Some(items) = read_counter_array(self.proc_mem_counter) {
                    let mut per_pid_mem: HashMap<u32, u64> = HashMap::new();
                    for (name, v) in items {
                        let bytes = v.max(0.0) as u64;
                        if bytes == 0 {
                            continue;
                        }
                        if let Some(rest) = name.strip_prefix("pid_") {
                            if let Some(pid) = rest.split('_').next().and_then(|s| s.parse::<u32>().ok()) {
                                *per_pid_mem.entry(pid).or_default() += bytes;
                            }
                        }
                    }
                    self.per_pid_mem = per_pid_mem;
                }
            }
        }
    }
}

unsafe fn read_counter_array(counter: PDH_HCOUNTER) -> Option<Vec<(String, f64)>> {
    unsafe {
        let mut size = 0u32;
        let mut count = 0u32;
        let _ = PdhGetFormattedCounterArrayW(counter, PDH_FMT_DOUBLE, &mut size, &mut count, None);
        if size == 0 || count == 0 {
            return None;
        }
        let mut buf = vec![0u64; (size as usize).div_ceil(8) + 8];
        let ptr = buf.as_mut_ptr() as *mut PDH_FMT_COUNTERVALUE_ITEM_W;
        if PdhGetFormattedCounterArrayW(counter, PDH_FMT_DOUBLE, &mut size, &mut count, Some(ptr)) != 0 {
            return None;
        }
        let max_items = (buf.len() * 8) / std::mem::size_of::<PDH_FMT_COUNTERVALUE_ITEM_W>();
        let safe_count = (count as usize).min(max_items);
        let items = std::slice::from_raw_parts(ptr, safe_count);
        let mut out = Vec::with_capacity(safe_count);
        for it in items {
            if it.szName.is_null() || (it.FmtValue.CStatus != 0 && it.FmtValue.CStatus != 1) {
                continue;
            }
            let name = it.szName.to_string().unwrap_or_default();
            let v = it.FmtValue.Anonymous.doubleValue;
            if v.is_finite() {
                out.push((name, v));
            }
        }
        Some(out)
    }
}

impl Drop for Gpu {
    fn drop(&mut self) {
        if self.ok {
            unsafe {
                let _ = PdhCloseQuery(self.query);
            }
        }
    }
}

fn query_gpu_info() -> (String, String, String, u64, String, String) {
    use winreg::RegKey;
    use winreg::enums::HKEY_LOCAL_MACHINE;
    let class = r"SYSTEM\CurrentControlSet\Control\Class\{4d36e968-e325-11ce-bfc1-08002be10318}";
    let Ok(k) = RegKey::predef(HKEY_LOCAL_MACHINE).open_subkey(class) else {
        return (
            "GPU".into(),
            "".into(),
            "".into(),
            2 * 1024 * 1024 * 1024,
            "12 (FL 12_1)".into(),
            "Barramento PCI".into(),
        );
    };

    let mut best: Option<(String, String, String, u64, String, String)> = None;

    for sub in k.enum_keys().flatten() {
        if !sub.chars().all(|c| c.is_ascii_digit()) {
            continue;
        }
        if let Ok(s) = k.open_subkey(&sub) {
            if let Ok(desc) = s.get_value::<String, _>("DriverDesc") {
                if desc.contains("Basic") || desc.contains("Remote") || desc.contains("Indirect") {
                    continue;
                }
                let version: String = s.get_value("DriverVersion").unwrap_or_default();
                let date_raw: String = s.get_value("DriverDate").unwrap_or_default();
                let date = if let Some((d, _)) = date_raw.split_once(' ') {
                    d.replace('-', "/")
                } else {
                    date_raw.replace('-', "/")
                };

                // Support both REG_QWORD/REG_DWORD and raw REG_BINARY (used by NVIDIA/AMD drivers)
                let mem: u64 = s
                    .get_value::<u64, _>("HardwareInformation.qwMemorySize")
                    .or_else(|_| {
                        s.get_raw_value("HardwareInformation.qwMemorySize").and_then(|raw| {
                            if raw.bytes.len() >= 8 {
                                let mut b = [0u8; 8];
                                b.copy_from_slice(&raw.bytes[0..8]);
                                Ok(u64::from_le_bytes(b))
                            } else {
                                Err(std::io::Error::new(std::io::ErrorKind::InvalidData, "short"))
                            }
                        })
                    })
                    .or_else(|_| s.get_value::<u32, _>("HardwareInformation.MemorySize").map(|v| v as u64))
                    .or_else(|_| {
                        s.get_raw_value("HardwareInformation.MemorySize").and_then(|raw| {
                            if raw.bytes.len() >= 4 {
                                let mut b = [0u8; 4];
                                b.copy_from_slice(&raw.bytes[0..4]);
                                Ok(u32::from_le_bytes(b) as u64)
                            } else {
                                Err(std::io::Error::new(std::io::ErrorKind::InvalidData, "short"))
                            }
                        })
                    })
                    .unwrap_or(2 * 1024 * 1024 * 1024);

                let location: String = s
                    .get_value("LocationInformation")
                    .unwrap_or_else(|_| "Barramento PCI".to_string());

                let candidate = (desc, version, date, mem, "12 (FL 12_1)".into(), location);
                if best.as_ref().map(|b| mem > b.3).unwrap_or(true) {
                    best = Some(candidate);
                }
            }
        }
    }
    best.unwrap_or_else(|| {
        (
            "GPU".into(),
            "".into(),
            "".into(),
            2 * 1024 * 1024 * 1024,
            "12 (FL 12_1)".into(),
            "Barramento PCI".into(),
        )
    })
}
