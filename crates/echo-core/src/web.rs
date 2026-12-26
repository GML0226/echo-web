//! 浏览器网页统计的纯逻辑：URL 清洗、扩展消息解析、SQLite 聚合查询。
//!
//! 隐私边界：只保留 `http` / `https` 页面的域名、去掉 query 与 fragment 的 URL、可选标题和时长，
//! 以及用于排行显示的站点名称和图标；
//! 不保存页面内容、输入、Cookie 或完整浏览历史。数据只来自本机扩展的 WebSocket。

use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;

use rusqlite::{Connection, params};
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};
use url::Url;

use crate::model::TimeRange;

/// 默认的本机回环端口；Echo Web Time 扩展默认连接它。
pub const DEFAULT_PORT: u16 = 19808;
/// 单条网页片段的最长时长（6 小时），挡住异常/伪造数据。
pub const MAX_EVENT_DURATION_SECS: i64 = 6 * 3600;
/// 允许的时钟超前后缀（秒）。
pub const MAX_FUTURE_SKEW_SECS: i64 = 300;
pub const MAX_URL_LEN: usize = 2048;
pub const MAX_TITLE_CHARS: usize = 300;
pub const MAX_EVENT_ID_CHARS: usize = 128;
pub const MAX_BROWSER_CHARS: usize = 32;
pub const MAX_ICON_BASE64_CHARS: usize = 96 * 1024;
const MAX_SITE_NAME_CHARS: usize = 80;

/// 常见二级公共后缀：命中时主域名取三段（`example.com.cn`），否则取两段（`example.com`）。
const MULTI_PART_SUFFIXES: &[&str] = &[
    "com.cn", "net.cn", "org.cn", "gov.cn", "edu.cn", "ac.cn",
    "com.hk", "com.tw", "co.uk", "org.uk", "co.jp", "ne.jp", "or.jp",
    "com.au", "net.au", "co.nz", "com.sg", "com.my", "co.kr",
    "com.br", "com.mx", "co.in", "com.ru", "com.tr", "com.sa",
    "com.ae", "co.za", "com.ar", "com.co", "com.pe", "com.ve",
    "com.ua", "com.pl", "co.il", "com.es", "com.fr", "com.de",
];

/// 页面所属的「主域名」：同一主域名下的子域名合并统计。
///
/// 按常见二级后缀做保守处理（不是完整 Public Suffix List）：`cn.bing.com` → `bing.com`，
/// `bbs.nga.cn` → `nga.cn`，`www.example.com.cn` → `example.com.cn`；IP 原样返回。
pub fn registrable_domain(host: &str) -> String {
    let host = host.trim().trim_end_matches('.').to_ascii_lowercase();
    if host.is_empty() {
        return host;
    }
    if host.parse::<std::net::IpAddr>().is_ok() {
        return host;
    }
    let labels: Vec<&str> = host.split('.').filter(|label| !label.is_empty()).collect();
    if labels.len() <= 2 {
        return labels.join(".");
    }
    let last_two = format!(
        "{}.{}",
        labels[labels.len() - 2],
        labels[labels.len() - 1]
    );
    if labels.len() >= 3 && MULTI_PART_SUFFIXES.contains(&last_two.as_str()) {
        format!("{}.{}", labels[labels.len() - 3], last_two)
    } else {
        last_two
    }
}

/// 已清洗、可落库的网页片段。`end_ts = start_ts + duration`。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WebSpan {
    pub event_id: String,
    pub domain: String,
    pub title: String,
    pub url: String,
    pub start_ts: i64,
    pub end_ts: i64,
    pub duration: i64,
    pub browser: String,
    pub source: String,
}

/// 从扩展消息里解析出的原始片段，尚未校验和清洗。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WebEventDraft {
    pub event_id: Option<String>,
    pub url: String,
    pub title: String,
    pub start_ts: i64,
    pub duration: i64,
    pub browser: String,
    pub source: String,
}

/// 扩展上报的网站图标（PNG 的 base64），按主域名去重。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WebIconDraft {
    pub domain: String,
    pub png_base64: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WebSiteName {
    pub host: String,
    pub domain: String,
    pub name: String,
    pub primary_host: bool,
}

/// Echo Web Time 的新协议消息；同时兼容 Tai Sentry 的旧格式。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WebClientMessage {
    Hello {
        token: String,
        browser: String,
        client_id: String,
        version: String,
    },
    Ping,
    Events(Vec<WebEventDraft>),
    Icons(Vec<WebIconDraft>),
    SiteName(WebSiteName),
    Unknown,
}

fn string_field(obj: &Map<String, Value>, key: &str) -> String {
    obj.get(key)
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string()
}

fn i64_field(obj: &Map<String, Value>, key: &str) -> Option<i64> {
    let value = obj.get(key)?;
    if let Some(i) = value.as_i64() {
        return Some(i);
    }
    value
        .as_f64()
        .filter(|f| f.is_finite())
        .map(|f| f as i64)
}

fn parse_page(obj: &Map<String, Value>) -> Option<WebEventDraft> {
    let url = string_field(obj, "url");
    if url.trim().is_empty() {
        return None;
    }
    Some(WebEventDraft {
        event_id: Some(string_field(obj, "eventId")).filter(|s| !s.trim().is_empty()),
        url,
        title: string_field(obj, "title"),
        start_ts: i64_field(obj, "startTs")?,
        duration: i64_field(obj, "duration")?,
        browser: string_field(obj, "browser"),
        source: "echo-web-time".into(),
    })
}

fn parse_legacy(obj: &Map<String, Value>) -> Option<WebEventDraft> {
    let url = string_field(obj, "Url");
    if url.trim().is_empty() {
        return None;
    }
    Some(WebEventDraft {
        event_id: None,
        url,
        title: string_field(obj, "Title"),
        start_ts: i64_field(obj, "ActiveTime")?,
        duration: i64_field(obj, "Duration")?,
        browser: String::new(),
        source: "tai-sentry".into(),
    })
}

fn parse_site_name(obj: &Map<String, Value>) -> Option<WebSiteName> {
    let host = obj.get("host")?.as_str()?.trim().trim_end_matches('.');
    if host.is_empty() || host.len() > 253 || host.contains(['/', '\\', '?', '#', '@', '%']) {
        return None;
    }
    let host = url::Host::parse(host).ok()?.to_string();
    let domain = registrable_domain(&host);
    let name = sanitize_title(obj.get("name")?.as_str()?)
        .chars()
        .filter(|&ch| !matches!(ch, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}'))
        .take(MAX_SITE_NAME_CHARS)
        .collect::<String>();
    let name = name.trim();
    if name.is_empty() || name.eq_ignore_ascii_case(&host) || name.eq_ignore_ascii_case(&domain) {
        return None;
    }
    Some(WebSiteName {
        primary_host: host == domain || host.strip_prefix("www.") == Some(domain.as_str()),
        host,
        domain,
        name: name.into(),
    })
}

/// 解析一条来自扩展的文本消息。非法/不认识的消息返回 [`WebClientMessage::Unknown`]。
pub fn parse_client_message(text: &str) -> WebClientMessage {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return WebClientMessage::Unknown;
    }
    if trimmed == "ping" {
        return WebClientMessage::Ping;
    }
    let Ok(value) = serde_json::from_str::<Value>(trimmed) else {
        return WebClientMessage::Unknown;
    };
    let Some(obj) = value.as_object() else {
        return WebClientMessage::Unknown;
    };
    match obj.get("type").and_then(Value::as_str).unwrap_or("") {
        "hello" => WebClientMessage::Hello {
            token: string_field(obj, "token"),
            browser: sanitize_short(&string_field(obj, "browser"), MAX_BROWSER_CHARS),
            client_id: string_field(obj, "clientId"),
            version: string_field(obj, "version"),
        },
        "ping" => WebClientMessage::Ping,
        "site_name" => parse_site_name(obj)
            .map_or(WebClientMessage::Unknown, WebClientMessage::SiteName),
        "page" => parse_page(obj).map_or(WebClientMessage::Unknown, |d| {
            WebClientMessage::Events(vec![d])
        }),
        "events" => {
            let Some(list) = obj.get("events").and_then(Value::as_array) else {
                return WebClientMessage::Unknown;
            };
            let events = list
                .iter()
                .filter_map(|v| v.as_object().and_then(parse_page))
                .collect();
            WebClientMessage::Events(events)
        }
        "icons" => {
            let Some(list) = obj.get("icons").and_then(Value::as_array) else {
                return WebClientMessage::Unknown;
            };
            let icons = list
                .iter()
                .take(16)
                .filter_map(|value| {
                    let icon = value.as_object()?;
                    let domain = registrable_domain(&string_field(icon, "domain"));
                    let png = string_field(icon, "png");
                    if domain.is_empty()
                        || png.is_empty()
                        || png.len() > MAX_ICON_BASE64_CHARS
                    {
                        return None;
                    }
                    Some(WebIconDraft {
                        domain,
                        png_base64: png,
                    })
                })
                .collect::<Vec<_>>();
            WebClientMessage::Icons(icons)
        }
        "" if obj.contains_key("Url") || obj.contains_key("ActiveTime") => parse_legacy(obj)
            .map_or(WebClientMessage::Unknown, |d| {
                WebClientMessage::Events(vec![d])
            }),
        _ => WebClientMessage::Unknown,
    }
}

/// 清洗后的 URL：只保留协议、主机、端口和路径。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NormalizedWebUrl {
    /// 用于聚合的域名：小写、去掉末尾点与前导 `www.`。
    pub domain: String,
    /// 去掉 userinfo、query 和 fragment 后的页面地址。
    pub clean_url: String,
}

/// 只接受 `http` / `https`，并丢掉 query、fragment 与 userinfo。
pub fn normalize_url(raw: &str) -> Option<NormalizedWebUrl> {
    let parsed = Url::parse(raw.trim()).ok()?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return None;
    }
    let host = parsed.host_str()?.trim_end_matches('.').to_ascii_lowercase();
    if host.is_empty() {
        return None;
    }
    let domain = host.strip_prefix("www.").unwrap_or(&host).to_string();
    if domain.is_empty() {
        return None;
    }
    let mut clean_url = String::from(parsed.scheme());
    clean_url.push_str("://");
    clean_url.push_str(&host);
    if let Some(port) = parsed.port() {
        let _ = write!(clean_url, ":{port}");
    }
    let path = parsed.path();
    clean_url.push_str(if path.is_empty() { "/" } else { path });
    if clean_url.len() > MAX_URL_LEN {
        return None;
    }
    Some(NormalizedWebUrl { domain, clean_url })
}

/// 去掉控制字符、折叠空白，并按字符数截断标题。
pub fn sanitize_title(raw: &str) -> String {
    let mut out = String::new();
    let mut count = 0usize;
    let mut last_space = false;
    for ch in raw.chars() {
        let ch = if ch.is_control() { ' ' } else { ch };
        if ch.is_whitespace() {
            if !out.is_empty() && !last_space {
                out.push(' ');
                last_space = true;
            }
        } else {
            if count >= MAX_TITLE_CHARS {
                break;
            }
            out.push(ch);
            last_space = false;
            count += 1;
        }
    }
    out.trim_end().to_string()
}

fn sanitize_short(raw: &str, max_chars: usize) -> String {
    let mut out = String::new();
    for ch in raw.trim().chars() {
        if ch.is_control() {
            continue;
        }
        if out.chars().count() >= max_chars {
            break;
        }
        out.push(ch);
    }
    out
}

fn clean_event_id(raw: &str) -> Option<String> {
    let id = sanitize_short(raw, MAX_EVENT_ID_CHARS);
    (!id.is_empty()).then_some(id)
}

/// 旧 Tai Sentry 协议没有事件 ID；用内容生成稳定 ID，让断线重发保持幂等。
fn deterministic_event_id(
    domain: &str,
    url: &str,
    start_ts: i64,
    duration: i64,
    source: &str,
) -> String {
    let mut hasher = Sha256::new();
    hasher.update(domain.as_bytes());
    hasher.update(b"\n");
    hasher.update(url.as_bytes());
    hasher.update(b"\n");
    hasher.update(start_ts.to_string().as_bytes());
    hasher.update(b"\n");
    hasher.update(duration.to_string().as_bytes());
    hasher.update(b"\n");
    hasher.update(source.as_bytes());
    let digest = hasher.finalize();
    let mut hex = String::with_capacity(32);
    for byte in &digest[..16] {
        let _ = write!(hex, "{byte:02x}");
    }
    format!("legacy-{hex}")
}

/// 校验并清洗一条片段；不合法（非 http/https、时长异常、未来时间、URL 过长）返回 `None`。
pub fn make_span(draft: &WebEventDraft, now: i64, store_title: bool) -> Option<WebSpan> {
    if !(1..=MAX_EVENT_DURATION_SECS).contains(&draft.duration) {
        return None;
    }
    if draft.start_ts <= 0 || draft.start_ts > now.saturating_add(MAX_FUTURE_SKEW_SECS) {
        return None;
    }
    let normalized = normalize_url(&draft.url)?;
    let end_ts = draft.start_ts.checked_add(draft.duration)?;
    let source = if draft.source.trim().is_empty() {
        "unknown"
    } else {
        draft.source.trim()
    };
    let browser = sanitize_short(&draft.browser, MAX_BROWSER_CHARS);
    let title = if store_title {
        sanitize_title(&draft.title)
    } else {
        String::new()
    };
    let event_id = draft
        .event_id
        .as_deref()
        .and_then(clean_event_id)
        .unwrap_or_else(|| {
            deterministic_event_id(
                &normalized.domain,
                &normalized.clean_url,
                draft.start_ts,
                draft.duration,
                source,
            )
        });
    Some(WebSpan {
        event_id,
        domain: normalized.domain,
        title,
        url: normalized.clean_url,
        start_ts: draft.start_ts,
        end_ts,
        duration: draft.duration,
        browser,
        source: source.to_string(),
    })
}

// ---------------------------------------------------------------- 聚合

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WebSiteUsage {
    pub domain: String,
    pub secs: i64,
    /// 该域名下出现过的不同（已清洗）页面地址数量。
    pub pages: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WebPageUsage {
    pub url: String,
    pub domain: String,
    pub title: String,
    pub secs: i64,
    pub last_seen: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WebSeriesBucket {
    pub label: String,
    pub secs: i64,
}

/// 一段时间内的网站统计。`series` 与调用方传入的 buckets 一一对应。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WebSummary {
    pub range: TimeRange,
    pub total_secs: i64,
    pub site_count: usize,
    pub event_count: usize,
    pub sites: Vec<WebSiteUsage>,
    pub pages: Vec<WebPageUsage>,
    pub series: Vec<WebSeriesBucket>,
}

struct SiteAcc {
    secs: i64,
    pages: HashSet<String>,
}

struct PageAcc {
    domain: String,
    title: String,
    secs: i64,
    last_seen: i64,
}

/// 读出与 `range` 有交集的 `web_span`，裁剪后按域名 / 页面聚合，并把时长分配到各时间段。
/// 每个片段最多 60 秒左右；跨日界线或小时线的部分按实际重叠秒数计算。
pub fn summary(
    conn: &Connection,
    range: TimeRange,
    buckets: &[(String, TimeRange)],
) -> rusqlite::Result<WebSummary> {
    let mut sites: HashMap<String, SiteAcc> = HashMap::new();
    let mut pages: HashMap<String, PageAcc> = HashMap::new();
    let mut series_secs = vec![0i64; buckets.len()];
    let mut total_secs = 0i64;
    let mut event_count = 0usize;

    if !range.is_empty() {
        let mut stmt = conn.prepare_cached(
            "SELECT domain, title, url, start_ts, end_ts
             FROM web_span
             WHERE end_ts > ?1 AND start_ts < ?2
             ORDER BY start_ts, event_id",
        )?;
        let mut rows = stmt.query(params![range.start, range.end])?;
        while let Some(row) = rows.next()? {
            let domain: String = row.get(0)?;
            let title: String = row.get(1)?;
            let url: String = row.get(2)?;
            let start_ts: i64 = row.get(3)?;
            let end_ts: i64 = row.get(4)?;
            let Some((clipped_start, clipped_end)) = range.clip(start_ts, end_ts) else {
                continue;
            };
            let secs = clipped_end - clipped_start;
            if secs <= 0 {
                continue;
            }
            total_secs += secs;
            event_count += 1;

            let site = sites
                .entry(registrable_domain(&domain))
                .or_insert_with(|| SiteAcc {
                secs: 0,
                pages: HashSet::new(),
                });
            site.secs += secs;
            site.pages.insert(url.clone());

            let page = pages.entry(url.clone()).or_insert_with(|| PageAcc {
                domain: domain.clone(),
                title: title.clone(),
                secs: 0,
                last_seen: start_ts,
            });
            page.secs += secs;
            if start_ts >= page.last_seen {
                page.last_seen = start_ts;
                if !title.is_empty() {
                    page.title = title;
                }
            } else if page.title.is_empty() && !title.is_empty() {
                page.title = title;
            }

            for (index, (_, bucket)) in buckets.iter().enumerate() {
                series_secs[index] += bucket.overlap(clipped_start, clipped_end);
            }
        }
    }

    let mut site_rows: Vec<WebSiteUsage> = sites
        .into_iter()
        .map(|(domain, acc)| WebSiteUsage {
            domain,
            secs: acc.secs,
            pages: acc.pages.len(),
        })
        .collect();
    site_rows.sort_by(|a, b| b.secs.cmp(&a.secs).then_with(|| a.domain.cmp(&b.domain)));

    let mut page_rows: Vec<WebPageUsage> = pages
        .into_iter()
        .map(|(url, acc)| WebPageUsage {
            url,
            domain: acc.domain,
            title: acc.title,
            secs: acc.secs,
            last_seen: acc.last_seen,
        })
        .collect();
    page_rows.sort_by(|a, b| {
        b.secs
            .cmp(&a.secs)
            .then_with(|| b.last_seen.cmp(&a.last_seen))
            .then_with(|| a.url.cmp(&b.url))
    });

    let series = buckets
        .iter()
        .zip(series_secs)
        .map(|((label, _), secs)| WebSeriesBucket {
            label: label.clone(),
            secs,
        })
        .collect();

    Ok(WebSummary {
        range,
        total_secs,
        site_count: site_rows.len(),
        event_count,
        sites: site_rows,
        pages: page_rows,
        series,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Db;

    fn draft(url: &str, title: &str, start_ts: i64, duration: i64) -> WebEventDraft {
        WebEventDraft {
            event_id: None,
            url: url.into(),
            title: title.into(),
            start_ts,
            duration,
            browser: String::new(),
            source: "tai-sentry".into(),
        }
    }

    #[test]
    fn normalizes_url_without_query_fragment_or_userinfo() {
        let u = normalize_url("https://user:pass@www.Example.com:8443/a/b?q=secret#frag").unwrap();
        assert_eq!(u.domain, "example.com");
        assert_eq!(u.clean_url, "https://www.example.com:8443/a/b");
        let root = normalize_url("http://example.org").unwrap();
        assert_eq!(root.domain, "example.org");
        assert_eq!(root.clean_url, "http://example.org/");
        assert!(normalize_url("file:///C:/secret.txt").is_none());
        assert!(normalize_url("chrome://history").is_none());
        assert!(normalize_url("javascript:alert(1)").is_none());
    }

    #[test]
    fn parses_new_and_legacy_messages() {
        let new = parse_client_message(
            r#"{"type":"page","eventId":"e1","url":"https://example.com/a?q=1","title":"A","startTs":100,"duration":60}"#,
        );
        let WebClientMessage::Events(events) = new else {
            panic!("expected events");
        };
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].event_id.as_deref(), Some("e1"));
        assert_eq!(events[0].source, "echo-web-time");

        let legacy = parse_client_message(
            r#"{"Url":"https://example.com/x","Title":"X","Icon":"https://example.com/i.png","Duration":42,"ActiveTime":1000}"#,
        );
        let WebClientMessage::Events(events) = legacy else {
            panic!("expected legacy event");
        };
        assert_eq!(events[0].duration, 42);
        assert_eq!(events[0].start_ts, 1000);
        assert_eq!(events[0].source, "tai-sentry");
        assert!(events[0].event_id.is_none());

        assert_eq!(parse_client_message("ping"), WebClientMessage::Ping);
        assert_eq!(parse_client_message(r#"{"type":"ping"}"#), WebClientMessage::Ping);
        assert_eq!(parse_client_message("not json"), WebClientMessage::Unknown);
    }

    #[test]
    fn groups_subdomains_under_registrable_domain() {
        assert_eq!(registrable_domain("cn.bing.com"), "bing.com");
        assert_eq!(registrable_domain("mail.google.com"), "google.com");
        assert_eq!(registrable_domain("bbs.nga.cn"), "nga.cn");
        assert_eq!(registrable_domain("www.example.com.cn"), "example.com.cn");
        assert_eq!(registrable_domain("a.b.example.co.uk"), "example.co.uk");
        assert_eq!(registrable_domain("example.com"), "example.com");
        assert_eq!(registrable_domain("localhost"), "localhost");
        assert_eq!(registrable_domain("127.0.0.1"), "127.0.0.1");
    }

    #[test]
    fn parses_icon_messages_and_normalizes_domain() {
        let parsed = parse_client_message(
            r#"{"type":"icons","icons":[{"domain":"mail.google.com","png":"iVBORw0KGgo="},{"domain":"","png":"x"}]}"#,
        );
        let WebClientMessage::Icons(icons) = parsed else {
            panic!("expected icons");
        };
        assert_eq!(icons.len(), 1);
        assert_eq!(icons[0].domain, "google.com");
        assert_eq!(icons[0].png_base64, "iVBORw0KGgo=");
    }

    #[test]
    fn parses_site_names_and_distinguishes_the_primary_host() {
        let site = parse_client_message(r#"{"type":"site_name","host":"www.example.co.uk","name":"  示例\n 网站  "}"#);
        assert_eq!(site, WebClientMessage::SiteName(WebSiteName {
            host: "www.example.co.uk".into(),
            domain: "example.co.uk".into(),
            name: "示例 网站".into(),
            primary_host: true,
        }));
        let site = parse_client_message(r#"{"type":"site_name","host":"docs.example.co.uk","name":"示例文档"}"#);
        assert!(matches!(site, WebClientMessage::SiteName(WebSiteName { primary_host: false, .. })));
        for invalid in [
            r#"{"type":"site_name","host":"example.com/page","name":"示例"}"#,
            r#"{"type":"site_name","host":"www.example.com","name":"example.com"}"#,
            r#"{"type":"site_name","host":"example.com","name":"  "}"#,
        ] {
            assert_eq!(parse_client_message(invalid), WebClientMessage::Unknown);
        }
    }

    #[test]
    fn make_span_validates_and_strips_private_parts() {
        let now = 1_800_000_000;
        let mut d = draft(
            "https://www.example.com/search?q=private#top",
            "  Hello\n  world  ",
            now - 60,
            60,
        );
        let span = make_span(&d, now, true).unwrap();
        assert_eq!(span.domain, "example.com");
        assert_eq!(span.url, "https://www.example.com/search");
        assert_eq!(span.title, "Hello world");
        assert_eq!(span.end_ts, now);
        assert!(span.event_id.starts_with("legacy-"));

        // 同内容旧协议重发得到同一个 ID；关闭标题后不保存标题
        let again = make_span(&d, now, false).unwrap();
        assert_eq!(span.event_id, again.event_id);
        assert_eq!(again.title, "");

        d.event_id = Some(" echo-123 ".into());
        assert_eq!(make_span(&d, now, true).unwrap().event_id, "echo-123");
        assert!(make_span(&draft("https://example.com", "", now - 10, 0), now, true).is_none());
        assert!(make_span(&draft("https://example.com", "", now + 10_000, 60), now, true).is_none());
        assert!(make_span(&draft("ftp://example.com/a", "", now - 10, 10), now, true).is_none());
    }

    #[test]
    fn summary_clips_and_aggregates_by_bucket() {
        let mut db = Db::open_in_memory().unwrap();
        let now = 1_800_000_000;
        let spans = vec![
            make_span(&draft("https://example.com/a", "A", 90, 60), now, true).unwrap(),
            make_span(&draft("https://example.com/b", "B", 150, 30), now, true).unwrap(),
            make_span(&draft("https://other.org/c", "C", 195, 35), now, true).unwrap(),
        ];
        assert_eq!(db.insert_web_spans(&spans, 250).unwrap(), 3);
        assert_eq!(db.insert_web_spans(&spans, 251).unwrap(), 0);

        let range = TimeRange::new(100, 200);
        let buckets = vec![
            ("a".into(), TimeRange::new(100, 130)),
            ("b".into(), TimeRange::new(130, 160)),
            ("c".into(), TimeRange::new(160, 200)),
        ];
        let s = summary(db.conn(), range, &buckets).unwrap();
        assert_eq!(s.total_secs, 85);
        assert_eq!(s.event_count, 3);
        assert_eq!(s.site_count, 2);
        assert_eq!(s.sites[0].domain, "example.com");
        assert_eq!(s.sites[0].secs, 80);
        assert_eq!(s.sites[0].pages, 2);
        assert_eq!(s.sites[1].domain, "other.org");
        assert_eq!(s.sites[1].secs, 5);
        assert_eq!(s.pages[0].url, "https://example.com/a");
        assert_eq!(s.pages[0].secs, 50);
        assert_eq!(s.series.iter().map(|b| b.secs).collect::<Vec<_>>(), vec![30, 30, 25]);
    }
}
