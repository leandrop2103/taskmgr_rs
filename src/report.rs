//! System Diagnostic Report generator (self-contained HTML).
//! Exports hardware summary, top processes, recent lifecycle events, TCP connections,
//! and startup entries to `%LOCALAPPDATA%\taskmgr\reports\`.

use crate::events::ProcessEvent;
use crate::resmon::ResmonTcpConn;
use crate::tabs::StartupItem;
use std::collections::VecDeque;
use std::fmt::Write as _;
use sysinfo::System;

fn html_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            _ => out.push(ch),
        }
    }
    out
}

pub fn generate_html_report(
    sys: &System,
    events: &VecDeque<ProcessEvent>,
    tcp_conns: &[ResmonTcpConn],
    startup: &[StartupItem],
) -> Result<String, String> {
    let st = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
    let stamp = format!(
        "{:04}{:02}{:02}_{:02}{:02}{:02}",
        st.wYear, st.wMonth, st.wDay, st.wHour, st.wMinute, st.wSecond
    );
    let human_time = format!(
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02}",
        st.wYear, st.wMonth, st.wDay, st.wHour, st.wMinute, st.wSecond
    );

    let host = System::host_name().unwrap_or_else(|| "Windows-PC".into());
    let os_ver = System::long_os_version().unwrap_or_else(|| "Windows".into());
    let total_mem_gb = sys.total_memory() as f64 / 1_073_741_824.0;
    let used_mem_gb = sys.used_memory() as f64 / 1_073_741_824.0;
    let mem_pct = if sys.total_memory() > 0 {
        (sys.used_memory() as f64 / sys.total_memory() as f64) * 100.0
    } else {
        0.0
    };
    let cpu_usage = sys.global_cpu_usage();
    let cpu_count = sys.cpus().len();
    let cpu_brand = sys
        .cpus()
        .first()
        .map(|c| c.brand().trim().to_string())
        .unwrap_or_else(|| "CPU".into());
    let uptime_h = System::uptime() / 3600;
    let uptime_m = (System::uptime() % 3600) / 60;

    // Collect top 25 processes by RAM + CPU
    let mut procs: Vec<(u32, String, f32, u64, String)> = sys
        .processes()
        .iter()
        .map(|(&pid, p)| {
            (
                pid.as_u32(),
                p.name().to_string_lossy().into_owned(),
                p.cpu_usage() / (cpu_count.max(1) as f32),
                p.memory(),
                p.exe()
                    .map(|e| e.to_string_lossy().into_owned())
                    .unwrap_or_default(),
            )
        })
        .collect();
    procs.sort_by_key(|a| std::cmp::Reverse(a.3));
    procs.truncate(25);

    let mut html = String::with_capacity(16_384);
    let _ = write!(
        html,
        r#"<!DOCTYPE html>
<html lang="en">
<head>
<meta charset="utf-8">
<title>TaskMgr Rs — Diagnostic Report ({human_time})</title>
<style>
  body {{ font-family: 'Segoe UI', system-ui, sans-serif; background: #141414; color: #e8e8e8; margin: 24px; line-height: 1.45; }}
  h1 {{ color: #60cdff; margin-bottom: 4px; }}
  h2 {{ color: #60cdff; border-bottom: 1px solid #333; padding-bottom: 6px; margin-top: 28px; }}
  .meta {{ color: #aaa; font-size: 13px; margin-bottom: 18px; }}
  .cards {{ display: grid; grid-template-columns: repeat(auto-fit, minmax(220px, 1fr)); gap: 12px; }}
  .card {{ background: #202020; border: 1px solid #333; border-radius: 8px; padding: 14px; }}
  .card .k {{ color: #999; font-size: 12px; }}
  .card .v {{ font-size: 18px; font-weight: 600; color: #fff; margin-top: 4px; }}
  table {{ width: 100%; border-collapse: collapse; margin-top: 10px; font-size: 13px; background: #1c1c1c; }}
  th, td {{ padding: 7px 10px; border-bottom: 1px solid #2b2b2b; text-align: left; }}
  th {{ background: #252525; color: #60cdff; }}
  tr:hover {{ background: #262626; }}
  .warn {{ color: #ffb74d; font-weight: 600; }}
  .ok {{ color: #58d68d; }}
  code {{ font-family: Consolas, monospace; font-size: 12px; color: #ccc; }}
</style>
</head>
<body>
<h1>TaskMgr Rs v{ver} — System Diagnostic Report</h1>
<div class="meta">Host: <strong>{host}</strong> | OS: {os} | Generated: {human_time}</div>
<div class="cards">
  <div class="card"><div class="k">Processor</div><div class="v">{cpu_brand}</div><div class="k">{cpu_count} logical cores — {cpu_usage:.1}% load</div></div>
  <div class="card"><div class="k">Memory (RAM)</div><div class="v">{used_mem_gb:.2} / {total_mem_gb:.2} GB</div><div class="k">{mem_pct:.1}% in use</div></div>
  <div class="card"><div class="k">Processes</div><div class="v">{proc_total}</div><div class="k">Uptime: {uptime_h}h {uptime_m}m</div></div>
  <div class="card"><div class="k">Network / Startup</div><div class="v">{tcp_cnt} TCP | {start_cnt} Startup</div><div class="k">{ev_cnt} lifecycle events captured</div></div>
</div>
"#,
        ver = crate::updater::APP_VERSION,
        host = html_escape(&host),
        os = html_escape(&os_ver),
        cpu_brand = html_escape(&cpu_brand),
        proc_total = sys.processes().len(),
        tcp_cnt = tcp_conns.len(),
        start_cnt = startup.len(),
        ev_cnt = events.len(),
    );

    // Top 25 processes table
    html.push_str("<h2>Top 25 Processes (by Memory)</h2><table><thead><tr><th>PID</th><th>Name</th><th>CPU %</th><th>Memory (MB)</th><th>Executable Path</th></tr></thead><tbody>");
    for (pid, name, cpu, mem, path) in &procs {
        let mb = *mem as f64 / 1_048_576.0;
        let _ = write!(
            html,
            "<tr><td>{pid}</td><td>{}</td><td>{cpu:.1}%</td><td>{mb:.1} MB</td><td><code>{}</code></td></tr>",
            html_escape(name),
            html_escape(path),
        );
    }
    html.push_str("</tbody></table>");

    // Recent process events
    html.push_str("<h2>Recent Process Lifecycle Events (up to 40)</h2><table><thead><tr><th>Time</th><th>Event</th><th>PID</th><th>Name</th><th>Path / Command Line</th></tr></thead><tbody>");
    for ev in events.iter().take(40) {
        let cls = if ev.suspicious_path { "warn" } else { "ok" };
        let kind = match ev.kind {
            crate::events::EventKind::Started => "STARTED",
            crate::events::EventKind::Exited => "EXITED",
        };
        let detail = if !ev.cmdline.is_empty() {
            &ev.cmdline
        } else {
            &ev.path
        };
        let _ = write!(
            html,
            "<tr><td>{}</td><td class=\"{cls}\">{kind}</td><td>{}</td><td>{}</td><td><code>{}</code></td></tr>",
            html_escape(&ev.timestamp),
            ev.pid,
            html_escape(&ev.name),
            html_escape(detail),
        );
    }
    html.push_str("</tbody></table>");

    // Active TCP connections
    html.push_str("<h2>Active TCP Connections (up to 40)</h2><table><thead><tr><th>Process</th><th>PID</th><th>Local</th><th>Remote</th><th>State</th></tr></thead><tbody>");
    for c in tcp_conns.iter().take(40) {
        let _ = write!(
            html,
            "<tr><td>{}</td><td>{}</td><td><code>{}:{}</code></td><td><code>{}:{}</code></td><td>{}</td></tr>",
            html_escape(&c.proc_name),
            c.pid,
            html_escape(&c.local_addr),
            c.local_port,
            html_escape(&c.remote_addr),
            c.remote_port,
            html_escape(c.state),
        );
    }
    html.push_str("</tbody></table>");

    // Startup items
    html.push_str("<h2>Startup Entries</h2><table><thead><tr><th>Name</th><th>Publisher</th><th>Status</th><th>Scope</th><th>Command</th></tr></thead><tbody>");
    for item in startup.iter().take(60) {
        let st_lbl = if item.enabled { "Enabled" } else { "Disabled" };
        let _ = write!(
            html,
            "<tr><td>{}</td><td>{}</td><td>{st_lbl}</td><td>{}</td><td><code>{}</code></td></tr>",
            html_escape(&item.name),
            html_escape(&item.publisher),
            html_escape(item.scope),
            html_escape(&item.command),
        );
    }
    html.push_str("</tbody></table></body></html>");

    let dir = crate::mesa::get_mesa_dir().join("reports");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let file_path = dir.join(format!("taskmgr_report_{stamp}.html"));
    std::fs::write(&file_path, html).map_err(|e| e.to_string())?;
    Ok(file_path.to_string_lossy().into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_html_escape() {
        assert_eq!(
            html_escape(r#"<script>"a&b"</script>"#),
            "&lt;script&gt;&quot;a&amp;b&quot;&lt;/script&gt;"
        );
    }
}
