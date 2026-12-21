//! 贴边条、「更多」面板、设置与提示条窗口。
//!
//! 几何全部来自 `core`：条贴工作区右边缘、铺满高度、宽度按列吸附；
//! 「更多」弹层贴在条左侧。界面只负责按结果画，不自己再算一遍。
//!
//! 窗口角色：
//! - `strip`：右侧贴边条，常驻。
//! - `more`：「更多」弹层，按需创建。
//! - `settings`：设置界面。
//! - `toast`：动作失败时的提示条。

use crate::config;
use crate::core::{self, Button, Config, Rect};
use crate::platform;
use serde::Serialize;
use std::sync::{atomic::AtomicU64, Arc, Mutex};
use tauri::menu::{CheckMenuItem, Menu, MenuItem};
use tauri::tray::TrayIconBuilder;
use tauri::utils::config::WindowEffectsConfig;
use tauri::utils::{WindowEffect, WindowEffectState};
use tauri::{
    AppHandle, Emitter, LogicalPosition, LogicalSize, Manager, State, WebviewUrl,
    WebviewWindowBuilder,
};

/// 常驻状态。
///
/// `Clone` 只用于「锁外快照」：改状态必须拿 `Shared` 锁改原件，克隆出来的副本只读
/// （`defer_layout` / `emit_state` / `push_agents` 都按这个约定用），改副本不会生效。
#[derive(Clone)]
pub struct Inner {
    /// 最近一次「不是我们自己」的前台应用。执行动作前把焦点还给它，
    /// 否则点按钮时焦点会落到条上，动作就打到别处去了。
    pub focus_pid: Option<i32>,
    pub cfg: Config,
    /// 系统给的可用区域（逻辑像素）：Windows 扣任务栏，macOS 扣菜单栏。
    pub work: Rect,
    pub more_open: bool,
    /// 「更多」窗口当前显示什么：`more` = 挑动作，`add` = 往条上添加（含新建自定义）。
    pub more_mode: String,
    pub source: String,
    pub issues: Vec<String>,
    /// 最近一条提示。提示条窗口是懒创建的，第一次显示时前端可能还没挂上监听，
    /// 留在内存里让前端加载完先拉一次，保证第一条不丢。
    pub pending_toast: Option<(String, bool)>,
    /// 提示条序号：每次显示 +1，自动隐藏线程醒来先比对，过期就退出。
    pub toast_seq: u64,
    /// 最近一条悬停提示。提示窗口是懒创建的，留在内存里让前端加载完先拉一次。
    pub pending_tip: Option<String>,
    /// 上次读到 / 写下的配置指纹。磁盘上的指纹变了就说明配置被外部改过
    /// （CLI、MCP 或手工编辑），需要重读，否则下一次保存会把外部改动覆盖掉。
    pub disk_fp: Option<(u128, u64)>,
    /// 配置内容的版本号，见 `Snapshot::config_gen`。
    pub config_gen: u64,
    /// Agents 会话面板是否打开。
    pub agents_open: bool,
    pub agents_source: String,
    /// 会话面板当前显示全部来源里等主人处理的会话，而不是某一个来源。
    pub agents_todo: bool,
    pub agents_offset: f64,
    pub preview: Option<Rect>,
    pub collapsed: bool,
    /// 前端量出来的条内容高度（逻辑像素）。None = 还没量到，先用铺满高度。
    /// 最终矩形仍由 `core::strip_fit` 计算：宽度不变，按内容收紧并上下居中。
    pub fit_h: Option<f64>,
    // None 表示关闭，Some(true) 直达编辑区。
    pub settings_edit: Option<bool>,
    /// 上一次推给面板的 AgentsView（JSON）。每秒轮询只在内容变化时才广播。
    pub agents_seen: String,
}

pub struct Shared(pub Mutex<Inner>);

/// 动作串行锁：`run_action` 是异步命令，连点会并发，两个动作同时摆弄同一个窗口会互相踩。
static RUN_LOCK: Mutex<()> = Mutex::new(());

#[derive(Serialize, Clone)]
pub struct ButtonView {
    pub id: String,
    pub label: String,
    pub category: String,
    pub arg: Option<String>,
    /// 组合键的显示文本（仅 hotkey 有）。
    pub keys: Option<String>,
    pub unsupported: bool,
}

#[derive(Serialize, Clone)]
pub struct Snapshot {
    pub platform: String,
    pub config_path: String,
    pub config: Config,
    pub work: Rect,
    pub strip: Rect,
    pub collapsed: bool,
    pub settings_edit: Option<bool>,
    /// 其他窗口能用的剩余区域。
    pub free: Rect,
    pub more_rect: Rect,
    /// 支持的 Agent 应用目录（顺序即侧栏顺序）。可用性由 `agent_apps_status` 单独查。
    pub agent_apps: Vec<crate::agents::AgentAppMeta>,
    /// 会话卡片贴着当前来源，避开工作区边缘。
    pub agents_rect: Rect,
    pub agents_source: String,
    pub agents_todo: bool,
    pub agents_open: bool,
    pub more_open: bool,
    pub more_mode: String,
    pub source: String,
    pub issues: Vec<String>,
    pub permission: platform::Permission,
    pub unsupported: Vec<String>,
    /// 条上的按钮，按配置顺序。
    pub pinned: Vec<ButtonView>,
    /// 「更多」里的项。
    pub more: Vec<ButtonView>,
    /// 全部内置动作，设置界面选择用。
    pub actions: Vec<ButtonView>,
    pub categories: Vec<String>,
    pub custom_actions: Vec<String>,
    pub unit: f64,
    pub show_names: bool,
    /// 悬停提示窗口的宽度范围。前端按内容量出宽度后夹进这个范围，再连同高度一起交回来；
    /// 量错了窗口会把内容裁掉或撑成一条长条。
    pub tip_min_w: f64,
    pub tip_max_w: f64,
    /// 配置内容的版本号：每次配置被改动（界面保存、外部重载、恢复默认）都 +1。
    /// 前端保存时把它带回来，和当前值不一致就说明前端手里的是旧配置。
    pub config_gen: u64,
}

#[derive(Serialize, Clone)]
struct ToastPayload {
    message: String,
    ok: bool,
}

/// 光标相对条窗口左上角的坐标；`inside` 表示光标是否落在条上。
#[derive(Serialize, Clone)]
struct CursorPayload {
    x: f64,
    y: f64,
    inside: bool,
}

fn button_view(b: &Button) -> ButtonView {
    let unsupported = platform::unsupported();
    let a = core::action(&b.id);
    let base = a
        .map(|x| x.label.to_string())
        .unwrap_or_else(|| b.id.clone());
    ButtonView {
        id: b.id.clone(),
        label: b.label.clone().unwrap_or(base),
        category: a.map(|x| x.category.to_string()).unwrap_or_default(),
        arg: b.arg.clone(),
        keys: if b.id == "hotkey" {
            b.arg.clone()
        } else {
            None
        },
        unsupported: unsupported.contains(&b.id.as_str()),
    }
}

fn views(list: &[Button]) -> Vec<ButtonView> {
    list.iter().map(button_view).collect()
}

fn strip_of(inner: &Inner) -> Rect {
    let base = core::strip_rect(&inner.work, inner.cfg.cols, inner.cfg.mode, inner.cfg.size);
    match inner.fit_h {
        Some(h) => core::strip_fit(&base, h),
        None => base,
    }
}

fn collapsed(inner: &Inner) -> bool {
    inner.cfg.auto_hide
        && inner.collapsed
        && inner.preview.is_none()
        && inner.settings_edit.is_none()
        && !inner.agents_open
        && !inner.more_open
}

fn dock_of(inner: &Inner) -> Rect {
    inner
        .preview
        .unwrap_or_else(|| core::dock_bounds(strip_of(inner), inner.cfg.mode, collapsed(inner)))
}

fn snapshot(inner: &Inner) -> Snapshot {
    let strip = strip_of(inner);
    let all: Vec<Button> = core::ACTIONS.iter().map(|a| Button::new(a.id)).collect();
    Snapshot {
        platform: std::env::consts::OS.to_string(),
        config_path: config::config_path().display().to_string(),
        config: inner.cfg.clone(),
        work: inner.work,
        strip,
        collapsed: collapsed(inner),
        settings_edit: inner.settings_edit,
        free: if inner.cfg.auto_hide {
            inner.work
        } else {
            core::free_area(&inner.work, &strip)
        },
        more_rect: core::more_rect(&inner.work, &strip),
        agent_apps: crate::agents::catalog_meta(),
        agents_rect: core::agents_rect(&inner.work, &strip, inner.agents_offset),
        agents_open: inner.agents_open,
        agents_source: inner.agents_source.clone(),
        agents_todo: inner.agents_todo,
        more_open: inner.more_open,
        more_mode: inner.more_mode.clone(),
        source: inner.source.clone(),
        issues: inner.issues.clone(),
        permission: platform::permission(),
        unsupported: platform::unsupported()
            .iter()
            .map(|s| s.to_string())
            .collect(),
        pinned: views(&inner.cfg.buttons),
        more: views(&core::more_items(&inner.cfg)),
        actions: views(&all),
        categories: core::categories().iter().map(|c| c.to_string()).collect(),
        custom_actions: core::CUSTOM_ACTIONS.iter().map(|c| c.to_string()).collect(),
        unit: inner.cfg.unit(),
        show_names: inner
            .cfg
            .show_names
            .unwrap_or_else(|| core::show_names(inner.cfg.mode)),
        tip_min_w: core::TIP_MIN_W,
        tip_max_w: core::TIP_MAX_W,
        config_gen: inner.config_gen,
    }
}

fn make_overlay(window: &tauri::WebviewWindow) {
    #[cfg(target_os = "macos")]
    {
        if let Ok(ns) = window.ns_window() {
            platform::style_overlay(ns as *mut std::ffi::c_void);
        }
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = window;
    }
}

/// 条窗口的系统玻璃。交给 Tauri 的窗口特效（内部是 window-vibrancy）：macOS 落到
/// NSVisualEffectView 的 sidebar 材质，Windows 落到亚克力，两边用的都是系统自己的材质，
/// 不是我们在 CSS 里画的假毛玻璃。要的是「系统设置 / Finder 侧边栏」那种质感。
///
/// 只给条用。提示条与悬停提示是深色实心气泡，铺玻璃反而糊；「更多」弹层是圆角浮层、
/// 窗口本身是方的，铺满玻璃会在圆角外露出方角，所以那边用 CSS 的半透明底色顶上。
///
/// `state: Active` 是必须的：条永远不是 key window，默认的 FollowsWindowActiveState
/// 会让它一直按「窗口不活跃」渲染，看着像禁用。
///
/// 想换成 macOS 26+ 的 Liquid Glass，把 effects 改成
/// `vec![WindowEffect::LiquidGlassRegular, WindowEffect::Sidebar]` 即可（后者是旧系统的退路）。
fn strip_effects() -> WindowEffectsConfig {
    WindowEffectsConfig {
        // macOS 使用 Sidebar，Windows 直接透出桌面，避免系统效果遮挡透明层。
        // （Tauri 按平台挑第一个认识的，不认识的直接跳过）。
        effects: vec![WindowEffect::Sidebar],
        state: Some(WindowEffectState::Active),
        ..Default::default()
    }
}

fn place_strip(w: &tauri::WebviewWindow, r: &Rect) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        let scale = w.scale_factor().map_err(|e| e.to_string())?;
        platform::windows::place_strip(native_handle(w), r, scale)
    }
    #[cfg(target_os = "macos")]
    {
        let ns = w.ns_window().map_err(|e| e.to_string())?;
        platform::macos::place_strip(ns.cast(), r);
        Ok(())
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    place(w, r)
}

fn place(w: &tauri::WebviewWindow, r: &Rect) -> Result<(), String> {
    w.set_size(LogicalSize::new(r.w, r.h))
        .map_err(|e| format!("设置窗口尺寸失败：{e}"))?;
    w.set_position(LogicalPosition::new(r.x, r.y))
        .map_err(|e| format!("设置窗口位置失败：{e}"))
}

/// Windows 上每次启动用一个独立的 WebView2 用户数据目录。
///
/// 共用同一个目录时，两个实例会连到同一个浏览器进程：对方 UI 线程一旦卡死
/// （上一份被强杀 / 挂起后留下的浏览器进程也算），新实例的窗口 `show` 会等它，
/// 主线程跟着永久卡住。独立目录互不相干；代价是冷启动多约 150ms、每次约 10MB。
#[cfg(target_os = "windows")]
fn webview_data_dir(app: &AppHandle) -> std::path::PathBuf {
    let base = app
        .path()
        .app_local_data_dir()
        .unwrap_or_else(|_| std::env::temp_dir());
    base.join("runs").join(std::process::id().to_string())
}

/// 清掉更早的启动目录：自己之外只留最近两次；pid 还活着的目录一律跳过
/// （配置目录不同就能同时跑两个实例，删到别的实例正在用的 profile 会把它弄坏）。
/// 旧版本共用的 base/EBWebView 不动：升级时旧进程可能还在用，删一半会把它弄坏；
/// 新版本不再读它，留着不影响功能。
#[cfg(target_os = "windows")]
fn cleanup_webview_runs(app: &AppHandle) {
    let base = app
        .path()
        .app_local_data_dir()
        .unwrap_or_else(|_| std::env::temp_dir());
    let Ok(entries) = std::fs::read_dir(base.join("runs")) else {
        return;
    };
    let me = std::process::id().to_string();
    let mut dirs: Vec<(std::time::SystemTime, std::path::PathBuf)> = entries
        .flatten()
        .filter_map(|e| {
            let name = e.file_name();
            let name = name.to_string_lossy();
            if name == me {
                return None;
            }
            if let Ok(pid) = name.parse::<u32>() {
                if crate::platform::windows::process_alive(pid) {
                    return None;
                }
            }
            let md = e.metadata().ok()?;
            if !md.is_dir() {
                return None;
            }
            Some((md.modified().unwrap_or(std::time::UNIX_EPOCH), e.path()))
        })
        .collect();
    dirs.sort_by_key(|dir| std::cmp::Reverse(dir.0));
    for (_, path) in dirs.into_iter().skip(2) {
        let _ = std::fs::remove_dir_all(path);
    }
}

fn overlay_builder<'a>(
    app: &'a AppHandle,
    label: &'a str,
    title: &'a str,
    w: f64,
    h: f64,
) -> WebviewWindowBuilder<'a, tauri::Wry, AppHandle> {
    let builder = WebviewWindowBuilder::new(app, label, WebviewUrl::App("index.html".into()))
        .title(title)
        .transparent(true)
        .decorations(false)
        .always_on_top(true)
        .skip_taskbar(true)
        .focused(false)
        .shadow(false)
        .resizable(false)
        .inner_size(w, h)
        .position(0.0, 0.0);
    #[cfg(target_os = "windows")]
    let builder = builder.data_directory(webview_data_dir(app));
    builder
}

fn ensure_more_window(app: &AppHandle) -> Result<tauri::WebviewWindow, String> {
    if let Some(w) = app.get_webview_window("more") {
        return Ok(w);
    }
    let w = overlay_builder(
        app,
        "more",
        "SoulFloat 更多",
        core::MORE_W,
        core::MORE_MAX_H,
    )
    .build()
    .map_err(|e| format!("创建「更多」窗口失败：{e}"))?;
    make_overlay(&w);
    Ok(w)
}

fn ensure_agents_window(app: &AppHandle) -> Result<tauri::WebviewWindow, String> {
    if let Some(w) = app.get_webview_window("agents") {
        return Ok(w);
    }
    let w = overlay_builder(
        app,
        "agents",
        "SoulFloat Agents",
        core::AGENTS_W,
        core::MORE_MAX_H,
    )
    .visible(false)
    .build()
    .map_err(|e| format!("创建 Agents 面板失败：{e}"))?;
    make_overlay(&w);
    Ok(w)
}

/// 提前建好悬停提示窗口（隐藏）。第一次悬停不必再等 WebView2 冷启动，
/// 鼠标一放上去提示就能立刻出现。内容尺寸每次显示前仍按实际文字重算。
fn ensure_tip_window(app: &AppHandle) -> Result<tauri::WebviewWindow, String> {
    if let Some(w) = app.get_webview_window("tip") {
        return Ok(w);
    }
    let w = overlay_builder(app, "tip", "SoulFloat 提示", core::TIP_MIN_W, 32.0)
        .visible(false)
        .build()
        .map_err(|e| format!("创建悬停提示窗口失败：{e}"))?;
    make_overlay(&w);
    let _ = w.set_ignore_cursor_events(true);
    Ok(w)
}

fn emit_state(app: &AppHandle, inner: &Inner) {
    let data = snapshot(inner);
    for label in ["strip", "more", "agents", "settings", "tip"] {
        if let Some(w) = app.get_webview_window(label) {
            let _ = w.emit("state", &data);
        }
    }
}

/// 把最新的 Agents 视图推给面板；内容没变就不推。
fn push_agents(app: &AppHandle, view: crate::agents::AgentsView) {
    let text = serde_json::to_string(&view).unwrap_or_default();
    {
        let state = app.state::<Shared>();
        let mut inner = state.0.lock().unwrap_or_else(|e| e.into_inner());
        if inner.agents_seen == text {
            return;
        }
        inner.agents_seen = text;
    }
    for label in ["strip", "agents"] {
        if let Some(w) = app.get_webview_window(label) {
            let _ = w.emit("agents", &view);
        }
    }
}

/// 按当前配置重排：条的位置与大小、「更多」弹层、系统层面的预留。
///
/// **调用方必须已经放掉 `Shared` 锁**：Windows 上这里可能同步创建新的
/// WebView2 窗口，wry 建窗时会抽消息队列；新页面加载后立刻 `invoke("get_state")`，
/// 同一个主线程会再拿一次 `Shared` 锁——持锁建窗就是永久死锁
/// （实测现象：「更多」窗口出现在左上角 0,0、主线程不再响应）。
fn apply_layout(app: &AppHandle, inner: &Inner) -> Result<(), String> {
    #[cfg(windows)]
    if !inner.cfg.takeover_taskbar {
        let _ = platform::taskbar::sync(Default::default());
    }
    let strip = strip_of(inner);
    if let Some(w) = app.get_webview_window("strip") {
        place_strip(&w, &dock_of(inner))?;
    }
    if let Some(w) = app.get_webview_window("settings") {
        if inner.settings_edit.is_some() {
            place(&w, &core::settings_rect(&inner.work, &strip))?;
        }
    }
    if inner.more_open {
        let w = ensure_more_window(app)?;
        place(&w, &core::more_rect(&inner.work, &strip))?;
        w.show().map_err(|e| format!("显示「更多」失败：{e}"))?;
    } else if let Some(w) = app.get_webview_window("more") {
        let _ = w.hide();
    }
    layout_agent_card(app, inner)?;
    if let Some(w) = app.get_webview_window("strip") {
        let scale = w.scale_factor().unwrap_or(1.0);
        if inner.cfg.auto_hide {
            platform::release_edge();
        } else {
            // 系统预留始终按整条右边缘登记（铺满高度）；窗口本身可以按内容上下居中。
            let reserve =
                core::strip_rect(&inner.work, inner.cfg.cols, inner.cfg.mode, inner.cfg.size);
            platform::reserve_edge(native_handle(&w), &reserve, scale);
        }
        // 更新预留区可能挪动窗口。按登记前的目标校正，不用缩小后的工作区重算。
        #[cfg(target_os = "windows")]
        if inner.preview.is_none() {
            platform::windows::ensure_strip_position(native_handle(&w), &dock_of(inner), scale)?;
        }
    }
    // 窗口刚搬家就刷新监听用的矩形缓存：慢一步的话，落在新窗口上的那一下会被当成条外点击
    platform::refresh_own_rects();
    Ok(())
}

/// 磁盘上的配置被外部改过（CLI / MCP / 手工编辑）就重读。
/// 返回 `None` = 没变；`Some(true)` = 配置已换，需要重排并广播；
/// `Some(false)` = 解析失败，当前配置原样保留，只更新了 issues，需要广播。
///
/// 只改状态、不碰窗口：重排与广播由调用方在**放掉锁之后**做（见 `apply_layout`）。
fn reload_if_changed(inner: &mut Inner) -> Option<bool> {
    let fp = config::fingerprint(&config::config_dir());
    if fp == inner.disk_fp {
        return None;
    }
    let load = config::load();
    inner.disk_fp = fp;
    inner.source = load.source;
    inner.issues = load.issues;
    if inner.source == "parse-error" {
        return Some(false);
    }
    inner.preview = None;
    inner.collapsed = false;
    inner.cfg = load.config;
    inner.config_gen += 1;
    Some(true)
}

/// 窗口的原生句柄：Windows 的 HWND（AppBar 登记要用），其他平台没有用处，返回 0。
fn native_handle(w: &tauri::WebviewWindow) -> isize {
    #[cfg(target_os = "windows")]
    {
        w.hwnd().map(|h| h.0 as isize).unwrap_or(0)
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = w;
        0
    }
}

/// 记住当前前台应用（如果前台不是我们自己）。
fn remember_focus(inner: &mut Inner) {
    if let Some(pid) = platform::frontmost_pid() {
        if pid != std::process::id() as i32 {
            inner.focus_pid = Some(pid);
        }
    }
}

#[tauri::command]
fn get_state(state: State<'_, Shared>) -> Snapshot {
    let inner = state.0.lock().unwrap_or_else(|e| e.into_inner());
    snapshot(&inner)
}

/// 前端量好自然内容高度后回报。核心只在这里按内容收紧并上下居中；
/// 内容超过可用高度时 `strip_fit` 仍铺满，滚动交给前端网格。
#[tauri::command]
fn set_strip_fit(app: AppHandle, state: State<'_, Shared>, height: f64) {
    if !height.is_finite() || height <= 0.0 {
        return;
    }
    let changed = {
        let mut inner = state.0.lock().unwrap_or_else(|e| e.into_inner());
        let next = Some(height);
        if inner.fit_h == next {
            false
        } else {
            inner.fit_h = next;
            // 拖宽预览里也保持同样的高度（宽度取预览中的那一版），别让窗口在拖动中途忽高忽低。
            if let Some(p) = inner.preview {
                let full = core::preview_rect(&inner.work, p.w, inner.cfg.mode, inner.cfg.size);
                inner.preview = Some(core::strip_fit(&full, height));
            }
            true
        }
    };
    if changed {
        defer_layout(&app);
    }
}

/// 支持的 Agent 应用 + 本机是否已安装 / 正在运行。
#[tauri::command]
async fn agent_apps_status() -> Vec<AgentAppStatus> {
    let installed: std::collections::BTreeSet<&'static str> =
        platform::installed_agents().into_iter().collect();
    let mut running: std::collections::BTreeSet<&'static str> = {
        // macOS 的 CGWindowList 不含最小化窗口；按运行中的进程算，隐藏后图标还在。
        #[cfg(target_os = "macos")]
        {
            platform::macos::running_agent_keys().into_iter().collect()
        }
        #[cfg(not(target_os = "macos"))]
        {
            tauri::async_runtime::spawn_blocking(desktop_windows)
                .await
                .unwrap_or_default()
                .into_iter()
                .map(|(key, _)| key)
                .collect()
        }
    };
    // DSH CLI 没有独立窗口：优先按进程判断，探测不可用时才退回近期会话。
    if crate::agents::dsh_running() {
        running.insert("dsh");
    }
    crate::agents::AGENT_APPS
        .iter()
        .map(|app| AgentAppStatus {
            id: app.id.to_string(),
            name: app.name.to_string(),
            session: app.session,
            local_sessions: crate::agents::is_local_session_source(app.id),
            installed: installed.contains(app.id),
            running: running.contains(app.id),
        })
        .collect()
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
struct AgentAppStatus {
    id: String,
    name: String,
    session: bool,
    local_sessions: bool,
    installed: bool,
    running: bool,
}

/// 从后台线程把一个闭包投到主线程执行。
///
/// **不能直接调用 `app.run_on_main_thread`**：Tauri 在当前线程就是主线程时会内联执行
/// 闭包（tauri-runtime-wry 的 `send_user_message`），而我们要的正是「等当前 IPC 回调
/// 退栈之后再跑」。所以必须绕一圈后台线程，让任务真正进事件循环队列。
///
/// Windows 上在 WebView2 的 invoke 回调栈里同步创建新的 CoreWebView2Controller
/// （`ensure_more_window` 等）时，wry 建窗用的抽消息循环等不到完成通知：「更多」窗口
/// 停在创建时的左上角 0,0，主线程再也不响应（WER 里是 AppHangB1）。
fn run_on_main_later<F>(app: &AppHandle, f: F)
where
    F: FnOnce(AppHandle) + Send + 'static,
{
    let h = app.clone();
    std::thread::spawn(move || {
        let inner_h = h.clone();
        // 投递失败只可能发生在事件循环已经退出时，此时也没人会看界面了
        let _ = h.run_on_main_thread(move || f(inner_h));
    });
}

/// 待执行的重排任务。拖动改宽时列数会连续变化，合并成一次重排，别排一队主线程任务。
static LAYOUT_PENDING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// 把重排推迟到当前 IPC 回调返回之后，排完自动广播。
fn defer_layout(app: &AppHandle) {
    use std::sync::atomic::Ordering;
    if LAYOUT_PENDING.swap(true, Ordering::SeqCst) {
        // 已经有一个任务在排队：它执行时会读最新状态，这次不用再投一个
        return;
    }
    run_on_main_later(app, move |h| {
        LAYOUT_PENDING.store(false, Ordering::SeqCst);
        // 期间状态可能又变了（快速连点）：以主线程里最新的状态为准
        let snap = {
            let state = h.state::<Shared>();
            let inner = state.0.lock().unwrap_or_else(|e| e.into_inner());
            inner.clone()
        };
        if let Err(e) = apply_layout(&h, &snap) {
            eprintln!("[soul-float] 重排失败：{e}");
        }
        emit_state(&h, &snap);
    });
}

/// 开关「更多」。返回切换后是否打开。
#[tauri::command]
fn toggle_more(app: AppHandle, state: State<'_, Shared>) -> Result<bool, String> {
    let snap = {
        let mut inner = state.0.lock().unwrap_or_else(|e| e.into_inner());
        remember_focus(&mut inner);
        inner.more_open = !inner.more_open;
        inner.more_mode = "more".to_string();
        // 反向互斥：「更多」开了就收起 Agents 面板，否则两个浮层在条左侧叠着
        if inner.more_open {
            inner.agents_open = false;
        }
        inner.clone()
    };
    defer_layout(&app);
    Ok(snap.more_open)
}

/// 编辑态里的「+」：直接在条左侧弹出添加小框（挑内置动作 + 新建自定义），不用绕到设置页。
#[tauri::command]
fn open_more_add(app: AppHandle, state: State<'_, Shared>) -> Result<(), String> {
    {
        let mut inner = state.0.lock().unwrap_or_else(|e| e.into_inner());
        remember_focus(&mut inner);
        inner.more_open = true;
        inner.more_mode = "add".to_string();
        inner.agents_open = false;
    };
    defer_layout(&app);
    Ok(())
}

#[tauri::command]
fn close_more(app: AppHandle, state: State<'_, Shared>) -> Result<(), String> {
    {
        let mut inner = state.0.lock().unwrap_or_else(|e| e.into_inner());
        if !inner.more_open {
            return Ok(());
        }
        inner.more_open = false;
    };
    defer_layout(&app);
    Ok(())
}

/// Agents 面板的数据：会话列表 + 安装状态，面板自己拉、不依赖每秒的 state 广播。
#[tauri::command]
fn get_agents() -> crate::agents::AgentsView {
    crate::agents::view()
}

/// 面板底部「安装」：装 hook（同时清掉卸载/清理标记）并把最新视图推回面板，
/// 不用退出 App 去终端跑 CLI。
#[tauri::command]
fn install_agents(app: AppHandle) -> Result<Vec<crate::agents::InstallReport>, String> {
    // 部分来源失败时 install 会先装好成功的再报错：先把视图刷新掉，再把错误交回去，
    // 否则前端收到「其余已装」却仍显示未接入。
    let res = crate::agents::install(&[]);
    refresh_agents(&app);
    res
}

/// 重新算一次 Agents 视图：更新等待计数与面板数据，再广播出去。
fn refresh_agents(app: &AppHandle) {
    push_agents(app, crate::agents::view());
}

/// 设置里「接入状态」：两个宿主的接入情况与两个关闭标记。
#[tauri::command]
fn agents_hooks_status() -> crate::agents::StatusReport {
    crate::agents::status()
}

/// 设置里「移除 hook」：撤掉我们写进宿主配置的条目并留下 off 标记，
/// 已采集的会话数据保留，App 不会再自动补装。
#[tauri::command]
fn remove_agents_hooks(app: AppHandle) -> Result<Vec<crate::agents::InstallReport>, String> {
    let res = crate::agents::uninstall(&[]);
    refresh_agents(&app);
    res
}

/// 设置里「彻底清理」：撤 hook、删备份、删采集数据与安装记录，并关闭面板。
#[tauri::command]
fn clean_agents(app: AppHandle) -> Result<crate::agents::CleanReport, String> {
    let report = crate::agents::clean()?;
    // 面板关不掉不该盖掉「已清理成功」：文件与标记都删了，先刷新状态把真实结果报回去。
    close_agents(app.clone(), app.state::<Shared>())?;
    refresh_agents(&app);
    Ok(report)
}

fn layout_agent_card(app: &AppHandle, inner: &Inner) -> Result<(), String> {
    let strip = strip_of(inner);
    if inner.agents_open {
        let w = ensure_agents_window(app)?;
        place(
            &w,
            &core::agents_rect(&inner.work, &strip, inner.agents_offset),
        )?;
        w.show().map_err(|e| format!("显示 Agents 面板失败：{e}"))?;
    } else if let Some(w) = app.get_webview_window("agents") {
        let _ = w.hide();
    }
    Ok(())
}

static CARD_PENDING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn defer_card(app: &AppHandle) {
    use std::sync::atomic::Ordering;
    if CARD_PENDING.swap(true, Ordering::SeqCst) {
        return;
    }
    run_on_main_later(app, |h| {
        CARD_PENDING.store(false, Ordering::SeqCst);
        let snap = h
            .state::<Shared>()
            .0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        if !snap.more_open {
            if let Some(w) = h.get_webview_window("more") {
                let _ = w.hide();
            }
        }
        if let Err(err) = layout_agent_card(&h, &snap) {
            eprintln!("{err}");
        }
        platform::refresh_own_rects();
        emit_state(&h, &snap);
    });
}

/// 显示指定来源的会话卡片，不激活普通应用窗口。
#[tauri::command]
fn show_agent_card(app: AppHandle, source: String, offset: f64) -> Result<(), String> {
    if !crate::agents::is_known_source(&source) || !offset.is_finite() {
        return Err("无效的会话来源或位置".into());
    }
    {
        let state = app.state::<Shared>();
        let mut inner = state.0.lock().unwrap_or_else(|e| e.into_inner());
        remember_focus(&mut inner);
        inner.agents_source = source;
        inner.agents_todo = false;
        inner.agents_offset = offset;
        inner.agents_open = true;
        inner.more_open = false;
    }
    defer_card(&app);
    Ok(())
}

/// 打开 Agents 面板的待办页：只列全部来源里「等你确认」的会话。
#[tauri::command]
fn show_agent_todos(app: AppHandle, offset: f64) -> Result<(), String> {
    if !offset.is_finite() {
        return Err("无效的待办面板位置".into());
    }
    {
        let state = app.state::<Shared>();
        let mut inner = state.0.lock().unwrap_or_else(|e| e.into_inner());
        remember_focus(&mut inner);
        inner.agents_todo = true;
        inner.agents_offset = offset;
        inner.agents_open = true;
        inner.more_open = false;
    }
    defer_card(&app);
    Ok(())
}

#[tauri::command]
fn agent_hover(app: AppHandle, inside: bool) {
    if let Some(w) = app.get_webview_window("strip") {
        let _ = w.emit("agent-hover", inside);
    }
}

#[tauri::command]
fn close_agents(app: AppHandle, state: State<'_, Shared>) -> Result<(), String> {
    {
        let mut inner = state.0.lock().unwrap_or_else(|e| e.into_inner());
        if !inner.agents_open {
            return Ok(());
        }
        inner.agents_open = false;
    };
    defer_card(&app);
    Ok(())
}

// Only the native desktop inventory can authorize activation. Session paths,
// shell titles and cached transcripts are deliberately absent from this API.
fn pick_agent_window<'a>(
    rows: &'a [(&str, platform::WindowInfo)],
    source: &str,
    id: Option<&str>,
    pid: Option<i32>,
) -> Option<&'a platform::WindowInfo> {
    if !crate::agents::is_known_source(source) {
        return None;
    }
    rows.iter().find_map(|(key, w)| {
        let matches = match (id, pid) {
            (None, None) => true,
            (Some(id), Some(pid)) => w.id == id && w.pid == pid,
            _ => false,
        };
        (*key == source && matches).then_some(w)
    })
}

/// 点 Agent 图标要切哪一扇窗、是显示还是隐藏。
///
/// 条的窗口不抢焦点（macOS 是 non-activating panel，Windows 是 `focusable(false)`），
/// 所以点击之后前台仍是用户原本那个应用：窗口的 focused 字段直接说明本体是否原本在前台，
/// `front_pid` 再兜住焦点落在带 owner 的对话框等没有列进窗口清单的情况。
/// 正在前台就收起（最小化），否则把它切到前台 / 从最小化还原。
#[cfg_attr(target_os = "macos", allow(dead_code))]
fn agent_toggle_target<'a>(
    rows: &'a [(&str, platform::WindowInfo)],
    source: &str,
    front_pid: Option<i32>,
) -> Option<(&'a platform::WindowInfo, bool)> {
    if !crate::agents::is_known_source(source) {
        return None;
    }
    let matched: Vec<&platform::WindowInfo> = rows
        .iter()
        .filter(|(key, _)| *key == source)
        .map(|(_, w)| w)
        .collect();
    if let Some(w) = matched
        .iter()
        .copied()
        .find(|w| (w.focused || front_pid == Some(w.pid)) && !w.minimized)
    {
        return Some((w, true));
    }
    matched
        .iter()
        .copied()
        .find(|w| !w.minimized)
        .or_else(|| matched.first().copied())
        .map(|w| (w, false))
}

fn desktop_windows() -> Vec<(&'static str, platform::WindowInfo)> {
    #[cfg(windows)]
    {
        platform::desktop::scan()
            .into_iter()
            .map(|(key, w, _)| (key, w))
            .collect()
    }
    #[cfg(target_os = "macos")]
    {
        platform::list_windows()
            .into_iter()
            .filter_map(|w| {
                let app = w.app.to_lowercase();
                let source = crate::agents::AGENT_APPS.iter().find_map(|a| {
                    a.mac_names
                        .iter()
                        .any(|name| name.to_lowercase() == app)
                        .then_some(a.id)
                })?;
                Some((source, w))
            })
            .collect()
    }
}

#[tauri::command]
fn activate_agent(source: String, id: Option<String>, pid: Option<i32>) -> Result<bool, String> {
    let rows = desktop_windows();
    let Some(w) = pick_agent_window(&rows, &source, id.as_deref(), pid) else {
        return Ok(false);
    };
    window_focus(w.id.clone(), w.pid)?;
    Ok(true)
}

/// 单击侧栏 Agent 图标：在本体窗口的前台 / 隐藏之间切换。
/// 返回 `Some(true)` = 已切到前台，`Some(false)` = 已收起（最小化），`None` = 没有可操作的窗口。
#[tauri::command]
fn toggle_agent(source: String) -> Result<Option<bool>, String> {
    // macOS 不用 CGWindowList 找窗口：最小化的窗口不在 on-screen 列表里，
    // 切换在平台层用 AX 窗口完成。
    #[cfg(target_os = "macos")]
    {
        platform::macos::toggle_agent_window(&source)
    }
    #[cfg(not(target_os = "macos"))]
    {
        if !crate::agents::is_known_source(&source) {
            return Err("无效的 Agent 来源".into());
        }
        // 条自己不抢前台，这里读到的就是点击前用户正在用的应用；万一本进程的某个窗口
        // 成了前台（比如设置页来得及打开），不要把它当成被点的 Agent。
        let own = std::process::id() as i32;
        let front_pid = platform::frontmost_pid().filter(|pid| *pid != own);
        let rows = desktop_windows();
        let Some((w, hide)) = agent_toggle_target(&rows, &source, front_pid) else {
            return Ok(None);
        };
        let (id, pid) = (w.id.clone(), w.pid);
        if hide {
            window_minimize(id, pid)?;
            Ok(Some(false))
        } else {
            window_focus(id, pid)?;
            Ok(Some(true))
        }
    }
}

#[test]
fn activation_requires_a_verified_desktop_window() {
    let make = |id: &str, pid| platform::WindowInfo {
        id: id.into(),
        pid,
        app: "Code".into(),
        title: "DSH – repo – Visual Studio Code".into(),
        minimized: false,
        focused: false,
    };
    let rows = [
        ("other", make("0x10", 3)),
        ("codex", make("0x11", 4)),
        ("codex", make("0x12", 5)),
    ];
    assert!(pick_agent_window(&rows, "dsh", None, None).is_none());
    assert!(pick_agent_window(&rows, "other", None, None).is_none());
    assert_eq!(
        pick_agent_window(&rows, "codex", None, None).unwrap().pid,
        4
    );
    assert_eq!(
        pick_agent_window(&rows, "codex", Some("0x12"), Some(5))
            .unwrap()
            .pid,
        5
    );
    assert!(pick_agent_window(&rows, "codex", Some("0x12"), Some(4)).is_none());
    assert!(pick_agent_window(&rows, "codex", Some("0x12"), None).is_none());
}

#[test]
fn agent_toggle_hides_focused_window_and_shows_the_rest() {
    let make = |id: &str, pid, minimized, focused| platform::WindowInfo {
        id: id.into(),
        pid,
        app: "Code".into(),
        title: format!("DSH – {id}"),
        minimized,
        focused,
    };
    let rows = [
        ("other", make("0x10", 3, false, true)),
        ("codex", make("0x11", 4, false, false)),
        ("codex", make("0x12", 5, true, false)),
    ];
    assert!(agent_toggle_target(&rows, "dsh", None).is_none());
    assert!(agent_toggle_target(&rows, "other", None).is_none());
    let (w, hide) = agent_toggle_target(&rows, "codex", None).unwrap();
    assert_eq!((w.id.as_str(), hide), ("0x11", false));
    // 焦点落在该 Agent 的对话框上时窗口清单里没有 focused 行，按前台 pid 仍应识别为「在
    // 前台」并收起。
    let (w, hide) = agent_toggle_target(&rows, "codex", Some(4)).unwrap();
    assert_eq!((w.id.as_str(), hide), ("0x11", true));
    // 最小化的窗口即使属于当前前台 pid 也应当是「显示」，不能反向再最小化。
    let minimized = [("codex", make("0x12", 5, true, false))];
    let (w, hide) = agent_toggle_target(&minimized, "codex", Some(5)).unwrap();
    assert_eq!((w.id.as_str(), hide), ("0x12", false));
    // 真实 focused 字段（条不抢焦点的平台）同样触发收起。
    let focused = [("codex", make("0x13", 6, false, true))];
    let (w, hide) = agent_toggle_target(&focused, "codex", None).unwrap();
    assert_eq!((w.id.as_str(), hide), ("0x13", true));
    // Windows 最小化后一瞬间仍可能把该窗口报成 focused：不能凭 focused 再收一次，
    // 那会把 toggle_minimize 变成「还原」。最小化的窗口永远走显示分支。
    let minimized_focused = [("codex", make("0x14", 7, true, true))];
    let (w, hide) = agent_toggle_target(&minimized_focused, "codex", Some(7)).unwrap();
    assert_eq!((w.id.as_str(), hide), ("0x14", false));
}

/// 面板「窗口」页：当前桌面可见窗口。
#[tauri::command]
fn list_windows() -> Vec<platform::WindowInfo> {
    platform::list_windows()
}

#[tauri::command]
fn window_focus(id: String, pid: i32) -> Result<String, String> {
    #[cfg(target_os = "windows")]
    platform::windows::verify_owner(&id, pid)?;
    #[cfg(not(target_os = "windows"))]
    let _ = pid;
    platform::focus_window(&id)
}

#[tauri::command]
fn window_minimize(id: String, pid: i32) -> Result<bool, String> {
    #[cfg(target_os = "windows")]
    platform::windows::verify_owner(&id, pid)?;
    #[cfg(not(target_os = "windows"))]
    let _ = pid;
    platform::toggle_minimize(&id)
}

#[tauri::command]
fn window_close(id: String, pid: i32) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    platform::windows::verify_owner(&id, pid)?;
    #[cfg(not(target_os = "windows"))]
    let _ = pid;
    platform::close_window(&id)
}

/// 松手时保存一次；预览期间不改配置或版本号。
#[tauri::command]
fn set_cols(app: AppHandle, state: State<'_, Shared>, cols: u32) -> Result<Snapshot, String> {
    let snap = {
        let mut inner = state.0.lock().unwrap_or_else(|e| e.into_inner());
        inner.preview = None;
        let dir = config::config_dir();
        let _writer = config::lock_writer(&dir)?;
        reload_if_changed(&mut inner);
        if inner.source == "parse-error" {
            return Err("配置文件读取失败，已取消调整，原文件未改动".into());
        }
        let mut cfg = inner.cfg.clone();
        cfg.cols = core::clamp_cols(cols);
        let (fp, changed) = config::save_locked(&dir, &cfg)?;
        inner.disk_fp = Some(fp);
        inner.source = "file".to_string();
        if changed || inner.cfg.cols != cfg.cols {
            inner.config_gen += 1;
        }
        inner.cfg = cfg;
        inner.clone()
    };
    defer_layout(&app);
    Ok(snapshot(&snap))
}

#[tauri::command]
async fn preview_strip(app: AppHandle, width: f64) -> Result<(u32, f64), String> {
    if !width.is_finite() {
        return Err("无效宽度".into());
    }
    let cols = {
        let state = app.state::<Shared>();
        let mut inner = state.0.lock().unwrap_or_else(|e| e.into_inner());
        let full = core::preview_rect(&inner.work, width, inner.cfg.mode, inner.cfg.size);
        // 拖宽过程也保持内容收紧与上下居中，不然一按下窗口先拉满整屏。
        let rect = match inner.fit_h {
            Some(h) => core::strip_fit(&full, h),
            None => full,
        };
        inner.preview = Some(rect);
        let count = core::snap_cols(rect.w, inner.cfg.mode, inner.cfg.size);
        let snapped_full = core::strip_rect(&inner.work, count, inner.cfg.mode, inner.cfg.size);
        let snapped = match inner.fit_h {
            Some(h) => core::strip_fit(&snapped_full, h),
            None => snapped_full,
        };
        (count, snapped.w)
    };
    // 异步命令脱离同步 IPC 回调；只移动条，不改 AppBar、配置和其他窗口。
    let h = app.clone();
    app.run_on_main_thread(move || {
        let rect = h
            .state::<Shared>()
            .0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .preview;
        if let (Some(w), Some(rect)) = (h.get_webview_window("strip"), rect) {
            if let Err(e) = place_strip(&w, &rect) {
                eprintln!("[soul-float] {e}");
            }
        }
    })
    .map_err(|e| e.to_string())?;
    Ok(cols)
}

#[tauri::command]
fn cancel_preview(app: AppHandle, state: State<'_, Shared>) {
    state.0.lock().unwrap_or_else(|e| e.into_inner()).preview = None;
    defer_layout(&app);
}

/// 执行一个动作。执行完不自动收起：远控时常常要连点几个动作。
///
/// 标成 `async`：等待焦点归还最多 400ms，不能占着主线程（否则条的重绘和其他命令全被卡住）。
/// 代价是连点会并发，所以用 RUN_LOCK 串行化——两个动作同时摆弄同一个窗口会互相踩。
#[tauri::command(async)]
fn run_action(state: State<'_, Shared>, id: String, arg: Option<String>) -> Result<String, String> {
    core::validate_run(&id, arg.as_deref())?;
    let _serial = RUN_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let focus_pid = {
        let mut inner = state.0.lock().unwrap_or_else(|e| e.into_inner());
        remember_focus(&mut inner);
        inner.focus_pid
    };
    // 点按钮时焦点可能已经落到我们身上，先还回去再动手。
    // 必须等焦点真的回去了才发动作：死等固定时长的话，第一次点击时焦点还没切走，
    // 按键会打到条自己身上，表现为「第一下点了没反应、第二下才生效」。
    // 确认不了就明确报错、取消动作——宁可让用户再点一次，也不能把按键打到别的应用上。
    //
    // 但摆弄窗口的动作不注入按键，不依赖系统焦点：平板远程重连后记下的 pid 常常已经失效，
    // 这时死等焦点只会让「最大化」永远点不动。它们跳过这一步，交给 focused_window() 自己回退。
    if let Some(pid) = focus_pid {
        if !core::is_window_action(&id) && !platform::activate_pid_and_wait(pid, 400) {
            return Err("没能把焦点还给上一个应用，动作已取消，请再点一次".to_string());
        }
        if core::is_window_action(&id) {
            // 顺手把目标记下来，让 focused_window() 优先找它；激活失败也不取消
            platform::activate_pid(pid);
        }
    }
    platform::run(&id, arg.as_deref())
}

/// 失败必须看得见：单独开一个提示条窗口，几秒后自动收起。显示在条左下角。
#[tauri::command]
fn show_toast(
    app: AppHandle,
    state: State<'_, Shared>,
    message: String,
    ok: bool,
) -> Result<(), String> {
    let (rect, seq) = {
        let mut inner = state.0.lock().unwrap_or_else(|e| e.into_inner());
        inner.pending_toast = Some((message.clone(), ok));
        inner.toast_seq += 1;
        let strip = strip_of(&inner);
        (core::toast_rect(&inner.work, &strip), inner.toast_seq)
    };
    // 首次创建提示条必须推迟到本次 IPC 回调之后（见 defer_layout），
    // 否则 Windows 上会卡在建窗，主线程不再响应。
    if let Some(w) = app.get_webview_window("toast") {
        show_toast_window(&w, &rect, &message, ok)?;
    } else {
        run_on_main_later(&app, move |h| {
            // 期间又弹了新的提示：这条已经过期，别再建/显示
            let still_wanted = {
                let state = h.state::<Shared>();
                let inner = state.0.lock().unwrap_or_else(|e| e.into_inner());
                inner.toast_seq == seq
            };
            if !still_wanted {
                return;
            }
            let w = match h.get_webview_window("toast") {
                Some(w) => w,
                None => {
                    match overlay_builder(&h, "toast", "SoulFloat 提示", rect.w, rect.h).build() {
                        Ok(w) => {
                            make_overlay(&w);
                            w
                        }
                        Err(e) => {
                            eprintln!("[soul-float] 创建提示条失败：{e}");
                            return;
                        }
                    }
                }
            };
            if let Err(e) = show_toast_window(&w, &rect, &message, ok) {
                eprintln!("[soul-float] 显示提示条失败：{e}");
            }
        });
    }

    let handle = app.clone();
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(3500));
        let state = handle.state::<Shared>();
        let inner = state.0.lock().unwrap_or_else(|e| e.into_inner());
        // 期间又显示过新提示：这条定时器已经过期，别把新提示收掉
        if inner.toast_seq != seq {
            return;
        }
        if let Some(w) = handle.get_webview_window("toast") {
            let _ = w.hide();
        }
    });
    Ok(())
}

fn show_toast_window(
    w: &tauri::WebviewWindow,
    rect: &Rect,
    message: &str,
    ok: bool,
) -> Result<(), String> {
    place(w, rect)?;
    w.show().map_err(|e| format!("显示提示条失败：{e}"))?;
    w.emit(
        "toast",
        ToastPayload {
            message: message.to_string(),
            ok,
        },
    )
    .map_err(|e| format!("通知提示条失败：{e}"))
}

#[tauri::command]
fn save_config(
    app: AppHandle,
    state: State<'_, Shared>,
    cfg: Config,
    base_gen: u64,
) -> Result<Snapshot, String> {
    let (snap, stale) = {
        let mut inner = state.0.lock().unwrap_or_else(|e| e.into_inner());
        // 前端带来的 cfg 基于它克隆时的那一版配置。磁盘被外部改过（或者 watcher 已经重读过）
        // 都会把 config_gen 推进；对不上就说明这份 cfg 过期了，拒绝覆盖。
        // 只看指纹不够：watcher 可能已经先把改动读进来了，那时指纹是「新」的，但前端仍是旧 cfg。
        let dir = config::config_dir();
        let _writer = config::lock_writer(&dir)?;
        reload_if_changed(&mut inner);
        if base_gen != inner.config_gen {
            (inner.clone(), true)
        } else {
            let (fp, content_changed) = config::save_locked(&dir, &cfg)?;
            inner.disk_fp = Some(fp);
            inner.preview = None;
            inner.collapsed = false;
            inner.cfg = cfg;
            if content_changed {
                inner.config_gen += 1;
            }
            inner.source = "file".to_string();
            inner.issues = Vec::new();
            (inner.clone(), false)
        }
    };
    if stale {
        // 外部配置已经读进内存：既要广播给界面，也要把条/弹层按新几何重排一次。
        // 只广播不重排会让前端的新列数与原生窗口/AppBar 预留对不上，而指纹已被更新，
        // 1 秒巡检不会补这一次。
        defer_layout(&app);
        return Err("配置在外部被修改过，已重新载入，请确认后重试".to_string());
    }
    // 列数、模式变了条的宽度就变，窗口与预留区都要跟着重排。
    // 推迟到本次 IPC 回调之后：可能顺手创建「更多」窗口（见 defer_layout）。
    defer_layout(&app);
    Ok(snapshot(&snap))
}

#[tauri::command]
fn reset_config(app: AppHandle, state: State<'_, Shared>) -> Result<Snapshot, String> {
    let snap = {
        let mut inner = state.0.lock().unwrap_or_else(|e| e.into_inner());
        let cfg = Config::default();
        let (fp, content_changed) = config::save_with_fingerprint(&config::config_dir(), &cfg)?;
        inner.preview = None;
        inner.collapsed = false;
        inner.cfg = cfg;
        inner.disk_fp = Some(fp);
        if content_changed {
            inner.config_gen += 1;
        }
        inner.source = "file".to_string();
        inner.issues = Vec::new();
        inner.clone()
    };
    // 推迟到本次 IPC 回调之后：可能顺手创建「更多」窗口（见 defer_layout）
    defer_layout(&app);
    Ok(snapshot(&snap))
}

/// 提示条窗口加载完先来拉一次最近一条提示，避免「第一条失败提示丢掉」。
#[tauri::command]
fn get_toast(state: State<'_, Shared>) -> Option<ToastPayload> {
    let inner = state.0.lock().unwrap_or_else(|e| e.into_inner());
    inner
        .pending_toast
        .as_ref()
        .map(|(message, ok)| ToastPayload {
            message: message.clone(),
            ok: *ok,
        })
}

/// 隐藏提示的序号：每次显示 / 隐藏都递增。延迟 hide 前核对，期间又显示了新提示就不隐藏。
static TIP_HIDE: AtomicU64 = AtomicU64::new(0);

/// 悬停提示：条只有一列宽，提示画不下，所以单独开一个窗口放在条左边。
///
/// `offset_y` 是被悬停按钮中心相对条窗口顶部的距离；`width` / `height` 是前端按提示内容
/// 量出来的尺寸——窗口尺寸必须一次给准，否则内容会被裁掉；宽度还决定气泡是「刚好裹住
/// 两个字」还是「一条 300 宽的长条」，所以由内容决定，`core::tip_rect` 只负责夹范围与摆位置。
#[tauri::command]
fn show_tip(
    app: AppHandle,
    state: State<'_, Shared>,
    text: String,
    offset_y: f64,
    width: f64,
    height: f64,
) -> Result<(), String> {
    let rect = {
        let mut inner = state.0.lock().unwrap_or_else(|e| e.into_inner());
        inner.pending_tip = Some(text.clone());
        TIP_HIDE.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let strip = strip_of(&inner);
        core::tip_rect(&inner.work, &strip, offset_y, width, height)
    };
    // 已有提示窗口直接摆位；首次创建必须推迟到本次 IPC 回调之后（见 defer_layout），
    // 否则 Windows 上会卡在建窗，主线程不再响应。
    if let Some(w) = app.get_webview_window("tip") {
        return show_tip_window(&w, &rect, &text);
    }
    run_on_main_later(&app, move |h| {
        // 鼠标可能已经移开、hide_tip 先到了：这条提示作废，别再显示出来
        let still_wanted = {
            let state = h.state::<Shared>();
            let inner = state.0.lock().unwrap_or_else(|e| e.into_inner());
            inner.pending_tip.as_deref() == Some(text.as_str())
        };
        if !still_wanted {
            return;
        }
        let w = match h.get_webview_window("tip") {
            Some(w) => w,
            None => match overlay_builder(&h, "tip", "SoulFloat 提示", rect.w, rect.h).build() {
                Ok(w) => {
                    make_overlay(&w);
                    // 提示不能挡住底下的窗口：鼠标事件全部穿透过去。
                    let _ = w.set_ignore_cursor_events(true);
                    w
                }
                Err(e) => {
                    eprintln!("[soul-float] 创建悬停提示窗口失败：{e}");
                    return;
                }
            },
        };
        if let Err(e) = show_tip_window(&w, &rect, &text) {
            eprintln!("[soul-float] 显示悬停提示失败：{e}");
        }
    });
    Ok(())
}

fn show_tip_window(w: &tauri::WebviewWindow, rect: &Rect, text: &str) -> Result<(), String> {
    place(w, rect)?;
    w.show().map_err(|e| format!("显示悬停提示失败：{e}"))?;
    w.emit("tip", text.to_string())
        .map_err(|e| format!("通知悬停提示失败：{e}"))
}

#[tauri::command]
fn hide_tip(app: AppHandle, state: State<'_, Shared>) {
    state
        .0
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .pending_tip = None;
    // 与 app.css 里 .tipbox 的 .14s 淡出同步。序号在通知前递增，
    // 这样在阻塞等待 / 通知期间到来的 show_tip 一定能取消这次隐藏。
    let seq = TIP_HIDE.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
    let Some(w) = app.get_webview_window("tip") else {
        return;
    };
    let _ = w.emit("tip-hide", ());
    let handle = app.clone();
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(140));
        let h = handle.clone();
        let _ = handle.run_on_main_thread(move || {
            if TIP_HIDE.load(std::sync::atomic::Ordering::SeqCst) != seq {
                return;
            }
            if let Some(w) = h.get_webview_window("tip") {
                let _ = w.hide();
            }
        });
    });
}

/// 悬停提示窗口加载完先拉一次，免得第一条提示丢掉。
#[tauri::command]
fn get_tip(state: State<'_, Shared>) -> Option<String> {
    state
        .0
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .pending_tip
        .clone()
}

#[cfg(windows)]
#[tauri::command]
async fn agent_icons() -> std::collections::BTreeMap<String, String> {
    tauri::async_runtime::spawn_blocking(platform::desktop::icons)
        .await
        .unwrap_or_default()
}

#[cfg(target_os = "macos")]
#[tauri::command]
fn agent_icons() -> std::collections::BTreeMap<String, String> {
    platform::macos::agent_icons()
}

#[tauri::command]
async fn agent_windows(
    window: tauri::WebviewWindow,
    available: bool,
) -> Result<Vec<(&'static str, platform::WindowInfo)>, String> {
    #[cfg(windows)]
    {
        let rows = tauri::async_runtime::spawn_blocking(desktop_windows)
            .await
            .map_err(|err| err.to_string())?;
        if window.label() == "strip" {
            let app = window.app_handle();
            let enabled = available
                && app
                    .state::<Shared>()
                    .0
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .cfg
                    .takeover_taskbar;
            if enabled && !rows.is_empty() && app.get_webview_window("agents").is_none() {
                platform::taskbar::READY.store(false, std::sync::atomic::Ordering::Release);
                run_on_main_later(app, |h| {
                    if let Err(err) = ensure_agents_window(&h) {
                        eprintln!("{err}");
                    }
                });
            }
            let targets = rows
                .iter()
                .filter(|_| enabled)
                .map(|(_, w)| (w.id.clone(), w.pid))
                .collect();
            if let Err(err) = platform::taskbar::sync(targets) {
                eprintln!("任务栏接管失败: {err}");
            }
        }
        Ok(rows)
    }
    #[cfg(not(windows))]
    {
        let _ = (window, available);
        Ok(desktop_windows())
    }
}

/// 前端加载完、事件监听挂上之后回报一次。
/// 事件通道被 ACL 拒绝时这里会收到 events=false，日志里能直接看出来。
#[tauri::command]
fn frontend_ready(app: AppHandle, role: String, events: bool) {
    if role == "strip" && events {
        run_on_main_later(&app, |h| {
            if let Err(err) = ensure_agents_window(&h) {
                eprintln!("{err}");
            }
            if let Err(err) = ensure_tip_window(&h) {
                eprintln!("{err}");
            }
        });
    }
    #[cfg(windows)]
    if role == "agents" {
        platform::taskbar::READY.store(events, std::sync::atomic::Ordering::Release);
    }
    eprintln!(
        "[soul-float] 前端就绪：{role}（事件通道{}）",
        if events { "正常" } else { "不可用" }
    );
}

/// 设置界面里的「去授权」按钮：直接打开系统里的权限页面。
#[tauri::command]
fn open_permission_settings() -> Result<(), String> {
    platform::open_permission_settings()
}

#[tauri::command]
fn open_settings(app: AppHandle, edit: Option<bool>) {
    let edit = edit.unwrap_or(false);
    run_on_main_later(&app, move |h| {
        let snap = {
            let state = h.state::<Shared>();
            let mut inner = state.0.lock().unwrap_or_else(|e| e.into_inner());
            inner.settings_edit = Some(edit);
            inner.collapsed = false;
            inner.more_open = false;
            inner.agents_open = false;
            inner.clone()
        };
        if let Err(err) = apply_layout(&h, &snap).and_then(|_| build_settings_window(&h, &snap)) {
            eprintln!("[soul-float] 打开设置失败：{err}");
            close_settings(h);
            return;
        }
        emit_state(&h, &snap);
    });
}

#[tauri::command]
fn close_settings(app: AppHandle) {
    {
        let state = app.state::<Shared>();
        let mut inner = state.0.lock().unwrap_or_else(|e| e.into_inner());
        if inner.settings_edit.take().is_none() {
            return;
        }
    }
    if let Some(panel) = app.get_webview_window("settings") {
        let _ = panel.hide();
    }
    defer_layout(&app);
}

fn build_settings_window(app: &AppHandle, snap: &Inner) -> Result<(), String> {
    let rect = core::settings_rect(&snap.work, &strip_of(snap));
    let w = if let Some(panel) = app.get_webview_window("settings") {
        let _ = panel.emit("settings-target", snap.settings_edit.unwrap_or(false));
        panel
    } else {
        let builder =
            WebviewWindowBuilder::new(app, "settings", WebviewUrl::App("index.html".into()))
                .title("灵魂侧边栏")
                .decorations(false)
                .resizable(false)
                .transparent(true)
                .shadow(false)
                .skip_taskbar(true)
                .always_on_top(true)
                .visible(false)
                .inner_size(rect.w, rect.h);
        #[cfg(target_os = "windows")]
        let builder = builder.data_directory(webview_data_dir(app));
        let panel = builder.build().map_err(|e| e.to_string())?;
        let handle = app.clone();
        panel.on_window_event(move |event| {
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                api.prevent_close();
                close_settings(handle.clone());
            }
        });
        panel
    };
    place(&w, &rect)?;
    w.show().map_err(|e| e.to_string())?;
    w.set_focus()
        .map_err(|e| format!("设置面板无法获得焦点：{e}"))
}

#[tauri::command]
fn set_collapsed(app: AppHandle, state: State<'_, Shared>, value: bool) {
    {
        let mut inner = state.0.lock().unwrap_or_else(|e| e.into_inner());
        inner.collapsed = value;
        inner.collapsed = collapsed(&inner);
    }
    defer_layout(&app);
}

#[tauri::command]
async fn dock_menu(app: AppHandle) -> Result<(), String> {
    let w = app.get_webview_window("strip").ok_or("侧栏尚未就绪")?;
    let (auto, show_installed) = {
        let state = app.state::<Shared>();
        let inner = state.0.lock().unwrap_or_else(|e| e.into_inner());
        (inner.cfg.auto_hide, inner.cfg.show_installed_agents)
    };
    let settings = MenuItem::with_id(&app, "dock-settings", "设置…", true, None::<&str>);
    let edit = MenuItem::with_id(&app, "dock-edit", "编辑按钮…", true, None::<&str>);
    let toggle = CheckMenuItem::with_id(&app, "dock-hide", "自动隐藏", true, auto, None::<&str>);
    let show_agents = CheckMenuItem::with_id(
        &app,
        "dock-agents",
        "显示已安装的 Agent",
        true,
        show_installed,
        None::<&str>,
    );
    let settings = settings.map_err(|e| e.to_string())?;
    let edit = edit.map_err(|e| e.to_string())?;
    let toggle = toggle.map_err(|e| e.to_string())?;
    let show_agents = show_agents.map_err(|e| e.to_string())?;
    let menu = Menu::with_items(&app, &[&settings, &show_agents, &toggle, &edit])
        .map_err(|e| e.to_string())?;
    // Windows 的条是 WS_EX_NOACTIVATE。muda 弹菜单前会 SetForegroundWindow，对不可激活的窗口
    // 这一步不生效，菜单可能关不掉也点不到；弹菜单期间临时恢复可聚焦，关掉后立刻改回去。
    #[cfg(target_os = "windows")]
    let previous = platform::frontmost_pid().filter(|pid| *pid != std::process::id() as i32);
    #[cfg(target_os = "windows")]
    {
        let _ = w.set_focusable(true);
        let _ = w.set_focus();
    }
    let result = w.popup_menu(&menu).map_err(|e| e.to_string());
    #[cfg(target_os = "windows")]
    {
        let _ = w.set_focusable(false);
        // 菜单只是借了一下前台，关掉后还给原来的应用，别让条把别人的焦点顶掉。
        if let Some(pid) = previous {
            platform::activate_pid(pid);
        }
    }
    result
}

#[tauri::command]
fn quit(app: AppHandle) {
    platform::release_edge();
    app.exit(0);
}

pub fn run() {
    // 先取指纹再读配置：两步之间文件被改的话，下一轮重载会读到新内容，不会漏
    let disk_fp = config::fingerprint(&config::config_dir());
    let load = config::load();
    let s = platform::screen();
    // 真正的可用区域要等事件循环跑起来才拿得到（见 setup），这里先用整屏占位。
    let work = Rect::new(0.0, 0.0, s.w, s.h);

    let shared = Shared(Mutex::new(Inner {
        focus_pid: platform::frontmost_pid(),
        cfg: load.config,
        work,
        more_open: false,
        more_mode: "more".to_string(),
        agents_open: false,
        agents_source: "codex".into(),
        agents_todo: false,
        agents_offset: 0.0,
        preview: None,
        collapsed: false,
        fit_h: None,
        settings_edit: None,
        agents_seen: String::new(),
        source: load.source,
        issues: load.issues,
        pending_toast: None,
        toast_seq: 0,
        pending_tip: None,
        disk_fp,
        config_gen: 0,
    }));

    tauri::Builder::default()
        .manage(shared)
        .invoke_handler(tauri::generate_handler![
            get_state,
            set_strip_fit,
            agent_apps_status,
            toggle_more,
            open_more_add,
            close_more,
            get_agents,
            agent_windows,
            agent_icons,
            install_agents,
            agents_hooks_status,
            remove_agents_hooks,
            clean_agents,
            show_agent_card,
            show_agent_todos,
            agent_hover,
            close_agents,
            activate_agent,
            toggle_agent,
            list_windows,
            window_focus,
            window_minimize,
            window_close,
            set_cols,
            preview_strip,
            cancel_preview,
            run_action,
            show_toast,
            get_toast,
            show_tip,
            hide_tip,
            get_tip,
            frontend_ready,
            save_config,
            reset_config,
            open_settings,
            close_settings,
            dock_menu,
            set_collapsed,
            open_permission_settings,
            quit,
        ])
        .setup(move |app| {
            let handle = app.handle().clone();

            // WebView2 的旧 profile 与更早的启动目录在后台清掉，别拖慢启动
            #[cfg(target_os = "windows")]
            {
                let cleaner = handle.clone();
                std::thread::spawn(move || cleanup_webview_runs(&cleaner));
            }

            // 初始宽度按配置里的档位给，免得先按 48 建好再被重排成别的宽度（会闪一下）
            let unit = app
                .state::<Shared>()
                .0
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .cfg
                .unit();
            let strip_builder = overlay_builder(&handle, "strip", "SoulFloat", unit, 400.0)
                .visible(false)
                .effects(strip_effects());
            // 条永远不该成为 key window：Windows 默认点击会把前台换成我们，点击 Agent 图标时
            // 就分不清「本体窗口原本在前台该收起」还是「它只是最后一个前台应用该切回来」。
            #[cfg(target_os = "windows")]
            let strip_builder = strip_builder.focusable(false);
            let strip_win = strip_builder.build()?;
            make_overlay(&strip_win);
            strip_win.on_menu_event(|window, event| match event.id().as_ref() {
                "dock-settings" => open_settings(window.app_handle().clone(), Some(false)),
                "dock-edit" => {
                    let _ = window.emit("edit-strip", ());
                }
                "dock-hide" => {
                    let _ = window.emit("toggle-auto-hide", ());
                }
                "dock-agents" => {
                    let _ = window.emit("toggle-installed-agents", ());
                }
                _ => {}
            });

            let settings = MenuItem::with_id(&handle, "settings", "打开设置", true, None::<&str>)?;
            let quit = MenuItem::with_id(&handle, "quit", "退出 SoulFloat", true, None::<&str>)?;
            let menu = Menu::with_items(&handle, &[&settings, &quit])?;
            let mut tray = TrayIconBuilder::new().menu(&menu);
            #[cfg(target_os = "macos")]
            {
                tray = tray
                    .icon(tauri::include_image!("icons/tray.png"))
                    .icon_as_template(true);
            }
            #[cfg(not(target_os = "macos"))]
            if let Some(icon) = handle.default_window_icon() {
                tray = tray.icon(icon.clone());
            }
            tray.on_menu_event(|app, event| match event.id().as_ref() {
                "settings" => {
                    open_settings(app.clone(), None);
                }
                "quit" => {
                    platform::release_edge();
                    app.exit(0)
                }
                _ => {}
            })
            .build(&handle)?;

            // 启动就自动装 hook：用户不用记 CLI。两种标记都尊重：
            // `agents.disabled` 是彻底清理，`agents.off` 是用户手动卸过——
            // 两种情况都不自动装回去，只有再跑一次 `--agents-install` 才恢复。
            if crate::agents::disabled() {
                eprintln!("[soul-float] Agents hook 已关闭（跑 --agents-install 可重新启用）");
            } else if crate::agents::off() {
                eprintln!("[soul-float] Agents hook 被手动卸载过，启动不再自动安装");
            } else if let Err(e) = crate::agents::install(&[]) {
                eprintln!("[soul-float] 自动安装 Agents hook 失败：{e}");
                // 自动安装失败不能只躺在日志里：等事件循环起来后弹一条提示，用户才知道去重装
                let h = handle.clone();
                let _ = handle.run_on_main_thread(move || {
                    let state = h.state::<Shared>();
                    let message =
                        format!("Agents hook 自动安装失败：{e}（可跑 --agents-install 重试）");
                    let _ = show_toast(h.clone(), state, message, false);
                });
            }

            // 定位必须等事件循环跑起来，而且要在主线程做：
            // setup 阶段发的 set_position 还没生效；从后台线程动窗口会与 WebView 初始化竞态，
            // 实测会直接 SIGTRAP 退出。
            let h2 = handle.clone();
            let _ = handle.run_on_main_thread(move || {
                let Some(strip_win) = h2.get_webview_window("strip") else {
                    return;
                };
                let scale = strip_win.scale_factor().unwrap_or(1.0);
                // 必须在登记预留区之前读：Windows 登记 AppBar 后工作区会变小，
                // 再读就把条自己占掉的那块也扣掉了。
                let usable = platform::usable_area(scale);

                let state = h2.state::<Shared>();
                let snap = {
                    let mut inner = state.0.lock().unwrap_or_else(|e| e.into_inner());
                    inner.work = usable;
                    inner.clone()
                };
                // 锁外重排：Windows 上这一步会抽消息队列，新页面的 get_state 还要拿锁
                let _ = apply_layout(&h2, &snap);
                let _ = strip_win.show();
                // 没授权就由 App 主动向系统申请：系统弹出授权框，用户只需要勾选。
                // 已授权时不会弹任何东西。
                if !platform::permission().granted {
                    platform::request_permission();
                }
                // 条只覆盖右侧那一条：条外的点击收不到，得靠全局鼠标监听才能「点空白处收起」。
                // 放在这里是因为事件监听需要辅助功能权限，权限申请之后才知道系统放不放行。
                platform::watch_outside_clicks();
            });

            // 屏幕可用区域变了就整体重排：平板远程 / 断开外接屏之后系统会重新匹配分辨率，
            // 条要是还按旧坐标摆，就会停在屏幕中间，条右边那一大片谁都用不了。
            // 读 NSScreen 必须在主线程，所以整段都放进主线程里做。
            let screen_watcher = handle.clone();
            std::thread::spawn(move || {
                // 分辨率切换中途系统会给出过渡值：连续两次读到同一个新值才动手，条不会来回跳
                let pending = Arc::new(Mutex::new(None::<Rect>));
                loop {
                    std::thread::sleep(std::time::Duration::from_millis(500));
                    let h = screen_watcher.clone();
                    let cand = pending.clone();
                    let _ = screen_watcher.run_on_main_thread(move || {
                        let Some(strip_win) = h.get_webview_window("strip") else {
                            return;
                        };
                        let scale = strip_win.scale_factor().unwrap_or(1.0);
                        let usable = platform::usable_area(scale);
                        // 还在等补登记（例如启动时沿用了别人留下的预留、现在它消失了）：
                        // 工作区数值可能没变，不能因为 == 就早退，否则 AppBar 永远登记不上。
                        let retry_register = platform::needs_reserve();
                        let state = h.state::<Shared>();
                        let snap = {
                            let mut inner = state.0.lock().unwrap_or_else(|e| e.into_inner());
                            let mut seen = cand.lock().unwrap_or_else(|e| e.into_inner());
                            if inner.cfg.auto_hide || !retry_register {
                                if inner.work == usable {
                                    *seen = None;
                                    // 工作区不变时也可能有迟到的系统移窗。拖宽期间尊重预览。
                                    #[cfg(target_os = "windows")]
                                    if inner.preview.is_none() {
                                        let target = dock_of(&inner);
                                        drop(seen);
                                        drop(inner);
                                        if let Err(e) = platform::windows::ensure_strip_position(
                                            native_handle(&strip_win),
                                            &target,
                                            scale,
                                        ) {
                                            eprintln!("[soul-float] 校正位置失败：{e}");
                                        }
                                    }
                                    return;
                                }
                                if *seen != Some(usable) {
                                    *seen = Some(usable);
                                    return;
                                }
                                *seen = None;
                            }
                            inner.work = usable;
                            inner.clone()
                        };
                        // 锁外重排：可能建新的 WebView2 窗口（见 apply_layout 的注释）
                        if let Err(e) = apply_layout(&h, &snap) {
                            eprintln!("[soul-float] 屏幕变化后重排失败：{e}");
                        }
                        // 条搬家之后，原先不压条的窗口可能正好压在新位置上：主动扫一遍
                        platform::rescan_windows();
                        emit_state(&h, &snap);
                    });
                }
            });

            // 配置也可能被外部改：CLI 与 MCP 都直接写文件，不会通知 App。
            // 每秒比对一次指纹，变了就重读并重排；否则界面一直用旧配置，
            // 下一次保存还会把外部改动整个覆盖掉。
            // 同一轮里顺手收 Agents 的事件：hook 只往磁盘丢文件，这里每秒合并一次。
            let agents_events = crate::agents::events_dir();
            let config_watcher = handle.clone();
            std::thread::spawn(move || loop {
                std::thread::sleep(std::time::Duration::from_millis(1000));
                // 没装 hook 时事件目录不存在：连目录都不碰，别在用户机器上留垃圾
                if agents_events.is_dir() {
                    if let Err(e) = crate::agents::poll() {
                        eprintln!("[soul-float] Agents 状态轮询失败：{e}");
                    }
                }
                // DSH 会话是现场读缓存，不产生事件文件：每秒算一次完整视图。
                // 解析结果按 (path, mtime, size) 缓存，没写的会话不会重复解析；
                // push_agents 只在内容变化时广播，浮层关着也会更新侧栏。
                let h = config_watcher.clone();
                let view = crate::agents::view();
                let _ = config_watcher.run_on_main_thread(move || push_agents(&h, view));
                let h = config_watcher.clone();
                let _ = config_watcher.run_on_main_thread(move || {
                    let state = h.state::<Shared>();
                    let reloaded = {
                        let mut inner = state.0.lock().unwrap_or_else(|e| e.into_inner());
                        reload_if_changed(&mut inner).map(|applied| (inner.clone(), applied))
                    };
                    if let Some((snap, applied)) = reloaded {
                        if applied {
                            // 锁外重排：可能建新的 WebView2 窗口（见 apply_layout 的注释）
                            if let Err(e) = apply_layout(&h, &snap) {
                                eprintln!("[soul-float] 外部改配置后重排失败：{e}");
                            }
                            // 条可能变宽/变窄：原先不压条的窗口现在可能压上了
                            platform::rescan_windows();
                        }
                        emit_state(&h, &snap);
                    }
                });
            });

            // 持续记住「最后一个获得焦点的应用」：点条的那一刻前台已经是我们自己了，
            // 只在点击时去读就永远是旧值，窗口动作会打到别处。
            let tracker = handle.clone();
            std::thread::spawn(move || {
                let own = std::process::id() as i32;
                loop {
                    std::thread::sleep(std::time::Duration::from_millis(150));
                    let Some(pid) = platform::frontmost_pid() else {
                        continue;
                    };
                    if pid == own {
                        continue;
                    }
                    let state = tracker.state::<Shared>();
                    // 拿不到锁就跳过这一轮（别人正在用），下一轮再记；锁在 state 之前释放
                    match state.0.try_lock() {
                        Ok(mut inner) => inner.focus_pid = Some(pid),
                        // 持锁的线程 panic 过：拿回内部值继续记，别让焦点追踪永久停摆
                        Err(std::sync::TryLockError::Poisoned(e)) => {
                            e.into_inner().focus_pid = Some(pid)
                        }
                        Err(std::sync::TryLockError::WouldBlock) => {}
                    };
                }
            });

            // 点条之外的空白处：收起「更多」，并通知条退出编辑态。
            // 条只覆盖右侧那一条，条外的点击收不到，所以靠全局鼠标监听拿到信号。
            let clicker = handle.clone();
            std::thread::spawn(move || loop {
                std::thread::sleep(std::time::Duration::from_millis(60));
                if !platform::take_outside_click() {
                    continue;
                }
                let h = clicker.clone();
                // 窗口操作必须在主线程做（不变量 3：后台线程动窗口会与 WebView 竞态）
                let _ = clicker.run_on_main_thread(move || {
                    let state = h.state::<Shared>();
                    let snap = {
                        let mut inner = state.0.lock().unwrap_or_else(|e| e.into_inner());
                        if !(inner.more_open || inner.agents_open) {
                            None
                        } else {
                            inner.more_open = false;
                            inner.agents_open = false;
                            Some(inner.clone())
                        }
                    };
                    // 状态没变就别广播：否则用户在任何地方点一下鼠标，条都会被整棵重画、滚动位置归零
                    if let Some(snap) = snap {
                        // 锁外重排：闭包窗口只是 hide，不会建窗，但保持同一条规矩
                        let _ = apply_layout(&h, &snap);
                        emit_state(&h, &snap);
                    }
                    for label in ["strip", "more", "agents"] {
                        if let Some(w) = h.get_webview_window(label) {
                            let _ = w.emit("outside", ());
                        }
                    }
                });
            });

            // 悬停：把光标位置告诉条，让它自己用 elementFromPoint 找按钮。
            // 条是不抢焦点的 NSPanel，WebKit 在非 key 窗口里根本不派发 pointerenter，
            // 所以 CSS :hover 和原生 title 都是死的，只能走全局监听。
            let hover = handle.clone();
            std::thread::spawn(move || {
                // 去重状态要跨主线程闭包共享：闭包是 move 的，直接捕获局部变量会被搬走
                let last: Arc<Mutex<Option<(i64, i64, bool)>>> = Arc::new(Mutex::new(None));
                loop {
                    // 16ms ≈ 60Hz：悬停提示要立刻出现，50ms 的轮询在快移鼠标时会有明显滞后
                    std::thread::sleep(std::time::Duration::from_millis(16));
                    let Some((cx, cy)) = platform::take_cursor() else {
                        continue;
                    };
                    let h = hover.clone();
                    let seen = last.clone();
                    let _ = hover.run_on_main_thread(move || {
                        let Some(w) = h.get_webview_window("strip") else {
                            return;
                        };
                        let state = h.state::<Shared>();
                        let strip = dock_of(&state.0.lock().unwrap_or_else(|e| e.into_inner()));
                        let inside = cx >= strip.x
                            && cx < strip.right()
                            && cy >= strip.y
                            && cy < strip.bottom();
                        let rx = cx - strip.x;
                        let ry = cy - strip.y;
                        // 位置没变就不发：鼠标停在按钮上不动时不必反复推事件
                        let cur = (rx.round() as i64, ry.round() as i64, inside);
                        let mut guard = seen.lock().unwrap_or_else(|e| e.into_inner());
                        if *guard == Some(cur) {
                            return;
                        }
                        *guard = Some(cur);
                        drop(guard);
                        let _ = w.emit(
                            "cursor",
                            CursorPayload {
                                x: rx,
                                y: ry,
                                inside,
                            },
                        );
                    });
                }
            });
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("启动 SoulFloat 失败")
        .run(|_app, event| {
            // 所有退出路径（托盘退出、设置里的退出、Alt+F4 关掉最后一个窗口）；被 SIGKILL / 任务管理器强杀的不会走到这里
            // 都会走到这里：Windows 的 AppBar 必须在这里注销，否则工作区会一直少一条。
            // release_edge 可以重复调用，没登记过就什么都不做。
            if let tauri::RunEvent::Exit = event {
                #[cfg(windows)]
                platform::taskbar::exit();
                platform::release_edge();
            }
        });
}
