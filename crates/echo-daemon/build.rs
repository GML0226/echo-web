//! 把图标和版本信息编译进 EchoDaemon.exe 的资源：
//! - `1`   exe 图标（assets/app.ico）
//! - `101` 托盘图标（assets/tray/tray.ico）
//! - `102` 夜间托盘图标（assets/tray/tray-night.ico）
//!
//! .rc 在 OUT_DIR 里生成，引用绝对路径，避免 rc.exe 的相对路径解析问题。

use std::env;
use std::fs;
use std::path::{Path, PathBuf};

fn main() {
    let manifest = PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let assets = manifest.join("..").join("..").join("assets");
    let app_ico = assets.join("app.ico");
    let tray = assets.join("tray").join("tray.ico");
    let tray_night = assets.join("tray").join("tray-night.ico");
    for p in [&app_ico, &tray, &tray_night] {
        println!("cargo:rerun-if-changed={}", p.display());
    }
    println!("cargo:rerun-if-changed=build.rs");

    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }

    let version = env::var("CARGO_PKG_VERSION").unwrap_or_else(|_| "0.0.0".into());
    let mut nums: Vec<u16> = version
        .split(['.', '-', '+'])
        .take(3)
        .map(|s| s.parse().unwrap_or(0))
        .collect();
    nums.resize(4, 0);
    let ver_commas = format!("{},{},{},{}", nums[0], nums[1], nums[2], nums[3]);

    let rc = format!(
        r#"#pragma code_page(65001)
1 ICON "{app}"
101 ICON "{tray}"
102 ICON "{night}"

1 VERSIONINFO
FILEVERSION {ver_commas}
PRODUCTVERSION {ver_commas}
FILEOS 0x40004
FILETYPE 0x1
BEGIN
  BLOCK "StringFileInfo"
  BEGIN
    BLOCK "080404b0"
    BEGIN
      VALUE "CompanyName", "Echo"
      VALUE "FileDescription", "Echo 后台记录"
      VALUE "FileVersion", "{version}"
      VALUE "InternalName", "EchoDaemon"
      VALUE "OriginalFilename", "EchoDaemon.exe"
      VALUE "ProductName", "Echo"
      VALUE "ProductVersion", "{version}"
    END
  END
  BLOCK "VarFileInfo"
  BEGIN
    VALUE "Translation", 0x804, 1200
  END
END
"#,
        app = rc_path(&app_ico),
        tray = rc_path(&tray),
        night = rc_path(&tray_night),
    );

    let out = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR")).join("echo-daemon.rc");
    fs::write(&out, rc).expect("写入 .rc 失败");
    embed_resource::compile(&out, embed_resource::NONE)
        .manifest_optional()
        .expect("编译资源失败（需要 Windows SDK 的 rc.exe）");
}

/// rc 字符串里的路径：绝对路径，反斜杠转义。
fn rc_path(p: &Path) -> String {
    let abs = fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    let s = abs.display().to_string();
    let s = s.strip_prefix(r"\\?\").unwrap_or(&s).to_string();
    s.replace('\\', "\\\\")
}
