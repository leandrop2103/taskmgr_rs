use std::fs;
use std::path::Path;

fn main() {
    let ver_path = Path::new("VERSION");
    let raw = fs::read_to_string(ver_path).unwrap_or_else(|_| "1.1.10".to_string());
    let new_ver = raw.trim().to_string();
    let parts: Vec<u32> = new_ver
        .split('.')
        .map(|s| s.parse::<u32>().unwrap_or(0))
        .collect();

    let (major, minor, patch) = match parts.as_slice() {
        [ma, mi, pa, ..] => (*ma, *mi, *pa),
        _ => (1, 1, 10),
    };

    println!("cargo:rerun-if-changed=VERSION");
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=assets/app_icon.ico");
    println!("cargo:rustc-env=APP_VERSION={}", new_ver);

    if std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default() == "windows" {
        let mut res = winres::WindowsResource::new();
        if Path::new("assets/app_icon.ico").exists() {
            res.set_icon("assets/app_icon.ico");
        }
        res.set("ProductName", "Gerenciador de Tarefas (Rust)");
        res.set("FileDescription", "Gerenciador de Tarefas do Windows 11 em Rust");
        res.set("FileVersion", &new_ver);
        res.set("ProductVersion", &new_ver);
        res.set("OriginalFilename", "taskmgr_rs.exe");
        res.set_version_info(
            winres::VersionInfo::FILEVERSION,
            ((major as u64) << 48) | ((minor as u64) << 32) | ((patch as u64) << 16),
        );
        res.set_version_info(
            winres::VersionInfo::PRODUCTVERSION,
            ((major as u64) << 48) | ((minor as u64) << 32) | ((patch as u64) << 16),
        );

        res.set_manifest(
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0" xmlns:asmv3="urn:schemas-microsoft-com:asm.v3">
  <assemblyIdentity version="1.0.0.0" processorArchitecture="*" name="Rust.TaskMgr" type="win32"/>
  <description>Gerenciador de Tarefas</description>
  <trustInfo xmlns="urn:schemas-microsoft-com:asm.v3">
    <security>
      <requestedPrivileges>
        <requestedExecutionLevel level="highestAvailable" uiAccess="false"/>
      </requestedPrivileges>
    </security>
  </trustInfo>
  <compatibility xmlns="urn:schemas-microsoft-com:compatibility.v1">
    <application>
      <supportedOS Id="{8e0f7a12-bfb3-4fe8-b9a5-48fd50a15a9a}"/>
      <supportedOS Id="{1f676c76-80e1-4239-95bb-83d0f6d0da78}"/>
      <supportedOS Id="{4a2f28e3-53b9-4441-ba9c-d69d4a4a6e38}"/>
      <supportedOS Id="{35138b9a-5d96-4fbd-8e2d-a2440225f93a}"/>
    </application>
  </compatibility>
  <asmv3:application>
    <asmv3:windowsSettings>
      <dpiAware xmlns="http://schemas.microsoft.com/SMI/2005/WindowsSettings">true/pm</dpiAware>
      <dpiAwareness xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">PerMonitorV2, PerMonitor</dpiAwareness>
    </asmv3:windowsSettings>
  </asmv3:application>
</assembly>"#,
        );

        let _ = res.compile();
        if let Ok(out_dir) = std::env::var("OUT_DIR") {
            let obj = Path::new(&out_dir).join("resource.o");
            if obj.exists() {
                println!(
                    "cargo:rustc-link-arg-bins={}",
                    obj.to_string_lossy().replace('\\', "/")
                );
            }
        }
    }
}
