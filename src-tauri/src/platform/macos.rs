//! macOS 动作实现：辅助功能（AX）+ CoreGraphics 事件注入。
//!
//! 所有动作都需要「辅助功能」权限；没权限时明确报错，不静默失败。
//! 裸 FFI 声明，不引入 objc2 / core-graphics 等第三方 crate。

use super::{Permission, Screen};
use std::ffi::{c_char, c_void, CString};
use std::process::Command;

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct CGPoint {
    pub x: f64,
    pub y: f64,
}

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct CGSize {
    pub width: f64,
    pub height: f64,
}

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct CGRect {
    pub origin: CGPoint,
    pub size: CGSize,
}

const UTF8: u32 = 0x0800_0100;
const AX_OK: i32 = 0;
const K_AX_VALUE_CGPOINT: u32 = 1;
const K_AX_VALUE_CGSIZE: u32 = 2;

const FLAG_SHIFT: u64 = 1 << 17;
const FLAG_CONTROL: u64 = 1 << 18;
const FLAG_COMMAND: u64 = 1 << 20;
const FLAG_OPTION: u64 = 1 << 19;

const HID_TAP: u32 = 0;
const MOUSE_LEFT_DOWN: u32 = 1;
const MOUSE_LEFT_UP: u32 = 2;
const MOUSE_RIGHT_DOWN: u32 = 3;
const MOUSE_RIGHT_UP: u32 = 4;
const MOUSE_OTHER_DOWN: u32 = 25;
const MOUSE_OTHER_UP: u32 = 26;
const CLICK_STATE_FIELD: u32 = 1;
const SCROLL_UNIT_LINE: u32 = 1;

#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    fn CFStringCreateWithCString(alloc: *const c_void, c: *const c_char, enc: u32) -> *mut c_void;
    fn CFStringGetLength(s: *const c_void) -> isize;
    fn CFStringGetMaximumSizeForEncoding(len: isize, enc: u32) -> isize;
    fn CFStringGetCString(s: *const c_void, buf: *mut c_char, size: isize, enc: u32) -> u8;
    fn CFGetTypeID(cf: *const c_void) -> usize;
    fn CFStringGetTypeID() -> usize;
    fn CFRelease(cf: *const c_void);
    static kCFBooleanTrue: *const c_void;
    static kCFBooleanFalse: *const c_void;
}

#[link(name = "ApplicationServices", kind = "framework")]
extern "C" {
    fn AXIsProcessTrusted() -> bool;
    fn AXUIElementCreateSystemWide() -> *mut c_void;
    fn AXUIElementCopyAttributeValue(
        element: *const c_void,
        attribute: *const c_void,
        value: *mut *mut c_void,
    ) -> i32;
    fn AXUIElementSetAttributeValue(
        element: *const c_void,
        attribute: *const c_void,
        value: *const c_void,
    ) -> i32;
    fn AXUIElementPerformAction(element: *const c_void, action: *const c_void) -> i32;
    fn AXValueCreate(value_type: u32, value: *const c_void) -> *mut c_void;
}

#[link(name = "CoreGraphics", kind = "framework")]
extern "C" {
    fn CGMainDisplayID() -> u32;
    fn CGDisplayBounds(display: u32) -> CGRect;
    fn CGEventCreate(source: *const c_void) -> *mut c_void;
    fn CGEventGetLocation(event: *mut c_void) -> CGPoint;
    fn CGEventCreateKeyboardEvent(source: *const c_void, key: u16, down: bool) -> *mut c_void;
    fn CGEventSetFlags(event: *mut c_void, flags: u64);
    fn CGEventPost(tap: u32, event: *mut c_void);
    fn CGEventCreateMouseEvent(
        source: *const c_void,
        mouse_type: u32,
        position: CGPoint,
        button: u32,
    ) -> *mut c_void;
    fn CGEventSetIntegerValueField(event: *mut c_void, field: u32, value: i64);
    fn CGEventCreateScrollWheelEvent(
        source: *const c_void,
        units: u32,
        wheel_count: u32,
        wheel1: i32,
    ) -> *mut c_void;
    fn CGEventKeyboardSetUnicodeString(event: *mut c_void, len: u32, s: *const u16);
}

// objc_msgSend 是变参函数，按具体签名各声明一次；同一符号、多个 Rust 名字。
// 这正是 clashing_extern_declarations 要拦的写法，但在这里是刻意的。
#[allow(clashing_extern_declarations)]
#[link(name = "objc")]
extern "C" {
    fn objc_getClass(name: *const c_char) -> *mut c_void;
    fn sel_registerName(name: *const c_char) -> *mut c_void;
    #[link_name = "objc_msgSend"]
    fn msg_ptr(obj: *mut c_void, sel: *mut c_void) -> *mut c_void;
    #[link_name = "objc_msgSend"]
    fn msg_i32(obj: *mut c_void, sel: *mut c_void) -> i32;
    #[link_name = "objc_msgSend"]
    fn msg_ptr_i32(obj: *mut c_void, sel: *mut c_void, arg: i32) -> *mut c_void;
    #[link_name = "objc_msgSend"]
    fn msg_ptr_u32(obj: *mut c_void, sel: *mut c_void, arg: u32) -> *mut c_void;
    #[link_name = "objc_msgSend"]
    fn msg_void_i64(obj: *mut c_void, sel: *mut c_void, arg: i64);
    #[link_name = "objc_msgSend"]
    fn msg_void_u32(obj: *mut c_void, sel: *mut c_void, arg: u32);
    #[link_name = "objc_msgSend"]
    fn msg_void_u64(obj: *mut c_void, sel: *mut c_void, arg: u64);
    #[link_name = "objc_msgSend"]
    fn msg_u64(obj: *mut c_void, sel: *mut c_void) -> u64;
    #[link_name = "objc_msgSend"]
    fn msg_i32_ptr(obj: *mut c_void, sel: *mut c_void, arg: *mut c_void) -> i32;
    fn object_setClass(obj: *mut c_void, cls: *mut c_void) -> *mut c_void;
    fn objc_autoreleasePoolPush() -> *mut c_void;
    fn objc_autoreleasePoolPop(pool: *mut c_void);
}

/// 非主线程 / 周期调用的 AppKit 代码必须自己建 autorelease pool，
/// 否则 NSWorkspace / NSString 这些 autoreleased 对象没人回收，常驻进程会一直涨。
struct AutoreleasePool(*mut c_void);

impl Drop for AutoreleasePool {
    fn drop(&mut self) {
        unsafe { objc_autoreleasePoolPop(self.0) };
    }
}

fn autorelease_pool() -> AutoreleasePool {
    AutoreleasePool(unsafe { objc_autoreleasePoolPush() })
}

/// 读不到系统值时的菜单栏高度（逻辑点）。正常情况下用 `cocoa_frames` 向系统读真实值。
const MENU_BAR: f64 = 24.0;

#[cfg(target_arch = "aarch64")]
#[allow(clashing_extern_declarations)]
#[link(name = "objc")]
extern "C" {
    #[link_name = "objc_msgSend"]
    fn msg_rect(obj: *mut c_void, sel: *mut c_void) -> CGRect;
    #[link_name = "objc_msgSend"]
    fn msg_ptr_u64(obj: *mut c_void, sel: *mut c_void, arg: u64) -> *mut c_void;
}

/// 主屏的 (frame, visibleFrame)，Cocoa 坐标（原点在左下）。
/// visibleFrame 已扣掉菜单栏与程序坞，所以菜单栏高度 = frame 高 − visibleFrame 顶边。
/// 只在 Apple 芯片上读：返回 32 字节结构体的 objc_msgSend 在 Intel 上要走 _stret 变体，这里不碰。
#[cfg(target_arch = "aarch64")]
fn cocoa_frames() -> Option<(CGRect, CGRect)> {
    let _pool = autorelease_pool();
    unsafe {
        let cls = objc_getClass(c"NSScreen".as_ptr());
        if cls.is_null() {
            return None;
        }
        let screens = msg_ptr(cls, sel(c"screens"));
        if screens.is_null() {
            return None;
        }
        // 数组第 0 个就是带菜单栏的主屏
        let first = msg_ptr_u64(screens, sel(c"objectAtIndex:"), 0);
        if first.is_null() {
            return None;
        }
        let frame = msg_rect(first, sel(c"frame"));
        let vis = msg_rect(first, sel(c"visibleFrame"));
        let sane = frame.size.height > 100.0
            && vis.size.height > 50.0
            && vis.size.height <= frame.size.height + 0.5
            && vis.origin.y + vis.size.height <= frame.size.height + 0.5;
        if sane {
            Some((frame, vis))
        } else {
            None
        }
    }
}

#[cfg(not(target_arch = "aarch64"))]
fn cocoa_frames() -> Option<(CGRect, CGRect)> {
    None
}

/// 菜单栏真实高度（逻辑点）。
fn menu_bar_height() -> f64 {
    match cocoa_frames() {
        Some((f, v)) => (f.size.height - (v.origin.y + v.size.height)).max(0.0),
        None => MENU_BAR,
    }
}

/// 条能放的范围（逻辑点）：整块屏幕扣掉菜单栏，从菜单栏下沿起一直到屏幕底。
///
/// 条是铺满高度的，如果盖住菜单栏，右上角的时钟和状态图标就被挡住了。
/// 层级仍是 NSStatusWindowLevel，保证压在其他窗口之上。
pub fn usable_area(_scale: f64) -> crate::core::Rect {
    let b = unsafe { CGDisplayBounds(CGMainDisplayID()) };
    let top = menu_bar_height();
    crate::core::Rect::new(
        b.origin.x,
        b.origin.y + top,
        b.size.width,
        (b.size.height - top).max(100.0),
    )
}

// ---------------------------------------------------------------- 条的窗口避让

use std::sync::atomic::{AtomicBool, AtomicI32, AtomicPtr, AtomicU64, Ordering};
use std::sync::Mutex;

/// 动作要操作的目标应用（最后一个获得焦点的应用）。0 表示没指定，按系统当前焦点应用。
static TARGET_PID: AtomicI32 = AtomicI32::new(0);

/// 条左边缘的 x（f64 的位表示）。NaN 表示不监听。
static STRIP_X: AtomicU64 = AtomicU64::new(f64::NAN.to_bits());
/// 条的位置每变一次就 +1。监听线程靠它发现「条变宽了」，主动扫一遍全屏窗口。
static STRIP_GEN: AtomicU64 = AtomicU64::new(0);
static WATCHING: AtomicBool = AtomicBool::new(false);

#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    fn CFEqual(a: *const c_void, b: *const c_void) -> u8;
}

#[link(name = "ApplicationServices", kind = "framework")]
extern "C" {
    fn AXValueGetValue(value: *const c_void, value_type: u32, out: *mut c_void) -> bool;
    fn AXUIElementCreateApplication(pid: i32) -> *mut c_void;
    fn AXUIElementGetPid(element: *const c_void, pid: *mut i32) -> i32;
}

/// 开始（或更新）监听：前台窗口放大 / 调整大小后右边缘越过条，就收窄到条左侧。
/// 只看「大小有没有变」：只挪位置（手动拖动）不拦，你可以临时把窗口拖到条下面。
///
/// 条自己变宽时例外：这时会主动扫一遍当前桌面上越过条的窗口（见 `narrow_all`），
/// 否则拖宽条之后别的窗口还压在条下面，条就白变宽了。
pub fn watch_strip(strip: &crate::core::Rect) {
    let old = f64::from_bits(STRIP_X.load(Ordering::SeqCst));
    STRIP_X.store(strip.x.to_bits(), Ordering::SeqCst);
    // 只有条**变宽**（左边缘左移）才需要动别人的窗口。条变窄时窗口本来就不压条，
    // 而且系统不知道窗口原来多宽，不去还原。位置没变就什么都不做，
    // 否则开关「更多」、增删按钮这些与条宽无关的操作都会触发一次全桌面扫描。
    if old.is_finite() && strip.x < old - 0.5 {
        STRIP_GEN.fetch_add(1, Ordering::SeqCst);
    }
    if WATCHING.swap(true, Ordering::SeqCst) {
        return;
    }
    std::thread::spawn(watch_loop);
}

pub fn unwatch_strip() {
    STRIP_X.store(f64::NAN.to_bits(), Ordering::SeqCst);
}

/// 让监听线程立刻扫一遍窗口并收窄压在条上的那些。
/// 屏幕分辨率变了之后条会整体搬家，原先不压条的窗口可能正好压在新的位置上，
/// 这时不能只等「条变宽」的判断。
pub fn rescan_windows() {
    STRIP_GEN.fetch_add(1, Ordering::SeqCst);
}

/// 取前台窗口。返回的元素归调用方，用完要 CFRelease；中间拿到的临时对象这里都释放了
/// （这个函数在循环里每 120ms 调一次，漏一个就会一直涨）。
unsafe fn focused_window_owned() -> Option<*mut c_void> {
    let sys = AXUIElementCreateSystemWide();
    let app = copy_attr(sys, "AXFocusedApplication");
    CFRelease(sys);
    let app = app.ok()?;
    let win = copy_attr(app, "AXFocusedWindow");
    CFRelease(app);
    win.ok()
}

unsafe fn read_frame(win: *const c_void) -> Option<CGRect> {
    let p = copy_attr(win, "AXPosition").ok()?;
    let s = match copy_attr(win, "AXSize") {
        Ok(s) => s,
        Err(_) => {
            CFRelease(p);
            return None;
        }
    };
    let mut pt = CGPoint { x: 0.0, y: 0.0 };
    let mut sz = CGSize {
        width: 0.0,
        height: 0.0,
    };
    let ok = AXValueGetValue(
        p,
        K_AX_VALUE_CGPOINT,
        &mut pt as *mut CGPoint as *mut c_void,
    ) && AXValueGetValue(s, K_AX_VALUE_CGSIZE, &mut sz as *mut CGSize as *mut c_void);
    CFRelease(p);
    CFRelease(s);
    if ok {
        Some(CGRect {
            origin: pt,
            size: sz,
        })
    } else {
        None
    }
}

unsafe fn is_fullscreen(win: *const c_void) -> bool {
    match copy_attr(win, "AXFullScreen") {
        Ok(v) => {
            let yes = std::ptr::eq(v, kCFBooleanTrue);
            CFRelease(v);
            yes
        }
        Err(_) => false,
    }
}

/// 窗口是不是系统对话框 / 面板：这些不是用户摆的窗口，不该被我们改宽度。
unsafe fn is_dialog(win: *const c_void) -> bool {
    let Ok(v) = copy_attr(win, "AXSubrole") else {
        return false;
    };
    let mut hit = false;
    for name in ["AXDialog", "AXSystemDialog", "AXSheet"] {
        let s = cfstr(name);
        if !s.is_null() {
            if CFEqual(v, s) != 0 {
                hit = true;
            }
            CFRelease(s);
        }
        if hit {
            break;
        }
    }
    CFRelease(v);
    hit
}

/// 当前桌面上真正可见的普通窗口（pid + 矩形）。
/// 用来把 AX 窗口和「当前桌面」对上号：`AXWindows` 会把别的桌面、已经离屏的窗口一起返回，
/// 那些窗口不该被我们动。
unsafe fn on_screen_windows() -> Vec<(i32, crate::core::Rect)> {
    let mut out: Vec<(i32, crate::core::Rect)> = Vec::new();
    let list = CGWindowListCopyWindowInfo(1 | 16, 0);
    if list.is_null() {
        return out;
    }
    let n = CFArrayGetCount(list);
    for i in 0..n {
        let d = CFArrayGetValueAtIndex(list, i);
        if d.is_null() || dict_i32(d, "kCGWindowLayer") != Some(0) {
            continue;
        }
        let Some(pid) = dict_i32(d, "kCGWindowOwnerPID") else {
            continue;
        };
        let Some(r) = dict_rect(d, "kCGWindowBounds") else {
            continue;
        };
        out.push((pid, r));
    }
    CFRelease(list);
    out
}

/// 条变宽了：把当前桌面上越过条的窗口收窄到条左侧。
///
/// 只收窄、不还原：系统不知道窗口原来多宽，条变窄时不去动别人的窗口。
/// 只动「当前桌面上真正可见、且确实压在条上」的窗口：别的桌面、离屏、最小化、全屏、
/// 系统对话框都不碰，免得把用户故意藏在别处的窗口拽过来压窄。
unsafe fn narrow_all(sx: f64) {
    let own = std::process::id() as i32;
    let b = CGDisplayBounds(CGMainDisplayID());
    let main = crate::core::Rect::new(b.origin.x, b.origin.y, b.size.width, b.size.height);
    let strip = crate::core::strip_rect_at(&main, sx);
    // 剩余区域仍由核心层算，不在这里另起一套
    let free = crate::core::free_area(&main, &strip);
    for (pid, cg) in on_screen_windows() {
        if pid == own {
            continue;
        }
        let app = AXUIElementCreateApplication(pid);
        if app.is_null() {
            continue;
        }
        let arr = match copy_attr(app, "AXWindows") {
            Ok(a) => a,
            Err(_) => {
                CFRelease(app);
                continue;
            }
        };
        let n = CFArrayGetCount(arr);
        for i in 0..n {
            let w = CFArrayGetValueAtIndex(arr, i) as *mut c_void;
            if w.is_null() || is_minimized(w) || is_fullscreen(w) || is_dialog(w) {
                continue;
            }
            let Some(fr) = read_frame(w) else { continue };
            // 必须和当前桌面上那个窗口对得上（容差 2pt）：对不上说明它属于别的桌面或已离屏
            if (fr.origin.x - cg.x).abs() > 2.0
                || (fr.origin.y - cg.y).abs() > 2.0
                || (fr.size.width - cg.w).abs() > 2.0
                || (fr.size.height - cg.h).abs() > 2.0
            {
                continue;
            }
            let cur =
                crate::core::Rect::new(fr.origin.x, fr.origin.y, fr.size.width, fr.size.height);
            // 只动主屏上越过条的窗口：副屏上的窗口不能被拽过来压窄
            if cur.right() <= sx + 0.5 || !crate::core::on_display(&cur, &main) {
                continue;
            }
            let t = crate::core::narrow_to_free(&cur, &free);
            let _ = set_frame(
                w,
                CGRect {
                    origin: CGPoint { x: t.x, y: t.y },
                    size: CGSize {
                        width: t.w,
                        height: t.h,
                    },
                },
            );
            break;
        }
        CFRelease(arr);
        CFRelease(app);
    }
}

fn watch_loop() {
    // 上一轮的前台窗口与它的尺寸；元素是我们持有的，换窗口或退出时要释放
    let mut last: Option<(*mut c_void, CGRect)> = None;
    let mut just_narrowed = false;
    let mut last_gen = STRIP_GEN.load(Ordering::SeqCst);
    loop {
        std::thread::sleep(std::time::Duration::from_millis(if just_narrowed {
            16
        } else {
            40
        }));
        just_narrowed = false;
        let sx = f64::from_bits(STRIP_X.load(Ordering::SeqCst));
        let own = std::process::id() as i32;
        let gen = STRIP_GEN.load(Ordering::SeqCst);
        if gen != last_gen {
            last_gen = gen;
            // 条动了：不等别人改窗口尺寸，主动把压在条上的窗口收窄
            if sx.is_finite() && unsafe { AXIsProcessTrusted() } {
                unsafe { narrow_all(sx) };
            }
        }
        unsafe {
            if !sx.is_finite() || !AXIsProcessTrusted() || frontmost_pid() == Some(own) {
                continue;
            }
            let Some(win) = focused_window_owned() else {
                if let Some((e, _)) = last.take() {
                    CFRelease(e);
                }
                continue;
            };
            let Some(mut fr) = read_frame(win) else {
                CFRelease(win);
                continue;
            };
            let mut narrowed = false;
            if let Some((e, old)) = last {
                let same = CFEqual(e, win) != 0;
                let resized = (old.size.width - fr.size.width).abs() > 1.0
                    || (old.size.height - fr.size.height).abs() > 1.0;
                let cur =
                    crate::core::Rect::new(fr.origin.x, fr.origin.y, fr.size.width, fr.size.height);
                // 只收窄主屏上的窗口：副屏里的窗口不能被拽过来压窄
                let bounds = CGDisplayBounds(CGMainDisplayID());
                let main = crate::core::Rect::new(
                    bounds.origin.x,
                    bounds.origin.y,
                    bounds.size.width,
                    bounds.size.height,
                );
                if same
                    && resized
                    && fr.origin.x + fr.size.width > sx + 0.5
                    && crate::core::on_display(&cur, &main)
                    && !is_fullscreen(win)
                {
                    // 越过条了：交给核心层算收窄后的矩形，唯一的算法在 core::narrow_to_free
                    let free =
                        crate::core::free_area(&main, &crate::core::strip_rect_at(&main, sx));
                    let n = crate::core::narrow_to_free(&cur, &free);
                    let target = CGRect {
                        origin: CGPoint { x: n.x, y: n.y },
                        size: CGSize {
                            width: n.w,
                            height: n.h,
                        },
                    };
                    if set_frame(win, target).is_ok() {
                        narrowed = true;
                        fr = read_frame(win).unwrap_or(target);
                    }
                }
            }
            just_narrowed = narrowed;
            if let Some((e, _)) = last.take() {
                CFRelease(e);
            }
            last = Some((win, fr));
        }
    }
}

/// 规范键名（见 `core::normalize_key`）换成 macOS 虚拟键码（ANSI 键盘）。
fn key_code(k: &str) -> Option<u16> {
    let code = match k {
        "a" => 0,
        "s" => 1,
        "d" => 2,
        "f" => 3,
        "h" => 4,
        "g" => 5,
        "z" => 6,
        "x" => 7,
        "c" => 8,
        "v" => 9,
        "b" => 11,
        "q" => 12,
        "w" => 13,
        "e" => 14,
        "r" => 15,
        "y" => 16,
        "t" => 17,
        "1" => 18,
        "2" => 19,
        "3" => 20,
        "4" => 21,
        "6" => 22,
        "5" => 23,
        "=" | "+" => 24,
        "9" => 25,
        "7" => 26,
        "-" => 27,
        "8" => 28,
        "0" => 29,
        "]" => 30,
        "o" => 31,
        "u" => 32,
        "[" => 33,
        "i" => 34,
        "p" => 35,
        "l" => 37,
        "j" => 38,
        "'" => 39,
        "k" => 40,
        ";" => 41,
        "\\" => 42,
        "," => 43,
        "/" => 44,
        "n" => 45,
        "m" => 46,
        "." => 47,
        "`" => 50,
        "enter" => 36,
        "tab" => 48,
        "space" => 49,
        "backspace" => 51,
        "esc" => 53,
        "delete" => 117,
        "left" => 123,
        "right" => 124,
        "down" => 125,
        "up" => 126,
        "home" => 115,
        "end" => 119,
        "pgup" => 116,
        "pgdn" => 121,
        "f1" => 122,
        "f2" => 120,
        "f3" => 99,
        "f4" => 118,
        "f5" => 96,
        "f6" => 97,
        "f7" => 98,
        "f8" => 100,
        "f9" => 101,
        "f10" => 109,
        "f11" => 103,
        "f12" => 111,
        _ => return None,
    };
    Some(code)
}

fn sel(name: &std::ffi::CStr) -> *mut c_void {
    unsafe { sel_registerName(name.as_ptr()) }
}

/// 把窗口设成置顶、跟随所有桌面、不因失活而隐藏，并且**点它不抢焦点**。
///
/// 抢焦点是「第一下点了没反应」的根源：点条的那一刻 macOS 会把前台切到 SoulFloat 自己，
/// WebView 第一次点击被吃掉、按键也会打到我们自己身上。这里把窗口类换成 NSPanel
/// 再加 `NSWindowStyleMaskNonactivatingPanel`：点击照常送达，但前台应用不变。
///
/// 顺序不能颠倒：`NSWindowStyleMaskNonactivatingPanel` 只对 NSPanel 生效，
/// 直接加在普通 NSWindow 上会让无边框窗口退回成带标题栏的窗口（外框从 56 变成 88）。
/// 换类之前先读回当前 styleMask，只做「或」上这一位，其余外观位保持原样。
///
/// 换类会丢掉 tao 窗口子类 `TaoWindow` 的三个 override，这里逐条说明为什么可以丢：
/// - `sendEvent:` 只在 `isMovableByWindowBackground` 为真时用来拖窗，悬浮层不是可拖背景，无影响；
/// - `canBecomeMainWindow` 从「可成为主窗口」变成 NSPanel 的 NO，正是我们要的（点条不抢焦点）；
/// - `canBecomeKeyWindow` 两边都是 YES，不变。
///
/// `TaoWindow` 唯一的 ivar 是 `WindowState`，换类后没有任何代码再读它，不会越界。
/// 升级 tao 时要重新核对这三条。
///
/// **必须在主线程调用**：这里直接发 `setStyleMask:`，tao 明确要求改完再把 contentView 设为
/// first responder，否则按键投递会坏到下次点击为止（它的 `util::set_style_mask` 就是这么做的）。
///
/// # Safety
///
/// `ns` 必须是有效的 NSWindow 指针，且只在主线程调用。
pub unsafe fn style_overlay(ns: *mut c_void) {
    unsafe {
        let panel = objc_getClass(c"NSPanel".as_ptr());
        if !panel.is_null() {
            object_setClass(ns, panel);
        }
        // 1 << 7 = NSWindowStyleMaskNonactivatingPanel
        let mask = msg_u64(ns, sel(c"styleMask")) | (1 << 7);
        msg_void_u64(ns, sel(c"setStyleMask:"), mask);
        // tao：改了 styleMask 之后必须重新指定 first responder，否则 WebView 收不到按键
        let view = msg_ptr(ns, sel(c"contentView"));
        if !view.is_null() {
            msg_i32_ptr(ns, sel(c"makeFirstResponder:"), view);
        }
        // NSStatusWindowLevel：高于菜单栏与程序坞，整屏可放
        msg_void_i64(ns, sel(c"setLevel:"), 25);
        msg_void_u32(ns, sel(c"setHidesOnDeactivate:"), 0);
        // canJoinAllSpaces | stationary | fullScreenAuxiliary
        msg_void_u64(
            ns,
            sel(c"setCollectionBehavior:"),
            (1 << 0) | (1 << 4) | (1 << 8),
        );
        // 不抢焦点的面板默认不接收鼠标移动事件，WebView 就收不到 pointerenter，
        // 悬停提示与 hover 背景全部失效。必须显式打开。
        msg_void_u32(ns, sel(c"setAcceptsMouseMovedEvents:"), 1);
    }
}

/// 当前前台应用的 pid。用 NSWorkspace，不需要辅助功能权限。
pub fn frontmost_pid() -> Option<i32> {
    let _pool = autorelease_pool();
    unsafe {
        let cls = objc_getClass(c"NSWorkspace".as_ptr());
        if cls.is_null() {
            return None;
        }
        let ws = msg_ptr(cls, sel(c"sharedWorkspace"));
        if ws.is_null() {
            return None;
        }
        let app = msg_ptr(ws, sel(c"frontmostApplication"));
        if app.is_null() {
            return None;
        }
        Some(msg_i32(app, sel(c"processIdentifier")))
    }
}

/// 把焦点还给指定 pid 的应用。
pub fn activate_pid(pid: i32) {
    // 记下目标：后面的窗口动作直接找这个应用的窗口，不依赖系统焦点切过去的时机
    TARGET_PID.store(pid, Ordering::SeqCst);
    let _pool = autorelease_pool();
    unsafe {
        let cls = objc_getClass(c"NSRunningApplication".as_ptr());
        if cls.is_null() {
            return;
        }
        let app = msg_ptr_i32(cls, sel(c"runningApplicationWithProcessIdentifier:"), pid);
        if app.is_null() {
            return;
        }
        // 2 = NSApplicationActivateIgnoringOtherApps：不加这个选项，后台应用经常切不到前台
        msg_ptr_u32(app, sel(c"activateWithOptions:"), 2);
    }
}

/// 把焦点还给指定 pid，并轮询确认它**真的**成了前台（最多等 `max_ms`）。
/// 返回是否确认成功。死等固定时长是不可靠的：第一次还焦点时系统还在处理我们自己的激活，
/// 按键会打到 SoulFloat 自己身上，表现为「第一下点了没反应、第二下才生效」。
pub fn activate_pid_and_wait(pid: i32, max_ms: u64) -> bool {
    activate_pid(pid);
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

/// 本平台明确不支持的动作：单独的修饰键没有意义，快进快退与控制面板 macOS 没有。
pub const UNSUPPORTED: &[&str] = &[
    "win", "ctrl", "alt", "shift", "forward", "rewind", "control",
];

fn cfstr(s: &str) -> *mut c_void {
    let c = CString::new(s).unwrap_or_default();
    unsafe { CFStringCreateWithCString(std::ptr::null(), c.as_ptr(), UTF8) }
}

unsafe fn copy_attr(el: *const c_void, name: &str) -> Result<*mut c_void, String> {
    let attr = cfstr(name);
    let mut out: *mut c_void = std::ptr::null_mut();
    let err = AXUIElementCopyAttributeValue(el, attr, &mut out);
    CFRelease(attr);
    if err != AX_OK || out.is_null() {
        return Err(format!("读取 {name} 失败（AX 错误 {err}）"));
    }
    Ok(out)
}

unsafe fn set_attr(el: *const c_void, name: &str, value: *const c_void) -> Result<(), String> {
    let attr = cfstr(name);
    let err = AXUIElementSetAttributeValue(el, attr, value);
    CFRelease(attr);
    if err != AX_OK {
        return Err(format!("设置 {name} 失败（AX 错误 {err}）"));
    }
    Ok(())
}

unsafe fn do_action(el: *const c_void, name: &str) -> Result<(), String> {
    let action = cfstr(name);
    let err = AXUIElementPerformAction(el, action);
    CFRelease(action);
    if err != AX_OK {
        return Err(format!("执行 {name} 失败（AX 错误 {err}）"));
    }
    Ok(())
}

/// 关窗口：按这个窗口自己的关闭按钮，等同用户点红点。
///
/// 之前只发 `AXClose` 动作，而多数 App 根本没实现它（Finder、TextEdit 的普通窗口都返回
/// -25205 = 动作不支持），于是条上的「关闭」一点就报错。窗口的关闭按钮是系统标准控件，
/// 系统怎样关这个窗口，按它就怎样关（有未保存内容时该弹的保存框照样会弹）。
/// 按钮按不动（或者窗口压根没有关闭按钮）才退回 AXClose。
unsafe fn close_window(win: *const c_void) -> Result<(), String> {
    if let Ok(btn) = copy_attr(win, "AXCloseButton") {
        let pressed = do_action(btn, "AXPress").is_ok();
        CFRelease(btn);
        if pressed {
            return Ok(());
        }
    }
    match do_action(win, "AXClose") {
        Ok(()) => Ok(()),
        Err(e) => Err(format!(
            "这个窗口关不掉：它的关闭按钮按不动，App 也不支持 AXClose（{e}）"
        )),
    }
}

#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    fn CFArrayGetCount(a: *const c_void) -> isize;
    fn CFArrayGetValueAtIndex(a: *const c_void, i: isize) -> *const c_void;
    fn CFRetain(cf: *const c_void) -> *const c_void;
}

unsafe fn is_minimized(win: *const c_void) -> bool {
    match copy_attr(win, "AXMinimized") {
        Ok(v) => {
            let yes = std::ptr::eq(v, kCFBooleanTrue);
            CFRelease(v);
            yes
        }
        Err(_) => false,
    }
}

/// 应用里第一个没最小化的窗口（返回的窗口已 retain，归调用方）。
unsafe fn first_usable_window(app: *mut c_void) -> Option<*mut c_void> {
    let arr = copy_attr(app, "AXWindows").ok()?;
    let n = CFArrayGetCount(arr);
    let mut found: Option<*mut c_void> = None;
    for i in 0..n {
        let w = CFArrayGetValueAtIndex(arr, i) as *mut c_void;
        if !w.is_null() && !is_minimized(w) {
            CFRetain(w);
            found = Some(w);
            break;
        }
    }
    CFRelease(arr);
    found
}

/// 应用里第一扇窗口，最小化的也算（返回的窗口已 retain，归调用方）。
/// CGWindowList 不列最小化的窗口，恢复只能靠 AXWindows。
unsafe fn first_window_any(app: *mut c_void) -> Option<*mut c_void> {
    let arr = copy_attr(app, "AXWindows").ok()?;
    let n = CFArrayGetCount(arr);
    let mut found: Option<*mut c_void> = None;
    for i in 0..n {
        let w = CFArrayGetValueAtIndex(arr, i) as *mut c_void;
        if !w.is_null() {
            CFRetain(w);
            found = Some(w);
            break;
        }
    }
    CFRelease(arr);
    found
}

/// 取一个应用当前能操作的窗口：焦点窗口 → 主窗口 → 第一个没最小化的窗口。
/// 焦点窗口若已经最小化就不要它：连点「最小化」时，上一个窗口收起后应用往往没有焦点窗口了。
unsafe fn usable_window_of(app: *mut c_void) -> Option<*mut c_void> {
    for attr in ["AXFocusedWindow", "AXMainWindow"] {
        if let Ok(w) = copy_attr(app, attr) {
            if !is_minimized(w) {
                return Some(w);
            }
            CFRelease(w);
        }
    }
    first_usable_window(app)
}

#[link(name = "CoreGraphics", kind = "framework")]
extern "C" {
    fn CGWindowListCopyWindowInfo(option: u32, relative_to: u32) -> *mut c_void;
}

#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    fn CFDictionaryGetValue(d: *const c_void, key: *const c_void) -> *const c_void;
    fn CFNumberGetValue(n: *const c_void, kind: i32, out: *mut c_void) -> bool;
}

unsafe fn dict_i32(d: *const c_void, key: &str) -> Option<i32> {
    let k = cfstr(key);
    let v = CFDictionaryGetValue(d, k);
    CFRelease(k);
    if v.is_null() {
        return None;
    }
    let mut out: i32 = 0;
    // 3 = kCFNumberSInt32Type
    if CFNumberGetValue(v, 3, &mut out as *mut i32 as *mut c_void) {
        Some(out)
    } else {
        None
    }
}

/// 当前桌面上、从前到后排列的普通窗口所属应用 pid（去重，排除 `exclude`）。
/// 只看当前桌面：别的桌面 / 全屏空间里的窗口，系统不让辅助功能读，这里也一样看不到。
fn on_screen_pids(exclude: &[i32]) -> Vec<i32> {
    let mut out: Vec<i32> = Vec::new();
    unsafe {
        // kCGWindowListOptionOnScreenOnly(1) | kCGWindowListExcludeDesktopElements(16)；列表本身就是前到后
        let list = CGWindowListCopyWindowInfo(1 | 16, 0);
        if list.is_null() {
            return out;
        }
        let n = CFArrayGetCount(list);
        for i in 0..n {
            let d = CFArrayGetValueAtIndex(list, i);
            if d.is_null() || dict_i32(d, "kCGWindowLayer") != Some(0) {
                continue;
            }
            let Some(pid) = dict_i32(d, "kCGWindowOwnerPID") else {
                continue;
            };
            if !exclude.contains(&pid) && !out.contains(&pid) {
                out.push(pid);
            }
        }
        CFRelease(list);
    }
    out
}

/// 要操作的窗口：优先是「最后一个获得焦点的应用」（`activate_pid` 记下的），
/// 其次是系统当前的前台应用；都没有可用窗口时给出明白的提示，不报 AX 错误码。
///
/// 找不到就接着找当前桌面上「下一个应用的最前窗口」。以前只有「最小化」开这个回退，
/// 最大化 / 关闭 / 半屏一律直接报「没有可操作的窗口」——平板远程时焦点记的 pid 常常
/// 已经失效（远程会话断开重连后前台应用换了一个），于是最大化永远点不动，而最小化能用。
/// 远控场景下「用户想操作的窗口」就是屏幕上最前面那个，回退到它比直接报错有用得多。
fn focused_window() -> Result<*mut c_void, String> {
    unsafe {
        let own = std::process::id() as i32;
        let mut tried: Vec<i32> = vec![own];
        let mut cands: Vec<i32> = Vec::new();
        let target = TARGET_PID.load(Ordering::SeqCst);
        if target > 0 {
            cands.push(target);
        }
        if let Some(f) = frontmost_pid() {
            if f != own && !cands.contains(&f) {
                cands.push(f);
            }
        }
        for pid in cands {
            tried.push(pid);
            let app = AXUIElementCreateApplication(pid);
            if app.is_null() {
                continue;
            }
            let w = usable_window_of(app);
            CFRelease(app);
            if let Some(w) = w {
                return Ok(w);
            }
        }
        // 没指定目标（命令行 --run）时，按系统当前的焦点应用
        let sys = AXUIElementCreateSystemWide();
        let app = copy_attr(sys, "AXFocusedApplication");
        CFRelease(sys);
        if let Ok(app) = app {
            // 系统焦点应用可能就是 SoulFloat 自己（刚点过条）：不能把条自己当目标，
            // 否则 --run close 会关掉条、--run maximize 会把条拉成整屏宽。
            let mut app_pid: i32 = 0;
            let is_self = AXUIElementGetPid(app, &mut app_pid) == AX_OK && app_pid == own;
            let w = if is_self { None } else { usable_window_of(app) };
            CFRelease(app);
            if let Some(w) = w {
                return Ok(w);
            }
        }
        for pid in on_screen_pids(&tried) {
            let app = AXUIElementCreateApplication(pid);
            if app.is_null() {
                continue;
            }
            let w = usable_window_of(app);
            CFRelease(app);
            if let Some(w) = w {
                return Ok(w);
            }
        }
        Err(
            "没有可操作的窗口：当前桌面上没有可见的窗口（都已最小化，或都在别的桌面 / 全屏空间里）"
                .to_string(),
        )
    }
}

fn set_frame(win: *const c_void, r: CGRect) -> Result<(), String> {
    unsafe {
        // 先取消最小化，否则设置位置不生效
        let _ = set_attr(win, "AXMinimized", kCFBooleanFalse);
        // AXValueCreate 出来的东西归我们，用完必须释放（narrow_all 会高频调用，漏了会一直涨）
        let p = AXValueCreate(
            K_AX_VALUE_CGPOINT,
            &r.origin as *const CGPoint as *const c_void,
        );
        let pos = set_attr(win, "AXPosition", p);
        CFRelease(p);
        pos?;
        let s = AXValueCreate(K_AX_VALUE_CGSIZE, &r.size as *const CGSize as *const c_void);
        let size = set_attr(win, "AXSize", s);
        CFRelease(s);
        size?;
        Ok(())
    }
}

/// 其他窗口能用的区域（AX 坐标：原点在主屏左上角）：扣掉菜单栏与程序坞，再扣掉条。
/// 最大化与各种半屏、四分之一屏都以它为准，所以不会压到条。
fn visible_frame() -> CGRect {
    let b = unsafe { CGDisplayBounds(CGMainDisplayID()) };
    let vis = match cocoa_frames() {
        Some((f, v)) => crate::core::Rect::new(
            v.origin.x,
            f.size.height - (v.origin.y + v.size.height),
            v.size.width,
            v.size.height,
        ),
        None => crate::core::Rect::new(
            b.origin.x,
            b.origin.y + MENU_BAR,
            b.size.width,
            (b.size.height - MENU_BAR).max(100.0),
        ),
    };
    let r = crate::core::fill_free(&vis, f64::from_bits(STRIP_X.load(Ordering::SeqCst)));
    CGRect {
        origin: CGPoint { x: r.x, y: r.y },
        size: CGSize {
            width: r.w,
            height: r.h,
        },
    }
}

/// CGEvent 是 +1 的，post 完必须释放：常驻 App 一天要按上千次，漏了就是无界增长。
fn release(event: *mut c_void) {
    if !event.is_null() {
        unsafe { CFRelease(event as *const c_void) };
    }
}

fn key(code: u16, flags: u64) {
    unsafe {
        let down = CGEventCreateKeyboardEvent(std::ptr::null(), code, true);
        let up = CGEventCreateKeyboardEvent(std::ptr::null(), code, false);
        if !down.is_null() {
            CGEventSetFlags(down, flags);
            CGEventPost(HID_TAP, down);
        }
        if !up.is_null() {
            CGEventSetFlags(up, flags);
            CGEventPost(HID_TAP, up);
        }
        release(down);
        release(up);
    }
}

fn cursor() -> CGPoint {
    unsafe {
        let e = CGEventCreate(std::ptr::null());
        if e.is_null() {
            return CGPoint { x: 0.0, y: 0.0 };
        }
        let p = CGEventGetLocation(e);
        release(e);
        p
    }
}

fn click(down: u32, up: u32, button: u32, state: i64) {
    let p = cursor();
    unsafe {
        let d = CGEventCreateMouseEvent(std::ptr::null(), down, p, button);
        let u = CGEventCreateMouseEvent(std::ptr::null(), up, p, button);
        if !d.is_null() {
            CGEventSetIntegerValueField(d, CLICK_STATE_FIELD, state);
            CGEventPost(HID_TAP, d);
        }
        if !u.is_null() {
            CGEventSetIntegerValueField(u, CLICK_STATE_FIELD, state);
            CGEventPost(HID_TAP, u);
        }
        release(d);
        release(u);
    }
}

fn scroll(lines: i32) {
    unsafe {
        let e = CGEventCreateScrollWheelEvent(std::ptr::null(), SCROLL_UNIT_LINE, 1, lines);
        if !e.is_null() {
            CGEventPost(HID_TAP, e);
        }
        release(e);
    }
}

/// 一个事件最多塞多少个 UTF-16 单元。整串塞进一个事件时很多 App 只收到前一小段
/// （事件缓冲区有限），所以分片发，每片之间让事件队列喘一口气。
const TEXT_CHUNK: usize = 16;

/// 把 UTF-16 单元按 `TEXT_CHUNK` 切片，且不把代理对劈成两半。
fn text_chunks(units: &[u16]) -> Vec<&[u16]> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < units.len() {
        let mut end = (i + TEXT_CHUNK).min(units.len());
        // 末位是高代理（后面还有内容）就退一格，别把 emoji 劈开
        if end < units.len() && (0xD800..0xDC00).contains(&units[end - 1]) && end > i + 1 {
            end -= 1;
        }
        out.push(&units[i..end]);
        i = end;
    }
    out
}

fn type_text(text: &str) -> Result<(), String> {
    let units: Vec<u16> = text.encode_utf16().collect();
    for chunk in text_chunks(&units) {
        unsafe {
            let down = CGEventCreateKeyboardEvent(std::ptr::null(), 0, true);
            let up = CGEventCreateKeyboardEvent(std::ptr::null(), 0, false);
            if down.is_null() || up.is_null() {
                release(down);
                release(up);
                return Err("创建输入事件失败".to_string());
            }
            CGEventKeyboardSetUnicodeString(down, chunk.len() as u32, chunk.as_ptr());
            CGEventPost(HID_TAP, down);
            CGEventKeyboardSetUnicodeString(up, chunk.len() as u32, chunk.as_ptr());
            CGEventPost(HID_TAP, up);
            release(down);
            release(up);
        }
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    Ok(())
}

fn osascript(script: &str) -> Result<String, String> {
    let out = Command::new("/usr/bin/osascript")
        .arg("-e")
        .arg(script)
        .output()
        .map_err(|e| format!("调用 osascript 失败：{e}"))?;
    if !out.status.success() {
        return Err(format!(
            "osascript 失败：{}",
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

fn open_app(name: &str) -> Result<String, String> {
    let out = Command::new("/usr/bin/open")
        .arg("-a")
        .arg(name)
        .output()
        .map_err(|e| format!("打开 {name} 失败：{e}"))?;
    if !out.status.success() {
        return Err(format!(
            "打开 {name} 失败：{}",
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    Ok(format!("已打开 {name}"))
}

pub fn screen() -> Screen {
    let b = unsafe { CGDisplayBounds(CGMainDisplayID()) };
    Screen {
        w: b.size.width,
        h: b.size.height,
    }
}

#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    fn CFDictionaryCreate(
        alloc: *const c_void,
        keys: *const *const c_void,
        values: *const *const c_void,
        n: isize,
        key_cb: *const c_void,
        val_cb: *const c_void,
    ) -> *mut c_void;
    static kCFTypeDictionaryKeyCallBacks: u8;
    static kCFTypeDictionaryValueCallBacks: u8;
}

#[link(name = "ApplicationServices", kind = "framework")]
extern "C" {
    fn AXIsProcessTrustedWithOptions(options: *const c_void) -> bool;
    static kAXTrustedCheckOptionPrompt: *const c_void;
}

/// 主动向系统申请「辅助功能」权限：没授权时系统会弹出标准授权框（带「打开系统设置」按钮），
/// 用户只需要勾选。已授权时什么都不弹，直接返回 true。
pub fn request_permission() -> bool {
    unsafe {
        let keys = [kAXTrustedCheckOptionPrompt];
        let vals = [kCFBooleanTrue];
        let dict = CFDictionaryCreate(
            std::ptr::null(),
            keys.as_ptr(),
            vals.as_ptr(),
            1,
            &kCFTypeDictionaryKeyCallBacks as *const u8 as *const c_void,
            &kCFTypeDictionaryValueCallBacks as *const u8 as *const c_void,
        );
        let granted = AXIsProcessTrustedWithOptions(dict);
        if !dict.is_null() {
            CFRelease(dict);
        }
        granted
    }
}

/// 直接打开「系统设置 → 隐私与安全性 → 辅助功能」页面（用户关掉了授权框之后用）。
pub fn open_permission_settings() -> Result<(), String> {
    Command::new("/usr/bin/open")
        .arg("x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility")
        .status()
        .map_err(|e| format!("打开系统设置失败：{e}"))
        .and_then(|s| {
            if s.success() {
                Ok(())
            } else {
                Err("打开系统设置失败".to_string())
            }
        })
}

pub fn permission() -> Permission {
    let granted = unsafe { AXIsProcessTrusted() };
    Permission {
        granted,
        hint: if granted {
            String::new()
        } else {
            "需要「辅助功能」权限：点下面的按钮，在列表里勾选 SoulFloat".to_string()
        },
    }
}

fn require_permission() -> Result<(), String> {
    if unsafe { AXIsProcessTrusted() } {
        Ok(())
    } else {
        Err("没有「辅助功能」权限，无法操作别的窗口或注入按键".to_string())
    }
}

/// 窗口元素是 +1 的（`copy_attr` / `CFRetain`）：用完必须释放。
/// 包一层 Drop，`?` 提前返回也不会漏；常驻 App 每次点按钮都会走这里。
struct OwnedWindow(*mut c_void);

impl Drop for OwnedWindow {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { CFRelease(self.0) };
        }
    }
}

/// 执行动作。
pub fn run(id: &str, arg: Option<&str>) -> Result<String, String> {
    if UNSUPPORTED.contains(&id) {
        return Err(format!("macOS 不支持「{id}」这个动作"));
    }
    require_permission()?;

    // 窗口类
    match id {
        "maximize" => {
            // 不用系统的「放大」：新版 macOS 里它会进全屏，也不会避开条。
            // 直接把窗口摆满条左边的全部空间。
            let w = OwnedWindow(focused_window()?);
            set_frame(w.0, visible_frame())?;
            return Ok("已最大化当前窗口（填满条左边的空间）".into());
        }
        "restore" => {
            let w = OwnedWindow(focused_window()?);
            unsafe {
                set_attr(w.0, "AXMinimized", kCFBooleanFalse)?;
                let _ = set_attr(w.0, "AXFullScreen", kCFBooleanFalse);
            }
            return Ok("已还原当前窗口".into());
        }
        "minimize" => {
            let w = OwnedWindow(focused_window()?);
            unsafe { set_attr(w.0, "AXMinimized", kCFBooleanTrue)? };
            return Ok("已最小化当前窗口".into());
        }
        "close" => {
            let w = OwnedWindow(focused_window()?);
            unsafe { close_window(w.0)? };
            return Ok("已关闭当前窗口".into());
        }
        "leftHalf" | "rightHalf" | "topHalf" | "bottomHalf" | "topLeft" | "topRight"
        | "bottomLeft" | "bottomRight" => {
            let vf = visible_frame();
            let hw = vf.size.width / 2.0;
            let hh = vf.size.height / 2.0;
            let (x, y, w, h) = match id {
                "leftHalf" => (vf.origin.x, vf.origin.y, hw, vf.size.height),
                "rightHalf" => (vf.origin.x + hw, vf.origin.y, hw, vf.size.height),
                "topHalf" => (vf.origin.x, vf.origin.y, vf.size.width, hh),
                "bottomHalf" => (vf.origin.x, vf.origin.y + hh, vf.size.width, hh),
                "topLeft" => (vf.origin.x, vf.origin.y, hw, hh),
                "topRight" => (vf.origin.x + hw, vf.origin.y, hw, hh),
                "bottomLeft" => (vf.origin.x, vf.origin.y + hh, hw, hh),
                _ => (vf.origin.x + hw, vf.origin.y + hh, hw, hh),
            };
            let win = OwnedWindow(focused_window()?);
            set_frame(
                win.0,
                CGRect {
                    origin: CGPoint { x, y },
                    size: CGSize {
                        width: w,
                        height: h,
                    },
                },
            )?;
            return Ok(format!("已把窗口摆到 {id}"));
        }
        "taskmgr" => return open_app("Activity Monitor"),
        "settings" => return open_app("System Settings"),
        "runApp" => {
            let a = arg.ok_or("runApp 需要参数：应用名")?;
            return open_app(a);
        }
        "openUrl" => {
            let a = arg.ok_or("openUrl 需要参数：网址")?;
            if !(a.starts_with("http://") || a.starts_with("https://")) {
                return Err("openUrl 只接受 http:// 或 https:// 开头的网址".into());
            }
            let out = Command::new("/usr/bin/open")
                .arg(a)
                .output()
                .map_err(|e| format!("打开网址失败：{e}"))?;
            if !out.status.success() {
                return Err(format!(
                    "打开网址失败：{}",
                    String::from_utf8_lossy(&out.stderr).trim()
                ));
            }
            return Ok(format!("已打开 {a}"));
        }
        "runScript" => return super::run_script(arg),
        "typeText" => {
            let a = arg.ok_or("typeText 需要参数：要输入的文本")?;
            type_text(a)?;
            return Ok(format!("已输入 {} 个字符", a.chars().count()));
        }
        _ => {}
    }

    // 按键类：键码 + 修饰键
    let combo: Option<(u16, u64)> = match id {
        "switch" => Some((48, FLAG_COMMAND)),
        "prevWin" => Some((48, FLAG_COMMAND | FLAG_SHIFT)),
        "desktop" => Some((99, FLAG_COMMAND)),
        // ⌘Q：退出当前应用（用户说的「强退」；真正强制退出是 ⌘⌥Esc，不在这里做）
        "quitApp" => Some((12, FLAG_COMMAND)),
        "lock" => Some((12, FLAG_CONTROL | FLAG_COMMAND)),
        "logout" => Some((12, FLAG_SHIFT | FLAG_COMMAND)),
        "screenshot" => Some((21, FLAG_COMMAND | FLAG_SHIFT)),
        "record" => Some((23, FLAG_COMMAND | FLAG_SHIFT)),
        "brightUp" => Some((122, 0)),
        "brightDown" => Some((120, 0)),
        "play" => Some((100, 0)),
        "next" => Some((101, 0)),
        "prev" => Some((98, 0)),
        "copy" => Some((8, FLAG_COMMAND)),
        "paste" => Some((9, FLAG_COMMAND)),
        "cut" => Some((7, FLAG_COMMAND)),
        "undo" => Some((6, FLAG_COMMAND)),
        "redo" => Some((6, FLAG_COMMAND | FLAG_SHIFT)),
        "selectAll" => Some((0, FLAG_COMMAND)),
        "save" => Some((1, FLAG_COMMAND)),
        "find" => Some((3, FLAG_COMMAND)),
        "print" => Some((35, FLAG_COMMAND)),
        "back" => Some((33, FLAG_COMMAND)),
        "forward2" => Some((30, FLAG_COMMAND)),
        "refresh" => Some((15, FLAG_COMMAND)),
        "newTab" => Some((17, FLAG_COMMAND)),
        "closeTab" => Some((13, FLAG_COMMAND)),
        "prevTab" => Some((33, FLAG_COMMAND | FLAG_SHIFT)),
        "nextTab" => Some((30, FLAG_COMMAND | FLAG_SHIFT)),
        "address" => Some((37, FLAG_COMMAND)),
        "esc" => Some((53, 0)),
        "enter" => Some((36, 0)),
        "tab" => Some((48, 0)),
        "backspace" => Some((51, 0)),
        "delete" => Some((117, 0)),
        "space" => Some((49, 0)),
        "up" => Some((126, 0)),
        "down" => Some((125, 0)),
        "left" => Some((123, 0)),
        "right" => Some((124, 0)),
        "home" => Some((115, 0)),
        "end" => Some((119, 0)),
        "pgUp" => Some((116, 0)),
        "pgDn" => Some((121, 0)),
        "f5" => Some((96, 0)),
        "f11" => Some((103, 0)),
        _ => None,
    };
    if let Some((code, flags)) = combo {
        key(code, flags);
        return Ok(format!("已发送 {id}"));
    }

    // 用户自定义组合键
    if id == "hotkey" {
        let a = arg.ok_or("hotkey 需要参数：组合键")?;
        let hk = crate::core::parse_hotkey(a)?;
        let norm = crate::core::normalize_key(&hk.key)
            .ok_or_else(|| format!("不认识的按键：{}", hk.key))?;
        let code = key_code(&norm).ok_or_else(|| format!("macOS 不支持按键：{}", hk.key))?;
        let mut flags = 0u64;
        if hk.ctrl {
            flags |= FLAG_CONTROL;
        }
        if hk.alt {
            flags |= FLAG_OPTION;
        }
        if hk.shift {
            flags |= FLAG_SHIFT;
        }
        if hk.meta {
            flags |= FLAG_COMMAND;
        }
        key(code, flags);
        return Ok(format!("已发送 {a}"));
    }

    // 鼠标类
    match id {
        "click" => {
            click(MOUSE_LEFT_DOWN, MOUSE_LEFT_UP, 0, 1);
            return Ok("已左键单击".into());
        }
        "rclick" => {
            click(MOUSE_RIGHT_DOWN, MOUSE_RIGHT_UP, 1, 1);
            return Ok("已右键单击".into());
        }
        "mclick" => {
            click(MOUSE_OTHER_DOWN, MOUSE_OTHER_UP, 2, 1);
            return Ok("已中键单击".into());
        }
        "dblclick" => {
            click(MOUSE_LEFT_DOWN, MOUSE_LEFT_UP, 0, 1);
            click(MOUSE_LEFT_DOWN, MOUSE_LEFT_UP, 0, 2);
            return Ok("已双击".into());
        }
        "scrollUp" => {
            scroll(3);
            return Ok("已向上滚动".into());
        }
        "scrollDown" => {
            scroll(-3);
            return Ok("已向下滚动".into());
        }
        _ => {}
    }

    // 需要系统确认对话框的电源类，以及音量
    match id {
        "volUp" => {
            osascript("set volume output volume ((output volume of (get volume settings)) + 6)")?;
            return Ok("已调高音量".into());
        }
        "volDown" => {
            osascript("set volume output volume ((output volume of (get volume settings)) - 6)")?;
            return Ok("已调低音量".into());
        }
        "mute" => {
            osascript("set volume output muted not (output muted of (get volume settings))")?;
            return Ok("已切换静音".into());
        }
        "restart" => {
            osascript("tell application \"System Events\" to restart")?;
            return Ok("已打开重启确认对话框".into());
        }
        "shutdown" => {
            osascript("tell application \"System Events\" to shut down")?;
            return Ok("已打开关机确认对话框".into());
        }
        _ => {}
    }

    Err(format!("未实现的动作：{id}"))
}

// ---------------------------------------------------------------- 条外点击监听

/// 条自己的窗口之外发生了鼠标按下。供前端「点空白处退出编辑 / 收起更多」用。
static OUTSIDE_CLICK: AtomicBool = AtomicBool::new(false);
static CLICK_WATCHING: AtomicBool = AtomicBool::new(false);
/// 事件 tap 的端口，被系统禁用时要用它重新启用。
static TAP_PORT: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());
/// 我们自己窗口的矩形缓存。事件 tap 的回调必须快，所以不在回调里查窗口列表。
static OWN_RECTS: Mutex<Vec<crate::core::Rect>> = Mutex::new(Vec::new());
/// 最近一次鼠标移动的屏幕坐标（逻辑像素）。回调里只写不读，轮询线程来取。
static CURSOR: Mutex<Option<(f64, f64)>> = Mutex::new(None);

#[link(name = "CoreGraphics", kind = "framework")]
extern "C" {
    fn CGEventTapCreate(
        tap: u32,
        place: u32,
        options: u32,
        events_of_interest: u64,
        callback: extern "C" fn(*mut c_void, u32, *mut c_void, *mut c_void) -> *mut c_void,
        user_info: *mut c_void,
    ) -> *mut c_void;
    fn CGEventTapEnable(tap: *mut c_void, enable: bool);
}

#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    fn CFMachPortCreateRunLoopSource(
        alloc: *const c_void,
        port: *mut c_void,
        order: isize,
    ) -> *mut c_void;
    fn CFRunLoopGetCurrent() -> *mut c_void;
    fn CFRunLoopAddSource(rl: *mut c_void, source: *mut c_void, mode: *const c_void);
    fn CFRunLoopRun();
    static kCFRunLoopCommonModes: *const c_void;
}

/// 取出窗口字典里的矩形。坐标系是屏幕坐标、原点在主屏左上角，与 CGEvent 的位置同一套。
unsafe fn dict_rect(d: *const c_void, key: &str) -> Option<crate::core::Rect> {
    let k = cfstr(key);
    let v = CFDictionaryGetValue(d, k);
    CFRelease(k);
    if v.is_null() {
        return None;
    }
    let get = |name: &str| -> Option<f64> {
        let kk = cfstr(name);
        let n = CFDictionaryGetValue(v, kk);
        CFRelease(kk);
        if n.is_null() {
            return None;
        }
        let mut out = 0f64;
        // 13 = kCFNumberDoubleType
        if CFNumberGetValue(n, 13, &mut out as *mut f64 as *mut c_void) {
            Some(out)
        } else {
            None
        }
    };
    Some(crate::core::Rect::new(
        get("X")?,
        get("Y")?,
        get("Width")?,
        get("Height")?,
    ))
}

/// 我们自己所有窗口的矩形。点在自己的窗口里不算「点空白」。
unsafe fn own_window_rects() -> Vec<crate::core::Rect> {
    let mut out: Vec<crate::core::Rect> = Vec::new();
    let own = std::process::id() as i32;
    let list = CGWindowListCopyWindowInfo(1 | 16, 0);
    if list.is_null() {
        return out;
    }
    let n = CFArrayGetCount(list);
    for i in 0..n {
        let d = CFArrayGetValueAtIndex(list, i);
        if d.is_null() || dict_i32(d, "kCGWindowOwnerPID") != Some(own) {
            continue;
        }
        if let Some(r) = dict_rect(d, "kCGWindowBounds") {
            out.push(r);
        }
    }
    CFRelease(list);
    out
}

extern "C" fn on_mouse_event(
    _proxy: *mut c_void,
    ty: u32,
    event: *mut c_void,
    _info: *mut c_void,
) -> *mut c_void {
    // tap 被系统禁用的两种通知：kCGEventTapDisabledByTimeout / kCGEventTapDisabledByUserInput。
    // 这时 event 是 NULL，必须先判类型再碰 event，否则空指针解引用会把整个常驻 App 带走。
    if ty == 0xFFFF_FFFE || ty == 0xFFFF_FFFF {
        let tap = TAP_PORT.load(Ordering::SeqCst);
        if !tap.is_null() {
            unsafe { CGEventTapEnable(tap, true) };
        }
        return event;
    }
    if event.is_null() {
        return event;
    }
    let p = unsafe { CGEventGetLocation(event) };
    // 5 = kCGEventMouseMoved：只记位置，不当作点击。
    // 条是不抢焦点的 NSPanel，WebKit 在非 key 窗口里不派发 pointerenter，
    // 所以悬停提示只能靠这里把光标位置告诉前端，由前端用 elementFromPoint 找按钮。
    if ty == 5 {
        if let Ok(mut g) = CURSOR.lock() {
            *g = Some((p.x, p.y));
        }
        return event;
    }
    if let Ok(rects) = OWN_RECTS.lock() {
        for r in rects.iter() {
            if p.x >= r.x && p.x < r.right() && p.y >= r.y && p.y < r.bottom() {
                return event;
            }
        }
    }
    OUTSIDE_CLICK.store(true, Ordering::SeqCst);
    event
}

/// 立刻刷新「我们自己的窗口矩形」缓存。
/// 后台线程 250ms 才刷一次，刚打开「更多」就点它的话，那个位置还不在缓存里，
/// 会被判成「条外点击」而把刚打开的框自己关掉。窗口一搬家就该马上刷。
pub fn refresh_own_rects() {
    if let Ok(mut guard) = OWN_RECTS.lock() {
        *guard = unsafe { own_window_rects() };
    }
}

/// 开始监听「条之外的鼠标按下」与鼠标移动。只监听不拦截（listen-only），不影响任何点击行为。
/// 需要辅助功能权限；系统拒绝时隔一会儿重试，不因为首次启动没授权就永久失效。
pub fn watch_outside_clicks() {
    if CLICK_WATCHING.swap(true, Ordering::SeqCst) {
        return;
    }
    // 缓存我们自己的窗口矩形：回调里只读缓存，不做窗口列表查询
    std::thread::spawn(|| loop {
        let rects = unsafe { own_window_rects() };
        if let Ok(mut guard) = OWN_RECTS.lock() {
            *guard = rects;
        }
        std::thread::sleep(std::time::Duration::from_millis(250));
    });
    std::thread::spawn(|| unsafe {
        // kCGSessionEventTap = 1，kCGHeadInsertEventTap = 0，kCGEventTapOptionListenOnly = 1
        // kCGEventLeftMouseDown = 1，kCGEventRightMouseDown = 3，kCGEventMouseMoved = 5
        let mask: u64 = (1 << 1) | (1 << 3) | (1 << 5);
        // 授权是用户随时可能去点的，重装后系统还会把授权记录清掉。
        // 所以这里一直重试，不能因为启动那一刻没权限就永久失效。
        let mut warned = false;
        loop {
            if !AXIsProcessTrusted() {
                std::thread::sleep(std::time::Duration::from_millis(2000));
                continue;
            }
            let tap = CGEventTapCreate(1, 0, 1, mask, on_mouse_event, std::ptr::null_mut());
            if tap.is_null() {
                if !warned {
                    warned = true;
                    eprintln!("[soul-float] 条外点击监听暂时没起来（系统拒绝），稍后自动重试");
                }
                std::thread::sleep(std::time::Duration::from_millis(3000));
                continue;
            }
            TAP_PORT.store(tap, Ordering::SeqCst);
            let src = CFMachPortCreateRunLoopSource(std::ptr::null(), tap, 0);
            if src.is_null() {
                return;
            }
            CFRunLoopAddSource(CFRunLoopGetCurrent(), src, kCFRunLoopCommonModes);
            CFRunLoopRun();
            return;
        }
    });
}

/// 取走一次「条外点击」信号（读后清零）。
pub fn take_outside_click() -> bool {
    OUTSIDE_CLICK.swap(false, Ordering::SeqCst)
}

/// 取走最近一次鼠标移动的屏幕坐标（逻辑像素，读后清零）。
pub fn take_cursor() -> Option<(f64, f64)> {
    CURSOR.lock().ok().and_then(|mut g| g.take())
}

/// CFString → Rust 字符串；不是字符串类型时返回 None。
unsafe fn cfstring_to_string(s: *const c_void) -> Option<String> {
    if s.is_null() {
        return None;
    }
    // 注释说「不是字符串就返回 None」就得真判类型：AX 属性可能是 CFNumber / CFBoolean
    if CFGetTypeID(s) != CFStringGetTypeID() {
        return None;
    }
    let len = CFStringGetLength(s);
    let max = CFStringGetMaximumSizeForEncoding(len, UTF8);
    if max <= 0 {
        return None;
    }
    let mut buf = vec![0i8; max as usize + 1];
    if CFStringGetCString(s, buf.as_mut_ptr(), max + 1, UTF8) == 0 {
        return None;
    }
    Some(
        std::ffi::CStr::from_ptr(buf.as_ptr())
            .to_string_lossy()
            .into_owned(),
    )
}

/// CGWindowList 的字典里取一个字符串字段（窗口标题 / owner 名）。
unsafe fn copy_attr_from_dict(d: *const c_void, key: &str) -> Option<String> {
    let k = cfstr(key);
    let v = CFDictionaryGetValue(d, k);
    CFRelease(k);
    cfstring_to_string(v)
}

/// 按会话的 cwd / 标题找窗口：完整路径优先，会话标题次之，目录名兜底；命中就恢复 + 置前 + AXRaise，
/// 返回窗口标题。找不到明确报错，交给面板提示用户手动切。
pub fn focus_session(cwd: &str, session_title: &str) -> Result<String, String> {
    unsafe {
        let trimmed = cwd.trim_end_matches('/');
        let full = trimmed.to_lowercase();
        let base = trimmed.rsplit('/').next().unwrap_or("").to_lowercase();
        let title_hint = session_title.trim().to_lowercase();
        if full.is_empty() && title_hint.is_empty() {
            return Err("这个会话没有记录工作目录或标题，没法找它的窗口".to_string());
        }
        // 太短的标题会误配到无关窗口，宁可不按它找
        let title_hint = if title_hint.chars().count() >= 4 {
            Some(title_hint)
        } else {
            None
        };
        let own = std::process::id() as i32;
        for pid in on_screen_pids(&[own]) {
            let app = AXUIElementCreateApplication(pid);
            if app.is_null() {
                continue;
            }
            let windows = match copy_attr(app, "AXWindows") {
                Ok(arr) => arr,
                Err(_) => {
                    CFRelease(app);
                    continue;
                }
            };
            let count = CFArrayGetCount(windows);
            let mut hit: *mut c_void = std::ptr::null_mut();
            for i in 0..count {
                // 数组元素是借用引用，不能 CFRelease（数组自己持有）
                let win = CFArrayGetValueAtIndex(windows, i) as *mut c_void;
                if win.is_null() {
                    continue;
                }
                let title = copy_attr(win, "AXTitle")
                    .ok()
                    .and_then(|t| {
                        let s = cfstring_to_string(t);
                        CFRelease(t);
                        s
                    })
                    .unwrap_or_default()
                    .to_lowercase();
                let matched = (!full.is_empty() && title.contains(&full))
                    || title_hint
                        .as_ref()
                        .map(|t| title.contains(t.as_str()))
                        .unwrap_or(false)
                    || (!base.is_empty() && title.contains(&base));
                if matched {
                    // 必须趁数组还活着把元素 retain 下来：数组一释放，借用来的元素就悬空了
                    CFRetain(win);
                    hit = win;
                    break;
                }
            }
            CFRelease(windows);
            if !hit.is_null() {
                let _ = set_attr(hit, "AXMinimized", kCFBooleanFalse);
                let _ = do_action(hit, "AXRaise");
                let title = copy_attr(hit, "AXTitle")
                    .ok()
                    .and_then(|t| {
                        let s = cfstring_to_string(t);
                        CFRelease(t);
                        s
                    })
                    .unwrap_or_default();
                CFRelease(hit);
                CFRelease(app);
                // AXRaise 只是请求：确认它真的成了前台，别报一个假的成功
                if !activate_pid_and_wait(pid, 400) {
                    return Err(format!("找到「{}」但系统拒绝把焦点给它，请手动切换", title));
                }
                return Ok(title);
            }
            CFRelease(app);
        }
        Err(format!(
            "没找到标题包含「{}」的窗口，请手动切换",
            trimmed.rsplit('/').next().unwrap_or(trimmed)
        ))
    }
}

// ---------------------------------------------------------------------------
// 窗口清单（面板「窗口」页）：CGWindowList 拿标题 / owner / 矩形，AX 做动作。
// 列表本身不需要辅助功能权限；聚焦 / 最小化 / 关闭走 AX，没权限时明确报错。
// ---------------------------------------------------------------------------

/// 窗口 id 编码成 `pid|标题`：pid 不含 '|'，标题允许含，所以只按第一个 '|' 拆。
fn window_id(pid: i32, title: &str) -> String {
    format!("{pid}|{title}")
}

fn parse_window_id(id: &str) -> Result<(i32, String), String> {
    let (pid, title) = id
        .split_once('|')
        .ok_or_else(|| format!("窗口标识不合法：{id}"))?;
    let pid = pid
        .trim()
        .parse::<i32>()
        .map_err(|_| format!("窗口标识不合法：{id}"))?;
    Ok((pid, title.to_string()))
}

/// 在指定进程里按标题找 AX 窗口；返回的窗口已 retain，调用方负责 CFRelease。
unsafe fn ax_window_by_title(pid: i32, wanted: &str) -> Option<*mut c_void> {
    let app = AXUIElementCreateApplication(pid);
    if app.is_null() {
        return None;
    }
    let windows = copy_attr(app, "AXWindows").ok();
    CFRelease(app);
    let windows = windows?;
    let count = CFArrayGetCount(windows);
    let mut hit: *mut c_void = std::ptr::null_mut();
    for i in 0..count {
        let win = CFArrayGetValueAtIndex(windows, i) as *mut c_void;
        if win.is_null() {
            continue;
        }
        let title = copy_attr(win, "AXTitle")
            .ok()
            .and_then(|t| {
                let s = cfstring_to_string(t);
                CFRelease(t);
                s
            })
            .unwrap_or_default();
        if title == wanted {
            CFRetain(win);
            hit = win;
            break;
        }
    }
    CFRelease(windows);
    if hit.is_null() {
        None
    } else {
        Some(hit)
    }
}

pub fn list_windows() -> Vec<super::WindowInfo> {
    let mut out = Vec::new();
    unsafe {
        let list = CGWindowListCopyWindowInfo(1 | 16, 0);
        if list.is_null() {
            return out;
        }
        let own = std::process::id() as i32;
        let front = frontmost_pid();
        let n = CFArrayGetCount(list);
        for i in 0..n {
            let d = CFArrayGetValueAtIndex(list, i);
            if d.is_null() || dict_i32(d, "kCGWindowLayer") != Some(0) {
                continue;
            }
            let Some(pid) = dict_i32(d, "kCGWindowOwnerPID") else {
                continue;
            };
            if pid == own {
                continue;
            }
            let title = copy_attr_from_dict(d, "kCGWindowName").unwrap_or_default();
            if title.trim().is_empty() {
                continue;
            }
            let Some(r) = dict_rect(d, "kCGWindowBounds") else {
                continue;
            };
            if r.w <= 0.0 || r.h <= 0.0 {
                continue;
            }
            out.push(super::WindowInfo {
                id: window_id(pid, &title),
                pid,
                app: copy_attr_from_dict(d, "kCGWindowOwnerName").unwrap_or_default(),
                title,
                minimized: false,
                focused: front == Some(pid),
            });
        }
        CFRelease(list);
    }
    out.sort_by_key(|w| !w.focused);
    out
}

pub fn focus_window(id: &str) -> Result<String, String> {
    let (pid, title) = parse_window_id(id)?;
    unsafe {
        let win = ax_window_by_title(pid, &title)
            .ok_or_else(|| format!("没找到「{title}」这扇窗口（可能已经关了）"))?;
        let _ = set_attr(win, "AXMinimized", kCFBooleanFalse);
        let raised = do_action(win, "AXRaise");
        CFRelease(win);
        raised?;
        // AXRaise 只是请求；必须确认这个应用真的成了前台，否则返回失败
        if !activate_pid_and_wait(pid, 400) {
            return Err(format!("系统拒绝把焦点给「{title}」，请手动切换"));
        }
        Ok(title)
    }
}

pub fn toggle_minimize(id: &str) -> Result<bool, String> {
    let (pid, title) = parse_window_id(id)?;
    unsafe {
        let win = ax_window_by_title(pid, &title)
            .ok_or_else(|| format!("没找到「{title}」这扇窗口（可能已经关了）"))?;
        let before = is_minimized(win);
        let res = set_attr(
            win,
            "AXMinimized",
            if before {
                kCFBooleanFalse
            } else {
                kCFBooleanTrue
            },
        );
        // 只信重读到的状态：AX 调用成功不等于窗口真动了
        let after = is_minimized(win);
        CFRelease(win);
        res?;
        if after == before {
            return Err(format!("系统没有改变「{title}」的最小化状态"));
        }
        Ok(after)
    }
}

/// 单击侧栏 Agent 图标：切换该应用本体窗口的显示 / 隐藏。
/// 正在前台且还有未最小化的窗口就最小化；否则恢复（含最小化的窗口）并切到前台。
/// 只看进程在不在、窗口在不在，不依赖 CGWindowList 的 on-screen 列表——
/// 最小化后那个列表里就没有它了，但 AXWindows 仍然能找到。
pub fn toggle_agent_window(source: &str) -> Result<Option<bool>, String> {
    if !crate::agents::is_known_source(source) {
        return Err("无效的 Agent 来源".into());
    }
    let Some(pid) = running_agent_pid(source) else {
        return Ok(None);
    };
    let active = frontmost_pid() == Some(pid);
    unsafe {
        let app = AXUIElementCreateApplication(pid);
        if app.is_null() {
            return Ok(None);
        }
        let usable = usable_window_of(app);
        if active {
            if let Some(win) = usable {
                let res = set_attr(win, "AXMinimized", kCFBooleanTrue);
                let after = is_minimized(win);
                CFRelease(win);
                CFRelease(app);
                res?;
                if !after {
                    return Err("系统没有收起这个窗口".into());
                }
                return Ok(Some(false));
            }
        }
        let win = usable.or_else(|| first_window_any(app));
        let Some(win) = win else {
            CFRelease(app);
            return Ok(None);
        };
        let unminimized = set_attr(win, "AXMinimized", kCFBooleanFalse);
        let still_minimized = is_minimized(win);
        if let Err(err) = unminimized {
            CFRelease(win);
            CFRelease(app);
            return Err(err);
        }
        if still_minimized {
            CFRelease(win);
            CFRelease(app);
            return Err("系统没有恢复这个窗口".into());
        }
        let raised = do_action(win, "AXRaise");
        CFRelease(win);
        CFRelease(app);
        raised?;
        if !activate_pid_and_wait(pid, 400) {
            return Err(format!("系统拒绝把焦点给「{source}」"));
        }
        Ok(Some(true))
    }
}

pub fn close_window_by_id(id: &str) -> Result<(), String> {
    let (pid, title) = parse_window_id(id)?;
    unsafe {
        let win = ax_window_by_title(pid, &title)
            .ok_or_else(|| format!("没找到「{title}」这扇窗口（可能已经关了）"))?;
        let res = close_window(win);
        CFRelease(win);
        res
    }
}

/// 在主线程以一个 NSWindow frame 同时提交新原点和尺寸。
///
/// # Safety
///
/// `ns` 必须是有效的 NSWindow 指针，且只在主线程调用。
pub unsafe fn place_strip(ns: *mut c_void, r: &crate::core::Rect) {
    #[allow(clashing_extern_declarations)]
    extern "C" {
        #[link_name = "objc_msgSend"]
        fn set_window_frame(obj: *mut c_void, selector: *mut c_void, rect: CGRect, display: i8);
    }
    unsafe {
        let screen = CGDisplayBounds(CGMainDisplayID());
        let rect = CGRect {
            origin: CGPoint {
                x: r.x,
                y: screen.size.height - r.bottom(),
            },
            size: CGSize {
                width: r.w,
                height: r.h,
            },
        };
        set_window_frame(ns, sel(c"setFrame:display:"), rect, 1);
    }
}

// Read installed application icons on the AppKit thread, using the same
// NSWorkspace as the foreground application lookup. No shell or remote URLs.
unsafe fn mac_app_path(ws: *mut c_void, name: &str) -> *mut c_void {
    #[allow(clashing_extern_declarations)]
    extern "C" {
        #[link_name = "objc_msgSend"]
        fn object_arg(obj: *mut c_void, cmd: *mut c_void, arg: *mut c_void) -> *mut c_void;
    }
    let Ok(cname) = std::ffi::CString::new(name) else {
        return std::ptr::null_mut();
    };
    let app = object_arg(
        objc_getClass(c"NSString".as_ptr()),
        sel(c"stringWithUTF8String:"),
        cname.as_ptr() as *mut c_void,
    );
    object_arg(ws, sel(c"fullPathForApplication:"), app)
}

/// 已安装的 Agent 应用（按目录顺序返回）。
pub fn installed_agent_keys() -> Vec<&'static str> {
    let _pool = autorelease_pool();
    let mut out = Vec::new();
    unsafe {
        let ws = msg_ptr(
            objc_getClass(c"NSWorkspace".as_ptr()),
            sel(c"sharedWorkspace"),
        );
        for app in crate::agents::AGENT_APPS {
            if app
                .mac_names
                .iter()
                .any(|name| !mac_app_path(ws, name).is_null())
            {
                out.push(app.id);
            }
        }
    }
    out
}

/// 正在运行的 Agent 应用（进程在，不要求有窗口）。
/// 用 NSWorkspace.runningApplications 而不是 CGWindowList：最小化的窗口不在
/// on-screen 窗口列表里，那个列表会把「已隐藏但还开着」的 Agent 当成没运行。
fn running_agent_apps() -> Vec<(&'static str, i32)> {
    let _pool = autorelease_pool();
    let mut out: Vec<(&'static str, i32)> = Vec::new();
    unsafe {
        let cls = objc_getClass(c"NSWorkspace".as_ptr());
        if cls.is_null() {
            return out;
        }
        let ws = msg_ptr(cls, sel(c"sharedWorkspace"));
        if ws.is_null() {
            return out;
        }
        let apps = msg_ptr(ws, sel(c"runningApplications"));
        if apps.is_null() {
            return out;
        }
        let n = msg_u64(apps, sel(c"count"));
        for i in 0..n {
            let app = msg_ptr_u32(apps, sel(c"objectAtIndex:"), i as u32);
            if app.is_null() {
                continue;
            }
            let name = msg_ptr(app, sel(c"localizedName"));
            if name.is_null() {
                continue;
            }
            let Some(name) = cfstring_to_string(name as *const c_void) else {
                continue;
            };
            let name = name.to_lowercase();
            let Some(meta) = crate::agents::AGENT_APPS
                .iter()
                .find(|a| a.mac_names.iter().any(|mac| mac.to_lowercase() == name))
            else {
                continue;
            };
            let pid = msg_i32(app, sel(c"processIdentifier"));
            if pid > 0 && !out.iter().any(|(id, _)| *id == meta.id) {
                out.push((meta.id, pid));
            }
        }
    }
    out
}

pub fn running_agent_keys() -> Vec<&'static str> {
    running_agent_apps().into_iter().map(|(id, _)| id).collect()
}

/// DSH CLI 的进程名通常是 node，按命令行里的包路径找；也兼容名为 dsh 的包装进程。
pub fn dsh_cli_running() -> Option<bool> {
    let patterns: [&[&str]; 2] = [&["-f", "@deepseek-ai/dsh"], &["-x", "dsh"]];
    let mut probed = false;
    for args in patterns {
        match Command::new("/usr/bin/pgrep").args(args).output() {
            Ok(out) => {
                probed = true;
                if out.status.success() {
                    return Some(true);
                }
            }
            Err(_) => return None,
        }
    }
    probed.then_some(false)
}

fn running_agent_pid(source: &str) -> Option<i32> {
    running_agent_apps()
        .into_iter()
        .find(|(id, _)| *id == source)
        .map(|(_, pid)| pid)
}

pub fn agent_icons() -> std::collections::BTreeMap<String, String> {
    use base64::{engine::general_purpose::STANDARD, Engine};
    #[allow(clashing_extern_declarations)]
    extern "C" {
        #[link_name = "objc_msgSend"]
        fn object_arg(obj: *mut c_void, cmd: *mut c_void, arg: *mut c_void) -> *mut c_void;
        #[link_name = "objc_msgSend"]
        fn png_data(
            obj: *mut c_void,
            cmd: *mut c_void,
            kind: usize,
            opts: *mut c_void,
        ) -> *mut c_void;
    }
    let _pool = autorelease_pool();
    let mut out = std::collections::BTreeMap::new();
    unsafe {
        let ws = msg_ptr(
            objc_getClass(c"NSWorkspace".as_ptr()),
            sel(c"sharedWorkspace"),
        );
        for app in crate::agents::AGENT_APPS {
            let key = app.id;
            let path = app
                .mac_names
                .iter()
                .map(|name| mac_app_path(ws, name))
                .find(|p| !p.is_null());
            let Some(path) = path else { continue };
            out.entry(key.into()).or_insert_with(String::new);
            let icon = object_arg(ws, sel(c"iconForFile:"), path);
            let tiff = msg_ptr(icon, sel(c"TIFFRepresentation"));
            if tiff.is_null() {
                continue;
            }
            let bitmap = object_arg(
                objc_getClass(c"NSBitmapImageRep".as_ptr()),
                sel(c"imageRepWithData:"),
                tiff,
            );
            let opts = msg_ptr(objc_getClass(c"NSDictionary".as_ptr()), sel(c"dictionary"));
            let data = png_data(bitmap, sel(c"representationUsingType:properties:"), 4, opts);
            let len = msg_u64(data, sel(c"length")) as usize;
            let bytes = msg_ptr(data, sel(c"bytes")) as *const u8;
            if !bytes.is_null() && len > 0 {
                out.insert(
                    key.into(),
                    format!(
                        "data:image/png;base64,{}",
                        STANDARD.encode(std::slice::from_raw_parts(bytes, len))
                    ),
                );
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 键码表覆盖全部键盘与编辑动作() {
        // 这些动作必须能落到键码上，否则就是「按钮点了没反应」
        for id in [
            "switch",
            "prevWin",
            "desktop",
            "quitApp",
            "lock",
            "logout",
            "screenshot",
            "record",
            "brightUp",
            "brightDown",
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

    #[test]
    fn 不支持的动作必须明确拒绝() {
        for id in UNSUPPORTED {
            let err = run(id, None).unwrap_err();
            assert!(err.contains("不支持"), "{id} 应明确拒绝，实际：{err}");
        }
    }

    #[test]
    fn 权限判断不崩溃() {
        let p = permission();
        assert!(p.granted || !p.hint.is_empty(), "没权限必须给出提示");
    }

    #[test]
    fn 长文本按上限分片且不劈开代理对() {
        // 15 个 ASCII 让 emoji 的高代理正好落在第一片的末位（end=16），
        // 不把片尾退回一格就会劈开代理对，String::from_utf16 会直接失败
        let text = "a".repeat(15) + "😀" + &"b".repeat(40);
        let units: Vec<u16> = text.encode_utf16().collect();
        let chunks = text_chunks(&units);
        assert!(chunks
            .iter()
            .all(|c| !c.is_empty() && c.len() <= TEXT_CHUNK));
        assert_eq!(chunks[0].len(), 15, "高代理不能落在片尾");
        let joined: Vec<u16> = chunks.iter().flat_map(|c| c.iter().copied()).collect();
        assert_eq!(joined, units, "分片后拼回来必须和原文一致");
        for c in &chunks {
            assert!(String::from_utf16(c).is_ok(), "分片不能把代理对劈成两半");
        }
    }

    #[test]
    fn 空文本不产生分片() {
        assert!(text_chunks(&[]).is_empty());
        assert_eq!(text_chunks(&[b'x' as u16]).len(), 1);
    }
}
