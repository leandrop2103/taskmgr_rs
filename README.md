<div align="center">

# TaskMgr Rs — Modern Windows Task Manager in Rust 🦀

**English** | **[Português (Brasil)](README.pt-BR.md)**

</div>

A fast, lightweight, high-performance Task Manager and Resource Monitor for Windows 10 and Windows 11, built entirely in **Rust** with a modern Fluent Design interface.

Inspired by **Windows 11 Task Manager**, **Sysinternals Process Explorer**, **Sysinternals Autoruns**, and **Process Lasso**, combining native Win32/NT speed with real-time system diagnostics and full control over running processes.

---

## ⚡ Key Features

- **Full-Featured Process Manager:**
  - Hierarchical process tree and grouping by Apps, Background processes, and Windows processes.
  - Real-time CPU, Memory, Disk, Network, and GPU metrics with quad-strip mesh sparklines (supporting collapsed groups and individual PIDs).
  - Process actions: End task, End process tree, Suspend, Resume, Restart, Create MiniDump / Full Dump, Empty Working Set.
  - Efficiency Mode (EcoQoS) with multi-process support.
  - Sustained high-usage Watchdog alerts and CSV export.

- **Process Lasso-Inspired Optimizations:**
  - **ProBalance (Process Balance):** Dynamically throttles runaway background CPU consumers to eliminate stutter and keep the desktop responsive.
  - **SmartTrim & 1-Click RAM Optimizer:** Empties process Working Sets and purges the Standby list from the top bar, Mini-Monitor, or Performance tab.
  - **Disk I/O Priority & Memory Priority:** Native NT configuration for I/O priority (Very Low to High) and page priority (1 to 5).
  - **P-Core / E-Core CPU Affinity:** Automatic hybrid CPU topology detection (Intel 12th–14th Gen & AMD hybrid) cached via `OnceLock`, with 1-click presets and persistent per-process rules.

- **Integrated Resource Monitor (ResMon):**
  - Modularized dedicated tabs (`src/resmon/`) for **Memory**, **Disk**, and **Network** with 60-second oscilloscopes, kernel cache/standby breakdown, loaded Kernel Drivers (Ring 0) viewer, TCP/UDP socket inspector, DNS cache flush, and `hosts` file inspector.
  - Smart lazy updates: inactive ResMon tabs keep oscilloscopes running with minimal overhead while deferring heavy per-process/socket enumeration until the tab is open.

- **Deep Process & DLL Inspection (Process Explorer Style):**
  - Lower pane for loaded **Modules (DLLs)** (`Ctrl + D`) and open **Handles** (`Ctrl + H`), plus global **Find Handle / Locked File / DLL** (`Ctrl + F`).
  - Complete Properties window with real **Authenticode signature verification** (`WinVerifyTrust`), SHA-256 hashing, PE headers & mitigations (DEP/ASLR/CFG), TCP/IPv4/IPv6 endpoints, ASCII/UTF-16 string extraction (Image & Memory), and **real remote PEB environment variable reading** (`NtQueryInformationProcess` + `ReadProcessMemory`).

- **Integrated VirusTotal Scanner:**
  - Computes executable and DLL SHA-256 hashes locally in the background and checks reputation via VirusTotal API v3 without uploading files.

- **Startup, Logon & Scheduled Tasks (Autoruns Style):**
  - Manage Windows Startup apps, Registry Logon entries, and Task Scheduler tasks, with `Ctrl + Shift + M` to toggle **"Hide Microsoft"** entries.

- **Internationalization (i18n) & Localization (l10n):**
  - Supports **English (US)**, **Portuguese (Brazil)**, and **Spanish** with zero heap allocations on static UI lookups.
  - **Automatic detection based on PC location** (`GetUserGeoID` / `GetGeoInfoW` ISO2 + `GetUserDefaultLocaleName` fallback):
    - Portuguese-speaking countries → Portuguese (Brazil)
    - Spanish-speaking countries → Spanish
    - All other countries → English (US)
  - Live language switcher in **Settings** (persisted to `%APPDATA%\TaskMgrRs\language.cfg`) with localized number/decimal separators and dates.

- **Legacy Hardware Compatibility (Mesa3D):**
  - Automatic fallback to Mesa3D software OpenGL rendering (`opengl32.dll`, `libgallium_wgl.dll`, `dxil.dll` in `%LOCALAPPDATA%\taskmgr`) for older GPUs or VMs without OpenGL 3.3 / DirectX 12 support, with thread-safe download guards.

- **Floating Mini-Monitor (Always-on-Top):**
  - Compact overlay toggled via `Ctrl + M` or the top bar button for live telemetry and 1-click RAM optimization.

---

## 🛡️ Recent Security, Stability & Performance Improvements

- Fixed native heap leak in `GetThreadDescription` (missing `LocalFree`) and handle leaks on early error paths in `suspend_process` / `resume_process`.
- Replaced unsafe `cmd /c start` URL launches with native `ShellExecuteW` and percent-encoded queries to prevent shell metacharacter injection.
- Fixed unreachable context-menu delete actions in Autoruns / Scheduled Tasks and corrected `KEY_READ` / `KEY_WRITE` bitmask decoding in `decode_granted_access`.
- Added HTTP 2xx status validation (`HttpQueryInfoW`) in WinInet downloads/updater and moved `crash.log` to `%LOCALAPPDATA%\taskmgr\crash.log`.
- Replaced `egui::Shape::convex_polygon` with quad-strip `egui::Mesh` in sparklines and oscilloscopes, eliminated `O(N log N)` allocations in table sorting, and deferred PID tooltips to hover-only evaluation.
- Added automated unit test suite (22 tests) and GitHub Actions CI ([.github/workflows/ci.yml](.github/workflows/ci.yml)) enforcing zero Clippy warnings (`-D warnings`).

---

## ⌨️ Main Keyboard Shortcuts

| Shortcut | Action |
| :--- | :--- |
| `Ctrl + 1..9` / `Ctrl + 0` | Switch between tabs / Settings |
| `Ctrl + M` | Toggle floating Mini-Monitor |
| `Ctrl + Shift + M` | Toggle *Hide Microsoft* in Logon / Scheduled Tasks |
| `Ctrl + D` / `Ctrl + H` | Toggle lower Modules (DLL) / Open Handles pane |
| `Ctrl + F` | Find Handle, Locked File, or DLL |
| `Ctrl + N` | Run new task |
| `Ctrl + L` | Toggle Overall vs Logical Processors graph (Performance) |
| `F5` / `F1` | Refresh all data / Show all shortcuts |

---

## 🛠️ Tech Stack & Building

- **Language:** Rust (Edition 2024)
- **GUI:** `egui` / `eframe` (Glow OpenGL)
- **System & Win32 APIs:** `sysinfo`, `windows-rs`, `winreg`, PDH, WinInet, WinTrust, IP Helper
- **Static CRT:** MSVC `+crt-static` for standalone portability

### Build & Run Tests

```powershell
# Compile release binary
cargo build --release

# Run Clippy (zero warnings)
cargo clippy --all-targets --all-features -- -D warnings

# Run unit tests (RunAsInvoker avoids UAC error 740 in non-elevated terminals)
$env:__COMPAT_LAYER = 'RunAsInvoker'
cargo test
```

---

## 📥 Installation

Download the precompiled binary from [Releases](https://github.com/leandrop2103/taskmgr_rs/releases) and run it as Administrator for full kernel inspection privileges.

---

## 📄 License

Distributed under the MIT License. See [LICENSE](LICENSE) for details.
