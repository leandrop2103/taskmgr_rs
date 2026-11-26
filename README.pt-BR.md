<div align="center">

# TaskMgr Rs — Gerenciador de Tarefas Avançado para Windows em Rust 🦀

**[English](README.md)** | **Português (Brasil)**

[![Rust CI](https://github.com/leandrop2103/taskmgr_rs/actions/workflows/ci.yml/badge.svg)](https://github.com/leandrop2103/taskmgr_rs/actions/workflows/ci.yml)
[![Licença: MIT](https://img.shields.io/badge/Licen%C3%A7a-MIT-blue.svg)](LICENSE)
[![Plataforma: Windows 7/8/10/11](https://img.shields.io/badge/Windows-7%20%7C%208%20%7C%2010%20%7C%2011%20(x64)-0078D6?logo=windows)](https://github.com/leandrop2103/taskmgr_rs/releases)

Um **Gerenciador de Tarefas, Monitor de Recursos, Monitor de Confiabilidade (`perfmon /rel`), Process Explorer, Autoruns e Process Lasso** unificados em um único executável portátil em Rust, extremamente leve, rápido e com interface Fluent Design.

</div>

---

## 💻 Compatibilidade Total (Windows 7, 8, 10 e 11)

O TaskMgr Rs é compilado com **CRT estático (`+crt-static`)** e zero dependências externas — não exige `.NET`, WebView2 ou Visual C++ Redistributable:

- **Windows 11 e Windows 10 (64 bits):** Aceleração nativa por GPU, visual Fluent Design, Modo de Eficiência (EcoQoS), detecção híbrida de P-Cores/E-Cores e gerenciamento de apps UWP/Loja na inicialização.
- **Windows 8 / 8.1 e Windows 7 SP1 (64 bits):** Funciona nativamente. Em computadores antigos, placas de vídeo legadas ou Máquinas Virtuais sem suporte a OpenGL 3.3 / DirectX 12, o aplicativo conta com **fallback automático para renderização por software Mesa3D** (baixa as 3 DLLs com verificação criptográfica SHA-256 para `%LOCALAPPDATA%\taskmgr` e injeta via `SetDllDirectoryW`).

---

## 🏆 Por que o TaskMgr Rs é Melhor que o Gerenciador de Tarefas do Windows?

| Recurso | Gerenciador do Windows | TaskMgr Rs 🦀 |
| :--- | :---: | :---: |
| Árvore de processos, Finalizar Árvore, Suspender / Retomar / Reiniciar, MiniDump e Full Dump | Parcial | ✅ Completo |
| **ProBalance** (evita travamentos limitando CPU em 2º plano) e **SmartTrim** (limpeza de RAM em 1 clique) | ❌ | ✅ Integrado |
| **Afinidade P-Core / E-Core**, Prioridade de E/S, Prioridade de Memória, **Modo Jogo** e **Limitador de Instâncias** | ❌ | ✅ Integrado |
| **Monitor de Recursos (ResMon) integrado** — Memória, Disco, Rede, Drivers do Kernel, Flush DNS e arquivo `hosts` | App legado separado | ✅ Integrado |
| **Monitor de Confiabilidade (`perfmon /rel`) integrado** — Gráfico 1–10, 5 faixas de eventos e exportação XML | App legado separado | ✅ Integrado |
| **Inspeção estilo Process Explorer** — DLLs, Handles, Localizar Arquivo Bloqueado (`Ctrl+F`), Variáveis PEB e Strings | Ferramenta separada | ✅ Integrado |
| **Verificação Real de Assinatura Digital** (`WinVerifyTrust`) + **Scanner VirusTotal API v3** (SHA-256) | ❌ | ✅ Integrado |
| **Timeline de Eventos de Processos** (captura scripts rápidos e alerta executáveis em `%TEMP%` / `Downloads`) | ❌ | ✅ Integrado |
| **Token de Segurança e Controle de Threads** — Integridade, UAC, Sandbox, Start Address, Suspender/Encerrar Thread | ❌ | ✅ Integrado |
| **Bloqueio no Firewall do Windows em 1 clique** e consulta Whois/Geo de IP remoto direto nas conexões TCP | ❌ | ✅ Integrado |
| **Autoruns Completo** — Inicialização (Registro + Pastas + UWP), Logon e Tarefas Agendadas (`Ctrl+Shift+M`) | Inicialização básica | ✅ Completo |
| **Ícone Dinâmico na Bandeja** (barras vivas CPU/RAM), **Mini-Monitor**, Instância Única e **Relatório Técnico HTML** | ❌ | ✅ Integrado |
| **Substituir `Ctrl + Shift + Esc`** com segurança (IFEO) + Auto-Updater com **validação SHA-256** | N/A | ✅ Integrado |
| **Funciona no Windows 7, 8, 10 e 11** com fallback Mesa3D automático para hardware antigo | Visual novo só no Win 11 | ✅ Win 7 ao 11 |

---

## ⚡ Principais Funcionalidades

### 1. Gerenciador de Processos e Inspeção Profunda
- Árvore hierárquica de processos com agrupamento (Aplicativos, Segundo Plano, Windows) e micrográficos (*sparklines*) em tempo real de CPU, Memória, Disco, Rede e GPU.
- Ações avançadas: Finalizar, Finalizar árvore, Suspender, Retomar, Reiniciar, Criar MiniDump/Full Dump, Esvaziar Working Set, Modo de Eficiência (EcoQoS) e exportação CSV.
- **Janela de Propriedades (9 abas estilo Process Explorer):** Imagem (cabeçalhos PE, DEP/ASLR/CFG, verificação real Authenticode `WinVerifyTrust`), Desempenho, Gráficos de Desempenho/GPU, **Threads** (com *Start Address* via `NtQueryInformationThread` + Suspender/Retomar/Encerrar thread individual), TCP/IP, **Segurança** (nível de integridade real, UAC Elevado/Padrão, AppContainer/Sandbox e Privilégios), **Variáveis de Ambiente Remotas** (leitura direta do PEB) e **Strings** (Imagem e Memória).
- Painéis inferiores de **Módulos (DLLs)** (`Ctrl+D`), **Handles Abertos** (`Ctrl+H`) e busca global **Localizar Handle / Arquivo Bloqueado / DLL** (`Ctrl+F`).

### 2. Automação e Performance (Process Lasso)
- **ProBalance:** Atenua dinamicamente processos em segundo plano que consomem CPU excessiva para eliminar engasgos e congelamentos, restaurando a prioridade assim que a carga normaliza.
- **SmartTrim:** Libera memória RAM em 1 clique pela barra superior, Mini-Monitor ou ícone da bandeja do sistema.
- **Regras Persistentes (`%APPDATA%\TaskMgrRs\process_rules.tsv`):** Prioridade de CPU, E/S de disco, Memória, Afinidade P-Core/E-Core, EcoQoS, **Modo Jogo Automático** (alterna automaticamente o Plano de Energia do Windows para Alto Desempenho via `powrprof.dll` e restaura ao fechar) e **Instance Balancer** (limite máximo de instâncias simultâneas).

### 3. Monitor de Recursos (ResMon), Confiabilidade (`perfmon /rel`) e Saúde de Hardware
- **ResMon (Memória, Disco e Rede):** Osciloscópios de 60s, Drivers de Kernel (Ring 0), conexões TCP/UDP ativas com **Encerrar Conexão TCP individual (`SetTcpEntry` — estilo TCPView)**, **Bloqueio e Gerenciador de Desbloqueio no Firewall do Windows**, **Consulta Whois/Geo de IP**, limpeza de cache DNS e inspetor do arquivo `hosts`.
- **Monitor de Confiabilidade (`perfmon /rel`) e Inspetor de BSOD:** Consulta os dados reais do Windows (`Win32_ReliabilityStabilityMetrics` e `Win32_ReliabilityRecords`), exibe o **gráfico de Estabilidade (1 a 10)** alinhado às 5 faixas oficiais, visão por **Dias ou Semanas**, exportação XML e **Inspetor de Telas Azuis (BSOD & `.dmp`)** com parser real de dumps e **soluções oficiais da Microsoft**.
- **Saúde de Hardware, Reparo e Limpeza:** Saúde S.M.A.R.T. de SSD/NVMe/HDD (temperatura, desgaste %, horas ligado, erros R/W), Saúde da Bateria e seletor de Plano de Energia, **Analisador de Top 15 Maiores Pastas**, **Reparo Rápido do Windows** (`sfc /scannow`, `DISM /RestoreHealth`, `mdsched`, Reset de Rede) e **Limpador Seguro** (`%TEMP%`, Windows Temp, **Arquivos de Otimização de Entrega**, Cache do Windows Update, Lixeira e caches de **Chrome, Edge, Firefox, Brave e Vivaldi** com aviso de navegador em uso).

### 4. Segurança, Observabilidade e Integração com o Sistema
- **Mira de Janela (🎯) e Drag & Drop File Unlocker (🔓):** Clique em qualquer janela aberta para localizar o processo dono dela, ou arraste qualquer arquivo/pasta travado sobre a janela para descobrir e liberar o bloqueio.
- **Timeline de Eventos de Processos:** Registra cada processo iniciado e encerrado (PID, PPID, linha de comando, duração), destaca executáveis em caminhos sensíveis (`%TEMP%`, `Users\Public`, `Downloads`) e exporta em CSV.
- **VirusTotal v3:** Calcula o SHA-256 localmente, consulta a reputação sem enviar arquivos e permite clicar no resultado para abrir o relatório completo no site do VirusTotal.
- **Bandeja do Sistema, Notificações e Temas:** Ícone dinâmico 16×16 ao vivo com barras de CPU/RAM, **notificações nativas do Windows (`NIF_INFO`)** para RAM ≥ 90% e processos em caminhos sensíveis, Instância Única (`CreateMutexW`), Iniciar com o Windows (`--minimized`), Substituir `taskmgr.exe` (`Ctrl+Shift+Esc`), configurações persistentes em `settings.ini`, **temas completos Automático / Escuro / Claro / Alto Contraste** e geração de **Relatório Técnico HTML**.
- **Idiomas (i18n / l10n):** Detecção automática pela localização do PC (**Português-BR**, **Inglês-EUA** e **Espanhol**) com troca ao vivo em Configurações.

---

## 📥 Como Baixar e Instalar (Releases)

### Opção 1: Baixar Executável Pronto (Recomendado)
1. Acesse a aba **[Releases](https://github.com/leandrop2103/taskmgr_rs/releases)** no GitHub.
2. Baixe a opção desejada:
   - **`taskmgr_rs.exe`** ou **`taskmgr_rs-vX.Y.Z-win64-portable.zip`** — versão 100% portátil, basta executar.
   - **`TaskMgrRs-Setup-X.Y.Z.exe`** — instalador Windows (Inno Setup) com atalho no Menu Iniciar e opção de iniciar minimizado com o Windows.
3. *(Opcional)* Valide a integridade usando o arquivo **`SHA256SUMS.txt`** da release:
   ```powershell
   Get-FileHash .\taskmgr_rs.exe -Algorithm SHA256
   ```
4. Execute como **Administrador** para acesso completo a processos do sistema, drivers do kernel, Firewall e substituição do `Ctrl+Shift+Esc`.

### Opção 2: Winget (Windows Package Manager)
```powershell
winget install taskmgr_rs
```
*(Os manifestos também estão disponíveis em [`packaging/winget/`](packaging/winget/).)*

---

## 🚀 Como Usar

### Parâmetros de Linha de Comando
```powershell
taskmgr_rs.exe               # Abre normalmente (ou traz a janela já aberta para frente)
taskmgr_rs.exe --minimized   # Inicia minimizado direto na bandeja do sistema (System Tray)
taskmgr_rs.exe --mesa        # Força renderização por software Mesa3D (PCs antigos / VMs)
```

### Principais Atalhos de Teclado
| Atalho | Ação |
| :--- | :--- |
| `Ctrl + 1..9` / `Ctrl + 0` | Navegar entre abas / Abrir Configurações |
| `Ctrl + M` | Alternar **Mini-Monitor** flutuante (Always-on-Top) |
| `Ctrl + Shift + M` | Alternar *Ocultar Microsoft* em Logon / Tarefas Agendadas |
| `Ctrl + D` / `Ctrl + H` | Alternar painel inferior de **DLLs** / **Handles Abertos** |
| `Ctrl + F` | Localizar Handle, Arquivo Bloqueado ou DLL |
| `Ctrl + N` | Executar Nova Tarefa (com opção de Administrador) |
| `Ctrl + L` | Alternar Gráfico Geral vs Processadores Lógicos (Desempenho) |
| `Delete` | Encerrar processo selecionado / excluir item de inicialização |
| `F5` / `F1` | Atualizar dados / Abrir tabela completa de atalhos |

---

## 🛠️ Como Compilar do Código-Fonte

### Pré-requisitos
- **Windows 7/8/10/11 (x64)**
- **Rust** (Edição 2024, target MSVC `x86_64-pc-windows-msvc`) via [rustup.rs](https://rustup.rs/)
- Visual Studio Build Tools (carga de trabalho C++)

### Compilar, Validar e Testar
```powershell
# Clonar o repositório
git clone https://github.com/leandrop2103/taskmgr_rs.git
cd taskmgr_rs

# Compilar binário otimizado de release (LTO + opt-level=z + CRT estático)
cargo build --release
# Saída: target\x86_64-pc-windows-msvc\release\taskmgr_rs.exe

# Verificar qualidade com Clippy (zero avisos)
cargo clippy --all-targets --all-features -- -D warnings

# Executar suíte de testes unitários (RunAsInvoker evita erro UAC 740 em terminais comuns)
$env:__COMPAT_LAYER = 'RunAsInvoker'
cargo test --all-targets
```

---

## 📄 Licença

Distribuído sob a **Licença MIT**. Consulte o arquivo [LICENSE](LICENSE) para mais informações.
