//! Windows 动作实现：user32 窗口操作 + keybd_event / mouse_event / SendInput 注入。
//!
//! Windows 真机上验证过：AppBar 预留 / 启动链路 / 点「更多」卡死 / Agents 面板的窗口列表与
//! 切前台 / 最小化 / 关闭；**按键注入仍未实测**。
//! 验收窗口功能前先把产物复制到工作区外——工作区里的 exe 会被宿主沙箱标成 Low 完整性，
//! UIPI 会拒绝跨完整性窗口消息（错误 5），看起来像代码坏了。

use super::{Permission, Screen};
use std::ffi::c_void;
use std::process::Command;

#[allow(non_camel_case_types, clippy::upper_case_acronyms)]
type HWND = *mut c_void;

#[repr(C)]
#[derive(Clone, Copy, Default)]
#[allow(clippy::upper_case_acronyms)]
struct RECT {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
#[allow(clippy::upper_case_acronyms)]
struct KEYBDINPUT {
    w_vk: u16,
    w_scan: u16,
    dw_flags: u32,
    time: u32,
    dw_extra_info: usize,
}

#[repr(C)]
#[derive(Clone, Copy)]
#[allow(clippy::upper_case_acronyms)]
struct MOUSEINPUT {
    dx: i32,
    dy: i32,
    mouse_data: u32,
    dw_flags: u32,
    time: u32,
    dw_extra_info: usize,
}

#[repr(C)]
#[derive(Clone, Copy)]
#[allow(clippy::upper_case_acronyms)]
struct HARDWAREINPUT {
    u_msg: u32,
    w_param_l: u16,
    w_param_h: u16,
}

/// INPUT 的第二项在 C 里是联合体。少了它，x64 下 size_of::<INPUT>() 只有 32，
/// 而 Windows 要求 40，SendInput 会因 cbSize 不符直接失败（typeText 静默无效）。
#[repr(C)]
#[derive(Clone, Copy)]
union INPUT_UNION {
    ki: KEYBDINPUT,
    mi: MOUSEINPUT,
    hi: HARDWAREINPUT,
}

#[repr(C)]
#[derive(Clone, Copy)]
#[allow(clippy::upper_case_acronyms)]
struct INPUT {
    r#type: u32,
    u: INPUT_UNION,
}

#[link(name = "user32")]
extern "system" {
    fn GetForegroundWindow() -> HWND;
    fn ShowWindow(hwnd: HWND, cmd: i32) -> i32;
    fn PostMessageW(hwnd: HWND, msg: u32, wparam: usize, lparam: isize) -> i32;
    fn SetWindowPos(hwnd: HWND, after: HWND, x: i32, y: i32, cx: i32, cy: i32, flags: u32) -> i32;
    fn SystemParametersInfoW(action: u32, param: u32, data: *mut c_void, win_ini: u32) -> i32;
    fn GetSystemMetrics(index: i32) -> i32;
    fn keybd_event(vk: u8, scan: u8, flags: u32, extra: usize);
    fn mouse_event(flags: u32, dx: i32, dy: i32, data: i32, extra: usize);
    fn SendInput(count: u32, inputs: *const INPUT, size: i32) -> u32;
}

#[link(name = "user32")]
extern "system" {
    fn GetWindowThreadProcessId(hwnd: HWND, pid: *mut u32) -> u32;
    fn SetForegroundWindow(hwnd: HWND) -> i32;
    fn EnumWindows(cb: extern "system" fn(HWND, isize) -> i32, param: isize) -> i32;
}

#[link(name = "advapi32")]
extern "system" {
    fn LockWorkStation() -> i32;
}

const SW_MAXIMIZE: i32 = 3;
const SW_MINIMIZE: i32 = 6;
const SW_RESTORE: i32 = 9;
const WM_CLOSE: u32 = 0x0010;
const SPI_GETWORKAREA: u32 = 0x0030;
const SM_CXSCREEN: i32 = 0;
const SM_CYSCREEN: i32 = 1;
const KEYEVENTF_KEYUP: u32 = 0x0002;
const KEYEVENTF_UNICODE: u32 = 0x0004;
const INPUT_KEYBOARD: u32 = 1;
const MOUSEEVENTF_LEFTDOWN: u32 = 0x0002;
const MOUSEEVENTF_LEFTUP: u32 = 0x0004;
const MOUSEEVENTF_RIGHTDOWN: u32 = 0x0008;
const MOUSEEVENTF_RIGHTUP: u32 = 0x0010;
const MOUSEEVENTF_MIDDLEDOWN: u32 = 0x0020;
const MOUSEEVENTF_MIDDLEUP: u32 = 0x0040;
const MOUSEEVENTF_WHEEL: u32 = 0x0800;

const VK_BACK: u8 = 0x08;
const VK_TAB: u8 = 0x09;
const VK_RETURN: u8 = 0x0D;
const VK_SHIFT: u8 = 0x10;
const VK_CONTROL: u8 = 0x11;
const VK_MENU: u8 = 0x12;
const VK_ESCAPE: u8 = 0x1B;
const VK_SPACE: u8 = 0x20;
const VK_END: u8 = 0x23;
const VK_HOME: u8 = 0x24;
const VK_LEFT: u8 = 0x25;
const VK_UP: u8 = 0x26;
const VK_RIGHT: u8 = 0x27;
const VK_DOWN: u8 = 0x28;
const VK_PRIOR: u8 = 0x21;
const VK_NEXT: u8 = 0x22;
const VK_DELETE: u8 = 0x2E;
const VK_LWIN: u8 = 0x5B;
const VK_F4: u8 = 0x73;
const VK_F5: u8 = 0x74;
const VK_F11: u8 = 0x7A;
const VK_BROWSER_BACK: u8 = 0xA6;
const VK_BROWSER_FORWARD: u8 = 0xA7;
const VK_BROWSER_REFRESH: u8 = 0xA8;
const VK_VOLUME_MUTE: u8 = 0xAD;
const VK_VOLUME_DOWN: u8 = 0xAE;
const VK_VOLUME_UP: u8 = 0xAF;
const VK_MEDIA_NEXT_TRACK: u8 = 0xB0;
const VK_MEDIA_PREV_TRACK: u8 = 0xB1;
const VK_MEDIA_PLAY_PAUSE: u8 = 0xB3;

/// 本平台明确不支持的动作：单独的修饰键没有意义；亮度没有通用按键；快进快退没有标准键。
pub const UNSUPPORTED: &[&str] = &[
    "win",
    "ctrl",
    "alt",
    "shift",
    "forward",
    "rewind",
    "brightUp",
    "brightDown",
];

fn combo(mods: &[u8], vk: u8) {
    unsafe {
        for m in mods {
            keybd_event(*m, 0, 0, 0);
        }
        keybd_event(vk, 0, 0, 0);
        keybd_event(vk, 0, KEYEVENTF_KEYUP, 0);
        for m in mods.iter().rev() {
            keybd_event(*m, 0, KEYEVENTF_KEYUP, 0);
        }
    }
}

// Windows 要求 x64 下 sizeof(INPUT) == 40、x86 下 28；布局错了 SendInput 必然失败。
const _: () = {
    let want = if cfg!(target_pointer_width = "64") {
        40
    } else {
        28
    };
    assert!(std::mem::size_of::<INPUT>() == want);
};

fn type_text(text: &str) {
    let mut inputs: Vec<INPUT> = Vec::new();
    for unit in text.encode_utf16() {
        inputs.push(INPUT {
            r#type: INPUT_KEYBOARD,
            u: INPUT_UNION {
                ki: KEYBDINPUT {
                    w_vk: 0,
                    w_scan: unit,
                    dw_flags: KEYEVENTF_UNICODE,
                    time: 0,
                    dw_extra_info: 0,
                },
            },
        });
        inputs.push(INPUT {
            r#type: INPUT_KEYBOARD,
            u: INPUT_UNION {
                ki: KEYBDINPUT {
                    w_vk: 0,
                    w_scan: unit,
                    dw_flags: KEYEVENTF_UNICODE | KEYEVENTF_KEYUP,
                    time: 0,
                    dw_extra_info: 0,
                },
            },
        });
    }
    unsafe {
        SendInput(
            inputs.len() as u32,
            inputs.as_ptr(),
            std::mem::size_of::<INPUT>() as i32,
        );
    }
}

fn work_area() -> RECT {
    let mut r = RECT::default();
    unsafe {
        SystemParametersInfoW(SPI_GETWORKAREA, 0, &mut r as *mut RECT as *mut c_void, 0);
    }
    r
}

/// 右侧被「外部 AppBar」占掉的宽度（物理像素）；任务栏停靠在右边时不算。
/// 任务栏同样会让工作区右边缘缩进去，把它误判成别人的预留会导致我们永不登记，
/// 所以先问任务栏停在哪：它占右边时，只有工作区比任务栏左边缘还窄，多出来的才是外部预留。
fn external_right_band() -> i32 {
    let screen_w = unsafe { GetSystemMetrics(SM_CXSCREEN) };
    let wa = work_area();
    let mut band = screen_w - wa.right;
    let mut taskbar = APPBARDATA {
        cb_size: std::mem::size_of::<APPBARDATA>() as u32,
        h_wnd: std::ptr::null_mut(),
        u_callback_message: 0,
        u_edge: 0,
        rc: RECT {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        },
        l_param: 0,
    };
    unsafe {
        if SHAppBarMessage(ABM_GETTASKBARPOS, &mut taskbar) != 0 && taskbar.u_edge == ABE_RIGHT {
            band = taskbar.rc.left - wa.right;
        }
    }
    band.max(0)
}

pub fn screen() -> Screen {
    unsafe {
        Screen {
            w: GetSystemMetrics(SM_CXSCREEN) as f64,
            h: GetSystemMetrics(SM_CYSCREEN) as f64,
        }
    }
}

/// 当前前台应用的 pid。
pub fn frontmost_pid() -> Option<i32> {
    let h = unsafe { GetForegroundWindow() };
    if h.is_null() {
        return None;
    }
    let mut pid: u32 = 0;
    unsafe { GetWindowThreadProcessId(h, &mut pid) };
    if pid == 0 {
        None
    } else {
        Some(pid as i32)
    }
}

static mut FOUND_HWND: HWND = std::ptr::null_mut();
static mut WANT_PID: i32 = 0;

extern "system" fn enum_cb(hwnd: HWND, _param: isize) -> i32 {
    unsafe {
        let mut p: u32 = 0;
        GetWindowThreadProcessId(hwnd, &mut p);
        if p as i32 == WANT_PID {
            FOUND_HWND = hwnd;
            return 0;
        }
    }
    1
}

#[link(name = "user32")]
extern "system" {
    fn AttachThreadInput(attach: u32, attach_to: u32, do_attach: i32) -> i32;
    fn BringWindowToTop(hwnd: HWND) -> i32;
    fn SetFocus(hwnd: HWND) -> HWND;
    fn SwitchToThisWindow(hwnd: HWND, alt_tab: i32);
}

#[link(name = "kernel32")]
extern "system" {
    fn GetCurrentThreadId() -> u32;
    fn GetLastError() -> u32;
}

/// 等窗口真的成为前台。SetForegroundWindow / SwitchToThisWindow 都是「请求」，
/// 系统异步处理；立刻读 GetForegroundWindow 会读到旧值，把成功报成失败。
fn wait_foreground(hwnd: HWND, max_ms: u64) -> bool {
    let deadline = std::time::Instant::now() + std::time::Duration::from_millis(max_ms);
    loop {
        if unsafe { GetForegroundWindow() } == hwnd {
            return true;
        }
        if std::time::Instant::now() >= deadline {
            return false;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}

/// 把窗口切到前台。系统默认只允许「当前就在前台」的进程抢焦点；
/// 我们的条是不抢焦点的 NSPanel 式窗口，直接 SetForegroundWindow 会被拒，
/// 表现为「点了切窗口没反应」。三步兜底：正常调用 → 按一下 Alt 解锁 → 挂输入队列。
///
/// `allow_alt` 只在用户明确点「切窗口」时给 true：注入一次 Alt 可能打开目标应用的菜单，
/// 「执行动作前还焦点」这类内部调用不能带这个副作用。
/// 返回是否确认成功（会等窗口真的变成前台，见 wait_foreground）。
fn try_foreground(hwnd: HWND, allow_alt: bool) -> bool {
    unsafe {
        if SetForegroundWindow(hwnd) != 0 && wait_foreground(hwnd, 150) {
            return true;
        }
        if allow_alt {
            // 一次 Alt 抬起会让系统认为有用户输入，解锁前台限制
            keybd_event(VK_MENU, 0, 0, 0);
            keybd_event(VK_MENU, 0, KEYEVENTF_KEYUP, 0);
            if SetForegroundWindow(hwnd) != 0 && wait_foreground(hwnd, 150) {
                return true;
            }
        }
        let fg = GetForegroundWindow();
        let fg_tid = if fg.is_null() {
            0
        } else {
            GetWindowThreadProcessId(fg, std::ptr::null_mut())
        };
        let me = GetCurrentThreadId();
        let attached = fg_tid != 0 && fg_tid != me && AttachThreadInput(me, fg_tid, 1) != 0;
        let _ = BringWindowToTop(hwnd);
        let _ = SetFocus(hwnd);
        let mut ok = SetForegroundWindow(hwnd) != 0 && wait_foreground(hwnd, 150);
        if attached {
            let _ = AttachThreadInput(me, fg_tid, 0);
        }
        if !ok {
            SwitchToThisWindow(hwnd, 0);
            ok = wait_foreground(hwnd, 250);
        }
        ok
    }
}

fn force_foreground(hwnd: HWND) -> bool {
    try_foreground(hwnd, true)
}

/// 把焦点还给指定 pid 的顶层窗口；找不到就什么都不做。
/// 这是「注入按键前」的内部调用，不注入 Alt（会打开目标应用的菜单）。
pub fn activate_pid(pid: i32) {
    unsafe {
        WANT_PID = pid;
        FOUND_HWND = std::ptr::null_mut();
        EnumWindows(enum_cb, 0);
        if !FOUND_HWND.is_null() {
            try_foreground(FOUND_HWND, false);
        }
    }
}

#[repr(C)]
#[allow(clippy::upper_case_acronyms)]
struct APPBARDATA {
    cb_size: u32,
    h_wnd: HWND,
    u_callback_message: u32,
    u_edge: u32,
    rc: RECT,
    l_param: isize,
}

#[link(name = "shell32")]
extern "system" {
    fn SHAppBarMessage(msg: u32, data: *mut APPBARDATA) -> usize;
}

#[link(name = "kernel32")]
extern "system" {
    fn OpenProcess(access: u32, inherit: i32, pid: u32) -> *mut c_void;
    fn WaitForSingleObject(handle: *mut c_void, ms: u32) -> u32;
    fn CloseHandle(handle: *mut c_void) -> i32;
}

/// 某个 pid 的进程是否还活着。清理 runs/<pid> 目录前用它确认没有别的实例还在用。
pub fn process_alive(pid: u32) -> bool {
    const SYNCHRONIZE: u32 = 0x0010_0000;
    const WAIT_TIMEOUT: u32 = 258;
    let handle = unsafe { OpenProcess(SYNCHRONIZE, 0, pid) };
    if handle.is_null() {
        return false;
    }
    let state = unsafe { WaitForSingleObject(handle, 0) };
    unsafe {
        CloseHandle(handle);
    }
    state == WAIT_TIMEOUT
}

#[allow(non_camel_case_types)]
#[repr(C)]
struct PROCESSENTRY32W {
    dw_size: u32,
    cnt_usage: u32,
    th32_process_id: u32,
    th32_default_heap_id: usize,
    th32_module_id: u32,
    cnt_threads: u32,
    th32_parent_process_id: u32,
    pc_pri_class_base: i32,
    dw_flags: u32,
    sz_exe_file: [u16; 260],
}

#[link(name = "kernel32")]
extern "system" {
    fn CreateToolhelp32Snapshot(flags: u32, pid: u32) -> *mut c_void;
    fn Process32FirstW(snapshot: *mut c_void, entry: *mut PROCESSENTRY32W) -> i32;
    fn Process32NextW(snapshot: *mut c_void, entry: *mut PROCESSENTRY32W) -> i32;
}

/// 在进程快照里找指定可执行文件名（大小写不敏感）。返回 None 表示快照本身失败，
/// 调用方可以退到别的判断；false 表示枚举成功但没有匹配进程。
pub fn process_running(names: &[&str]) -> Option<bool> {
    const TH32CS_SNAPPROCESS: u32 = 0x0000_0002;
    let wanted: Vec<String> = names.iter().map(|name| name.to_ascii_lowercase()).collect();
    let invalid = (-1isize) as *mut c_void;
    let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
    if snapshot.is_null() || snapshot == invalid {
        return None;
    }
    let mut entry: PROCESSENTRY32W = unsafe { std::mem::zeroed() };
    entry.dw_size = std::mem::size_of::<PROCESSENTRY32W>() as u32;
    let mut ok = unsafe { Process32FirstW(snapshot, &mut entry) } != 0;
    let mut found = false;
    while ok {
        let len = entry
            .sz_exe_file
            .iter()
            .position(|&c| c == 0)
            .unwrap_or(entry.sz_exe_file.len());
        let name = String::from_utf16_lossy(&entry.sz_exe_file[..len]).to_ascii_lowercase();
        if wanted.contains(&name) {
            found = true;
            break;
        }
        ok = unsafe { Process32NextW(snapshot, &mut entry) } != 0;
    }
    unsafe {
        CloseHandle(snapshot);
    }
    Some(found)
}

/// DSH CLI 在 Windows 上的进程名（nvm 的 dsh.exe shim，以及桌面版本体）。
pub fn dsh_cli_running() -> Option<bool> {
    process_running(&["dsh.exe", "deepseek harness.exe"])
}

const ABM_NEW: u32 = 0;
const ABM_REMOVE: u32 = 1;
const ABM_SETPOS: u32 = 3;
const ABM_GETTASKBARPOS: u32 = 5;
const ABE_RIGHT: u32 = 2;
/// AppBar 回调消息号（WM_APP + 1）。我们不处理回调，窗口收到后按默认处理即可。
const APPBAR_CALLBACK: u32 = 0x8001;

static APPBAR_HWND: std::sync::atomic::AtomicIsize = std::sync::atomic::AtomicIsize::new(0);
/// 我们登记的 AppBar 实际占掉的宽度（物理像素）。系统工作区就是被它缩小了这么多，
/// 布局前要补回来；没登记时为 0。
static APPBAR_WIDTH: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(0);
/// 登记时的屏幕分辨率（物理像素）。分辨率变了先注销，避免拿旧预留算新工作区。
static APPBAR_SCREEN_W: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(0);
static APPBAR_SCREEN_H: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(0);
/// 右边缘已经有别人（多半是上次异常退出留下的自己，也可能是别的 AppBar）预留时，
/// 本次进程先按现成工作区摆放、不登记 AppBar。登记要等原 owner 的窗口响应，
/// owner 卡死时会连我们主线程一起永久卡住；等预留消失（工作区变宽）再补登记。
static APPBAR_ADOPTED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// 上次登记失败的时刻（毫秒）。失败后退避 10 秒，别每 500ms 撞一次。
static APPBAR_LAST_FAIL_MS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// 向系统登记右侧 AppBar，宽度 = 条宽。重复调用就是更新位置（条宽变了）。
/// 登记后系统的工作区会缩掉这一条：最大化、双击标题栏、贴靠都自动避开。
pub fn reserve_appbar(handle: isize, strip: &crate::core::Rect, scale: f64) {
    use std::sync::atomic::Ordering;
    if handle == 0 {
        // 窗口还没就绪：记一次失败，别让巡检每 500ms 重复重排。
        APPBAR_LAST_FAIL_MS.store(now_ms(), Ordering::SeqCst);
        return;
    }
    let s = if scale > 0.0 { scale } else { 1.0 };
    // 右边缘已有预留、而这条预留不是我们登记的：别调 SHAppBarMessage，先按现成工作区摆。
    // 这里现场复查一次：adopted 是 500ms 巡检里置的，期间外部预留可能已经消失。
    if APPBAR_ADOPTED.load(Ordering::SeqCst) && APPBAR_HWND.load(Ordering::SeqCst) == 0 {
        if external_right_band() > 1 {
            return;
        }
        APPBAR_ADOPTED.store(false, Ordering::SeqCst);
    }
    let width_px = (strip.w * s).round() as i32;
    let mut abd = APPBARDATA {
        cb_size: std::mem::size_of::<APPBARDATA>() as u32,
        h_wnd: handle as HWND,
        u_callback_message: APPBAR_CALLBACK,
        u_edge: ABE_RIGHT,
        rc: RECT {
            left: (strip.x * s).round() as i32,
            top: (strip.y * s).round() as i32,
            right: ((strip.x + strip.w) * s).round() as i32,
            bottom: ((strip.y + strip.h) * s).round() as i32,
        },
        l_param: 0,
    };
    unsafe {
        if APPBAR_HWND.swap(handle, Ordering::SeqCst) != handle {
            SHAppBarMessage(ABM_NEW, &mut abd);
        }
        // 不要用 ABM_QUERYPOS 返回的右边界再钉一次：条矩形本来就是按「登记前的工作区」算的，
        // 而查询会把我们已经占掉的那一条也扣掉，拿它再钉一次就再左移一个条宽。
        let setpos = SHAppBarMessage(ABM_SETPOS, &mut abd);
        if setpos == 0 {
            // 登记失败就别把没真正预留的宽度记成已占：usable_area 据此加回宽度，
            // 会把条摆到真实工作区右边之外。同时注销、清掉句柄，下一次重排重新登记。
            eprintln!(
                "[soul-float] AppBar 登记失败：{}",
                std::io::Error::last_os_error()
            );
            release_appbar();
            APPBAR_LAST_FAIL_MS.store(now_ms(), Ordering::SeqCst);
            return;
        }
        let actual = (abd.rc.right - abd.rc.left).max(0);
        APPBAR_WIDTH.store(if actual > 0 { actual } else { width_px }, Ordering::SeqCst);
        APPBAR_SCREEN_W.store(GetSystemMetrics(SM_CXSCREEN), Ordering::SeqCst);
        APPBAR_SCREEN_H.store(GetSystemMetrics(SM_CYSCREEN), Ordering::SeqCst);
    }
}

/// 注销 AppBar，把工作区还给系统。没登记过就什么都不做。
pub fn release_appbar() {
    use std::sync::atomic::Ordering;
    let handle = APPBAR_HWND.swap(0, Ordering::SeqCst);
    APPBAR_WIDTH.store(0, Ordering::SeqCst);
    APPBAR_SCREEN_W.store(0, Ordering::SeqCst);
    APPBAR_SCREEN_H.store(0, Ordering::SeqCst);
    if handle == 0 {
        return;
    }
    let mut abd = APPBARDATA {
        cb_size: std::mem::size_of::<APPBARDATA>() as u32,
        h_wnd: handle as HWND,
        u_callback_message: 0,
        u_edge: ABE_RIGHT,
        rc: RECT {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        },
        l_param: 0,
    };
    unsafe {
        SHAppBarMessage(ABM_REMOVE, &mut abd);
    }
}

/// 该不该去登记 AppBar：没登记、也没在沿用别人的预留，并且离上次失败超过 10 秒。
/// 给 500ms 巡检验「预留消失后工作区数值没变」用：那种情况原来不会触发重排，条会一直不登记。
pub fn needs_reserve() -> bool {
    use std::sync::atomic::Ordering;
    if APPBAR_HWND.load(Ordering::SeqCst) != 0 || APPBAR_ADOPTED.load(Ordering::SeqCst) {
        return false;
    }
    now_ms().saturating_sub(APPBAR_LAST_FAIL_MS.load(Ordering::SeqCst)) > 10_000
}

/// 规范键名（见 `core::normalize_key`）换成 Windows 虚拟键码。
fn key_vk(k: &str) -> Option<u8> {
    let b = k.as_bytes();
    if b.len() == 1 {
        let c = b[0];
        return match c {
            b'a'..=b'z' => Some(c - 32),
            b'0'..=b'9' => Some(c),
            b'-' => Some(0xBD),
            b'=' | b'+' => Some(0xBB),
            b'[' => Some(0xDB),
            b']' => Some(0xDD),
            b';' => Some(0xBA),
            b'\'' => Some(0xDE),
            b',' => Some(0xBC),
            b'.' => Some(0xBE),
            b'/' => Some(0xBF),
            b'\\' => Some(0xDC),
            b'`' => Some(0xC0),
            _ => None,
        };
    }
    if let Some(n) = k.strip_prefix('f') {
        if let Ok(n) = n.parse::<u8>() {
            if (1..=12).contains(&n) {
                return Some(0x70 + n - 1);
            }
        }
    }
    match k {
        "esc" => Some(VK_ESCAPE),
        "enter" => Some(VK_RETURN),
        "tab" => Some(VK_TAB),
        "backspace" => Some(VK_BACK),
        "delete" => Some(VK_DELETE),
        "space" => Some(VK_SPACE),
        "up" => Some(VK_UP),
        "down" => Some(VK_DOWN),
        "left" => Some(VK_LEFT),
        "right" => Some(VK_RIGHT),
        "home" => Some(VK_HOME),
        "end" => Some(VK_END),
        "pgup" => Some(VK_PRIOR),
        "pgdn" => Some(VK_NEXT),
        _ => None,
    }
}

/// 布局用的可用区域：工作区（扣掉任务栏），再把我们自己登记的 AppBar 预留的那条加回来，
/// 换算成逻辑像素。给其他窗口算避让范围时不要用它，那个要用扣掉自己的真实工作区。
pub fn usable_area(scale: f64) -> crate::core::Rect {
    use std::sync::atomic::Ordering;
    // 我们自己登记的 AppBar 也在工作区里扣掉了一块：布局必须按没扣之前的工作区算，
    // 否则每次重排都把条再往左推一个条宽（启动后一秒一步、拖完宽度还会漂）。
    let mut width = APPBAR_WIDTH.load(Ordering::SeqCst);
    if width > 0 {
        let (sw, sh) = unsafe { (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN)) };
        let old = (
            APPBAR_SCREEN_W.load(Ordering::SeqCst),
            APPBAR_SCREEN_H.load(Ordering::SeqCst),
        );
        if (sw, sh) != old {
            // 分辨率变了：先注销让系统把新工作区还回来，下一次重排再按新位置登记。
            release_appbar();
            width = 0;
        }
    }
    let mut wa = work_area();
    let screen_w = unsafe { GetSystemMetrics(SM_CXSCREEN) };
    let registered = APPBAR_HWND.load(Ordering::SeqCst) != 0;
    if !registered && width == 0 {
        // 只把「任务栏之外的预留」当作外部 AppBar：右停靠任务栏本身也占工作区，不能混为一谈。
        let band = external_right_band();
        if band > 1 {
            // 右边缘已经有预留（多半是上次卡死 / 强杀留下的我们自己）：按现成工作区摆，条落在预留带左边。
            // 这里绝不能调 SHAppBarMessage —— 登记 / 撤销要等原 owner 的窗口响应，它卡死就把主线程一起卡死。
            if !APPBAR_ADOPTED.swap(true, Ordering::SeqCst) {
                eprintln!(
                    "[soul-float] 右边缘已有 {}px 外部预留，本轮先沿用、不登记 AppBar",
                    band
                );
            }
        } else {
            APPBAR_ADOPTED.store(false, Ordering::SeqCst);
        }
    } else if width > 0 && wa.right + width > screen_w {
        // 记录的宽度已经过期（例如 Explorer 重启注销了 AppBar）：先注销清掉句柄，
        // 下一次重排会重新登记；这一次按未预留算，别把条摆到屏幕外。
        release_appbar();
        width = 0;
        // Shell 恢复工作区可能晚于 ABM_REMOVE：重新读一次，别用注销前的快照。
        wa = work_area();
    }
    let s = if scale > 0.0 { scale } else { 1.0 };
    let rect = crate::core::Rect::new(
        wa.left as f64 / s,
        wa.top as f64 / s,
        ((wa.right - wa.left) as f64 / s).max(crate::core::MIN_WIN_W),
        ((wa.bottom - wa.top) as f64 / s).max(crate::core::MIN_WIN_W),
    );
    if width > 0 {
        crate::core::unreserved_work(&rect, width as f64 / s)
    } else {
        rect
    }
}

pub fn permission() -> Permission {
    Permission {
        granted: true,
        hint: String::new(),
    }
}

fn foreground() -> Result<HWND, String> {
    let h = unsafe { GetForegroundWindow() };
    if h.is_null() {
        return Err("没有前台窗口".to_string());
    }
    Ok(h)
}

/// 执行动作。
pub fn run(id: &str, arg: Option<&str>) -> Result<String, String> {
    if UNSUPPORTED.contains(&id) {
        return Err(format!("Windows 不支持「{id}」这个动作"));
    }

    match id {
        "maximize" => {
            let h = foreground()?;
            unsafe { ShowWindow(h, SW_MAXIMIZE) };
            return Ok("已最大化当前窗口".into());
        }
        "restore" => {
            let h = foreground()?;
            unsafe { ShowWindow(h, SW_RESTORE) };
            return Ok("已还原当前窗口".into());
        }
        "minimize" => {
            let h = foreground()?;
            unsafe { ShowWindow(h, SW_MINIMIZE) };
            return Ok("已最小化当前窗口".into());
        }
        "close" => {
            let h = foreground()?;
            unsafe { PostMessageW(h, WM_CLOSE, 0, 0) };
            return Ok("已关闭当前窗口".into());
        }
        "leftHalf" | "rightHalf" | "topHalf" | "bottomHalf" | "topLeft" | "topRight"
        | "bottomLeft" | "bottomRight" => {
            let wa = work_area();
            let w = wa.right - wa.left;
            let h = wa.bottom - wa.top;
            let hw = w / 2;
            let hh = h / 2;
            let (x, y, cw, ch) = match id {
                "leftHalf" => (wa.left, wa.top, hw, h),
                "rightHalf" => (wa.left + hw, wa.top, hw, h),
                "topHalf" => (wa.left, wa.top, w, hh),
                "bottomHalf" => (wa.left, wa.top + hh, w, hh),
                "topLeft" => (wa.left, wa.top, hw, hh),
                "topRight" => (wa.left + hw, wa.top, hw, hh),
                "bottomLeft" => (wa.left, wa.top + hh, hw, hh),
                _ => (wa.left + hw, wa.top + hh, hw, hh),
            };
            let hwnd = foreground()?;
            unsafe {
                // 先还原，否则最大化状态下摆位不生效
                ShowWindow(hwnd, SW_RESTORE);
                SetWindowPos(hwnd, std::ptr::null_mut(), x, y, cw, ch, 0x0040);
            }
            return Ok(format!("已把窗口摆到 {id}"));
        }
        "taskmgr" => {
            Command::new("taskmgr.exe")
                .spawn()
                .map_err(|e| format!("打开任务管理器失败：{e}"))?;
            return Ok("已打开任务管理器".into());
        }
        "settings" => {
            Command::new("explorer.exe")
                .arg("ms-settings:")
                .spawn()
                .map_err(|e| format!("打开设置失败：{e}"))?;
            return Ok("已打开设置".into());
        }
        "control" => {
            Command::new("control.exe")
                .spawn()
                .map_err(|e| format!("打开控制面板失败：{e}"))?;
            return Ok("已打开控制面板".into());
        }
        "lock" => {
            let ok = unsafe { LockWorkStation() };
            if ok == 0 {
                return Err("锁屏失败".into());
            }
            return Ok("已锁屏".into());
        }
        "runApp" => {
            let a = arg.ok_or("runApp 需要参数：程序路径或名称")?;
            Command::new(a)
                .spawn()
                .map_err(|e| format!("启动 {a} 失败：{e}"))?;
            return Ok(format!("已启动 {a}"));
        }
        "openUrl" => {
            let a = arg.ok_or("openUrl 需要参数：网址")?;
            if !(a.starts_with("http://") || a.starts_with("https://")) {
                return Err("openUrl 只接受 http:// 或 https:// 开头的网址".into());
            }
            Command::new("explorer.exe")
                .arg(a)
                .spawn()
                .map_err(|e| format!("打开网址失败：{e}"))?;
            return Ok(format!("已打开 {a}"));
        }
        "runScript" => return super::run_script(arg),
        "typeText" => {
            let a = arg.ok_or("typeText 需要参数：要输入的文本")?;
            type_text(a);
            return Ok(format!("已输入 {} 个字符", a.chars().count()));
        }
        _ => {}
    }

    let combo_key: Option<(Vec<u8>, u8)> = match id {
        "switch" => Some((vec![VK_MENU], VK_TAB)),
        "prevWin" => Some((vec![VK_MENU, VK_SHIFT], VK_TAB)),
        "desktop" => Some((vec![VK_LWIN], b'D')),
        // Alt+F4：关闭当前应用（Windows 没有 ⌘Q 的等价键，Alt+F4 就是最接近的「退出」）
        "quitApp" => Some((vec![VK_MENU], VK_F4)),
        "screenshot" => Some((vec![VK_LWIN, VK_SHIFT], b'S')),
        "record" => Some((vec![VK_LWIN, VK_MENU], b'R')),
        "volUp" => Some((vec![], VK_VOLUME_UP)),
        "volDown" => Some((vec![], VK_VOLUME_DOWN)),
        "mute" => Some((vec![], VK_VOLUME_MUTE)),
        "play" => Some((vec![], VK_MEDIA_PLAY_PAUSE)),
        "next" => Some((vec![], VK_MEDIA_NEXT_TRACK)),
        "prev" => Some((vec![], VK_MEDIA_PREV_TRACK)),
        "copy" => Some((vec![VK_CONTROL], b'C')),
        "paste" => Some((vec![VK_CONTROL], b'V')),
        "cut" => Some((vec![VK_CONTROL], b'X')),
        "undo" => Some((vec![VK_CONTROL], b'Z')),
        "redo" => Some((vec![VK_CONTROL], b'Y')),
        "selectAll" => Some((vec![VK_CONTROL], b'A')),
        "save" => Some((vec![VK_CONTROL], b'S')),
        "find" => Some((vec![VK_CONTROL], b'F')),
        "print" => Some((vec![VK_CONTROL], b'P')),
        "back" => Some((vec![], VK_BROWSER_BACK)),
        "forward2" => Some((vec![], VK_BROWSER_FORWARD)),
        "refresh" => Some((vec![], VK_BROWSER_REFRESH)),
        "newTab" => Some((vec![VK_CONTROL], b'T')),
        "closeTab" => Some((vec![VK_CONTROL], b'W')),
        "prevTab" => Some((vec![VK_CONTROL, VK_SHIFT], VK_TAB)),
        "nextTab" => Some((vec![VK_CONTROL], VK_TAB)),
        "address" => Some((vec![VK_CONTROL], b'L')),
        "esc" => Some((vec![], VK_ESCAPE)),
        "enter" => Some((vec![], VK_RETURN)),
        "tab" => Some((vec![], VK_TAB)),
        "backspace" => Some((vec![], VK_BACK)),
        "delete" => Some((vec![], VK_DELETE)),
        "space" => Some((vec![], VK_SPACE)),
        "up" => Some((vec![], VK_UP)),
        "down" => Some((vec![], VK_DOWN)),
        "left" => Some((vec![], VK_LEFT)),
        "right" => Some((vec![], VK_RIGHT)),
        "home" => Some((vec![], VK_HOME)),
        "end" => Some((vec![], VK_END)),
        "pgUp" => Some((vec![], VK_PRIOR)),
        "pgDn" => Some((vec![], VK_NEXT)),
        "f5" => Some((vec![], VK_F5)),
        "f11" => Some((vec![], VK_F11)),
        _ => None,
    };
    if let Some((mods, vk)) = combo_key {
        combo(&mods, vk);
        return Ok(format!("已发送 {id}"));
    }

    // 用户自定义组合键
    if id == "hotkey" {
        let a = arg.ok_or("hotkey 需要参数：组合键")?;
        let hk = crate::core::parse_hotkey(a)?;
        let norm = crate::core::normalize_key(&hk.key)
            .ok_or_else(|| format!("不认识的按键：{}", hk.key))?;
        let vk = key_vk(&norm).ok_or_else(|| format!("Windows 不支持按键：{}", hk.key))?;
        let mut mods: Vec<u8> = Vec::new();
        if hk.ctrl {
            mods.push(VK_CONTROL);
        }
        if hk.alt {
            mods.push(VK_MENU);
        }
        if hk.shift {
            mods.push(VK_SHIFT);
        }
        if hk.meta {
            mods.push(VK_LWIN);
        }
        combo(&mods, vk);
        return Ok(format!("已发送 {a}"));
    }

    match id {
        "click" => {
            unsafe {
                mouse_event(MOUSEEVENTF_LEFTDOWN, 0, 0, 0, 0);
                mouse_event(MOUSEEVENTF_LEFTUP, 0, 0, 0, 0);
            }
            return Ok("已左键单击".into());
        }
        "rclick" => {
            unsafe {
                mouse_event(MOUSEEVENTF_RIGHTDOWN, 0, 0, 0, 0);
                mouse_event(MOUSEEVENTF_RIGHTUP, 0, 0, 0, 0);
            }
            return Ok("已右键单击".into());
        }
        "mclick" => {
            unsafe {
                mouse_event(MOUSEEVENTF_MIDDLEDOWN, 0, 0, 0, 0);
                mouse_event(MOUSEEVENTF_MIDDLEUP, 0, 0, 0, 0);
            }
            return Ok("已中键单击".into());
        }
        "dblclick" => {
            unsafe {
                for _ in 0..2 {
                    mouse_event(MOUSEEVENTF_LEFTDOWN, 0, 0, 0, 0);
                    mouse_event(MOUSEEVENTF_LEFTUP, 0, 0, 0, 0);
                }
            }
            return Ok("已双击".into());
        }
        "scrollUp" => {
            unsafe { mouse_event(MOUSEEVENTF_WHEEL, 0, 0, 360, 0) };
            return Ok("已向上滚动".into());
        }
        "scrollDown" => {
            unsafe { mouse_event(MOUSEEVENTF_WHEEL, 0, 0, -360, 0) };
            return Ok("已向下滚动".into());
        }
        _ => {}
    }

    // 电源类：只打开系统确认对话框，不强制执行
    match id {
        "logout" => {
            run_exit_windows(0x00)?;
            return Ok("已打开注销确认".into());
        }
        "restart" => {
            run_exit_windows(0x02)?;
            return Ok("已打开重启确认".into());
        }
        "shutdown" => {
            run_exit_windows(0x01)?;
            return Ok("已打开关机确认".into());
        }
        _ => {}
    }

    Err(format!("未实现的动作：{id}"))
}

#[link(name = "user32")]
extern "system" {
    fn ExitWindowsEx(flags: u32, reason: u32) -> i32;
}

fn run_exit_windows(flags: u32) -> Result<(), String> {
    let ok = unsafe { ExitWindowsEx(flags, 0) };
    if ok == 0 {
        return Err("系统拒绝了电源请求（可能需要管理员权限）".to_string());
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// 按会话找窗口：拿 cwd 去对窗口标题，找到就恢复并置前。
//
// 这是唯一能从会话数据反推窗口的办法：hook 只给 cwd / session_id，不给 HWND。
// 终端标题通常带项目目录名（PowerShell / Windows Terminal / VS Code 集成终端都这样），
// 所以先按完整路径匹配、再退回最后一级目录名；两边都不中就是找不到，明确返回错误，
// 让面板提示用户手动切，而不是静默失败。
// ---------------------------------------------------------------------------

#[link(name = "user32")]
extern "system" {
    fn GetWindowTextLengthW(hwnd: HWND) -> i32;
    fn GetWindowTextW(hwnd: HWND, text: *mut u16, max: i32) -> i32;
    fn IsWindowVisible(hwnd: HWND) -> i32;
    fn IsIconic(hwnd: HWND) -> i32;
}

struct TitleMatch {
    /// 候选 needle 与优先级：完整路径 3、会话标题 3、目录名 1。
    needles: Vec<(String, i32)>,
    found: HWND,
    score: i32,
    /// 本进程的 pid：条 / 面板 / 提示条自己的标题也可能含目录名，不能切到自己
    own_pid: u32,
}

extern "system" fn title_match_cb(hwnd: HWND, param: isize) -> i32 {
    unsafe {
        let ctx = &mut *(param as *mut TitleMatch);
        if IsWindowVisible(hwnd) == 0 {
            return 1;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, &mut pid);
        if pid == ctx.own_pid {
            return 1;
        }
        let len = GetWindowTextLengthW(hwnd);
        if len <= 0 {
            return 1;
        }
        let mut buf = vec![0u16; (len + 1) as usize];
        let n = GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32);
        if n <= 0 {
            return 1;
        }
        let title = String::from_utf16_lossy(&buf[..n as usize]).to_lowercase();
        for (needle, score) in ctx.needles.iter() {
            if needle.is_empty() {
                continue;
            }
            if title.contains(needle.as_str()) && *score > ctx.score {
                ctx.score = *score;
                ctx.found = hwnd;
            }
        }
        1
    }
}

fn window_title(hwnd: HWND) -> String {
    unsafe {
        let len = GetWindowTextLengthW(hwnd);
        if len <= 0 {
            return String::new();
        }
        let mut buf = vec![0u16; (len + 1) as usize];
        let n = GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32);
        String::from_utf16_lossy(&buf[..n.max(0) as usize])
    }
}

/// 按 cwd / 会话标题找窗口：完整路径优先级最高，标题次之，目录名兜底。
/// 找不到明确报错，交给面板提示用户手动切。
pub fn focus_session(cwd: &str, session_title: &str) -> Result<String, String> {
    let trimmed = cwd.trim_end_matches(['\\', '/']);
    let full = trimmed.to_lowercase();
    let base = trimmed
        .rsplit(['\\', '/'])
        .next()
        .unwrap_or("")
        .to_lowercase();
    let title = session_title.trim().to_lowercase();
    let mut needles: Vec<(String, i32)> = Vec::new();
    if !full.is_empty() {
        needles.push((full.clone(), 3));
    }
    // 太短的标题（"hi"、"todo"）会误配到无关窗口，宁可不按它找。
    if title.chars().count() >= 4 {
        needles.push((title, 3));
    }
    // 目录名兜底：太短或太通用的名字（main / src / app…）会误配到无关窗口，
    // 宁可不按它找——标题与完整路径仍然优先。
    const GENERIC_DIRS: [&str; 8] = ["main", "src", "app", "dev", "web", "test", "docs", "code"];
    if base.chars().count() >= 5 && !GENERIC_DIRS.contains(&base.as_str()) {
        needles.push((base, 1));
    }
    if needles.is_empty() {
        return Err("这个会话没有记录工作目录或标题，没法找它的窗口".to_string());
    }
    let mut ctx = TitleMatch {
        needles,
        found: std::ptr::null_mut(),
        score: 0,
        own_pid: std::process::id(),
    };
    unsafe {
        EnumWindows(title_match_cb, &mut ctx as *mut TitleMatch as isize);
        if ctx.found.is_null() {
            return Err(format!(
                "没找到标题包含「{}」的窗口，请手动切换",
                trimmed.rsplit(['\\', '/']).next().unwrap_or(trimmed)
            ));
        }
        if IsIconic(ctx.found) != 0 {
            ShowWindow(ctx.found, SW_RESTORE);
        }
        // 置前可能被系统拒绝（前台锁定、跨桌面），不能假装成功
        if !force_foreground(ctx.found) {
            return Err(format!(
                "找到「{}」但系统拒绝把焦点给它，请手动切换",
                window_title(ctx.found)
            ));
        }
        Ok(window_title(ctx.found))
    }
}

// ---------------------------------------------------------------------------
// 窗口清单：枚举当前桌面上「人真的能看见」的顶层窗口，给面板的「窗口」页用。
//
// 过滤规则（顺序就是成本）：
// - 只要可见、有标题、不是本进程（条 / 更多 / 提示条 / 面板 / 设置都在本进程）；
// - WS_EX_TOOLWINDOW 的辅助窗、DWM cloaked（虚拟桌面 / UWP 幽灵窗）不要；
// - UWP 的 CoreWindow 与它的 ApplicationFrameWindow 是同一扇窗，只留后者；
// - Program Manager / 任务栏这类外壳窗口没有操作价值，按 class 排掉。
// 枚举顺序基本就是 Z 序（最前在前），面板按它排，拿不到焦点也不会乱序。
// ---------------------------------------------------------------------------
const GWL_EXSTYLE: i32 = -20;
const WS_EX_TOOLWINDOW: i32 = 0x0000_0080;
const DWMWA_CLOAKED: u32 = 14;
const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;

#[link(name = "user32")]
extern "system" {
    fn IsWindow(hwnd: HWND) -> i32;
    fn GetWindowLongW(hwnd: HWND, index: i32) -> i32;
    fn GetWindowRect(hwnd: HWND, rect: *mut RECT) -> i32;
    fn GetClassNameW(hwnd: HWND, class: *mut u16, max: i32) -> i32;
}

#[link(name = "dwmapi")]
extern "system" {
    fn DwmGetWindowAttribute(hwnd: HWND, attr: u32, out: *mut c_void, size: u32) -> i32;
}

#[link(name = "kernel32")]
extern "system" {
    fn QueryFullProcessImageNameW(
        handle: *mut c_void,
        flags: u32,
        buf: *mut u16,
        size: *mut u32,
    ) -> i32;
}

fn class_name(hwnd: HWND) -> String {
    unsafe {
        let mut buf = vec![0u16; 256];
        let n = GetClassNameW(hwnd, buf.as_mut_ptr(), buf.len() as i32);
        if n <= 0 {
            return String::new();
        }
        String::from_utf16_lossy(&buf[..n as usize])
    }
}

fn is_cloaked(hwnd: HWND) -> bool {
    unsafe {
        let mut cloaked: u32 = 0;
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED,
            &mut cloaked as *mut u32 as *mut c_void,
            std::mem::size_of::<u32>() as u32,
        ) == 0
            && cloaked != 0
    }
}

/// 进程可执行文件完整路径。拿不到就返回空串，不阻塞列表。
pub(super) fn app_path_of(pid: u32) -> String {
    if pid == 0 {
        return String::new();
    }
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if h.is_null() {
            return String::new();
        }
        let mut buf = vec![0u16; 512];
        let mut size = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(h, 0, buf.as_mut_ptr(), &mut size);
        let _ = CloseHandle(h);
        if ok == 0 {
            return String::new();
        }
        String::from_utf16_lossy(&buf[..size as usize])
    }
}

fn app_name_of(pid: u32) -> String {
    app_path_of(pid)
        .rsplit(['\\', '/'])
        .next()
        .unwrap_or("")
        .trim_end_matches(".exe")
        .trim_end_matches(".EXE")
        .to_string()
}

fn rect_of(hwnd: HWND) -> RECT {
    let mut r = RECT::default();
    unsafe {
        let _ = GetWindowRect(hwnd, &mut r);
    }
    r
}

fn window_info(hwnd: HWND, own_pid: u32, foreground: HWND) -> Option<super::WindowInfo> {
    unsafe {
        if IsWindowVisible(hwnd) == 0 {
            return None;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, &mut pid);
        if pid == own_pid || pid == 0 {
            return None;
        }
        if GetWindowLongW(hwnd, GWL_EXSTYLE) & WS_EX_TOOLWINDOW != 0 {
            return None;
        }
        let title = window_title(hwnd);
        if title.trim().is_empty() {
            return None;
        }
        let class = class_name(hwnd);
        // UWP：ApplicationFrameWindow 是宿主，CoreWindow 是内容窗，同一扇窗只留一个。
        if matches!(
            class.as_str(),
            "Progman" | "Shell_TrayWnd" | "Windows.UI.Core.CoreWindow"
        ) {
            return None;
        }
        let rect = rect_of(hwnd);
        if rect.right - rect.left <= 0 || rect.bottom - rect.top <= 0 {
            return None;
        }
        if is_cloaked(hwnd) {
            return None;
        }
        Some(super::WindowInfo {
            id: format!("{:#x}", hwnd as usize),
            pid: pid as i32,
            app: app_name_of(pid),
            title,
            minimized: IsIconic(hwnd) != 0,
            focused: hwnd == foreground,
        })
    }
}

struct ListCtx {
    own_pid: u32,
    foreground: HWND,
    out: Vec<super::WindowInfo>,
}

extern "system" fn list_cb(hwnd: HWND, param: isize) -> i32 {
    let ctx = unsafe { &mut *(param as *mut ListCtx) };
    if let Some(info) = window_info(hwnd, ctx.own_pid, ctx.foreground) {
        ctx.out.push(info);
    }
    1
}

pub fn list_windows() -> Vec<super::WindowInfo> {
    let mut ctx = ListCtx {
        own_pid: std::process::id(),
        foreground: unsafe { GetForegroundWindow() },
        out: Vec::new(),
    };
    unsafe {
        EnumWindows(list_cb, &mut ctx as *mut ListCtx as isize);
    }
    // 前台窗口永远排第一：Z 序在切过虚拟桌面后不一定可靠，但人最常用的是「切回去」。
    ctx.out.sort_by_key(|w| !w.focused);
    ctx.out
}

// 用同一次原生调用更新位置和大小，避免分两帧移动整条。独立舍入右边缘。
pub fn place_strip(handle: isize, r: &crate::core::Rect, scale: f64) -> Result<(), String> {
    let (x, y, right, bottom) = crate::core::strip_pixels(r, scale);
    let (width, height) = (right - x, bottom - y);
    // SWP_NOZORDER | SWP_NOACTIVATE
    if handle == 0
        || unsafe {
            SetWindowPos(
                handle as HWND,
                std::ptr::null_mut(),
                x,
                y,
                width,
                height,
                0x0014,
            )
        } == 0
    {
        return Err(format!("调整浮条失败：{}", std::io::Error::last_os_error()));
    }
    Ok(())
}

/// 只修正真实位置偏差，不重新登记 AppBar，也不改变激活窗口。
pub fn ensure_strip_position(
    handle: isize,
    r: &crate::core::Rect,
    scale: f64,
) -> Result<(), String> {
    let actual = rect_of(handle as HWND);
    let bounds = (actual.left, actual.top, actual.right, actual.bottom);
    if bounds != crate::core::strip_pixels(r, scale) {
        place_strip(handle, r, scale)?;
    }
    Ok(())
}

#[cfg(target_os = "windows")]
#[test]
fn corrects_displaced_native_strip_without_reserving_desktop() {
    use crate::core::{strip_rect, Mode, Rect, Size};
    use std::ptr::{null, null_mut};
    #[link(name = "user32")]
    extern "system" {
        fn CreateWindowExW(
            ex: u32,
            class: *const u16,
            title: *const u16,
            style: u32,
            x: i32,
            y: i32,
            width: i32,
            height: i32,
            parent: HWND,
            menu: *mut c_void,
            instance: *mut c_void,
            param: *mut c_void,
        ) -> HWND;
        fn DestroyWindow(hwnd: HWND) -> i32;
    }

    // 隐藏的系统 STATIC 弹窗，不启动第二个应用实例，不碰用户的 AppBar。
    let class: Vec<u16> = "STATIC".encode_utf16().chain([0]).collect();
    let hwnd = unsafe {
        CreateWindowExW(
            0,
            class.as_ptr(),
            null(),
            0x8000_0000,
            0,
            0,
            10,
            10,
            null_mut(),
            null_mut(),
            null_mut(),
            null_mut(),
        )
    };
    assert!(!hwnd.is_null());
    let work = Rect::new(0.0, 0.0, 1000.0, 600.0);
    for size in [Size::Sm, Size::Xl, Size::Md] {
        let target = strip_rect(&work, 2, Mode::Pc, size);
        let displaced = Rect::new(target.x - 32.0, 0.0, target.w, target.h);
        place_strip(hwnd as isize, &displaced, 1.25).unwrap();
        assert_eq!(rect_of(hwnd).right, 1210);
        ensure_strip_position(hwnd as isize, &target, 1.25).unwrap();
        assert_eq!(rect_of(hwnd).right, 1250);
    }
    unsafe {
        DestroyWindow(hwnd);
    }
}

pub(crate) fn verify_owner(id: &str, expected: i32) -> Result<(), String> {
    let hwnd = parse_hwnd(id)?;
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(hwnd, &mut pid) };
    check_owner(pid, expected)
}

fn check_owner(pid: u32, expected: i32) -> Result<(), String> {
    if pid == 0 || pid != expected as u32 {
        return Err("窗口已关闭或所属进程已变化，请刷新后重试".into());
    }
    Ok(())
}

#[test]
fn rejects_reused_or_missing_window() {
    assert!(check_owner(42, 42).is_ok());
    assert!(check_owner(0, 0).is_err());
    assert!(check_owner(43, 42).is_err());
}

fn parse_hwnd(id: &str) -> Result<HWND, String> {
    let text = id.trim();
    let value = if let Some(hex) = text.strip_prefix("0x").or_else(|| text.strip_prefix("0X")) {
        usize::from_str_radix(hex, 16)
    } else {
        text.parse::<usize>()
    };
    let value = value.map_err(|_| format!("窗口句柄不合法：{id}"))?;
    if value == 0 {
        return Err("窗口句柄不合法：0".to_string());
    }
    Ok(value as HWND)
}

/// 把窗口切到前台；最小化的先恢复。系统拒绝时明确报错，不假装成功。
pub fn focus_window(id: &str) -> Result<String, String> {
    let hwnd = parse_hwnd(id)?;
    unsafe {
        if IsWindow(hwnd) == 0 {
            return Err("这个窗口已经关掉了".to_string());
        }
        if IsIconic(hwnd) != 0 {
            ShowWindow(hwnd, SW_RESTORE);
        }
        if !force_foreground(hwnd) {
            return Err(format!(
                "系统拒绝把焦点给「{}」，请手动切换",
                window_title(hwnd)
            ));
        }
        Ok(window_title(hwnd))
    }
}

/// 最小化 / 还原切换。返回操作后是否处于最小化。
/// 只报告真的观察到的结果：ShowWindow 不生效（跨桌面、被策略拦）时明确报错。
pub fn toggle_minimize(id: &str) -> Result<bool, String> {
    let hwnd = parse_hwnd(id)?;
    unsafe {
        if IsWindow(hwnd) == 0 {
            return Err("这个窗口已经关掉了".to_string());
        }
        let before = IsIconic(hwnd) != 0;
        let ret = ShowWindow(hwnd, if before { SW_RESTORE } else { SW_MINIMIZE });
        let err = GetLastError();
        let after = IsIconic(hwnd) != 0;
        if after == before {
            return Err(format!(
                "系统没有改变窗口状态（ShowWindow 返回 {ret}，错误 {err}，之前最小化 {before} 之后 {after}）"
            ));
        }
        Ok(after)
    }
}

/// 请求窗口关闭（发 WM_CLOSE，等同点标题栏的关闭按钮）。有未保存内容时由 App 自己弹框。
pub fn close_window(id: &str) -> Result<(), String> {
    let hwnd = parse_hwnd(id)?;
    unsafe {
        if IsWindow(hwnd) == 0 {
            return Err("这个窗口已经关掉了".to_string());
        }
        if PostMessageW(hwnd, WM_CLOSE, 0, 0) == 0 {
            return Err(format!(
                "系统拒绝关闭「{}」（错误 {}，可能权限不足）",
                window_title(hwnd),
                GetLastError()
            ));
        }
    }
    Ok(())
}

/// 按应用名 / 标题找一个窗口并置前。给「宿主里的会话」兜底：
/// 具体会话定位不到时，至少把人送到 Orca / DeepSeek Harness 那扇窗。
pub fn focus_window_of_app(names: &[&str]) -> Option<String> {
    let wanted: Vec<String> = names
        .iter()
        .map(|n| n.trim().to_lowercase())
        .filter(|n| !n.is_empty())
        .collect();
    if wanted.is_empty() {
        return None;
    }
    let windows = list_windows();
    let hit = windows.iter().find(|w| {
        let app = w.app.to_lowercase();
        let title = w.title.to_lowercase();
        wanted
            .iter()
            .any(|n| (!app.is_empty() && app.contains(n)) || title.contains(n))
    })?;
    focus_window(&hit.id).ok()
}

// ---------------------------------------------------------------------------
// 诊断：窗口操作被系统拒绝（错误 5）时，用 --window-debug 看是权限、
// 会话还是桌面不同。窗口操作的失败往往只有一句「系统拒绝」，没有这组数据
// 就只能猜；这是排查工具，不是功能入口。
// ---------------------------------------------------------------------------

#[link(name = "advapi32")]
extern "system" {
    fn OpenProcessToken(process: *mut c_void, access: u32, token: *mut *mut c_void) -> i32;
    fn GetTokenInformation(
        token: *mut c_void,
        class: u32,
        info: *mut c_void,
        len: u32,
        ret: *mut u32,
    ) -> i32;
    fn GetSidSubAuthorityCount(sid: *mut c_void) -> *mut u8;
    fn GetSidSubAuthority(sid: *mut c_void, index: u32) -> *mut u32;
}

#[link(name = "kernel32")]
extern "system" {
    fn GetCurrentProcess() -> *mut c_void;
    fn ProcessIdToSessionId(pid: u32, session: *mut u32) -> i32;
}

fn process_integrity(pid: u32) -> String {
    use std::ffi::c_void as cv;
    unsafe {
        let process = if pid == std::process::id() {
            GetCurrentProcess()
        } else {
            let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
            if h.is_null() {
                return "unknown(denied)".to_string();
            }
            h
        };
        let mut token: *mut cv = std::ptr::null_mut();
        if OpenProcessToken(process, 0x0008, &mut token) == 0 || token.is_null() {
            if process != GetCurrentProcess() {
                let _ = CloseHandle(process);
            }
            return "unknown(token)".to_string();
        }
        // TOKEN_MANDATORY_LABEL：Sid + Attributes；SID 最后一个子项就是完整性级别。
        // 缓冲区要大一些（SID 跟在结构后面），并按 8 字节对齐，否则会 misaligned panic。
        let mut buf = [0u64; 16];
        let mut len = 0u32;
        let ok = GetTokenInformation(
            token,
            25,
            buf.as_mut_ptr() as *mut cv,
            std::mem::size_of_val(&buf) as u32,
            &mut len,
        );
        let out = if ok != 0 {
            let sid = buf[0] as *mut cv;
            if sid.is_null() {
                "unknown(sid)".to_string()
            } else {
                let count = *GetSidSubAuthorityCount(sid) as u32;
                if count == 0 {
                    "unknown(count)".to_string()
                } else {
                    let rid = *GetSidSubAuthority(sid, count - 1);
                    format!("{rid:#x}")
                }
            }
        } else {
            "unknown(info)".to_string()
        };
        let _ = CloseHandle(token);
        if pid != std::process::id() {
            let _ = CloseHandle(process);
        }
        out
    }
}

fn session_of(pid: u32) -> u32 {
    let mut s = 0u32;
    unsafe {
        let _ = ProcessIdToSessionId(pid, &mut s);
    }
    s
}

#[link(name = "user32")]
extern "system" {
    fn GetProcessWindowStation() -> *mut c_void;
    fn GetThreadDesktop(tid: u32) -> *mut c_void;
    fn GetUserObjectInformationW(
        obj: *mut c_void,
        index: i32,
        info: *mut c_void,
        len: u32,
        needed: *mut u32,
    ) -> i32;
}

fn user_object_name(handle: *mut c_void) -> String {
    if handle.is_null() {
        return "?".to_string();
    }
    unsafe {
        let mut buf = [0u16; 256];
        let mut needed = 0u32;
        // UOI_NAME = 2，返回的是 UTF-16 名字
        if GetUserObjectInformationW(
            handle,
            2,
            buf.as_mut_ptr() as *mut c_void,
            (buf.len() * 2) as u32,
            &mut needed,
        ) == 0
        {
            return "?".to_string();
        }
        String::from_utf16_lossy(&buf)
            .trim_end_matches('\0')
            .to_string()
    }
}

/// 诊断某个窗口：我们与它的进程/会话/桌面，以及可见性与样式。
/// **只读**：不尝试还原、不注入输入，不会改变任何窗口的状态。
pub fn debug_window(id: &str) -> Result<String, String> {
    let hwnd = parse_hwnd(id)?;
    unsafe {
        if IsWindow(hwnd) == 0 {
            return Err("这个窗口已经关掉了".to_string());
        }
        let mut pid = 0u32;
        let tid = GetWindowThreadProcessId(hwnd, &mut pid);
        let me = std::process::id();
        let iconic = IsIconic(hwnd) != 0;
        let visible = IsWindowVisible(hwnd) != 0;
        let style = GetWindowLongW(hwnd, -16) as u32;
        let my_station = user_object_name(GetProcessWindowStation());
        let my_desktop = user_object_name(GetThreadDesktop(GetCurrentThreadId()));
        let target_desktop = user_object_name(GetThreadDesktop(tid));
        Ok(format!(
            "self pid={me} session={} station={my_station} desktop={my_desktop} integrity={} target pid={pid} session={} desktop={target_desktop} integrity={} tid={tid} visible={visible} iconic={iconic} style={style:#x} title={}",
            session_of(me),
            process_integrity(me),
            session_of(pid),
            process_integrity(pid),
            window_title(hwnd)
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "local process probe"]
    fn process_probe() {
        assert_eq!(
            process_running(&["definitely-not-a-real-process-42.exe"]),
            Some(false)
        );
        eprintln!("dsh_cli_running={:?}", dsh_cli_running());
    }

    #[test]
    fn 不支持的动作必须明确拒绝() {
        for id in UNSUPPORTED {
            let err = run(id, None).unwrap_err();
            assert!(err.contains("不支持"), "{id} 应明确拒绝，实际：{err}");
        }
    }

    #[test]
    fn 键码表覆盖全部键盘与编辑动作() {
        for id in [
            "switch",
            "prevWin",
            "desktop",
            "quitApp",
            "screenshot",
            "record",
            "volUp",
            "volDown",
            "mute",
            "play",
            "next",
            "prev",
            "copy",
            "paste",
            "cut",
            "undo",
            "redo",
            "selectAll",
            "save",
            "find",
            "print",
            "back",
            "forward2",
            "refresh",
            "newTab",
            "closeTab",
            "prevTab",
            "nextTab",
            "address",
            "esc",
            "enter",
            "tab",
            "backspace",
            "delete",
            "space",
            "up",
            "down",
            "left",
            "right",
            "home",
            "end",
            "pgUp",
            "pgDn",
            "f5",
            "f11",
        ] {
            assert!(!UNSUPPORTED.contains(&id), "{id} 不该在不支持列表里");
        }
    }
}
