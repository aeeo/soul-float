//! soul-float：桌面右侧贴边快捷条。
//!
//! 分层：`core` 纯逻辑（条的几何、窗口收窄、动作目录、配置校验）→ `config` 落盘 →
//! `platform` 各平台动作 → `app` 窗口与界面 → `cli` 命令行。

pub mod agents;
pub mod app;
pub mod cli;
pub mod config;
pub mod core;
pub mod platform;
pub mod single;

pub use app::run;
