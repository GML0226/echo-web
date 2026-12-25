# 安装包

Echo 用 [Inno Setup](https://jrsoftware.org/isinfo.php) 6 打包成单个安装程序，按用户安装，不需要管理员权限。

| 文件 | 说明 |
|---|---|
| `echo.iss` | 安装脚本（UTF-8 带 BOM，CRLF；改动时保持编码） |
| `THIRD-PARTY-NOTICES.txt` | 第三方声明，随程序安装到 `{app}`；**发布前补齐其中的待办** |
| `wizard-image.bmp` / `@2x` | 向导大图 164×314 / 328×628（欢迎页、完成页） |
| `wizard-small.bmp` / `@2x` | 向导小图 55×55 / 110×110（其余页面右上角） |
| `preview/` | 向导图的 PNG 预览（已 gitignore） |

向导图由波波插画生成，纸白底 `#FAF6EF`：

```bash
cargo run --release --manifest-path tools/icon-gen/Cargo.toml -- wizard [大图源] [小图源]
# 默认：design/illustrations-src/bobo-wave.png、design/illustrations-src/bobo-idle.png
```

## 打包

前置条件：

- Rust 工具链（见根目录 CLAUDE.md）。
- **Inno Setup 6.3 或更高**（脚本用了 `x64compatible`）：`winget install JRSoftware.InnoSetup`。
  `package.ps1` 会在 `%ProgramFiles(x86)%\Inno Setup 6`、`%ProgramFiles%\Inno Setup 6`、`%LOCALAPPDATA%\Programs\Inno Setup 6` 和 PATH 里找 `ISCC.exe`。

```powershell
powershell -NoProfile -File scripts/package.ps1
```

流程：读根 `Cargo.toml` 的 `[workspace.package].version` → `cargo build --release -p echo-daemon -p echo-ui` →
`ISCC.exe /DAppVersion=<版本> installer\echo.iss` → 输出 `dist/Echo-Setup-<版本>.exe`，最后打印两个 exe 和安装包的体积（填进 `docs/perf.md`）。

### 简体中文向导

不是每个 Inno Setup 6 版本都自带 `Languages\ChineseSimplified.isl`。脚本按顺序查找：

1. 编译器目录的 `Languages\ChineseSimplified.isl`；
2. 本目录的 `ChineseSimplified.isl`（可从 Inno Setup 官网「Translations」页面的非官方翻译取得，手动放进来）；
3. 都没有时回退到英文向导，编译时会输出一条提示。Echo 自己的文案（任务、卸载询问等）写在 `[CustomMessages]` 里，不受影响。

## 安装程序做了什么

- 装到 `%LOCALAPPDATA%\Programs\Echo`：`EchoDaemon.exe`、`Echo.exe`、`THIRD-PARTY-NOTICES.txt`（图片和字体都编译在 exe 里）。
- 开始菜单快捷方式 `Echo` → `Echo.exe`，AUMID `Echo.App`（Toast 依赖它）。
- 任务：创建桌面快捷方式（默认不勾）；开机自动启动（默认勾）→ `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` 下值 `Echo` = `"<安装目录>\EchoDaemon.exe"`。
- 覆盖安装：复制文件前运行旧版 `EchoDaemon.exe --quit`；`Echo.exe` 若开着由 Restart Manager（`CloseApplications`）关闭。数据目录不动。
- 安装完成后启动 daemon；完成页可勾选「立即打开 Echo」。
- 卸载：先运行 `EchoDaemon.exe --quit` → 删除程序文件、快捷方式、`Run\Echo`、`HKCU\Software\Classes\AppUserModelId\Echo.App` → 询问「是否同时删除 Echo 的记录数据？」（默认「否」；静默卸载不询问、保留数据），选「是」则删除 `%LOCALAPPDATA%\Echo`。

## 手动验证清单

在一台干净的 Windows 10 1903+ / 11（最好是虚拟机快照）上逐项检查：

**安装**
- [ ] 双击安装包，不弹 UAC；向导为简体中文，欢迎页 / 完成页显示波波插画，高 DPI（150% / 200%）下不模糊。
- [ ] 默认安装目录是 `%LOCALAPPDATA%\Programs\Echo`；任务页「创建桌面快捷方式」不勾、「开机时自动启动 Echo」已勾。
- [ ] 安装完成后托盘出现 Echo 图标（daemon 已启动）；勾选「立即打开 Echo」时界面打开。
- [ ] 开始菜单有 `Echo`；PowerShell 里 `Get-StartApps | ? Name -eq Echo` 的 AppID 为 `Echo.App`。
- [ ] `reg query HKCU\Software\Microsoft\Windows\CurrentVersion\Run /v Echo` 的值带引号、指向安装目录下的 `EchoDaemon.exe`。
- [ ] 「设置 → 应用 → 已安装的应用」里有 Echo，图标和版本号正确。

**重启与记录**
- [ ] 重启电脑并登录后，daemon 自动运行（托盘图标在、任务管理器有 `EchoDaemon.exe`）。
- [ ] 正常使用几分钟后打开 Echo，主页数据在增长；`%LOCALAPPDATA%\Echo` 下有数据库。

**升级覆盖安装**
- [ ] 保持 daemon 和界面都在运行，再次运行同版本或新版本安装包：不提示文件占用错误（界面被自动关闭），装完 daemon 重新运行，原有数据仍在。
- [ ] 上次取消了「开机自动启动」时，升级向导记住这个选择，且 `Run\Echo` 不存在。

**卸载**
- [ ] 卸载时 daemon 退出、托盘图标消失，没有「文件被占用」提示。
- [ ] 询问是否删除记录数据，默认按钮是「否」。选「否」：`%LOCALAPPDATA%\Echo` 保留。
- [ ] 重新安装再卸载并选「是」：以下全部不存在——
  - `%LOCALAPPDATA%\Programs\Echo`
  - `%LOCALAPPDATA%\Echo`
  - 开始菜单 / 桌面的 `Echo` 快捷方式
  - `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` 下的 `Echo`
  - `HKCU\Software\Classes\AppUserModelId\Echo.App`
- [ ] 静默卸载（`unins000.exe /VERYSILENT`）不弹询问，数据保留。
