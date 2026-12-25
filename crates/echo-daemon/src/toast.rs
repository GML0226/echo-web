//! WinRT Toast（S4）：`ToastNotificationManager::CreateToastNotifierWithId("Echo.App")` + `XmlDocument`。
//!
//! - AUMID `Echo.App` 由安装包写在开始菜单快捷方式上；daemon 启动时也调用了
//!   `SetCurrentProcessExplicitAppUserModelID`。**没有这个快捷方式时 `Show` 不报错但什么也不显示**，
//!   所以 Toast 只能在安装后验证（见 docs/spikes.md S4）。
//! - 波波插画用 `appLogoOverride`，图片必须是磁盘路径：启动时把嵌入的 PNG 释放到 `%LOCALAPPDATA%\Echo\cache\`。
//! - 点击 Toast 本身和按钮都走**协议激活**（`activationType="protocol"`，`echo://...`），
//!   由 Windows 启动 `Echo.exe "echo://..."`；daemon 不需要 COM 激活器，也不用常驻回调。
//! - 所有错误都吞掉并记日志，Toast 失败绝不影响采集。

use std::path::PathBuf;

use windows::Data::Xml::Dom::XmlDocument;
use windows::UI::Notifications::{ToastNotification, ToastNotificationManager, ToastNotifier};
use windows::Win32::System::WinRT::{RO_INIT_MULTITHREADED, RoInitialize};
use windows::core::HSTRING;

pub const AUMID: &str = "Echo.App";

/// 嵌入的插画（@1x，约 120 px，Toast 头像位 48 px × 最高 250% 缩放够用）。
const ART: [(&str, &[u8]); 4] = [
    (
        "bobo-tea",
        include_bytes!("../../../assets/illustrations/bobo-tea.png"),
    ),
    (
        "bobo-blanket",
        include_bytes!("../../../assets/illustrations/bobo-blanket.png"),
    ),
    (
        "bobo-celebrate",
        include_bytes!("../../../assets/illustrations/bobo-celebrate.png"),
    ),
    (
        "bobo-wave",
        include_bytes!("../../../assets/illustrations/bobo-wave.png"),
    ),
];

/// 文案里的插画名 → 嵌入的 4 张之一（只嵌 4 张以控制体积）。
pub fn art_for(illustration: &str) -> &'static str {
    match illustration {
        "bobo-tea" | "bobo-glasses" | "bobo-idle" => "bobo-tea",
        "bobo-blanket" | "bobo-nap" => "bobo-blanket",
        "bobo-celebrate" | "bobo-surprised" => "bobo-celebrate",
        _ => "bobo-wave",
    }
}

/// Toast 上的按钮。
pub enum Action {
    /// 协议激活：点了启动 `Echo.exe <uri>`
    Protocol { label: String, uri: String },
    /// 系统「关闭」：只收起 Toast
    Dismiss { label: String },
}

pub struct Toast<'a> {
    /// 同类 Toast 用同一个 tag，通知中心里新的替换旧的
    pub tag: &'a str,
    pub title: &'a str,
    pub body: &'a str,
    pub illustration: &'a str,
    /// 点 Toast 本身时的 URI
    pub launch: String,
    pub actions: Vec<Action>,
}

#[derive(Default)]
pub struct Toaster {
    notifier: Option<ToastNotifier>,
    art_dir: Option<PathBuf>,
}

impl Toaster {
    /// 初始化 WinRT（MTA：调用期间不会在主线程里重入消息循环）并释放插画。失败只记日志。
    pub fn init() -> Toaster {
        if let Err(e) = unsafe { RoInitialize(RO_INIT_MULTITHREADED) } {
            // 已经以别的模式初始化过（RPC_E_CHANGED_MODE）也能用
            echo_core::log_warn!("RoInitialize：{e}");
        }
        let art_dir = extract_art();
        let notifier =
            match ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(AUMID)) {
                Ok(n) => Some(n),
                Err(e) => {
                    echo_core::log_warn!("创建 ToastNotifier 失败：{e}");
                    None
                }
            };
        Toaster { notifier, art_dir }
    }

    /// 发一条 Toast，成功返回 `true`。
    pub fn show(&self, t: &Toast<'_>) -> bool {
        let Some(notifier) = &self.notifier else {
            return false;
        };
        let image = self
            .art_dir
            .as_ref()
            .map(|d| d.join(format!("{}.png", art_for(t.illustration))))
            .filter(|p| p.exists());
        let xml = build_xml(t, image.as_ref().map(|p| p.to_string_lossy()).as_deref());
        let r = (|| -> windows::core::Result<()> {
            let doc = XmlDocument::new()?;
            doc.LoadXml(&HSTRING::from(xml.as_str()))?;
            let toast = ToastNotification::CreateToastNotification(&doc)?;
            toast.SetTag(&HSTRING::from(t.tag))?;
            toast.SetGroup(&HSTRING::from("echo"))?;
            notifier.Show(&toast)
        })();
        match r {
            Ok(()) => true,
            Err(e) => {
                echo_core::log_warn!("发送 Toast 失败（{}）：{e}", t.tag);
                false
            }
        }
    }
}

/// 把嵌入的插画写到 `<data_dir>\cache\`（已存在且大小一致就跳过），返回目录。
fn extract_art() -> Option<PathBuf> {
    let dir = echo_core::paths::data_dir().ok()?.join("cache");
    if let Err(e) = std::fs::create_dir_all(&dir) {
        echo_core::log_warn!("创建缓存目录失败：{e}");
        return None;
    }
    for (name, bytes) in ART {
        let path = dir.join(format!("{name}.png"));
        let same = std::fs::metadata(&path).is_ok_and(|m| m.len() == bytes.len() as u64);
        if !same && let Err(e) = std::fs::write(&path, bytes) {
            echo_core::log_warn!("释放插画 {name} 失败：{e}");
        }
    }
    Some(dir)
}

fn esc(s: &str) -> String {
    let mut o = String::with_capacity(s.len() + 8);
    for c in s.chars() {
        match c {
            '&' => o.push_str("&amp;"),
            '<' => o.push_str("&lt;"),
            '>' => o.push_str("&gt;"),
            '"' => o.push_str("&quot;"),
            '\'' => o.push_str("&apos;"),
            c if (c as u32) < 0x20 && c != '\n' && c != '\t' => {}
            c => o.push(c),
        }
    }
    o
}

/// Toast XML（ToastGeneric：标题 + 最多两行正文 + 头像位插画 + 按钮）。
pub fn build_xml(t: &Toast<'_>, image: Option<&str>) -> String {
    let mut lines = t.body.lines().map(str::trim).filter(|l| !l.is_empty());
    let first = lines.next();
    let rest: Vec<&str> = lines.collect();
    let mut x = format!(
        r#"<toast launch="{}" activationType="protocol"><visual><binding template="ToastGeneric"><text>{}</text>"#,
        esc(&t.launch),
        esc(t.title)
    );
    if let Some(l) = first {
        x += &format!("<text>{}</text>", esc(l));
    }
    if !rest.is_empty() {
        x += &format!("<text>{}</text>", esc(&rest.join(" · ")));
    }
    if let Some(p) = image {
        x += &format!(
            r#"<image placement="appLogoOverride" src="file:///{}"/>"#,
            esc(&p.replace('\\', "/"))
        );
    }
    x += "</binding></visual>";
    if !t.actions.is_empty() {
        x += "<actions>";
        for a in t.actions.iter().take(5) {
            x += &match a {
                Action::Protocol { label, uri } => format!(
                    r#"<action content="{}" activationType="protocol" arguments="{}"/>"#,
                    esc(label),
                    esc(uri)
                ),
                Action::Dismiss { label } => format!(
                    r#"<action content="{}" activationType="system" arguments="dismiss"/>"#,
                    esc(label)
                ),
            };
        }
        x += "</actions>";
    }
    x += "</toast>";
    x
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn xml_escapes_and_lists_actions() {
        let t = Toast {
            tag: "sedentary",
            title: "歇一会儿 <吧>",
            body: "第一行 & 更多\n第二行\n第三行",
            illustration: "bobo-glasses",
            launch: "echo://open/home".into(),
            actions: vec![
                Action::Protocol {
                    label: "稍后提醒".into(),
                    uri: "echo://snooze/sedentary?minutes=10&x=1".into(),
                },
                Action::Dismiss {
                    label: "好的".into(),
                },
            ],
        };
        let x = build_xml(&t, Some(r"C:\Users\a b\Echo\cache\bobo-tea.png"));
        assert!(x.starts_with(r#"<toast launch="echo://open/home" activationType="protocol">"#));
        assert!(x.contains("<text>歇一会儿 &lt;吧&gt;</text>"));
        assert!(x.contains("<text>第一行 &amp; 更多</text><text>第二行 · 第三行</text>"));
        assert!(x.contains(r#"src="file:///C:/Users/a b/Echo/cache/bobo-tea.png""#));
        assert!(x.contains(r#"arguments="echo://snooze/sedentary?minutes=10&amp;x=1""#));
        assert!(x.contains(r#"activationType="system" arguments="dismiss""#));
        assert!(x.ends_with("</actions></toast>"));
    }

    #[test]
    fn art_mapping_covers_all_copy() {
        assert_eq!(art_for("bobo-glasses"), "bobo-tea");
        assert_eq!(art_for("bobo-nap"), "bobo-blanket");
        assert_eq!(art_for("whatever"), "bobo-wave");
        for (name, bytes) in ART {
            assert_eq!(art_for(name), name);
            assert_eq!(&bytes[1..4], b"PNG");
        }
    }
}
