<div align="center">

# TaskMgr Rs — Next-Gen Windows Task Manager in Rust 🦀

**English** | **[Português (Brasil)](README.pt-BR.md)**

[![Rust CI](https://github.com/leandrop2103/taskmgr_rs/actions/workflows/ci.yml/badge.svg)](https://github.com/leandrop2103/taskmgr_rs/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/License-MIT-blue.svg)](LICENSE)
[![Platform: Windows 7/8/10/11](https://img.shields.io/badge/Windows-7%20%7C%208%20%7C%2010%20%7C%2011%20(x64)-0078D6?logo=windows)](https://github.com/leandrop2103/taskmgr_rs/releases)

A lightweight, ultra-fast, native **Windows Task Manager, Resource Monitor, Reliability Monitor, Process Explorer, Autoruns, and Process Lasso** unified into a single portable Rust executable with Fluent Design UI.

</div>

---

## 💻 Full Windows Compatibility (Windows 7 / 8 / 10 / 11)

TaskMgr Rs is compiled with **static MSVC CRT (`+crt-static`)** and zero external runtime dependencies — no `.NET`, no WebView2, no Visual C++ Redistributable required:

- **Windows 11 & Windows 10 (x64):** Full native hardware-accelerated GPU rendering, Win11 Fluent styling, EcoQoS Efficiency Mode, P-Core/E-Core hybrid topology detection, and UWP StartupTask management.
- **Windows 8 / 8.1 & Windows 7 SP1 (x64):** Runs natively out of the box. For older GPUs, legacy drivers, or Virtual Machines without OpenGL 3.3 / DirectX 12, TaskMgr Rs includes an **automatic Mesa3D Software Rendering fallback** (downloads SHA-256 verified DLLs to `%LOCALAPPDATA%\taskmgr` and injects them via `SetDllDirectoryW`).

---

## 🏆 Why TaskMgr Rs Is Better Than the Default Windows Task Manager

| Feature | Windows Task Manager | TaskMgr Rs 🦀 |
| :--- | :---: | :---: |
| Process tree, Kill Tree, Suspend / Resume / Restart, MiniDump & Full Dump | Partial | ✅ Full |
| **ProBalance** (anti-stutter background CPU throttling) & **SmartTrim** (1-click RAM cleaner) | ❌ | ✅ Built-in |
| **P-Core / E-Core CPU Affinity**, I/O Priority, Memory Priority, Game Power Mode & Instance Balancer | ❌ | ✅ Built-in |
| **Integrated Resource Monitor (ResMon)** — Memory, Disk, Network, Kernel Drivers, DNS Flush, Hosts Inspector | Separate legacy app | ✅ Built-in |
| **Integrated Reliability Monitor (`perfmon /rel`)** — 1–10 Stability Index graph, 5 event tracks, XML export | Separate legacy app | ✅ Built-in |
| **Process Explorer Inspector** — Loaded DLLs, Open Handles, Locked File Finder (`Ctrl+F`), Remote PEB Env Vars, Strings | Separate tool | ✅ Built-in |
| **Real Authenticode Digital Signature Verification** (`WinVerifyTrust`) + **VirusTotal API v3** (SHA-256) | ❌ | ✅ Built-in |
| **Real-Time Process Events Timeline** (tracks fast-exiting scripts & flags `%TEMP%` / `Downloads` executables) | ❌ | ✅ Built-in |
| **Security Token & Thread Control** — Integrity Level, UAC, AppContainer, Start Address, Suspend/Kill Thread | ❌ | ✅ Built-in |
| **1-Click Windows Firewall Block** & Remote IP Whois directly from active TCP connections | ❌ | ✅ Built-in |
| **Autoruns Manager** — Startup (Registry + Folders + UWP), Logon & Scheduled Tasks (`Ctrl+Shift+M` Hide Microsoft) | Basic Startup only | ✅ Full |
| **Dynamic System Tray Icon** (live CPU/RAM bars), **Always-on-Top Mini-Monitor**, Single Instance & HTML Report | ❌ | ✅ Built-in |
| **Replace `Ctrl + Shift + Esc`** safely via IFEO + Auto-Updater with **SHA-256 verification** | N/A | ✅ Built-in |
| **Runs on Windows 7, 8, 10 & 11** with automatic Mesa3D fallback for legacy hardware | Win11 UI only on Win11 | ✅ Win 7–11 |

---

## ⚡ Complete Feature Overview

### 1. Process Management & Performance
- Hierarchical process tree & grouping (Apps, Background, Windows) with live *quad-strip* sparklines for CPU, Memory, Disk, Network, and GPU.
- Actions: End Task, End Process Tree, Suspend, Resume, Restart, Create MiniDump / Full Dump, Empty Working Set, Efficiency Mode (EcoQoS), and CSV export.
- **Process Explorer-style Properties Window (9 tabs):** Image (PE headers, DEP/ASLR/CFG, real `WinVerifyTrust` Authenticode check), Performance, Performance Graphs, GPU Graphs, **Threads** (with `NtQueryInformationThread` Start Address + Suspend/Resume/Terminate per thread), TCP/IP, **Security** (real `TokenIntegrityLevel`, UAC Elevation, AppContainer/Sandbox & Privileges), **Remote Environment Variables** (via PEB `ReadProcessMemory`), and ASCII/UTF-16 Strings (Image & Memory).
- Bottom **Loaded DLLs** (`Ctrl+D`), **Open Handles** (`Ctrl+H`), and global **Find Handle / Locked File / DLL** (`Ctrl+F`).

### 2. Process Lasso-Style Automation
- **ProBalance:** Automatically throttles runaway background CPU hogs to keep mouse and foreground apps silky smooth, restoring priority when load drops.
- **SmartTrim & 1-Click RAM Optimization:** Trims background working sets and flushes standby lists from the top bar, Mini-Monitor, or System Tray.
- **Persistent Process Rules (`%APPDATA%\TaskMgrRs\process_rules.tsv`):** Save CPU priority, I/O priority, Memory priority, P-Core/E-Core affinity, EcoQoS, **Automatic Game Mode** (switches Windows Power Plan to High Performance via `powrprof.dll` and restores on exit), and **Instance Balancer** (`max_instances`).

### 3. Integrated Resource Monitor (ResMon), Reliability Monitor (`perfmon /rel`) & Hardware Health
- **ResMon (Memory, Disk & Network):** 60s oscilloscopes, Kernel Drivers (Ring 0), live TCP/UDP connections with **Close Individual TCP Connection (`SetTcpEntry` — TCPView-style)**, **1-click Windows Firewall Block & Rule Unblock Manager**, **IP Whois/Geo lookup**, Flush DNS, and `hosts` file inspector.
- **Reliability Monitor (`perfmon /rel`) & BSOD Inspector:** Queries real Windows WMI/RAC data (`Win32_ReliabilityStabilityMetrics` & `Win32_ReliabilityRecords`), plots the **1–10 Stability Index** aligned with the 5 official tracks, supports **Days / Weeks** views, Technical Details, XML export, and includes a **Blue Screen (BSOD) & `.dmp` Crash Dump Inspector** with official **Microsoft Learn solutions** for Stop Codes.
- **Hardware Health, Repair & Disk Maintenance:** S.M.A.R.T. drive telemetry (temperature, wear %, power-on hours, R/W errors), Battery Health & Power Plan switcher, **Top 15 Largest Folders Analyzer (mini TreeSize)**, **1-click Windows Quick Repair** (`sfc /scannow`, `DISM /RestoreHealth`, `mdsched`, Network Reset), and a **Safe Cache Cleaner** (`%TEMP%`, Windows Temp, **Windows Delivery Optimization**, Update Cache, Recycle Bin, plus **Chrome, Edge, Firefox, Brave & Vivaldi** caches with running-browser warning).

### 4. Security, Observability & System Integration
- **Window Finder Target (🎯) & Drag & Drop File Unlocker (🔓):** Click any window on screen to jump straight to its owning process, or drop any locked file/folder onto TaskMgr Rs to immediately identify and release locking handles.
- **Process Events Timeline:** Captures every started/exited process with PID, PPID, command line, duration, highlights sensitive paths (`%TEMP%`, `Users\Public`, `Downloads`), and exports to CSV.
- **VirusTotal v3 Scanner:** Computes local SHA-256 hashes, queries reputation without uploading binaries, and makes every analyzed cell clickable to open the full VirusTotal report.
- **System Tray, Native Notifications & Themes:** Dynamic 16×16 live CPU/RAM tray icon, **native Windows balloon notifications (`NIF_INFO`)** for high RAM (≥90%) and sensitive-path launches, Single Instance guard (`CreateMutexW`), Start with Windows (`--minimized`), Replace `taskmgr.exe` (`Ctrl+Shift+Esc`), persistent `settings.ini`, **full Auto / Dark / Light / High Contrast themes**, and **HTML Diagnostic Report** export.
- **Native i18n & l10n:** Automatic language detection based on Windows location (`GetUserGeoID` / `GetGeoInfoW`) for **Portuguese (Brazil)**, **English (US)**, and **Spanish**, with live switching in Settings.

---

## 📥 Download & Installation

### Option 1: Precompiled Releases (Recommended)
1. Go to the **[Releases](https://github.com/leandrop2103/taskmgr_rs/releases)** page.
2. Download either:
   - **`taskmgr_rs.exe`** or **`taskmgr_rs-vX.Y.Z-win64-portable.zip`** (100% portable, no install needed).
   - **`TaskMgrRs-Setup-X.Y.Z.exe`** (Windows Installer with Start Menu shortcut & optional autostart).
3. Verify integrity (optional) against **`SHA256SUMS.txt`** included in every release:
   ```powershell
   Get-FileHash .\taskmgr_rs.exe -Algorithm SHA256
   ```
4. Run as **Administrator** for full kernel inspection, Firewall blocking, IFEO replacement, and system process control.

### Option 2: Winget (Windows Package Manager)
```powershell
winget install taskmgr_rs
```
*(Manifests are also available in [`packaging/winget/`](packaging/winget/).)*

---

## 🚀 How to Use

### Command-Line Flags
```powershell
taskmgr_rs.exe               # Normal launch (focuses existing window if already open)
taskmgr_rs.exe --minimized   # Start hidden in the System Tray
taskmgr_rs.exe --mesa        # Force Mesa3D software OpenGL rendering (legacy GPUs / VMs)
```

### Keyboard Shortcuts
| Shortcut | Action |
| :--- | :--- |
| `Ctrl + 1..9` / `Ctrl + 0` | Switch tabs / Open Settings |
| `Ctrl + M` | Toggle Always-on-Top **Mini-Monitor** |
| `Ctrl + Shift + M` | Toggle *Hide Microsoft* in Logon / Scheduled Tasks |
| `Ctrl + D` / `Ctrl + H` | Toggle bottom **DLLs** / **Open Handles** pane |
| `Ctrl + F` | Find Handle, Locked File, or Loaded DLL |
| `Ctrl + N` | Run New Task (with optional Admin elevation) |
| `Ctrl + L` | Toggle Overall vs Logical Processors graph (Performance) |
| `Delete` | Terminate selected process / delete selected startup item |
| `F5` / `F1` | Refresh all data / Show Shortcuts Cheat Sheet |

---

## 🛠️ Building from Source

### Prerequisites
- **Windows 7/8/10/11 (x64)**
- **Rust toolchain** (Edition 2024, MSVC target `x86_64-pc-windows-msvc`) via [rustup.rs](https://rustup.rs/)
- Visual Studio Build Tools (C++ workload)

### Compile, Lint & Test
```powershell
# Clone the repository
git clone https://github.com/leandrop2103/taskmgr_rs.git
cd taskmgr_rs

# Build optimized single-file release binary (LTO + opt-level=z + static CRT)
cargo build --release
# Output: target\x86_64-pc-windows-msvc\release\taskmgr_rs.exe

# Run Clippy with zero warnings
cargo clippy --all-targets --all-features -- -D warnings

# Run unit test suite (RunAsInvoker avoids UAC elevation prompt 740 in non-admin terminals)
$env:__COMPAT_LAYER = 'RunAsInvoker'
cargo test --all-targets
```

---

## 📄 License

Distributed under the **MIT License**. See [LICENSE](LICENSE) for more details.
