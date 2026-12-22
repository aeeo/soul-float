//! 平台动作层：把动作 id 变成真实的系统操作。
//!
//! 两侧都是裸 FFI 声明，不引入第三方 crate：
//! - macOS：辅助功能（AX）操作窗口，CoreGraphics 注入按键与鼠标。
//! - Windows：user32 操作窗口，SendInput 注入按键与鼠标。
//!
//! macOS 侧已在本机验证过编译与权限判断；Windows 侧只有代码，**未在真机验证**，
//! 仓库里按「未实测」标注，不冒充通过。
//!
//! 开发机是 macOS 时，用 `RUSTFLAGS="--cfg soul_float_check_windows" cargo check`
//! 给 Windows 层做类型检查，证明它至少能编译。

use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Screen {
    /// 主显示器逻辑宽度。
    pub w: f64,
    /// 主显示器逻辑高度。
    pub h: f64,
}

#[derive(Debug, Clone, Serialize)]
pub struct Permission {
    pub granted: bool,
    pub hint: String,
}

/// 面板「窗口」页的一行。id 由平台层解释，前端只当不透明字符串传回来。
#[derive(Debug, Clone, Serialize)]
pub struct WindowInfo {
    pub id: String,
    pub pid: i32,
    /// 可执行文件名（不带 .exe），拿不到时为空。
    pub app: String,
    pub title: String,
    pub minimized: bool,
    pub focused: bool,
}

#[cfg(target_os = "macos")]
pub mod macos;
// Windows 层在 macOS 开发机上用 --cfg soul_float_check_windows 做类型检查，
// 证明它至少能编译；真机行为未验证。
#[cfg(any(target_os = "windows", soul_float_check_windows))]
pub mod windows;

/// 主显示器逻辑尺寸。
pub fn screen() -> Screen {
    #[cfg(target_os = "macos")]
    {
        macos::screen()
    }
    #[cfg(target_os = "windows")]
    {
        windows::screen()
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        Screen {
            w: 1280.0,
            h: 800.0,
        }
    }
}

/// 当前平台能否真正执行动作。
pub fn permission() -> Permission {
    #[cfg(target_os = "macos")]
    {
        macos::permission()
    }
    #[cfg(target_os = "windows")]
    {
        windows::permission()
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        Permission {
            granted: false,
            hint: "当前平台不支持".to_string(),
        }
    }
}

/// 本机已安装的 Agent 应用 id（侧栏只给已安装 / 已打开的 Agent 留位置）。
pub fn installed_agents() -> Vec<&'static str> {
    #[cfg(target_os = "windows")]
    {
        desktop::installed_keys()
    }
    #[cfg(target_os = "macos")]
    {
        macos::installed_agent_keys()
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        Vec::new()
    }
}

/// DSH CLI 是否在运行。`None` 表示这个平台没有可用的进程探测，调用方可以退到会话缓存判断。
pub fn dsh_cli_running() -> Option<bool> {
    #[cfg(target_os = "windows")]
    {
        windows::dsh_cli_running()
    }
    #[cfg(target_os = "macos")]
    {
        macos::dsh_cli_running()
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        None
    }
}

/// 主动申请系统权限（macOS：辅助功能，没授权时系统弹出授权框，用户只需勾选）。
/// 返回当前是否已授权；其他平台不需要，恒为 true。
pub fn request_permission() -> bool {
    #[cfg(target_os = "macos")]
    {
        macos::request_permission()
    }
    #[cfg(not(target_os = "macos"))]
    {
        true
    }
}

/// 打开系统里管理该权限的页面。其他平台没有这一页，什么都不做。
pub fn open_permission_settings() -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        macos::open_permission_settings()
    }
    #[cfg(not(target_os = "macos"))]
    {
        Ok(())
    }
}

/// 由各平台在完成权限与动作检查后调用。
#[cfg(any(target_os = "macos", target_os = "windows", soul_float_check_windows))]
fn run_script(arg: Option<&str>) -> Result<String, String> {
    let raw = arg.ok_or("runScript 需要参数：脚本绝对路径")?;
    // 支持 ~/ 开头：先展开成家目录，再按绝对路径检查
    let a = crate::core::expand_home(raw);
    let path = std::path::Path::new(&a);
    if !path.is_absolute() {
        return Err("runScript 需要脚本的绝对路径，或以 ~/ 开头的路径".into());
    }
    if !path.is_file() {
        return Err(format!("脚本不存在：{a}"));
    }
    std::process::Command::new(&a)
        .spawn()
        .map_err(|e| format!("运行脚本失败：{e}"))?;
    Ok(format!("已运行 {a}"))
}

#[cfg(all(test, any(target_os = "macos", target_os = "windows")))]
#[test]
fn script_rejects_missing_and_relative_paths() {
    assert!(run_script(None).is_err());
    assert!(run_script(Some("./relative.sh")).is_err());
    let dir = std::env::temp_dir();
    assert!(run_script(dir.to_str()).is_err());
}

/// 执行一个动作。成功返回给人看的一句话，失败返回原因。
pub fn run(id: &str, arg: Option<&str>) -> Result<String, String> {
    #[cfg(target_os = "macos")]
    {
        macos::run(id, arg)
    }
    #[cfg(target_os = "windows")]
    {
        windows::run(id, arg)
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        let _ = (id, arg);
        Err("当前平台不支持".to_string())
    }
}

/// 当前前台应用的 pid（拿不到返回 None）。
pub fn frontmost_pid() -> Option<i32> {
    #[cfg(target_os = "macos")]
    {
        macos::frontmost_pid()
    }
    #[cfg(target_os = "windows")]
    {
        windows::frontmost_pid()
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        None
    }
}

/// 把焦点还给指定 pid 的应用。
pub fn activate_pid(pid: i32) {
    #[cfg(target_os = "macos")]
    {
        macos::activate_pid(pid)
    }
    #[cfg(target_os = "windows")]
    {
        windows::activate_pid(pid)
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        let _ = pid;
    }
}

/// 按会话的工作目录 / 标题找窗口，找到就恢复并置前，返回窗口标题。
/// hook 数据里没有 HWND，只能拿 cwd 与标题对窗口（详见各平台实现）。
pub fn focus_session(cwd: &str, title: &str) -> Result<String, String> {
    #[cfg(target_os = "macos")]
    {
        macos::focus_session(cwd, title)
    }
    #[cfg(target_os = "windows")]
    {
        windows::focus_session(cwd, title)
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        let _ = (cwd, title);
        Err("当前平台不支持按会话切窗口".to_string())
    }
}

/// 当前桌面上人能看见的顶层窗口，最前（获得焦点）的排第一。
/// 拿不到窗口信息时返回空表，不报错：空列表本身就是「暂时没有可管理的窗口」。
pub fn list_windows() -> Vec<WindowInfo> {
    #[cfg(target_os = "macos")]
    {
        macos::list_windows()
    }
    #[cfg(target_os = "windows")]
    {
        windows::list_windows()
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        Vec::new()
    }
}

/// 把指定窗口切到前台（最小化的先恢复）。
pub fn focus_window(id: &str) -> Result<String, String> {
    #[cfg(target_os = "macos")]
    {
        macos::focus_window(id)
    }
    #[cfg(target_os = "windows")]
    {
        windows::focus_window(id)
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        let _ = id;
        Err("当前平台不支持窗口操作".to_string())
    }
}

/// 最小化 / 还原切换，返回操作后是否最小化。
pub fn toggle_minimize(id: &str) -> Result<bool, String> {
    #[cfg(target_os = "macos")]
    {
        macos::toggle_minimize(id)
    }
    #[cfg(target_os = "windows")]
    {
        windows::toggle_minimize(id)
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        let _ = id;
        Err("当前平台不支持窗口操作".to_string())
    }
}

/// 请求关闭窗口（等同点标题栏关闭按钮）。
pub fn close_window(id: &str) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        macos::close_window_by_id(id)
    }
    #[cfg(target_os = "windows")]
    {
        windows::close_window(id)
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        let _ = id;
        Err("当前平台不支持窗口操作".to_string())
    }
}

/// 按应用名 / 窗口标题把某个应用的窗口置前。用于「会话定位不到具体窗口」时的兜底。
pub fn focus_window_of_app(names: &[&str]) -> Option<String> {
    #[cfg(target_os = "windows")]
    {
        windows::focus_window_of_app(names)
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = names;
        None
    }
}

/// 诊断一个窗口为什么操作失败：会话、窗口站、桌面、完整性级别与可见性（只读，不改窗口状态）。
pub fn debug_window(id: &str) -> Result<String, String> {
    #[cfg(target_os = "windows")]
    {
        windows::debug_window(id)
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = id;
        Err("窗口诊断只实现了 Windows".to_string())
    }
}

/// 把焦点还给指定 pid 的应用，并等它真的成为前台（最多 `max_ms` 毫秒）。
/// 返回是否确认成功。死等固定时长不可靠：第一次还焦点时系统还在处理我们自己的激活，
/// 按键会打到悬浮条自己身上，表现为「第一下点了没反应」。
pub fn activate_pid_and_wait(pid: i32, max_ms: u64) -> bool {
    #[cfg(target_os = "macos")]
    {
        macos::activate_pid_and_wait(pid, max_ms)
    }
    #[cfg(target_os = "windows")]
    {
        // 不能直接返回 true：注入按键前必须确认焦点真的回来了，
        // 否则按键会打到条自己身上（不变量 12 的安全网）。
        windows::activate_pid(pid);
        let deadline = std::time::Instant::now() + std::time::Duration::from_millis(max_ms);
        loop {
            if frontmost_pid() == Some(pid) {
                return true;
            }
            if std::time::Instant::now() >= deadline {
                return false;
            }
            std::thread::sleep(std::time::Duration::from_millis(8));
        }
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        let _ = (pid, max_ms);
        false
    }
}

/// 开始监听「条之外的鼠标按下」，用于点空白处退出编辑 / 收起「更多」。
/// 需要辅助功能权限；其他平台没有这一层，调用是空操作。
pub fn watch_outside_clicks() {
    #[cfg(target_os = "macos")]
    {
        macos::watch_outside_clicks();
    }
}

/// 取走一次「条外点击」信号（读后清零）。没有监听时恒为 false。
pub fn take_outside_click() -> bool {
    #[cfg(target_os = "macos")]
    {
        macos::take_outside_click()
    }
    #[cfg(not(target_os = "macos"))]
    {
        false
    }
}

/// 立刻刷新平台层缓存的「我们自己的窗口矩形」。窗口搬家之后调一次，
/// 否则刚弹出的「更多」会被条外点击监听误判成条外而自己关掉。
pub fn refresh_own_rects() {
    #[cfg(target_os = "macos")]
    {
        macos::refresh_own_rects();
    }
    #[cfg(not(target_os = "macos"))]
    {}
}

/// 取走最近一次鼠标移动的屏幕坐标（逻辑像素，读后清零）。没有监听时恒为 None。
pub fn take_cursor() -> Option<(f64, f64)> {
    #[cfg(target_os = "macos")]
    {
        macos::take_cursor()
    }
    #[cfg(not(target_os = "macos"))]
    {
        None
    }
}

/// 布局用的可用区域（逻辑像素）：macOS 扣菜单栏；Windows 扣任务栏，并把本进程登记的
/// AppBar 预留宽度加回来。给其他窗口算避让范围时不要用它。
pub fn usable_area(scale: f64) -> crate::core::Rect {
    #[cfg(target_os = "macos")]
    {
        macos::usable_area(scale)
    }
    #[cfg(target_os = "windows")]
    {
        windows::usable_area(scale)
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        let _ = scale;
        crate::core::Rect::new(0.0, 0.0, 1280.0, 800.0)
    }
}

/// 把原生窗口设成悬浮层（置顶、跟随所有桌面、不因失活隐藏）。
///
/// # Safety
///
/// `ns_window` 必须是有效的窗口指针，且只在主线程调用。
pub unsafe fn style_overlay(ns_window: *mut std::ffi::c_void) {
    #[cfg(target_os = "macos")]
    {
        unsafe { macos::style_overlay(ns_window) }
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = ns_window;
    }
}

/// 给条预留屏幕空间，并让其他窗口最大化 / 调整大小时避开它。
///
/// `strip` 是条的矩形（逻辑像素），`handle` 是条窗口的原生句柄（Windows 的 HWND，其余平台传 0），
/// `scale` 是缩放系数。可以重复调用：条的宽度变了就再调一次。
/// - Windows：向系统登记 AppBar，和任务栏同一机制，最大化、双击标题栏、贴靠由系统自己避开。
/// - macOS：系统没有预留接口，起一个后台线程盯前台窗口，放大 / 调整大小越过条就收窄到条左侧。
pub fn reserve_edge(handle: isize, strip: &crate::core::Rect, scale: f64) {
    #[cfg(target_os = "macos")]
    {
        let _ = (handle, scale);
        macos::watch_strip(strip);
    }
    #[cfg(target_os = "windows")]
    {
        windows::reserve_appbar(handle, strip, scale);
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        let _ = (handle, strip, scale);
    }
}

/// 让平台层立刻重新扫一遍窗口并收窄压在条上的那些（屏幕分辨率变了之后用）。
pub fn rescan_windows() {
    #[cfg(target_os = "macos")]
    {
        macos::rescan_windows();
    }
}

/// 撤销 `reserve_edge`：退出前必须调用，否则 Windows 的工作区会一直少一条。
pub fn release_edge() {
    #[cfg(target_os = "macos")]
    {
        macos::unwatch_strip();
    }
    #[cfg(target_os = "windows")]
    {
        windows::release_appbar();
    }
}

/// 平台层是不是正等着（重新）预留：Windows 上没登记、也没沿用别人的预留时返回 true。
/// 巡检线程据此强制重排一次，把「残留预留消失后工作区数值没变」的登记补上。
pub fn needs_reserve() -> bool {
    #[cfg(target_os = "windows")]
    {
        windows::needs_reserve()
    }
    #[cfg(not(target_os = "windows"))]
    {
        false
    }
}

/// 本平台明确不支持的动作 id。
pub fn unsupported() -> &'static [&'static str] {
    #[cfg(target_os = "macos")]
    {
        macos::UNSUPPORTED
    }
    #[cfg(target_os = "windows")]
    {
        windows::UNSUPPORTED
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        &[]
    }
}

#[cfg(windows)]
pub mod desktop;

#[cfg(windows)]
pub mod taskbar;
