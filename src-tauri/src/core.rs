//! 纯逻辑：贴边条的几何、动作目录、配置模型与校验。
//!
//! 这一层不碰任何平台 API，可以完全用单元测试钉死。行为基线是：条贴屏幕右侧、铺满可用高度、
//! 宽度按列吸附；窗口最大化时填满条左边的区域。
//! 所有几何都在这里算，前端只按结果画。

use serde::{Deserialize, Serialize};

/// 标准档的单列宽（电脑模式，逻辑像素）。其余档位见 `Size::unit`。
pub const UNIT_PC: f64 = 48.0;
/// 标准档的单列宽（触摸模式）。
pub const UNIT_TOUCH: f64 = 64.0;
/// 列数范围。
pub const COLS_MIN: u32 = 1;
pub const COLS_MAX: u32 = 5;
/// 「更多」面板尺寸与离条的间隙。
pub const MORE_W: f64 = 300.0;
pub const MORE_MAX_H: f64 = 440.0;
pub const MORE_GAP: f64 = 8.0;
/// 悬停提示的宽度范围与离条的间隙。宽度由前端按内容量出来（短提示「最大」不该撑成 300 宽），
/// 这里只定上下限；提示画不下条，必须单独开一个窗口放在条左边。
pub const TIP_MIN_W: f64 = 56.0;
pub const TIP_MAX_W: f64 = 260.0;
pub const TIP_GAP: f64 = 8.0;
/// 悬停提示高度上限。提示内容最长是「名称 24 字 + 参数前 20 字」，`TIP_MAX_W` 宽下 3 行就到不了这个值；
/// 它只是兜底，超过就按窗口高度裁掉（提示窗口不接收鼠标事件，做不了滚动）。
pub const TIP_MAX_H: f64 = 220.0;
/// 被收窄的窗口至少留这么宽，免得被压成一条缝。
pub const MIN_WIN_W: f64 = 280.0;
/// 条与「更多」里的项目总数上限。
pub const MAX_BUTTONS: usize = 64;
/// 自定义名称长度上限（字符）。
pub const LABEL_MAX: usize = 24;
/// 参数长度上限。
pub const ARG_MAX: usize = 512;
pub const CONFIG_VERSION: u32 = 2;
/// 默认条的版本。1 = 最初的 19 项；2 = 21 项；3 = 精简到 8 个常用项。
/// 老配置缺这个字段时按 1 读入，读入后整理一次（见 `upgrade_legacy_defaults`），
/// 下次保存才把 3 写回磁盘；不升 `version`，因为这是向后兼容的加法。
pub const DEFAULTS_REV: u32 = 3;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    Pc,
    Touch,
}

/// 按键大小档位。只改单列宽（= 每个按钮格子的边长），列数吸附与条宽都跟着它走，
/// 所以档位一变条就整体重排，不需要另存一份宽度。
///
/// 档位是给普通人用的几个预设，不是连续缩放：多一个自由度就多一种「调坏了」的状态。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Size {
    Sm,
    #[default]
    Md,
    Lg,
    Xl,
}

impl Size {
    /// 单列宽（逻辑像素）。触摸模式整体大一号，因为手指比鼠标指针粗。
    pub fn unit(self, mode: Mode) -> f64 {
        match (mode, self) {
            (Mode::Pc, Size::Sm) => 40.0,
            (Mode::Pc, Size::Md) => UNIT_PC,
            (Mode::Pc, Size::Lg) => 56.0,
            (Mode::Pc, Size::Xl) => 64.0,
            (Mode::Touch, Size::Sm) => 56.0,
            (Mode::Touch, Size::Md) => UNIT_TOUCH,
            (Mode::Touch, Size::Lg) => 72.0,
            (Mode::Touch, Size::Xl) => 80.0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Theme {
    Auto,
    Light,
    Dark,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

impl Rect {
    pub fn new(x: f64, y: f64, w: f64, h: f64) -> Self {
        Self { x, y, w, h }
    }
    pub fn right(&self) -> f64 {
        self.x + self.w
    }
    pub fn bottom(&self) -> f64 {
        self.y + self.h
    }
    pub fn intersects(&self, other: &Rect) -> bool {
        self.x < other.right()
            && self.right() > other.x
            && self.y < other.bottom()
            && self.bottom() > other.y
    }
}

// ---------------------------------------------------------------- 条的几何

pub fn clamp_cols(cols: u32) -> u32 {
    cols.clamp(COLS_MIN, COLS_MAX)
}

/// 条宽 = 列数 × 单列宽。
pub fn strip_width(cols: u32, mode: Mode, size: Size) -> f64 {
    clamp_cols(cols) as f64 * size.unit(mode)
}

/// 以两个端点取整，避免分数缩放下宽度和左边界独立取整产生一像素缝隙。
pub fn strip_pixels(r: &Rect, scale: f64) -> (i32, i32, i32, i32) {
    let px = |n: f64| (n * scale).round() as i32;
    (px(r.x), px(r.y), px(r.right()), px(r.bottom()))
}

/// 条的矩形：贴工作区右边缘、铺满工作区高度。
/// `work` 是系统给的可用区域（Windows 已扣任务栏，macOS 整屏）。
pub fn preview_rect(work: &Rect, width: f64, mode: Mode, size: Size) -> Rect {
    let width = width.clamp(
        strip_width(1, mode, size),
        strip_width(COLS_MAX, mode, size),
    );
    let w = width.min(work.w.max(0.0));
    Rect::new(work.right() - w, work.y, w, work.h)
}

#[test]
fn preview_keeps_right_edge() {
    let work = Rect::new(11.0, 20.0, 900.0, 640.0);
    for width in [0.0, 48.0, 85.5, 159.0, 500.0] {
        let r = preview_rect(&work, width, Mode::Pc, Size::Md);
        assert_eq!(r.right(), work.right());
        assert_eq!(r.w, width.clamp(48.0, 240.0));
    }
}

pub fn strip_rect(work: &Rect, cols: u32, mode: Mode, size: Size) -> Rect {
    let w = strip_width(cols, mode, size).min(work.w.max(0.0));
    Rect::new(work.right() - w, work.y, w, work.h)
}

/// 按内容高度收紧条并在可用区域里上下居中；内容超过屏幕时仍铺满并滚动。
///
/// `content_h` 由前端按真实内容量出来（行数 × 格子高度 + 内边距 + 分隔线 + 底栏）。
/// 最终矩形仍只在这里算：宽度固定为列宽，纵向位置只由「居中」这一条规则决定。
pub fn strip_fit(base: &Rect, content_h: f64) -> Rect {
    if !content_h.is_finite() || content_h <= 0.0 {
        return *base;
    }
    let h = content_h.clamp(1.0, base.h.max(1.0));
    let y = base.y + (base.h - h) / 2.0;
    Rect::new(base.x, y, base.w, h)
}

/// 把「已经扣掉我们自己的 AppBar」的工作区还原成登记前的可用区域。
///
/// Windows 登记 AppBar 后系统会把工作区缩小条宽；布局必须按缩之前的工作区算，
/// 否则每轮重排都把条再往左推一个条宽（启动后一秒一步、拖动宽度后同样会漂）。
/// `own_width` 是自己已经占掉的那条宽度；没登记时传 0。
pub fn unreserved_work(work: &Rect, own_width: f64) -> Rect {
    if !own_width.is_finite() || own_width <= 0.0 {
        return *work;
    }
    Rect::new(work.x, work.y, work.w + own_width, work.h)
}

/// 拖拽宽度吸附到最近的整列。非有限数回到最小列数。
pub fn snap_cols(width: f64, mode: Mode, size: Size) -> u32 {
    if !width.is_finite() {
        return COLS_MIN;
    }
    let n = (width / size.unit(mode)).round().max(0.0);
    clamp_cols(n as u32)
}

/// 其他窗口能用的剩余区域：工作区里条左边的部分。
pub fn free_area(work: &Rect, strip: &Rect) -> Rect {
    Rect::new(work.x, work.y, (strip.x - work.x).max(0.0), work.h)
}

/// macOS 用：窗口越过条时收窄到条左侧；没越过就原样返回。
/// 只动宽度（和必要时的 x），不动高度。收窄后不会窄过 `MIN_WIN_W`。
pub fn narrow_to_free(win: &Rect, free: &Rect) -> Rect {
    if win.right() <= free.right() + 0.5 {
        return *win;
    }
    let w = free.right() - win.x;
    if w >= MIN_WIN_W {
        return Rect::new(win.x, win.y, w, win.h);
    }
    let w = MIN_WIN_W.min(free.w);
    let x = (free.right() - w).max(free.x);
    Rect::new(x, win.y, w, win.h)
}

/// 窗口是否在这块显示器上：以窗口中心点为准。
/// 收窄只对主屏上的窗口做；副屏、或主屏左边的窗口不动，否则会把别人的窗口拽过来压窄。
pub fn on_display(win: &Rect, display: &Rect) -> bool {
    let cx = win.x + win.w / 2.0;
    let cy = win.y + win.h / 2.0;
    cx >= display.x && cx < display.right() && cy >= display.y && cy < display.bottom()
}

/// 最大化目标：系统可用区域（已扣菜单栏与程序坞）里，条左边的全部空间。
/// `strip_x` 是条左边缘；不是有限数（还没登记条）就原样返回整个可用区域。
pub fn fill_free(visible: &Rect, strip_x: f64) -> Rect {
    if !strip_x.is_finite() {
        return *visible;
    }
    let right = visible.right().min(strip_x);
    let w = (right - visible.x).max(MIN_WIN_W.min(visible.w));
    Rect::new(visible.x, visible.y, w, visible.h)
}

/// 「更多」面板：贴在条的左侧、底部对齐，整体夹在工作区内。
pub fn more_rect(work: &Rect, strip: &Rect) -> Rect {
    let h = MORE_MAX_H.min((work.h - 2.0 * MORE_GAP).max(0.0));
    let w = MORE_W.min((strip.x - work.x - MORE_GAP).max(0.0));
    let x = (strip.x - MORE_GAP - w).max(work.x);
    let y = work.bottom() - MORE_GAP - h;
    Rect::new(x, y, w, h)
}

/// 收起后原生窗口也缩窄，避免透明区域挡住下层应用的鼠标事件。
pub fn dock_bounds(strip: Rect, mode: Mode, collapsed: bool) -> Rect {
    if !collapsed {
        return strip;
    }
    let width = strip.w.min(if mode == Mode::Touch { 12.0 } else { 4.0 });
    Rect::new(strip.right() - width, strip.y, width, strip.h)
}

pub fn settings_rect(work: &Rect, strip: &Rect) -> Rect {
    let free = (strip.x - work.x).max(0.0);
    let width = if free >= 320.0 {
        free.min(360.0)
    } else {
        work.w.min(360.0)
    };
    let gap = 8.0_f64.min(work.h / 4.0);
    Rect::new(
        (strip.x - width).max(work.x),
        work.y + gap,
        width,
        work.h - 2.0 * gap,
    )
}

/// Agents 会话面板：贴条左侧、与工作区等高。
/// 宽度以 320 为准（一行放得下标题、状态与时长），空间不够时先压窄，再夹进工作区。
pub const AGENTS_W: f64 = 320.0;
pub const AGENTS_GAP: f64 = 8.0;
/// 面板至少要有这么宽才放得下一条会话；再窄就不开，直接沿用只读数据。
pub const AGENTS_MIN_W: f64 = 260.0;

pub fn agents_rect(work: &Rect, strip: &Rect, offset: f64) -> Rect {
    let available = (strip.x - work.x - AGENTS_GAP).max(0.0);
    let w = AGENTS_W.min(available).max(AGENTS_MIN_W.min(available));
    let x = (strip.x - AGENTS_GAP - w).max(work.x);
    let h = 344.0_f64.min(work.h.max(0.0));
    // offset 是相对条窗口顶部的距离（条按内容居中后 strip.y ≠ work.y），
    // 面板纵向要跟着被点的来源图标走，再整体夹进工作区。
    let y = (strip.y + offset).clamp(work.y, (work.bottom() - h).max(work.y));
    Rect::new(x, y, w, h)
}

/// 提示条尺寸。失败提示显示在条左下角。
pub const TOAST_W: f64 = 300.0;
pub const TOAST_H: f64 = 44.0;

/// 提示条：贴在条左侧、底部对齐，整体夹在工作区内。
pub fn toast_rect(work: &Rect, strip: &Rect) -> Rect {
    let x = (strip.x - MORE_GAP - TOAST_W).max(work.x);
    let y = (work.bottom() - MORE_GAP - TOAST_H).max(work.y);
    Rect::new(x, y, TOAST_W, TOAST_H)
}

/// 悬停提示：条左侧，纵向按被悬停按钮的中心对齐，并夹在工作区内。
/// `offset_y` 是按钮中心相对条顶部的距离；`width` / `height` 是前端按提示内容量出来的尺寸
/// （宽度先夹进 `TIP_MIN_W`–`TIP_MAX_W`，短提示才不会被撑成一条长条）。
pub fn tip_rect(work: &Rect, strip: &Rect, offset_y: f64, width: f64, height: f64) -> Rect {
    let w = if width.is_finite() {
        width.clamp(TIP_MIN_W, TIP_MAX_W)
    } else {
        TIP_MAX_W
    };
    let h = height.clamp(24.0, TIP_MAX_H);
    let x = (strip.x - TIP_GAP - w).max(work.x);
    let cy = strip.y + offset_y;
    let y = (cy - h / 2.0).clamp(work.y, (work.bottom() - h).max(work.y));
    Rect::new(x, y, w, h)
}

/// 从条的左边缘反推条矩形。平台层只记得 x（不变量：几何由 core 算），
/// 收窄窗口时用得到。
pub fn strip_rect_at(work: &Rect, x: f64) -> Rect {
    Rect::new(x, work.y, (work.right() - x).max(0.0), work.h)
}

// ---------------------------------------------------------------- 动作目录

pub struct Action {
    pub id: &'static str,
    pub label: &'static str,
    pub category: &'static str,
}

macro_rules! actions {
    ($($cat:literal => [$(($id:literal, $label:literal)),* $(,)?]),* $(,)?) => {
        pub const ACTIONS: &[Action] = &[
            $($(Action { id: $id, label: $label, category: $cat }),*),*
        ];
    };
}

actions! {
    "窗口" => [
        ("maximize", "最大"), ("restore", "还原"), ("minimize", "最小"), ("close", "关闭"),
        ("switch", "切换"), ("prevWin", "上一个"), ("desktop", "桌面"), ("taskmgr", "任务管理"),
        ("leftHalf", "左半"), ("rightHalf", "右半"), ("topHalf", "上半"), ("bottomHalf", "下半"),
        ("topLeft", "左上"), ("topRight", "右上"), ("bottomLeft", "左下"), ("bottomRight", "右下"),
    ],
    "系统" => [
        ("quitApp", "退出应用"), ("lock", "锁屏"), ("logout", "注销"), ("restart", "重启"), ("shutdown", "关机"),
        ("settings", "设置"), ("control", "控制面板"), ("screenshot", "截图"), ("record", "录屏"),
    ],
    "声音亮度" => [
        ("volUp", "音量+"), ("volDown", "音量-"), ("mute", "静音"),
        ("brightUp", "亮度+"), ("brightDown", "亮度-"),
    ],
    "媒体" => [
        ("play", "播放"), ("next", "下首"), ("prev", "上首"),
        ("forward", "快进"), ("rewind", "快退"),
    ],
    "编辑" => [
        ("copy", "复制"), ("paste", "粘贴"), ("cut", "剪切"), ("undo", "撤销"), ("redo", "重做"),
        ("selectAll", "全选"), ("save", "保存"), ("find", "查找"), ("print", "打印"),
    ],
    "浏览" => [
        ("back", "后退"), ("forward2", "前进"), ("refresh", "刷新"), ("newTab", "新标签"),
        ("closeTab", "关标签"), ("prevTab", "上标签"), ("nextTab", "下标签"), ("address", "地址栏"),
    ],
    "键盘" => [
        ("esc", "Esc"), ("enter", "回车"), ("tab", "Tab"), ("backspace", "退格"), ("delete", "删除"),
        ("space", "空格"), ("up", "上"), ("down", "下"), ("left", "左"), ("right", "右"),
        ("home", "Home"), ("end", "End"), ("pgUp", "PgUp"), ("pgDn", "PgDn"),
        ("f5", "F5"), ("f11", "F11"), ("win", "Win"), ("ctrl", "Ctrl"), ("alt", "Alt"), ("shift", "Shift"),
    ],
    "鼠标" => [
        ("click", "左键"), ("rclick", "右键"), ("mclick", "中键"), ("dblclick", "双击"),
        ("scrollUp", "滚上"), ("scrollDown", "滚下"),
    ],
    "自定义" => [
        ("runApp", "启动应用"), ("openUrl", "打开网址"), ("runScript", "运行脚本"),
        ("typeText", "输入文本"), ("hotkey", "快捷键"),
    ],
}

pub fn action(id: &str) -> Option<&'static Action> {
    ACTIONS.iter().find(|a| a.id == id)
}

pub fn categories() -> Vec<&'static str> {
    let mut out: Vec<&'static str> = Vec::new();
    for a in ACTIONS {
        if !out.contains(&a.category) {
            out.push(a.category);
        }
    }
    out
}

/// 需要参数的自定义动作。`hotkey` 的参数是组合键，如 `Ctrl+Shift+T`。
pub const CUSTOM_ACTIONS: &[&str] = &["runApp", "openUrl", "runScript", "typeText", "hotkey"];

/// 直接通过辅助功能摆弄窗口、不注入按键的动作。
/// 这些动作不依赖系统焦点：焦点还不回去也能靠 focused_window() 的回退找到目标窗口，
/// 所以执行前不需要死等焦点归还。注入按键的动作（switch / copy / hotkey 等）不在此列，
/// 焦点没还回去就必须取消，否则按键会打到条自己身上。
pub const WINDOW_ACTIONS: &[&str] = &[
    "maximize",
    "restore",
    "minimize",
    "close",
    "leftHalf",
    "rightHalf",
    "topHalf",
    "bottomHalf",
    "topLeft",
    "topRight",
    "bottomLeft",
    "bottomRight",
];

pub fn is_window_action(id: &str) -> bool {
    WINDOW_ACTIONS.contains(&id)
}

// ---------------------------------------------------------------- 组合键

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Hotkey {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    /// macOS 的 ⌘ / Windows 的 Win。
    pub meta: bool,
    pub key: String,
}

fn modifier_of(tok: &str) -> Option<u8> {
    match tok.to_lowercase().as_str() {
        "ctrl" | "control" => Some(0),
        "alt" | "option" | "opt" => Some(1),
        "shift" => Some(2),
        "cmd" | "command" | "meta" | "win" | "super" | "⌘" => Some(3),
        _ => None,
    }
}

/// 解析 `Ctrl+Shift+T` 这类组合键：修饰键不重复，且恰好一个主键。
/// 主键是加号本身时写成 `Plus`。
pub fn parse_hotkey(s: &str) -> Result<Hotkey, String> {
    let s = s.trim();
    if s.is_empty() {
        return Err("快捷键不能为空".to_string());
    }
    let mut hk = Hotkey::default();
    let mut key: Option<String> = None;
    for raw in s.split('+') {
        let t = raw.trim();
        if t.is_empty() {
            return Err(format!("快捷键格式不对：{s}（加号键请写 Plus）"));
        }
        match modifier_of(t) {
            Some(m) => {
                let slot = match m {
                    0 => &mut hk.ctrl,
                    1 => &mut hk.alt,
                    2 => &mut hk.shift,
                    _ => &mut hk.meta,
                };
                if *slot {
                    return Err(format!("修饰键重复：{t}"));
                }
                *slot = true;
            }
            None => {
                if key.is_some() {
                    return Err(format!("只能有一个主键：{s}"));
                }
                if t.chars().count() > 16 {
                    return Err(format!("主键名过长：{t}"));
                }
                key = Some(t.to_string());
            }
        }
    }
    match key {
        Some(k) => {
            if normalize_key(&k).is_none() {
                return Err(format!("不认识的按键：{k}"));
            }
            hk.key = k;
            Ok(hk)
        }
        None => Err(format!("缺少主键：{s}")),
    }
}

/// 把用户写的主键名归一成平台层认识的规范名；认不出返回 None。
/// 规范名：单个小写字母 / 数字 / 标点，或 `esc enter tab backspace delete space up down left right
/// home end pgup pgdn f1..f12`。`plus` 与 `+` 都落在 `=` 键上（不带 Shift）。
pub fn normalize_key(key: &str) -> Option<String> {
    let k = key.trim();
    let lower = k.to_lowercase();
    let named = match lower.as_str() {
        "esc" | "escape" => "esc",
        "enter" | "return" | "回车" => "enter",
        "tab" => "tab",
        "backspace" | "退格" => "backspace",
        "delete" | "del" | "forwarddelete" => "delete",
        "space" | "spacebar" | "空格" => "space",
        "up" | "arrowup" | "↑" => "up",
        "down" | "arrowdown" | "↓" => "down",
        "left" | "arrowleft" | "←" => "left",
        "right" | "arrowright" | "→" => "right",
        "home" => "home",
        "end" => "end",
        "pgup" | "pageup" => "pgup",
        "pgdn" | "pagedown" => "pgdn",
        "plus" => "+",
        _ => "",
    };
    if !named.is_empty() {
        return Some(named.to_string());
    }
    if let Some(n) = lower.strip_prefix('f') {
        if let Ok(n) = n.parse::<u8>() {
            if (1..=12).contains(&n) {
                return Some(format!("f{n}"));
            }
        }
    }
    let mut it = lower.chars();
    match (it.next(), it.next()) {
        (Some(c), None) if c.is_ascii_alphanumeric() || "-=[];',./\\`+".contains(c) => {
            Some(c.to_string())
        }
        _ => None,
    }
}

// ---------------------------------------------------------------- 按钮与配置

/// 一个按钮：动作 id，加可选参数与自定义名称。
///
/// 只有「自定义」类动作需要参数，其余动作带参数会被判非法。
/// 自定义动作可以出现多次（参数不同即不同按钮）。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Button {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub arg: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
}

impl Button {
    pub fn new(id: &str) -> Self {
        Self {
            id: id.to_string(),
            arg: None,
            label: None,
        }
    }
    pub fn with_arg(id: &str, arg: &str) -> Self {
        Self {
            id: id.to_string(),
            arg: Some(arg.to_string()),
            label: None,
        }
    }
}

/// 配置 v2。`buttons` 是条上的按钮（有序）；`extras` 是不在条上、只在「更多」里的自定义项。
/// 「更多」里的内置动作不存，由目录减去 `buttons` 得到（见 `more_items`）。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Config {
    pub version: u32,
    pub theme: Theme,
    pub mode: Mode,
    pub motion: bool,
    #[serde(default)]
    pub auto_hide: bool,
    #[serde(default)]
    pub hide_logo: bool,
    /// Windows 上接管独立 Agent 窗口：隐藏这些窗口的任务栏按钮。
    /// 默认关闭（保留 Alt+Tab）；打开后任务栏按钮和 Alt+Tab 条目会一起消失。
    #[serde(default)]
    pub takeover_taskbar: bool,
    /// 侧栏默认只显示正在运行的 Agent；打开后把本机已安装的 Agent 也列出来。
    #[serde(default)]
    pub show_installed_agents: bool,
    /// 未指定时沿用模式默认值。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub show_names: Option<bool>,
    /// 按键大小档位。老配置没有这个字段，读入时按标准档补齐（不升 version：
    /// 缺字段是向后兼容的加法，升版本只会让老文件被判成「版本不对」）。
    #[serde(default)]
    pub size: Size,
    /// 默认条版本：老配置没有这个字段，读成 1，读入时按新默认整理一次。
    /// 用字段而不是升 `version`：升版本会让老文件被判成「版本不对」。
    #[serde(default = "legacy_defaults_rev")]
    pub defaults_rev: u32,
    pub cols: u32,
    pub buttons: Vec<Button>,
    #[serde(default)]
    pub extras: Vec<Button>,
}

/// 老配置（没有 `defaults_rev` 字段）按 1 读，表示还没按新默认整理过。
fn legacy_defaults_rev() -> u32 {
    1
}

impl Config {
    /// 单列宽（= 按钮格子边长），几何的唯一来源。
    pub fn unit(&self) -> f64 {
        self.size.unit(self.mode)
    }
}

/// 默认放进条里的常用项（精简到 8 个）。顺序就是单列时从上到下的顺序：
/// 先窗口控制（退出 / 最小 / 最大 / 关闭），再最常用的编辑与系统动作。
pub const DEFAULT_PINNED: &[&str] = &[
    "quitApp",
    "minimize",
    "maximize",
    "close",
    "copy",
    "paste",
    "screenshot",
    "lock",
];

/// 最初的 19 项默认条（`defaults_rev = 1`）。只用来识别「用户还没动过默认条」。
const LEGACY_DEFAULT_PINNED_V1: &[&str] = &[
    "maximize",
    "leftHalf",
    "rightHalf",
    "minimize",
    "close",
    "esc",
    "home",
    "end",
    "pgUp",
    "pgDn",
    "enter",
    "copy",
    "paste",
    "undo",
    "volUp",
    "volDown",
    "mute",
    "screenshot",
    "lock",
];

/// 第二版 21 项默认条（`defaults_rev = 2`）。同样只用于识别未改动过的默认条。
const LEGACY_DEFAULT_PINNED_V2: &[&str] = &[
    "quitApp",
    "minimize",
    "maximize",
    "close",
    "leftHalf",
    "rightHalf",
    "esc",
    "home",
    "end",
    "pgUp",
    "pgDn",
    "enter",
    "selectAll",
    "copy",
    "paste",
    "undo",
    "volUp",
    "volDown",
    "mute",
    "screenshot",
    "lock",
];

impl Default for Config {
    fn default() -> Self {
        Self {
            version: CONFIG_VERSION,
            theme: Theme::Auto,
            mode: Mode::Pc,
            motion: true,
            auto_hide: false,
            hide_logo: false,
            takeover_taskbar: false,
            show_installed_agents: false,
            show_names: None,
            size: Size::Md,
            defaults_rev: DEFAULTS_REV,
            cols: 1,
            buttons: DEFAULT_PINNED.iter().map(|id| Button::new(id)).collect(),
            extras: Vec::new(),
        }
    }
}

/// 把老默认条升级成新的 8 项默认条。
///
/// 只有当条的开头仍然是某一版旧默认顺序、且这些项都没改过名字 / 参数时才动手：
/// 用户自己排过序的条不是「默认」，不能借升级之名替他重排。
/// 旧默认后面追加的按钮原样保留；如果追加的正好是新默认里已经有的内置动作，去掉重复的那个。
/// 返回是否真的换了顺序。
pub fn upgrade_legacy_defaults(cfg: &mut Config) -> bool {
    if cfg.defaults_rev >= DEFAULTS_REV {
        return false;
    }
    // 不管这次能不能整理，都记成「已经按新默认看过一遍」：这是配置层级的一次性决定，
    // 不是可以反复重试的迁移（用户之后腾出位置也不该突然被重排）。
    cfg.defaults_rev = DEFAULTS_REV;
    let matches = |prefix: &[&str]| {
        cfg.buttons.len() >= prefix.len()
            && cfg
                .buttons
                .iter()
                .take(prefix.len())
                .zip(prefix)
                .all(|(b, id)| b.id == *id && b.arg.is_none() && b.label.is_none())
    };
    // 旧版默认条按新到旧识别：21 项默认先试，再试最初的 19 项。
    let legacy = if matches(LEGACY_DEFAULT_PINNED_V2) {
        LEGACY_DEFAULT_PINNED_V2
    } else if matches(LEGACY_DEFAULT_PINNED_V1) {
        LEGACY_DEFAULT_PINNED_V1
    } else {
        return false;
    };
    let n = legacy.len();
    let tail = cfg.buttons.split_off(n);
    cfg.buttons = DEFAULT_PINNED.iter().map(|id| Button::new(id)).collect();
    for b in tail {
        // 内置动作在条上只能出现一次；自定义动作（参数不同即不同按钮）原样保留
        if !CUSTOM_ACTIONS.contains(&b.id.as_str()) && DEFAULT_PINNED.contains(&b.id.as_str()) {
            continue;
        }
        cfg.buttons.push(b);
    }
    true
}

/// v1（悬浮球时代）配置迁移：只保留仍然合法的按钮，其余字段取默认值。
pub fn migrate_v1(buttons: Vec<Button>) -> Config {
    let mut cfg = Config::default();
    let kept: Vec<Button> = buttons
        .into_iter()
        .filter(|b| validate_run(&b.id, b.arg.as_deref()).is_ok())
        .collect();
    if !kept.is_empty() {
        cfg.buttons = kept;
    }
    cfg
}

/// 「更多」里显示的项：目录里没放上条的内置动作（自定义类除外），再加 `extras`。
pub fn more_items(cfg: &Config) -> Vec<Button> {
    let mut out: Vec<Button> = ACTIONS
        .iter()
        .filter(|a| !CUSTOM_ACTIONS.contains(&a.id))
        .filter(|a| !cfg.buttons.iter().any(|b| b.id == a.id))
        .map(|a| Button::new(a.id))
        .collect();
    out.extend(cfg.extras.iter().cloned());
    out
}

/// 触摸模式常驻文字标签，电脑模式只在悬停时显示。仅供前端读取的约定值。
pub fn show_names(mode: Mode) -> bool {
    mode == Mode::Touch
}

/// 脚本路径：必须是绝对路径或 `~/` 开头（执行时展开成家目录）。
/// 在保存时就拦住，别等点下去才失败。
pub fn script_path_ok(a: &str) -> bool {
    let a = a.trim();
    a.starts_with("~/") || a.starts_with("~\\") || std::path::Path::new(a).is_absolute()
}

/// 把开头的 `~/` 展开成家目录；其余原样返回。取不到家目录时原样返回（后面会报脚本不存在）。
pub fn expand_home(a: &str) -> String {
    let a = a.trim();
    let rest = a.strip_prefix("~/").or_else(|| a.strip_prefix("~\\"));
    match rest {
        Some(r) => {
            let home = std::env::var("HOME")
                .or_else(|_| std::env::var("USERPROFILE"))
                .unwrap_or_default();
            if home.is_empty() {
                a.to_string()
            } else {
                format!("{}/{}", home.trim_end_matches(['/', '\\']), r)
            }
        }
        None => a.to_string(),
    }
}

/// `--run` 的入参校验：动作必须存在；只有自定义动作能带参数，且参数不能为空、不能超长；
/// `hotkey` 的参数还要能解析成组合键。
pub fn validate_run(id: &str, arg: Option<&str>) -> Result<(), String> {
    if action(id).is_none() {
        return Err(format!("未知动作：{id}"));
    }
    let custom = CUSTOM_ACTIONS.contains(&id);
    match (arg, custom) {
        (None, true) => Err(format!("{id} 需要参数")),
        (Some(_), false) => Err(format!("{id} 不接受参数")),
        (Some(a), true) => {
            if a.trim().is_empty() {
                Err(format!("{id} 的参数不能为空"))
            } else if a.chars().count() > ARG_MAX {
                Err(format!("{id} 的参数超过 {ARG_MAX} 字符"))
            } else if id == "hotkey" {
                parse_hotkey(a).map(|_| ())
            } else if id == "runScript" && !script_path_ok(a) {
                Err("runScript 需要脚本的绝对路径，或以 ~/ 开头的路径".to_string())
            } else {
                Ok(())
            }
        }
        (None, false) => Ok(()),
    }
}

/// 校验配置；返回所有问题，不做部分修复。
pub fn validate(cfg: &Config) -> Vec<String> {
    let mut issues = Vec::new();
    if cfg.version != CONFIG_VERSION {
        issues.push(format!(
            "version 必须是 {}，实际 {}",
            CONFIG_VERSION, cfg.version
        ));
    }
    if cfg.cols < COLS_MIN || cfg.cols > COLS_MAX {
        issues.push(format!(
            "cols 必须在 {COLS_MIN}–{COLS_MAX}，实际 {}",
            cfg.cols
        ));
    }
    let total = cfg.buttons.len() + cfg.extras.len();
    if total > MAX_BUTTONS {
        issues.push(format!(
            "按钮与更多项合计最多 {MAX_BUTTONS} 个，实际 {total}"
        ));
    }
    for e in &cfg.extras {
        if !CUSTOM_ACTIONS.contains(&e.id.as_str()) {
            issues.push(format!("extras 只能放自定义动作：{}", e.id));
        }
    }
    let mut seen: Vec<(&str, Option<&str>)> = Vec::new();
    for b in cfg.buttons.iter().chain(cfg.extras.iter()) {
        if let Err(e) = validate_run(&b.id, b.arg.as_deref()) {
            issues.push(e);
            continue;
        }
        let key = (b.id.as_str(), b.arg.as_deref());
        if seen.contains(&key) {
            issues.push(format!("按钮重复：{}", b.id));
        } else {
            seen.push(key);
        }
        if let Some(l) = &b.label {
            if l.trim().is_empty() {
                issues.push(format!("{} 的名称不能为空白", b.id));
            } else if l.chars().count() > LABEL_MAX {
                issues.push(format!("{} 的名称超过 {LABEL_MAX} 字符", b.id));
            }
        }
    }
    issues
}

#[cfg(test)]
mod tests {
    // 测试先取默认值再按用例改字段，比写一长串结构体字面量更直观。
    #![allow(clippy::field_reassign_with_default)]

    use super::*;

    #[test]
    fn logo_is_visible_in_legacy_configs_and_can_be_hidden() {
        let mut v = serde_json::to_value(Config::default()).unwrap();
        v.as_object_mut().unwrap().remove("hide_logo");
        v.as_object_mut().unwrap().remove("show_installed_agents");
        let mut cfg: Config = serde_json::from_value(v).unwrap();
        assert!(!cfg.hide_logo);
        cfg.hide_logo = true;
        assert!(!cfg.show_installed_agents);
        cfg.show_installed_agents = true;
        let saved = serde_json::to_value(cfg).unwrap();
        let loaded: Config = serde_json::from_value(saved).unwrap();
        assert!(loaded.hide_logo && loaded.show_installed_agents);
    }

    #[test]
    fn takeover_taskbar_defaults_off_and_roundtrips() {
        let mut v = serde_json::to_value(Config::default()).unwrap();
        v.as_object_mut().unwrap().remove("takeover_taskbar");
        let mut cfg: Config = serde_json::from_value(v).unwrap();
        assert!(!cfg.takeover_taskbar, "任务栏接管默认关闭");
        cfg.takeover_taskbar = true;
        assert!(validate(&cfg).is_empty());
        let saved = serde_json::to_value(cfg).unwrap();
        assert_eq!(saved["takeover_taskbar"], serde_json::Value::Bool(true));
        let loaded: Config = serde_json::from_value(saved).unwrap();
        assert!(loaded.takeover_taskbar);
    }

    #[test]
    fn legacy_taskbar_field_cannot_enable_takeover() {
        let mut v = serde_json::to_value(Config::default()).unwrap();
        v.as_object_mut()
            .unwrap()
            .insert("manage_agent_windows".into(), serde_json::Value::Bool(true));
        let cfg: Config = serde_json::from_value(v).unwrap();
        assert!(
            !cfg.takeover_taskbar,
            "旧字段不能在新版本里重新打开任务栏接管"
        );
        let saved = serde_json::to_value(cfg).unwrap();
        assert!(!saved
            .as_object()
            .unwrap()
            .contains_key("manage_agent_windows"));
        assert_eq!(saved["takeover_taskbar"], serde_json::Value::Bool(false));
    }

    #[test]
    fn resized_strip_keeps_physical_right_edge() {
        for scale in [1.0, 1.25, 1.5, 1.75, 2.0] {
            let work = Rect::new(0.0, 0.0, 1919.0 / scale, 1040.0 / scale);
            for mode in [Mode::Pc, Mode::Touch] {
                for cols in 1..=5 {
                    for size in [Size::Md, Size::Sm, Size::Xl, Size::Lg, Size::Md] {
                        let strip = strip_rect(&work, cols, mode, size);
                        let (left, top, right, bottom) = strip_pixels(&strip, scale);
                        assert_eq!((top, right, bottom), (0, 1919, 1040));
                        assert_eq!(right - left, (strip.w * scale).round() as i32);
                    }
                }
            }
        }
    }

    #[test]
    fn dock_and_settings_share_an_edge() {
        let work = Rect::new(-1200.0, 30.0, 1200.0, 800.0);
        for mode in [Mode::Pc, Mode::Touch] {
            for cols in 1..=5 {
                let strip = strip_rect(&work, cols, mode, Size::Xl);
                let settings = settings_rect(&work, &strip);
                assert_eq!(settings.right(), strip.x);
                assert_eq!(settings.bottom(), work.bottom() - 8.0);
                let hidden = dock_bounds(strip, mode, true);
                assert_eq!(hidden.right(), work.right());
                assert_eq!(hidden.w, if mode == Mode::Touch { 12.0 } else { 4.0 });
                assert_eq!(dock_bounds(strip, mode, false), strip);
            }
        }
    }

    fn work() -> Rect {
        Rect::new(0.0, 0.0, 1440.0, 900.0)
    }

    #[test]
    fn 窗口类动作名单里的每个动作都真实存在() {
        for id in WINDOW_ACTIONS {
            assert!(
                action(id).is_some(),
                "WINDOW_ACTIONS 里的 {id} 不是已知动作"
            );
        }
        // 注入按键的动作必须留在名单外，否则 run_action 会跳过焦点归还，按键打到条自己身上
        for id in [
            "switch", "prevWin", "desktop", "copy", "esc", "hotkey", "typeText", "click",
        ] {
            assert!(!is_window_action(id), "{id} 会注入按键，不能算窗口动作");
        }
        assert!(
            is_window_action("maximize")
                && is_window_action("close")
                && is_window_action("leftHalf")
        );
    }

    #[test]
    fn 动作目录唯一且含_hotkey() {
        let mut ids: Vec<&str> = ACTIONS.iter().map(|a| a.id).collect();
        let n = ids.len();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), n, "动作 id 必须唯一");
        assert_eq!(n, 83);
        assert_eq!(categories().len(), 9);
        assert!(action("hotkey").is_some());
    }

    #[test]
    fn 条贴右边缘且铺满高度() {
        let s = strip_rect(&work(), 1, Mode::Pc, Size::Md);
        assert_eq!(s, Rect::new(1440.0 - 48.0, 0.0, 48.0, 900.0));
        let s = strip_rect(&work(), 3, Mode::Touch, Size::Md);
        assert_eq!(s.w, 192.0);
        assert_eq!(s.right(), 1440.0);
        assert_eq!(s.h, 900.0);
    }

    #[test]
    fn 条按内容收紧并上下居中_内容过高时铺满() {
        let base = strip_rect(&work(), 1, Mode::Pc, Size::Md);
        let fit = strip_fit(&base, 320.0);
        assert_eq!(fit, Rect::new(base.x, 290.0, 48.0, 320.0));
        assert_eq!(fit.right(), base.right());
        // 内容超过可用高度：仍铺满，滚动交给前端
        assert_eq!(strip_fit(&base, 2000.0), base);
        // 没量到或量坏了都退回铺满，不把条缩成一条缝
        assert_eq!(strip_fit(&base, f64::NAN), base);
        assert_eq!(strip_fit(&base, 0.0), base);
        // 宽度变化后仍然贴右边缘
        let wide = strip_rect(&work(), 3, Mode::Pc, Size::Md);
        let fit = strip_fit(&wide, 200.0);
        assert_eq!(fit.right(), 1440.0);
        assert_eq!(fit.y, (900.0 - 200.0) / 2.0);
    }

    #[test]
    fn 还原自己的_appbar_预留区后条不再左移() {
        let base = work();
        let reserved = Rect::new(0.0, 0.0, base.w - 48.0, base.h);
        assert_eq!(unreserved_work(&reserved, 48.0), base);
        let s = strip_rect(&unreserved_work(&reserved, 48.0), 1, Mode::Pc, Size::Md);
        assert_eq!(s.right(), base.right());
        assert_eq!(
            strip_rect(&reserved, 1, Mode::Pc, Size::Md).x,
            s.x - 48.0,
            "回归：直接拿被扣过的工作区重排，条会左移一个条宽"
        );
        assert_eq!(unreserved_work(&reserved, 0.0), reserved);
        assert_eq!(unreserved_work(&reserved, f64::NAN), reserved);
    }

    #[test]
    fn 列数被夹在范围内() {
        assert_eq!(strip_width(0, Mode::Pc, Size::Md), 48.0);
        assert_eq!(strip_width(99, Mode::Pc, Size::Md), 240.0);
    }

    #[test]
    fn 拖宽吸附到最近整列() {
        assert_eq!(snap_cols(47.0, Mode::Pc, Size::Md), 1);
        assert_eq!(snap_cols(73.0, Mode::Pc, Size::Md), 2);
        assert_eq!(snap_cols(1000.0, Mode::Pc, Size::Md), COLS_MAX);
        assert_eq!(snap_cols(-5.0, Mode::Pc, Size::Md), COLS_MIN);
        assert_eq!(snap_cols(f64::NAN, Mode::Touch, Size::Md), COLS_MIN);
        assert_eq!(snap_cols(130.0, Mode::Touch, Size::Md), 2);
    }

    #[test]
    fn 档位越大单列越宽且吸附跟着变() {
        // 标准档就是原来的单列宽，老用户升级后条不会突然变形
        assert_eq!(Size::Md.unit(Mode::Pc), UNIT_PC);
        assert_eq!(Size::Md.unit(Mode::Touch), UNIT_TOUCH);
        assert_eq!(Size::Sm.unit(Mode::Pc), 40.0);
        assert_eq!(Size::Lg.unit(Mode::Pc), 56.0);
        assert_eq!(Size::Xl.unit(Mode::Pc), 64.0);
        // 每一档都必须比上一档大，否则「档位」对用户没有意义
        let pc: Vec<f64> = [Size::Sm, Size::Md, Size::Lg, Size::Xl]
            .iter()
            .map(|s| s.unit(Mode::Pc))
            .collect();
        assert!(pc.windows(2).all(|w| w[0] < w[1]), "{pc:?}");
        let touch: Vec<f64> = [Size::Sm, Size::Md, Size::Lg, Size::Xl]
            .iter()
            .map(|s| s.unit(Mode::Touch))
            .collect();
        assert!(touch.windows(2).all(|w| w[0] < w[1]), "{touch:?}");
        // 触摸模式每一档都比电脑模式宽：手指比指针粗
        for s in [Size::Sm, Size::Md, Size::Lg, Size::Xl] {
            assert!(s.unit(Mode::Touch) > s.unit(Mode::Pc), "{s:?}");
        }
        // 同一次拖拽，档位不同吸附出的列数不同（宽度按档位换算，不是写死 48）
        assert_eq!(snap_cols(160.0, Mode::Pc, Size::Sm), 4);
        assert_eq!(snap_cols(160.0, Mode::Pc, Size::Md), 3);
        assert_eq!(snap_cols(160.0, Mode::Pc, Size::Xl), 3);
    }

    #[test]
    fn 条宽与条矩形都跟着档位走() {
        assert_eq!(strip_width(1, Mode::Pc, Size::Xl), 64.0);
        assert_eq!(strip_width(2, Mode::Pc, Size::Sm), 80.0);
        let s = strip_rect(&work(), 1, Mode::Pc, Size::Lg);
        assert_eq!(s.w, 56.0);
        assert_eq!(s.right(), 1440.0);
    }

    #[test]
    fn 老配置缺档位时读成标准档() {
        let old = r#"{"version":2,"theme":"auto","mode":"pc","motion":true,"cols":1,
            "buttons":[{"id":"maximize"}],"extras":[]}"#;
        let c: Config = serde_json::from_str(old).unwrap();
        assert_eq!(c.size, Size::Md);
        assert_eq!(c.unit(), UNIT_PC);
        assert!(validate(&c).is_empty());
        // 档位是枚举：写错就是解析失败，不会静默退回某个档
        let bad = r#"{"version":2,"theme":"auto","mode":"pc","motion":true,"size":"huge","cols":1,"buttons":[]}"#;
        assert!(serde_json::from_str::<Config>(bad).is_err());
    }

    #[test]
    fn 剩余区域是条左边() {
        let s = strip_rect(&work(), 2, Mode::Pc, Size::Md);
        let f = free_area(&work(), &s);
        assert_eq!(f, Rect::new(0.0, 0.0, 1344.0, 900.0));
        assert!(!f.intersects(&s));
    }

    #[test]
    fn 窗口越过条时收窄_没越过原样() {
        let s = strip_rect(&work(), 1, Mode::Pc, Size::Md);
        let f = free_area(&work(), &s);
        let ok = Rect::new(100.0, 80.0, 600.0, 400.0);
        assert_eq!(narrow_to_free(&ok, &f), ok);
        let over = Rect::new(900.0, 80.0, 800.0, 400.0);
        let n = narrow_to_free(&over, &f);
        assert_eq!(n.x, 900.0);
        assert_eq!(n.right(), f.right());
        assert_eq!(n.h, 400.0);
    }

    #[test]
    fn 收窄不会窄过下限() {
        let s = strip_rect(&work(), 1, Mode::Pc, Size::Md);
        let f = free_area(&work(), &s);
        let under = Rect::new(1300.0, 10.0, 500.0, 300.0);
        let n = narrow_to_free(&under, &f);
        assert_eq!(n.w, MIN_WIN_W);
        assert!(n.right() <= f.right() + 0.5);
        assert!(!n.intersects(&s));
    }

    #[test]
    fn 只有主屏上的窗口才收窄() {
        let main = Rect::new(0.0, 0.0, 1710.0, 1112.0);
        assert!(on_display(&Rect::new(900.0, 80.0, 800.0, 400.0), &main));
        // 副屏（在主屏右边）：窗口 x=1710，右边缘 2510
        assert!(!on_display(&Rect::new(1710.0, 80.0, 800.0, 400.0), &main));
        // 主屏左边的屏
        assert!(!on_display(&Rect::new(-1500.0, 80.0, 800.0, 400.0), &main));
        // 跨屏拖到一半：中心点在哪块屏就算哪块
        assert!(on_display(&Rect::new(1200.0, 80.0, 800.0, 400.0), &main));
        assert!(!on_display(&Rect::new(1500.0, 80.0, 800.0, 400.0), &main));
    }

    #[test]
    fn 最大化填满条左边() {
        let vis = Rect::new(0.0, 33.0, 1440.0, 800.0);
        let r = fill_free(&vis, 1392.0);
        assert_eq!(r, Rect::new(0.0, 33.0, 1392.0, 800.0));
        assert_eq!(fill_free(&vis, f64::NAN), vis);
        // 条在可用区域右边之外：不能比可用区域还宽
        assert_eq!(fill_free(&vis, 5000.0).w, 1440.0);
        // 条挤到最左：留下限宽度，不压成一条缝
        assert_eq!(fill_free(&vis, 10.0).w, MIN_WIN_W);
    }

    #[test]
    fn 更多面板在条左侧且不压条() {
        for cols in 1..=COLS_MAX {
            let s = strip_rect(&work(), cols, Mode::Pc, Size::Md);
            let m = more_rect(&work(), &s);
            assert!(!m.intersects(&s), "cols={cols}");
            assert!(m.x >= 0.0 && m.y >= 0.0 && m.bottom() <= 900.0);
            assert_eq!(m.bottom(), 900.0 - MORE_GAP);
        }
    }

    #[test]
    fn agents浮层贴条左侧且不越界() {
        assert_eq!(
            AGENTS_W, 320.0,
            "面板宽度按 320 设计，改宽度要同步精简后的单行布局"
        );
        for cols in 1..=COLS_MAX {
            let s = strip_rect(&work(), cols, Mode::Pc, Size::Md);
            let a = agents_rect(&work(), &s, 120.0);
            assert!(!a.intersects(&s), "cols={cols}");
            assert_eq!(a.w, AGENTS_W);
            assert_eq!(a.h, 344.0);
            assert_eq!(a.y, work().y + 120.0);
            assert_eq!(agents_rect(&work(), &s, 899.0).bottom(), work().bottom());
            assert_eq!(a.x + a.w + AGENTS_GAP, s.x);
        }
        // 屏幕太窄：压到 260 仍放不下时就贴到工作区左边，不能出界
        let tiny = Rect::new(0.0, 0.0, 320.0, 300.0);
        let s = strip_rect(&tiny, 5, Mode::Touch, Size::Xl);
        let a = agents_rect(&tiny, &s, 50.0);
        assert!(a.x >= 0.0 && a.w >= 0.0 && a.w <= 320.0);
        assert!(!a.intersects(&s));
    }

    #[test]
    fn agents面板跟随收紧后的条纵向定位() {
        let w = work();
        let base = strip_rect(&w, 1, Mode::Pc, Size::Md);
        let strip = strip_fit(&base, 300.0);
        assert_eq!(strip.y, 300.0);
        let a = agents_rect(&w, &strip, 150.0);
        assert_eq!(a.y, 450.0, "面板跟着来源图标，不按工作区顶部重算");
        assert_eq!(a.bottom(), 450.0 + 344.0);
        // 越过底部时夹进工作区
        assert_eq!(agents_rect(&w, &strip, 1000.0).bottom(), w.bottom());
        // 贴条左侧，不压条
        assert_eq!(a.x + a.w + AGENTS_GAP, strip.x);
        assert!(!a.intersects(&strip));
    }

    #[test]
    fn 小屏幕下更多面板不出界() {
        let small = Rect::new(0.0, 0.0, 320.0, 300.0);
        let s = strip_rect(&small, 2, Mode::Touch, Size::Md);
        let m = more_rect(&small, &s);
        assert!(m.x >= 0.0 && m.w >= 0.0 && m.h >= 0.0);
        assert!(!m.intersects(&s));
        assert!(m.y >= 0.0);
    }

    #[test]
    fn 工作区有偏移时同样成立() {
        let w = Rect::new(0.0, 25.0, 1440.0, 875.0);
        let s = strip_rect(&w, 2, Mode::Pc, Size::Md);
        assert_eq!(s.y, 25.0);
        assert_eq!(s.bottom(), 900.0);
        let m = more_rect(&w, &s);
        assert!(m.y >= 25.0);
    }

    #[test]
    fn 提示条与悬停提示都不压条且不出工作区() {
        for cols in 1..=COLS_MAX {
            let s = strip_rect(&work(), cols, Mode::Pc, Size::Md);
            let t = toast_rect(&work(), &s);
            assert_eq!(t.bottom(), 900.0 - MORE_GAP);
            assert!(t.right() <= s.x, "cols={cols}");
            let tip = tip_rect(&work(), &s, 200.0, 120.0, 60.0);
            assert!(tip.right() <= s.x, "cols={cols}");
            assert!(tip.y >= 0.0 && tip.bottom() <= 900.0);
        }
    }

    #[test]
    fn 悬停提示贴着按钮中心并夹在工作区内() {
        let s = strip_rect(&work(), 1, Mode::Pc, Size::Md);
        let mid = tip_rect(&work(), &s, 450.0, 120.0, 100.0);
        assert_eq!(mid.y + mid.h / 2.0, 450.0);
        // 顶部按钮：往上顶到工作区上沿
        assert_eq!(tip_rect(&work(), &s, 4.0, 120.0, 100.0).y, 0.0);
        // 底部按钮：往下顶到下沿
        assert_eq!(tip_rect(&work(), &s, 896.0, 120.0, 100.0).bottom(), 900.0);
        // 高度有上限，免得超出窗口
        assert_eq!(tip_rect(&work(), &s, 450.0, 120.0, 9999.0).h, TIP_MAX_H);
    }

    #[test]
    fn 悬停提示宽度按内容且夹在上下限() {
        let s = strip_rect(&work(), 1, Mode::Pc, Size::Md);
        // 短提示（「最大」）只占内容那么宽，不再一律 300
        assert_eq!(tip_rect(&work(), &s, 300.0, 96.0, 34.0).w, 96.0);
        assert!(tip_rect(&work(), &s, 300.0, 96.0, 34.0).w < MORE_W);
        // 太窄/太宽都夹回范围里；宽度非法时退回上限而不是画成 0 宽
        assert_eq!(tip_rect(&work(), &s, 300.0, 1.0, 34.0).w, TIP_MIN_W);
        assert_eq!(tip_rect(&work(), &s, 300.0, 9999.0, 34.0).w, TIP_MAX_W);
        assert_eq!(tip_rect(&work(), &s, 300.0, f64::NAN, 34.0).w, TIP_MAX_W);
        // 宽了也不能压条、不能出工作区
        let wide = tip_rect(&work(), &s, 300.0, TIP_MAX_W, 34.0);
        assert!(wide.right() <= s.x);
        assert!(wide.x >= 0.0);
    }

    #[test]
    fn 条矩形能从左边缘反推() {
        for cols in 1..=COLS_MAX {
            let s = strip_rect(&work(), cols, Mode::Pc, Size::Md);
            assert_eq!(strip_rect_at(&work(), s.x), s, "cols={cols}");
        }
    }

    #[test]
    fn 组合键解析() {
        let h = parse_hotkey("Ctrl+Shift+T").unwrap();
        assert!(h.ctrl && h.shift && !h.alt && !h.meta);
        assert_eq!(h.key, "T");
        let h = parse_hotkey("⌘+Option+←").unwrap();
        assert!(h.meta && h.alt);
        assert_eq!(h.key, "←");
        assert_eq!(parse_hotkey("Esc").unwrap().key, "Esc");
        assert_eq!(parse_hotkey("Ctrl+Plus").unwrap().key, "Plus");
    }

    #[test]
    fn 按键名归一化() {
        assert_eq!(normalize_key("Esc").as_deref(), Some("esc"));
        assert_eq!(normalize_key("PageUp").as_deref(), Some("pgup"));
        assert_eq!(normalize_key("←").as_deref(), Some("left"));
        assert_eq!(normalize_key("T").as_deref(), Some("t"));
        assert_eq!(normalize_key("F12").as_deref(), Some("f12"));
        assert_eq!(normalize_key("Plus").as_deref(), Some("+"));
        assert_eq!(normalize_key("/").as_deref(), Some("/"));
        assert!(normalize_key("F13").is_none());
        assert!(normalize_key("F0").is_none());
        assert!(normalize_key("").is_none());
        assert!(normalize_key("ab").is_none());
        assert!(normalize_key("中").is_none());
    }

    #[test]
    fn 组合键主键必须认得() {
        assert!(parse_hotkey("Ctrl+F13").is_err());
        assert!(parse_hotkey("Ctrl+中").is_err());
        assert!(validate_run("hotkey", Some("Ctrl+Shift+Nope")).is_err());
        assert!(validate_run("hotkey", Some("Alt+←")).is_ok());
    }

    #[test]
    fn 组合键非法输入() {
        assert!(parse_hotkey("").is_err());
        assert!(parse_hotkey("Ctrl+").is_err());
        assert!(parse_hotkey("Ctrl++").is_err());
        assert!(parse_hotkey("Ctrl+Ctrl+C").is_err());
        assert!(parse_hotkey("Ctrl+Shift").is_err());
        assert!(parse_hotkey("A+B").is_err());
    }

    #[test]
    fn 默认配置合法且常用项都在目录里() {
        let c = Config::default();
        assert!(validate(&c).is_empty(), "{:?}", validate(&c));
        assert_eq!(c.buttons.len(), 8);
        assert!(c.buttons.iter().all(|b| action(&b.id).is_some()));
        assert!(c.buttons.iter().any(|b| b.id == "quitApp"));
        assert!(c.buttons.iter().any(|b| b.id == "copy"));
        assert!(c.buttons.iter().any(|b| b.id == "paste"));
        assert_eq!(c.defaults_rev, DEFAULTS_REV);
        assert_eq!(c.cols, 1);
        assert!(c.motion);
        // 默认标准档：与升级前的单列宽一致，条不会突然变宽或变窄
        assert_eq!(c.size, Size::Md);
        assert_eq!(c.unit(), UNIT_PC);
    }

    #[test]
    fn 默认条的顺序是退出最小最大_再复制粘贴截屏锁屏() {
        let c = Config::default();
        let ids: Vec<&str> = c.buttons.iter().map(|b| b.id.as_str()).collect();
        assert_eq!(
            ids,
            vec![
                "quitApp",
                "minimize",
                "maximize",
                "close",
                "copy",
                "paste",
                "screenshot",
                "lock"
            ]
        );
    }

    #[test]
    fn 老默认条读入时升级_改过顺序的不动() {
        // 旧默认 + 用户追加的「桌面」：整段换成精简后的新默认，追加项保留
        let mut c = Config::default();
        c.defaults_rev = 1;
        c.buttons = LEGACY_DEFAULT_PINNED_V1
            .iter()
            .map(|id| Button::new(id))
            .collect();
        c.buttons.push(Button::new("desktop"));
        assert!(upgrade_legacy_defaults(&mut c));
        assert_eq!(c.buttons[0].id, "quitApp");
        assert_eq!(c.buttons.len(), DEFAULT_PINNED.len() + 1);
        assert_eq!(c.buttons.last().unwrap().id, "desktop");
        assert_eq!(c.defaults_rev, DEFAULTS_REV);
        assert!(validate(&c).is_empty(), "{:?}", validate(&c));
        // 已经整理过就不再来一次
        assert!(!upgrade_legacy_defaults(&mut c));
        // 用户改过顺序：保持原样，不借升级之名重排
        let mut custom = Config::default();
        custom.defaults_rev = 1;
        custom.buttons = LEGACY_DEFAULT_PINNED_V1
            .iter()
            .map(|id| Button::new(id))
            .collect();
        custom.buttons.swap(0, 1);
        assert!(!upgrade_legacy_defaults(&mut custom));
        assert_eq!(custom.buttons[0].id, "leftHalf");
        // 21 项老默认（defaults_rev=2）同样能升级成 8 项
        let mut v2 = Config::default();
        v2.defaults_rev = 2;
        v2.buttons = LEGACY_DEFAULT_PINNED_V2
            .iter()
            .map(|id| Button::new(id))
            .collect();
        assert!(upgrade_legacy_defaults(&mut v2));
        assert_eq!(v2.buttons.len(), DEFAULT_PINNED.len());
        assert_eq!(v2.defaults_rev, DEFAULTS_REV);
        // 旧默认后追加的内置项与新默认重复时去掉重复的那个，配置仍然合法
        let mut dup = Config::default();
        dup.defaults_rev = 1;
        dup.buttons = LEGACY_DEFAULT_PINNED_V1
            .iter()
            .map(|id| Button::new(id))
            .collect();
        dup.buttons.push(Button::new("selectAll"));
        assert!(upgrade_legacy_defaults(&mut dup));
        assert!(validate(&dup).is_empty(), "{:?}", validate(&dup));
        assert_eq!(
            dup.buttons.iter().filter(|b| b.id == "selectAll").count(),
            1
        );
        // 用户在旧默认后面加满按钮：新默认更短，升级后数量仍合法
        let mut full = Config::default();
        full.defaults_rev = 1;
        full.buttons = LEGACY_DEFAULT_PINNED_V1
            .iter()
            .map(|id| Button::new(id))
            .collect();
        for a in ACTIONS {
            if full.buttons.len() >= MAX_BUTTONS {
                break;
            }
            if !full.buttons.iter().any(|b| b.id == a.id) && !CUSTOM_ACTIONS.contains(&a.id) {
                full.buttons.push(Button::new(a.id));
            }
        }
        assert!(upgrade_legacy_defaults(&mut full));
        assert!(validate(&full).is_empty(), "{:?}", validate(&full));
        // 追加段里的 quitApp 与新默认重复，去掉一个：19 项旧默认 + 45 项追加 → 8 + 44
        assert_eq!(
            full.buttons.len(),
            MAX_BUTTONS - LEGACY_DEFAULT_PINNED_V1.len() + DEFAULT_PINNED.len() - 1
        );
    }

    #[test]
    fn 校验能拦住错误() {
        let mut c = Config::default();
        c.version = 1;
        c.cols = 9;
        c.buttons.push(Button::new("nope"));
        c.buttons.push(Button::new("copy"));
        c.buttons.push(Button::with_arg("copy", "x"));
        let issues = validate(&c);
        assert!(issues.iter().any(|s| s.contains("version")));
        assert!(issues.iter().any(|s| s.contains("cols")));
        assert!(issues.iter().any(|s| s.contains("未知动作")));
        assert!(issues.iter().any(|s| s.contains("按钮重复")));
        assert!(issues.iter().any(|s| s.contains("不接受参数")));
    }

    #[test]
    fn 自定义动作可重复但参数相同算重复() {
        let mut c = Config::default();
        c.buttons.push(Button::with_arg("hotkey", "Ctrl+Shift+T"));
        c.buttons.push(Button::with_arg("hotkey", "Ctrl+Shift+N"));
        assert!(validate(&c).is_empty());
        c.buttons.push(Button::with_arg("hotkey", "Ctrl+Shift+T"));
        assert!(validate(&c).iter().any(|s| s.contains("按钮重复")));
    }

    #[test]
    fn 自定义动作的参数校验() {
        assert!(validate_run("runScript", None).is_err());
        assert!(validate_run("runScript", Some("  ")).is_err());
        assert!(validate_run("hotkey", Some("Ctrl+Shift")).is_err());
        assert!(validate_run("hotkey", Some("Ctrl+K")).is_ok());
        let long = "x".repeat(ARG_MAX + 1);
        assert!(validate_run("typeText", Some(&long)).is_err());
        assert!(validate_run("copy", Some("x")).is_err());
        assert!(validate_run("copy", None).is_ok());
    }

    #[test]
    fn 脚本路径保存时就校验() {
        // 绝对路径按平台给，测试在 macOS 与 Windows 上都成立。
        let abs = if cfg!(windows) {
            r"C:\Users\a\bin\clean.sh"
        } else {
            "/home/a/bin/clean.sh"
        };
        assert!(validate_run("runScript", Some(abs)).is_ok());
        assert!(validate_run("runScript", Some("~/bin/clean.sh")).is_ok());
        assert!(validate_run("runScript", Some("clean.sh")).is_err());
        assert!(validate_run("runScript", Some("./clean.sh")).is_err());
        assert!(validate_run("runScript", Some("rm -rf /tmp/x")).is_err());
        let mut c = Config::default();
        c.extras.push(Button::with_arg("runScript", "clean.sh"));
        assert!(validate(&c).iter().any(|s| s.contains("绝对路径")));
    }

    #[test]
    fn 家目录展开() {
        let home = std::env::var("HOME").unwrap_or_default();
        if !home.is_empty() {
            assert_eq!(
                expand_home("~/bin/a.sh"),
                format!("{}/bin/a.sh", home.trim_end_matches('/'))
            );
        }
        assert_eq!(expand_home("/abs/a.sh"), "/abs/a.sh");
        assert_eq!(expand_home("~other/a.sh"), "~other/a.sh");
    }

    #[test]
    fn 名称长度与空白() {
        let mut c = Config::default();
        c.buttons[0].label = Some("  ".to_string());
        assert!(validate(&c).iter().any(|s| s.contains("名称不能为空白")));
        c.buttons[0].label = Some("长".repeat(LABEL_MAX + 1));
        assert!(validate(&c).iter().any(|s| s.contains("名称超过")));
        c.buttons[0].label = Some("最大化".to_string());
        assert!(validate(&c).is_empty());
    }

    #[test]
    fn extras_只能放自定义动作() {
        let mut c = Config::default();
        c.extras.push(Button::new("copy"));
        assert!(validate(&c).iter().any(|s| s.contains("extras")));
    }

    #[test]
    fn 更多里是目录减去条上的再加_extras() {
        let mut c = Config::default();
        c.extras.push(Button::with_arg("runApp", "Safari"));
        let more = more_items(&c);
        assert!(more
            .iter()
            .all(|b| !DEFAULT_PINNED.contains(&b.id.as_str())));
        assert!(more.iter().any(|b| b.id == "tab"));
        assert!(more.iter().any(|b| b.id == "runApp"));
        // 自定义类内置项不会凭空出现在「更多」里，只由 extras 提供
        assert!(!more.iter().any(|b| b.id == "hotkey"));
        c.buttons.push(Button::new("tab"));
        assert!(!more_items(&c).iter().any(|b| b.id == "tab"));
    }

    #[test]
    fn v1_迁移只留合法按钮() {
        let old = vec![
            Button::new("maximize"),
            Button::new("ghost"),
            Button::with_arg("copy", "bad"),
            Button::with_arg("runApp", "Safari"),
        ];
        let c = migrate_v1(old);
        assert_eq!(c.version, CONFIG_VERSION);
        assert_eq!(c.buttons.len(), 2);
        assert!(validate(&c).is_empty());
        // 全部非法时退回默认条
        assert_eq!(
            migrate_v1(vec![Button::new("ghost")]).buttons.len(),
            DEFAULT_PINNED.len()
        );
    }

    #[test]
    fn 配置能来回序列化() {
        let mut c = Config::default();
        c.extras.push(Button::with_arg("runScript", "~/bin/a.sh"));
        let s = serde_json::to_string(&c).unwrap();
        let back: Config = serde_json::from_str(&s).unwrap();
        assert_eq!(c, back);
        assert!(s.contains("\"theme\":\"auto\"") && s.contains("\"mode\":\"pc\""));
    }

    #[test]
    fn 触摸模式才常驻名称() {
        assert!(show_names(Mode::Touch));
        assert!(!show_names(Mode::Pc));
    }
}
