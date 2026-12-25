//! echo-ui 构建脚本：
//!
//! 1. 编译 `ui/app.slint`，所有图片 / 图标都嵌进 exe（`EmbedFiles`），发布时只需要 Echo.exe 一个文件；
//! 2. 扫描 `assets/fonts/`，为其中每个字体生成一条 `include_bytes!`（见 `src/fonts.rs`）。
//!    用户把 HarmonyOS Sans SC 放进该目录后重新编译即可自动生效，不用改代码；
//! 3. 生成 `.rc`，用 `embed-resource` 嵌入 exe 图标（`assets/app.ico`）、版本信息和 manifest
//!    （PerMonitorV2 DPI、长路径、UTF-8 代码页、Common Controls v6）。

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

fn main() {
    let manifest_dir =
        PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let out_dir = PathBuf::from(std::env::var_os("OUT_DIR").expect("OUT_DIR"));
    let assets = manifest_dir.join("../../assets");

    compile_slint();
    generate_font_table(&assets.join("fonts"), &out_dir);

    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        embed_windows_resources(&manifest_dir, &assets, &out_dir);
    }
}

fn compile_slint() {
    let config = slint_build::CompilerConfiguration::new()
        .embed_resources(slint_build::EmbedResourcesKind::EmbedFiles);
    if let Err(e) = slint_build::compile_with_config("ui/app.slint", config) {
        panic!("Slint 编译失败：{e}");
    }
}

/// 生成 `$OUT_DIR/embedded_fonts.rs`：`EMBEDDED_FONTS: &[(&str, &[u8])]`。
fn generate_font_table(fonts_dir: &Path, out_dir: &Path) {
    // 目录本身也要监听：新增 / 删除字体文件时重新运行
    println!("cargo:rerun-if-changed={}", fonts_dir.display());

    let mut files: Vec<PathBuf> = std::fs::read_dir(fonts_dir)
        .map(|rd| {
            rd.flatten()
                .map(|e| e.path())
                .filter(|p| {
                    p.is_file()
                        && p.extension().and_then(|e| e.to_str()).is_some_and(|e| {
                            matches!(e.to_ascii_lowercase().as_str(), "ttf" | "otf" | "ttc")
                        })
                })
                .collect()
        })
        .unwrap_or_default();
    files.sort();

    let mut code = String::from(
        "/// 构建时从 `assets/fonts/` 扫描到的字体（文件名, 内容）。由 build.rs 生成，不要手改。\n\
         pub static EMBEDDED_FONTS: &[(&str, &[u8])] = &[\n",
    );
    for path in &files {
        println!("cargo:rerun-if-changed={}", path.display());
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or_default();
        let abs = path.canonicalize().unwrap_or_else(|_| path.clone());
        let abs = abs
            .to_string_lossy()
            .trim_start_matches(r"\\?\")
            .to_string();
        let _ = writeln!(code, "    ({name:?}, include_bytes!({abs:?})),");
    }
    code.push_str("];\n");
    std::fs::write(out_dir.join("embedded_fonts.rs"), code).expect("写 embedded_fonts.rs 失败");
}

fn embed_windows_resources(manifest_dir: &Path, assets: &Path, out_dir: &Path) {
    let icon = assets.join("app.ico");
    let manifest = manifest_dir.join("res/echo.manifest");
    println!("cargo:rerun-if-changed={}", icon.display());
    println!("cargo:rerun-if-changed={}", manifest.display());

    let version = std::env::var("CARGO_PKG_VERSION").unwrap_or_else(|_| "0.0.0".into());
    let mut parts = version
        .split(['.', '-', '+'])
        .map(|p| p.parse::<u16>().unwrap_or(0))
        .chain(std::iter::repeat(0));
    let (major, minor, patch) = (
        parts.next().unwrap_or(0),
        parts.next().unwrap_or(0),
        parts.next().unwrap_or(0),
    );

    // rc.exe 的字符串里反斜杠是转义符，统一用正斜杠
    let slash = |p: &Path| {
        let p = p.canonicalize().unwrap_or_else(|_| p.to_path_buf());
        p.to_string_lossy()
            .trim_start_matches(r"\\?\")
            .replace('\\', "/")
    };

    // 不 #include 任何 SDK 头文件，常量直接写数值：
    // 24 = RT_MANIFEST，1 = CREATEPROCESS_MANIFEST_RESOURCE_ID；
    // FILEOS 0x40004 = VOS_NT_WINDOWS32，FILETYPE 1 = VFT_APP。
    let rc = format!(
        r#"// 由 crates/echo-ui/build.rs 生成，不要手改
1 ICON "{icon}"
1 24 "{manifest}"

1 VERSIONINFO
FILEVERSION {major},{minor},{patch},0
PRODUCTVERSION {major},{minor},{patch},0
FILEFLAGSMASK 0x3F
FILEFLAGS 0x0
FILEOS 0x40004
FILETYPE 0x1
FILESUBTYPE 0x0
BEGIN
  BLOCK "StringFileInfo"
  BEGIN
    BLOCK "040904B0"
    BEGIN
      VALUE "CompanyName", "Echo"
      VALUE "FileDescription", "Echo"
      VALUE "FileVersion", "{version}"
      VALUE "InternalName", "Echo"
      VALUE "OriginalFilename", "Echo.exe"
      VALUE "ProductName", "Echo"
      VALUE "ProductVersion", "{version}"
    END
  END
  BLOCK "VarFileInfo"
  BEGIN
    VALUE "Translation", 0x409, 1200
  END
END
"#,
        icon = slash(&icon),
        manifest = slash(&manifest),
    );
    let rc_path = out_dir.join("echo.rc");
    std::fs::write(&rc_path, rc).expect("写 echo.rc 失败");
    if let Err(e) = embed_resource::compile(&rc_path, embed_resource::NONE).manifest_required() {
        panic!("嵌入 Windows 资源失败（需要 Windows SDK 的 rc.exe）：{e}");
    }
}
