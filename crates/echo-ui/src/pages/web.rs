//! 网站统计页：日 / 周 / 月切换、日期导航、主域名排行、时间分布与页面明细。
//!
//! 数据口径：网页时长是浏览器应用时长的子集，单独展示，不参与「屏幕使用」总时长；
//! 同一主域名下的子域名合并统计（例如 `cn.bing.com` 与 `www.bing.com` 都算 `bing.com`）。
//! 可见时读取后台连接状态，网站记录或站点资料变化后才重新查询期间统计。

#[path = "home/png.rs"]
#[allow(
    clippy::duplicate_mod,
    reason = "主页的 png 模块是私有的，这里按路径复用同一份解码器"
)]
mod png;

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::time::Duration;

use echo_core::daytime::{self, ConfiguredTz, DayStart, TimeZone};
use echo_core::ipc::{DaemonStatus, Request, Response};
use echo_core::model::TimeRange;
use echo_core::web;
use slint::{ComponentHandle, Image, ModelRc, Rgba8Pixel, SharedPixelBuffer, VecModel};
use time::Date;

use super::screen::period::{Mode, Period, weekday_name};
use crate::app::AppCtx;
use crate::clock::now_unix;
use crate::ipc_client::{DEFAULT_TIMEOUT, request};
use crate::{AppWindow, Page, Router, WebBar, WebData, WebPageRow, WebSiteRow, WebStat};

const SITE_STEP: usize = 8;
const PAGE_STEP: usize = 10;
const STATUS_INTERVAL: Duration = Duration::from_secs(5);

struct Bucket {
    range: TimeRange,
    /// 完整标签，用于 tooltip 和「最活跃」说明
    label: String,
    /// 坐标轴上的短标签
    axis: String,
    /// 最活跃统计的补充说明（周：月日；月：星期；日：空）
    detail: String,
    show_axis: bool,
}

struct WebState {
    ui: slint::Weak<AppWindow>,
    ctx: Rc<AppCtx>,
    period: Cell<Period>,
    last_day: Cell<Date>,
    timer: slint::Timer,
    status_pending: Cell<bool>,
    data_revision: Cell<Option<(u32, i64, u64)>>,
    last_query_at: Cell<i64>,
    selected_site: RefCell<String>,
    site_limit: Cell<usize>,
    page_limit: Cell<usize>,
    view: RefCell<Option<WebView>>,
    sites: Rc<VecModel<WebSiteRow>>,
    pages: Rc<VecModel<WebPageRow>>,
    series: Rc<VecModel<WebBar>>,
    site_identities: RefCell<HashMap<String, SiteIdentity>>,
}

#[derive(Default)]
struct SiteIdentity {
    name: Option<String>,
    icon: Option<(Vec<u8>, Image)>,
}

struct WebView {
    summary: web::WebSummary,
    today: Date,
    start: DayStart,
    tz: ConfiguredTz,
}

thread_local! {
    /// 页面状态需要活到进程结束；回调与定时器只持有 Weak，避免和 timer 形成引用环。
    static STATE: RefCell<Option<Rc<WebState>>> = const { RefCell::new(None) };
}

pub fn setup(ui: &AppWindow, ctx: &Rc<AppCtx>) {
    let today = today(ctx);
    let state = Rc::new(WebState {
        ui: ui.as_weak(),
        ctx: ctx.clone(),
        period: Cell::new(Period::containing(Mode::Week, today)),
        last_day: Cell::new(today),
        timer: slint::Timer::default(),
        status_pending: Cell::new(false),
        data_revision: Cell::new(None),
        last_query_at: Cell::new(0),
        selected_site: RefCell::default(),
        site_limit: Cell::new(SITE_STEP),
        page_limit: Cell::new(PAGE_STEP),
        view: RefCell::default(),
        sites: Rc::new(VecModel::default()),
        pages: Rc::new(VecModel::default()),
        series: Rc::new(VecModel::default()),
        site_identities: RefCell::new(HashMap::new()),
    });
    STATE.with(|slot| *slot.borrow_mut() = Some(state.clone()));

    let d = ui.global::<WebData>();
    d.set_sites(ModelRc::from(state.sites.clone()));
    d.set_pages(ModelRc::from(state.pages.clone()));
    d.set_series(ModelRc::from(state.series.clone()));
    state.sync_header();
    state.apply_status(None, true);

    {
        let weak = Rc::downgrade(&state);
        d.on_select_mode(move |index| {
            if let Some(state) = weak.upgrade() {
                let mode = Mode::from_index(index);
                let anchor = state.anchor_for_mode();
                state.navigate(Period::containing(mode, anchor));
            }
        });
    }
    {
        let weak = Rc::downgrade(&state);
        d.on_prev(move || {
            if let Some(state) = weak.upgrade() {
                state.navigate(state.period.get().prev());
            }
        });
    }
    {
        let weak = Rc::downgrade(&state);
        d.on_next(move || {
            if let Some(state) = weak.upgrade() {
                let next = state.period.get().next();
                if next.first <= state.today() {
                    state.navigate(next);
                }
            }
        });
    }
    {
        let weak = Rc::downgrade(&state);
        d.on_go_today(move || {
            if let Some(state) = weak.upgrade() {
                let mode = state.period.get().mode;
                state.navigate(Period::containing(mode, state.today()));
            }
        });
    }

    {
        let weak = Rc::downgrade(&state);
        d.on_select_site(move |domain| {
            if let Some(s) = weak.upgrade() {
                let next = if s.selected_site.borrow().as_str() == domain.as_str() {
                    String::new()
                } else {
                    domain.to_string()
                };
                s.selected_site.replace(next);
                s.page_limit.set(PAGE_STEP);
                s.render_rows();
            }
        });
    }
    {
        let weak = Rc::downgrade(&state);
        d.on_more_sites(move || {
            if let Some(s) = weak.upgrade() {
                s.site_limit.set(s.site_limit.get() + SITE_STEP);
                s.render_rows();
            }
        });
    }
    {
        let weak = Rc::downgrade(&state);
        d.on_more_pages(move || {
            if let Some(s) = weak.upgrade() {
                s.page_limit.set(s.page_limit.get() + PAGE_STEP);
                s.render_rows();
            }
        });
    }
    {
        let weak = Rc::downgrade(&state);
        d.on_refresh(move || {
            if let Some(s) = weak.upgrade() {
                s.follow_today();
                s.refresh();
                s.request_status();
            }
        });
    }

    {
        let weak = Rc::downgrade(&state);
        ctx.on_page_shown(move |page| {
            let Some(state) = weak.upgrade() else { return };
            if page != Page::Web {
                state.timer.stop();
                return;
            }
            state.follow_today();
            state.refresh();
            state.request_status();
            let weak = Rc::downgrade(&state);
            state.timer.start(slint::TimerMode::Repeated, STATUS_INTERVAL, move || {
                if super::home::window_visible()
                    && let Some(state) = weak.upgrade()
                {
                    state.request_status();
                }
            });
        });
    }
}

fn today(ctx: &AppCtx) -> Date {
    let cfg = ctx.config();
    daytime::logical_day(
        now_unix(),
        cfg.day_start(),
        &cfg.record.time_zone(),
    )
}

impl WebState {
    fn today(&self) -> Date {
        today(&self.ctx)
    }

    /// 切换日 / 周 / 月时的锚点：当前期间包含今天就用今天，否则用期间第一天。
    fn anchor_for_mode(&self) -> Date {
        let t = today(&self.ctx);
        let p = self.period.get();
        if p.contains(t) { t } else { p.first }
    }

    fn follow_today(&self) {
        let t = today(&self.ctx);
        let old = self.last_day.replace(t);
        let p = self.period.get();
        if t != old && p.contains(old) {
            self.period.set(Period::containing(p.mode, t));
        }
        self.sync_header();
    }

    fn request_status(&self) {
        if self.status_pending.replace(true) {
            return;
        }
        self.ctx.pipe.enqueue(|pipe| {
            let status = match request(pipe, &Request::Status, DEFAULT_TIMEOUT) {
                Ok(Response::Status(status)) => Some(status),
                _ => None,
            };
            let _ = slint::invoke_from_event_loop(move || {
                STATE.with(|slot| {
                    if let Some(s) = slot.borrow().as_ref() {
                        s.status_pending.set(false);
                        s.receive_status(status);
                    }
                });
            });
        });
    }

    fn receive_status(&self, status: Option<DaemonStatus>) {
        let Some(ui) = self.ui.upgrade() else { return };
        if ui.global::<Router>().get_current() != Page::Web || !super::home::window_visible() {
            return;
        }
        self.apply_status(status.as_ref(), false);
        let old_period = self.period.get();
        let old_day = self.last_day.get();
        self.follow_today();

        let revision = status.as_ref().and_then(|s| {
            s.web.as_ref().map(|web| (s.pid, s.started_at, web.data_revision))
        });
        let data_changed = revision.is_some() && revision != self.data_revision.get();
        let legacy_due = status.is_some() && revision.is_none()
            && now_unix().abs_diff(self.last_query_at.get()) >= 15;
        if data_changed || legacy_due || old_period != self.period.get() || old_day != self.last_day.get() {
            if self.refresh() {
                self.data_revision.set(revision);
            }
        }
    }

    fn apply_status(&self, status: Option<&DaemonStatus>, checking: bool) {
        let Some(ui) = self.ui.upgrade() else { return };
        let d = ui.global::<WebData>();
        let cfg = self.ctx.config();
        let port = cfg.web.listen_port();
        let (label, detail, tone) = if !cfg.web.enabled {
            ("网站统计已关闭", "在记录设置中开启后，Echo 会接收浏览器扩展的网页停留时间。".into(), 0)
        } else if let Some(s) = status {
            match &s.web {
                None => ("后台已运行", "可在浏览器的 Echo Web Time 扩展中查看连接。".into(), 0),
                Some(web) if !web.listening => ("网站服务未启动", format!("本机端口 {port} 没有启动网站统计服务，请检查记录设置。"), 2),
                Some(web) if web.connections == 0 => ("等待浏览器连接", format!("在浏览器加载 Echo Web Time，连接 127.0.0.1:{port}。"), 2),
                Some(web) if !web.active => ("记录已暂停", format!("{} 个浏览器连接仍在线，Echo 恢复记录后会继续计时。", web.connections), 2),
                Some(web) => ("浏览器已连接", format!("{} 个连接 · 切换页面时结算，持续停留约每分钟更新。", web.connections), 1),
            }
        } else if checking {
            ("正在检查连接", format!("Echo Web Time 本机端口 {port}。"), 0)
        } else {
            ("Echo 后台未运行", "从主页启动后台后，浏览器扩展会自动重连。".into(), 2)
        };
        d.set_enabled(cfg.web.enabled);
        d.set_status_label(label.into());
        d.set_status_detail(detail.into());
        d.set_status_tone(tone);
    }

    fn navigate(&self, period: Period) {
        let t = today(&self.ctx);
        let period = if period.first > t {
            Period::containing(period.mode, t)
        } else {
            period
        };
        if period == self.period.get() {
            return;
        }
        self.period.set(period);
        self.site_limit.set(SITE_STEP);
        self.page_limit.set(PAGE_STEP);
        self.sync_header();
        self.refresh();
    }

    /// 头部（期间文字、能否往后翻）不用等查询。
    fn sync_header(&self) {
        let Some(ui) = self.ui.upgrade() else { return };
        let p = self.period.get();
        let t = today(&self.ctx);
        let d = ui.global::<WebData>();
        d.set_mode(p.mode.index());
        d.set_range_label(p.label(t).into());
        d.set_is_current(p.contains(t));
        d.set_can_next(p.next().first <= t);
    }

    fn refresh(&self) -> bool {
        let Some(ui) = self.ui.upgrade() else { return false };
        let cfg = self.ctx.config().clone();
        let start = cfg.day_start();
        let tz = cfg.record.time_zone();
        let now = now_unix();
        self.last_query_at.set(now);
        let today = daytime::logical_day(now, start, &tz);
        let period = self.period.get();
        let mode = period.mode;
        let range = TimeRange::from(daytime::days_range(period.first, period.last, start, &tz));
        let buckets = build_buckets(mode, &period, range, start, &tz);
        let summary_buckets: Vec<(String, TimeRange)> = buckets
            .iter()
            .map(|b| (b.label.clone(), b.range))
            .collect();

        let summary = self
            .ctx
            .with_db(|db| web::summary(db.conn(), range, &summary_buckets))
            .and_then(|result| result.ok());

        let d = ui.global::<WebData>();
        d.set_loading(false);
        d.set_enabled(cfg.web.enabled);
        d.set_load_error(summary.is_none());
        let current = period.contains(today);
        d.set_total_caption(
            match (mode, current) {
                (Mode::Day, true) => "今天的网站时间",
                (Mode::Day, false) => "这一天的网站时间",
                (Mode::Week, true) => "本周的网站时间",
                (Mode::Week, false) => "这一周的网站时间",
                (Mode::Month, true) => "本月的网站时间",
                (Mode::Month, false) => "这个月的网站时间",
            }
            .into(),
        );
        d.set_series_caption(
            match mode {
                Mode::Day => "每根柱子是一小时，悬停查看具体时长",
                Mode::Week | Mode::Month => "每根柱子是一天，悬停查看具体时长",
            }
            .into(),
        );

        let loaded = summary.is_some();
        match summary {
            Some(s) if s.total_secs > 0 => {
                self.apply_summary(&d, &s, mode, &buckets);
                self.view.replace(Some(WebView { summary: s, today, start, tz }));
                self.render_rows();
            }
            _ => {
                self.view.replace(None);
                self.site_identities.borrow_mut().clear();
                self.apply_empty(&d);
            }
        }
        loaded
    }

    fn apply_summary(
        &self,
        d: &WebData,
        s: &web::WebSummary,
        mode: Mode,
        buckets: &[Bucket],
    ) {
        let total = s.total_secs.max(0);
        d.set_has_data(true);
        d.set_total_hours((total / 3600) as i32);
        d.set_total_minutes(((total % 3600) / 60) as i32);
        d.set_subminute(total > 0 && total < 60);
        d.set_total_detail(
            format!("{} 个网站 · {} 个页面", s.site_count, s.pages.len()).into(),
        );

        let max_secs = s.series.iter().map(|b| b.secs).max().unwrap_or(0);
        let bars: Vec<WebBar> = buckets
            .iter()
            .zip(s.series.iter())
            .map(|(bucket, series)| WebBar {
                value: if max_secs > 0 {
                    series.secs.max(0) as f32 / max_secs as f32
                } else {
                    0.0
                },
                label: bucket.axis.clone().into(),
                tip: format!("{} · {}", bucket.label, format_duration(series.secs)).into(),
                show_label: bucket.show_axis,
            })
            .collect();
        super::sync_model(&self.series, bars);

        let stat_b = match s
            .series
            .iter()
            .enumerate()
            .max_by_key(|(_, bucket)| bucket.secs)
        {
            Some((index, bucket)) if bucket.secs > 0 => {
                let b = &buckets[index];
                let label = match mode {
                    Mode::Day => "最活跃时段",
                    Mode::Week | Mode::Month => "最活跃",
                };
                let sub = if b.detail.is_empty() {
                    format_duration(bucket.secs)
                } else {
                    format!("{} · {}", b.detail, format_duration(bucket.secs))
                };
                WebStat {
                    label: label.into(),
                    value: b.axis.clone().into(),
                    sub: sub.into(),
                }
            }
            _ => WebStat {
                label: "最活跃".into(),
                value: "—".into(),
                sub: "".into(),
            },
        };
        d.set_stat_b(stat_b);
    }

    fn render_rows(&self) {
        let Some(ui) = self.ui.upgrade() else { return };
        let d = ui.global::<WebData>();
        let view = self.view.borrow();
        let Some(view) = view.as_ref() else { return };
        let selected = self.selected_site.borrow();
        let s = &view.summary;
        let sites = s.sites.iter().take(self.site_limit.get());
        let mut pages = Vec::new();
        let mut page_count = 0;
        for page in &s.pages {
            let domain = web::registrable_domain(&page.domain);
            if selected.is_empty() || *selected == domain {
                if pages.len() < self.page_limit.get() {
                    pages.push((page, domain));
                }
                page_count += 1;
            }
        }
        self.load_site_identities(
            sites.clone().map(|site| site.domain.as_str())
                .chain(pages.iter().map(|(_, domain)| domain.as_str()))
                .chain((!selected.is_empty()).then_some(selected.as_str())),
        );
        let identities = self.site_identities.borrow();
        let icon = |domain: &str| {
            identities.get(domain).and_then(|site| site.icon.as_ref())
                .map(|(_, image)| image.clone()).unwrap_or_default()
        };
        let name = |domain: &str| identities.get(domain).and_then(|site| site.name.as_deref());

        let site_rows = sites.enumerate().map(|(index, site)| {
            let name = name(&site.domain).unwrap_or_else(|| fallback_site_name(&site.domain));
            WebSiteRow {
                domain: site.domain.as_str().into(),
                name: name.into(),
                duration: format_duration(site.secs).into(),
                share: site.secs as f32 / s.total_secs as f32,
                pages: site.pages as i32,
                icon: icon(&site.domain),
                initial: initial_of(name).into(),
                color_index: (index % 8) as i32,
            }
        }).collect();
        let page_rows = pages.iter().enumerate().map(|(index, (page, domain))| WebPageRow {
            title: page.title.clone().into(),
            url_line: page.url.trim_start_matches("https://").trim_start_matches("http://").into(),
            duration: format_duration(page.secs).into(),
            last_seen: format_last_seen(page.last_seen, view.today, view.start, &view.tz).into(),
            icon: icon(domain),
            initial: initial_of(domain).into(),
            color_index: (index % 8) as i32,
        }).collect();

        let shown_sites = self.site_limit.get().min(s.site_count);
        d.set_selected_site(selected.as_str().into());
        d.set_selected_site_name(name(&selected).unwrap_or_else(|| fallback_site_name(&selected)).into());
        d.set_stat_a(WebStat {
            label: "最常停留".into(),
            value: s.sites.first().map(|site| name(&site.domain).unwrap_or_else(|| fallback_site_name(&site.domain)))
                .unwrap_or("—").into(),
            sub: s.sites.first().map(|site| format_duration(site.secs)).unwrap_or_default().into(),
        });
        d.set_has_more_sites(shown_sites < s.site_count);
        d.set_has_more_pages(pages.len() < page_count);
        d.set_sites_note(format!("显示 {shown_sites} / {} 个网站", s.site_count).into());
        d.set_pages_note(format!("显示 {} / {page_count} 个页面", pages.len()).into());
        super::sync_model(&self.sites, site_rows);
        super::sync_model(&self.pages, page_rows);
    }

    fn load_site_identities<'a>(&self, domains: impl Iterator<Item = &'a str>) {
        let domains: HashSet<&str> = domains.collect();
        let mut cache = self.site_identities.borrow_mut();
        cache.retain(|domain, _| domains.contains(domain.as_str()));
        let _ = self.ctx.with_db(|db| {
            for domain in domains {
                match db.web_site_identity(domain) {
                    Ok(identity) => {
                        if identity.name.is_none() && identity.png.is_none() {
                            cache.remove(domain);
                        } else {
                            let cached = cache.entry(domain.to_owned()).or_default();
                            cached.name = identity.name;
                            if cached.icon.as_ref().map(|(bytes, _)| bytes) != identity.png.as_ref() {
                                cached.icon = identity.png.map(|bytes| {
                                    let image = png::decode_rgba(&bytes).map_or_else(Image::default, |(w, h, rgba)| {
                                        let buf = SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(&rgba, w, h);
                                        Image::from_rgba8(buf)
                                    });
                                    (bytes, image)
                                });
                            }
                        }
                    }
                    Err(e) => echo_core::log_warn!("读取站点资料失败：{e}"),
                }
            }
        });
    }

    fn apply_empty(&self, d: &WebData) {
        d.set_has_data(false);
        d.set_total_hours(0);
        d.set_total_minutes(0);
        d.set_subminute(false);
        d.set_total_detail("".into());
        super::sync_model(&self.sites, Vec::new());
        super::sync_model(&self.pages, Vec::new());
        super::sync_model(&self.series, Vec::new());
        d.set_sites_note("".into());
        d.set_pages_note("".into());
        d.set_has_more_sites(false);
        d.set_has_more_pages(false);
        d.set_stat_a(WebStat {
            label: "最常停留".into(),
            value: "—".into(),
            sub: "".into(),
        });
        d.set_stat_b(WebStat {
            label: "最活跃".into(),
            value: "—".into(),
            sub: "".into(),
        });
    }
}

fn build_buckets(
    mode: Mode,
    period: &Period,
    range: TimeRange,
    start: DayStart,
    tz: &ConfiguredTz,
) -> Vec<Bucket> {
    let mut buckets = Vec::new();
    match mode {
        Mode::Day => {
            let mut s = range.start;
            while s < range.end {
                let e = (s + 3600).min(range.end);
                let label = clock_label(s, tz);
                let show_axis = e == range.end
                    || (buckets.len().is_multiple_of(4) && range.end - e >= 3 * 3600);
                buckets.push(Bucket {
                    range: TimeRange::new(s, e),
                    label: label.clone(),
                    axis: label,
                    detail: String::new(),
                    show_axis,
                });
                s = e;
            }
        }
        Mode::Week | Mode::Month => {
            let mut day = period.first;
            let mut index = 0usize;
            while day <= period.last {
                let (s, e) = daytime::day_range(day, start, tz);
                let (axis, detail, show_axis) = match mode {
                    Mode::Week => (
                        weekday_name(day).to_string(),
                        format!("{}月{}日", u8::from(day.month()), day.day()),
                        true,
                    ),
                    Mode::Month => (
                        format!("{}日", day.day()),
                        weekday_name(day).to_string(),
                        day == period.last || (index % 5 == 0 && period.last.day() - day.day() >= 3),
                    ),
                    Mode::Day => unreachable!(),
                };
                buckets.push(Bucket {
                    range: TimeRange::new(s, e),
                    label: format!(
                        "{}月{}日 {}",
                        u8::from(day.month()),
                        day.day(),
                        weekday_name(day)
                    ),
                    axis,
                    detail,
                    show_axis,
                });
                index += 1;
                day = daytime::next_day(day);
            }
        }
    }
    buckets
}

fn fallback_site_name(domain: &str) -> &str {
    match domain {
        "baidu.com" => "百度",
        "bilibili.com" => "哔哩哔哩",
        "bing.com" => "必应",
        "chatgpt.com" => "ChatGPT",
        "douyin.com" => "抖音",
        "github.com" => "GitHub",
        "google.com" => "Google",
        "huawei.com" => "华为",
        "huaweicloud.com" => "华为云",
        "jd.com" => "京东",
        "taobao.com" => "淘宝",
        "weibo.com" => "微博",
        "xiaohongshu.com" => "小红书",
        "youtube.com" => "YouTube",
        "zhihu.com" => "知乎",
        _ => domain,
    }
}

fn initial_of(label: &str) -> String {
    label
        .chars()
        .next()
        .map(|c| c.to_uppercase().to_string())
        .unwrap_or_else(|| "?".into())
}

fn clock_label(ts: i64, tz: &dyn TimeZone) -> String {
    let local = ts + i64::from(tz.offset_at(ts));
    let hour = local.rem_euclid(86_400) / 3600;
    let minute = local.rem_euclid(3600) / 60;
    format!("{hour:02}:{minute:02}")
}

fn format_last_seen(ts: i64, today: Date, start: DayStart, tz: &ConfiguredTz) -> String {
    let day = daytime::logical_day(ts, start, tz);
    let clock = clock_label(ts, tz);
    if day == today {
        format!("今天 {clock}")
    } else {
        format!("{}月{}日 {clock}", u8::from(day.month()), day.day())
    }
}

fn format_duration(secs: i64) -> String {
    let secs = secs.max(0);
    if secs < 60 {
        return format!("{secs} 秒");
    }
    let minutes = secs / 60;
    let hours = minutes / 60;
    let rest = minutes % 60;
    if hours > 0 {
        if rest > 0 {
            format!("{hours} 小时 {rest} 分")
        } else {
            format!("{hours} 小时")
        }
    } else {
        format!("{rest} 分钟")
    }
}
