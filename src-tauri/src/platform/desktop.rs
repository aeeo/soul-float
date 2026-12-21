//! Only standalone desktop apps qualify. Never identify a host by a session title.
use super::{windows::app_path_of, WindowInfo};
use crate::agents::AGENT_APPS;
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::Mutex,
};
use windows::Win32::{Foundation::HWND, Graphics::Gdi::*, UI::WindowsAndMessaging::*};

pub fn source(path: &Path) -> Option<&'static str> {
    let name = path.file_name()?.to_str()?.to_lowercase();
    let dir = path.parent()?.to_str()?.to_lowercase();
    let full = path.to_str()?.to_lowercase();
    let packaged = |prefix: &str| dir.split('\\').any(|p| p.starts_with(prefix));
    match name.as_str() {
        "chatgpt.exe" if packaged("openai.codex_") => Some("codex"),
        "codex.exe"
            if dir.ends_with("\\codex")
                || (packaged("openai.codex_") && dir.ends_with("\\app")) =>
        {
            Some("codex")
        }
        "claude.exe"
            if packaged("claude_")
                || packaged("anthropic.claude_")
                || dir.ends_with("\\claude")
                || dir.contains("\\claude\\app-") =>
        {
            Some("claude")
        }
        "deepseek harness.exe" if dir.ends_with("\\deepseek harness") => Some("dsh"),
        _ => AGENT_APPS
            .iter()
            // codex / claude / dsh 的 Windows 窗口有各自的打包目录与 exe 规则，
            // 只在上面专用分支里认，避免把 resources 里的同名 exe 当成窗口。
            .filter(|a| !matches!(a.id, "codex" | "claude" | "dsh"))
            .find(|a| {
                a.exe.contains(&name.as_str())
                    && a.path_hints.iter().any(|hint| full.contains(*hint))
            })
            .map(|a| a.id),
    }
}

pub fn identify(w: &WindowInfo) -> Option<(&'static str, PathBuf)> {
    // 先用窗口自带的进程名挡掉绝大多数窗口，再查进程完整路径；不认识的窗口不碰文件系统。
    let app = w.app.to_lowercase();
    let maybe_agent = matches!(
        app.as_str(),
        "chatgpt" | "codex" | "claude" | "deepseek harness"
    ) || AGENT_APPS.iter().any(|a| {
        a.exe
            .iter()
            .any(|exe| exe.strip_suffix(".exe") == Some(app.as_str()))
    });
    if !maybe_agent {
        return None;
    }
    let path = PathBuf::from(app_path_of(w.pid as u32));
    let key = source(&path)?;
    let hwnd = handle(&w.id, w.pid)?;
    unsafe {
        if GetWindow(hwnd, GW_OWNER).is_ok() {
            return None;
        }
        let mut buf = [0u16; 128];
        let n = GetClassNameW(hwnd, &mut buf);
        if n <= 0 || String::from_utf16_lossy(&buf[..n as usize]) != "Chrome_WidgetWin_1" {
            return None;
        }
    }
    Some((key, path))
}

pub fn handle(id: &str, pid: i32) -> Option<HWND> {
    super::windows::verify_owner(id, pid).ok()?;
    Some(HWND(
        usize::from_str_radix(id.strip_prefix("0x")?, 16).ok()? as *mut _,
    ))
}

pub fn scan() -> Vec<(&'static str, WindowInfo, PathBuf)> {
    super::windows::list_windows()
        .into_iter()
        .filter_map(|w| {
            let (key, path) = identify(&w)?;
            Some((key, w, path))
        })
        .collect()
}

/// 每个应用常见的安装目录与可执行文件名。版本目录（WorkBuddy/Qoder 会按版本放子目录）
/// 单独枚举；其它应用直接看 `<root>\<dir>\<exe>`。
struct InstallSpec {
    dirs: &'static [&'static str],
    exes: &'static [&'static str],
    /// 版本目录名（如 `versions` / `.qoder-versions`），没有就为空。
    versions: &'static str,
}

const INSTALLS: &[InstallSpec] = &[
    InstallSpec {
        dirs: &["WorkBuddy"],
        exes: &["WorkBuddy-app.exe", "WorkBuddy.exe"],
        versions: "versions",
    },
    InstallSpec {
        dirs: &["WorkBuddyAI"],
        exes: &["WorkBuddyAI-app.exe", "WorkBuddyAI.exe"],
        versions: "versions",
    },
    InstallSpec {
        dirs: &["Qoder", "Qoder IDE"],
        exes: &["Qoder.exe", "Qoder IDE.exe"],
        versions: ".qoder-versions",
    },
    InstallSpec {
        dirs: &["Qoder CN", "Qoder CN IDE"],
        exes: &["Qoder CN.exe", "Qoder CN IDE.exe"],
        versions: ".qoder-versions",
    },
    InstallSpec {
        dirs: &["Trae CN", "Trae"],
        exes: &["Trae CN.exe", "Trae.exe"],
        versions: "",
    },
    InstallSpec {
        dirs: &["ai.opencode.desktop", "OpenCode"],
        exes: &["OpenCode.exe"],
        versions: "",
    },
    InstallSpec {
        dirs: &["deepai-code-desktop"],
        exes: &["DeepAI Code.exe"],
        versions: "",
    },
    InstallSpec {
        dirs: &["DeepSeek Harness"],
        exes: &["DeepSeek Harness.exe"],
        versions: "",
    },
    InstallSpec {
        dirs: &["Codex"],
        exes: &["Codex.exe"],
        versions: "",
    },
    InstallSpec {
        dirs: &["Claude"],
        exes: &["Claude.exe"],
        versions: "",
    },
    InstallSpec {
        dirs: &["Doubao", "豆包"],
        exes: &["Doubao.exe", "DoubaoApp.exe"],
        versions: "",
    },
    InstallSpec {
        dirs: &["Qianwen", "Qwen", "Tongyi", "千问"],
        exes: &["Qianwen.exe", "Qwen.exe"],
        versions: "",
    },
    InstallSpec {
        dirs: &["Kimi"],
        exes: &["Kimi.exe"],
        versions: "",
    },
    InstallSpec {
        dirs: &["Windsurf"],
        exes: &["Windsurf.exe"],
        versions: "",
    },
];

fn push_file(found: &mut BTreeMap<&'static str, PathBuf>, path: PathBuf) {
    if path.is_file() {
        if let Some(key) = source(&path) {
            found.entry(key).or_insert(path);
        }
    }
}

fn install_roots() -> Vec<PathBuf> {
    let mut roots = Vec::new();
    for var in ["LOCALAPPDATA", "ProgramFiles", "ProgramFiles(x86)"] {
        let Some(dir) = std::env::var_os(var) else {
            continue;
        };
        let dir = PathBuf::from(dir);
        if var == "LOCALAPPDATA" {
            roots.push(dir.join("Programs"));
        }
        roots.push(dir);
    }
    roots
}

fn installed() -> BTreeMap<&'static str, PathBuf> {
    let mut found = BTreeMap::new();
    for root in install_roots() {
        for spec in INSTALLS {
            for dir in spec.dirs {
                let base = root.join(dir);
                if !spec.versions.is_empty() {
                    if let Ok(entries) = std::fs::read_dir(base.join(spec.versions)) {
                        let mut versions: Vec<PathBuf> = entries
                            .flatten()
                            .map(|e| e.path())
                            .filter(|p| p.is_dir())
                            .collect();
                        // 新版本优先（目录名按版本号排），找到就返回，不拿旧版本顶替。
                        versions.sort();
                        for version in versions.into_iter().rev() {
                            for exe in spec.exes {
                                push_file(&mut found, version.join(exe));
                            }
                        }
                    }
                }
                for exe in spec.exes {
                    push_file(&mut found, base.join(exe));
                }
            }
        }
        if let Ok(entries) = std::fs::read_dir(root.join("Claude")) {
            for entry in entries.flatten() {
                let path = entry.path().join("Claude.exe");
                if path.is_file() && source(&path) == Some("claude") {
                    found.insert("claude", path);
                }
            }
        }
    }
    // MSIX package volumes cannot be enumerated by an unprivileged user.
    // Resolve only the current user's registered package family.
    for (family, file) in [
        ("OpenAI.Codex_2p2nqsd0c76g0", "app\\ChatGPT.exe"),
        ("OpenAI.Codex_2p2nqsd0c76g0", "app\\Codex.exe"),
    ] {
        if let Some(dir) = package_dir(family) {
            let path = dir.join(file);
            if path.is_file() {
                found.insert("codex", path);
                break;
            }
        }
    }
    found
}

pub fn installed_keys() -> Vec<&'static str> {
    installed().into_keys().collect()
}

fn package_dir(family: &str) -> Option<PathBuf> {
    #[link(name = "kernel32")]
    extern "system" {
        fn GetPackagesByPackageFamily(
            family: *const u16,
            count: *mut u32,
            names: *mut *mut u16,
            len: *mut u32,
            buf: *mut u16,
        ) -> i32;
        fn GetPackagePathByFullName(name: *const u16, len: *mut u32, path: *mut u16) -> i32;
    }
    let family: Vec<_> = family.encode_utf16().chain([0]).collect();
    let (mut count, mut len) = (0, 0);
    unsafe {
        GetPackagesByPackageFamily(
            family.as_ptr(),
            &mut count,
            std::ptr::null_mut(),
            &mut len,
            std::ptr::null_mut(),
        );
        if count == 0 || len == 0 {
            return None;
        }
        let mut buf = vec![0; len as usize];
        let mut names = vec![std::ptr::null_mut(); count as usize];
        if GetPackagesByPackageFamily(
            family.as_ptr(),
            &mut count,
            names.as_mut_ptr(),
            &mut len,
            buf.as_mut_ptr(),
        ) != 0
            || count == 0
        {
            return None;
        }
        let mut path = [0u16; 1024];
        len = path.len() as u32;
        if GetPackagePathByFullName(names[0], &mut len, path.as_mut_ptr()) != 0 || len < 2 {
            return None;
        }
        Some(PathBuf::from(String::from_utf16_lossy(
            &path[..len as usize - 1],
        )))
    }
}

fn icon(path: &Path) -> Option<Vec<u8>> {
    use std::os::windows::ffi::OsStrExt;
    let mut name = [0; 260];
    let wide: Vec<_> = path.as_os_str().encode_wide().collect();
    if wide.len() >= name.len() {
        return None;
    }
    name[..wide.len()].copy_from_slice(&wide);
    let mut icon = [HICON::default()];
    const SIDE: u32 = 96;
    let mut pixels = vec![0u8; (SIDE * SIDE * 4) as usize];
    unsafe {
        if PrivateExtractIconsW(&name, 0, SIDE as i32, SIDE as i32, Some(&mut icon), None, 0) != 1 {
            return None;
        }
        let mut info = ICONINFO::default();
        let result = GetIconInfo(icon[0], &mut info);
        let _ = DestroyIcon(icon[0]);
        result.ok()?;
        let mut bitmap = BITMAPINFO::default();
        bitmap.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
        bitmap.bmiHeader.biWidth = SIDE as i32;
        bitmap.bmiHeader.biHeight = -(SIDE as i32);
        bitmap.bmiHeader.biPlanes = 1;
        bitmap.bmiHeader.biBitCount = 32;
        let dc = GetDC(None);
        let lines = GetDIBits(
            dc,
            info.hbmColor,
            0,
            SIDE,
            Some(pixels.as_mut_ptr().cast()),
            &mut bitmap,
            DIB_RGB_COLORS,
        );
        ReleaseDC(None, dc);
        let _ = DeleteObject(info.hbmColor.into());
        let _ = DeleteObject(info.hbmMask.into());
        if lines != SIDE as i32 {
            return None;
        }
    }
    if pixels.as_chunks::<4>().0.iter().all(|p| p[3] == 0) {
        return None;
    }
    for p in pixels.as_chunks_mut::<4>().0 {
        p.swap(0, 2);
    }
    let mut out = Vec::new();
    let mut encoder = png::Encoder::new(&mut out, SIDE, SIDE);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder
        .write_header()
        .ok()?
        .write_image_data(&pixels)
        .ok()?;
    Some(out)
}

pub fn icons() -> BTreeMap<String, String> {
    use base64::{engine::general_purpose::STANDARD, Engine};
    static CACHE: Mutex<BTreeMap<PathBuf, (Option<std::time::SystemTime>, String)>> =
        Mutex::new(BTreeMap::new());
    let mut paths = installed();
    for (key, _, path) in scan() {
        paths.insert(key, path);
    }
    let mut cache = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    cache.retain(|p, _| paths.values().any(|v| v == p));
    paths
        .into_iter()
        .filter_map(|(key, path)| {
            let stamp = path.metadata().ok()?.modified().ok();
            let value = match cache.get(&path) {
                Some((old, data)) if *old == stamp => data.clone(),
                _ => {
                    // 读不到图标也要保留这个来源：前端会退回显示应用名，不能因为没图标就整项消失。
                    let data = icon(&path)
                        .map(|bytes| format!("data:image/png;base64,{}", STANDARD.encode(bytes)))
                        .unwrap_or_default();
                    cache.insert(path, (stamp, data.clone()));
                    data
                }
            };
            Some((key.into(), value))
        })
        .collect()
}

#[test]
fn only_desktop_paths() {
    for path in [
        r"C:\tools\codex.exe",
        r"C:\tools\Claude.exe",
        r"C:\Orca\Orca.exe",
        r"C:\Program Files\WindowsApps\OpenAI.Codex_1\app\resources\codex.exe",
        r"C:\Apps\ChatGPT.exe",
    ] {
        assert!(source(Path::new(path)).is_none());
    }
    assert_eq!(
        source(Path::new(
            r"C:\Program Files\WindowsApps\OpenAI.Codex_1\app\ChatGPT.exe"
        )),
        Some("codex")
    );
    assert_eq!(
        source(Path::new(
            r"C:\Programs\DeepSeek Harness\DeepSeek Harness.exe"
        )),
        Some("dsh")
    );
    for (path, key) in [
        (
            r"C:\Users\alice\AppData\Local\Programs\WorkBuddy\versions\5.13.1\WorkBuddy-app.exe",
            "workbuddy",
        ),
        (
            r"C:\Users\alice\AppData\Local\Programs\WorkBuddyAI\versions\5.12.5\WorkBuddyAI-app.exe",
            "workbuddy-ai",
        ),
        (
            r"C:\Users\alice\AppData\Local\Programs\Qoder\.qoder-versions\0.5.20\Qoder.exe",
            "qoder",
        ),
        (
            r"C:\Users\alice\AppData\Local\Programs\Qoder CN\Qoder CN.exe",
            "qoder",
        ),
        (
            r"C:\Users\alice\AppData\Local\Programs\Trae CN\Trae CN.exe",
            "trae",
        ),
        (
            r"C:\Users\alice\AppData\Local\Programs\ai.opencode.desktop\OpenCode.exe",
            "opencode",
        ),
        (
            r"C:\Users\alice\AppData\Local\Programs\deepai-code-desktop\DeepAI Code.exe",
            "deepai",
        ),
        (
            r"C:\Users\alice\AppData\Local\Programs\Doubao\Doubao.exe",
            "doubao",
        ),
        (
            r"C:\Users\alice\AppData\Local\Programs\Qianwen\Qianwen.exe",
            "qianwen",
        ),
        (
            r"C:\Users\alice\AppData\Local\Programs\Kimi\Kimi.exe",
            "kimi",
        ),
    ] {
        assert_eq!(source(Path::new(path)), Some(key), "{path}");
    }
    for path in [
        r"C:\Apps\WorkBuddy.exe",
        r"C:\tools\Qoder.exe",
        r"C:\tools\Doubao.exe",
    ] {
        assert!(
            source(Path::new(path)).is_none(),
            "{path} 不在安装目录里，不认"
        );
    }
}

#[test]
#[ignore = "local installed application probe"]
fn installed_icons() {
    let data = icons();
    if let Some(file) = std::env::var_os("SOULFLOAT_TEST_ICONS") {
        std::fs::write(file, serde_json::to_vec(&data).unwrap()).unwrap();
    }
    for (name, data) in data {
        println!("{name}: {} bytes", data.len());
        assert!(data.starts_with("data:image/png;base64,iVBOR"));
    }
    for (key, _, _) in scan() {
        println!("desktop: {key}");
    }
}
