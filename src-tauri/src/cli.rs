//! 命令行入口：给 MCP 与脚本用，所有输出走 stdout 的 JSON。
//!
//! 不启动窗口、不抢焦点；配置读写与界面共用同一份校验与落盘实现。

use crate::config;
use crate::core::{self, validate, Config};
use crate::platform;
use serde::Serialize;

#[derive(Serialize)]
struct Report<T> {
    version: u32,
    ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    data: Option<T>,
}

fn ok<T: Serialize>(data: T) -> String {
    serde_json::to_string(&Report {
        version: 1,
        ok: true,
        error: None,
        data: Some(data),
    })
    .unwrap_or_else(|e| format!("{{\"version\":1,\"ok\":false,\"error\":\"{e}\"}}"))
}

fn err(msg: &str) -> String {
    serde_json::to_string(&Report::<serde_json::Value> {
        version: 1,
        ok: false,
        error: Some(msg.to_string()),
        data: None,
    })
    .unwrap_or_else(|_| "{\"version\":1,\"ok\":false,\"error\":\"序列化失败\"}".to_string())
}

#[derive(Serialize)]
struct Status {
    config_path: String,
    source: String,
    issues: Vec<String>,
    config: Config,
    actions: usize,
    categories: Vec<String>,
    unsupported: Vec<String>,
    permission_granted: bool,
    permission_hint: String,
    platform: String,
}

#[derive(Serialize)]
struct ActionView {
    id: &'static str,
    label: &'static str,
    category: &'static str,
    unsupported: bool,
}

/// 启动参数：安装器可以在启动 App 时带上它。
/// 它不是命令行子命令：正常起窗口，App 启动时本来就会向系统申请辅助功能权限。
pub const REQUEST_PERMISSIONS: &str = "--request-permissions";

/// 这组参数里是否带子命令（带则只跑命令行，不启动窗口）。
pub fn requested_from<I: IntoIterator<Item = String>>(args: I) -> bool {
    args.into_iter()
        .any(|a| a.starts_with("--") && a != REQUEST_PERMISSIONS)
}

/// 是否带子命令（带则只跑命令行，不启动窗口）。
pub fn requested() -> bool {
    requested_from(std::env::args().skip(1))
}

/// 跑命令行，返回退出码。
pub fn run() -> i32 {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let cmd = args.first().map(|s| s.as_str()).unwrap_or("");
    let rest = &args[args.len().min(1)..];

    match cmd {
        "--status" => {
            let load = config::load();
            let p = platform::permission();
            println!(
                "{}",
                ok(Status {
                    config_path: config::config_path().display().to_string(),
                    source: load.source,
                    issues: load.issues,
                    config: load.config,
                    actions: core::ACTIONS.len(),
                    categories: core::categories().iter().map(|c| c.to_string()).collect(),
                    unsupported: platform::unsupported()
                        .iter()
                        .map(|s| s.to_string())
                        .collect(),
                    permission_granted: p.granted,
                    permission_hint: p.hint,
                    platform: std::env::consts::OS.to_string(),
                })
            );
            0
        }
        "--actions" => {
            let unsupported = platform::unsupported();
            let list: Vec<ActionView> = core::ACTIONS
                .iter()
                .map(|a| ActionView {
                    id: a.id,
                    label: a.label,
                    category: a.category,
                    unsupported: unsupported.contains(&a.id),
                })
                .collect();
            println!("{}", ok(list));
            0
        }
        "--config-get" => {
            let load = config::load();
            println!("{}", ok(load.config));
            0
        }
        "--config-validate" => {
            let text = match read_stdin() {
                Ok(t) => t,
                Err(e) => {
                    println!("{}", err(&e));
                    return 2;
                }
            };
            match serde_json::from_str::<Config>(&text) {
                Ok(cfg) => {
                    let issues = validate(&cfg);
                    if issues.is_empty() {
                        println!("{}", ok(serde_json::json!({ "issues": [] })));
                        0
                    } else {
                        println!("{}", err(&issues.join("；")));
                        1
                    }
                }
                Err(e) => {
                    println!("{}", err(&format!("配置解析失败：{e}")));
                    1
                }
            }
        }
        "--config-set" => {
            let text = match read_stdin() {
                Ok(t) => t,
                Err(e) => {
                    println!("{}", err(&e));
                    return 2;
                }
            };
            let cfg: Config = match serde_json::from_str(&text) {
                Ok(c) => c,
                Err(e) => {
                    println!("{}", err(&format!("配置解析失败：{e}")));
                    return 1;
                }
            };
            match config::save(&cfg) {
                Ok(()) => {
                    println!("{}", ok(serde_json::json!({ "saved": true })));
                    0
                }
                Err(e) => {
                    println!("{}", err(&e));
                    1
                }
            }
        }
        "--config-reset" => match config::reset() {
            Ok(cfg) => {
                println!("{}", ok(cfg));
                0
            }
            Err(e) => {
                println!("{}", err(&e));
                1
            }
        },
        "--agents-install" => match crate::agents::install(rest) {
            Ok(list) => {
                println!("{}", ok(list));
                0
            }
            Err(e) => {
                println!("{}", err(&e));
                1
            }
        },
        "--agents-uninstall" => match crate::agents::uninstall(rest) {
            Ok(list) => {
                println!("{}", ok(list));
                0
            }
            Err(e) => {
                println!("{}", err(&e));
                1
            }
        },
        "--agents-status" => {
            println!("{}", ok(crate::agents::status()));
            0
        }
        // 面板「会话」页看到的完整列表（hook 会话 + 现场读到的 DSH 会话）。
        // 与界面同一份合并逻辑，脚本与验收直接读它，不用自己拼。
        "--agents-sessions" => {
            println!("{}", ok(crate::agents::sessions()));
            0
        }
        // 面板「窗口」页的数据源：当前桌面上可见的顶层窗口。
        "--windows" => {
            println!("{}", ok(platform::list_windows()));
            0
        }
        "--window-focus" => match rest.first() {
            Some(id) => match platform::focus_window(id) {
                Ok(title) => {
                    println!("{}", ok(serde_json::json!({ "title": title })));
                    0
                }
                Err(e) => {
                    println!("{}", err(&e));
                    1
                }
            },
            None => {
                println!("{}", err("--window-focus 需要窗口 id（先用 --windows 取）"));
                2
            }
        },
        "--window-minimize" => match rest.first() {
            Some(id) => match platform::toggle_minimize(id) {
                Ok(minimized) => {
                    println!("{}", ok(serde_json::json!({ "minimized": minimized })));
                    0
                }
                Err(e) => {
                    println!("{}", err(&e));
                    1
                }
            },
            None => {
                println!(
                    "{}",
                    err("--window-minimize 需要窗口 id（先用 --windows 取）")
                );
                2
            }
        },
        "--window-close" => match rest.first() {
            Some(id) => match platform::close_window(id) {
                Ok(()) => {
                    println!("{}", ok(serde_json::json!({ "closed": true })));
                    0
                }
                Err(e) => {
                    println!("{}", err(&e));
                    1
                }
            },
            None => {
                println!("{}", err("--window-close 需要窗口 id（先用 --windows 取）"));
                2
            }
        },
        // 诊断：窗口操作报「系统拒绝」时，看两边进程的会话与完整性级别。
        "--window-debug" => match rest.first() {
            Some(id) => match platform::debug_window(id) {
                Ok(msg) => {
                    println!("{}", ok(serde_json::json!({ "debug": msg })));
                    0
                }
                Err(e) => {
                    println!("{}", err(&e));
                    1
                }
            },
            None => {
                println!("{}", err("--window-debug 需要窗口 id"));
                2
            }
        },
        // 彻底清理：撤 hook（还原宿主原配置）、删备份与采集到的数据，并留一个
        // 「别再自动装」的标记；之后 --agents-install 才会重新启用。永远清全部来源。
        "--agents-clean" => {
            if let Some(extra) = rest.first() {
                println!(
                    "{}",
                    err(&format!("--agents-clean 不带参数（收到 {extra:?}）"))
                );
                return 1;
            }
            match crate::agents::clean() {
                Ok(report) => {
                    println!("{}", ok(report));
                    0
                }
                Err(e) => {
                    println!("{}", err(&e));
                    1
                }
            }
        }
        "--agents-poll" => match crate::agents::poll() {
            Ok(report) => {
                println!("{}", ok(report));
                0
            }
            Err(e) => {
                println!("{}", err(&e));
                1
            }
        },
        // hook 调用的接收器：读 stdin → 原子落盘。永远退 0、永远不打印，
        // 免得这段输出被宿主当成控制 JSON。
        "--agents-event" => {
            use std::io::Read;
            let mut raw = Vec::new();
            let _ = std::io::stdin()
                .take(crate::agents::MAX_EVENT_BYTES)
                .read_to_end(&mut raw);
            let source = rest.first().map(|s| s.as_str()).unwrap_or("");
            let name = rest.get(1).map(|s| s.as_str()).unwrap_or("Unknown");
            let _ = crate::agents::record_event(source, name, &raw);
            0
        }
        "--run" => {
            let id = match rest.first() {
                Some(v) => v.as_str(),
                None => {
                    println!("{}", err("--run 需要动作 id"));
                    return 2;
                }
            };
            let arg = rest.get(1).map(|s| s.as_str());
            if let Err(e) = crate::core::validate_run(id, arg) {
                println!("{}", err(&e));
                return 1;
            }
            match platform::run(id, arg) {
                Ok(msg) => {
                    println!("{}", ok(serde_json::json!({ "message": msg })));
                    0
                }
                Err(e) => {
                    println!("{}", err(&e));
                    1
                }
            }
        }
        "--help" | "-h" => {
            println!(
                "soul-float 命令行（输出 JSON）\n\
                 --status              配置、权限与动作目录概况\n\
                 --actions             动作目录\n\
                 --config-get          读配置\n\
                 --config-validate     从 stdin 读配置并校验\n\
                 --config-set          从 stdin 读配置并保存（校验→备份→原子写）\n\
                 --config-reset        恢复默认配置\n\
                 --agents-install [claude|codex]   装 hook 采集（默认 claude + codex）\n\
                 --agents-uninstall [claude|codex] 卸掉我们装的 hook\n\
                 --agents-clean                     卸 hook + 删备份与数据（彻底清理）\n\
                 --agents-status       hook 安装情况与 agents.json 概况\n\
                 --agents-sessions     面板「会话」页看到的完整列表（hook + DSH）\n\
                 --agents-poll         收一轮事件并合并成 agents.json\n\
                 --agents-event <来源> <事件>  hook 用：把 stdin 落成一条事件\n\
                 --windows             当前桌面可见窗口列表（面板「窗口」页的数据源）\n\
                 --window-focus <id>   把指定窗口切到前台\n\
                 --window-minimize <id> 最小化 / 还原指定窗口\n\
                 --window-close <id>   请求关闭指定窗口\n\
                 --window-debug <id>   只读诊断：双方会话 / 桌面 / 完整性级别\n\
                 --run <id> [arg]      执行一个动作"
            );
            0
        }
        _ => {
            println!("{}", err(&format!("未知参数：{cmd}")));
            2
        }
    }
}

fn read_stdin() -> Result<String, String> {
    use std::io::Read;
    let mut buf = String::new();
    std::io::stdin()
        .read_to_string(&mut buf)
        .map_err(|e| format!("读取 stdin 失败：{e}"))?;
    Ok(buf)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(a: &[&str]) -> Vec<String> {
        a.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn 没有参数或只有申请权限时起窗口() {
        assert!(!requested_from(v(&[])));
        assert!(!requested_from(v(&["--request-permissions"])));
    }

    #[test]
    fn 带子命令时只跑命令行() {
        assert!(requested_from(v(&["--status"])));
        assert!(requested_from(v(&["--request-permissions", "--status"])));
        assert!(requested_from(v(&["--run", "maximize"])));
    }
}
