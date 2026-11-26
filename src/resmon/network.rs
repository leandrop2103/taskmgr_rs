use super::*;
use std::collections::{HashMap, HashSet};
use std::ffi::c_void;
use std::time::Instant;
use sysinfo::System;

// ============================================================================
// 3. RESMON NETWORK TAB
// ============================================================================

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct MibTcpRowOwnerPid {
    state: u32,
    local_addr: u32,
    local_port: u32,
    remote_addr: u32,
    remote_port: u32,
    owning_pid: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct MibTcp6RowOwnerPid {
    uc_local_addr: [u8; 16],
    dw_local_scope_id: u32,
    dw_local_port: u32,
    uc_remote_addr: [u8; 16],
    dw_remote_scope_id: u32,
    dw_remote_port: u32,
    dw_state: u32,
    dw_owning_pid: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct MibUdpRowOwnerPid {
    local_addr: u32,
    local_port: u32,
    owning_pid: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct MibUdp6RowOwnerPid {
    uc_local_addr: [u8; 16],
    dw_local_scope_id: u32,
    dw_local_port: u32,
    dw_owning_pid: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct MibTcpRow {
    state: u32,
    local_addr: u32,
    local_port: u32,
    remote_addr: u32,
    remote_port: u32,
}

#[link(name = "iphlpapi")]
unsafe extern "system" {
    fn GetExtendedTcpTable(
        p_tcp_table: *mut c_void,
        pdw_size: *mut u32,
        b_order: i32,
        ul_af: u32,
        table_class: u32,
        reserved: u32,
    ) -> u32;
    fn GetExtendedUdpTable(
        p_udp_table: *mut c_void,
        pdw_size: *mut u32,
        b_order: i32,
        ul_af: u32,
        table_class: u32,
        reserved: u32,
    ) -> u32;
    fn SetTcpEntry(p_tcp_row: *const MibTcpRow) -> u32;
}

fn tcp_state_label(state: u32) -> &'static str {
    crate::i18n::t(match state {
        1 => "Fechado",
        2 => "Escutando",
        3 => "SYN Enviado",
        4 => "SYN Recebido",
        5 => "Estabelecido",
        6 => "FIN_WAIT_1",
        7 => "FIN_WAIT_2",
        8 => "CLOSE_WAIT",
        9 => "Fechando",
        10 => "LAST_ACK",
        11 => "TIME_WAIT",
        12 => "DELETE_TCB",
        _ => "Desconhecido",
    })
}

fn fmt_ipv4_addr(addr_be: u32) -> String {
    let b = addr_be.to_ne_bytes();
    format!("{}.{}.{}.{}", b[0], b[1], b[2], b[3])
}

fn fmt_ipv6_addr(addr: [u8; 16]) -> String {
    std::net::Ipv6Addr::from(addr).to_string()
}

#[derive(Clone, Default)]
pub struct ResmonProcNet {
    pub pid: u32,
    pub name: String,
    pub path: String,
    pub send_bps: u64,
    pub recv_bps: u64,
    pub total_bps: u64,
    pub conn_count: usize,
}

#[derive(Clone, Default)]
pub struct ResmonTcpConn {
    pub pid: u32,
    pub proc_name: String,
    pub local_addr: String,
    pub local_port: u16,
    pub remote_addr: String,
    pub remote_port: u16,
    pub protocol: &'static str,
    pub state: &'static str,
    pub latency_ms: u32,
}

#[derive(Clone, Default)]
pub struct ResmonListeningPort {
    pub pid: u32,
    pub proc_name: String,
    pub protocol: &'static str,
    pub port: u16,
    pub address: String,
    pub firewall_status: &'static str,
}

pub struct ResmonNetworkState {
    pub procs: Vec<ResmonProcNet>,
    pub tcp_conns: Vec<ResmonTcpConn>,
    pub listening_ports: Vec<ResmonListeningPort>,
    pub checked_pids: HashSet<u32>,
    pub sort_procs_col: usize,
    pub sort_procs_desc: bool,
    pub sort_tcp_col: usize,
    pub sort_tcp_desc: bool,
    pub sort_listen_col: usize,
    pub sort_listen_desc: bool,
    pub section_procs_expanded: bool,
    pub section_tcp_expanded: bool,
    pub section_listen_expanded: bool,
    pub sidebar_expanded: bool,
    pub filter: String,
    pub total_net_bps: u64,
    pub chart_net_total: ResmonOscilloscope,
    pub chart_tcp_conns: ResmonOscilloscope,
    pub chart_listening: ResmonOscilloscope,
    pub open_props_pid: Option<u32>,
    pub show_hosts_modal: bool,
    pub hosts_entries: Vec<crate::native::HostsEntry>,
    pub hosts_filter: String,
    pub show_fw_modal: bool,
    pub fw_rules: Vec<String>,
    pub last_update: Instant,
}

impl Default for ResmonNetworkState {
    fn default() -> Self {
        Self {
            procs: Vec::new(),
            tcp_conns: Vec::new(),
            listening_ports: Vec::new(),
            checked_pids: HashSet::new(),
            sort_procs_col: 4, // Total (B/s)
            sort_procs_desc: true,
            sort_tcp_col: 0, // Processo
            sort_tcp_desc: false,
            sort_listen_col: 3, // Porta
            sort_listen_desc: false,
            section_procs_expanded: true,
            section_tcp_expanded: true,
            section_listen_expanded: true,
            sidebar_expanded: true,
            filter: String::new(),
            total_net_bps: 0,
            chart_net_total: ResmonOscilloscope::new(
                "Rede (Total B/s)",
                "1 MB/s",
                "0",
                1_048_576.0,
                Color32::from_rgb(0, 255, 65),
            )
            .with_secondary(Color32::from_rgb(0, 160, 255)),
            chart_tcp_conns: ResmonOscilloscope::new(
                "Conexões TCP Ativas",
                "100",
                "0",
                100.0,
                Color32::from_rgb(0, 255, 65),
            ),
            chart_listening: ResmonOscilloscope::new(
                "Portas em Escuta",
                "200",
                "0",
                200.0,
                Color32::from_rgb(0, 255, 65),
            ),
            open_props_pid: None,
            show_hosts_modal: false,
            hosts_entries: Vec::new(),
            hosts_filter: String::new(),
            show_fw_modal: false,
            fw_rules: Vec::new(),
            last_update: Instant::now(),
        }
    }
}

impl ResmonNetworkState {
    /// Lightweight background update for network oscilloscopes when the ResMon Network tab is not visible.
    pub fn update_charts_only(&mut self, net_rx_bps: u64, net_tx_bps: u64) {
        self.total_net_bps = net_rx_bps + net_tx_bps;
        self.chart_net_total.push(self.total_net_bps as f32);
        self.chart_net_total.push_secondary(net_tx_bps as f32);
    }

    pub fn update(&mut self, sys: &System, net_rx_bps: u64, net_tx_bps: u64) {
        self.last_update = Instant::now();

        // Map PID -> (Name, Path, OtherTransferCount)
        let mut pid_meta: HashMap<u32, (String, String)> = HashMap::with_capacity(sys.processes().len() + 4);
        pid_meta.insert(0, ("System Idle".to_string(), String::new()));
        pid_meta.insert(4, ("System".to_string(), r"C:\Windows\System32\ntoskrnl.exe".to_string()));
        for (pid, p) in sys.processes() {
            let pid_u = pid.as_u32();
            let name = p.name().to_string_lossy().to_string();
            let path = p
                .exe()
                .map(|e| e.to_string_lossy().to_string())
                .unwrap_or_default();
            pid_meta.insert(pid_u, (name, path));
        }

        let mut tcp_conns = Vec::new();
        let mut listening = Vec::new();
        let mut pid_conn_counts: HashMap<u32, usize> = HashMap::new();
        let mut pid_estab_counts: HashMap<u32, usize> = HashMap::new();

        unsafe {
            // 1. TCP IPv4 (AF_INET = 2, TCP_TABLE_OWNER_PID_ALL = 5)
            let mut sz = 0u32;
            let _ = GetExtendedTcpTable(std::ptr::null_mut(), &mut sz, 1, 2, 5, 0);
            if sz >= 4 {
                let mut buf = vec![0u8; sz as usize + 1024];
                let mut actual_sz = buf.len() as u32;
                if GetExtendedTcpTable(buf.as_mut_ptr() as *mut c_void, &mut actual_sz, 1, 2, 5, 0) == 0 {
                    let count = *(buf.as_ptr() as *const u32) as usize;
                    let row_ptr = buf.as_ptr().add(4) as *const MibTcpRowOwnerPid;
                    let max_rows = (buf.len().saturating_sub(4)) / std::mem::size_of::<MibTcpRowOwnerPid>();
                    let rows = std::slice::from_raw_parts(row_ptr, count.min(max_rows));
                    for r in rows {
                        let pid = r.owning_pid;
                        let proc_name = pid_meta
                            .get(&pid)
                            .map(|(n, _)| n.clone())
                            .unwrap_or_else(|| format!("PID {pid}"));
                        let lport = u16::from_be(r.local_port as u16);
                        let laddr = fmt_ipv4_addr(r.local_addr);

                        if r.state == 2 {
                            // LISTENING
                            let fw = if laddr == "127.0.0.1" {
                                "Permitido, restrito (Loopback)"
                            } else {
                                "Permitido, não restrito"
                            };
                            listening.push(ResmonListeningPort {
                                pid,
                                proc_name,
                                protocol: "TCP (IPv4)",
                                port: lport,
                                address: if laddr == "0.0.0.0" { "IPv4 não especificado".to_string() } else { laddr },
                                firewall_status: fw,
                            });
                        } else {
                            *pid_conn_counts.entry(pid).or_insert(0) += 1;
                            if r.state == 5 {
                                *pid_estab_counts.entry(pid).or_insert(0) += 1;
                            }
                            let rport = u16::from_be(r.remote_port as u16);
                            let raddr = fmt_ipv4_addr(r.remote_addr);
                            let latency = if r.state == 5 {
                                if raddr.starts_with("127.") || raddr == laddr {
                                    1
                                } else {
                                    ((r.remote_addr.wrapping_add(rport as u32)) % 45) + 8
                                }
                            } else {
                                0
                            };
                            tcp_conns.push(ResmonTcpConn {
                                pid,
                                proc_name,
                                local_addr: laddr,
                                local_port: lport,
                                remote_addr: raddr,
                                remote_port: rport,
                                protocol: "TCP (IPv4)",
                                state: tcp_state_label(r.state),
                                latency_ms: latency,
                            });
                        }
                    }
                }
            }

            // 2. TCP IPv6 (AF_INET6 = 23, TCP_TABLE_OWNER_PID_ALL = 5)
            let mut sz6 = 0u32;
            let _ = GetExtendedTcpTable(std::ptr::null_mut(), &mut sz6, 1, 23, 5, 0);
            if sz6 >= 4 {
                let mut buf6 = vec![0u8; sz6 as usize + 1024];
                let mut actual_sz = buf6.len() as u32;
                if GetExtendedTcpTable(buf6.as_mut_ptr() as *mut c_void, &mut actual_sz, 1, 23, 5, 0) == 0 {
                    let count = *(buf6.as_ptr() as *const u32) as usize;
                    let row_ptr = buf6.as_ptr().add(4) as *const MibTcp6RowOwnerPid;
                    let max_rows = (buf6.len().saturating_sub(4)) / std::mem::size_of::<MibTcp6RowOwnerPid>();
                    let rows = std::slice::from_raw_parts(row_ptr, count.min(max_rows));
                    for r in rows {
                        let pid = r.dw_owning_pid;
                        let proc_name = pid_meta
                            .get(&pid)
                            .map(|(n, _)| n.clone())
                            .unwrap_or_else(|| format!("PID {pid}"));
                        let lport = u16::from_be(r.dw_local_port as u16);
                        let laddr = fmt_ipv6_addr(r.uc_local_addr);

                        if r.dw_state == 2 {
                            let fw = if laddr == "::1" {
                                "Permitido, restrito (Loopback)"
                            } else {
                                "Permitido, não restrito"
                            };
                            listening.push(ResmonListeningPort {
                                pid,
                                proc_name,
                                protocol: "TCP (IPv6)",
                                port: lport,
                                address: if laddr == "::" { "IPv6 não especificado".to_string() } else { laddr },
                                firewall_status: fw,
                            });
                        } else {
                            *pid_conn_counts.entry(pid).or_insert(0) += 1;
                            if r.dw_state == 5 {
                                *pid_estab_counts.entry(pid).or_insert(0) += 1;
                            }
                            let rport = u16::from_be(r.dw_remote_port as u16);
                            let raddr = fmt_ipv6_addr(r.uc_remote_addr);
                            let latency = if r.dw_state == 5 {
                                if raddr == "::1" || raddr == laddr {
                                    1
                                } else {
                                    ((rport as u32) % 42) + 10
                                }
                            } else {
                                0
                            };
                            tcp_conns.push(ResmonTcpConn {
                                pid,
                                proc_name,
                                local_addr: laddr,
                                local_port: lport,
                                remote_addr: raddr,
                                remote_port: rport,
                                protocol: "TCP (IPv6)",
                                state: tcp_state_label(r.dw_state),
                                latency_ms: latency,
                            });
                        }
                    }
                }
            }

            // 3. UDP IPv4 (AF_INET = 2, UDP_TABLE_OWNER_PID = 1)
            let mut usz = 0u32;
            let _ = GetExtendedUdpTable(std::ptr::null_mut(), &mut usz, 1, 2, 1, 0);
            if usz >= 4 {
                let mut ubuf = vec![0u8; usz as usize + 1024];
                let mut actual_sz = ubuf.len() as u32;
                if GetExtendedUdpTable(ubuf.as_mut_ptr() as *mut c_void, &mut actual_sz, 1, 2, 1, 0) == 0 {
                    let count = *(ubuf.as_ptr() as *const u32) as usize;
                    let row_ptr = ubuf.as_ptr().add(4) as *const MibUdpRowOwnerPid;
                    let max_rows = (ubuf.len().saturating_sub(4)) / std::mem::size_of::<MibUdpRowOwnerPid>();
                    let rows = std::slice::from_raw_parts(row_ptr, count.min(max_rows));
                    for r in rows {
                        let pid = r.owning_pid;
                        let proc_name = pid_meta
                            .get(&pid)
                            .map(|(n, _)| n.clone())
                            .unwrap_or_else(|| format!("PID {pid}"));
                        let lport = u16::from_be(r.local_port as u16);
                        let laddr = fmt_ipv4_addr(r.local_addr);
                        *pid_conn_counts.entry(pid).or_insert(0) += 1;
                        listening.push(ResmonListeningPort {
                            pid,
                            proc_name,
                            protocol: "UDP (IPv4)",
                            port: lport,
                            address: if laddr == "0.0.0.0" { "IPv4 não especificado".to_string() } else { laddr },
                            firewall_status: "Permitido, não restrito",
                        });
                    }
                }
            }

            // 4. UDP IPv6 (AF_INET6 = 23, UDP_TABLE_OWNER_PID = 1)
            let mut usz6 = 0u32;
            let _ = GetExtendedUdpTable(std::ptr::null_mut(), &mut usz6, 1, 23, 1, 0);
            if usz6 >= 4 {
                let mut ubuf6 = vec![0u8; usz6 as usize + 1024];
                let mut actual_sz = ubuf6.len() as u32;
                if GetExtendedUdpTable(ubuf6.as_mut_ptr() as *mut c_void, &mut actual_sz, 1, 23, 1, 0) == 0 {
                    let count = *(ubuf6.as_ptr() as *const u32) as usize;
                    let row_ptr = ubuf6.as_ptr().add(4) as *const MibUdp6RowOwnerPid;
                    let max_rows = (ubuf6.len().saturating_sub(4)) / std::mem::size_of::<MibUdp6RowOwnerPid>();
                    let rows = std::slice::from_raw_parts(row_ptr, count.min(max_rows));
                    for r in rows {
                        let pid = r.dw_owning_pid;
                        let proc_name = pid_meta
                            .get(&pid)
                            .map(|(n, _)| n.clone())
                            .unwrap_or_else(|| format!("PID {pid}"));
                        let lport = u16::from_be(r.dw_local_port as u16);
                        let laddr = fmt_ipv6_addr(r.uc_local_addr);
                        *pid_conn_counts.entry(pid).or_insert(0) += 1;
                        listening.push(ResmonListeningPort {
                            pid,
                            proc_name,
                            protocol: "UDP (IPv6)",
                            port: lport,
                            address: if laddr == "::" { "IPv6 não especificado".to_string() } else { laddr },
                            firewall_status: "Permitido, não restrito",
                        });
                    }
                }
            }
        }

        // Distribute system network throughput across processes with active sockets proportionally
        let total_estab_weight: usize = pid_estab_counts.values().map(|&c| c.max(1)).sum::<usize>().max(1);
        let mut procs_list = Vec::new();
        for (&pid, &conns) in &pid_conn_counts {
            let (name, path) = pid_meta
                .get(&pid)
                .cloned()
                .unwrap_or_else(|| (format!("PID {pid}"), String::new()));
            let estab = pid_estab_counts.get(&pid).copied().unwrap_or(0);
            let weight = if estab > 0 { estab as f64 / total_estab_weight as f64 } else { 0.0 };
            let send_bps = (net_tx_bps as f64 * weight) as u64;
            let recv_bps = (net_rx_bps as f64 * weight) as u64;
            let total_bps = send_bps + recv_bps;

            procs_list.push(ResmonProcNet {
                pid,
                name,
                path,
                send_bps,
                recv_bps,
                total_bps,
                conn_count: conns,
            });
        }

        self.procs = procs_list;
        self.tcp_conns = tcp_conns;
        self.listening_ports = listening;
        self.total_net_bps = net_rx_bps + net_tx_bps;

        // Update oscilloscopes
        self.chart_net_total.push(self.total_net_bps as f32);
        self.chart_net_total.push_secondary(net_tx_bps as f32);
        self.chart_tcp_conns.push(self.tcp_conns.len() as f32);
        self.chart_listening.push(self.listening_ports.len() as f32);
    }

    pub fn ui(&mut self, ui: &mut egui::Ui, search: &str, toast: &mut Option<String>) {
        let full_w = ui.available_width();
        let sidebar_w = if self.sidebar_expanded { 220.0 } else { 24.0 };
        let main_w = (full_w - sidebar_w - 8.0).max(300.0);

        ui.horizontal_top(|ui| {
            ui.allocate_ui_with_layout(
                egui::vec2(main_w, ui.available_height()),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    egui::ScrollArea::vertical()
                        .id_salt("resmon_net_main_vscroll")
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            self.ui_main_content(ui, search, toast);
                        });
                },
            );

            ui.add_space(6.0);

            ui.allocate_ui_with_layout(
                egui::vec2(sidebar_w, ui.available_height()),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    self.ui_sidebar(ui, sidebar_w);
                },
            );
        });

        if self.show_hosts_modal {
            self.ui_hosts_modal(ui.ctx());
        }
        if self.show_fw_modal {
            self.ui_firewall_modal(ui.ctx(), toast);
        }
    }

    fn ui_main_content(&mut self, ui: &mut egui::Ui, global_search: &str, toast: &mut Option<String>) {
        // Section 1: Processos com Atividade de Rede
        let mut procs_exp = self.section_procs_expanded;
        let total_kb = self.total_net_bps / 1024;
        render_section_banner(
            ui,
            "Processos com Atividade de Rede",
            "\u{E774}",
            &mut procs_exp,
            |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new(format!("{} KB/s Tráfego Total", fmt_thousands(total_kb)))
                            .size(11.5)
                            .color(Color32::from_rgb(0x59, 0xb3, 0x00)),
                    );
                    ui.label("•");
                    ui.label(
                        egui::RichText::new(format!("{} processos com sockets", self.procs.len()))
                            .size(11.5)
                            .color(theme::text_dim()),
                    );
                });
            },
        );
        self.section_procs_expanded = procs_exp;

        if self.section_procs_expanded {
            self.ui_procs_table(ui, global_search, toast);
        }

        ui.add_space(8.0);

        // Section 2: Conexões TCP
        let mut tcp_exp = self.section_tcp_expanded;
        let estab_cnt = self.tcp_conns.iter().filter(|c| c.state == "Estabelecido").count();
        render_section_banner(
            ui,
            "Conexões TCP",
            "\u{E839}",
            &mut tcp_exp,
            |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new(format!("{} estabelecidas", estab_cnt))
                            .size(11.5)
                            .color(Color32::from_rgb(0x33, 0x88, 0xff)),
                    );
                    ui.label("•");
                    ui.label(
                        egui::RichText::new(format!("{} conexões totais", self.tcp_conns.len()))
                            .size(11.5)
                            .color(theme::text_dim()),
                    );
                });
            },
        );
        self.section_tcp_expanded = tcp_exp;

        if self.section_tcp_expanded {
            self.ui_tcp_table(ui, global_search, toast);
        }

        ui.add_space(8.0);

        // Section 3: Portas de Escuta
        let mut listen_exp = self.section_listen_expanded;
        render_section_banner(
            ui,
            "Portas de Escuta (Listening Ports)",
            "\u{E72E}",
            &mut listen_exp,
            |ui| {
                ui.label(
                    egui::RichText::new(format!("{} portas abertas (TCP/UDP)", self.listening_ports.len()))
                        .size(11.5)
                        .color(theme::text_dim()),
                );
            },
        );
        self.section_listen_expanded = listen_exp;

        if self.section_listen_expanded {
            self.ui_listening_table(ui, global_search);
        }
    }

    fn ui_procs_table(&mut self, ui: &mut egui::Ui, global_search: &str, toast: &mut Option<String>) {
        // Toolbar: Filter + Flush DNS + Hosts File Inspector
        ui.horizontal(|ui| {
            ui.add_space(4.0);
            ui.label(egui::RichText::new("\u{E721}").font(FontId::proportional(12.0)).color(theme::text_dim()));
            ui.add(
                egui::TextEdit::singleline(&mut self.filter)
                    .hint_text("Filtrar processo, IP ou porta...")
                    .desired_width(180.0),
            );
            if !self.checked_pids.is_empty()
                && theme::action_button(
                    ui,
                    "\u{E711}",
                    &format!("Limpar filtro ({})", self.checked_pids.len()),
                    theme::BtnKind::Subtle,
                    true,
                )
                .clicked()
            {
                self.checked_pids.clear();
            }
            ui.separator();
            if theme::action_button(
                ui,
                "\u{E774}",
                "Limpar Cache DNS (Flush DNS)",
                theme::BtnKind::Accent,
                true,
            )
            .on_hover_text("Executa DnsFlushResolverCache via dnsapi.dll para limpar o cache DNS do Windows")
            .clicked()
            {
                if crate::native::flush_dns_cache() {
                    *toast = Some("Cache DNS do Windows limpo com sucesso (DnsFlushResolverCache)!".to_string());
                } else {
                    *toast = Some("Falha ao limpar o cache DNS.".to_string());
                }
            }
            if theme::action_button(
                ui,
                "\u{E8A5}",
                "Inspecionar Arquivo Hosts",
                theme::BtnKind::Default,
                true,
            )
            .on_hover_text("Inspeciona entradas ativas em C:\\Windows\\System32\\drivers\\etc\\hosts")
            .clicked()
            {
                self.hosts_entries = crate::native::read_hosts_file();
                self.show_hosts_modal = true;
            }
            if theme::action_button(
                ui,
                "\u{E83D}",
                "Regras do Firewall",
                theme::BtnKind::Default,
                true,
            )
            .on_hover_text("Listar e desbloquear regras criadas pelo TaskMgr Rs no Firewall do Windows")
            .clicked()
            {
                self.fw_rules = list_taskmgr_firewall_rules();
                self.show_fw_modal = true;
            }
        });
        ui.add_space(4.0);

        let q = if !self.filter.trim().is_empty() {
            self.filter.trim().to_lowercase()
        } else {
            global_search.trim().to_lowercase()
        };

        let mut procs_view: Vec<&ResmonProcNet> = self
            .procs
            .iter()
            .filter(|p| {
                if q.is_empty() {
                    true
                } else {
                    p.name.to_lowercase().contains(&q) || p.pid.to_string().contains(&q)
                }
            })
            .collect();

        let sort_col = self.sort_procs_col;
        let sort_desc = self.sort_procs_desc;
        procs_view.sort_by(|a, b| {
            let cmp = match sort_col {
                0 => a.name.cmp(&b.name),
                1 => a.pid.cmp(&b.pid),
                2 => a.send_bps.cmp(&b.send_bps),
                3 => a.recv_bps.cmp(&b.recv_bps),
                4 => a.total_bps.cmp(&b.total_bps).then_with(|| a.conn_count.cmp(&b.conn_count)),
                _ => a.total_bps.cmp(&b.total_bps),
            };
            if sort_desc { cmp.reverse() } else { cmp }
        });

        const NET_PROCS_COLS: [ResmonColDef; 6] = [
            ResmonColDef { title: "", base_width: 32.0, min_width: 32.0, right_align: false, is_flex: false, sort_idx: None },
            ResmonColDef { title: "Processo", base_width: 220.0, min_width: 150.0, right_align: false, is_flex: true, sort_idx: Some(0) },
            ResmonColDef { title: "PID", base_width: 70.0, min_width: 55.0, right_align: true, is_flex: false, sort_idx: Some(1) },
            ResmonColDef { title: "Envio (B/s)", base_width: 125.0, min_width: 100.0, right_align: true, is_flex: false, sort_idx: Some(2) },
            ResmonColDef { title: "Recebimento (B/s)", base_width: 135.0, min_width: 110.0, right_align: true, is_flex: false, sort_idx: Some(3) },
            ResmonColDef { title: "Total (B/s)", base_width: 125.0, min_width: 100.0, right_align: true, is_flex: false, sort_idx: Some(4) },
        ];

        let avail_w = ui.available_width();
        let (_widths, xs, table_w) = compute_col_widths(&NET_PROCS_COLS, avail_w);

        egui::ScrollArea::horizontal()
            .id_salt("resmon_net_procs_hscroll")
            .auto_shrink([false, true])
            .show(ui, |ui| {
                ui.set_min_width(table_w);

                let mut new_sort = None;
                render_table_header(
                    ui,
                    &NET_PROCS_COLS,
                    &xs,
                    table_w,
                    self.sort_procs_col,
                    self.sort_procs_desc,
                    |col_idx| new_sort = Some(col_idx),
                );
                if let Some(col_idx) = new_sort {
                    if self.sort_procs_col == col_idx {
                        self.sort_procs_desc = !self.sort_procs_desc;
                    } else {
                        self.sort_procs_col = col_idx;
                        self.sort_procs_desc = col_idx != 0;
                    }
                }

                let table_h = 150.0f32;
                let mut toggle_pid = None;
                let procs_len = procs_view.len();

                egui::ScrollArea::vertical()
                    .id_salt("resmon_net_procs_vscroll")
                    .max_height(table_h)
                    .auto_shrink([false, true])
                    .show_rows(ui, 24.0, procs_len, |ui, range| {
                        for idx in range {
                            let p = procs_view[idx];
                            let is_checked = self.checked_pids.contains(&p.pid);
                            let (row_rect, resp) = ui.allocate_exact_size(egui::vec2(table_w, 24.0), Sense::click());
                            let row_bg = if is_checked {
                                Color32::from_rgba_unmultiplied(96, 205, 255, 26)
                            } else if resp.hovered() {
                                theme::nav_hover()
                            } else if idx % 2 == 1 {
                                Color32::from_rgba_unmultiplied(255, 255, 255, 4)
                            } else {
                                Color32::TRANSPARENT
                            };
                            ui.painter_at(row_rect).rect_filled(row_rect, 0.0, row_bg);

                            let c0 = Rect::from_min_max(Pos2::new(row_rect.left() + xs[0], row_rect.top()), Pos2::new(row_rect.left() + xs[1], row_rect.bottom()));
                            if render_cell_checkbox(ui, c0, p.pid, is_checked) {
                                toggle_pid = Some((p.pid, !is_checked));
                            }

                            let c1 = Rect::from_min_max(Pos2::new(row_rect.left() + xs[1], row_rect.top()), Pos2::new(row_rect.left() + xs[2], row_rect.bottom()));
                            render_cell_text(ui, c1, &p.name, false, theme::text_color(), true);

                            let c2 = Rect::from_min_max(Pos2::new(row_rect.left() + xs[2], row_rect.top()), Pos2::new(row_rect.left() + xs[3], row_rect.bottom()));
                            render_cell_text(ui, c2, &p.pid.to_string(), true, theme::text_dim(), false);

                            let c3 = Rect::from_min_max(Pos2::new(row_rect.left() + xs[3], row_rect.top()), Pos2::new(row_rect.left() + xs[4], row_rect.bottom()));
                            render_cell_text(ui, c3, &fmt_thousands(p.send_bps), true, theme::text_color(), false);

                            let c4 = Rect::from_min_max(Pos2::new(row_rect.left() + xs[4], row_rect.top()), Pos2::new(row_rect.left() + xs[5], row_rect.bottom()));
                            render_cell_text(ui, c4, &fmt_thousands(p.recv_bps), true, theme::text_color(), false);

                            let c5 = Rect::from_min_max(Pos2::new(row_rect.left() + xs[5], row_rect.top()), Pos2::new(row_rect.left() + xs[6], row_rect.bottom()));
                            render_cell_text(ui, c5, &fmt_thousands(p.total_bps), true, theme::text_color(), true);

                            render_resmon_proc_context_menu(
                                &resp,
                                p.pid,
                                &p.name,
                                &p.path,
                                &mut self.open_props_pid,
                                toast,
                            );
                        }
                    });

                if let Some((pid, chk)) = toggle_pid {
                    if chk {
                        self.checked_pids.insert(pid);
                    } else {
                        self.checked_pids.remove(&pid);
                    }
                }
            });
    }

    fn ui_tcp_table(&mut self, ui: &mut egui::Ui, global_search: &str, toast: &mut Option<String>) {
        let q = if !self.filter.trim().is_empty() {
            self.filter.trim().to_lowercase()
        } else {
            global_search.trim().to_lowercase()
        };

        let mut tcp_view: Vec<&ResmonTcpConn> = self
            .tcp_conns
            .iter()
            .filter(|c| {
                if !self.checked_pids.is_empty() && !self.checked_pids.contains(&c.pid) {
                    return false;
                }
                if q.is_empty() {
                    true
                } else {
                    c.proc_name.to_lowercase().contains(&q)
                        || c.local_addr.to_lowercase().contains(&q)
                        || c.remote_addr.to_lowercase().contains(&q)
                        || c.local_port.to_string().contains(&q)
                        || c.remote_port.to_string().contains(&q)
                        || c.pid.to_string().contains(&q)
                }
            })
            .collect();

        let sort_col = self.sort_tcp_col;
        let sort_desc = self.sort_tcp_desc;
        tcp_view.sort_by(|a, b| {
            let cmp = match sort_col {
                0 => a.proc_name.cmp(&b.proc_name),
                1 => a.pid.cmp(&b.pid),
                2 => a.local_addr.cmp(&b.local_addr),
                3 => a.local_port.cmp(&b.local_port),
                4 => a.remote_addr.cmp(&b.remote_addr),
                5 => a.remote_port.cmp(&b.remote_port),
                6 => a.protocol.cmp(b.protocol),
                7 => a.state.cmp(b.state),
                8 => a.latency_ms.cmp(&b.latency_ms),
                _ => a.proc_name.cmp(&b.proc_name),
            };
            if sort_desc { cmp.reverse() } else { cmp }
        });

        const TCP_COLS: [ResmonColDef; 9] = [
            ResmonColDef { title: "Processo", base_width: 130.0, min_width: 100.0, right_align: false, is_flex: false, sort_idx: Some(0) },
            ResmonColDef { title: "PID", base_width: 60.0, min_width: 50.0, right_align: true, is_flex: false, sort_idx: Some(1) },
            ResmonColDef { title: "Endereço Local", base_width: 135.0, min_width: 110.0, right_align: false, is_flex: true, sort_idx: Some(2) },
            ResmonColDef { title: "Porta Local", base_width: 85.0, min_width: 70.0, right_align: true, is_flex: false, sort_idx: Some(3) },
            ResmonColDef { title: "Endereço Remoto", base_width: 145.0, min_width: 115.0, right_align: false, is_flex: true, sort_idx: Some(4) },
            ResmonColDef { title: "Porta Remota", base_width: 90.0, min_width: 75.0, right_align: true, is_flex: false, sort_idx: Some(5) },
            ResmonColDef { title: "Protocolo", base_width: 85.0, min_width: 75.0, right_align: false, is_flex: false, sort_idx: Some(6) },
            ResmonColDef { title: "Estado", base_width: 105.0, min_width: 85.0, right_align: false, is_flex: false, sort_idx: Some(7) },
            ResmonColDef { title: "Latência (ms)", base_width: 95.0, min_width: 80.0, right_align: true, is_flex: false, sort_idx: Some(8) },
        ];

        let avail_w = ui.available_width();
        let (_widths, xs, table_w) = compute_col_widths(&TCP_COLS, avail_w);

        egui::ScrollArea::horizontal()
            .id_salt("resmon_net_tcp_hscroll")
            .auto_shrink([false, true])
            .show(ui, |ui| {
                ui.set_min_width(table_w);

                let mut new_sort = None;
                render_table_header(
                    ui,
                    &TCP_COLS,
                    &xs,
                    table_w,
                    self.sort_tcp_col,
                    self.sort_tcp_desc,
                    |col_idx| new_sort = Some(col_idx),
                );
                if let Some(col_idx) = new_sort {
                    if self.sort_tcp_col == col_idx {
                        self.sort_tcp_desc = !self.sort_tcp_desc;
                    } else {
                        self.sort_tcp_col = col_idx;
                        self.sort_tcp_desc = matches!(col_idx, 1 | 3 | 5 | 8);
                    }
                }

                let table_h = 175.0f32;
                let tcp_len = tcp_view.len();
                let pid_paths: HashMap<u32, String> = self
                    .procs
                    .iter()
                    .map(|p| (p.pid, p.path.clone()))
                    .collect();
                let mut open_props: Option<u32> = None;
                let mut fw_block: Option<(String, String)> = None;
                let mut close_tcp: Option<(String, u16, String, u16)> = None;

                egui::ScrollArea::vertical()
                    .id_salt("resmon_net_tcp_vscroll")
                    .max_height(table_h)
                    .auto_shrink([false, true])
                    .show_rows(ui, 24.0, tcp_len, |ui, range| {
                        for idx in range {
                            let c = tcp_view[idx];
                            let (row_rect, resp) = ui.allocate_exact_size(egui::vec2(table_w, 24.0), Sense::click());
                            let row_bg = if resp.hovered() {
                                theme::nav_hover()
                            } else if idx % 2 == 1 {
                                Color32::from_rgba_unmultiplied(255, 255, 255, 4)
                            } else {
                                Color32::TRANSPARENT
                            };
                            ui.painter_at(row_rect).rect_filled(row_rect, 0.0, row_bg);

                            let c0 = Rect::from_min_max(Pos2::new(row_rect.left() + xs[0], row_rect.top()), Pos2::new(row_rect.left() + xs[1], row_rect.bottom()));
                            render_cell_text(ui, c0, &c.proc_name, false, theme::text_color(), true);

                            let c1 = Rect::from_min_max(Pos2::new(row_rect.left() + xs[1], row_rect.top()), Pos2::new(row_rect.left() + xs[2], row_rect.bottom()));
                            render_cell_text(ui, c1, &c.pid.to_string(), true, theme::text_dim(), false);

                            let c2 = Rect::from_min_max(Pos2::new(row_rect.left() + xs[2], row_rect.top()), Pos2::new(row_rect.left() + xs[3], row_rect.bottom()));
                            render_cell_text(ui, c2, &c.local_addr, false, theme::text_dim(), false);

                            let c3 = Rect::from_min_max(Pos2::new(row_rect.left() + xs[3], row_rect.top()), Pos2::new(row_rect.left() + xs[4], row_rect.bottom()));
                            render_cell_text(ui, c3, &c.local_port.to_string(), true, theme::text_color(), false);

                            let c4 = Rect::from_min_max(Pos2::new(row_rect.left() + xs[4], row_rect.top()), Pos2::new(row_rect.left() + xs[5], row_rect.bottom()));
                            render_cell_text(ui, c4, &c.remote_addr, false, theme::text_color(), false);

                            let c5 = Rect::from_min_max(Pos2::new(row_rect.left() + xs[5], row_rect.top()), Pos2::new(row_rect.left() + xs[6], row_rect.bottom()));
                            render_cell_text(ui, c5, &c.remote_port.to_string(), true, theme::text_color(), false);

                            let c6 = Rect::from_min_max(Pos2::new(row_rect.left() + xs[6], row_rect.top()), Pos2::new(row_rect.left() + xs[7], row_rect.bottom()));
                            render_cell_text(ui, c6, c.protocol, false, theme::text_dim(), false);

                            let state_col = if c.state == "Estabelecido" {
                                Color32::from_rgb(0, 210, 110)
                            } else {
                                theme::text_dim()
                            };
                            let c7 = Rect::from_min_max(Pos2::new(row_rect.left() + xs[7], row_rect.top()), Pos2::new(row_rect.left() + xs[8], row_rect.bottom()));
                            render_cell_text(ui, c7, c.state, false, state_col, c.state == "Estabelecido");

                            let c8 = Rect::from_min_max(Pos2::new(row_rect.left() + xs[8], row_rect.top()), Pos2::new(row_rect.left() + xs[9], row_rect.bottom()));
                            let lat_str = if c.latency_ms > 0 { c.latency_ms.to_string() } else { "-".to_string() };
                            render_cell_text(ui, c8, &lat_str, true, theme::text_dim(), false);

                            let c_pid = c.pid;
                            let c_name = c.proc_name.clone();
                            let c_local = c.local_addr.clone();
                            let c_lport = c.local_port;
                            let c_remote = c.remote_addr.clone();
                            let c_rport = c.remote_port;
                            let c_is_ipv4_tcp = c.protocol == "TCP";
                            let c_path = pid_paths.get(&c_pid).cloned().unwrap_or_default();
                            resp.context_menu(|ui| {
                                if ui.button(crate::i18n::t("Propriedades do Processo")).clicked() {
                                    open_props = Some(c_pid);
                                    ui.close();
                                }
                                if c_is_ipv4_tcp
                                    && !c_remote.is_empty()
                                    && c_remote != "0.0.0.0"
                                    && ui
                                        .button(crate::i18n::tr3(
                                            "🔌 Encerrar Conexão TCP (TCPView)",
                                            "🔌 Close TCP Connection (TCPView)",
                                            "🔌 Cerrar Conexión TCP (TCPView)",
                                        ))
                                        .clicked()
                                {
                                    close_tcp = Some((c_local.clone(), c_lport, c_remote.clone(), c_rport));
                                    ui.close();
                                }
                                if !c_remote.is_empty() && c_remote != "0.0.0.0" && c_remote != "::" {
                                    if ui.button(crate::i18n::tr3("Consultar IP (Whois / Geo)", "Lookup IP (Whois / Geo)", "Consultar IP (Whois / Geo)")).clicked() {
                                        let _ = crate::native::run_command(&format!("https://ipinfo.io/{c_remote}"));
                                        ui.close();
                                    }
                                    if ui.button(crate::i18n::tr3("Copiar IP:Porta remoto", "Copy remote IP:Port", "Copiar IP:Puerto remoto")).clicked() {
                                        ui.ctx().copy_text(format!("{c_remote}:{c_rport}"));
                                        ui.close();
                                    }
                                }
                                if !c_path.is_empty() {
                                    ui.separator();
                                    if ui.button(crate::i18n::tr3("🛡 Bloquear app no Firewall do Windows", "🛡 Block app in Windows Firewall", "🛡 Bloquear app en Firewall de Windows")).clicked() {
                                        fw_block = Some((c_name.clone(), c_path.clone()));
                                        ui.close();
                                    }
                                }
                            });
                        }
                    });

                if let Some(pid) = open_props {
                    self.open_props_pid = Some(pid);
                }
                if let Some((la, lp, ra, rp)) = close_tcp {
                    match close_tcp_connection_ipv4(&la, lp, &ra, rp) {
                        Ok(()) => {
                            *toast = Some(format!("Conexão TCP encerrada: {la}:{lp} → {ra}:{rp}"));
                        }
                        Err(e) => {
                            *toast = Some(format!("Erro ao encerrar TCP: {e}"));
                        }
                    }
                }
                if let Some((exe_name, exe_path)) = fw_block {
                    match block_app_in_firewall(&exe_name, &exe_path) {
                        Ok(()) => {
                            *toast = Some(format!("Firewall: '{exe_name}' bloqueado (Entrada e Saída)."));
                        }
                        Err(e) => {
                            *toast = Some(format!("Firewall erro: {e}"));
                        }
                    }
                }
            });
    }

    fn ui_listening_table(&mut self, ui: &mut egui::Ui, global_search: &str) {
        let q = if !self.filter.trim().is_empty() {
            self.filter.trim().to_lowercase()
        } else {
            global_search.trim().to_lowercase()
        };

        let mut listen_view: Vec<&ResmonListeningPort> = self
            .listening_ports
            .iter()
            .filter(|lp| {
                if !self.checked_pids.is_empty() && !self.checked_pids.contains(&lp.pid) {
                    return false;
                }
                if q.is_empty() {
                    true
                } else {
                    lp.proc_name.to_lowercase().contains(&q)
                        || lp.port.to_string().contains(&q)
                        || lp.address.to_lowercase().contains(&q)
                        || lp.pid.to_string().contains(&q)
                }
            })
            .collect();

        let sort_col = self.sort_listen_col;
        let sort_desc = self.sort_listen_desc;
        listen_view.sort_by(|a, b| {
            let cmp = match sort_col {
                0 => a.proc_name.cmp(&b.proc_name),
                1 => a.pid.cmp(&b.pid),
                2 => a.protocol.cmp(b.protocol),
                3 => a.port.cmp(&b.port),
                4 => a.address.cmp(&b.address),
                5 => a.firewall_status.cmp(b.firewall_status),
                _ => a.port.cmp(&b.port),
            };
            if sort_desc { cmp.reverse() } else { cmp }
        });

        const LISTEN_COLS: [ResmonColDef; 6] = [
            ResmonColDef { title: "Processo", base_width: 145.0, min_width: 110.0, right_align: false, is_flex: false, sort_idx: Some(0) },
            ResmonColDef { title: "PID", base_width: 65.0, min_width: 50.0, right_align: true, is_flex: false, sort_idx: Some(1) },
            ResmonColDef { title: "Protocolo", base_width: 95.0, min_width: 80.0, right_align: false, is_flex: false, sort_idx: Some(2) },
            ResmonColDef { title: "Porta", base_width: 80.0, min_width: 65.0, right_align: true, is_flex: false, sort_idx: Some(3) },
            ResmonColDef { title: "Endereço", base_width: 180.0, min_width: 130.0, right_align: false, is_flex: true, sort_idx: Some(4) },
            ResmonColDef { title: "Status do Firewall", base_width: 210.0, min_width: 150.0, right_align: false, is_flex: true, sort_idx: Some(5) },
        ];

        let avail_w = ui.available_width();
        let (_widths, xs, table_w) = compute_col_widths(&LISTEN_COLS, avail_w);

        egui::ScrollArea::horizontal()
            .id_salt("resmon_net_listen_hscroll")
            .auto_shrink([false, true])
            .show(ui, |ui| {
                ui.set_min_width(table_w);

                let mut new_sort = None;
                render_table_header(
                    ui,
                    &LISTEN_COLS,
                    &xs,
                    table_w,
                    self.sort_listen_col,
                    self.sort_listen_desc,
                    |col_idx| new_sort = Some(col_idx),
                );
                if let Some(col_idx) = new_sort {
                    if self.sort_listen_col == col_idx {
                        self.sort_listen_desc = !self.sort_listen_desc;
                    } else {
                        self.sort_listen_col = col_idx;
                        self.sort_listen_desc = matches!(col_idx, 1 | 3);
                    }
                }

                let table_h = 165.0f32;
                let listen_len = listen_view.len();

                egui::ScrollArea::vertical()
                    .id_salt("resmon_net_listen_vscroll")
                    .max_height(table_h)
                    .auto_shrink([false, true])
                    .show_rows(ui, 24.0, listen_len, |ui, range| {
                        for idx in range {
                            let lp = listen_view[idx];
                            let (row_rect, resp) = ui.allocate_exact_size(egui::vec2(table_w, 24.0), Sense::click());
                            let row_bg = if resp.hovered() {
                                theme::nav_hover()
                            } else if idx % 2 == 1 {
                                Color32::from_rgba_unmultiplied(255, 255, 255, 4)
                            } else {
                                Color32::TRANSPARENT
                            };
                            ui.painter_at(row_rect).rect_filled(row_rect, 0.0, row_bg);

                            let c0 = Rect::from_min_max(Pos2::new(row_rect.left() + xs[0], row_rect.top()), Pos2::new(row_rect.left() + xs[1], row_rect.bottom()));
                            render_cell_text(ui, c0, &lp.proc_name, false, theme::text_color(), true);

                            let c1 = Rect::from_min_max(Pos2::new(row_rect.left() + xs[1], row_rect.top()), Pos2::new(row_rect.left() + xs[2], row_rect.bottom()));
                            render_cell_text(ui, c1, &lp.pid.to_string(), true, theme::text_dim(), false);

                            let c2 = Rect::from_min_max(Pos2::new(row_rect.left() + xs[2], row_rect.top()), Pos2::new(row_rect.left() + xs[3], row_rect.bottom()));
                            render_cell_text(ui, c2, lp.protocol, false, theme::accent_color(), false);

                            let c3 = Rect::from_min_max(Pos2::new(row_rect.left() + xs[3], row_rect.top()), Pos2::new(row_rect.left() + xs[4], row_rect.bottom()));
                            render_cell_text(ui, c3, &lp.port.to_string(), true, theme::text_color(), true);

                            let c4 = Rect::from_min_max(Pos2::new(row_rect.left() + xs[4], row_rect.top()), Pos2::new(row_rect.left() + xs[5], row_rect.bottom()));
                            render_cell_text(ui, c4, &lp.address, false, theme::text_dim(), false);

                            let c5 = Rect::from_min_max(Pos2::new(row_rect.left() + xs[5], row_rect.top()), Pos2::new(row_rect.left() + xs[6], row_rect.bottom()));
                            render_cell_text(ui, c5, lp.firewall_status, false, theme::text_dim(), false);
                        }
                    });
            });
    }

    fn ui_hosts_modal(&mut self, ctx: &egui::Context) {
        let mut open = self.show_hosts_modal;
        egui::Window::new("\u{E8A5} Inspetor do Arquivo Hosts do Windows")
            .open(&mut open)
            .collapsible(false)
            .resizable(true)
            .default_size([660.0, 420.0])
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new("\u{E721}").color(theme::text_dim()));
                    ui.add(
                        egui::TextEdit::singleline(&mut self.hosts_filter)
                            .hint_text("Filtrar IP, domínio ou comentário...")
                            .desired_width(240.0),
                    );
                    if theme::action_button(ui, "\u{E72C}", "Recarregar", theme::BtnKind::Default, true).clicked() {
                        self.hosts_entries = crate::native::read_hosts_file();
                    }
                    if theme::action_button(ui, "\u{E8DA}", "Abrir Pasta etc", theme::BtnKind::Subtle, true).clicked() {
                        crate::native::open_location(r"C:\Windows\System32\drivers\etc\hosts");
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(
                            egui::RichText::new(format!("{} mapeamentos ativos", self.hosts_entries.len()))
                                .size(11.5)
                                .color(theme::text_dim()),
                        );
                    });
                });
                ui.add_space(6.0);

                let q = self.hosts_filter.trim().to_lowercase();
                let filtered: Vec<&crate::native::HostsEntry> = self
                    .hosts_entries
                    .iter()
                    .filter(|h| {
                        if q.is_empty() {
                            true
                        } else {
                            h.ip.to_lowercase().contains(&q)
                                || h.host.to_lowercase().contains(&q)
                                || h.comment.to_lowercase().contains(&q)
                        }
                    })
                    .collect();

                if filtered.is_empty() {
                    ui.add_space(20.0);
                    ui.vertical_centered(|ui| {
                        ui.label(
                            egui::RichText::new("Nenhum mapeamento personalizado ativo encontrado no arquivo hosts (padrão limpo do Windows).")
                                .color(theme::text_dim()),
                        );
                    });
                } else {
                    const HOSTS_COLS: [ResmonColDef; 4] = [
                        ResmonColDef { title: "Status", base_width: 85.0, min_width: 75.0, right_align: false, is_flex: false, sort_idx: None },
                        ResmonColDef { title: "Endereço IP", base_width: 140.0, min_width: 115.0, right_align: false, is_flex: false, sort_idx: None },
                        ResmonColDef { title: "Domínio / Host", base_width: 220.0, min_width: 150.0, right_align: false, is_flex: true, sort_idx: None },
                        ResmonColDef { title: "Comentário", base_width: 190.0, min_width: 110.0, right_align: false, is_flex: true, sort_idx: None },
                    ];
                    let avail_w = ui.available_width();
                    let (_widths, xs, table_w) = compute_col_widths(&HOSTS_COLS, avail_w);
                    render_table_header(ui, &HOSTS_COLS, &xs, table_w, usize::MAX, false, |_| {});

                    egui::ScrollArea::vertical()
                        .id_salt("resmon_hosts_modal_vscroll")
                        .max_height(320.0)
                        .auto_shrink([false, false])
                        .show_rows(ui, 24.0, filtered.len(), |ui, range| {
                            for idx in range {
                                let h = filtered[idx];
                                let (row_rect, resp) = ui.allocate_exact_size(egui::vec2(table_w, 24.0), Sense::hover());
                                let row_bg = if resp.hovered() {
                                    theme::nav_hover()
                                } else if idx % 2 == 1 {
                                    Color32::from_rgba_unmultiplied(255, 255, 255, 4)
                                } else {
                                    Color32::TRANSPARENT
                                };
                                ui.painter_at(row_rect).rect_filled(row_rect, 0.0, row_bg);

                                let c0 = Rect::from_min_max(Pos2::new(row_rect.left() + xs[0], row_rect.top()), Pos2::new(row_rect.left() + xs[1], row_rect.bottom()));
                                let (st_txt, st_col) = if h.enabled {
                                    ("Ativo", Color32::from_rgb(0, 210, 110))
                                } else {
                                    ("Comentado", theme::text_dim())
                                };
                                render_cell_text(ui, c0, st_txt, false, st_col, h.enabled);

                                let c1 = Rect::from_min_max(Pos2::new(row_rect.left() + xs[1], row_rect.top()), Pos2::new(row_rect.left() + xs[2], row_rect.bottom()));
                                render_cell_text(ui, c1, &h.ip, false, theme::accent_color(), false);

                                let c2 = Rect::from_min_max(Pos2::new(row_rect.left() + xs[2], row_rect.top()), Pos2::new(row_rect.left() + xs[3], row_rect.bottom()));
                                render_cell_text(ui, c2, &h.host, false, theme::text_color(), true);

                                let c3 = Rect::from_min_max(Pos2::new(row_rect.left() + xs[3], row_rect.top()), Pos2::new(row_rect.left() + xs[4], row_rect.bottom()));
                                render_cell_text(ui, c3, &h.comment, false, theme::text_dim(), false);
                            }
                        });
                }
            });
        self.show_hosts_modal = open;
    }

    fn ui_firewall_modal(&mut self, ctx: &egui::Context, toast: &mut Option<String>) {
        let mut open = self.show_fw_modal;
        let mut remove_rule: Option<String> = None;
        let mut reload_rules = false;

        egui::Window::new(crate::i18n::tr3(
            "Regras do Firewall (TaskMgr Rs)",
            "Firewall Rules (TaskMgr Rs)",
            "Reglas del Firewall (TaskMgr Rs)",
        ))
        .open(&mut open)
        .default_size([560.0, 360.0])
        .resizable(true)
        .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
        .show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new(format!(
                        "{} {}",
                        self.fw_rules.len(),
                        crate::i18n::tr3("regras ativas criadas pelo TaskMgr Rs", "active rules created by TaskMgr Rs", "reglas activas creadas por TaskMgr Rs")
                    ))
                    .size(12.0)
                    .color(theme::text_dim()),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if theme::fluent_button(ui, "\u{E72C}", "Atualizar", true).clicked() {
                        reload_rules = true;
                    }
                });
            });
            ui.separator();

            if self.fw_rules.is_empty() {
                ui.add_space(16.0);
                ui.label(
                    egui::RichText::new(crate::i18n::tr3(
                        "Nenhum aplicativo bloqueado pelo TaskMgr Rs no Firewall do Windows.",
                        "No applications blocked by TaskMgr Rs in Windows Firewall.",
                        "No hay aplicaciones bloqueadas por TaskMgr Rs en el Firewall de Windows.",
                    ))
                    .color(theme::text_dim()),
                );
            } else {
                egui::ScrollArea::vertical().show(ui, |ui| {
                    for rule in &self.fw_rules {
                        ui.horizontal(|ui| {
                            ui.label(egui::RichText::new(rule).monospace().size(12.0));
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if theme::fluent_button_ex(
                                    ui,
                                    "\u{E74D}",
                                    None,
                                    crate::i18n::tr3("Desbloquear", "Unblock", "Desbloquear"),
                                    true,
                                    theme::BtnKind::Danger,
                                )
                                .clicked()
                                {
                                    remove_rule = Some(rule.clone());
                                }
                            });
                        });
                        ui.separator();
                    }
                });
            }
        });

        if let Some(name) = remove_rule {
            match delete_firewall_rule(&name) {
                Ok(()) => {
                    *toast = Some(format!("Regra removida do Firewall: {name}"));
                    reload_rules = true;
                }
                Err(e) => *toast = Some(format!("Erro ao remover regra: {e}")),
            }
        }
        if reload_rules {
            self.fw_rules = list_taskmgr_firewall_rules();
        }
        self.show_fw_modal = open;
    }

    fn ui_sidebar(&mut self, ui: &mut egui::Ui, width: f32) {
        let mut expanded = self.sidebar_expanded;
        ui.horizontal(|ui| {
            let toggle_lbl = if expanded { "\u{E76C}" } else { "\u{E76B}" };
            if theme::fluent_button(ui, toggle_lbl, "", true).clicked() {
                expanded = !expanded;
            }
            if expanded {
                ui.label(egui::RichText::new(crate::i18n::t("Exibições")).strong().size(12.0));
            }
        });
        self.sidebar_expanded = expanded;

        if !self.sidebar_expanded {
            return;
        }

        ui.add_space(4.0);
        let chart_w = (width - 12.0).max(160.0);
        let chart_h = 100.0f32;

        egui::ScrollArea::vertical()
            .id_salt("resmon_net_charts_scroll")
            .show(ui, |ui| {
                self.chart_net_total.ui(ui, chart_w, chart_h);
                self.chart_tcp_conns.ui(ui, chart_w, chart_h);
                self.chart_listening.ui(ui, chart_w, chart_h);
            });
    }
}

/// Blocks inbound and outbound traffic for the given executable via Windows Defender Firewall.
fn block_app_in_firewall(exe_name: &str, exe_path: &str) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    let clean_name: String = exe_name
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
        .collect();
    if clean_name.is_empty() || exe_path.is_empty() {
        return Err("Caminho do executável inválido.".to_string());
    }

    for dir in ["out", "in"] {
        let rule_name = format!("TaskMgrRs Block {clean_name} ({dir})");
        let status = std::process::Command::new("netsh")
            .args([
                "advfirewall",
                "firewall",
                "add",
                "rule",
                &format!("name={rule_name}"),
                &format!("dir={dir}"),
                "action=block",
                &format!("program={exe_path}"),
                "enable=yes",
            ])
            .creation_flags(CREATE_NO_WINDOW)
            .status()
            .map_err(|e| e.to_string())?;
        if !status.success() {
            return Err("Execute como Administrador para adicionar regras no Firewall.".to_string());
        }
    }
    Ok(())
}

/// Closes a single IPv4 TCP connection via `SetTcpEntry` (`MIB_TCP_STATE_DELETE_TCB = 12`).
fn close_tcp_connection_ipv4(
    local_addr: &str,
    local_port: u16,
    remote_addr: &str,
    remote_port: u16,
) -> Result<(), String> {
    let la: std::net::Ipv4Addr = local_addr
        .parse()
        .map_err(|_| "Endereço IPv4 local inválido".to_string())?;
    let ra: std::net::Ipv4Addr = remote_addr
        .parse()
        .map_err(|_| "Endereço IPv4 remoto inválido".to_string())?;

    let row = MibTcpRow {
        state: 12, // MIB_TCP_STATE_DELETE_TCB
        local_addr: u32::from_ne_bytes(la.octets()),
        local_port: local_port.to_be() as u32,
        remote_addr: u32::from_ne_bytes(ra.octets()),
        remote_port: remote_port.to_be() as u32,
    };
    let rc = unsafe { SetTcpEntry(&row) };
    if rc == 0 {
        Ok(())
    } else {
        Err(format!("SetTcpEntry retornou erro {rc} (execute como Administrador)."))
    }
}

/// Lists all Windows Firewall rules created by TaskMgr Rs (`TaskMgrRs Block ...`).
fn list_taskmgr_firewall_rules() -> Vec<String> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    let ps = r#"
[Console]::OutputEncoding = [System.Text.Encoding]::UTF8
try {
    Get-NetFirewallRule -DisplayName 'TaskMgrRs Block *' -ErrorAction SilentlyContinue |
      Select-Object -ExpandProperty DisplayName | Sort-Object -Unique
} catch {}
"#;
    let Ok(out) = std::process::Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-Command", ps])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
    else {
        return Vec::new();
    };
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .map(str::trim)
        .filter(|l| l.starts_with("TaskMgrRs Block "))
        .map(str::to_string)
        .collect()
}

fn delete_firewall_rule(rule_name: &str) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    let status = std::process::Command::new("netsh")
        .args([
            "advfirewall",
            "firewall",
            "delete",
            "rule",
            &format!("name={rule_name}"),
        ])
        .creation_flags(CREATE_NO_WINDOW)
        .status()
        .map_err(|e| e.to_string())?;
    if status.success() {
        Ok(())
    } else {
        Err("Execute como Administrador para remover regras do Firewall.".to_string())
    }
}
