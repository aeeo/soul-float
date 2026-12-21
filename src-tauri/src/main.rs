// macOS 与 Windows 的包内可执行文件在 release 下不带控制台窗口。
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    #[cfg(windows)]
    if std::env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("--agent-taskbar-guard"))
    {
        soul_float_lib::platform::taskbar::run();
        return;
    }
    // 带子命令时只跑命令行，不启动窗口、不抢焦点。
    if soul_float_lib::cli::requested() {
        std::process::exit(soul_float_lib::cli::run());
    }
    // 常驻 App 只允许一份：第二份直接退出，否则会有两条条、两套全局监听
    let _instance = match soul_float_lib::single::acquire() {
        Some(guard) => guard,
        None => return,
    };
    soul_float_lib::run()
}
