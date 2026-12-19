//! A separate owner of the taskbar lease restores the buttons on EOF (including
//! parent crash), or after a missed heartbeat. No window is hidden/minimized.
use super::desktop::{handle, scan};
use std::{
    collections::BTreeSet,
    io::{BufRead, Write},
    process::{Child, Command, Stdio},
    sync::{
        atomic::{AtomicBool, Ordering},
        Mutex,
    },
    time::Duration,
};
use windows::Win32::{
    System::Com::*,
    UI::{
        Shell::{ITaskbarList, TaskbarList},
        WindowsAndMessaging::GetShellWindow,
    },
};

type Targets = BTreeSet<(String, i32)>;
static GUARD: Mutex<Option<Child>> = Mutex::new(None);
pub static READY: AtomicBool = AtomicBool::new(false);
static EXITING: AtomicBool = AtomicBool::new(false);

pub fn sync(targets: Targets) -> std::io::Result<()> {
    let mut owner = GUARD.lock().unwrap_or_else(|e| e.into_inner());
    if targets.is_empty() || EXITING.load(Ordering::Acquire) || !READY.load(Ordering::Acquire) {
        if let Some(mut guard) = owner.take() {
            drop(guard.stdin.take());
            std::thread::spawn(move || {
                let _ = guard.wait();
            });
        }
        return Ok(());
    }
    if owner
        .as_mut()
        .is_some_and(|p| matches!(p.try_wait(), Ok(Some(_))))
    {
        *owner = None;
    }
    if owner.is_none() {
        use std::os::windows::process::CommandExt;
        *owner = Some(
            Command::new(std::env::current_exe()?)
                .arg("--agent-taskbar-guard")
                .creation_flags(0x08000000)
                .stdin(Stdio::piped())
                .stdout(Stdio::null())
                .spawn()?,
        );
    }
    let pipe = owner
        .as_mut()
        .and_then(|p| p.stdin.as_mut())
        .ok_or_else(|| std::io::Error::other("任务栏恢复进程不可用"))?;
    writeln!(pipe, "{}", serde_json::to_string(&targets)?)
}

pub fn exit() {
    EXITING.store(true, Ordering::Release);
    let _ = sync(Targets::new());
}

struct Lease {
    taskbar: ITaskbarList,
    held: Targets,
    shell: usize,
}

impl Lease {
    fn reconcile(&mut self, targets: &Targets) {
        let shell = unsafe { GetShellWindow() }.0 as usize;
        if shell != self.shell {
            self.shell = shell;
            self.held.clear();
        }
        for (id, pid) in self.held.difference(targets).cloned().collect::<Vec<_>>() {
            if let Some(hwnd) = handle(&id, pid) {
                if let Err(err) = unsafe { self.taskbar.AddTab(hwnd) } {
                    eprintln!("[soul-float] 恢复任务栏失败: {err}");
                    continue;
                }
            }
            self.held.remove(&(id, pid));
        }
        if shell == 0 {
            return;
        }
        for (id, pid) in targets.difference(&self.held).cloned().collect::<Vec<_>>() {
            if let Some(hwnd) = handle(&id, pid) {
                match unsafe { self.taskbar.DeleteTab(hwnd) } {
                    Ok(()) => {
                        self.held.insert((id, pid));
                    }
                    Err(err) => eprintln!("[soul-float] 保留系统任务栏入口: {err}"),
                }
            }
        }
    }
}
impl Drop for Lease {
    fn drop(&mut self) {
        for _ in 0..3 {
            self.reconcile(&Targets::new());
            if self.held.is_empty() {
                break;
            }
            std::thread::sleep(Duration::from_millis(80));
        }
    }
}

fn guard() -> windows::core::Result<()> {
    let taskbar: ITaskbarList =
        unsafe { CoCreateInstance(&TaskbarList, None, CLSCTX_INPROC_SERVER)? };
    unsafe {
        taskbar.HrInit()?;
    }
    let mut lease = Lease {
        taskbar,
        held: Targets::new(),
        shell: 0,
    };
    let (tx, rx) = std::sync::mpsc::sync_channel(1);
    std::thread::spawn(move || {
        for line in std::io::stdin().lock().lines().map_while(Result::ok) {
            let Ok(wanted) = serde_json::from_str::<Targets>(&line) else {
                break;
            };
            if tx.send(wanted).is_err() {
                break;
            }
        }
    });
    while let Ok(wanted) = rx.recv_timeout(Duration::from_secs(12)) {
        // Independently re-enumerate the allowlisted applications. Never accept
        // arbitrary HWNDs, window titles, or a shell/terminal as a target.
        let targets = scan()
            .into_iter()
            .map(|(_, w, _)| (w.id, w.pid))
            .filter(|k| wanted.contains(k))
            .collect();
        lease.reconcile(&targets);
    }
    Ok(())
}
pub fn run() {
    unsafe {
        if CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_err() {
            return;
        }
        if let Err(err) = guard() {
            eprintln!("[soul-float] 任务栏接口不可用: {err}");
        }
        CoUninitialize();
    }
}

#[test]
#[ignore = "requires an interactive Windows desktop with Explorer"]
fn own_test_window_only() {
    use windows::{core::w, Win32::UI::WindowsAndMessaging::*};
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok().unwrap();
        let hwnd = CreateWindowExW(
            WS_EX_APPWINDOW,
            w!("STATIC"),
            w!("SoulFloat taskbar check"),
            WS_OVERLAPPEDWINDOW,
            20,
            20,
            280,
            90,
            None,
            None,
            None,
            None,
        )
        .unwrap();
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        let taskbar: ITaskbarList =
            CoCreateInstance(&TaskbarList, None, CLSCTX_INPROC_SERVER).unwrap();
        taskbar.HrInit().unwrap();
        let mut lease = Lease {
            taskbar,
            held: Targets::new(),
            shell: 0,
        };
        let key = (format!("{:#x}", hwnd.0 as usize), std::process::id() as i32);
        let wanted = Targets::from([key.clone()]);
        lease.reconcile(&wanted);
        let removed = lease.held == wanted;
        let visible = IsWindowVisible(hwnd).as_bool();
        lease.reconcile(&Targets::new());
        let restored = lease.held.is_empty();
        drop(lease);
        DestroyWindow(hwnd).unwrap();
        CoUninitialize();
        println!("DeleteTab={removed}, window visible={visible}, AddTab={restored}");
        assert!(removed && visible && restored);
    }
}
