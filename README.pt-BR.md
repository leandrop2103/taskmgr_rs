<div align="center">

# TaskMgr Rs — Gerenciador de Tarefas Moderno para Windows em Rust 🦀

**[English](README.md)** | **Português (Brasil)**

</div>

Um Gerenciador de Tarefas e Monitor de Recursos avançado, leve e de alta performance para Windows 10 e Windows 11, desenvolvido inteiramente em **Rust** com interface moderna Fluent Design.

Inspirado no **Windows 11 Task Manager**, **Sysinternals Process Explorer**, **Sysinternals Autoruns** e **Process Lasso**, combinando velocidade nativa Win32/NT com monitoramento em tempo real e controle total do sistema operacional.

---

## ⚡ Principais Funcionalidades

- **Gerenciador de Processos Completo:**
  - Árvore de processos hierárquica e agrupamento por Aplicativos, Segundo Plano e Windows.
  - Métricas em tempo real de CPU, Memória, Disco, Rede e GPU com micrográficos (sparklines) renderizados em malha *quad-strip* (para grupos recolhidos e PIDs individuais).
  - Controle de processos: Finalizar, Finalizar árvore, Suspender, Retomar, Reiniciar, Criar MiniDump / Full Dump e Esvaziar Working Set.
  - Modo de Eficiência (EcoQoS) com suporte a múltiplos processos.
  - Watchdog para consumo elevado sustentado e exportação da lista para CSV.

- **Otimizações Inspiradas no Process Lasso:**
  - **ProBalance (Process Balance):** Mitigação dinâmica de processos que consomem CPU excessiva em segundo plano, evitando travamentos do mouse e congelamentos do sistema.
  - **SmartTrim & Limpeza Rápida de RAM:** Esvaziamento de Working Sets e limpeza da lista Standby em 1 clique na barra superior, no Mini-Monitor e na aba Desempenho.
  - **Prioridade de E/S de Disco e Prioridade de Memória:** Configuração nativa via chamadas NT de prioridades de disco (Muito Baixa a Alta) e paginação de memória (1 a 5).
  - **Afinidade de CPU para P-Cores e E-Cores:** Detecção automática de processadores híbridos (Intel Core 12ª–14ª geração e AMD) com cache em `OnceLock`, presets rápidos e regras persistentes por processo.

- **Monitor de Recursos (ResMon Integrado):**
  - Arquitetura modularizada (`src/resmon/`) com abas dedicadas de **Memória**, **Disco** e **Rede**, osciloscópios de 60s, detalhamento de cache/standby do kernel, visualizador de Drivers de Kernel (Ring 0), conexões TCP/UDP, limpeza de cache DNS e inspetor do arquivo `hosts`.
  - Atualização inteligente sob demanda: abas inativas mantêm os osciloscópios ativos com baixo custo enquanto evitam enumerações pesadas por processo/socket em segundo plano.

- **Inspeção Profunda de Processos, DLLs e Handles (Process Explorer):**
  - Painel inferior de **Módulos (DLLs)** (`Ctrl + D`) e **Handles Abertos** (`Ctrl + H`), além da busca global **Localizar Handle / Arquivo Bloqueado / DLL** (`Ctrl + F`).
  - Janela de Propriedades completa com **verificação real de assinatura digital Authenticode** (`WinVerifyTrust`), hash SHA-256, cabeçalhos PE e mitigações (DEP/ASLR/CFG), conexões TCP/IPv4/IPv6, extração de strings ASCII/UTF-16 (Imagem e Memória) e **leitura real de variáveis de ambiente remotas via PEB** (`NtQueryInformationProcess` + `ReadProcessMemory`).

- **Scanner VirusTotal Integrado:**
  - Calcula o hash SHA-256 de executáveis e DLLs localmente em segundo plano e consulta sua reputação na API v3 do VirusTotal sem enviar arquivos binários.

- **Inicialização, Logon e Tarefas Agendadas (Autoruns):**
  - Gerenciamento de aplicativos de inicialização, entradas de Logon do registro e Tarefas Agendadas do Windows, com atalho dedicado `Ctrl + Shift + M` para **Ocultar Microsoft**.

- **Internacionalização (i18n) e Localização (l10n):**
  - Suporte nativo para **Português (Brasil)**, **Inglês (EUA)** e **Espanhol**, sem alocações na heap para strings estáticas.
  - **Detecção automática baseada na localização do PC** (`GetUserGeoID` / `GetGeoInfoW` ISO2 + fallback via `GetUserDefaultLocaleName`):
    - Países de língua portuguesa → Português (Brasil)
    - Países de língua espanhola → Español
    - Demais países → English (US)
  - Troca de idioma ao vivo em **Configurações** (salva em `%APPDATA%\TaskMgrRs\language.cfg`) com formatação localizada de números, decimais e datas.

- **Compatibilidade com Hardware Antigo (Mesa3D):**
  - Fallback automático para renderização OpenGL por software via Mesa3D (`opengl32.dll`, `libgallium_wgl.dll`, `dxil.dll` em `%LOCALAPPDATA%\taskmgr`) em placas de vídeo antigas ou máquinas virtuais sem suporte a OpenGL 3.3 / DirectX 12, com proteção contra downloads concorrentes.

- **Mini-Monitor Flutuante (Always-on-Top):**
  - Modo compacto acionado via `Ctrl + M` ou botão na barra superior para acompanhar métricas em tempo real e otimizar RAM em 1 clique.

---

## 🛡️ Melhorias Recentes de Segurança, Estabilidade e Desempenho

- Corrigido vazamento de memória nativa em `GetThreadDescription` (`LocalFree`) e vazamentos de `HANDLE` em erros antecipados de `suspend_process` / `resume_process`.
- Removidas chamadas inseguras `cmd /c start` substituídas por `ShellExecuteW` e URLs com *percent-encoding* contra injeção de comandos.
- Corrigida exclusão no menu de contexto de Autoruns / Tarefas Agendadas e corrigida a máscara de bits `KEY_READ` / `KEY_WRITE` em `decode_granted_access`.
- Adicionada validação de status HTTP 2xx (`HttpQueryInfoW`) no atualizador/WinInet e redirecionado `crash.log` para `%LOCALAPPDATA%\taskmgr\crash.log`.
- Substituído `egui::Shape::convex_polygon` por `egui::Mesh` (*quad-strip*) em sparklines e osciloscópios, eliminadas alocações `O(N log N)` nas ordenações de tabelas e tornado o tooltip de PID preguiçoso (*lazy* no hover).
- Adicionada suíte de testes unitários (22 testes) e pipeline CI no GitHub Actions ([.github/workflows/ci.yml](.github/workflows/ci.yml)) com zero avisos do Clippy (`-D warnings`).

---

## ⌨️ Principais Atalhos de Teclado

| Atalho | Ação |
| :--- | :--- |
| `Ctrl + 1..9` / `Ctrl + 0` | Navegar entre abas / Configurações |
| `Ctrl + M` | Alternar Mini-Monitor flutuante |
| `Ctrl + Shift + M` | Alternar *Ocultar Microsoft* em Logon / Tarefas Agendadas |
| `Ctrl + D` / `Ctrl + H` | Alternar painel inferior de Módulos (DLLs) / Handles Abertos |
| `Ctrl + F` | Localizar Handle, Arquivo Bloqueado ou DLL |
| `Ctrl + N` | Executar nova tarefa |
| `Ctrl + L` | Alternar Gráfico Geral vs Processadores Lógicos (Desempenho) |
| `F5` / `F1` | Atualizar dados / Ver todos os atalhos |

---

## 🛠️ Tecnologias e Compilação

- **Linguagem:** Rust (Edição 2024)
- **Interface Gráfica:** `egui` / `eframe` (Glow OpenGL)
- **APIs de Sistema e Win32:** `sysinfo`, `windows-rs`, `winreg`, PDH, WinInet, WinTrust, IP Helper
- **CRT Estático:** MSVC com `+crt-static` para portabilidade total sem DLLs externas de runtime

### Compilar e Executar Testes

```powershell
# Compilar binário de release
cargo build --release

# Executar Clippy (zero avisos)
cargo clippy --all-targets --all-features -- -D warnings

# Executar testes unitários (RunAsInvoker evita erro UAC 740 em terminais sem elevação)
$env:__COMPAT_LAYER = 'RunAsInvoker'
cargo test
```

---

## 📥 Instalação e Uso

Baixe o executável pré-compilado na aba [Releases](https://github.com/leandrop2103/taskmgr_rs/releases) e execute como Administrador para acesso completo aos recursos do kernel.

---

## 📄 Licença

Distribuído sob a licença MIT. Consulte o arquivo [LICENSE](LICENSE) para obter mais informações.
