fn main() {
    let target_os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    if target_os != "windows" {
        return;
    }

    #[cfg(windows)]
    compile_windows_resources();

    // 当从 Linux 交叉编译到 x86_64-pc-windows-gnu 时，cfg(windows) 在 build script 宿主机上为 false，
    // 因此直接通过 build-dependency 依赖 winresource（其在 [target.'cfg(windows)'.build-dependencies] 声明），
    // 并同时支持宿主非 Windows 交叉编译时自动调用 windres 嵌入完整 PE 资源与 asInvoker 清单。
    #[cfg(not(windows))]
    compile_windows_resources_cross();
}

#[cfg(windows)]
fn compile_windows_resources() {
    let mut res = winresource::WindowsResource::new();
    let version = std::env::var("CARGO_PKG_VERSION").unwrap_or_else(|_| "0.1.0".to_string());
    res.set_icon("../../apps/desktop/resources/icons/icon.ico");
    res.set("ProductName", "Tieba Prime");
    res.set("FileDescription", "Tieba Prime Local Service");
    res.set("CompanyName", "Tieba Prime");
    res.set("OriginalFilename", "tieba-prime.exe");
    res.set("InternalName", "tieba-prime");
    res.set("LegalCopyright", "Copyright (C) 2026 Tieba Prime");
    res.set("FileVersion", &version);
    res.set("ProductVersion", &version);
    res.set_manifest(WINDOWS_MANIFEST);
    res.compile().expect("Windows PE resource compilation failed");
}

#[cfg(not(windows))]
fn compile_windows_resources_cross() {
    use std::path::PathBuf;
    use std::process::Command;

    let out_dir = PathBuf::from(std::env::var("OUT_DIR").expect("OUT_DIR missing"));
    let version = std::env::var("CARGO_PKG_VERSION").unwrap_or_else(|_| "0.1.0".to_string());
    let mut parts = version
        .split('.')
        .filter_map(|p| p.parse::<u16>().ok())
        .collect::<Vec<_>>();
    while parts.len() < 4 {
        parts.push(0);
    }
    let ver_tuple = format!("{},{},{},{}", parts[0], parts[1], parts[2], parts[3]);

    let manifest_path = out_dir.join("tieba-prime.manifest");
    std::fs::write(&manifest_path, WINDOWS_MANIFEST).expect("failed to write manifest");

    let icon_path = PathBuf::from("../../apps/desktop/resources/icons/icon.ico")
        .canonicalize()
        .expect("icon.ico missing for Windows PE resource");
    let rc_path = out_dir.join("tieba-prime.rc");
    let res_obj_path = out_dir.join("tieba-prime.res.o");

    let rc_content = format!(
        r#"#include <winver.h>
1 ICON "{icon}"
1 24 "{manifest}"
VS_VERSION_INFO VERSIONINFO
 FILEVERSION {ver_tuple}
 PRODUCTVERSION {ver_tuple}
 FILEFLAGSMASK 0x3fL
 FILEFLAGS 0x0L
 FILEOS 0x40004L
 FILETYPE 0x1L
 FILESUBTYPE 0x0L
BEGIN
    BLOCK "StringFileInfo"
    BEGIN
        BLOCK "040904b0"
        BEGIN
            VALUE "CompanyName", "Tieba Prime\0"
            VALUE "FileDescription", "Tieba Prime Local Service\0"
            VALUE "FileVersion", "{version}\0"
            VALUE "InternalName", "tieba-prime\0"
            VALUE "LegalCopyright", "Copyright (C) 2026 Tieba Prime\0"
            VALUE "OriginalFilename", "tieba-prime.exe\0"
            VALUE "ProductName", "Tieba Prime\0"
            VALUE "ProductVersion", "{version}\0"
        END
    END
    BLOCK "VarFileInfo"
    BEGIN
        VALUE "Translation", 0x0409, 1200
    END
END
"#,
        icon = icon_path.to_string_lossy().replace('\\', "/"),
        manifest = manifest_path.to_string_lossy().replace('\\', "/"),
    );
    std::fs::write(&rc_path, rc_content).expect("failed to write .rc file");

    let windres = std::env::var("RC_x86_64_pc_windows_gnu")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .or_else(|| {
            let candidate = "x86_64-w64-mingw32-windres";
            Command::new(candidate)
                .arg("--version")
                .output()
                .ok()
                .filter(|o| o.status.success())
                .map(|_| candidate.to_string())
        })
        .expect("Windows target requires windres (set RC_x86_64_pc_windows_gnu or install mingw-w64)");

    let status = Command::new(&windres)
        .arg("-O")
        .arg("coff")
        .arg("-i")
        .arg(&rc_path)
        .arg("-o")
        .arg(&res_obj_path)
        .status()
        .expect("failed to invoke windres");
    if !status.success() {
        panic!("windres failed with status {status}");
    }

    println!("cargo:rustc-link-arg-bins={}", res_obj_path.display());
    println!("cargo:rerun-if-changed=../../apps/desktop/resources/icons/icon.ico");
    println!("cargo:rerun-if-env-changed=RC_x86_64_pc_windows_gnu");
}

const WINDOWS_MANIFEST: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
  <assemblyIdentity version="1.0.0.0" processorArchitecture="*" name="TiebaPrime.LocalService" type="win32"/>
  <description>Tieba Prime Local Service</description>
  <trustInfo xmlns="urn:schemas-microsoft-com:asm.v3">
    <security>
      <requestedPrivileges>
        <requestedExecutionLevel level="asInvoker" uiAccess="false"/>
      </requestedPrivileges>
    </security>
  </trustInfo>
  <compatibility xmlns="urn:schemas-microsoft-com:compatibility.v1">
    <application>
      <supportedOS Id="{8e0f7a12-bfb3-4fe8-b9a5-48fd50a15a9a}"/>
    </application>
  </compatibility>
</assembly>
"#;
