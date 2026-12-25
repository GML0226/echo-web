//! 检查更新的纯逻辑：版本号比较、解析 GitHub Releases 的 JSON、记录上次检查时间。
//!
//! 网络请求和安装由界面进程（`Echo.exe --update-check` / 设置页）完成，daemon 只负责按时启动它。
//! 唯一请求的地址是 GitHub API 的 `releases/latest` 和安装包的下载地址，不上传任何数据。

use std::cmp::Ordering;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// 发布仓库（owner/name）。
pub const REPO: &str = "Mystic-Stars/echo";
/// 最新正式版（GitHub 不把预发布版本当作 latest）。
pub const LATEST_API: &str = "https://api.github.com/repos/Mystic-Stars/echo/releases/latest";
/// 发布页（「查看更新内容」）。
pub const RELEASES_PAGE: &str = "https://github.com/Mystic-Stars/echo/releases";
/// 后台自动检查的最小间隔。
pub const CHECK_INTERVAL_SECS: i64 = 20 * 3600;
/// 自编译/分支构建：关闭上游自动更新，避免官方安装包覆盖本分支功能
/// （尤其网站统计会把数据库升到 v3，旧版程序无法打开）。
pub const DISABLE_UPSTREAM_UPDATE: bool = true;
/// `<data_dir>\update.json`
pub const STATE_FILE: &str = "update.json";

// ---------------------------------------------------------------- 版本号

/// `MAJOR.MINOR.PATCH[-pre]`，可以带前缀 `v`。预发布版本比同号正式版小。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Version {
    pub major: u64,
    pub minor: u64,
    pub patch: u64,
    pub pre: String,
}

impl Version {
    pub fn parse(s: &str) -> Option<Self> {
        let s = s.trim();
        let s = s.strip_prefix(['v', 'V']).unwrap_or(s);
        let s = s.split('+').next()?; // 忽略 build metadata
        let (core, pre) = match s.split_once('-') {
            Some((c, p)) => (c, p.to_owned()),
            None => (s, String::new()),
        };
        let mut it = core.split('.');
        let major = it.next()?.parse().ok()?;
        let minor = it.next().map_or(Some(0), |x| x.parse().ok())?;
        let patch = it.next().map_or(Some(0), |x| x.parse().ok())?;
        if it.next().is_some() {
            return None;
        }
        Some(Version {
            major,
            minor,
            patch,
            pre,
        })
    }

    /// 当前程序的版本。
    pub fn current() -> Self {
        Version::parse(env!("CARGO_PKG_VERSION")).unwrap_or(Version {
            major: 0,
            minor: 0,
            patch: 0,
            pre: String::new(),
        })
    }
}

impl PartialOrd for Version {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Version {
    fn cmp(&self, other: &Self) -> Ordering {
        (self.major, self.minor, self.patch)
            .cmp(&(other.major, other.minor, other.patch))
            .then_with(|| match (self.pre.is_empty(), other.pre.is_empty()) {
                (true, true) => Ordering::Equal,
                (true, false) => Ordering::Greater,
                (false, true) => Ordering::Less,
                (false, false) => self.pre.cmp(&other.pre),
            })
    }
}

impl std::fmt::Display for Version {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)?;
        if !self.pre.is_empty() {
            write!(f, "-{}", self.pre)?;
        }
        Ok(())
    }
}

// ---------------------------------------------------------------- Release

/// 一个可以安装的新版本。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Release {
    pub version: Version,
    /// 发布页地址
    pub page_url: String,
    /// 更新说明（Markdown 原文）
    pub notes: String,
    /// 安装包文件名，例如 `Echo-Setup-0.2.0.exe`
    pub asset_name: String,
    pub download_url: String,
    pub size: u64,
    /// 小写十六进制 SHA-256（GitHub 资源的 `digest` 字段，旧的资源可能没有）
    pub sha256: Option<String>,
}

#[derive(Deserialize)]
struct GhRelease {
    tag_name: String,
    #[serde(default)]
    html_url: String,
    #[serde(default)]
    body: Option<String>,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    assets: Vec<GhAsset>,
}

#[derive(Deserialize)]
struct GhAsset {
    name: String,
    browser_download_url: String,
    #[serde(default)]
    size: u64,
    #[serde(default)]
    digest: Option<String>,
}

/// 安装包的命名规则：`Echo-Setup-<版本>.exe`。
pub fn is_installer_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.starts_with("echo-setup-") && lower.ends_with(".exe")
}

/// 解析 `releases/latest` 的响应。草稿、预发布、没有安装包的版本返回 `None`。
pub fn parse_latest(json: &str) -> Result<Option<Release>, serde_json::Error> {
    let r: GhRelease = serde_json::from_str(json)?;
    if r.draft || r.prerelease {
        return Ok(None);
    }
    let Some(version) = Version::parse(&r.tag_name) else {
        return Ok(None);
    };
    let Some(asset) = r.assets.into_iter().find(|a| is_installer_name(&a.name)) else {
        return Ok(None);
    };
    let sha256 = asset
        .digest
        .as_deref()
        .and_then(|d| d.strip_prefix("sha256:"))
        .filter(|h| h.len() == 64 && h.bytes().all(|b| b.is_ascii_hexdigit()))
        .map(str::to_ascii_lowercase);
    Ok(Some(Release {
        version,
        page_url: r.html_url,
        notes: r.body.unwrap_or_default(),
        asset_name: asset.name,
        download_url: asset.browser_download_url,
        size: asset.size,
        sha256,
    }))
}

/// 下载地址只接受 GitHub 自己的 https 地址（防止被篡改的响应把我们引到别处）。
pub fn is_trusted_download(url: &str) -> bool {
    let Some(rest) = url.strip_prefix("https://") else {
        return false;
    };
    let host = rest.split(['/', '?', '#']).next().unwrap_or_default();
    host.eq_ignore_ascii_case("github.com")
        || host.eq_ignore_ascii_case("api.github.com")
        || host
            .to_ascii_lowercase()
            .ends_with(".githubusercontent.com")
}

/// 比当前版本新才返回。
pub fn newer_than_current(release: Option<Release>) -> Option<Release> {
    release.filter(|r| r.version > Version::current())
}

// ---------------------------------------------------------------- 状态文件

/// `update.json`：后台检查的节流记录。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct UpdateState {
    /// 上次成功请求 GitHub 的时间（Unix 秒）
    pub last_check: i64,
    /// 上次看到的最新版本
    pub latest: String,
    /// 上次自动安装失败的版本（同一版本不再自动重试，用户可以在设置里手动更新）
    pub failed: String,
}

impl UpdateState {
    pub fn path() -> io::Result<PathBuf> {
        Ok(crate::paths::data_dir()?.join(STATE_FILE))
    }

    pub fn load(path: &Path) -> Self {
        std::fs::read_to_string(path)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, path: &Path) -> io::Result<()> {
        let json = serde_json::to_string_pretty(self).map_err(io::Error::other)?;
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, json)?;
        std::fs::rename(tmp, path)
    }

    /// 距离上次检查是否已经够久（时钟被调回去也算够久）。
    pub fn due(&self, now: i64) -> bool {
        now - self.last_check >= CHECK_INTERVAL_SECS || now < self.last_check
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(s: &str) -> Version {
        Version::parse(s).unwrap()
    }

    #[test]
    fn version_order() {
        assert!(v("v0.2.0") > v("0.1.9"));
        assert!(v("1.0.0") > v("1.0.0-beta.1"));
        assert!(v("1.0.0-beta.2") > v("1.0.0-beta.1"));
        assert_eq!(v("v1.2"), v("1.2.0"));
        assert_eq!(v("1.2.3+build5"), v("1.2.3"));
        assert!(Version::parse("abc").is_none());
        assert!(Version::parse("1.2.3.4").is_none());
        assert_eq!(v("1.2.3-rc.1").to_string(), "1.2.3-rc.1");
    }

    const SAMPLE: &str = r#"{
        "tag_name": "v9.1.0", "html_url": "https://github.com/Mystic-Stars/echo/releases/tag/v9.1.0",
        "body": "- 修复", "draft": false, "prerelease": false,
        "assets": [
            {"name": "SHA256SUMS.txt", "browser_download_url": "https://x/s", "size": 10},
            {"name": "Echo-Setup-9.1.0.exe",
             "browser_download_url": "https://github.com/Mystic-Stars/echo/releases/download/v9.1.0/Echo-Setup-9.1.0.exe",
             "size": 4200000,
             "digest": "sha256:ABCDEF0123456789abcdef0123456789abcdef0123456789abcdef0123456789"}
        ]}"#;

    #[test]
    fn parse_release() {
        let r = parse_latest(SAMPLE).unwrap().unwrap();
        assert_eq!(r.version, v("9.1.0"));
        assert_eq!(r.asset_name, "Echo-Setup-9.1.0.exe");
        assert_eq!(r.size, 4_200_000);
        assert_eq!(
            r.sha256.as_deref(),
            Some("abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789")
        );
        assert!(is_trusted_download(&r.download_url));
        assert!(newer_than_current(Some(r)).is_some());
    }

    #[test]
    fn skip_prerelease_and_missing_asset() {
        let pre = SAMPLE.replace(r#""prerelease": false"#, r#""prerelease": true"#);
        assert!(parse_latest(&pre).unwrap().is_none());
        let no_asset = SAMPLE.replace("Echo-Setup-9.1.0.exe\"", "Echo-9.1.0.zip\"");
        assert!(parse_latest(&no_asset).unwrap().is_none());
        assert!(parse_latest("{}").is_err());
    }

    #[test]
    fn trusted_hosts() {
        assert!(is_trusted_download(
            "https://objects.githubusercontent.com/github-production-release-asset/1"
        ));
        assert!(!is_trusted_download("http://github.com/a"));
        assert!(!is_trusted_download("https://github.com.evil.io/a"));
        assert!(!is_trusted_download("https://evil.io/github.com"));
    }

    #[test]
    fn throttle() {
        let s = UpdateState {
            last_check: 1_000_000,
            ..Default::default()
        };
        assert!(!s.due(1_000_000 + 3600));
        assert!(s.due(1_000_000 + CHECK_INTERVAL_SECS));
        assert!(s.due(10));
    }
}
